//! MCP-Server über stdio: Ein lokal installierter KI-Agent liest die Planung. Hier liegen nur
//! Protokoll, Beschreibungen und Handbuch; die Antworten entstehen im Kern.
mod guide;
mod schema;
mod server;
mod stdio;
#[cfg(test)]
mod tests;
mod tools;

use anyhow::{Context as _, Result};
use mittagsband_core::{application::Service, config, journal, model};
use rmcp::ServiceExt;
use std::{
    ffi::OsString, fs::File, path::PathBuf, process::ExitCode, time::Duration, time::Instant,
};

const HELP: &str = "Mittagsband – MCP-Server für KI-Agenten

Der Agent startet dieses Programm selbst und spricht mit ihm über die Standardein- und -ausgabe.

  --data-dir ORDNER  Ordner mit der Planung (Vorgabe: .mittagsband im Benutzerverzeichnis)
  --help             diese Hilfe anzeigen
";

/// So lange darf ein abgebrochener Vorgang nach dem Ende der Verbindung noch aufräumen.
const PATIENCE: Duration = Duration::from_secs(2);

/// Das ganze Programm; `args` ohne den Programmnamen.
pub fn run(args: impl Iterator<Item = OsString>) -> ExitCode {
    let directory = match options(args) {
        Ok(Some(directory)) => directory,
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
            start_journal(&directory);
            serve(Service::new(directory, None), output)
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
fn options(mut args: impl Iterator<Item = OsString>) -> Result<Option<PathBuf>> {
    let mut data_dir = String::new();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("help" | "--help" | "-h") => return Ok(None),
            Some("--data-dir") => {
                let value = args.next().filter(|v| !v.is_empty());
                data_dir = value
                    .context("Wert für --data-dir fehlt.")?
                    .into_string()
                    .map_err(|_| anyhow::anyhow!("Der Ordnername ist nicht lesbar."))?;
            }
            _ => anyhow::bail!("Unbekannte Option. Siehe --help."),
        }
    }
    config::directory(&data_dir).map(Some)
}

fn start_journal(directory: &std::path::Path) {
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
fn serve(service: Service, output: File) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .context("Laufzeitumgebung starten")?;
    let result = runtime.block_on(async {
        let channel = (tokio::io::stdin(), tokio::fs::File::from_std(output));
        let running = match server::Server::new(service).serve(channel).await {
            Ok(running) => running,
            // Der Agent hat nur geprüft, ob das Programm startet.
            Err(rmcp::service::ServerInitializeError::ConnectionClosed(_)) => return Ok(()),
            // Die Ursache enthält die empfangene Nachricht und damit fremde Eingaben.
            Err(_) => anyhow::bail!("Der Agent hat keine gültige MCP-Verbindung aufgebaut."),
        };
        running.waiting().await.context("Verbindung halten")?;
        Ok(())
    });
    runtime.shutdown_timeout(PATIENCE);
    result
}
