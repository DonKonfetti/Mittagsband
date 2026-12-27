//! MCP-Server über stdio: Ein lokal installierter KI-Agent liest und ändert die Planung und
//! verteilt. Hier liegen nur Protokoll, Beschreibungen, offene Pläne, laufende Verteilungen und
//! Handbuch; alles andere macht der Kern.
mod guide;
mod jobs;
mod plans;
mod schema;
mod server;
mod stdio;
#[cfg(test)]
mod tests;
mod tools;

use anyhow::{Context as _, Result};
use jobs::Jobs;
use mittagsband_core::{
    application::{Exchange, Service},
    config, journal, model,
    optimization::Highs,
};
use plans::Plans;
use rmcp::ServiceExt;
use std::{
    ffi::OsString,
    fs::File,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Notify;
use tools::Desk;

const HELP: &str = "Mittagsband – MCP-Server für KI-Agenten

Der Agent startet dieses Programm selbst und spricht mit ihm über die Standardein- und -ausgabe.

  --data-dir ORDNER  Ordner mit der Planung als vollständiger Pfad
                     (Vorgabe: .mittagsband im Benutzerverzeichnis)
  --allow-dir ORDNER weiterer Ordner, in dem der Agent Dateien lesen und anlegen darf;
                     mehrfach möglich (immer erlaubt: austausch im Ordner mit der Planung)
  --help             diese Hilfe anzeigen
";

/// So lange darf nach dem Ende der Eingabe niemand eine Antwort abholen. `rmcp` selbst wartet noch
/// fünf Sekunden auf laufende Aufrufe.
const DRAINING: Duration = Duration::from_secs(7);
/// So lange darf ein abgebrochener Vorgang nach dem Ende der Verbindung noch aufräumen.
const PATIENCE: Duration = Duration::from_secs(2);
/// So lange darf der Solver dann noch bis zu seinem nächsten Prüfpunkt rechnen, wie beim Beenden
/// der Oberfläche.
const SOLVING: Duration = Duration::from_secs(3);
/// So lange darf ein begonnenes Speichern dann noch dauern.
const SAVING: Duration = Duration::from_secs(10);

#[derive(Debug, PartialEq)]
struct Options {
    directory: PathBuf,
    allowed: Vec<PathBuf>,
}

/// Das ganze Programm; `args` ohne den Programmnamen.
pub fn run(args: impl Iterator<Item = OsString>) -> ExitCode {
    let options = match options(args) {
        Ok(Some(options)) => options,
        Ok(None) => {
            print!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            // Agenten bewahren stderr auf; deshalb nur der feste Text, ohne Eingaben und Pfade.
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let started = Instant::now();
    let result = stdio::take_stdout()
        .context("Ausgabekanal sichern")
        .and_then(|output| {
            start_journal(&options.directory);
            serve(options, output)
        });
    if let Err(error) = &result {
        journal::failure("server", started, error);
        // Die Ursachen könnten Daten enthalten. Das Betriebsprotokoll nennt sie in fester Form.
        eprintln!("Der MCP-Server musste enden: {error}");
    }
    tracing::info!("Programm beendet");
    journal::flush();
    if result.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// `None` bedeutet: nur Hilfe anzeigen.
fn options(mut args: impl Iterator<Item = OsString>) -> Result<Option<Options>> {
    let mut data_dir = String::new();
    let mut allowed = vec![];
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("help" | "--help" | "-h") => return Ok(None),
            // So schreibt es die Erweiterung für Claude Desktop, leer ohne eigene Auswahl.
            Some(arg) if arg.starts_with("--data-dir=") => {
                data_dir = arg["--data-dir=".len()..].into();
            }
            Some("--data-dir") => {
                let value = args.next().filter(|v| !v.is_empty());
                data_dir = value
                    .context("Wert für --data-dir fehlt.")?
                    .into_string()
                    .map_err(|_| anyhow::anyhow!("Der Ordnername ist nicht lesbar."))?;
            }
            Some("--allow-dir") => {
                let value = args.next().filter(|v| !v.is_empty());
                let value = PathBuf::from(value.context("Wert für --allow-dir fehlt.")?);
                anyhow::ensure!(
                    value.is_absolute(),
                    "Für --allow-dir ist ein vollständiger Pfad nötig."
                );
                allowed.push(value);
            }
            _ => anyhow::bail!("Unbekannte Option. Siehe --help."),
        }
    }
    // Der Agent bestimmt, in welchem Ordner das Programm startet.
    anyhow::ensure!(
        data_dir.is_empty() || Path::new(&data_dir).is_absolute(),
        "Für --data-dir ist ein vollständiger Pfad nötig."
    );
    Ok(Some(Options {
        directory: config::directory(&data_dir)?,
        allowed,
    }))
}

fn start_journal(directory: &Path) {
    // Der Text eines Absturzes kann Daten enthalten, und Agenten bewahren stderr auf. Die Stelle
    // hält das Betriebsprotokoll fest.
    std::panic::set_hook(Box::new(|_| {
        eprintln!("Ein Vorgang ist unerwartet abgebrochen. Näheres steht im Betriebsprotokoll.");
    }));
    let service = Service::new(directory, None);
    if journal::start(directory, &service.db_path, env!("CARGO_CRATE_NAME")) {
        tracing::info!(
            version = env!("CARGO_PKG_VERSION"),
            stand = option_env!("GITHUB_SHA").unwrap_or("lokal"),
            system = std::env::consts::OS,
            architektur = std::env::consts::ARCH,
            datenformat = model::SCHEMA_VERSION,
            "Programm gestartet"
        );
    }
}

/// Endet, sobald der Agent die Standardeingabe schließt.
fn serve(options: Options, output: File) -> Result<()> {
    let Options { directory, allowed } = options;
    let desk = Arc::new(Desk {
        exchange: Exchange::new(&directory, allowed),
        service: Arc::new(Service::new(directory, None)),
        plans: Arc::new(Plans::new(plans::LIFETIME)),
        jobs: Jobs::new(Arc::new(Highs)),
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .context("Laufzeitumgebung starten")?;
    let result = runtime.block_on(async {
        // `rmcp` wartet nach dem Ende der Eingabe noch auf offene Antworten. Bis dahin soll keine
        // Verteilung mehr rechnen oder gar speichern.
        let (ending, over) = (desk.clone(), Arc::new(Notify::new()));
        let (ended, progress) = (over.clone(), stdio::Progress::new());
        let input = stdio::Input::new(std::io::stdin(), move || {
            ending.jobs.close();
            ended.notify_one();
        });
        let input = input.context("Eingabekanal öffnen")?;
        // Dass niemand mehr zuhört, beendet die Schleife von `rmcp` nicht.
        let (ending, broken) = (desk.clone(), Arc::new(Notify::new()));
        let unheard = broken.clone();
        let output = tokio::fs::File::from_std(output);
        let output = stdio::Output::new(output, progress.clone(), move || {
            ending.jobs.close();
            unheard.notify_one();
        });
        let connection = async {
            let server = server::Server::new(desk.clone());
            let running = match server.serve((input, output)).await {
                Ok(running) => running,
                // Der Agent hat nur geprüft, ob das Programm startet.
                Err(rmcp::service::ServerInitializeError::ConnectionClosed(_)) => return Ok(()),
                // Die Ursache enthält die empfangene Nachricht und damit fremde Eingaben.
                Err(_) => anyhow::bail!("Der Agent hat keine gültige MCP-Verbindung aufgebaut."),
            };
            running.waiting().await.context("Verbindung halten")?;
            Ok(())
        };
        // Holt niemand die Antworten ab, kommt `rmcp` nach dem Ende der Eingabe nie zum Ende.
        let abandoned = async {
            over.notified().await;
            progress.note();
            progress.stalled(DRAINING).await;
        };
        tokio::select! {
            end = connection => end,
            () = broken.notified() => Ok(()),
            () = abandoned => Ok(()),
        }
    });
    // Auch wenn die Verbindung anders endete als durch das Ende der Eingabe.
    desk.jobs.close();
    desk.plans.close(SAVING);
    desk.jobs.wait(SOLVING);
    runtime.shutdown_timeout(PATIENCE);
    result
}
