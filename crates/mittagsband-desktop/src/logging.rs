//! Betriebsprotokoll der Oberfläche. Die Regeln für Einträge und die gemeinsamen Einträge stehen
//! im Kern; hier folgt nur, was es allein in der Oberfläche gibt.
pub use mittagsband_core::journal::{allow, failure, finished, flush};
use mittagsband_core::{journal, model};
use std::{
    path::Path,
    sync::atomic::{AtomicU32, Ordering},
};
use tracing::{error, info};

/// Weitere Fehler der Oberfläche würden ältere, hilfreichere Einträge verdrängen.
const PAGE_ERRORS: u32 = 50;

/// Ab hier werden Vorgänge, Fehler und Abstürze festgehalten.
pub fn start(directory: &Path, database: &Path, examples: bool) {
    if !journal::start(directory, database, env!("CARGO_CRATE_NAME")) {
        return;
    }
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
