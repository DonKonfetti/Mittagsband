# Abnahme der MCP-Einrichtung

Schrittliste für den Test von Paket M5 unter Windows und macOS. Dauer je Programm etwa 20 Minuten. Es werden nur erfundene Daten verwendet; die eigene Planung bleibt unberührt.

## Vorbereiten

Am einfachsten mit den Dateien aus dem Entwurf eines [Releases](Entwicklung.md#release): das `.zip` für das eigene System entpacken und die `.mcpb`-Datei für Teil B bereitlegen. Den Entwurf sieht nur, wer bei GitHub angemeldet ist und Schreibrecht hat. Dabei nach der [Installationsanleitung](Installation.md) vorgehen und notieren, wo Meldungen oder Schritte von ihr abweichen; ihre Angaben zu Windows und macOS sind auf echten Rechnern erst teilweise geprüft. Sie nennt auch die Orte der Programme.

Ohne Release auf dem Testrechner bauen; was dafür nötig ist, steht unter [Bauen und starten](Entwicklung.md#bauen-und-starten).

```sh
cargo build --release --locked -p mittagsband-cli
cargo build --release --locked -p mittagsband-mcp
cargo build --release --locked -p mittagsband-desktop
python3 scripts/mcpb.py target/release/mittagsband-mcp       # Windows: python scripts/mcpb.py target/release/mittagsband-mcp.exe
```

Danach zwei leere Ordner für die Testplanungen anlegen, etwa `Probe-ChatGPT` und `Probe-Claude`. **Die Oberfläche immer mit dem Testordner starten**, sonst wird die eigene Planung eingetragen. Bei Dateien aus dem Release statt `target/release` den Ordner der Programme angeben:

```sh
target/release/mittagsband-desktop --data-dir /voller/pfad/Probe-ChatGPT
```

## A – ChatGPT-Desktop

| Nr. | Schritt | Erwartet |
| --- | --- | --- |
| A1 | In Mittagsband „Einstellungen“ öffnen, dort „KI-Agenten“ | Datenschutzhinweis; bei „Codex und ChatGPT-Desktop“ steht „Nicht eingerichtet“ |
| A2 | „Einrichten …“, Text lesen, „Abbrechen“ | Nichts ändert sich |
| A3 | „Einrichten …“, „Einrichten“ | „Eingerichtet“; der gezeigte Befehl nannte den Testordner |
| A4 | ChatGPT-Desktop ganz beenden, neu starten, Bereich „Codex“ öffnen | Unter „Settings → MCP servers“ steht `mittagsband` |
| A5 | [Musterablauf](MCP-Einrichtung.md#musterablauf), Schritte 1 bis 7 | wie dort beschrieben |
| A6 | Mittagsband mit der Periode „Probe“ offen lassen und auf „Kurse“ stellen. Den Agenten dort einen Kurs „Garten“ am Montag mit 5 Plätzen anlegen lassen, dann ins Fenster von Mittagsband zurückwechseln | „Garten“ erscheint ohne Neustart; ein kurzer Hinweis nennt die Änderung |
| A7 | Schritt 8 des Musterablaufs | wie dort beschrieben |
| A8 | Einen Satz aus dem Musterablauf in einem normalen Chat eingeben | Notieren, ob die Werkzeuge dort erscheinen |
| A9 | In Mittagsband „Entfernen …“, ChatGPT-Desktop neu starten | „Nicht eingerichtet“; der Server ist weg |

Findet Mittagsband das Programm in A1 nicht, bitte notieren und den angezeigten Eintrag von Hand einfügen.

## B – Claude Desktop

| Nr. | Schritt | Erwartet |
| --- | --- | --- |
| B1 | Die `.mcpb`-Datei aus dem Release oder aus `dist/` wie in der [Anleitung](MCP-Einrichtung.md#claude-desktop) in die Erweiterungen von Claude Desktop ziehen | Claude Desktop zeigt Name, Beschreibung mit Datenschutzhinweis und „Ordner mit der Planung“ |
| B2 | Den Ordner `Probe-Claude` wählen und installieren | Die Erweiterung ist eingeschaltet, ohne Meldung von Windows oder macOS |
| B3 | [Musterablauf](MCP-Einrichtung.md#musterablauf), Schritte 1 bis 8 | wie dort beschrieben |
| B4 | In Schritt 5 bis 8 auf die Nachfragen achten | Notieren, bei welchen Werkzeugen Claude Desktop fragt und ob „immer erlauben“ angeboten wird |
| B5 | Den Ordner in den Einstellungen der Erweiterung leeren, Claude Desktop neu starten, nur Schritt 1 | Der Server startet mit dem üblichen Ordner. **Nur auf einem Rechner ohne echte Planung ausführen**, sonst überspringen |
| B6 | Die Erweiterung entfernen | Der Server ist weg, `Probe-Claude` bleibt |

## Bitte notieren

- Version von Windows oder macOS und des KI-Programms
- je Zeile „ja“ oder was stattdessen geschah, am besten mit Bildschirmfoto
- Meldungen von Windows (SmartScreen, Smart App Control) oder macOS (Gatekeeper)
- ob ein Aufruf an falschen Angaben scheiterte und der Agent es noch einmal versuchte

Danach die Testordner löschen.

## Ergebnisse

| Programm | System | Stand |
| --- | --- | --- |
| Claude Code | Linux/x64 | [erprobt am 27.12.2026](MCP-Agentenanbindung.md#erprobt-am-27122026-m5) |
| Codex CLI | Linux/x64 | [erprobt am 27.12.2026](MCP-Agentenanbindung.md#erprobt-am-27122026-m5) |
| Claude Code: CLI und Code-Bereich der App | Windows/x64 | Server verfügbar, geprüft am 28.12.2026; Musterablauf nicht dokumentiert |
| Codex CLI | Windows/x64 | erfolgreich getestet am 28.12.2026; Musterablauf nicht dokumentiert |
| ChatGPT-Desktop | Windows/x64 | Teil A abgenommen am 28.12.2026 |
| Claude Desktop | Windows/x64 | Teil B abgenommen am 28.12.2026 |
| Claude Code: Code-Bereich der App | macOS/ARM64 | erfolgreich getestet, gemeldet am 30.12.2026 |
| ChatGPT-Desktop | macOS/ARM64 | Musterablauf und Entfernen erfolgreich, gemeldet am 30.12.2026 |
| Claude Desktop | macOS/ARM64 | Musterablauf mit der Erweiterung erfolgreich, gemeldet am 30.12.2026 |

Unter Windows hat der Benutzer alle Schritte der Teile A und B je einmal mit den Dateien aus dem Release-Entwurf 0.1.0 erfolgreich ausgeführt, ohne Abweichungen zu melden. In ChatGPT-Desktop erschienen die Werkzeuge auch im normalen Chat (A8). Die Erweiterung für Claude Desktop wurde per Drag and Drop installiert (B1). Bei welchen Werkzeugen Claude Desktop nachfragt (B4), ist nicht einzeln festgehalten.

Installiert waren Windows 11 (10.0.26300), Claude Desktop 20.3155.2.0, ChatGPT-Desktop 26.1218.14179.0 (Paket `OpenAI.Codex`), Codex CLI 0.180.0 und Claude Code 2.1.358.

Unter macOS 27.3 hat der Benutzer den Musterablauf mit beiden Apps erfolgreich ausgeführt, und zwar in allen Bereichen: in Claude im Code-Bereich und mit der Erweiterung im normalen Chat, in ChatGPT-Desktop im Bereich „Codex“ und im normalen Chat (A8). Auch das Entfernen der Registrierung hat er getestet. Änderungen des Agenten erschienen in der geöffneten Oberfläche ohne Neustart (A6). Installiert waren Claude für Mac 20.10192.1 und ChatGPT-Desktop 26.1218.102019. Das Ordnerfeld der Erweiterung war leer, der Server lief also mit dem üblichen Ordner (B5). Bei welchen Werkzeugen Claude Desktop nachfragt (B4), ist auch hier nicht festgehalten.

- macOS verhinderte den ersten Start von Mittagsband. Nach der Freigabe in den Systemeinstellungen startete die App.
- Aus einem Ordner unter `~/Documents` gestartet, ließ sich der Server nicht eintragen, nach dem Kopieren der App nach `~/Applications` schon. Mittagsband meldete nach Erinnerung des Benutzers, dass macOS es aus einem vorübergehenden Ordner ausführt; dort lehnt es die Einrichtung absichtlich ab.
