# Mittagsband

Mittagsband verteilt 300 bis 500 Schüler auf Kurse und berücksichtigt dabei Wünsche, Plätze, Teilnahmebedingungen und frühere Verteilungen. Alle Daten bleiben auf dem eigenen Rechner. Es gibt eine Desktop-Oberfläche und eine CLI für Windows/x64, Linux/x64 und macOS/ARM64; beide verwenden denselben Datenbestand.

Zum Benutzen genügt eine ausführbare Datei. Die Verteilung berechnet HiGHS als eigenes Programm, das nur nach ausdrücklicher Zustimmung heruntergeladen wird. Alles andere funktioniert auch ohne HiGHS.

**Die Desktop-Oberfläche noch nicht für echte Schülerdaten verwenden:** Ihre [Abnahme](docs/Aufgabenpakete.md#desktop-oberfläche) steht aus.

## Dokumentation

- [Fachliche Planung](docs/Mittagsband-Planung.md): Datenmodell, Regeln und Verteilungsziele
- [CLI-Handbuch](docs/CLI-Schuljahre.md)
- [Desktop-Oberfläche](crates/mittagsband-desktop/README.md) und ihre [Gestaltung](docs/Desktop-Stil.md)
- [Datenformat](docs/Datenformat.md): JSON-Dateien und Datenbank
- [Beispieldaten](examples/README.md) und [handgerechnete Bewertungsfälle](examples/evaluation/README.md)
- [Aufgabenpakete](docs/Aufgabenpakete.md): Arbeitsstand und offene Punkte
- [Steuerung durch KI-Agenten über MCP](docs/MCP-Agentenanbindung.md): Konzept, noch nicht umgesetzt
- [Lizenzprüfung von HiGHS](docs/Lizenzprüfung-HiGHS.md)

## Bauen und starten

Die Toolchain steht in `rust-toolchain.toml`. SQLite wird mitkompiliert und braucht einen C-Compiler, die Desktop-Oberfläche unter Linux zusätzlich die Entwicklungspakete von WebKitGTK 4.1; die [Pipeline](.github/workflows/rust.yml) nennt sie.

```sh
# Desktop-Oberfläche mit 200 erfundenen Schülern, ohne eigene Daten anzufassen
cargo run --release --locked -p mittagsband-desktop -- --beispiele 200

# CLI mit eigenem Datenordner
cargo build --release --locked -p mittagsband-cli
target/release/mittagsband --data-dir ./planung init
target/release/mittagsband --data-dir ./planung import --input examples/planning.json --strict
target/release/mittagsband --data-dir ./planung analyze --period p1
```

Die Programme heißen `mittagsband` und `mittagsband-desktop`, unter Windows mit der Endung `.exe`. Ohne `--data-dir` verwenden beide `.mittagsband` im Benutzerverzeichnis.

## Architektur

| Crate | Aufgabe |
| --- | --- |
| `crates/mittagsband-core` | Fachmodell, exakte Scores, Prüfung, Machbarkeit, Optimierung, SQLite, Dateiformate, Solververwaltung |
| `crates/mittagsband-cli` | Befehle und Terminalausgabe |
| `crates/mittagsband-desktop` | Oberfläche mit Tauri; eingebettete Dateien in einem WebView, ohne Webserver |

Alle fachlichen Regeln stehen im Kern. HiGHS läuft immer als eigener Prozess.

## Tests

```sh
cargo fmt --all -- --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --release --locked -p mittagsband-cli
python3 scripts/rust-notices.py --check
python3 -m unittest discover -s scripts -p 'test_*.py'
python3 scripts/check-cli.py --binary target/release/mittagsband
```

Ohne WebKitGTK bei `test` und `clippy` `--exclude mittagsband-desktop` ergänzen. Die Python-Prüfer brauchen Python 3.10 oder neuer und keine weiteren Pakete. `check-cli.py` prüft die gebaute CLI mit Import, Backup, Datenbankinhalt und Berichten. Die Fenstertests beschreibt die [README der Oberfläche](crates/mittagsband-desktop/README.md#prüfen).

Diese Tests verwenden temporäre Daten und laden keinen Solver herunter. Prüfungen des Kerns mit echtem HiGHS sind `ignored` und brauchen einen bereitgestellten Solver:

```sh
MITTAGSBAND_HIGHS_TEST_PATH=/absoluter/pfad/highs \
  cargo test --workspace --exclude mittagsband-desktop --locked -- --ignored
```

Die [Pipeline](.github/workflows/rust.yml) prüft und baut auf allen drei Zielplattformen. Sie lädt HiGHS selbst herunter; die Zustimmung ist im Workflow hinterlegt. Lokal tun das nur zwei [Prüfungen der Oberfläche](crates/mittagsband-desktop/README.md#prüfen), und nur mit ausdrücklicher Zustimmung beim Aufruf. Vor dem Download prüft die Pipeline, dass die Installation ohne Zustimmung scheitert, danach die Wiederverwendung ohne Netz.

### Unabhängige CLI-Abnahme

```sh
python3 scripts/acceptance.py --binary target/release/mittagsband \
  --solver-path /absoluter/pfad/highs --work-dir /tmp/mittagsband-abnahme-neu \
  --output /tmp/mittagsband-abnahme.json
```

Das Arbeitsverzeichnis darf noch nicht bestehen. Der Prüfer verteilt 300 und 500 erfundene Schüler in je zwei Perioden und rechnet Zulässigkeit, Scores, Historie, Zielwerte und Listen aus den Rohdaten nach. Er prüft auch abgebrochene und fehlgeschlagene Läufe, Backups und veraltete Ergebnisse sowie die neun Bewertungsfälle. Gleichwertige optimale Verteilungen gelten als richtig.

Grenzen: Bei den großen Fällen prüft er den Optimalitätsnachweis des Solvers auf Widersprüche, beweist das Optimum aber nicht selbst. Gemessene Laufzeiten sind Einzelwerte. Unter Windows braucht der Abbruchtest eine gemeinsame Konsole; fehlt sie, beendet er den Prozess und vermerkt das im Bericht.

## Lizenz

Mittagsband steht unter der [MIT-Lizenz](LICENSE). Die Lizenzen der verwendeten Rust-Pakete stehen in den [Drittanbieter-Hinweisen](licenses/rust-THIRD_PARTY_NOTICES.txt).

Nach Änderungen an Abhängigkeiten `cargo fetch --locked` und `python3 scripts/rust-notices.py` ausführen und das Ergebnis mit committen. Enthält ein Crate seine Lizenzdatei nicht, liegt das Original unter `licenses/sources/`. Die CLI zeigt die Texte mit `licenses`, die Oberfläche unter „Lizenzhinweise“.
