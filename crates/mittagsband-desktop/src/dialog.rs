//! Fehler des Dateidialogs unter Linux. Die Bibliothek gibt sie nicht zurück, sondern
//! protokolliert sie nur; ohne das sähe ein fehlender Dialog wie „Abbrechen“ aus.
use std::sync::atomic::{AtomicBool, Ordering};

static FAILED: AtomicBool = AtomicBool::new(false);

struct Recorder;

impl log::Log for Recorder {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() == log::Level::Error && metadata.target().starts_with("rfd")
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            let message = record.args().to_string();
            eprintln!("Dateidialog: {message}");
            // Ohne Portal ist `zenity` der letzte Versuch; ein Fehler davor zählt noch nicht.
            if message.contains("with zenity") {
                FAILED.store(true, Ordering::SeqCst);
            }
        }
    }

    fn flush(&self) {}
}

pub fn watch() {
    if log::set_logger(&Recorder).is_ok() {
        log::set_max_level(log::LevelFilter::Error);
    }
}

/// Ob seit dem letzten Aufruf ein Dialog gescheitert ist.
pub fn take_failure() -> bool {
    FAILED.swap(false, Ordering::SeqCst)
}
