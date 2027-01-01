# Mittagsband installieren

Diese Anleitung zeigt, wie Sie Mittagsband herunterladen, beim ersten Start freigeben, aktualisieren und wieder entfernen.

**Die bisherigen Versionen sind Vorabversionen zum Testen. Verwenden Sie nur erfundene Daten.** Eine spätere Version kann Planungen und Sicherungen daraus möglicherweise nicht mehr öffnen.

## Herunterladen

Die Pakete stehen auf der [Release-Seite](https://github.com/DonKonfetti/Mittagsband/releases). Jedes enthält alle drei Programme: die Desktop-Oberfläche, die CLI und den MCP-Server für KI-Agenten.

| System | Datei | Voraussetzung |
| --- | --- | --- |
| Windows, 64 Bit (x64) | `Mittagsband-…-windows-x64.zip` | WebView2 von Microsoft; in Windows 11 enthalten, unter Windows 10 fast immer vorhanden |
| Mac mit Apple-Chip | `Mittagsband-…-macos-arm64.zip` | macOS 11 oder neuer; Macs mit Intel-Prozessor werden nicht unterstützt |
| Fedora, 64 Bit (x64) | `Mittagsband-…-linux-x64.rpm` | geprüft mit Fedora 45 |
| Ubuntu und Debian, 64 Bit (x64) | `Mittagsband-…-linux-x64.deb` | Ubuntu 22.04 oder neuer, Debian 12 oder neuer; geprüft mit Ubuntu 22.04 |

Die Dateien mit der Endung `.mcpb` brauchen Sie nur für Claude Desktop, siehe [KI-Agenten einrichten](MCP-Einrichtung.md#claude-desktop).

Laden Sie Mittagsband nur von dieser Seite. Ob eine Datei unverändert angekommen ist, zeigt ihre [Prüfsumme](#prüfsumme-vergleichen). Wer es genauer wissen will, kann auch ihre [Herkunft prüfen](#herkunft-prüfen).

## Warum Windows und macOS warnen

Mittagsband ist nicht mit einem kostenpflichtigen Zertifikat von Microsoft oder Apple signiert. Beide Systeme kennen den Herausgeber deshalb nicht und warnen beim ersten Start oder blockieren ihn. Das sagt nichts darüber, ob die Datei schädlich ist. Geben Sie nur eine Datei frei, die Sie selbst von der Release-Seite geladen haben.

**Auf verwalteten Schulrechnern entscheidet die Verwaltung.** Fehlt die Möglichkeit zur Freigabe, wenden Sie sich an die Person, die Ihre Rechner betreut, und umgehen Sie die Sperre nicht.

Der Wortlaut der Meldungen kann je nach Version des Systems abweichen.

## Windows

1. Die ZIP-Datei mit der rechten Maustaste anklicken und „Alle extrahieren …“ wählen. Direkt aus der ZIP-Datei heraus funktioniert Mittagsband nicht vollständig.
2. Den entpackten Ordner dorthin verschieben, wo er bleiben soll, etwa in Ihr Benutzerverzeichnis. Die Programme müssen zusammen in diesem Ordner liegen.
3. `mittagsband-desktop.exe` doppelklicken.
4. Meldet Windows „Der Computer wurde durch Windows geschützt“, auf „Weitere Informationen“ und dann auf „Trotzdem ausführen“ klicken.

Eine Installation ist nicht nötig. Für einen schnelleren Start können Sie eine Verknüpfung zu `mittagsband-desktop.exe` anlegen.

**Smart App Control:** Unter Windows 11 kann diese Funktion das Programm ohne „Trotzdem ausführen“ blockieren. Für einzelne Programme gibt es [laut Microsoft keine Ausnahme](https://support.microsoft.com/de-de/windows/smart-app-control-frequently-asked-questions-285ea03d-fa88-4d56-882e-6698afdb7003). Schalten Sie den Schutz nicht allein für Mittagsband ab: Er gilt für den ganzen Rechner. Verwenden Sie dann einen anderen Rechner.

**WebView2 fehlt:** Mittagsband meldet das beim Start. Die [Laufzeit von Microsoft](https://developer.microsoft.com/de-de/microsoft-edge/webview2/) lässt sich nachinstallieren.

## macOS

1. Die ZIP-Datei doppelklicken. Safari entpackt sie möglicherweise schon beim Laden.
2. Die App `Mittagsband` vor dem ersten Start im Finder in den Ordner „Programme“ ziehen. Dort gehört sie hin: Nur von einem festen Ort aus lassen sich KI-Agenten einrichten.
3. Die App doppelklicken. macOS blockiert sie. Die Meldung mit „Fertig“ schließen, nicht mit „In den Papierkorb“.
4. „Systemeinstellungen → Datenschutz & Sicherheit“ öffnen und nach unten zu „Sicherheit“ blättern. Dort bei Mittagsband auf „Dennoch öffnen“ klicken. Die Taste ist nach dem Startversuch [etwa eine Stunde lang](https://support.apple.com/de-de/guide/mac-help/mh40616/mac) da; danach die App noch einmal starten.
5. Mit dem Anmeldepasswort bestätigen und „Öffnen“ wählen.

Danach startet die App wie jede andere. Nach einer Aktualisierung kann die Freigabe erneut nötig sein. Blockiert macOS später auch die CLI oder den MCP-Server, lassen sie sich an derselben Stelle freigeben.

## Linux

Im Ordner mit der geladenen Datei ein Terminal öffnen und den genauen Dateinamen einsetzen. Das `./` davor ist nötig.

```sh
sudo dnf install ./Mittagsband-0.1.0-linux-x64.rpm   # Fedora
sudo apt install ./Mittagsband-0.1.0-linux-x64.deb   # Ubuntu, Debian
```

Fehlende Bibliotheken installiert die Paketverwaltung mit. Danach steht „Mittagsband“ im Anwendungsmenü.

## Erster Start

Mittagsband legt erst nach einem Klick auf „Neue Planung beginnen“ etwas an. Die Planung liegt dann im Ordner `.mittagsband` in Ihrem Benutzerverzeichnis, getrennt vom Programm:

| System | Ordner |
| --- | --- |
| Windows | `%USERPROFILE%\.mittagsband` |
| macOS, Linux | `~/.mittagsband` |

Zum Ausprobieren mit 200 erfundenen Kindern die Oberfläche im Terminal mit `--beispiele 200` starten. Diese Daten werden beim Schließen gelöscht.

## CLI und MCP-Server finden

| System | CLI | MCP-Server |
| --- | --- | --- |
| Windows | `mittagsband.exe` im entpackten Ordner | `mittagsband-mcp.exe` im entpackten Ordner |
| macOS | `/Applications/Mittagsband.app/Contents/MacOS/mittagsband` | `/Applications/Mittagsband.app/Contents/MacOS/mittagsband-mcp` |
| Linux | `/usr/bin/mittagsband` | `/usr/bin/mittagsband-mcp` |

Unter Linux genügt im Terminal `mittagsband help`. Unter Windows und macOS gehört der Ort dazu:

```powershell
# Windows: im entpackten Ordner ein Terminal öffnen (Rechtsklick → „In Terminal öffnen“)
.\mittagsband.exe help
```

```sh
# macOS
/Applications/Mittagsband.app/Contents/MacOS/mittagsband help

# Kürzer: einmal eintragen und ein neues Terminal öffnen, danach genügt „mittagsband help“
echo 'alias mittagsband=/Applications/Mittagsband.app/Contents/MacOS/mittagsband' >> ~/.zshrc
```

Alle Befehle beschreibt das [CLI-Handbuch](CLI-Schuljahre.md). Es schreibt überall kurz `mittagsband`.

Den MCP-Server starten Sie nicht selbst, das macht das KI-Programm. Am einfachsten trägt ihn die Oberfläche unter „Einstellungen → KI-Agenten“ ein, siehe [KI-Agenten einrichten](MCP-Einrichtung.md). Den Pfad aus der Tabelle brauchen Sie nur für einen Eintrag von Hand.

## Prüfsumme vergleichen

Die Datei `SHA256SUMS` auf der Release-Seite nennt zu jeder Datei eine Prüfsumme. Den passenden Befehl im Ordner mit den geladenen Dateien ausführen und den genauen Dateinamen einsetzen:

```powershell
# Windows; Groß- und Kleinschreibung der Prüfsumme spielt keine Rolle
Get-FileHash .\Mittagsband-0.1.0-windows-x64.zip
```

```sh
shasum -a 256 Mittagsband-0.1.0-macos-arm64.zip   # macOS
sha256sum --ignore-missing --check SHA256SUMS     # Linux, mit SHA256SUMS im selben Ordner
```

Stimmt der Wert nicht mit der Zeile in `SHA256SUMS` überein, die Datei löschen und neu laden.

## Herkunft prüfen

Das ist freiwillig; für die Installation genügt die Prüfsumme. Die folgenden Befehle brauchen eine aktuelle [GitHub CLI](https://cli.github.com) und ein GitHub-Konto, mit dem Sie sich einmal über `gh auth login` anmelden. Im Ordner mit der geladenen Datei ausführen, mit der Version und dem genauen Dateinamen:

```sh
gh attestation verify Mittagsband-0.1.0-windows-x64.zip -R DonKonfetti/Mittagsband
gh release verify-asset v0.1.0 Mittagsband-0.1.0-windows-x64.zip -R DonKonfetti/Mittagsband
```

Der erste Befehl prüft, ob die Datei aus dem Repository von Mittagsband stammt, der zweite, ob sie unverändert zum veröffentlichten Release gehört. Beide melden bei Erfolg „Verification succeeded“. Scheitert einer, obwohl Anmeldung und Internetverbindung in Ordnung sind, die Datei nicht verwenden.

Diese Bestätigungen ersetzen keine Signatur mit einem Zertifikat. Windows und macOS [warnen](#warum-windows-und-macos-warnen) trotzdem.

## Aktualisieren

Mittagsband sucht nicht selbst nach neuen Versionen.

1. In der Oberfläche unter „Einstellungen → Daten“ eine Sicherung speichern.
2. Mittagsband und alle KI-Programme schließen, die es verwenden.
3. Die neue Version an denselben Ort bringen: unter Windows den Inhalt des Ordners ersetzen, unter macOS die App in „Programme“ ersetzen, unter Linux den Installationsbefehl mit der neuen Datei ausführen.
4. Für Claude Desktop auch die neue `.mcpb`-Datei installieren.

Die Planung bleibt erhalten. Liegt das Programm danach an einem anderen Ort, die KI-Agenten [neu einrichten](MCP-Einrichtung.md#einrichten-in-mittagsband).

Meldet die neue Version, dass sie die Planung nicht öffnen kann, hat sie nichts daran verändert. Mit der bisherigen Version lässt sie sich weiter öffnen.

## Entfernen

1. Eingerichtete KI-Agenten zuerst in Mittagsband unter „Einstellungen → KI-Agenten“ mit „Entfernen …“ austragen, in Claude Desktop die Erweiterung entfernen.
2. Das Programm löschen: unter Windows den entpackten Ordner, unter macOS die App in „Programme“. Unter Linux `sudo dnf remove mittagsband` oder `sudo apt remove mittagsband`.

**Die Planung bleibt dabei erhalten.** Sie enthält Schülerdaten und ist nicht verschlüsselt. Soll auch sie weg, den Ordner `.mittagsband` löschen. Darin liegen auch die automatischen Sicherungen; einzeln löschen lassen sie sich in Mittagsband unter „Einstellungen → Daten“. Selbst gespeicherte Sicherungen und Exporte liegen dort, wo Sie sie abgelegt haben.
