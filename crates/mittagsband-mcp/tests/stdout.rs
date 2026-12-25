//! Fremde Ausgaben auf `stdout` dürfen das Protokoll nicht stören. HiGHS schreibt nur in seltenen
//! Fehlerfällen dorthin; deshalb spielt dieses Programm selbst einen Server mit einer Bibliothek,
//! die ununterbrochen ausgibt.
mod common;

use common::Client;
use serde_json::json;
use std::{path::Path, process::Command, thread, time::Duration};

/// Die Störung beginnt, sobald diese Datei da ist, also erst nach dem Verbindungsaufbau.
const SIGNAL: &str = "MITTAGSBAND_TEST_STOERUNG";
const NOISE: &str = "Fremde Ausgabe";

fn main() -> std::process::ExitCode {
    if let Some(signal) = std::env::var_os(SIGNAL) {
        thread::spawn(move || disturb(Path::new(&signal)));
        return mittagsband_mcp::run(std::env::args_os().skip(1));
    }
    for version in ["2025-11-25", "2026-07-28"] {
        foreign_output_does_not_reach_the_protocol(version);
        println!("Fremde Ausgaben mit {version} ... ok");
    }
    std::process::ExitCode::SUCCESS
}

fn disturb(signal: &Path) {
    while !signal.exists() {
        thread::sleep(Duration::from_millis(1));
    }
    loop {
        println!("{NOISE} aus Rust");
        // SAFETY: Beide Texte enden mit einem Nullzeichen; ohne Datei leert `fflush` alle Puffer.
        unsafe {
            libc::puts(c"Fremde Ausgabe aus C".as_ptr());
            libc::fflush(std::ptr::null_mut());
        }
        let text = b"Fremde Ausgabe ohne Puffer\n";
        // SAFETY: Zeiger und Länge gehören zu `text`.
        unsafe { libc::write(1, text.as_ptr().cast(), text.len() as _) };
        thread::sleep(Duration::from_micros(200));
    }
}

fn foreign_output_does_not_reach_the_protocol(version: &str) {
    let directory = tempfile::tempdir().unwrap();
    let signal = directory.path().join("stoerung");
    let mut program = Command::new(std::env::current_exe().unwrap());
    let (mut client, _) = Client::connect(program.env(SIGNAL, &signal), directory.path(), version);
    std::fs::write(&signal, "").unwrap();
    // Der Client prüft jede Zeile; lange und kurze Antworten wechseln sich ab.
    for _ in 0..200 {
        let (text, failed) = client.call("get_guide", json!({"topic": "results"}));
        assert!(!failed && text.starts_with("# Ergebnisse"));
        let (text, failed) = client.call("get_overview", json!({}));
        assert!(!failed && text.contains("not_initialized"));
    }
    let errors = client.finish();
    for source in ["aus Rust", "aus C", "ohne Puffer"] {
        assert!(
            errors.contains(&format!("{NOISE} {source}")),
            "{source} fehlt auf stderr"
        );
    }
}
