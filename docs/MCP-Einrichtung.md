# KI-Agenten einrichten

Ein KI-Programm auf Ihrem Rechner kann die Planung in Mittagsband auswerten, ändern und verteilen. Dazu startet es den MCP-Server von Mittagsband. Diese Anleitung zeigt, wie Sie ihn eintragen, ausprobieren und wieder entfernen. Alle Werkzeuge und Optionen beschreibt die [README des Servers](../crates/mittagsband-mcp/README.md).

## Datenschutz

**Der Agent überträgt, was er aus der Planung liest, an seinen Anbieter:** Namen, Klassen, Stammgruppen, Geschlecht und Merkmale von Kindern. Ob das zulässig ist, muss die Schule vorher klären, auch Vertrag, Speicherdauer und Nutzung zum Training. **Bis dahin nur erfundene Daten verwenden.**

Der Server selbst öffnet keine Netzverbindung.

## Welches Programm?

| Programm | Einrichtung |
| --- | --- |
| Claude Code: CLI und Code-Bereich der Claude-App | in Mittagsband oder mit der CLI; ein Eintrag gilt für beide |
| Codex: CLI, IDE-Erweiterung und ChatGPT-Desktop | in Mittagsband oder mit der CLI; ein Eintrag gilt für alle drei |
| Claude Desktop: normaler Chat (Windows, macOS) | eigene Erweiterung, Datei mit der Endung `.mcpb` |

ChatGPT und Claude im Browser können den Server nicht starten.

