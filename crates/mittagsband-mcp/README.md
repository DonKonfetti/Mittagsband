# MCP-Server

`mittagsband-mcp` lässt einen lokal installierten KI-Agenten die Planung auswerten und pflegen: Wer nimmt teil, was fehlt noch, wo liegt ein Engpass? Trag diese Wunschliste ein, leg das neue Schuljahr an, verteile den Herbst. Warum er so aufgebaut ist, steht im [Konzept](../../docs/MCP-Agentenanbindung.md); Quelltext und Prüfungen beschreibt die [Entwicklerseite](Entwicklung.md).

## Datenschutz

Der Server läuft lokal und öffnet keine Netzverbindung. **Seine Antworten gehen aber an den Anbieter des Agenten:** Namen, Klassen und auf Anforderung Stammgruppen, Geschlecht und Merkmale von Kindern. Bis die Schule geklärt hat, ob das zulässig ist, nur erfundene Daten verwenden.

## Einrichten

Der Agent startet den Server selbst; es gibt keinen Dienst und keinen Port. Die [Anleitung](../../docs/MCP-Einrichtung.md) beschreibt die Einrichtung mit Oberfläche und CLI, die Erweiterung für Claude Desktop und einen Musterablauf. Von Hand geht es auch, mit dem Server aus einem [fertigen Paket](../../docs/Installation.md#cli-und-mcp-server-finden) oder [selbst gebaut](Entwicklung.md#bauen-und-prüfen):

```sh
claude mcp add --scope user mittagsband -- /pfad/mittagsband-mcp --data-dir /pfad/planung
codex mcp add mittagsband -- /pfad/mittagsband-mcp --data-dir /pfad/planung
```

Der Server liegt auch in den [Paketen](../../docs/Entwicklung.md#pakete) mit CLI und Oberfläche: unter Linux als `/usr/bin/mittagsband-mcp`, unter macOS als `Mittagsband.app/Contents/MacOS/mittagsband-mcp`, unter Windows neben den anderen EXE-Dateien.

| Option | Bedeutung |
| --- | --- |
| `--data-dir ORDNER` | Ordner mit der Planung, als vollständiger Pfad: Der Agent bestimmt, in welchem Ordner der Server startet. Ohne die Option gilt wie bei CLI und Oberfläche `.mittagsband` im Benutzerverzeichnis. Auch `--data-dir=ORDNER`; ein leerer Wert bedeutet den üblichen Ordner, für die Erweiterung von Claude Desktop. |
| `--allow-dir ORDNER` | Weiterer Ordner, in dem der Agent Dateien lesen und anlegen darf, als vollständiger Pfad. Mehrfach möglich. |

Gibt es keine Planung, meldet der Server das. Er legt erst eine an, wenn der Agent `initialize_planning` aufruft oder eine Sicherung einspielt.

## Werkzeuge

### Lesen

| Werkzeug | Beantwortet |
| --- | --- |
| `get_overview` | Welche Schuljahre und Perioden gibt es, was fehlt noch? |
| `get_guide` | Datenmodell, Änderungen, Dateien, Verteilen, Bedingungen, Wünsche, Punkte, Ergebnisse, Schrittfolgen |
| `find_students` | Wer passt zu Name, Klasse, Stammgruppe, Status, Merkmal oder hat keinen Wunsch? |
| `list_courses` | Welche Kurse gibt es wann, mit welchen Bedingungen, Plätzen und wie viel Nachfrage? |
| `get_wishes` | Wer wünscht sich was? |
| `get_wish_options` | Was darf ein Schüler wählen und warum anderes nicht? |
| `analyze_period` | Reichen die zulässigen Plätze, und wenn nicht, wo fehlen sie? |
| `get_results` | Kennzahlen, Kurslisten, Schülerlisten und Nachweis einer Verteilung; was eine neue ersetzen würde |

- Listen kommen seitenweise: ohne Angabe 50 Einträge, höchstens 200, mit Gesamtzahl `total` und `next_cursor`. Eine Seite endet auch bei rund 40.000 Zeichen, weil Claude Code längere Antworten kürzt. Ändert sich die Planung zwischen zwei Seiten, meldet der Server `conflict`, statt Einträge zu überspringen.
- Übersicht, Analyse, Kursübersicht und Kennzahlen nennen keine Schüler. Stammgruppen, Geschlecht und Merkmale gibt es nur auf Anforderung. `get_wish_options` nennt aber als Grund die nicht erfüllte Bedingung eines Angebots; daraus lassen sich Rückschlüsse ziehen.
- Fehler kommen als Werkzeugergebnis mit `code`, `message`, `field` und einem Hinweis, damit der Agent seine Angaben berichtigen kann.
- Jeder Aufruf liest den aktuellen Stand; Oberfläche und CLI können gleichzeitig laufen. Eine offene Oberfläche zeigt Änderungen des Agenten beim Zurückwechseln ins Fenster oder beim Wechsel des Schritts. Nach 45 Sekunden endet ein Aufruf mit `time_limit`, bevor Codex ihn nach 60 abbricht. Hängt ein Zugriff des Betriebssystems, antwortet der Server nach 50 Sekunden trotzdem.
- Lesewerkzeuge und Vorschauen öffnen die Planung ohne Schreibzugriff und ändern auch keine Dateirechte. Zwei Ausnahmen verlangt SQLite: Brach ein anderes Programm mitten im Speichern ab, wird dieser Vorgang vor dem Lesen zurückgenommen. Und bei einer Datenbank im WAL-Modus, den Mittagsband selbst nicht einstellt, entstehen beim Lesen die Begleitdateien `-wal` und `-shm`. Unter Windows bekämen sie die Rechte des Ordners; dort meldet der Server stattdessen `database_wal_mode`, bis die Oberfläche die Datei einmal geöffnet und umgestellt hat.

### Ändern

| Werkzeug | Wirkung |
| --- | --- |
| `prepare_changes` | Prüft bis zu 500 Operationen und zeigt die Folgen: Schuljahre, Perioden, Schüler, Kurse, Angebote, Wünsche |
| `prepare_import` | Prüft das Zusammenführen von Planungsdaten im [Datenformat](../../docs/Datenformat.md) |
| `prepare_restore` | Prüft eine Sicherung, die die ganze Planung ersetzt, und nennt jede Änderung |
| `get_plan` | Zeigt alle Folgen eines Plans, seitenweise und nach Art |
| `apply_plan` | Speichert einen Plan **ohne** Datenverlust |
| `apply_destructive_plan` | Speichert einen Plan **mit** Datenverlust und schreibt vorher eine Sicherung |
| `initialize_planning` | Legt eine leere Planung an, wenn es noch keine gibt |
| `export_file` | Schreibt Sicherung, Planungsdaten oder Kurs- und Schülerlisten als CSV in eine neue Datei |

- **Erst zeigen, dann speichern.** `prepare_…` speichert nichts. Der Agent nennt die Folgen, und gespeichert wird genau dieser Plan oder nichts. Hat sich die Planung inzwischen anders geändert, meldet der Server `conflict`.
- **Die Zustimmung holt das Agentenprogramm ein.** Zusammenfassung und Verlustzahlen stehen deshalb im Aufruf. Codex fragt in der Standardeinstellung vor beiden Speicherwerkzeugen, Claude Code vor Datenverlust sogar bei einer Dauerfreigabe. Wer in seinem Programm alle Nachfragen abschaltet, erlaubt dem Agenten auch das Löschen; dann bleibt nur die Sicherung.
- **Sicherung vor jedem Datenverlust:** Sie liegt in `sicherungen` im Datenordner, ihr Pfad steht in der Antwort. Scheitert sie, bleibt alles, wie es war. `prepare_restore` spielt sie wieder ein. Ist die Planungsdatei beschädigt, bleibt sie stattdessen liegen.
- Pläne liegen nur im Speicher des Servers: 30 Minuten, höchstens acht zugleich, einmal verwendbar. Kommt nach dem Speichern keine Antwort an, liefert derselbe Aufruf das Ergebnis, ohne noch einmal zu speichern. Hat ein anderes Programm genau den geplanten Stand schon hergestellt, lautet der Status `already_stored`: Dieser Aufruf hat nichts gespeichert und keine Sicherung angelegt.
- Dateien liest und schreibt der Server nur in `austausch` im Datenordner und in den Ordnern aus `--allow-dir`. Verknüpfungen lehnt er ab, Vorhandenes ersetzt er nie.
- Nach 35 Sekunden bricht ein schreibender Aufruf ab. Steht dann nicht fest, ob gespeichert wurde, meldet der Server `unclear`; der Agent darf denselben Aufruf wiederholen. Nach einem Neustart sind Pläne unbekannt; dann zeigt `get_overview`, ob der frühere Aufruf gespeichert hat.

### Verteilen

| Werkzeug | Wirkung |
| --- | --- |
| `start_allocation` | Startet eine Verteilung im Hintergrund, wenn die Periode noch kein Ergebnis hat |
| `replace_allocation` | Wie `start_allocation`, ersetzt aber das gespeicherte Ergebnis und schreibt vorher eine Sicherung |
| `get_job` | Nennt den Stand und wartet auf Wunsch bis zu 25 Sekunden auf das Ende |
| `cancel_job` | Bricht ab; ein bisheriges Ergebnis bleibt |

- Der Start antwortet sofort mit einer `job_id`. Die Verteilung rechnet im Server weiter und speichert ihr Ergebnis selbst; die Rechenzeit steht in `config.json` oder gilt als `time_budget_seconds` für einen Lauf. Es läuft immer nur eine Verteilung, auch über mehrere Programme hinweg.
- **Mit der Sitzung endet auch die Verteilung.** Gespeichert ist danach das ganze neue Ergebnis oder nichts davon. Schließt der Agent die Verbindung oder nimmt er keine Antworten mehr an, bricht der Server die Berechnung ab und schließt ein begonnenes Speichern vorher ab. Claude Code und Codex beenden ihn stattdessen sofort; dann nimmt SQLite ein angefangenes Speichern beim nächsten Öffnen zurück.
- `replace_allocation` verlangt den Namen der Periode und die Zahl der ersetzten Zuteilungen und gelöschten Schüler, damit beides in der Freigabe steht. Gelöscht werden Schüler, die nur noch in diesem Ergebnis vorkommen. Die Angaben liefert `get_results` mit `view: "replacement"`. Codex und Claude Code fragen vor dem Ersetzen nach, vor `start_allocation` fragt Codex in der Standardeinstellung nicht.
- Ändert jemand die Planung während der Berechnung, wird das Ergebnis mit `conflict` verworfen.
- Was gespeichert ist, heißt immer `saved`, auch wenn ein Abbruch dazwischenkam. Lässt sich der Ausgang nicht feststellen, heißt er `unclear`, und jede weitere Abfrage versucht es erneut.
- Aufträge kennt der Server nur bis zu seinem Neustart, die letzten 20. Kommt derselbe Start noch einmal, weil eine Antwort verloren ging, liefert er den schon laufenden oder gespeicherten Auftrag.

## Lizenzhinweise

Der Server zeigt sie nicht selbst an, weil stdout dem Protokoll gehört. Es gilt die gemeinsame Datei [rust-THIRD_PARTY_NOTICES.txt](../../licenses/rust-THIRD_PARTY_NOTICES.txt), die auch `mittagsband licenses` ausgibt. Sie liegt jedem Paket bei; wer den Server einzeln weitergibt, legt sie dazu.
