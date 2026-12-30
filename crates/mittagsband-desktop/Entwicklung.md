# Entwicklung der Desktop-Oberfläche

Bauen, Prüfen und Hinweise zur Umsetzung. Umfang und Bedienung beschreibt die [README](README.md), die Gestaltung der [Desktop-Stil](../../docs/Desktop-Stil.md). Was für alle Crates gilt, steht unter [Entwicklung](../../docs/Entwicklung.md).

## Bauen

Unter Linux werden die Toolchain aus `rust-toolchain.toml` und die Entwicklungspakete von WebKitGTK 4.1 benötigt (Fedora: `webkit2gtk4.1-devel`, Ubuntu: `libwebkit2gtk-4.1-dev`), unter Windows WebView2.

```sh
cargo run --release --locked -p mittagsband-desktop -- --beispiele 200
```

Das Crate gehört zum gemeinsamen Cargo-Workspace; das Programm liegt danach unter `target/release` im Hauptverzeichnis. Die CLI lässt sich ohne WebKitGTK bauen: `cargo build -p mittagsband-cli`.

Fertige Pakete mit allen drei Programmen baut `scripts/package.py`, siehe [Pakete](../../docs/Entwicklung.md#pakete).

Der Job „Desktop“ in der [Pipeline](../../.github/workflows/rust.yml), unter macOS „macOS“, baut die Pakete nativ unter Windows/x64, Linux/x64 (Ubuntu 22.04) und macOS/ARM64 und prüft auch die CLI und den MCP-Server daraus. Formatprüfung, Clippy und die Tests laufen für den ganzen Workspace im Job „Rust“, unter macOS im Job „macOS“; die Tests des Desktop-Crates laufen zusätzlich optimiert unter Ubuntu 22.04. `eingebautes_highs` verteilt mit dem eingebauten HiGHS und bricht eine Berechnung ab: unter Linux optimiert im Job „Desktop“, unter Windows und macOS mit den übrigen Tests ohne Optimierung des Rust-Teils, weil dort ein eigener optimierter Testbau zwei Minuten kostet. HiGHS selbst ist immer optimiert. Die Fenstertests laufen nur unter Linux. Unter macOS und Windows prüft der Paketjob, ob sich ein Fenster öffnet und dabei nichts ohne Zustimmung entsteht, unter Windows auch das Schließen, kurz nach dem Öffnen wie bei geladener Oberfläche. Dafür verwendet er die Programme aus dem fertigen [Paket](../../docs/Entwicklung.md#pakete). Dateidialoge und Drucken prüft er nirgends.

Bei Pull Requests und auf `main` bietet die Pipeline nur Bildschirmfotos und die Berichte der CLI-Abnahme zum Herunterladen an, weder Programme noch Pakete. Die lädt sie nur für ein [Release](../../docs/Entwicklung.md#release) hoch.

macOS blockiert eine von einem anderen Rechner geladene App beim ersten Start, weil sie nur ad hoc und nicht mit einem Apple-Zertifikat signiert ist. Wie sie sich freigeben lässt und was Windows meldet, steht in der [Installationsanleitung](../../docs/Installation.md).

## Prüfen

Die [gemeinsamen Prüfungen](../../docs/Entwicklung.md#tests) schließen dieses Crate ein. Zusätzlich, in diesem Ordner und nach `cargo build --release --locked -p mittagsband-cli -p mittagsband-desktop`:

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

`ablauf.mjs` bedient das echte Fenster nur mit der Tastatur, `planung.mjs` legt ab leerem Bestand eine Planung über zwei Schuljahre an und löscht sie wieder, `erststart.mjs` prüft Anlegen, Neustart, Konflikte mit der CLI, Schließen während des Speicherns, ungültige Einstellungen, das Verteilen mit eingebautem HiGHS ohne Netz, das Betriebsprotokoll, eine beschädigte Datei und den Link zur Projektseite; ein Platzhalter ersetzt dabei den Browser. `einstellungen.mjs` wechselt die Darstellung, richtet die KI-Agenten ein und entfernt sie wieder; Platzhalter ersetzen dabei `claude`, `codex` und mit `portal.py` die Einstellung des Desktops. `sicherung.mjs` speichert und spielt ein, auch auf einem leeren Rechner und nach einer Beschädigung; ein Platzhalter ersetzt dabei den Dateidialog. Geprüft wird auch, dass ein fehlender Dateidialog gemeldet wird, dass ein offener das Schließen nicht verhindert und dass das Fenster offen bleibt, solange eine Sicherung läuft. `aenderungen.mjs` ändert die Planung bei offener Oberfläche mit der CLI, auch bei offenem Formular und laufendem Speichern, und wechselt dafür zu einem zweiten Fenster und zurück. `highs.mjs` und `eingebautes_highs` verteilen größere erfundene Bestände mit dem eingebauten HiGHS und brechen eine laufende Berechnung ab. Keine Prüfung lädt etwas herunter. Unter Linux benötigen die Skripte `WebKitWebDriver` und `xdotool`, `einstellungen.mjs` auch PyGObject (`python3-gi`), unter Windows `tauri-driver` und `msedgedriver`; der Windows-Weg ist noch nicht ausprobiert. `start.sh` prüft unter Linux und macOS nur, dass sich das Fenster öffnet und im Benutzerverzeichnis ohne Zustimmung keine Planung entsteht, `start.ps1` unter Windows auch das Schließen. Beide geben dem Programm dafür ein leeres Benutzerverzeichnis. Ohne grafische Sitzung hilft unter Linux `bash tests/xvfb.sh` vor dem Aufruf.

## Hinweise zur Umsetzung

- **Bilder in der Haupt-README:** `docs/bilder/kurse.png` und `listen.png` zeigen die Schritte „Kurse“ und „Listen“ mit `--beispiele 60` in der Startgröße des Fensters. Nach sichtbaren Änderungen neu aufnehmen, nie mit echten Daten.
- **Aufbau:** Alle Pflegeregeln stehen im Kern. `app.rs` und `planning.rs` übersetzen die Formulare in dessen [Operationen](../../docs/MCP-Agentenanbindung.md#operationen-in-prepare_changes) und ordnen Fehler den Formularfeldern zu.
- **Symbol:** `icons/icon.svg` ist die Vorlage für `icon.png` (256 Pixel), `icon.ico` (16 bis 256 Pixel) und das Symbol über der Navigation in `ui/app.js`.
- **Speichern:** Jede Änderung wird sofort gespeichert. Der Kern prüft und schreibt dabei den ganzen Bestand; bei 500 Schülern dauert das auf dem Entwicklungsrechner rund 115 ms. Die Wunscheingabe zeigt Änderungen sofort und speichert im Hintergrund. Formulare öffnen erst, wenn nichts mehr gespeichert wird, damit sie keine alten Werte zeigen und zurückschreiben. Beim Schließen wartet das Fenster, bis alles gespeichert ist, auch was währenddessen noch eingetragen wird. Geht dabei etwas schief oder folgt noch eine Frage, bleibt es offen. Dauert es länger als eine Minute, schließt ein weiterer Versuch trotzdem. Ist die Oberfläche noch nicht geladen, gibt es nichts zu speichern, und das Fenster schließt sofort. „Mittagsband beenden“ im Menü von macOS (⌘Q) schließt deshalb nur das Fenster. „Beenden“ im Dock und das Abmelden kann das Programm nicht aufhalten; dann wartet es höchstens 40 Sekunden auf eine laufende Sicherung oder Speicherung, und Eingaben, deren Speichern noch nicht begonnen hat, gehen verloren. Hat ein anderes Programm den Stand inzwischen geändert, wird nichts überschrieben; die Oberfläche lädt neu, schließt ein offenes Formular mit dem alten Stand und nennt bei Wünschen die betroffenen Schüler.
- **Änderungen durch andere Programme:** Beim Zurückwechseln ins Fenster und beim Wechsel von Schritt oder Periode vergleicht das Programm den gespeicherten Stand mit dem gezeigten und lädt nur bei einem Unterschied neu; im Hintergrund fragt es nichts ab. Verglichen wird der Inhalt, wie beim Speichern, nicht die Dateizeit; bei 500 Schülern dauert das rund 17 ms neben der Anzeige. Schritt, Periode, Suche, Filter und Fokus bleiben, soweit es sie noch gibt; ein kurzer Hinweis nennt die Änderung. Bei offenem Dialog, angefangener Wunscheingabe, laufendem Speichern, einer Verteilung oder Sicherung wartet das Neuladen, bis das beendet ist. `check_stored` übernimmt deshalb noch nichts: Erst `adopt_stored` macht den gefundenen Stand zur Grundlage weiterer Änderungen, und ein inzwischen geöffnetes Formular bleibt beim Speichern ein Konflikt. Ist die Planung gerade gesperrt oder nicht lesbar, bleibt die Ansicht ohne Meldung stehen, und die nächste Gelegenheit prüft erneut.
- **Merkmale:** Attribute mit anderen Werten als Ja oder Nein werden angezeigt, aber nie geändert. Verlangt ein Kurs ein Nein, speichert das Schülerformular ein abgewähltes Merkmal ausdrücklich als Nein. Wird nur die Stammgruppe geändert, unterbleibt das, damit Verteilungen gültig bleiben.
- **HiGHS:** Es rechnet in einem Hintergrund-Thread desselben Prozesses. „Abbrechen“ wirkt erst beim nächsten Prüfpunkt des Solvers, meist sofort. Beim Schließen des Fensters wartet das Programm darauf nur begrenzt.
- **Protokoll:** Neue Einträge nur mit festen Texten, Zahlen und Fehlercodes schreiben, nie mit Meldungstexten oder Eingaben. Für Fehler `logging::failure` verwenden; neue Fehlerarten in `journal::causes` des Kerns aufnehmen; dort stehen auch die gemeinsamen Einträge. Laufzeittexte nie mit `leak` zu festen Texten machen, denn feste Texte gelten als unbedenklich. In `app.js` meldet `trouble(e)` aufgefangene Fehler ohne `code`.
- **Rechte:** Die Oberfläche darf nur die eigenen Befehle des Programms aufrufen. Sie hat keinen direkten Zugriff auf Dateien, Prozesse oder Netz; einen Webserver gibt es nicht. Der Befehl zum Einrichten der KI-Agenten nimmt nichts entgegen, er führt nur den zuletzt angezeigten Plan aus. Der Befehl für die Projektseite nimmt keine Adresse entgegen: Sie steht als `repository` in der `Cargo.toml` des Workspace. Das Programm übergibt sie nur dem Betriebssystem; ins Netz geht der Browser.
- **WebView2:** Autofill ist abgeschaltet und das Fenster läuft im privaten Modus, damit Windows keine eingegebenen Namen speichert.
- **Darstellung:** `theme.rs` gibt dem Fenster die gewählte Darstellung vor und sagt der Seite, ob es dunkel ist; `style.css` richtet sich nach `data-theme`. `prefers-color-scheme` taugt dafür nicht: Im privaten Modus meldet WebView2 immer ein helles System. Bis die Seite die Antwort hat, zeigt sie nichts, und das Fenster hat schon die passende Hintergrundfarbe. Diese muss vor dem Bauen des Fensters feststehen, sonst bleibt es unter Windows einige hundert Millisekunden weiß; bei „System“ liest `theme.rs` dafür die Registry. Unter macOS ist die Farbe bei „System“ erst am fertigen Fenster bekannt. Eine feste Wahl zeigt die Seite selbst; nur bei „System“ meldet das Programm Änderungen. Unter Linux fragt `portal.rs` das Desktop-Portal, denn Tauri kennt die Einstellung dort nur mit `libdbus`. Die Leseantwort verpackt den Farbwert doppelt, das Änderungssignal einfach. `portal.rs` prüft vor jedem Entpacken den Typ, damit der innere Zahlenwert keine GLib-Meldung auslöst.
- **Drucken:** WebKitGTK beachtet Seitenränder, wiederholte Tabellenköpfe und Spalten nicht zuverlässig und druckt rund 16 % größer als angegeben. Das Programm setzt die Seiten deshalb selbst zusammen. Unter Windows ist das Drucken nicht geprüft.
- **`serde_json`:** Der Kern verwendet `Number::from_string_unchecked`. In `serde_json` 1.0.157 fehlt diese Funktion; `Cargo.lock` im Hauptverzeichnis bleibt deshalb bei 1.0.154.
