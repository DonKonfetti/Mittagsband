# Aufgabenpakete

Arbeitsstand und offene Punkte. Offene Vorschläge sind keine beschlossenen Anforderungen; diese stehen in der [Planung](Mittagsband-Planung.md). Ein Paket wird abgehakt, sobald Teilaufgaben und Abnahme erfüllt sind. Nachweise aus der Zeit vor der Veröffentlichung liegen in einem privaten Archiv.

## Aufräumen auf ein einziges Datenmodell

Entscheidung vom 23.12.2026: Es gibt noch keine Benutzer und keine alten Dateien. Der heutige Stand wird Schema 1.

- [x] **A1 – Kleinkram:** Archivverweis, falsche Angaben, ungenutzte Dateien und Abhängigkeiten.
- [x] **A2 – Tests und Beispiele** auf das aktuelle Modell umstellen, fehlende Importregeln ergänzen.
- [x] **A3 – Alten Code löschen** und die Berechnung auf das aktuelle Modell umstellen.
- [x] **A4 – Schema 1** festlegen, ableitbare Felder streichen und Module umbenennen.
- [x] **A5 – Doku** zusammenführen und auf Aktuelles kürzen.
- [ ] **Native Abnahme:** Die [Pipeline](../.github/workflows/rust.yml) besteht unter Windows/x64, Linux/x64 und macOS/ARM64 einschließlich eingebautem und externem HiGHS und unabhängiger CLI-Abnahme.
- [ ] **Gesamtreview:** Ein eigener Review des gesamten Datenmodells prüft Beziehungen, Löschungen in einem Schritt, Veraltung, Übernahmen, Revisionsschutz und Statuskodierung; Findings sind behoben und nachgeprüft. Erst mit ihm und der nativen Abnahme ist auch die Umstellung auf Schuljahre abgeschlossen (bisher S6).

## Desktop-Oberfläche

**Bis zur ausstehenden Abnahme gehören keine echten Schülerdaten in die Oberfläche.**

