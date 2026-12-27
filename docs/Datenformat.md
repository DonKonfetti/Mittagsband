# Datenformat

Beschreibt Schema 1: die JSON-Dateien für Planungsdaten und Backups und die SQLite-Datenbank. Beispiele: [planning.json](../examples/planning.json) enthält Planungsdaten, [two-periods.json](../examples/two-periods.json) ein Backup mit Ergebnissen.

## Allgemeine Regeln

- `schema_version: 1` ist Pflicht, in Backups innerhalb von `input`. Andere Versionen und unbekannte Felder werden abgewiesen, ohne etwas zu verändern.
- IDs sind nicht leer, ohne Leerraum am Rand und je Sammlung eindeutig.
- Datensätze sind JSON-Objekte; `import` und `replace-input` weisen andere Formen ab.
- Listen der Planungsdaten können fehlen, wenn sie leer sind.
- Die Felder `attributes`, `home_group`, `leader` und `variant` können fehlen. Beim `import` bleibt dann der gespeicherte Wert erhalten; `{}` bei `attributes`, `""` bei den übrigen sowie `null` bei allen löschen ihn. Bei neuen Datensätzen, `replace-input` und `restore` bedeutet ein fehlendes Feld „leer“. Der Export schreibt diese Felder immer.
- Scores sind exakte Werte zwischen 0 und 1, als JSON-Zahl oder als Zeichenkette wie `"1/2"`. Der Export schreibt immer Zeichenketten.
- Scores und andere exakt gerechnete Werte haben höchstens 1.024 Zeichen, Exponenten von -256 bis 256 sowie Zähler und Nenner bis 2.048 Bit. Das gilt auch für berechnete Mittelwerte, Historien und Gewichte; überschreitet einer die Grenze, bricht die Verteilung ab und speichert nichts.
- Attributwerte sind beliebige JSON-Werte und behalten ihre Zahlenschreibweise; für sie gelten diese Zahlengrenzen nicht.
- Eine Datei darf höchstens 32 MiB groß und 10.000 Ebenen tief sein. SQLite speichert Attributwerte bis 1.000 Ebenen; tiefere werden abgewiesen, ohne etwas zu verändern.

## Planungsdaten

| Liste | Felder | Regeln |
| --- | --- | --- |
| `school_years` | `start_year` | 1000 bis 9998; 2026 steht für 2026/27. Unveränderlich. |
| `students` | `id`, `first_name`, `last_name`, `gender`, `attributes` | Namen und Geschlecht sind Pflicht; das Geschlecht eines vorhandenen Schülers ist unveränderlich. `attributes` gilt dauerhaft. |
| `student_years` | `start_year`, `student_id`, `grade`, `home_group`, `status`, `attributes` | Klassenstufe 1 bis 10; `home_group` ist die Stammgruppe als Text, Leerraum am Rand entfällt beim Lesen, sonstiger wird zu je einem Leerzeichen, Steuerzeichen zählen dabei als Leerraum; Status `active`, `inactive` oder `departed`; `attributes` gilt nur in diesem Schuljahr. |
| `periods` | `id`, `start_year`, `name`, `start`, `end`, `max_wishes`, `scores` | Daten als `JJJJ-MM-TT`, beide Grenzen einschließlich, innerhalb der zwei Kalenderjahre des Schuljahres. Perioden überlappen einander nicht. `max_wishes` ist mindestens 1; `scores` hat genau so viele Einträge, beginnt mit 1 und steigt nie an. |
| `participations` | `period_id`, `student_id` | Braucht den Schüler im Schuljahr der Periode, unabhängig von seinem Status. |
| `courses` | `id`, `name`, `leader` | Namen sind eindeutig und ohne Leerraum am Rand; `import` entfernt ihn. |
| `course_aliases` | `id`, `course_id` | Weitere ID eines Kurses; nie die ID eines Kurses selbst. Entsteht auch, wenn ein Import einen bekannten Kursnamen unter neuer ID nennt. Spätere Importe dürfen gespeicherte Aliase weiter verwenden, sie aber keinem anderen Kurs zuweisen. |
| `days` | `id`, `period_id`, `weekday` | 1 = Montag bis 7 = Sonntag, je Periode einmal. |
| `offers` | `id`, `day_id`, `course_id`, `variant` | Ein Kurs kann mehrere Angebote am selben Tag haben. Der Kurs eines vorhandenen Angebots ist unveränderlich; eine weitere ID desselben Kurses ist beim `import` erlaubt. |
| `restrictions` | `offer_id`, `condition` | Siehe unten. |
| `wishes` | `student_id`, `day_id`, `offer_id`, `priority` | Priorität 1 bis `max_wishes`; je Schüler und Tag sind Prioritäten und Angebote eindeutig. Der Schüler nimmt teil und erfüllt die Bedingungen des Angebots. |

