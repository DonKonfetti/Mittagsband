//! Betriebsprotokoll der Oberfläche. Einträge enthalten nur feste Texte, Kennzahlen und
//! Fehlercodes, nie Meldungstexte, Eingaben oder Pfade: Sie könnten Namen von Schülern enthalten.
use mittagsband_core::{
    application,
    journal::{self, Journal},
    model,
};
use std::{
    panic::PanicHookInfo,
    path::Path,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};
use tracing::{error, info, level_filters::LevelFilter, warn};
use tracing_subscriber::{filter::Targets, fmt, prelude::*};

/// Weitere Fehler der Oberfläche würden ältere, hilfreichere Einträge verdrängen.
const PAGE_ERRORS: u32 = 50;

static JOURNAL: OnceLock<Arc<Journal>> = OnceLock::new();

/// Ab hier werden Vorgänge, Fehler und Abstürze festgehalten.
pub fn start(directory: &Path, database: &Path, examples: bool) {
    let journal = Arc::new(Journal::new(directory, database));
    let layer = fmt::layer()
        .with_ansi(false)
        .with_target(false)
        .log_internal_errors(false)
        .with_writer(journal.clone());
    // Bibliotheken protokollieren Adressen und Inhalte, daher nur eigene Einträge.
    let own = Targets::new().with_target(env!("CARGO_CRATE_NAME"), LevelFilter::INFO);
    if tracing_subscriber::registry()
        .with(layer.with_filter(own))
        .try_init()
        .is_err()
    {
        return;
    }
    let _ = JOURNAL.set(journal);
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        previous(panic);
        crash(panic);
        // Danach endet das Programm möglicherweise.
        flush();
    }));
    info!(
        version = env!("CARGO_PKG_VERSION"),
        stand = option_env!("GITHUB_SHA").unwrap_or("lokal"),
        system = std::env::consts::OS,
        architektur = std::env::consts::ARCH,
        webview = tauri::webview_version().unwrap_or_default(),
        datenformat = model::SCHEMA_VERSION,
        beispieldaten = examples,
        "Programm gestartet"
    );
}

/// Der Benutzer hat dem Anlegen einer Planung zugestimmt; jetzt darf auch das Protokoll entstehen.
pub fn allow() {
    if let Some(journal) = JOURNAL.get() {
        journal.allow();
    }
}

/// Vor dem Programmende. Wartet auf eine gestörte Datei nur kurz.
pub fn flush() {
    if let Some(journal) = JOURNAL.get() {
        journal.flush(Duration::from_millis(500));
    }
}

fn crash(panic: &PanicHookInfo<'_>) {
    // Ohne den Text, er kann Daten enthalten. Die Stelle führt im Quelltext zu ihm.
    let place = panic.location().map(|l| {
        // Ohne den Ordner, in dem das Programm gebaut wurde.
        let parts: Vec<_> = l.file().split(['/', '\\']).collect();
        let short = parts[parts.len().saturating_sub(4)..].join("/");
        format!("{short}:{}:{}", l.line(), l.column())
    });
    error!(ort = place.unwrap_or_default(), "Absturz");
}

/// Ergebnis und Dauer eines Vorgangs. Eine Rückfrage an den Benutzer gilt nicht als Fehler.
pub fn finished<T>(name: &'static str, started: Instant, result: &anyhow::Result<T>) {
    match result {
        Ok(_) => info!(
            vorgang = name,
            dauer_ms = started.elapsed().as_millis() as u64,
            "Vorgang beendet"
        ),
        Err(error) => failure(name, started, error),
    }
}

/// Auch für Fehler, die das Programm auffängt und nur vereinfacht anzeigt.
pub fn failure(name: &'static str, started: Instant, error: &anyhow::Error) {
    let code = application::describe(error).code;
    let causes = journal::causes(error);
    let duration = started.elapsed().as_millis() as u64;
    if matches!(code.as_str(), "internal" | "unclear") {
        error!(
            vorgang = name,
            dauer_ms = duration,
            code,
            ursache = causes,
            "Vorgang fehlgeschlagen"
        );
    } else {
        warn!(
            vorgang = name,
            dauer_ms = duration,
            code,
            ursache = causes,
            "Vorgang abgelehnt"
        );
    }
}

/// Unerwarteter Fehler im JavaScript der Oberfläche. Ihre Angaben gelten als unzuverlässig:
/// Übernommen werden nur bekannte Fehlerarten und Zahlen.
pub fn page_error(kind: &str, positions: &[(u32, u32)]) {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    if COUNT.fetch_add(1, Ordering::Relaxed) >= PAGE_ERRORS {
        return;
    }
    const KINDS: [&str; 9] = [
        "Error",
        "TypeError",
        "ReferenceError",
        "RangeError",
        "SyntaxError",
        "InvalidStateError",
        "NotFoundError",
        // Tauri meldet abgelehnte Aufrufe als Text.
        "string",
        "object",
    ];
    let kind = KINDS.iter().find(|k| **k == kind).unwrap_or(&"unbekannt");
    let places: Vec<_> = positions
        .iter()
        .take(8)
        .map(|(line, column)| format!("{line}:{column}"))
        .collect();
    error!(
        art = kind,
        app_js = places.join(" < "),
        "Fehler in der Oberfläche"
    );
}
