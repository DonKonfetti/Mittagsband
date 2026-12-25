# MCP-Server

`mittagsband-mcp` lässt einen lokal installierten KI-Agenten Fragen zur Planung beantworten: Wer nimmt teil, was fehlt noch, wo liegt ein Engpass, warum hat ein Kind diesen Kurs bekommen? Der Server **liest nur**. Ändern und Verteilen folgen mit den Paketen M3 und M4, siehe [Konzept](../../docs/MCP-Agentenanbindung.md).

## Datenschutz

Der Server läuft lokal und öffnet keine Netzverbindung. **Seine Antworten gehen aber an den Anbieter des Agenten:** Namen, Klassen und auf Anforderung Stammgruppen, Geschlecht und Merkmale von Kindern. Bis die Schule geklärt hat, ob das zulässig ist, nur erfundene Daten verwenden.

## Einrichten

Der Agent startet den Server selbst; es gibt keinen Dienst und keinen Port. Eine Einrichtungshilfe folgt mit M5.

```sh
cargo build --release --locked -p mittagsband-mcp

claude mcp add --scope user mittagsband -- /pfad/mittagsband-mcp --data-dir /pfad/planung
codex mcp add mittagsband -- /pfad/mittagsband-mcp --data-dir /pfad/planung
```

`--data-dir` ist die einzige Option. Ohne sie gilt wie bei CLI und Oberfläche `.mittagsband` im Benutzerverzeichnis. Gibt es dort keine Planung, meldet der Server das und legt nichts an.

## Werkzeuge

| Werkzeug | Beantwortet |
| --- | --- |
| `get_overview` | Welche Schuljahre und Perioden gibt es, was fehlt noch? |
| `get_guide` | Datenmodell, Bedingungen, Wünsche, Punkte, Ergebnisse, Schrittfolgen |
| `find_students` | Wer passt zu Name, Klasse, Stammgruppe, Status, Merkmal oder hat keinen Wunsch? |
| `list_courses` | Welche Kurse gibt es wann, mit welchen Bedingungen, Plätzen und wie viel Nachfrage? |
| `get_wishes` | Wer wünscht sich was? |
| `get_wish_options` | Was darf ein Schüler wählen und warum anderes nicht? |
| `analyze_period` | Reichen die zulässigen Plätze, und wenn nicht, wo fehlen sie? |
| `get_results` | Kennzahlen, Kurslisten, Schülerlisten und Nachweis einer Verteilung |

- Listen kommen seitenweise: ohne Angabe 50 Einträge, höchstens 200, mit Gesamtzahl `total` und `next_cursor`. Eine Seite endet auch bei rund 40.000 Zeichen, weil Claude Code längere Antworten kürzt. Ändert sich die Planung zwischen zwei Seiten, meldet der Server `conflict`, statt Einträge zu überspringen.
- Übersicht, Analyse, Kursübersicht und Kennzahlen nennen keine Schüler. Stammgruppen, Geschlecht und Merkmale gibt es nur auf Anforderung. `get_wish_options` nennt aber als Grund die nicht erfüllte Bedingung eines Angebots; daraus lassen sich Rückschlüsse ziehen.
- Fehler kommen als Werkzeugergebnis mit `code`, `message`, `field` und einem Hinweis, damit der Agent seine Angaben berichtigen kann.
- Jeder Aufruf liest den aktuellen Stand; Oberfläche und CLI können gleichzeitig laufen. Nach 45 Sekunden endet ein Aufruf mit `time_limit`, bevor Codex ihn nach 60 abbricht. Hängt ein Zugriff des Betriebssystems, antwortet der Server nach 50 Sekunden trotzdem.
- Der Server öffnet die Planung ohne Schreibzugriff und ändert auch keine Dateirechte. Zwei Ausnahmen verlangt SQLite: Brach ein anderes Programm mitten im Speichern ab, wird dieser Vorgang vor dem Lesen zurückgenommen. Und bei einer Datenbank im WAL-Modus, den Mittagsband selbst nicht einstellt, entstehen beim Lesen die Begleitdateien `-wal` und `-shm`. Unter Windows bekämen sie die Rechte des Ordners; dort meldet der Server stattdessen `database_wal_mode`, bis die Oberfläche die Datei einmal geöffnet und umgestellt hat.

## Aufbau

| Datei | Inhalt |
| --- | --- |
| `src/tools.rs` | Namen, Beschreibungen und Zuordnung zu den Berichten des Kerns |
| `src/server.rs` | Protokoll mit [`rmcp`](https://github.com/modelcontextprotocol/rust-sdk), Abbruch, Zeitlimit, Betriebsprotokoll |
| `src/schema.rs` | JSON-Schemas aus den Rust-Typen, ohne Verweise und `null` |
| `src/stdio.rs` | stdout für das Protokoll sichern |
| `guide/*.md` | Serveranweisungen und Handbuch, einkompiliert und auch als Ressourcen `mittagsband://guide/…` abrufbar |

Die Berichte und Regeln stehen im Kern unter `application::reports`. Die Kommentare an den Abfragefeldern dort liest der Agent als Beschreibung.

**stdout gehört allein dem Protokoll.** HiGHS rechnet im selben Prozess und schreibt in seltenen Fehlerfällen selbst nach stdout. Der Server sichert sich deshalb beim Start den ursprünglichen Kanal und leitet alle übrigen Ausgaben nach stderr. Dort und im [Betriebsprotokoll](../mittagsband-desktop/README.md#betriebsprotokoll) stehen weder Namen noch Eingaben, Kennungen oder Fehlertexte.

## Prüfen

```sh
cargo test --locked -p mittagsband-mcp
```

- `src/tests.rs` führt jedes Beispiel des Handbuchs gegen den Kern aus und prüft Schemas und Längen. Ein Beispiel steht in einem Codeblock mit dem Namen der Beispieldaten; nach `→` folgt ein Ausschnitt der Antwort.
- `tests/protocol.rs` spricht mit dem fertigen Programm in den MCP-Fassungen `2025-11-25` und `2026-07-28`: gültige Nachrichten, Abbruch, Verbindungsende, Datenschutz, keine Dateien ohne Planung.
- `tests/stdout.rs` startet einen Server, der ununterbrochen fremde Zeilen ausgibt.

Zur Erprobung mit echten Agenten die eigenen Einstellungen nicht anfassen und erfundene Daten verwenden. Die Datei `mcp.json` enthält `{"mcpServers": {"mittagsband": {"command": "…", "args": ["--data-dir", "…"]}}}`:

```sh
claude -p "Was fehlt noch?" --strict-mcp-config --mcp-config mcp.json --setting-sources "" \
  --tools "" --allowedTools "mcp__mittagsband__*" --no-session-persistence
codex exec "Was fehlt noch?" --ignore-user-config --ephemeral --skip-git-repo-check -s read-only \
  -c 'mcp_servers.mittagsband.command="…"' -c 'mcp_servers.mittagsband.args=["--data-dir","…"]'
```
