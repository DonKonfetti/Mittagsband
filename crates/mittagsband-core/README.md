# Mittagsband-Core

Der gemeinsame Kern von CLI, Desktop-Oberfläche und MCP-Server. Er enthält alle fachlichen Regeln, die Berechnung und die Speicherung. Die drei Programme übersetzen nur Eingaben und Ausgaben. Der Kern kennt weder Netz noch Oberfläche.

Was er tut, beschreiben die [fachliche Planung](../../docs/Mittagsband-Planung.md) (Datenmodell, Regeln, Ziele) und das [Datenformat](../../docs/Datenformat.md) (JSON-Dateien, Datenbank). Bauen und Prüfen stehen unter [Entwicklung](../../docs/Entwicklung.md).

## Aufbau

| Modul in `src` | Aufgabe |
| --- | --- |
| `application` | Anwendungsfälle für alle Programme: Änderungen mit Vorschau, Import und Export, Sicherung, Verteilen, Berichte, Sperren zwischen Programmen, Fehlercodes |
| `model` | Datenmodell der Schuljahre und strenges Einlesen der Planungsdaten |
| `domain`, `domain_json` | Gemeinsame Datensätze, exakte Scores als Brüche, JSON mit begrenzter Tiefe |
| `validation` | Regeln für Periodenfelder, Teilnahme und Wünsche |
| `feasibility` | Nachweis, ob alle einen zulässigen Platz finden; unabhängig von Wünschen und Solver |
| `optimization` | Die drei Ziele nacheinander, gerechnet mit dem eingebauten HiGHS |
| `results` | Listen und Kennzahlen aus gespeicherten Ergebnissen |
| `store` | SQLite: Schema, Transaktionen, Revisionsschutz, Prüfung gespeicherter Ergebnisse |
| `config`, `context` | Einstellungen in `config.toml`; Abbruch und Zeitbudget |
| `journal` | [Betriebsprotokoll](../mittagsband-desktop/README.md#betriebsprotokoll) ohne personenbezogene Daten |
| `agents` | MCP-Server in KI-Agenten eintragen und entfernen |

Das Feature `schema` ergänzt JSON-Schemas der Abfragen und Operationen für den MCP-Server. CLI und Oberfläche brauchen es nicht.

## Prüfen

```sh
cargo test --locked -p mittagsband-core
```

Unit-Tests stehen neben dem Code. Unter `tests` liegen Integrationstests für Anwendungsfälle, Speicherung, Ergebnisse und die Optimierung mit dem eingebauten HiGHS. Änderungen an Solver oder Optimierung zusätzlich mit der [unabhängigen CLI-Abnahme](../../docs/Entwicklung.md#unabhängige-cli-abnahme) prüfen.
