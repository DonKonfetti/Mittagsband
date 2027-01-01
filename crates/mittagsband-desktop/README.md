# Mittagsband-Desktop

Die Desktop-Oberfläche mit [Tauri](https://tauri.app/) führt in fünf Schritten durch die Planung: Schüler, Kurse, Wünsche, Verteilen, Listen. Sie verwendet denselben Kern und denselben Datenbestand wie die CLI. Den Stand führen die [Aufgabenpakete](../../docs/Aufgabenpakete.md#desktop-oberfläche). Bauen, Prüfen und Umsetzung beschreibt die [Entwicklerseite](Entwicklung.md).

**Noch nicht für echte Schülerdaten verwenden:** Die [Abnahme zu Paket T4](../../docs/Aufgabenpakete.md#desktop-oberfläche) steht noch aus.

## Umfang

- Enthalten: Perioden und Schuljahre anlegen, Schüler ins nächste Schuljahr übernehmen, Kurse als Matrix aus Kurs und Tag, Schüler und Teilnahme, Wünsche per Formular, Verteilen mit Abbruch, Listen nach Kurs, Schüler und Stammgruppe, Drucken.
- HiGHS ist eingebaut; zum Verteilen sind weder Download noch Netz nötig.
- „Über Mittagsband“ unten links nennt Version und Lizenz und öffnet auf Klick die Projektseite bei GitHub im Standardbrowser, auch ohne Planung. Lässt sich kein Browser öffnen, nennt eine Meldung die Adresse; unter Windows ist das nur eingeschränkt erkennbar.
- „Lizenzhinweise“ in diesem Dialog zeigt die Lizenztexte aller enthaltenen Rust-Pakete, der Rust-Standardbibliothek und weiterer eingebauter Teile. Systembibliotheken wie WebKitGTK stehen dort nicht, weil Mittagsband sie nicht mitliefert.
- Helle und dunkle Darstellung: Anfangs gilt die Einstellung des Rechners. Der Schalter oben rechts wechselt zwischen Hell und Dunkel, „Einstellungen“ bietet zusätzlich „System“ an. Gedruckt wird immer hell. Die Wahl steht in `config.toml` im Datenordner; ist die Datei kein gültiges TOML, bleibt sie unverändert und die Wahl gilt bis zum Schließen. Andere falsche Angaben darin bleiben stehen und stören die Darstellung nicht. Mit Beispieldaten wird sie beim Schließen verworfen.
- „Einstellungen“ unten links gliedert sich in „Darstellung“, „Daten“ und „KI-Agenten“. Unter „KI-Agenten“ trägt Mittagsband den [MCP-Server](../mittagsband-mcp/README.md) in Claude Code und Codex mit ChatGPT-Desktop ein, zeigt den Stand und entfernt ihn wieder, auch ohne Planung. Vorher stehen dort der Datenschutzhinweis und der Befehl, den Mittagsband ausführt; siehe [Anleitung](../../docs/MCP-Einrichtung.md).
- „Einstellungen“ nennt unter „Daten“ den Speicherort der Planung und öffnet den Datenordner im Dateimanager. Dort lässt sich die gesamte Planung in eine Datei sichern und wieder einspielen; die automatischen Kopien lassen sich einzeln einspielen und löschen, siehe [Sicherung](#sicherung). Mit Beispieldaten fehlt der Bereich.
- Nicht enthalten: Import und Export von Planungsdaten. Der Datenordner lässt sich nur beim Start mit `--data-dir` wählen.

## Starten

Herunterladen, Freigabe unter Windows und macOS und den ersten Start beschreibt die [Installationsanleitung](../../docs/Installation.md), den Bau aus dem Quelltext die [Entwicklerseite](Entwicklung.md#bauen).

| Aufruf | Daten |
| --- | --- |
| ohne Option | dauerhafte Planung in `.mittagsband/mittagsband.sqlite` im Benutzerverzeichnis, gemeinsam mit der CLI |
| `--data-dir ORDNER` | dauerhafte Planung in diesem Ordner |
| `--beispiele 200` | 200 erfundene Schüler in einem temporären Ordner, der beim Schließen gelöscht wird |

`mittagsband-desktop --version` gibt nur die Version aus und öffnet kein Fenster. Unter Windows erscheinen diese Ausgabe und die von `--help` nicht im Terminal, sondern nur umgeleitet in eine Datei oder ein anderes Programm; dort nennt „Über Mittagsband“ die Version.

RPM und DEB bringen einen Eintrag im Anwendungsmenü mit. Für ein selbst gebautes Programm legt ihn unter Linux `mittagsband-desktop --menueintrag` einmalig an. Ohne ihn zeigt GNOME unter Wayland beim Fensterwechsel nur ein allgemeines Symbol. Der Aufruf schreibt zwei Dateien nach `~/.local/share` und nennt sie. Sie gehen dem Eintrag aus einem Paket vor; nach dessen Installation deshalb löschen.

Beim ersten Start wird erst nach einem Klick auf „Neue Planung beginnen“ eine Planung angelegt. Wer vorher die Darstellung ändert, legt damit nur `config.toml` an. Eine beschädigte oder inkompatible Datei wird gemeldet und nicht verändert.

Eigene Daten verteilt das eingebaute HiGHS. Das Programmfenster lädt nur die eigene Oberfläche. Nur Beispieldaten nutzen ein einfaches Testverfahren mit drei Sekunden künstlicher Wartezeit. Es liefert gültige, aber nicht nachweislich beste Verteilungen.

Zum Ausprobieren mit leerem Bestand einen eigenen Ordner angeben: `mittagsband-desktop --data-dir ./probe`.

## Sicherung

- **Speichern:** Die Datei hat das Format von `mittagsband export` und lässt sich auch mit `restore` einspielen. Bevor sie ihren endgültigen Namen erhält, liest das Programm sie zurück und vergleicht sie mit dem gespeicherten Stand. Eine schon vorhandene Datei bleibt erhalten, wenn dabei etwas schiefgeht. Mehr als 32 MiB sind nicht möglich. Sie enthält Schülerdaten und ist nicht verschlüsselt. Unter Linux und macOS gibt Mittagsband sie nur für den angemeldeten Benutzer frei; auf USB-Sticks, Netzlaufwerken und in gemeinsamen Ordnern können trotzdem andere Rechte gelten. Unter Windows gelten immer die Rechte des gewählten Ordners, damit sich die Sicherung auch auf einem neuen Rechner öffnen lässt. An einem gemeinsamen Ort können andere sie also lesen.
- **Einspielen:** Das Programm prüft die Datei vollständig und zeigt ihren Umfang neben dem des gespeicherten Stands. Die Zustimmung gilt nur für diese Vorschau; wurde inzwischen etwas geändert, bricht es ab. Vor dem Ersetzen entsteht eine Kopie unter `sicherungen` im Datenordner. Das Programm überschreibt diese Kopien nicht und löscht sie nie von selbst.
- **Automatische Kopien:** „Einstellungen“ listet unter „Daten“ die Kopien aus `sicherungen` mit Datum und Anlass auf, auch die vor Änderungen durch KI-Agenten. Zuerst erscheinen die drei neuesten, ein Schalter zeigt alle. Maßgeblich ist das Änderungsdatum der Datei. Einspielen zeigt dieselbe Vorschau wie bei einer ausgewählten Datei. Gelöscht wird einzeln mit dem Papierkorb und nach einer Rückfrage. Die Kopien sind nicht verschlüsselt und können Schüler enthalten, die in der Planung schon gelöscht sind.
- **Neuer Rechner:** Auf der Startseite lässt sich statt einer neuen Planung eine Sicherung einspielen.
- **Beschädigte Planung:** Die Startseite bietet ebenfalls das Einspielen an. Die Sicherung wird dann eine neue Datei neben der alten, `mittagsband-wiederhergestellt-1.sqlite`, beim nächsten Mal mit `-2`. Auch die CLI verwendet immer die Datei mit der höchsten Nummer; mit `--db` ist weiterhin der ursprüngliche Name anzugeben. Die alte Datei und ihre Begleitdateien werden nicht ersetzt oder gelöscht. SQLite selbst kann beim Lesen aber einen offenen Speichervorgang abschließen: Es überträgt ihn in die alte Datei oder nimmt ihn zurück und entfernt danach die Begleitdateien. Schreibt ein anderes Programm noch in die alte Datei, bleibt das dort erhalten, erscheint aber nicht in der neuen Planung. Wer die alte Datei selbst repariert hat, muss die nummerierten Dateien beiseitelegen, damit sie wieder gilt.
- **Nicht beschädigt, aber nicht zu öffnen:** Eine gerade benutzte, unzugängliche oder mit einer neueren Version angelegte Planung erklärt die Startseite, bietet dafür aber kein Einspielen an.
- **Beispieldaten:** Dort gibt es keine Sicherung, weil beim Schließen alles gelöscht wird.

Unter Linux öffnet das Portal des Desktops den Dateidialog, ersatzweise `zenity`. Fehlt beides, erscheint eine Meldung.

## Betriebsprotokoll

Zur Fehlersuche schreibt das Programm nach `logs/mittagsband.log` im Datenordner. Es überträgt nichts. Der [MCP-Server](../mittagsband-mcp/README.md) schreibt nach denselben Regeln in dieselben Dateien. Ab 1 MiB beginnt eine neue Datei; die vier vorherigen heißen `mittagsband.1.log` bis `mittagsband.4.log`, ältere entfallen. Die Dateien darf nur der angemeldete Benutzer lesen; bei vorgefundenen Dateien stellt das Programm das beim ersten Eintrag her. Exporte der CLI auf die Dateinamen des Protokolls lehnt Mittagsband ab.

- **Inhalt:** Programmstart mit Version und System, Programmende, jeder Vorgang mit Dauer, Fehlercode und technischer Ursache, Abstürze mit Quelltextstelle und unerwartete Fehler der Oberfläche mit Zeile und Spalte in `app.js`. Jede Zeile beginnt mit der Prozessnummer und der Zeit in UTC. Fehlt „Programm beendet“, wurde das Programm vermutlich abgebrochen oder konnte zuletzt nicht mehr schreiben.
- **Nicht enthalten:** Meldungstexte, Eingaben, Kennungen und Pfade, denn sie können Namen enthalten. Vom Fehler bleiben nur Kennzahlen bekannter Fehlerarten und Texte, die fest im Programm stehen, von einem Absturz nur die Stelle. Ist die Ursache nur als zusammengesetzter Text bekannt, steht dort „nicht näher bekannt“; die volle Meldung erscheint dann nur auf stderr.
- **Bedeutung:** „Vorgang beendet“ gilt auch, wenn das Programm nur eine Rückfrage gestellt und noch nichts gespeichert hat.
- **Neue Planung:** Vor „Neue Planung beginnen“ oder dem Einspielen einer Sicherung bleiben Einträge im Speicher und gehen beim Schließen verloren. Bei Beispieldaten wird das Protokoll mit ihnen gelöscht.
- **Störungen:** Lässt sich das Protokoll nicht schreiben, arbeitet das Programm ohne Meldung weiter und versucht es jede Sekunde erneut. Bis dahin merkt es sich höchstens 64 KiB; weitere Einträge entfallen. Ein eigener Thread schreibt, damit weder das Fenster noch ein Vorgang darauf wartet.

## Regeln beim Planen

- **Beginn und Ende:** Ein Datum lässt sich eintippen, mit Punkten (`1.9.26`, `01.09.2026`) oder ohne (`010926`, `01092026`), oder im Kalender wählen. Ihn öffnet der Schalter im Feld oder die Pfeiltaste nach unten; Pfeiltasten wechseln den Tag, Bild auf und Bild ab den Monat, Enter übernimmt, Escape schließt. Ist das Ende noch leer, beginnt sein Kalender beim Beginn.
- **Schuljahr:** Es ergibt sich aus dem Beginn der Periode; ab dem 1. Juli zählt das neue Schuljahr. Fehlt es noch, entsteht es zusammen mit der Periode. Danach steht das Schuljahr der Periode fest; ein Beginn, der zu einem anderen gehört, wird abgelehnt.
- **Seitenleiste:** Bei mehreren Schuljahren klappt ein Klick auf das Schuljahr seine Perioden ein oder aus. Anfangs ist nur das Schuljahr der geöffneten Periode offen. Eine eingeklappte Zeile weist auf veraltete Verteilungen hin.
- **Übernahme:** Gibt es ein früheres Schuljahr, schlägt das Programm dessen Schüler mit erhöhter Klasse vor. Liegen mehrere Jahre dazwischen, steigt die Klasse entsprechend. Wer über Klasse 10 käme oder inaktiv ist, ist nicht angekreuzt.
- **Stammgruppe:** Sie ist freiwillig und gilt je Schuljahr. Das Schülerformular schlägt die Gruppen des Schuljahres vor. Sobald eine eingetragen ist, zeigt die Schülertabelle eine Spalte dafür, die Wunscherfassung nennt sie beim Schüler, und unter „Listen“ gibt es „Nach Stammgruppe“. Der Filter nach Stammgruppe steht in den Schritten „Schüler“ und „Wünsche“ beim Klassenfilter, sobald es dort eine Schülerliste gibt; ohne eingetragene Stammgruppe ist er gesperrt und zeigt „Keine Stammgruppen“. Schüler ohne Stammgruppe stehen dort am Ende. Im Druck beginnt jede Gruppe auf einer neuen Seite mit eigener Seitenzählung. Eine Änderung lässt Wünsche und Verteilungen gültig.
- **Stammgruppe im neuen Schuljahr:** Sie wird unverändert übernommen. Wer danach die Gruppe wechselt, findet sich mit beiden Filtern zusammen, etwa Klasse 4 und „Koalas“.
- **Filter bei den Wünschen:** Klasse und Stammgruppe schränken die Schülerliste ein, unabhängig von den Filtern im Schritt „Schüler“. Auch „Nur ohne Wünsche“ zählt nur die Auswahl, und „Voriger“ und „Nächster Schüler“ bleiben darin. Gehört der gezeigte Schüler nicht dazu, erscheint der erste passende ohne Wünsche, sonst der erste passende. Passt niemand, bleibt er stehen. Beim Wechsel der Periode werden die Filter aufgehoben.
- **Kurse übernehmen:** Eine neue Periode kann die Kurse einer früheren mit allen Bedingungen kopieren. Die Auswahl der Quelle setzt auch Kurstage, Wünsche je Tag und Punkte; Abweichungen davon nennt das Formular. Angebote an nicht gewählten Tagen entfallen; das Formular nennt ihre Zahl.
- **Punkte:** Der erste Wunsch zählt immer 1. Für den zweiten lassen sich 1, 3/4, 1/2 (üblich) oder 1/4 wählen, jeder weitere zählt halb so viel wie der vorige; das Formular nennt diese Werte. Bei einem Wunsch je Tag entfällt die Auswahl. Andere gespeicherte Werte, etwa aus einem Import, stehen zusätzlich in der Liste und bleiben erhalten, bis für den zweiten Wunsch etwas anderes gewählt wird; dann werden auch die weiteren neu berechnet. Ist die Periode schon verteilt, kündigt das Formular an, dass die Verteilung durch andere Punkte veraltet.
- **Verluste:** Gehen durch eine Änderung Wünsche, Kursangebote, fertige Zuteilungen oder Ausgleichswerte (Periodenmittel) verloren, nennt eine Rückfrage die Folgen, auch die danach veralteten Verteilungen anderer Perioden. Löschen fragt immer nach. Unter „Schuljahre verwalten“ wird ein Schuljahr mit allen Perioden in einem Schritt gelöscht.
- **Schüler entfernen:** Kommt ein Schüler nach dem Entfernen oder nach dem Löschen eines Schuljahres oder einer Periode nirgends mehr vor, wird er ganz gelöscht. Nur gespeicherte Verteilungsnachweise anderer Perioden halten seinen Namen noch fest. Verschwindet der letzte davon beim Neuverteilen, wird der Schüler ebenfalls gelöscht; die Rückfrage kündigt das an.
- **Gleiche Namen:** Beim Wiederaufnehmen und bei der Übernahme stehen letztes Schuljahr, Klasse, Stammgruppe, Geschlecht und Merkmale dabei, notfalls die Kennung.
- **Kursleitung:** Sie gilt für alle Perioden. Wer einen vorhandenen Kurs neu anbietet, sieht seine Leitung und einen Hinweis, wenn er sie ändert.
- **Nicht im Formular:** Varianten und Bedingungen, die keine Ja/Nein-Merkmale sind, werden angezeigt und bleiben beim Bearbeiten erhalten.
