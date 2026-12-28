# Entwicklung des MCP-Servers

Aufbau, Prüfungen und Erprobung mit echten Agenten. Werkzeuge und Einrichtung beschreibt die [README](README.md), die Gründe für den Aufbau das [Konzept](../../docs/MCP-Agentenanbindung.md). Was für alle Crates gilt, steht unter [Entwicklung](../../docs/Entwicklung.md).

## Aufbau

| Datei | Inhalt |
| --- | --- |
| `src/tools.rs` | Namen, Beschreibungen und Zuordnung zu den Berichten des Kerns |
| `src/plans.rs` | Geprüfte Pläne zwischen Vorschau und Speichern |
| `src/jobs.rs` | Verteilungen im Hintergrund: starten, abfragen, abbrechen |
| `src/server.rs` | Protokoll mit [`rmcp`](https://github.com/modelcontextprotocol/rust-sdk), Abbruch, Zeitlimit, Betriebsprotokoll |
| `src/schema.rs` | JSON-Schemas aus den Rust-Typen, ohne Verweise und `null`; das der Operationen bleibt unter 5.000 Byte, weil Codex sonst die Beschreibungen entfernt |
| `src/stdio.rs` | stdout für das Protokoll sichern, Ende der Eingabe sofort melden |
| `guide/*.md` | Serveranweisungen und Handbuch, einkompiliert und auch als Ressourcen `mittagsband://guide/…` abrufbar |

Berichte, Operationen, Pläne, Verteilungen und Dateizugriffe stehen im Kern unter `application`. Die Kommentare an den Eingabefeldern dort liest der Agent als Beschreibung.

**stdout gehört allein dem Protokoll.** HiGHS rechnet im selben Prozess und schreibt in seltenen Fehlerfällen selbst nach stdout. Der Server sichert sich deshalb beim Start den ursprünglichen Kanal und leitet alle übrigen Ausgaben nach stderr. Dort und im [Betriebsprotokoll](../mittagsband-desktop/README.md#betriebsprotokoll) stehen weder Namen noch Eingaben, Kennungen oder Fehlertexte.

## Bauen und prüfen

```sh
cargo build --release --locked -p mittagsband-mcp
cargo test --locked -p mittagsband-mcp
```

- `src/tests.rs` führt jedes Beispiel des Handbuchs gegen den Kern aus und prüft Schemas und Längen. Ein Beispiel steht in einem Codeblock mit dem Namen der Beispieldaten; nach `→` folgt ein Ausschnitt der Antwort.
- `src/jobs_tests.rs` prüft jeden Zeitpunkt einer Verteilung mit jedem Ereignis, das dann eintreten kann, darunter Abbruch und Verbindungsende, während HiGHS rechnet.
- `tests/protocol.rs` spricht mit dem fertigen Programm in den MCP-Fassungen `2025-11-25` und `2026-07-28`: gültige Nachrichten, Abbruch, Verbindungsende, Datenschutz, keine Dateien ohne Planung, zwei Schuljahre vom leeren Bestand bis zu fertigen Wünschen, kein Datenverlust ohne eigenes Werkzeug und Sicherung, Verteilen und Ersetzen mit HiGHS, Abbruch und Ende des Programms während der Berechnung.
- `tests/stdout.rs` startet einen Server, der ununterbrochen fremde Zeilen ausgibt.

### Einrichtung

Erkennen, Eintragen, Stand und Entfernen stehen im Kern in `agents.rs`; CLI und Oberfläche zeigen nur an. Mittagsband ruft das Programm des Herstellers auf und liest den Eintrag danach zurück, bei Claude Code unmittelbar aus `.claude.json`. Die Tests ersetzen `claude` und `codex` durch Platzhalter. Mit den echten Programmen nur so versuchen, sonst ändert der Versuch die eigenen Einstellungen:

```sh
CLAUDE_CONFIG_DIR=/pfad/leer CODEX_HOME=/pfad/leer mittagsband --data-dir /pfad/planung mcp install --client codex
```

### Erweiterung für Claude Desktop

`python3 scripts/mcpb.py target/release/mittagsband-mcp` packt den gebauten Server mit den Lizenzhinweisen nach `dist/`, entpackt die Datei wieder und startet den Server daraus so, wie Claude Desktop es tut. Die Pipeline macht das auf allen drei Plattformen mit dem Server aus den Paketen. Hochgeladen wird die Datei nur für ein [Release](../../docs/Entwicklung.md#release).

### Echte Agenten

Zur Erprobung mit echten Agenten die eigenen Einstellungen nicht anfassen und erfundene Daten verwenden. Die Datei `mcp.json` enthält `{"mcpServers": {"mittagsband": {"command": "…", "args": ["--data-dir", "…"]}}}`:

```sh
claude -p "Was fehlt noch?" --strict-mcp-config --mcp-config mcp.json --setting-sources "" \
  --tools "" --allowedTools "mcp__mittagsband__*" --no-session-persistence
codex exec "Was fehlt noch?" --ignore-user-config --ephemeral --skip-git-repo-check -s read-only \
  --disable shell_tool --disable unified_exec \
  -c 'mcp_servers.mittagsband.command="…"' -c 'mcp_servers.mittagsband.args=["--data-dir","…"]'
```

`--disable …` nimmt Codex die Shell; sonst könnte es im Test an den Werkzeugen vorbei Dateien lesen. Ohne Bildschirm lehnt Codex `apply_plan`, `apply_destructive_plan` und `replace_allocation` ab. Für einen Testlauf auf erfundenen Daten gibt `-c 'mcp_servers.mittagsband.tools.apply_plan.approval_mode="approve"'` eines davon frei. Claude Code speichert mit dem Befehl oben über `apply_plan`, lehnt `apply_destructive_plan` und `replace_allocation` ohne Bildschirm aber immer ab.