- [ ] **T4 – Datensicherung, manuelle Abnahme:** Screenreader, echte Dateidialoge und Bedienung unter Windows und macOS, dort auch „Beenden“ während einer Sicherung. Die letzten Korrekturen an der Sicherung hat niemand unabhängig geprüft.
- [ ] **T2 – Schuljahresplanung:** Test durch den Benutzer (Schuljahre, Perioden, Übernahme, Löschen).
- [ ] **T5 – Weitergabe der Programme:** Lizenzpflichten klären, bevor die Pipeline Oberfläche und CLI wieder als Artefakte anbietet; die CLI ist seit dem eingebauten HiGHS ausgenommen. Offen sind Hinweise und Quellen zu den Systembibliotheken im AppImage (etwa WebKitGTK unter LGPL), die Bedingungen des WebView2-Loaders in der Windows-EXE und der Hinweis auf die Quellen der MPL-Pakete. Hinweise zur Rust-Standardbibliothek fehlen auch bei der CLI. Die offenen Punkte zu HiGHS nennt dessen [Lizenzprüfung](Lizenzprüfung-HiGHS.md#enthaltene-bestandteile).
- [ ] Klären, ob das Programm auf den verwalteten Schulrechnern starten darf.

Nicht enthalten sind Import und Export in der Oberfläche, eine dunkle Darstellung und weitere Einstellungen. Drucken ist unter Windows und macOS ungeprüft. Eine Verschlüsselung der Sicherungen mit Kennwort ist eine Idee; zu klären wären vergessene Kennwörter und die Verträglichkeit mit der CLI.

### Bewusst belassene Restrisiken

- Das Aufräumen löscht eine Datei `database.sqlite` in einem Ordner, der wie der eigene Zwischenordner `.mittagsband.sqlite.neu-…` heißt.
- Lässt sich nach dem Einspielen der neue Dateiname nicht dauerhaft bestätigen, meldet das Programm trotzdem Erfolg. Nach einem Stromausfall wäre schlimmstenfalls die Sicherung erneut einzuspielen; die alte Datei ist noch da.
- Stimmt der Benutzer im Dateidialog dem Überschreiben zu, prüft das Programm nicht, ob dort inzwischen eine andere Datei liegt.
- Ein harter Verweis auf eine Datenbank gilt als eigene Planung mit eigener Sperre. Solche Dateien abzuweisen, könnte Datenordner sperren, die ein Sicherungsprogramm über harte Verweise sichert.
- Antwortet ein Laufwerk nach einer Minute nicht, lässt sich das Fenster schließen. Ob die Sicherung noch fertig wurde, zeigt sich erst beim nächsten Blick auf die Datei.
- Scheitert unter Linux ohne Desktop-Portal ein gestartetes `zenity`, sieht das wie „Abbrechen“ aus.
- Beim Einspielen prüft das Programm nicht, ob die gespeicherten Historiengewichte zu den früheren Perioden der Sicherung passen. Bei veralteten Läufen weichen sie regulär ab, etwa nach dem Löschen einer Vorperiode. Bei gültigen Läufen fiele eine von Hand geänderte Sicherung nicht auf, wenn auch der Zielwert passend geändert ist oder in einer Vorperiode nur ein unerfüllter Wunsch ergänzt oder entfernt wurde. Das Programm selbst erzeugt solche Sicherungen nicht; eine erneute Verteilung rechnet richtig.
- Zwei gleichzeitige Aufrufe von `solver install` sind nicht gegeneinander gesperrt; eine fertige gültige Installation bleibt aber erhalten.
- Stürzt das eingebaute HiGHS ab oder reicht der Arbeitsspeicher nicht für das Modell, endet das ganze Programm. Gespeicherte Daten bleiben erhalten; die laufende Verteilung ist verloren.

## Eingebautes HiGHS

Prototyp zu [Issue 11](https://github.com/DonKonfetti/Mittagsband/issues/11), beauftragt am 25.12.2026: HiGHS statisch einbinden und im selben Prozess aufrufen. Ein Abbruch per Callback und kleine Überschreitungen des Zeitlimits sind für den Benutzer in Ordnung. Bestandteile und Lizenzen nennt die [Bereitstellung von HiGHS](Lizenzprüfung-HiGHS.md).

- [x] CLI und Oberfläche verteilen ohne Installation und Netz; der Installationsdialog der Oberfläche ist entfernt.
- [ ] Native Abnahme durch die [Pipeline](../.github/workflows/rust.yml) unter Windows/x64, Linux/x64 und macOS/ARM64. Unter Windows ist dabei vor allem die statische Visual-C++-Laufzeit offen.
- [ ] Danach entscheiden: endgültig übernehmen und `solver install`, `solver_path` samt externem Prozess entfernen, oder zum externen HiGHS zurückkehren.

## Betriebsprotokoll

Das Programm führt ein lokales Protokoll ohne personenbezogene Daten und überträgt es nie. Verhalten und Format beschreibt die [README der Oberfläche](../crates/mittagsband-desktop/README.md#betriebsprotokoll).

- [ ] **P1 – Protokolldatei:** umgesetzt; der Nachweis unter Windows und macOS fehlt. Die sechs Korrekturen aus dem zweiten Review hat niemand unabhängig geprüft, darunter die Sperre gegen Exporte auf eine Protokolldatei. Fest im Programm stehende Fehlertexte erscheinen im Protokoll. Dass keine zur Laufzeit erzeugten dazugehören, sichert eine Regel und nicht der Compiler.
- [ ] **P2 – Weitergabe und Fehler-ID:** Bei internen Fehlern zeigt der Dialog eine Kennung, die auch im Protokoll steht. „Protokoll speichern …“ legt eine Kopie zur Weitergabe ab.
- [ ] **P3 – Solver und CLI:** Solverläufe mit Modellgröße, Status und Exitcode festhalten. Die CLI schreibt in dieselben Dateien; stdout und stderr bleiben unverändert.

## Offen – MCP-Server über stdio

Benutzerwunsch vom 05.12.2026: Ein Coding-Agent soll den vollständigen Funktionsumfang des Kerns über einen lokalen MCP-Server nutzen können. Die Umsetzung folgt nach dem Aufräumen und ist noch nicht beauftragt. Werkzeuge, Datenmodell, Freigaben, Einrichtung und die Pakete M1 bis M6 beschreibt das [Konzept](MCP-Agentenanbindung.md) als Vorschlag.

Vom Benutzer am 23.12.2026 bestätigt: echte Schülernamen, Freigabe im Agentenprogramm mit vorheriger Sicherung, zuerst Claude Code, Codex mit ChatGPT-Desktop und Claude Desktop. Am 24.12.2026 angepasst: Umsetzung nach T4; nur M5 und M6 warten auf T5, weil erst sie fertige Programme weitergeben.

- [ ] Abbildung der Kernfunktionen festlegen: Datenpflege, Import/Export, Analyse, Verteilung, Ergebnisse und Einstellungen.
- [ ] Lokaler Start über stdio. Fachregeln, atomare Änderungen, Revisionsprüfung, Fehlercodes und Zustimmung zu Solverdownloads bleiben erhalten; auf stdout steht nur das Protokoll.
- [ ] Lange Berechnungen, Fortschritt, Abbruch, Datenverzeichnis und Dateizugriffe klären. Automatisierte Prüfungen und Nutzungsdokumentation.

## Import behält fehlende Felder

Entschieden am 24.12.2026: Fehlende Attribute, Kursleitung oder Variante bleiben beim Import erhalten. Entfallen Werte durch leere oder unvollständige Angaben, ist eine Bestätigung nötig; `--strict` bleibt auf Wünsche beschränkt. Die Regeln stehen in der [Planung](Mittagsband-Planung.md#wünsche).

- [x] Import, Export, Vorschau und Tests umsetzen.
- [ ] Native Abnahme durch die [Pipeline](../.github/workflows/rust.yml).

## Stammgruppen

Beauftragt am 25.12.2026 in [Issue 6](https://github.com/DonKonfetti/Mittagsband/issues/6): optionales Feld je Schuljahr und Listen je Stammgruppe nach der Verteilung. Regeln stehen in der [Planung](Mittagsband-Planung.md#datenmodell).

- [x] Datenmodell, Import, Export, CLI, Oberfläche, Druck und Tests umsetzen.
- [ ] Native Abnahme durch die [Pipeline](../.github/workflows/rust.yml). Das Drucken ist nur unter Linux geprüft.

## Zurückgestellt

- **Excel-Import und -Export:** Arbeitsmappen mit mehreren Tabellenblättern für Benutzer mit wenig IT-Kenntnissen, einschließlich Vorlage und Fehlerangaben mit Blatt und Zeile. Als eigener Adapter mit den vorhandenen Fachregeln. Zurückgestellt am 08.10.2026.
- **Browserclient mit gehostetem Kern:** Idee vom 15.11.2026, nicht beauftragt. Vorab zu klären wären Betriebsumfang, Mandanten, Rollen, Anmeldung, Hosting und Datensicherung.