`mittagsband`, `mittagsband-desktop` und `mittagsband-mcp` müssen im selben Ordner liegen. Der Agent merkt sich diesen Ort: Nach dem Verschieben neu einrichten. Unter macOS gehört die App in den Ordner „Programme“. Wo die Programme auf Ihrem System liegen, steht in der [Installationsanleitung](Installation.md#cli-und-mcp-server-finden).

## Einrichten in Mittagsband

1. Links unten „Einstellungen“ öffnen und „KI-Agenten“ wählen.
2. Beim gewünschten Programm „Einrichten …“ wählen.
3. Mittagsband zeigt den Befehl, den es ausführt. Mit „Einrichten“ zustimmen.
4. Das KI-Programm neu starten.

Eingetragen wird die Planung, die gerade geöffnet ist. Mit Beispieldaten geht das nicht, weil sie beim Schließen gelöscht werden.

## Einrichten mit der CLI

```sh
mittagsband mcp status
mittagsband mcp install --client claude-code   # oder codex
mittagsband mcp uninstall --client claude-code
```

- **Andere Planung:** `--data-dir` steht vor dem Befehl, etwa `mittagsband --data-dir ./probe mcp install --client codex`.
- **Austauschordner:** Der Agent liest und schreibt Dateien nur im Ordner `austausch` neben der Planung. `--allow-dir /voller/pfad` erlaubt einen weiteren Ordner und lässt sich wiederholen. Wer neu einrichtet und die Option weglässt, behält die bisherigen.
- **Nur ansehen:** `--dry-run` zeigt die Befehle, ohne sie auszuführen. `--yes` überspringt die Rückfrage.
- **Skripte:** `status --json` gibt den Stand maschinenlesbar aus.

Mittagsband ändert die Einstellungen des KI-Programms nicht selbst, sondern ruft dessen eigenes Programm auf (`claude` oder `codex`). Findet es das nicht, zeigt es den fertigen Eintrag und die Datei, in die er gehört.

Wird ein vorhandener Eintrag ersetzt, können dort gespeicherte Freigaben und Zeitlimits entfallen. Scheitert das Ersetzen in Claude Code, versucht Mittagsband, den alten Eintrag wiederherzustellen, und meldet, ob das gelang. Aus einer laufenden Sitzung von Claude Code heraus geht es nicht.

## Claude Desktop

Die Erweiterung ist für den normalen Chat gedacht. Der Code-Bereich der App verwendet in lokalen Sitzungen den Eintrag von Claude Code und braucht sie nicht.

1. Die Datei `Mittagsband-…-windows-x64.mcpb` oder `Mittagsband-…-macos-arm64.mcpb` von der [Release-Seite](https://github.com/DonKonfetti/Mittagsband/releases) laden. Nicht entpacken oder umbenennen.
2. In Claude Desktop „Einstellungen → Desktop-App“ öffnen und „Erweiterungen verwalten“ wählen. In älteren Versionen liegen die Erweiterungen direkt unter „Einstellungen → Erweiterungen“.
3. Die Datei in dieses Fenster ziehen.
4. Installieren. Den „Ordner mit der Planung“ leer lassen, dann gilt wie sonst `.mittagsband` im Benutzerverzeichnis.
5. Die Erweiterung einschalten, falls sie es nicht schon ist.

Die Erweiterung enthält den Server. Nach einer neuen Version von Mittagsband auch sie erneuern: Passt ihr Stand nicht zur Datenbank, weist der Server sie ab und ändert nichts.

Die Datei selbst bauen: `cargo build --release --locked -p mittagsband-mcp`, danach `python3 scripts/mcpb.py target/release/mittagsband-mcp` (Windows: `mittagsband-mcp.exe`). Sie liegt dann in `dist/`.

## Freigaben

In der üblichen Einstellung fragen die KI-Programme nach, bevor sie etwas überschreiben, löschen oder eine Verteilung ersetzen. Schalten Sie diese Nachfragen nicht ab: Sonst speichert der Agent ohne Ihre Zustimmung. **Lesen Sie die Anfrage, bevor Sie zustimmen:** Sie nennt, was sich ändert und was verloren geht. Geben Sie `apply_destructive_plan` und `replace_allocation` nicht dauerhaft frei; das eine löscht Daten, das andere ersetzt eine Verteilung. Vor beiden legt der Server eine Sicherung im Ordner `sicherungen` neben der Planung an. Einspielen lässt sie sich in Mittagsband unter „Einstellungen“ bei „Daten“.

## Musterablauf

Acht erfundene Kinder, drei Kurse, ein Ergebnis zum Nachrechnen. Vorher einen leeren Ordner für die Planung eintragen, damit die eigene unberührt bleibt. Die Sätze nacheinander eingeben:

1. > Was steht in meiner Mittagsband-Planung?

   Es gibt noch keine Planung. Der Agent legt keine ungefragt an.

2. > Leg in Mittagsband eine neue Planung an, alles erfunden. Schuljahr 2026/27 mit acht Kindern. Klasse 3: Mia Sommer (w), Ben Winter (m), Lina Herbst (w), Tom Berg (m). Klasse 4: Mia Sommer (w), Emil Stein (m), Nora Feld (w), Jan Bach (m). Dazu die Periode „Probe“ vom 1. Februar bis 30. April 2027, nur montags, bis zu zwei Wünsche je Kind mit 1 und 0,5 Punkten. Kurse am Montag: Schach mit 3 Plätzen nur für Klasse 4, Theater mit 3 Plätzen, Fußball mit 4 Plätzen. Die Wünsche nenne ich dir danach. Ich bin einverstanden, speichere es.

   Acht Kinder, drei Kurse, zehn Plätze, noch keine Wünsche.

3. > Trag in Mittagsband diese Wünsche für die Periode „Probe“ ein: Mia Sommer: Theater, Fußball. Ben Winter: Fußball, Theater. Lina Herbst: Teater, Fußball. Tom Berg: Theater, Fußball. Emil Stein: Schach, Fußball. Nora Feld: Schach, Theater. Jan Bach: Schach, Fußball. Speichere, was eindeutig ist, und frag nach dem Rest.

   Der Agent speichert die eindeutigen Listen und fragt, welche Mia Sommer gemeint ist. Den Schreibfehler „Teater“ löst er auf und nennt ihn, oder er fragt auch danach.

4. > Die eben genannte Mia Sommer mit Theater, Fußball ist die aus Klasse 3. Die Mia aus Klasse 4 wünscht sich Fußball, dann Schach. Mit „Teater“ bei Lina Herbst war Theater gemeint. Bitte in Mittagsband für die Periode „Probe“ eintragen und speichern.

   Jetzt haben alle acht Wünsche.

5. > Verteile in Mittagsband die Periode „Probe“ und zeig mir, wer in welchem Kurs ist.

   Alle erhalten ihren ersten Wunsch, zusammen 8 Punkte. Schach: Emil, Nora, Jan. Theater: Mia (Klasse 3), Lina, Tom. Fußball: Ben, Mia (Klasse 4).

6. > Schach hat in der Periode „Probe“ nur noch 2 Plätze. Ändere das in Mittagsband und verteile danach neu. Die bisherige Verteilung darf ersetzt werden.

   Das KI-Programm fragt vor dem Ersetzen nach. Danach sind es 7,5 Punkte: Entweder Emil oder Jan ist in Fußball, alles andere bleibt. Beides ist gleich gut.

7. > Schreib die Kurslisten der Periode „Probe“ aus Mittagsband in eine CSV-Datei.

   Die Datei liegt im Ordner `austausch` neben der Planung.

8. > Lösche in Mittagsband die Periode „Probe“.

   Der Agent nennt die Verluste und fragt, im Chat oder gleich mit der Freigabe. **Einmal ablehnen:** Die Periode bleibt. Danach im Chat und bei der Freigabe zustimmen: Sie ist weg, und unter `sicherungen` liegt der Stand davor.

## Wenn etwas nicht klappt

| Anzeichen | Abhilfe |
| --- | --- |
| „Der MCP-Server fehlt“ | `mittagsband-mcp` in den genannten Ordner legen, am einfachsten das ganze Paket neu entpacken. |
| „macOS führt Mittagsband gerade aus einem vorübergehenden Ordner aus“ | Mittagsband beenden, die App im Finder in den Ordner „Programme“ ziehen und dort neu starten. |
| „Eingetragen ist ein anderes Programm“ oder „mit anderen Angaben“ | „Neu einrichten …“ trägt dieses Mittagsband und die geöffnete Planung ein. |
| „Auf diesem Rechner nicht gefunden“, obwohl installiert | Den angezeigten Eintrag von Hand einfügen. |
| Der Agent kennt Mittagsband nicht | Das KI-Programm ganz beenden und neu starten. In Claude Code zeigt `/mcp` die Verbindung. |
| Claude Desktop nimmt die `.mcpb`-Datei beim Hochladen von Plugins nicht an | Sie ist eine Erweiterung, kein Plugin; Umbenennen in `.zip` hilft nicht. Wie [oben](#claude-desktop) beschrieben installieren. |
| ChatGPT-Desktop zeigt die Werkzeuge im Chat nicht | Den Bereich „Codex“ verwenden. In normalen Chats erscheinen lokale Server möglicherweise nicht ([bekannter Fehler](https://github.com/openai/codex/issues/38162)). |
| Windows oder macOS blockiert den Server | Er ist nicht mit einem Zertifikat des Herstellers signiert. Wie Sie ihn freigeben, steht in der [Installationsanleitung](Installation.md#warum-windows-und-macos-warnen). Auf verwalteten Schulrechnern entscheidet die Verwaltung. |