Eine Bedingung hat genau eine dieser Formen:

```json
{"max_participants": {"value": 20}}
{"grades": {"value": [1, 2, 3]}}
{"genders": {"value": ["female"]}}
{"attribute": {"attribute": "haus", "value": 1}}
```

Je Angebot ist jede Art einmal erlaubt, `attribute` einmal je Name. Alle Bedingungen müssen erfüllt sein. `max_participants` ist eine ganze Zahl von 0 bis 1.000.000.000. `grades` und `genders` nennen mindestens einen Wert: Klassenstufen von 1 bis 10, Geschlechter als nichtleeren Text. Für den Namen in `attribute` gelten die Regeln für IDs. Ein Attribut muss dem erwarteten Wert genau entsprechen; Zahlen, Zeichenketten und Wahrheitswerte werden nicht ineinander umgewandelt. Der Wert aus dem Schuljahr hat Vorrang vor dem dauerhaften, auch wenn er `false` oder `null` ist. Ein fehlendes Attribut erfüllt keine Bedingung, auch nicht `false`. `max_participants` begrenzt die Zuteilung, nicht die Wünsche.

## Backup

Ein Backup enthält die Planungsdaten unter `input` und dazu die Ergebnisse:

- `allocation_runs`: ein Laufnachweis je berechneter Periode mit Zieldefinition (`objective_policy`, immer `"coverage-history-score-v2"`), verwendeten Scores, Solverstatus, bewiesenen Zielen, Zielwerten und den Historiengewichten aller damaligen Teilnehmer. `result_state` ist `valid` oder, sobald sich etwas Wesentliches geändert hat, `stale`. `proven_stages`, `stage_statuses` und `history` sind Pflicht, auch wenn sie leer sind.
- `allocations`: Angebot, Priorität und Score je Schüler und Tag. `priority` ist `null`, wenn kein Wunsch erfüllt wurde.
- `period_results`: Mittelwert je Schüler und Periode.

Zuteilungen und Mittelwerte haben den Zustand des Laufs ihrer Periode und keinen eigenen. Gültige Ergebnisse müssen vollständig sein und genau zu Planungsdaten und Laufnachweis passen. Nicht geprüft wird, ob die Historiengewichte zu den früheren Perioden im Backup passen. Veraltete dürfen unvollständig sein, etwa nach dem Entfernen eines Teilnehmers; verbliebene Zuteilungen brauchen aber einen vorhandenen Teilnehmer, ein Angebot am richtigen Tag und einen Score zwischen 0 und 1. Die heutigen Bedingungen und Plätze müssen sie nicht einhalten.

## Datenbank

`schema_migrations` enthält die Version 1. Dateien mit anderer Version oder ohne Version werden nur gelesen und abgewiesen; nur `init --force` baut eine solche Datenbank neu auf. Statuswerte der Schüler stehen als 1, 2 und 3 in der Datenbank. Schuljahr, Periode und Tag sind in abhängigen Tabellen zusätzlich gespeichert, damit Fremdschlüssel widersprüchliche Zuordnungen verhindern. Scores, Bedingungslisten und Laufnachweise haben eigene geordnete Tabellen; nur Attributwerte sind JSON. Datensätze werden nach ihren Schlüsseln geordnet gespeichert und exportiert; die Reihenfolge in der Importdatei bleibt nicht erhalten. `scores`, `proven_stages` und `stage_statuses` sind nach Priorität und Ziel geordnet. `PRAGMA user_version` enthält eine Zufallszahl vom Anlegen der Datenbank. Sie zeigt nach einem Fehler, ob das Anlegen gelungen ist, und hat sonst keine Bedeutung.

SQLite 3.54.1 ist eingebettet. Jede Verbindung prüft Fremdschlüssel, wartet bis zu fünf Sekunden auf eine belegte Datenbank und schreibt mit `synchronous=EXTRA`, damit gespeicherte Änderungen einen Stromausfall möglichst überstehen. Unter Linux und macOS gilt das Journal `DELETE`, unter Windows `PERSIST`, weil dort auch die Journaldatei eine geschützte Zugriffsliste braucht. Vorhandene WAL-Datenbanken behalten unter Linux und macOS ihren Modus. Datenbank und Begleitdateien sind nur für den angemeldeten Benutzer lesbar: Rechte `0600` oder unter Windows eine geschützte Zugriffsliste.

Bis auf Weiteres gibt es nur Schema 1. Solange das Programm nicht verbreitet ist, darf sich das Format ohne neue Version und ohne Migration ändern (Entscheidung vom 25.12.2026). Datenbanken eines früheren Standes werden dann unverändert abgewiesen; ihre Daten lassen sich mit der bisherigen Programmversion exportieren und danach wiederherstellen. Zuletzt kam am 25.12.2026 `home_group` hinzu; JSON-Dateien ohne dieses Feld bleiben lesbar.
