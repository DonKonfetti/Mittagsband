# Desktop-Stil

Gestaltungsregeln der Tauri-Oberfläche. Alle Farben und Maße stehen in [`ui/style.css`](../crates/mittagsband-desktop/ui/style.css), das Verhalten in [`ui/app.js`](../crates/mittagsband-desktop/ui/app.js). Die Bedienung beschreibt die [README des Desktop-Crates](../crates/mittagsband-desktop/README.md), Bau und Prüfung die [Entwicklerseite](../crates/mittagsband-desktop/Entwicklung.md).

## Aufbau

- Links stehen die Schuljahre mit ihren Perioden, darüber „Neue Periode“. Rechts führen fünf Schritte durch die geöffnete Periode: Schüler, Kurse, Wünsche, Verteilen und Listen. Jeder Schritt zeigt seinen Stand als Text und nicht nur als Farbe; bis 900 Pixel Fensterbreite entfällt dieser Text.
- In der Seitenleiste steht das Neueste oben. Schuljahre sind kräftige Zeilen mit Pfeil, ihre Perioden stehen eingerückt an einer Linie darunter. Eingeklappte Schuljahre nennen die Zahl ihrer Perioden, bei veralteten Verteilungen stattdessen deren Zahl in Ocker. Ein einzelnes Schuljahr und eines ohne Periode haben keinen Pfeil. Vorlesehilfen hören „Schuljahr“ vor der Jahreszahl.
- Alle Ansichten bleiben bis 800 Pixel Fensterbreite ohne seitlichen Überlauf bedienbar; breite Tabellen scrollen für sich.
- Bearbeitet wird in Dialogen. Titel und Schalter bleiben sichtbar, der Inhalt scrollt.
- Die Einstellungen sind in Bereiche gegliedert: links die Auswahl, rechts nur der gewählte Bereich. Der Dialog ist immer gleich hoch, ein längerer Bereich scrollt für sich. Neue Einstellungen kommen in einen passenden oder einen eigenen Bereich.
- Überschriften in den Bereichen sind 17 Pixel groß, Zeilentitel 15 und Erläuterungen 14. Zwischen Abschnitten steht deutlich mehr Abstand als zwischen Zeilen. Erläuterungen bleiben kurz; Hinweise auf unverschlüsselte Schülerdaten und zum Datenschutz entfallen dabei nicht.

## Farben und Schrift

- Farben sind als Variablen unter `:root` festgelegt. Blau kennzeichnet Hauptaktion, Auswahl und Fokus, Grün Erledigtes, Ocker Warnungen und Rot Fehler und Löschen.
- Das Gelb `#ffc94d` des Mittagsbands kommt nur im Logo vor, weil Ocker in der Oberfläche für Warnungen steht.
- Je Dialog gibt es höchstens eine blaue Hauptaktion. In den Ansichten ist zusätzlich der Schalter zum nächsten Schritt blau. Lösch-Schalter haben dieselbe Form wie andere Schalter, dazu eine hellrote Fläche und in Dialogen einen Papierkorb. Wiederholt sich der Schalter in jeder Zeile einer längeren Liste wie bei den automatischen Kopien, genügt der Papierkorb (`icon`); Tooltip und `aria-label` nennen dann die Aktion. Kräftiges Rot bestätigt das Löschen erst in der Rückfrage.
- Die Oberfläche verwendet installierte Schriften: Liberation Sans, sonst Arial oder Helvetica. Eine Schriftdatei wird nicht mitgeliefert.
- Der Fokusrahmen erscheint nur bei Bedienung mit der Tastatur, in Eingabefeldern immer. Setzt das Programm nach einem Mausklick den Fokus, bleibt er unsichtbar; die nächste Taste zeigt ihn.
- Es gibt eine helle und eine dunkle Darstellung. Beide verwenden dieselben Variablen; neue Regeln nennen keine Farbwerte, ausgenommen Weiß auf farbigen Flächen. Gedruckt wird immer hell.
- Text und Flächen haben eigene Farben: `--blue`, `--ok` und `--bad` für Text und Linien, `--fill`, `--okfill` und `--badfill` für Flächen mit weißer Schrift. Im Dunkeln ist die Textfarbe heller als die Fläche. Text erreicht in beiden Darstellungen einen Kontrast von mindestens 4,5:1.
- Der Schalter für Hell und Dunkel steht oben rechts in jeder Ansicht. Er zeigt als Symbol, wohin er wechselt.

## Formulare

- Beschriftungen stehen dicht über ihrer Eingabe. Ein roter Stern markiert Pflichtfelder. Einzeilige Felder sind 38 Pixel hoch und richten Text, Platzhalter und Cursor vertikal mittig aus. Den Pfeil von Auswahllisten zeichnet `style.css` selbst, mit gleichem Randabstand wie der Text; bei erzwungenen Farben gilt der des Systems.
- Neue Eingaben verwenden `field`, `group` und `dialog` aus `ui/app.js`. Damit stehen Fehler am Feld, das erste fehlerhafte Feld erhält den Fokus, und die Meldung verschwindet bei der nächsten Eingabe.
- Datumsfelder verwenden `dateField` und im `init` des Dialogs `calendars`. Der Kalender ist selbst gezeichnet, weil `type=date` je nach System anders aussieht und Tag und Monat vertauschen kann. Eintippen bleibt immer möglich; der Schalter im Feld ist deshalb kein eigener Halt für die Tabulatortaste.
- Mehrfachauswahlen verwenden `chips`: einzelne Tasten ohne Kästchen, Ausgewähltes ist blau gefüllt, die Breite ändert sich beim Anklicken nicht. Die Klassen 1 bis 10 bilden mit `chips(…,'bar')` eine zusammenhängende, immer einzeilige Leiste mit dünnen Trennlinien.
- Jede Taste enthält ein echtes, nur optisch verstecktes Kontrollkästchen. Es darf nicht mit `display:none` entfallen, sonst fehlen Tabulator, Leertaste und die Ansage durch Vorlesehilfen. Der Fokusrahmen liegt um die Taste; `overflow:hidden` würde ihn in der Leiste abschneiden.
- Einzelne Kästchen (`ck` und in Tabellen) zeichnet `style.css` selbst: 18 Pixel, abgerundet, ausgewählt blau mit dünnem weißem Haken. Gesperrtes ist blasser. Bei erzwungenen Farben (Windows-Kontrastmodus) gelten Systemfarben.
- Die Oberfläche prüft nur, was ohne Datenbestand erkennbar ist, etwa leere Pflichtfelder. Fachregeln, Folgen und Revisionsschutz prüft der Kern. Schlägt das Speichern fehl, bleiben Datenbestand und Eingaben erhalten. Nur wenn der Stand inzwischen an anderer Stelle geändert wurde oder unklar ist, ob gespeichert wurde, lädt die Oberfläche neu und schließt das veraltete Formular.
- Rückmeldungen gehören zur auslösenden Aktion. Vor Verlusten nennt eine Rückfrage die Folgen; der Fokus liegt dabei zuerst auf „Abbrechen“.
