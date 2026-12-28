# Mittagsband-Desktop

Die Desktop-Oberfläche mit [Tauri](https://tauri.app/) führt in fünf Schritten durch die Planung: Schüler, Kurse, Wünsche, Verteilen, Listen. Sie verwendet denselben Kern und denselben Datenbestand wie die CLI. Den Stand führen die [Aufgabenpakete](../../docs/Aufgabenpakete.md#desktop-oberfläche).

**Noch nicht für echte Schülerdaten verwenden:** Die [Abnahme zu Paket T4](../../docs/Aufgabenpakete.md#desktop-oberfläche) steht noch aus.

## Umfang

- Enthalten: Perioden und Schuljahre anlegen, Schüler ins nächste Schuljahr übernehmen, Kurse als Matrix aus Kurs und Tag, Schüler und Teilnahme, Wünsche per Formular, Verteilen mit Abbruch, Listen nach Kurs, Schüler und Stammgruppe, Drucken.
- HiGHS ist eingebaut; zum Verteilen sind weder Download noch Netz nötig.
- „Daten sichern“ speichert die gesamte Planung in eine Datei und spielt sie wieder ein.
- „Über Mittagsband“ unten links nennt Version und Lizenz und öffnet auf Klick die Projektseite bei GitHub im Standardbrowser, auch ohne Planung. Lässt sich kein Browser öffnen, nennt eine Meldung die Adresse; unter Windows ist das nur eingeschränkt erkennbar.
- „Lizenzhinweise“ in diesem Dialog zeigt die Lizenztexte aller enthaltenen Rust-Pakete, der Rust-Standardbibliothek und weiterer eingebauter Teile. Systembibliotheken wie WebKitGTK stehen dort nicht, weil Mittagsband sie nicht mitliefert.
- „Einstellungen“ unten links trägt den [MCP-Server](../mittagsband-mcp/README.md) in Claude Code und Codex mit ChatGPT-Desktop ein, zeigt den Stand und entfernt ihn wieder, auch ohne Planung. Vorher stehen dort der Datenschutzhinweis und der Befehl, den Mittagsband ausführt; siehe [Anleitung](../../docs/MCP-Einrichtung.md).
- Nicht enthalten: weitere Einstellungen, Import und Export.

## Starten

| Aufruf | Daten |
| --- | --- |
| ohne Option | dauerhafte Planung in `.mittagsband/mittagsband.sqlite` im Benutzerverzeichnis, gemeinsam mit der CLI |
| `--data-dir ORDNER` | dauerhafte Planung in diesem Ordner |
| `--beispiele 200` | 200 erfundene Schüler in einem temporären Ordner, der beim Schließen gelöscht wird |

RPM und DEB bringen einen Eintrag im Anwendungsmenü mit. Für ein selbst gebautes Programm legt ihn unter Linux `mittagsband-desktop --menueintrag` einmalig an. Ohne ihn zeigt GNOME unter Wayland beim Fensterwechsel nur ein allgemeines Symbol. Der Aufruf schreibt zwei Dateien nach `~/.local/share` und nennt sie. Sie gehen dem Eintrag aus einem Paket vor; nach dessen Installation deshalb löschen.

Beim ersten Start wird erst nach einem Klick auf „Neue Planung beginnen“ etwas angelegt. Eine beschädigte oder inkompatible Datei wird gemeldet und nicht verändert.

Eigene Daten verteilt das eingebaute HiGHS. Das Programmfenster lädt nur die eigene Oberfläche. Nur Beispieldaten nutzen ein einfaches Testverfahren mit drei Sekunden künstlicher Wartezeit. Es liefert gültige, aber nicht nachweislich beste Verteilungen.

Zum Ausprobieren mit leerem Bestand einen eigenen Ordner angeben: `mittagsband-desktop --data-dir ./probe`.

## Sicherung

- **Speichern:** Die Datei hat das Format von `mittagsband export` und lässt sich auch mit `restore` einspielen. Bevor sie ihren endgültigen Namen erhält, liest das Programm sie zurück und vergleicht sie mit dem gespeicherten Stand. Eine schon vorhandene Datei bleibt erhalten, wenn dabei etwas schiefgeht. Mehr als 32 MiB sind nicht möglich. Sie enthält Schülerdaten und ist nicht verschlüsselt.
- **Einspielen:** Das Programm prüft die Datei vollständig und zeigt ihren Umfang neben dem des gespeicherten Stands. Die Zustimmung gilt nur für diese Vorschau; wurde inzwischen etwas geändert, bricht es ab. Vor dem Ersetzen entsteht eine Kopie unter `sicherungen` im Datenordner. Das Programm überschreibt und löscht diese Kopien nicht.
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

- **Schuljahr:** Es ergibt sich aus dem Beginn der Periode; ab dem 1. Juli zählt das neue Schuljahr. Fehlt es noch, entsteht es zusammen mit der Periode. Danach steht das Schuljahr der Periode fest; ein Beginn, der zu einem anderen gehört, wird abgelehnt.
- **Übernahme:** Gibt es ein früheres Schuljahr, schlägt das Programm dessen Schüler mit erhöhter Klasse vor. Liegen mehrere Jahre dazwischen, steigt die Klasse entsprechend. Wer über Klasse 10 käme oder inaktiv ist, ist nicht angekreuzt.
- **Stammgruppe:** Sie ist freiwillig und gilt je Schuljahr. Das Schülerformular schlägt die Gruppen des Schuljahres vor. Sobald eine eingetragen ist, zeigt die Schülertabelle eine Spalte und einen Filter dafür, und unter „Listen“ gibt es „Nach Stammgruppe“. Schüler ohne Stammgruppe stehen dort am Ende. Im Druck beginnt jede Gruppe auf einer neuen Seite mit eigener Seitenzählung. Eine Änderung lässt Wünsche und Verteilungen gültig.
- **Stammgruppe im neuen Schuljahr:** Sie wird unverändert übernommen. Wer danach die Gruppe wechselt, findet sich mit beiden Filtern zusammen, etwa Klasse 4 und „Koalas“.
- **Kurse übernehmen:** Eine neue Periode kann die Kurse einer früheren mit allen Bedingungen kopieren. Die Auswahl der Quelle setzt auch Kurstage und Wünsche je Tag; Abweichungen davon nennt das Formular. Angebote an nicht gewählten Tagen entfallen; das Formular nennt ihre Zahl.
- **Wünsche je Tag:** Der erste Wunsch zählt 1, jeder weitere halb so viel wie der vorige. Vorhandene andere Punktewerte bleiben erhalten.
- **Verluste:** Gehen durch eine Änderung Wünsche, Kursangebote, fertige Zuteilungen oder Ausgleichswerte (Periodenmittel) verloren, nennt eine Rückfrage die Folgen, auch die danach veralteten Verteilungen anderer Perioden. Löschen fragt immer nach. Unter „Schuljahre verwalten“ wird ein Schuljahr mit allen Perioden in einem Schritt gelöscht.
- **Schüler entfernen:** Kommt ein Schüler nach dem Entfernen oder nach dem Löschen eines Schuljahres oder einer Periode nirgends mehr vor, wird er ganz gelöscht. Nur gespeicherte Verteilungsnachweise anderer Perioden halten seinen Namen noch fest. Verschwindet der letzte davon beim Neuverteilen, wird der Schüler ebenfalls gelöscht; die Rückfrage kündigt das an.
- **Gleiche Namen:** Beim Wiederaufnehmen und bei der Übernahme stehen letztes Schuljahr, Klasse, Stammgruppe, Geschlecht und Merkmale dabei, notfalls die Kennung.
- **Kursleitung:** Sie gilt für alle Perioden. Wer einen vorhandenen Kurs neu anbietet, sieht seine Leitung und einen Hinweis, wenn er sie ändert.
- **Nicht im Formular:** Varianten und Bedingungen, die keine Ja/Nein-Merkmale sind, werden angezeigt und bleiben beim Bearbeiten erhalten.

## Bauen

Unter Linux werden die Toolchain aus `rust-toolchain.toml` und die Entwicklungspakete von WebKitGTK 4.1 benötigt (Fedora: `webkit2gtk4.1-devel`, Ubuntu: `libwebkit2gtk-4.1-dev`), unter Windows WebView2.

```sh
cargo run --release --locked -p mittagsband-desktop -- --beispiele 200
```

Das Crate gehört zum gemeinsamen Cargo-Workspace; das Programm liegt danach unter `target/release` im Hauptverzeichnis. Die CLI lässt sich ohne WebKitGTK bauen: `cargo build -p mittagsband-cli`.

Fertige Pakete mit allen drei Programmen baut `scripts/package.py`, siehe [Pakete](../../README.md#pakete).

Der Job „Desktop“ in der [Pipeline](../../.github/workflows/rust.yml) baut nativ unter Windows/x64, Linux/x64 (Ubuntu 22.04) und macOS/ARM64, verteilt mit dem eingebauten HiGHS und bricht eine Berechnung ab. Formatprüfung, Clippy und die übrigen Tests laufen im gemeinsamen Job für den ganzen Workspace; die Tests des Desktop-Crates laufen zusätzlich unter Ubuntu 22.04. Die Fenstertests laufen nur unter Linux. Unter macOS und Windows prüft er, ob sich ein Fenster öffnet und dabei nichts ohne Zustimmung entsteht, unter Windows auch das Schließen, kurz nach dem Öffnen wie bei geladener Oberfläche. Dafür verwendet er die Programme aus dem fertigen [Paket](../../README.md#pakete). Dateidialoge und Drucken prüft er nirgends.

Bei Pull Requests und auf `main` bietet die Pipeline nur Bildschirmfotos zum Herunterladen an, weder Programme noch Pakete. Die lädt sie nur für ein [Release](../../README.md#release) hoch. Bis zum ersten selbst bauen.

macOS blockiert eine von einem anderen Rechner geladene App beim ersten Start, weil sie nur ad hoc und nicht mit einem Apple-Zertifikat signiert ist. Zum Testen lässt sie sich unter „Systemeinstellungen → Datenschutz & Sicherheit“ freigeben.

## Prüfen

Die [gemeinsamen Prüfungen](../../README.md#tests) schließen dieses Crate ein. Zusätzlich, in diesem Ordner und nach `cargo build --release --locked -p mittagsband-cli -p mittagsband-desktop`:

```sh
node tests/ablauf.mjs ../../target/release/mittagsband-desktop /tmp/bilder
node tests/planung.mjs ../../target/release/mittagsband-desktop /tmp/bilder
node tests/einstellungen.mjs ../../target/release/mittagsband-desktop /tmp/bilder
node tests/erststart.mjs ../../target/release/mittagsband-desktop ../../target/release/mittagsband /tmp/bilder
node tests/sicherung.mjs ../../target/release/mittagsband-desktop ../../target/release/mittagsband /tmp/bilder
node tests/aenderungen.mjs ../../target/release/mittagsband-desktop ../../target/release/mittagsband /tmp/bilder
bash tests/start.sh ../../target/release/mittagsband-desktop /tmp/bilder/start.png
node tests/tempo.mjs ../../target/release/mittagsband-desktop 500
node tests/highs.mjs ../../target/release/mittagsband-desktop ../../target/release/mittagsband /tmp/bilder 200
cargo test --release --locked eingebautes_highs -- --ignored --nocapture
cargo test --release --locked zeiten -- --ignored --nocapture
```

`ablauf.mjs` bedient das echte Fenster nur mit der Tastatur, `planung.mjs` legt ab leerem Bestand eine Planung über zwei Schuljahre an und löscht sie wieder, `erststart.mjs` prüft Anlegen, Neustart, Konflikte mit der CLI, Schließen während des Speicherns, ungültige Einstellungen, das Verteilen mit eingebautem HiGHS ohne Netz, das Betriebsprotokoll, eine beschädigte Datei und den Link zur Projektseite; ein Platzhalter ersetzt dabei den Browser. `einstellungen.mjs` richtet die KI-Agenten ein und entfernt sie wieder; Platzhalter ersetzen dabei `claude` und `codex`. `sicherung.mjs` speichert und spielt ein, auch auf einem leeren Rechner und nach einer Beschädigung; ein Platzhalter ersetzt dabei den Dateidialog. Geprüft wird auch, dass ein fehlender Dateidialog gemeldet wird, dass ein offener das Schließen nicht verhindert und dass das Fenster offen bleibt, solange eine Sicherung läuft. `aenderungen.mjs` ändert die Planung bei offener Oberfläche mit der CLI, auch bei offenem Formular und laufendem Speichern, und wechselt dafür zu einem zweiten Fenster und zurück. `highs.mjs` und `eingebautes_highs` verteilen größere erfundene Bestände mit dem eingebauten HiGHS und brechen eine laufende Berechnung ab. Keine Prüfung lädt etwas herunter. Unter Linux benötigen die Skripte `WebKitWebDriver` und `xdotool`, unter Windows `tauri-driver` und `msedgedriver`; der Windows-Weg ist noch nicht ausprobiert. `start.sh` prüft unter Linux und macOS nur, dass sich das Fenster öffnet und im Benutzerverzeichnis ohne Zustimmung keine Planung entsteht, `start.ps1` unter Windows auch das Schließen. Beide geben dem Programm dafür ein leeres Benutzerverzeichnis. Ohne grafische Sitzung hilft unter Linux `bash tests/xvfb.sh` vor dem Aufruf.

## Hinweise zur Umsetzung

- **Aufbau:** Alle Pflegeregeln stehen im Kern. `app.rs` und `planning.rs` übersetzen die Formulare in dessen [Operationen](../../docs/MCP-Agentenanbindung.md#operationen-in-prepare_changes) und ordnen Fehler den Formularfeldern zu.
- **Symbol:** `icons/icon.svg` ist die Vorlage für `icon.png` (256 Pixel), `icon.ico` (16 bis 256 Pixel) und das Symbol über der Navigation in `ui/app.js`.
- **Speichern:** Jede Änderung wird sofort gespeichert. Der Kern prüft und schreibt dabei den ganzen Bestand; bei 500 Schülern dauert das auf dem Entwicklungsrechner rund 115 ms. Die Wunscheingabe zeigt Änderungen sofort und speichert im Hintergrund. Formulare öffnen erst, wenn nichts mehr gespeichert wird, damit sie keine alten Werte zeigen und zurückschreiben. Beim Schließen wartet das Fenster, bis alles gespeichert ist, auch was währenddessen noch eingetragen wird. Geht dabei etwas schief oder folgt noch eine Frage, bleibt es offen. Dauert es länger als eine Minute, schließt ein weiterer Versuch trotzdem. Ist die Oberfläche noch nicht geladen, gibt es nichts zu speichern, und das Fenster schließt sofort. Hat ein anderes Programm den Stand inzwischen geändert, wird nichts überschrieben; die Oberfläche lädt neu, schließt ein offenes Formular mit dem alten Stand und nennt bei Wünschen die betroffenen Schüler.
- **Änderungen durch andere Programme:** Beim Zurückwechseln ins Fenster und beim Wechsel von Schritt oder Periode vergleicht das Programm den gespeicherten Stand mit dem gezeigten und lädt nur bei einem Unterschied neu; im Hintergrund fragt es nichts ab. Verglichen wird der Inhalt, wie beim Speichern, nicht die Dateizeit; bei 500 Schülern dauert das rund 17 ms neben der Anzeige. Schritt, Periode, Suche, Filter und Fokus bleiben, soweit es sie noch gibt; ein kurzer Hinweis nennt die Änderung. Bei offenem Dialog, angefangener Wunscheingabe, laufendem Speichern, einer Verteilung oder Sicherung wartet das Neuladen, bis das beendet ist. `check_stored` übernimmt deshalb noch nichts: Erst `adopt_stored` macht den gefundenen Stand zur Grundlage weiterer Änderungen, und ein inzwischen geöffnetes Formular bleibt beim Speichern ein Konflikt. Ist die Planung gerade gesperrt oder nicht lesbar, bleibt die Ansicht ohne Meldung stehen, und die nächste Gelegenheit prüft erneut.
- **Merkmale:** Attribute mit anderen Werten als Ja oder Nein werden angezeigt, aber nie geändert. Verlangt ein Kurs ein Nein, speichert das Schülerformular ein abgewähltes Merkmal ausdrücklich als Nein. Wird nur die Stammgruppe geändert, unterbleibt das, damit Verteilungen gültig bleiben.
- **HiGHS:** Es rechnet in einem Hintergrund-Thread desselben Prozesses. „Abbrechen“ wirkt erst beim nächsten Prüfpunkt des Solvers, meist sofort. Beim Schließen des Fensters wartet das Programm darauf nur begrenzt.
- **Protokoll:** Neue Einträge nur mit festen Texten, Zahlen und Fehlercodes schreiben, nie mit Meldungstexten oder Eingaben. Für Fehler `logging::failure` verwenden; neue Fehlerarten in `journal::causes` des Kerns aufnehmen; dort stehen auch die gemeinsamen Einträge. Laufzeittexte nie mit `leak` zu festen Texten machen, denn feste Texte gelten als unbedenklich. In `app.js` meldet `trouble(e)` aufgefangene Fehler ohne `code`.
- **Rechte:** Die Oberfläche darf nur die eigenen Befehle des Programms aufrufen. Sie hat keinen direkten Zugriff auf Dateien, Prozesse oder Netz; einen Webserver gibt es nicht. Der Befehl zum Einrichten der KI-Agenten nimmt nichts entgegen, er führt nur den zuletzt angezeigten Plan aus. Der Befehl für die Projektseite nimmt keine Adresse entgegen: Sie steht als `repository` in der `Cargo.toml` des Workspace. Das Programm übergibt sie nur dem Betriebssystem; ins Netz geht der Browser.
- **WebView2:** Autofill ist abgeschaltet und das Fenster läuft im privaten Modus, damit Windows keine eingegebenen Namen speichert.
- **Drucken:** WebKitGTK beachtet Seitenränder, wiederholte Tabellenköpfe und Spalten nicht zuverlässig und druckt rund 16 % größer als angegeben. Das Programm setzt die Seiten deshalb selbst zusammen. Unter Windows ist das Drucken nicht geprüft.
- **`serde_json`:** Der Kern verwendet `Number::from_string_unchecked`. In `serde_json` 1.0.157 fehlt diese Funktion; `Cargo.lock` im Hauptverzeichnis bleibt deshalb bei 1.0.154.
