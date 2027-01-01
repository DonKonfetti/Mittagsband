# Hinweise für Coding-Agents

Diese Regeln gelten für das gesamte Repository. Explizite Benutzeranweisungen haben Vorrang. Zusätzliche `AGENTS.md` in Unterverzeichnissen ergänzen die Regeln für ihren jeweiligen Bereich.

## Projekt und maßgebliche Dokumente

Mittagsband ist eine lokale Kursplanung in Rust mit SQLite und dem statisch eingebundenen Solver HiGHS. CLI, Desktop-Oberfläche und MCP-Server verwenden denselben Anwendungskern. Die Desktop-Oberfläche verwendet Tauri. Zielplattformen sind Windows/x64, Linux/x64 und macOS/ARM64. Mittagsband greift nicht auf das Netz zu und startet keinen externen Solver.

- [README.md](README.md): Übersicht über Hintergrund und Funktionen, Einstieg in die Dokumentation. Technisches gehört nicht hierher.
- [Entwicklung.md](docs/Entwicklung.md): Architektur, Bauen, Pakete, Releases und Prüfkommandos.
- [Installation.md](docs/Installation.md): Anleitung für Benutzer der fertigen Pakete.
- [Mittagsband-Planung.md](docs/Mittagsband-Planung.md): Datenmodell, fachliche Regeln und bestätigte Entscheidungen.
- [Aufgabenpakete.md](docs/Aufgabenpakete.md): aktueller Arbeitsstand, Prioritäten und Abnahmekriterien.
- [Datenformat.md](docs/Datenformat.md): JSON-Dateien und Datenbank, Schema 1.
- [README des Core-Crates](crates/mittagsband-core/README.md): Aufbau des Kerns.
- [CLI-Schuljahre.md](docs/CLI-Schuljahre.md): CLI-Handbuch.
- [README](crates/mittagsband-desktop/README.md) und [Entwicklung.md](crates/mittagsband-desktop/Entwicklung.md) des Desktop-Crates, [Desktop-Stil.md](docs/Desktop-Stil.md): Bedienung, Umsetzung und Gestaltung der Oberfläche.
- [README](crates/mittagsband-mcp/README.md) und [Entwicklung.md](crates/mittagsband-mcp/Entwicklung.md) des MCP-Crates, [MCP-Einrichtung.md](docs/MCP-Einrichtung.md) und [MCP-Agentenanbindung.md](docs/MCP-Agentenanbindung.md): Server für KI-Agenten, Anleitung und Konzept.
- [examples/evaluation/README.md](examples/evaluation/README.md): Bewertungsfälle mit handgerechneten Erwartungen.
- [.github/workflows/rust.yml](.github/workflows/rust.yml): technische Prüfungen und native Abnahme, die Tests stehen in [action.yml](.github/actions/test/action.yml); [release.yml](.github/workflows/release.yml) ruft sie für Releases auf. [coverage.yml](.github/workflows/coverage.yml) misst die [Testabdeckung](docs/Entwicklung.md#testabdeckung). [dependency-review.yml](.github/workflows/dependency-review.yml) und [dependabot.yml](.github/dependabot.yml) überwachen die Abhängigkeiten, siehe [Entwicklung](docs/Entwicklung.md#abhängigkeiten-aktualisieren).

Den wechselnden Paketstatus ausschließlich in den dafür vorgesehenen Projektdokumenten pflegen. Offene Vorschläge sind keine beschlossenen Anforderungen. Fachliche Widersprüche benennen und klären. Die Entwicklungsgeschichte vor der Veröffentlichung liegt in einem privaten Archiv; nicht darauf verlinken und nichts daraus übernehmen, ohne den Benutzer zu fragen.

## Arbeitsweise

- Vor Änderungen Arbeitsverzeichnis, betroffene Implementierung, Tests und Projektvorgaben prüfen.
- Vorhandene fremde Änderungen erhalten; nicht zurücksetzen, überschreiben oder in eigene Commits aufnehmen. Dateien und gegebenenfalls einzelne Änderungen gezielt stagen.
- Änderungen auf den Auftrag begrenzen. Zusätzliche Refactorings, Abhängigkeiten und Formatänderungen begründen.
- Routineentscheidungen selbstständig treffen. Fachliche Unklarheiten früh klären und unabhängige Arbeiten fortsetzen.
- Sicherheits- und Zustimmungsmechanismen erhalten. Für Versuche temporäre Datenverzeichnisse verwenden, keine produktiven Benutzerdaten verändern.
- Dokumentation bei Änderungen an Verhalten, Schnittstellen und Entwicklungsabläufen aktualisieren.
- Zum Abschluss konkrete Änderungen, ausgeführte Prüfungen und verbleibende Einschränkungen nennen. Fehlgeschlagene oder nicht ausgeführte Prüfungen ausdrücklich kennzeichnen.

## Architektur und Konventionen

| Bereich | Verantwortung |
| --- | --- |
| `crates/mittagsband-core` | Fachmodell, Anwendungsschicht, Validierung, Machbarkeit, Optimierung, Ergebnisse, SQLite, Formate, Konfiguration und Solver, siehe [README](crates/mittagsband-core/README.md) |
| `crates/mittagsband-cli` | CLI und Terminaldarstellung |
| `crates/mittagsband-desktop` | Tauri-Oberfläche, Dateidialoge und Fenstertests, siehe [README](crates/mittagsband-desktop/README.md) und [Entwicklung](crates/mittagsband-desktop/Entwicklung.md) |
| `crates/mittagsband-mcp` | MCP-Server über stdio, Beschreibungen und Handbuch für Agenten, siehe [README](crates/mittagsband-mcp/README.md) und [Entwicklung](crates/mittagsband-mcp/Entwicklung.md) |
| `scripts/acceptance.py` | Unabhängige native CLI-Abnahme und exakte Rohdatenprüfung |
| `scripts/check-cli.py` | Offline-CLI-, Backup- und SQLite-Roundtrips |
| `scripts/coverage_summary.py` | Testabdeckung je Crate für die Zusammenfassung des Laufs, siehe [Entwicklung](docs/Entwicklung.md#testabdeckung) |
| `scripts/macos_gate.py` | Entscheidet bei Pull Requests, ob macOS den Merge sperrt, siehe [Entwicklung](docs/Entwicklung.md#prüfungen-vor-dem-merge) |
| `scripts/mcpb.py` | Erweiterung für Claude Desktop aus dem gebauten MCP-Server |
| `scripts/package.py`, `packaging/` | Gemeinsame Pakete aus CLI, MCP-Server und Oberfläche; geprüft mit `scripts/check-linux-package.sh` und `scripts/check-zip.sh` |
| `scripts/release.py`, `scripts/check-release-free.sh`, `.github/workflows/release.yml` | Entwurf eines Releases aus den geprüften Paketen, siehe [Entwicklung](docs/Entwicklung.md#release) |
| `scripts/sbom.py`, `scripts/json_schema.py`, `scripts/cyclonedx/` | Stückliste (SBOM) je System für Releases, geprüft gegen das offizielle CycloneDX-Schema, siehe [Entwicklung](docs/Entwicklung.md#stückliste-sbom) |
| `scripts/rust-notices.py` | Generierte Drittanbieter-Lizenzhinweise aus Cargo-Metadaten und `licenses/sources` |

Fachlogik im gemeinsamen Kern halten. Dateidialoge und Darstellung gehören in den Adapter; lange Arbeiten laufen außerhalb des GUI-Threads. Kein Webserver und keine Browseroberfläche im aktuellen Umfang; ein optionaler Ausbau benötigt einen eigenen Auftrag. `crates/mittagsband-desktop` verwendet ein eingebettetes WebView; Oberfläche und Kern laufen dort in einem lokalen Programm ohne Webserver.

- Festgeschriebene Toolchain aus `rust-toolchain.toml` verwenden. Keine unbeauftragten Abhängigkeits- oder Toolchain-Upgrades.
- Englische Bezeichner und deutsche Benutzer-/Fehlermeldungen verwenden; bestehendem Stil folgen.
- Kleine Funktionen, klare Zuständigkeiten und hilfreichen Fehlerkontext bevorzugen. Erwartbare Fehler nicht durch Panics behandeln; Abbruch und Zeitbudget zuverlässig durchreichen.
- Plattformunterschiede bei Pfaden, Berechtigungen, Konsolen und Prozessen berücksichtigen. Ressourcen und Unterprozesse zuverlässig beenden.
- Vorhandene Abhängigkeiten bevorzugen. Nach Änderungen an Abhängigkeiten Lizenzhinweise aktualisieren und prüfen.
- Bei Rust-Arbeiten den verfügbaren Skill `rust-best-practices` beachten.

## Desktop-Formulare

- Die [Formularregeln](docs/Desktop-Stil.md#formulare) anwenden; neue Eingaben verwenden `field`, `group` und `dialog` aus `ui/app.js`.
- In einzeiligen Textfeldern stehen eingegebener Text, Platzhalter und Cursor vertikal mittig. Feldbeschriftungen stehen mit kurzem Abstand bei ihrer Eingabe.
- Pflichtfelder markieren, Regeln im Kern wiederverwenden und Rückmeldungen am Ursprung der Bearbeitung ausgeben.

## Fachliche und technische Leitplanken

- Scores und Fairness exakt rational berechnen; keine Fließkommarundung in gespeicherten Werten.
- Lexikografische Zielreihenfolge erhalten: Schüler mit mindestens einem erfüllten Wunsch, historisch gewichtete Wunschabdeckung, Gesamtpunktzahl. Ein erfüllter Wunsch mit Score 0 bleibt erfüllt.
- Machbarkeit, Wunscherfüllung und Solveroptimalität trennen. Ein Zeitlimit beweist keine Unlösbarkeit. Kandidaten vor Übernahme vollständig prüfen.
- Datenänderungen und Ergebnisübernahmen atomar speichern. Historie, Laufnachweise, Wunschprioritäten, Revisionskonflikte und Veraltungsregeln konsistent erhalten.
- Es gibt nur Schema 1. Bis auf Weiteres darf es ohne neue Version und ohne Migration geändert werden; Datenbanken eines früheren Standes müssen dann unverändert abgewiesen werden. Stabile fachliche Fehlercodes erhalten.
- Maschinenlesbare CLI-Ausgaben frei von Farben, Animationen und Zusatztext halten; Warnungen und Fortschritt gehören auf stderr.
- Das Betriebsprotokoll enthält keine personenbezogenen Daten: nur feste Texte, Zahlen und Fehlercodes, nie Meldungstexte, Eingaben oder Pfade.
- Im MCP-Server gehört stdout allein dem Protokoll. Er nennt Namen, Stammgruppen und Merkmale nur, wo die Frage sie braucht. Ändern sich Regeln oder Berichte, das Handbuch unter `crates/mittagsband-mcp/guide` mitpflegen.
- Keine Netzzugriffe und keine Downloads im Programm oder in Tests.

## Tests und Prüfungen

Verhaltensänderungen erhalten Unit-Tests sowie relevante Fehler-/Grenzfälle; Fehlerkorrekturen Regressionstests. SQLite, Transaktionen und Komponentenzusammenspiel zusätzlich mit Integrationstests absichern. Cargo führt Unit- und Integrationstests standardmäßig gemeinsam aus. Reine Dokumentationsänderungen benötigen keine neuen Tests.

Tests und GUI-Prüfungen verwenden synthetische Daten und temporäre Dateien/Datenbanken. Solvertests verwenden das eingebaute HiGHS.

Zunächst gezielt betroffene Bereiche prüfen; vor Abschluss einer Implementierungsänderung:

```sh
cargo fmt --all -- --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --release --locked -p mittagsband-cli
cargo build --release --locked -p mittagsband-mcp
python3 scripts/rust-notices.py --check
python3 -m unittest discover -s scripts -p 'test_*.py'
python3 scripts/check-cli.py --binary target/release/mittagsband
```

Unter Windows `target/release/mittagsband.exe` verwenden. `--workspace` schließt die Desktop-Oberfläche ein; dafür benötigt Linux die Entwicklungspakete von WebKitGTK 4.1. Fehlen sie, `cargo test` und `cargo clippy` mit `--exclude mittagsband-desktop` ausführen und die Einschränkung nennen. Alle Builds brauchen für HiGHS einen C++-Compiler, CMake und libclang. Änderungen an Solver oder Optimierung zusätzlich mit `scripts/acceptance.py` gemäß [Entwicklung.md](docs/Entwicklung.md#unabhängige-cli-abnahme) prüfen. Änderungen an der Oberfläche zusätzlich mit den [Fenstertests](crates/mittagsband-desktop/Entwicklung.md#prüfen) prüfen; Linux benötigt eine grafische Sitzung oder Xvfb. Änderungen am Paketbau zusätzlich mit den [Paketprüfungen](docs/Entwicklung.md#pakete) prüfen.

Aufgabenpakete erst abschließen, wenn Teilaufgaben und Abnahmekriterien erfüllt sind. Vorgeschriebene dedizierte Reviews durchführen, Findings beheben und native CI-Ergebnisse für alle Zielplattformen nachvollziehbar dokumentieren. Ein lokaler Cross-Build ersetzt keine native Abnahme. Commit/Push nur im Rahmen des Auftrags; diese Datei allein ist kein Auftrag zur Veröffentlichung.

## Aktuelle Bibliotheksdokumentation mit Context7

Bei Fragen zu Bibliotheken, Frameworks, SDKs, APIs, CLI-Werkzeugen oder Cloud-Diensten aktuelle Dokumentation mit dem `ctx7`-CLI abrufen. Dies gilt auch für bekannte Technologien und umfasst Syntax, Konfiguration, Migration, bibliotheksspezifische Fehlersuche und Einrichtung. Für reine Refactorings, eigene Skripte, Geschäftslogik, Code-Reviews und allgemeine Programmierkonzepte ist keine pauschale Recherche nötig.

1. Bibliothek mit ihrem offiziellen Namen auflösen:
   `npx ctx7@latest library <name> "<konkrete Fragestellung>"`.
2. Den besten Treffer anhand von Namensübereinstimmung, Relevanz, Snippetanzahl, Quellenreputation und Benchmarkwert auswählen. Bei ungeeigneten Treffern Namen oder Suchfrage anpassen.
3. Dokumentation abrufen:
   `npx ctx7@latest docs <libraryId> "<konkretes Konzept>"`.

Immer zuerst `library` aufrufen, außer der Benutzer liefert direkt eine ID im Format `/org/project`. Für versionsspezifische Fragen eine vom Ergebnis angebotene ID `/org/project/version` verwenden. Pro eigenständigem Konzept eine gezielte Anfrage stellen; zusammenhängende Konzepte gemeinsam abfragen, wenn ihre Interaktion Gegenstand der Frage ist. Höchstens drei CLI-Befehle pro Frage ausführen. Antworten auf die abgerufene Dokumentation stützen; Context7 gegenüber einer allgemeinen Websuche bevorzugen.

Keine Zugangsdaten oder andere vertrauliche Informationen in Suchfragen aufnehmen. Context7-Anfragen außerhalb der Standardsandbox ausführen. Falls ein Aufruf innerhalb der Sandbox mit DNS-/Netzwerkfehlern scheitert, außerhalb der Sandbox erneut ausführen. Bei Quotenfehlern den Benutzer informieren und `npx ctx7@latest login` oder die Umgebungsvariable `CONTEXT7_API_KEY` für höhere Limits nennen; nicht stillschweigend auf Erinnerungswissen ausweichen.

## Pull Requests und Merge

`main` ändert sich nur über Pull Requests mit „Squash and merge“; andere Verfahren sind auf GitHub gesperrt. Jeder Pull Request wird dadurch zu einem Commit auf `main`.

- Titel und Beschreibung des Pull Requests werden zur Commit-Meldung. Beide folgen den Regeln unter [Commit-Meldungen](#commit-meldungen) und beschreiben beim Merge den endgültigen Stand.
- Ein Pull Request umfasst eine zusammengehörige Änderung. Unabhängige Änderungen in eigene Pull Requests aufteilen.
- Fand GitHub für macOS keinen Rechner, ist der Merge trotzdem möglich, siehe [Prüfungen vor dem Merge](docs/Entwicklung.md#prüfungen-vor-dem-merge). Das im Pull Request nennen; es ersetzt keine native Abnahme.
- Zwischencommits, etwa nach Reviews, sind im Branch erlaubt. Bei Konflikten den Branch per Rebase oder Merge auf den Stand von `main` bringen.
- Baut ein Branch auf einem anderen auf, ihn nach dessen Merge mit `git rebase --onto origin/main <alter-basis-commit>` umsetzen.
- GitHub löscht den Branch nach dem Merge. Lokal erkennt Git ihn nicht als gemergt; vor `git branch -D` prüfen, dass der Pull Request gemergt ist und keine weiteren Commits fehlen.

## Commit-Meldungen

Format:

```text
<typ>(<optionaler bereich>): <deutsche Beschreibung>
```

- Typen: `feat`, `fix`, `perf`, `refactor`, `test`, `docs`, `build`, `ci`, `chore`.
- Bereich nur ergänzen, wenn hilfreich, etwa `cli`, `ui`, `store` oder `optimization`.
- Der Titel beschreibt die konkrete Änderung, beginnt nach dem Doppelpunkt mit einem großgeschriebenen Wort und endet ohne Punkt. Eine aktive Formulierung verwenden; unspezifische Titel wie „Änderungen“ vermeiden.
- Bei komplexeren Änderungen nach einer Leerzeile Anlass, relevante Auswirkungen und ausgeführte Prüfungen erläutern. Aussagen wie „abgenommen“ oder „CI erfolgreich“ müssen belegt sein.
- Ein Commit umfasst eine zusammengehörige Änderung. Keine fremden Änderungen, temporären Daten oder unbeauftragten Änderungen aufnehmen.

Beispiele:

```text
feat(ui): Datenexport mit erforderlichen Referenzen ergänzen
fix(store): Historische Ergebnisse bei Datumsänderungen veralten lassen
docs: Projektregeln für Coding-Agents festlegen
```
