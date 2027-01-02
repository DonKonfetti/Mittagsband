# Aufgabenpakete

Arbeitsstand und offene Punkte. Offene Vorschläge sind keine beschlossenen Anforderungen; diese stehen in der [Planung](Mittagsband-Planung.md). Ein Paket wird abgehakt, sobald Teilaufgaben und Abnahme erfüllt sind. Nachweise aus der Zeit vor der Veröffentlichung liegen in einem privaten Archiv.

## Aufräumen auf ein einziges Datenmodell

Entscheidung vom 23.12.2026: Es gibt noch keine Benutzer und keine alten Dateien. Der heutige Stand wird Schema 1.

- [x] **A1 – Kleinkram:** Archivverweis, falsche Angaben, ungenutzte Dateien und Abhängigkeiten.
- [x] **A2 – Tests und Beispiele** auf das aktuelle Modell umstellen, fehlende Importregeln ergänzen.
- [x] **A3 – Alten Code löschen** und die Berechnung auf das aktuelle Modell umstellen.
- [x] **A4 – Schema 1** festlegen, ableitbare Felder streichen und Module umbenennen.
- [x] **A5 – Doku** zusammenführen und auf Aktuelles kürzen.
- [x] **Native Abnahme:** Die [Pipeline](../.github/workflows/rust.yml) besteht unter Windows/x64, Linux/x64 und macOS/ARM64 einschließlich unabhängiger CLI-Abnahme ([Lauf vom 25.12.2026](https://github.com/DonKonfetti/Mittagsband/actions/runs/51808174734) am Stand `f9fdf2f`).
- [x] **Gesamtreview:** Ein eigener Review des gesamten Datenmodells prüft Beziehungen, Löschungen in einem Schritt, Veraltung, Übernahmen, Revisionsschutz und Statuskodierung; Findings sind behoben und nachgeprüft. Erst mit ihm und der nativen Abnahme ist auch die Umstellung auf Schuljahre abgeschlossen (bisher S6).
  - Durchgeführt am 25.12.2026 am Stand `f9fdf2f`. Behoben: Änderungen an einer schon veralteten Verteilung ließen spätere gültige unnötig veralten. Behoben: Die Oberfläche konnte eine gespeicherte Änderung als fehlgeschlagen melden, wenn nur das anschließende Lesen scheiterte.
  - Vom Benutzer am 25.12.2026 entschieden und umgesetzt: Klassenstufe und Attribute lassen eine Verteilung nur veralten, wenn eine Bedingung der Periode sie nennt. Der Kurs eines vorhandenen Angebots ist unveränderlich.
  - Nachgeprüft: Regressionstests im Kern und [Pipeline auf allen drei Plattformen](https://github.com/DonKonfetti/Mittagsband/actions/runs/51820493652) am Stand `9040199`, einschließlich der Oberfläche. Für deren Korrektur gibt es keinen eigenen Desktop-Test.

## Desktop-Oberfläche

**Bis zur ausstehenden Abnahme gehören keine echten Schülerdaten in die Oberfläche.**

- [ ] **T4 – Datensicherung, manuelle Abnahme** (erst nach M1 der MCP-Anbindung, weil M1 den Code der Oberfläche ändert)**:** echte Dateidialoge und Bedienung unter Windows und macOS, dort auch „Beenden“ während einer Sicherung, nach der [Schrittliste](Desktop-Abnahme.md). Windows ist [abgenommen](Desktop-Abnahme.md#ergebnisse), gemeldet am 02.01.2027; macOS ist offen. Screenreader werden nicht geprüft; das hat der Benutzer am 30.12.2026 entschieden. Der Review vom 30.12.2026 hat die Sicherung in drei Runden unabhängig geprüft; nur die kleinen Korrekturen aus der letzten Runde hat danach niemand mehr geprüft.
- [ ] **T2 – Schuljahresplanung:** Test durch den Benutzer (Schuljahre, Perioden, Übernahme, Löschen), Teil A derselben [Schrittliste](Desktop-Abnahme.md). Windows ist [abgenommen](Desktop-Abnahme.md#ergebnisse), gemeldet am 02.01.2027; macOS ist offen.
- [ ] **T5 – Weitergabe der Programme** ([Issue 20](https://github.com/DonKonfetti/Mittagsband/issues/20))**:** CLI, MCP-Server und Oberfläche bei Releases gemeinsam in einem Paket anbieten: `.rpm` und `.deb` für Linux/x64, `.zip` für Windows/x64, `.zip` mit `Mittagsband.app` für macOS/ARM64. Ein AppImage gibt es nicht, damit WebKitGTK nicht mitverteilt wird. Uploads gibt es nur bei Releases; Läufe für Pull Requests und `main` laden weder Pakete noch Programme hoch.
  - Erledigt: Lizenzhinweise für Rust-Standardbibliothek, MPL-Quellen, WebView2-Loader, `highs-sys` und SQLite; Bedingungen der statischen Visual-C++-Laufzeit geprüft. Ergebnis und Belege: [Lizenzprüfung](Lizenzprüfung-HiGHS.md).
  - Entschieden am 27.12.2026: Die [Visual-C++-Laufzeit](Lizenzprüfung-HiGHS.md#statische-visual-c-laufzeit) bleibt statisch gelinkt. Microsofts Liste nennt einen Teil der eingebundenen Bibliotheken nicht; dieses Risiko nimmt das Projekt an.
  - Erledigt: `scripts/package.py` baut die [Pakete](Entwicklung.md#pakete) samt Lizenzhinweisen. Die Pipeline installiert das RPM unter Fedora 45 und das DEB unter Ubuntu 22.04 in je einem neuen Container, entpackt die ZIP-Dateien in einen neuen Ordner und startet jeweils alle drei Programme.
  - RPM und DEB baut nicht Tauri: Sein Bundler legt ungefragt ein fertiges GStreamer-Plugin bei, das die Lizenzhinweise nicht abdecken.
  - Erledigt: Der [Release-Workflow](Entwicklung.md#release) legt für einen Tag `v*` einen Entwurf mit allen Paketen, den `.mcpb`-Dateien und Prüfsummen an. Bis T4 abgeschlossen ist, sind Releases Vorabversionen mit dem Hinweis „nicht für echte Schülerdaten“. Der [erste Lauf vom 28.12.2026](https://github.com/DonKonfetti/Mittagsband/actions/runs/52311040936) für `v0.1.0` am Stand `fa255fb` bestand auf allen drei Systemen; die Dateien im Entwurf sind bytegleich mit den geprüften.
  - Erledigt: [Anleitung](Installation.md) zu Installation, Warnungen wegen fehlender Signatur und Pfaden. Die Schritte für Windows und macOS stützen sich auf Angaben von Microsoft und Apple. Unter macOS 27.3 haben sich die Freigabe beim ersten Start und der Ordner „Programme“ als Voraussetzung für die KI-Agenten [bestätigt](MCP-Abnahme.md#ergebnisse).
  - Erledigt: Der Benutzer hat den Entwurf von `v0.1.0` mehrfach unter Windows, Linux und macOS installiert (gemeldet am 30.12.2026). Der [letzte Lauf](https://github.com/DonKonfetti/Mittagsband/actions/runs/52777549411) am Stand `9d3596c` bestand auf allen drei Systemen; dieser Entwurf liest die Einstellungen aus `config.toml`.
  - Erledigt: [Attestierungen und unveränderliche Releases](Entwicklung.md#attestierungen-und-unveränderliche-releases) ([Issue 67](https://github.com/DonKonfetti/Mittagsband/issues/67)) und je System eine [Stückliste (SBOM)](Entwicklung.md#stückliste-sbom) ([Issue 68](https://github.com/DonKonfetti/Mittagsband/issues/68)). Der [Release-Lauf vom 01.01.2027](https://github.com/DonKonfetti/Mittagsband/actions/runs/53161382298) am Stand `226a5d0` bestand auf allen drei Systemen, unter Linux nach einem zufälligen Testfehler erst im zweiten Versuch. An den heruntergeladenen Dateien [geprüft](https://github.com/DonKonfetti/Mittagsband/issues/20#issuecomment-8285323417): Prüfsummen, die Attestierung jeder Datei und die SBOM, die gleich den auf einem anderen Rechner erzeugten sind.
  - Die manuelle Abnahme (T4, T2) verwendet die Dateien des Entwurfs von `v0.1.0`. Er ist seither ersetzt: Der aktuelle stammt vom Stand `bae3e4b`, sein [Release-Lauf vom 02.01.2027](https://github.com/DonKonfetti/Mittagsband/actions/runs/53314729063) bestand auf allen drei Systemen, unter Linux nach einem zufälligen Fehler im Fenstertest erst im zweiten Versuch. An den heruntergeladenen Dateien geprüft sind Prüfsummen und Attestierungen, nicht aber, ob die SBOM den auf einem anderen Rechner erzeugten gleichen. Windows ist mit dem vorigen Entwurf vom Stand `b06c2ca` abgenommen; C1 und C4 sind mit dem aktuellen [wiederholt](Desktop-Abnahme.md#ergebnisse).
  - Offen: `v0.1.0` nach der Abnahme von Hand veröffentlichen. Danach `immutable: true` und `gh release verify-asset` prüfen.
- [ ] Klären, ob das Programm auf den verwalteten Schulrechnern starten darf.

Nicht enthalten sind Import und Export in der Oberfläche und weitere Einstellungen. Die dunkle Darstellung ([Issue 9](https://github.com/DonKonfetti/Mittagsband/issues/9)) ist umgesetzt; unter Linux und macOS steht eine Sichtprüfung auf echten Rechnern aus. Drucken ist unter macOS ungeprüft. Eine Verschlüsselung der Sicherungen mit Kennwort ist eine Idee; zu klären wären vergessene Kennwörter und die Verträglichkeit mit der CLI.

### Bewusst belassene Restrisiken

- Das Aufräumen löscht eine Datei `database.sqlite` in einem Ordner, der wie der eigene Zwischenordner `.mittagsband.sqlite.neu-…` heißt.
- Lässt sich nach dem Einspielen der neue Dateiname nicht dauerhaft bestätigen, meldet das Programm trotzdem Erfolg. Nach einem Stromausfall wäre schlimmstenfalls die Sicherung erneut einzuspielen; die alte Datei ist noch da.
- Stimmt der Benutzer im Dateidialog dem Überschreiben zu, prüft das Programm nicht, ob dort inzwischen eine andere Datei liegt.
- Manche Laufwerke können eine Datei nicht umbenennen, ohne eine vorhandene zu ersetzen. Dort reserviert Mittagsband einen neuen Namen, auch beim Export durch KI-Agenten, kurz mit einer leeren Datei. Legt ein anderes Programm in genau diesem Augenblick eine eigene Datei unter demselben Namen an, kann sie ersetzt werden.
- Ein harter Verweis auf eine Datenbank gilt als eigene Planung mit eigener Sperre. Solche Dateien abzuweisen, könnte Datenordner sperren, die ein Sicherungsprogramm über harte Verweise sichert.
- Antwortet ein Laufwerk nach einer Minute nicht, lässt sich das Fenster schließen. Ob die Sicherung noch fertig wurde, zeigt sich erst beim nächsten Blick auf die Datei.
- Scheitert unter Linux ohne Desktop-Portal ein gestartetes `zenity`, sieht das wie „Abbrechen“ aus.
- Beim Einspielen prüft das Programm nicht, ob die gespeicherten Historiengewichte zu den früheren Perioden der Sicherung passen. Bei veralteten Läufen weichen sie regulär ab, etwa nach dem Löschen einer Vorperiode. Bei gültigen Läufen fiele eine von Hand geänderte Sicherung nicht auf, wenn auch der Zielwert passend geändert ist oder in einer Vorperiode nur ein unerfüllter Wunsch ergänzt oder entfernt wurde. Das Programm selbst erzeugt solche Sicherungen nicht; eine erneute Verteilung rechnet richtig.
- Stürzt das eingebaute HiGHS ab oder reicht der Arbeitsspeicher nicht für das Modell, endet das ganze Programm. Gespeicherte Daten bleiben erhalten; die laufende Verteilung ist verloren.

## Eingebautes HiGHS

Vom Benutzer am 25.12.2026 beauftragt ([Issue 11](https://github.com/DonKonfetti/Mittagsband/issues/11)): HiGHS statisch einbinden, im selben Prozess aufrufen und den externen Weg nach erfolgreichem Vergleich entfernen. Ein Abbruch per Callback und kleine Überschreitungen des Zeitlimits sind für ihn in Ordnung. Bestandteile und Lizenzen nennt die [Bereitstellung von HiGHS](Lizenzprüfung-HiGHS.md).

- [x] CLI und Oberfläche verteilen ohne Installation und Netz.
- [x] Vergleich mit dem offiziellen HiGHS 1.15.1 in der Pipeline unter Windows/x64, Linux/x64 und macOS/ARM64: gleiche Zielwerte bei 300 und 500 Schülern, ähnliche oder kürzere Laufzeit. Unter Windows sorgt `.cargo/msvc.cmake` für den optimierten Build; ohne sie rechnete HiGHS etwa siebenmal so lange.
- [x] `solver install`, `solver status`, `solver_path` und der externe Prozess sind entfernt.
- [x] Native Abnahme durch die Pipeline ([Lauf vom 25.12.2026](https://github.com/DonKonfetti/Mittagsband/actions/runs/51808174734) am Stand `f9fdf2f`).

## Betriebsprotokoll

Das Programm führt ein lokales Protokoll ohne personenbezogene Daten und überträgt es nie. Verhalten und Format beschreibt die [README der Oberfläche](../crates/mittagsband-desktop/README.md#betriebsprotokoll).

- [ ] **P1 – Protokolldatei:** umgesetzt; unter Windows ist der Inhalt der Datei [geprüft](Desktop-Abnahme.md#ergebnisse) (D6), unter macOS fehlt der Nachweis. Die sechs Korrekturen aus dem zweiten Review hat niemand unabhängig geprüft, darunter die Sperre gegen Exporte auf eine Protokolldatei. Fest im Programm stehende Fehlertexte erscheinen im Protokoll. Dass keine zur Laufzeit erzeugten dazugehören, sichert eine Regel und nicht der Compiler.
- [ ] **P2 – Weitergabe und Fehler-ID:** Bei internen Fehlern zeigt der Dialog eine Kennung, die auch im Protokoll steht. „Protokoll speichern …“ legt eine Kopie zur Weitergabe ab.
- [ ] **P3 – Solver und CLI:** Solverläufe mit Modellgröße, Status und Exitcode festhalten. Die CLI schreibt in dieselben Dateien; stdout und stderr bleiben unverändert.

## MCP-Server über stdio

Benutzerwunsch vom 05.12.2026: Ein Coding-Agent soll den vollständigen Funktionsumfang des Kerns über einen lokalen MCP-Server nutzen können. Werkzeuge, Datenmodell, Freigaben, Einrichtung und die Pakete M1 bis M6 beschreibt das [Konzept](MCP-Agentenanbindung.md); der Benutzer hat es am 25.12.2026 freigegeben. Der Server wird eine eigene Anwendung neben CLI und Oberfläche.

Seine bestätigten Punkte stehen dort unter [Entscheidungen](MCP-Agentenanbindung.md#entscheidungen). Der Gesamtreview ist abgeschlossen. Nach M1 folgt die manuelle Abnahme der Oberfläche (T4).

- [x] **M1 – Operationen im Kern:** Die Oberfläche übersetzt ihre Formulare in die Operationen des Kerns und verhält sich wie zuvor. Sechs Reviewrunden, Findings behoben oder begründet abgelehnt. Die Pipeline besteht unter Windows/x64, Linux/x64 und macOS/ARM64, die Fenstertests laufen darin unter Linux ([Lauf vom 25.12.2026](https://github.com/DonKonfetti/Mittagsband/actions/runs/51832041836) am Stand `0879f55`); die letzten Korrekturen prüft die Pipeline im [PR 15](https://github.com/DonKonfetti/Mittagsband/pull/15).
- [x] **M2 – Lesender Server:** Der [Server](../crates/mittagsband-mcp/README.md) beantwortet Fragen mit acht Werkzeugen und einem Handbuch. Mit Claude Code und Codex an erfundenen Daten [erprobt](MCP-Agentenanbindung.md#erprobt-am-25122026-m2). Tests belegen, dass fremde Ausgaben auf stdout das Protokoll nicht stören. Fünf Reviewrunden mit Codex, Findings behoben oder begründet abgelehnt. Die Pipeline besteht unter Windows/x64, Linux/x64 und macOS/ARM64 ([Lauf vom 25.12.2026](https://github.com/DonKonfetti/Mittagsband/actions/runs/51845905805) am Stand `69a662c`; der Job „Desktop macOS“ erst im zweiten Anlauf, weil GitHub zuerst keinen Rechner bereitstellte).
- [x] **M3 – Ändern:** Der Server prüft Änderungen, Importe und Sicherungen, zeigt die Folgen und speichert erst danach. Datenverlust braucht ein eigenes Werkzeug und erzeugt vorher eine Sicherung. Ein Test führt über das Protokoll durch zwei Schuljahre vom leeren Bestand bis zu fertigen Wünschen. Mit Claude Code und Codex an erfundenen Daten [erprobt](MCP-Agentenanbindung.md#erprobt-am-25122026-m3). Elf Reviewrunden mit Codex, Findings behoben oder begründet abgelehnt; den Dateizugriff beim Import und Export hat niemand unabhängig geprüft, ebenso die Korrekturen aus der letzten Runde. Die Pipeline besteht unter Windows/x64, Linux/x64 und macOS/ARM64 ([Lauf vom 26.12.2026](https://github.com/DonKonfetti/Mittagsband/actions/runs/51921990293) am Stand `af59034`); die letzten Korrekturen prüft die Pipeline im [PR 17](https://github.com/DonKonfetti/Mittagsband/pull/17).
- [x] **M4 – Verteilen:** Der Server verteilt im Hintergrund mit HiGHS, ersetzt Ergebnisse nur mit eigenem Werkzeug und Sicherung und bricht auf Wunsch oder mit dem Ende der Verbindung ab. Tests prüfen jeden Zeitpunkt mit jedem Ereignis; danach bleibt weder eine Berechnung noch ein Teilergebnis zurück. Mit Claude Code und Codex an erfundenen Daten [erprobt](MCP-Agentenanbindung.md#erprobt-am-27122026-m4). Fünf Reviewrunden mit Codex, die letzten beiden nur zu den vorigen Korrekturen; Findings behoben oder begründet abgelehnt. Einen [Grenzfall](MCP-Agentenanbindung.md#lange-berechnungen) beim Ende der Verbindung hat der Benutzer hingenommen. Die Pipeline besteht unter Windows/x64, Linux/x64 und macOS/ARM64 ([Lauf vom 27.12.2026](https://github.com/DonKonfetti/Mittagsband/actions/runs/52120518587) am Stand `9b79d5e`; die macOS-Jobs erst im zweiten Anlauf, weil GitHub zuerst keinen Rechner bereitstellte).
- [x] **M5 – Einrichtung und Abnahme:** abgeschlossen am 30.12.2026.
  - Umgesetzt und erprobt: Einrichtung in Claude Code und Codex über CLI und Oberfläche, Bau der Erweiterung für Claude Desktop, [Anleitung](MCP-Einrichtung.md) mit Datenschutzhinweis, Musterablauf mit Claude Code und Codex unter Linux, [Abnahme](MCP-Abnahme.md#ergebnisse) mit Claude Desktop und ChatGPT-Desktop unter Windows durch den Benutzer, der Musterablauf mit beiden Apps auch unter macOS. Drei Reviewrunden mit Codex, die letzten beiden nur zu den Korrekturen; Findings behoben oder begründet abgelehnt. Die Korrekturen aus der letzten Runde hat niemand unabhängig geprüft. Die Pipeline besteht unter Windows/x64, Linux/x64 und macOS/ARM64 im [PR 32](https://github.com/DonKonfetti/Mittagsband/pull/32) und im [Release-Lauf vom 30.12.2026](https://github.com/DonKonfetti/Mittagsband/actions/runs/52777549411) am Stand `9d3596c`.
  - Die Veröffentlichung der Programme gehört allein zu T5; so hat es der Benutzer am 30.12.2026 entschieden. Der Release-Workflow legt die `.mcpb`-Dateien dazu; der Server darin stammt aus demselben Bau wie die Pakete.
  - Bekannt und hingenommen: Scheitert das Ersetzen eines Eintrags in Claude Code, stellt Mittagsband den alten wieder her. Das prüfen automatische Tests mit einem nachgebildeten `claude`, nicht aber ein Versuch mit dem echten Programm. Der Benutzer hat am 30.12.2026 darauf verzichtet.
- **M6 – Antigravity:** entfällt. Der Benutzer hat am 30.12.2026 entschieden, es nicht umzusetzen, weil es derzeit nicht gebraucht wird.

## Import behält fehlende Felder

Entschieden am 24.12.2026: Fehlende Attribute, Kursleitung oder Variante bleiben beim Import erhalten. Entfallen Werte durch leere oder unvollständige Angaben, ist eine Bestätigung nötig; `--strict` bleibt auf Wünsche beschränkt. Die Regeln stehen in der [Planung](Mittagsband-Planung.md#wünsche).

- [x] Import, Export, Vorschau und Tests umsetzen.
- [x] Native Abnahme durch die Pipeline ([Lauf vom 25.12.2026](https://github.com/DonKonfetti/Mittagsband/actions/runs/51808174734) am Stand `f9fdf2f`).

## Stammgruppen

Beauftragt am 25.12.2026 in [Issue 6](https://github.com/DonKonfetti/Mittagsband/issues/6): optionales Feld je Schuljahr und Listen je Stammgruppe nach der Verteilung. Regeln stehen in der [Planung](Mittagsband-Planung.md#datenmodell).

- [x] Datenmodell, Import, Export, CLI, Oberfläche, Druck und Tests umsetzen.
- [x] Native Abnahme durch die Pipeline ([Lauf vom 25.12.2026](https://github.com/DonKonfetti/Mittagsband/actions/runs/51808174734) am Stand `f9fdf2f`). Das Drucken ist unter Linux und Windows geprüft, unter macOS nicht.

## Zurückgestellt

- **Excel-Import und -Export:** Arbeitsmappen mit mehreren Tabellenblättern für Benutzer mit wenig IT-Kenntnissen, einschließlich Vorlage und Fehlerangaben mit Blatt und Zeile. Als eigener Adapter mit den vorhandenen Fachregeln. Zurückgestellt am 08.10.2026.
- **Browserclient mit gehostetem Kern:** Idee vom 15.11.2026, nicht beauftragt. Vorab zu klären wären Betriebsumfang, Mandanten, Rollen, Anmeldung, Hosting und Datensicherung.
