# Abnahme der Desktop-Oberfläche

Schrittliste für die Pakete T2 (Schuljahresplanung) und T4 (Datensicherung) unter Windows und macOS. Die Schritte bauen aufeinander auf. Alle Daten sind erfunden, die eigene Planung bleibt unberührt.

Unter Linux prüfen automatische [Fenstertests](../crates/mittagsband-desktop/Entwicklung.md#prüfen) dieselben Abläufe. Hier geht es um das, was nur ein echter Rechner zeigt: Dateidialoge, Datenträger, Beenden, Drucken und die Bedienung von Hand.

## Vorbereiten

1. Das Paket aus dem Entwurf eines [Releases](Entwicklung.md#release) nach der [Installationsanleitung](Installation.md) installieren.
2. Einen leeren Ordner `Probe` anlegen, dazu einen zweiten Ordner `Sicherung Größe 1` auf einem **USB-Stick**. Der Name mit Umlaut und Leerzeichen ist Absicht.
3. Mittagsband **immer mit dem Testordner** aus dem Terminal starten, sonst öffnet sich die eigene Planung:

```powershell
# Windows, im entpackten Ordner
.\mittagsband-desktop.exe --data-dir C:\voller\pfad\Probe
```

```sh
# macOS
/Applications/Mittagsband.app/Contents/MacOS/mittagsband-desktop --data-dir /voller/pfad/Probe
```

## A – Schuljahresplanung (T2)

| Nr. | Schritt | Erwartet |
| --- | --- | --- |
| A1 | Mittagsband starten | „Willkommen bei Mittagsband“ nennt den Ordner `Probe` |
| A2 | „Neue Planung beginnen“, „Erste Periode anlegen“: Name „Herbst“, Beginn `1.9.26`, Ende `29.1.27`, nur Montag, zwei Wünsche je Tag. „Anlegen“ | Die Daten werden ausgeschrieben, das Formular nennt das Schuljahr 2026/27 |
| A3 | Vier Kinder aufnehmen: Mia Sommer (Klasse 3, weiblich, Stammgruppe „Koalas“), Ben Winter (3, männlich), Emil Stein (4, männlich), Nora Feld (10, weiblich) | Alle vier stehen in der Liste und nehmen teil |
| A4 | Unter „Kurse“ Schach und Theater anlegen, je 2 Plätze am Montag | Beide stehen in der Tabelle |
| A5 | Unter „Wünsche“ für Mia, Ben und Emil Schach, dann Theater eintragen, für Nora Theater, dann Schach | „4 von 4“ |
| A6 | „Jetzt verteilen“ | Zwei Kinder in Schach, zwei in Theater, darunter Nora. „3 Plätze nach 1. Wunsch“, „1 nach weiterem Wunsch“ |
| A7 | „+ Neue Periode“: „Frühjahr“, 1.2.27 bis 30.6.27, Kurse aus „Herbst“ übernehmen | Die Periode steht im selben Schuljahr, mit beiden Kursen und ohne Wünsche |
| A8 | „+ Neue Periode“: „Herbst“, 1.9.27 bis 31.1.28 | Mittagsband schlägt die Kinder für 2027/28 vor: Mia und Ben Klasse 4, Emil Klasse 5. Nora „verlässt die Schule“ und ist nicht angekreuzt |
| A9 | Emil auf Klasse 4 stellen (Wiederholer), „Übernehmen und anlegen“ | Drei Kinder im neuen Schuljahr, Emil in Klasse 4. Unter 2026/27 stehen weiter alle vier mit den alten Klassen und der Verteilung |
| A10 | „Schuljahre verwalten“, 2027/28 löschen, in der Rückfrage erst abbrechen, dann zustimmen | Die Rückfrage nennt die Periode, zwei Kursangebote und drei Kinder, deren Namen erhalten bleiben. Nach dem Abbrechen ist alles da, nach dem Löschen nur noch 2026/27 |
| A11 | Die Periode „Frühjahr“ öffnen, „Bearbeiten“, löschen | „Herbst“ mit Verteilung bleibt |
| A12 | Mittagsband beenden und mit demselben Befehl neu starten | Derselbe Stand wie vorher |

## B – Sicherung mit echten Dateidialogen (T4)

| Nr. | Schritt | Erwartet |
| --- | --- | --- |
| B1 | „Einstellungen“, unter „Daten“ „Speichern …“, im Dateidialog abbrechen | Es entsteht keine Datei und keine Fehlermeldung |
| B2 | Noch einmal, in den Ordner `Sicherung Größe 1` auf dem Stick | Vorgeschlagen ist `Mittagsband-Sicherung-<Datum>.json`. Die Meldung nennt den richtigen Ort |
| B3 | Den Stick auswerfen, wieder anschließen, die Datei ansehen | Sie ist da und nicht leer |
| B4 | Noch einmal unter demselben Namen speichern | Der Dateidialog fragt, ob er ersetzen soll. Danach ist die Sicherung gespeichert |
| B5 | Unter eigenem Namen ohne Endung speichern, etwa `Probe 2` | Die Datei heißt `Probe 2.json` |
| B6 | Mia in „Mia Geändert“ umbenennen. „Einstellungen“, unter „Daten“ „Auswählen …“, die Datei aus B2 wählen, die Rückfrage ablehnen | Die Rückfrage stellt „Jetzt“ und „Sicherung“ gegenüber. Es bleibt bei „Mia Geändert“ |
| B7 | Dasselbe mit „Einspielen“ | Mia heißt wieder Sommer, die Verteilung ist da. Die Meldung nennt die Kopie der vorherigen Planung im Ordner `sicherungen` |
| B8 | Diese Kopie einspielen | Es steht wieder „Mia Geändert“ da |
| B9 | Eine andere Datei einspielen, etwa ein Foto oder Textdokument, das in `.json` umbenannt ist | „keine vollständige Sicherung“, nichts ändert sich |
| B10 | „Speichern …“ öffnen, den Stick abziehen, dann im Dateidialog auf den Stick speichern | Eine verständliche Meldung vom Dateidialog oder von Mittagsband, kein „gespeichert“. Mittagsband läuft weiter |
| B11 | Mittagsband beenden. Den leeren Ordner `Probe 2` anlegen und Mittagsband damit starten. „Sicherung einspielen …“ mit der Datei aus B2 | Wie auf einem neuen Rechner: Danach ist die Planung samt Verteilung da |
| B12 | Mittagsband beenden. Die Planung in `Probe 2` absichtlich beschädigen (Befehl unten), neu starten, die Sicherung aus B2 einspielen | „Die Datei ist beschädigt.“ Danach ist die Planung wieder da. Die beschädigte Datei liegt unverändert daneben |

Befehl für B12; er überschreibt die Planung, deshalb den Pfad vorher prüfen:

```powershell
# Windows
Set-Content 'C:\voller\pfad\Probe 2\mittagsband.sqlite' kaputt
```

```sh
# macOS
echo kaputt > "/voller/pfad/Probe 2/mittagsband.sqlite"
```

## C – Beenden während einer Sicherung (T4)

Eine kleine Sicherung ist sofort fertig. Damit Zeit zum Beenden bleibt, sperrt ein zweites Terminal die Planung 20 Sekunden lang. Mittagsband wartet dann etwa fünf bis acht Sekunden auf sie.

```powershell
# Windows
$f = [IO.File]::Open('C:\voller\pfad\Probe\mittagsband.sqlite', 'Open', 'ReadWrite', 'ReadWrite')
$f.Lock(0x40000000, 512); 'gesperrt'; Start-Sleep 20; $f.Close(); 'frei'
```

```sh
# macOS
printf 'BEGIN EXCLUSIVE;\n.print gesperrt\n.shell sleep 20\nCOMMIT;\n.print frei\n' | sqlite3 -bail /voller/pfad/Probe/mittagsband.sqlite
```

Erscheint statt „gesperrt“ eine Fehlermeldung, noch einmal starten.

Mittagsband wieder mit dem Ordner `Probe` starten.

| Nr. | Schritt | Erwartet |
| --- | --- | --- |
| C1 | „Speichern …“ wählen und den Dateinamen `Abbruch` eingeben, aber noch nicht bestätigen. Die Sperre starten, bestätigen und **sofort** beenden: unter Windows mit dem X des Fensters, unter macOS mit ⌘Q | Das Fenster bleibt offen und erklärt, dass es wartet. Nach etwa fünf bis acht Sekunden meldet Mittagsband, dass ein anderes Programm die Planung verwendet |
| C2 | „frei“ abwarten, Mittagsband wenn nötig neu starten | Die Planung ist unverändert. `Abbruch.json` fehlt oder lässt sich einspielen, eine halbe Datei gibt es nicht |
| C3 | Nur macOS: C1 noch einmal, aber mit „Beenden“ über das Symbol im Dock, danach C2 | Mittagsband endet nach wenigen Sekunden. Die Planung ist unverändert |
| C4 | Eine Sicherung auswählen und in der Rückfrage warten. **Erst dann** die Sperre starten, sonst scheitert schon das Auswählen. „Einspielen“ wählen und sofort beenden wie in C1. „frei“ abwarten, das Fenster schließen, falls es noch offen ist, und neu starten | Ist die Planung noch gesperrt, meldet Mittagsband, dass ein anderes Programm sie verwendet. Es steht entweder ganz der alte oder ganz der neue Stand da |
| C5 | „Speichern …“ öffnen und bei offenem Dateidialog beenden | Mittagsband lässt sich beenden, notfalls nachdem der Dateidialog geschlossen ist |

## D – Bedienung, Drucken und Darstellung

| Nr. | Schritt | Erwartet |
| --- | --- | --- |
| D1 | Einen Schüler nur mit der Tastatur aufnehmen und das Formular mit Escape schließen | Alles ist mit Tab erreichbar, die Markierung ist sichtbar |
| D2 | Das Fenster ganz klein und ganz groß ziehen | Nichts ist abgeschnitten oder überlagert |
| D3 | Oben rechts zwischen Hell und Dunkel wechseln, alle fünf Schritte und einen Dialog ansehen | Alles ist lesbar |
| D4 | In den „Einstellungen“ „System“ wählen und die Darstellung des Rechners umstellen | Mittagsband wechselt mit |
| D5 | Unter „Listen“ die Ansichten nach Kurs, Schüler und Stammgruppe drucken, auch als PDF und im dunklen Modus | Der Druck ist hell und vollständig |
| D6 | Im Ordner `Probe` die Datei `logs/mittagsband.log` ansehen | Sie enthält Vorgänge und Zeiten, aber keine Namen und keine Pfade |

## Bitte notieren

- Version von Windows oder macOS und die Version von Mittagsband
- je Zeile „ja“ oder was stattdessen geschah, am besten mit Bildschirmfoto
- Fragt macOS nach dem Zugriff auf den Stick oder einen Ordner? Was geschieht beim Ablehnen?

Danach die Testordner und die Sicherungen auf dem Stick löschen.

## Ergebnisse

| Teil | Windows/x64 | macOS/ARM64 |
| --- | --- | --- |
| A – Schuljahresplanung | abgenommen, gemeldet am 02.01.2027 | offen |
| B – Sicherung | abgenommen, gemeldet am 02.01.2027 | offen |
| C – Beenden | abgenommen, gemeldet am 02.01.2027 | offen |
| D – Bedienung, Drucken, Darstellung | abgenommen, gemeldet am 02.01.2027 | offen |

Unter Windows 11 (10.0.26300) hat der Benutzer die Teile A bis D mit dem Paket aus dem Release-Entwurf 0.1.0 ausgeführt und gemeldet, dass alles funktioniert. Der Entwurf stammt vom Stand `b06c2ca` ([Release-Lauf vom 01.01.2027](https://github.com/DonKonfetti/Mittagsband/actions/runs/53185992085)); die Prüfsumme der dort heruntergeladenen ZIP-Datei stimmt mit ihm überein, die verwendeten Programme sind bytegleich mit ihrem Inhalt. Einzelne Zeilen und Bildschirmfotos sind nicht festgehalten.

Das Betriebsprotokoll zeigte danach, dass das Einspielen bei gesperrter Planung (C4) nur einen allgemeinen internen Fehler meldete. Das ist [behoben](https://github.com/DonKonfetti/Mittagsband/pull/92). Mit dem neuen Entwurf vom Stand `bae3e4b` ([Release-Lauf vom 02.01.2027](https://github.com/DonKonfetti/Mittagsband/actions/runs/53314729063)) hat der Benutzer C1 und C4 am 02.01.2027 unter Windows wiederholt. Laut Protokoll lehnte Mittagsband das Speichern und das Einspielen nach je 7,4 Sekunden mit `database_in_use` ab; die Datenbankdatei blieb unverändert. Die übrigen Schritte sind mit diesem Entwurf nicht wiederholt.
