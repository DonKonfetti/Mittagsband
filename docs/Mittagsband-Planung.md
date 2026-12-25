# Fachliche Planung

Bestätigte Anforderungen und Regeln. Felder und Dateien beschreibt das [Datenformat](Datenformat.md), offene Punkte stehen in den [Aufgabenpaketen](Aufgabenpakete.md).

## Aufgabe

Eine Schule bietet an festen Wochentagen Kurse an. Das Programm verteilt die Schüler optimal oder nahezu optimal auf diese Angebote. Teilnahmebedingungen **müssen** eingehalten werden, Wünsche **sollen** so weit wie möglich erfüllt werden. Jeder Teilnehmer erhält an jedem Veranstaltungstag genau einen Kurs, auch ohne Wunsch.

- Gerechnet wird mit 300 bis 500 Schülern.
- Anzahl und Auswahl der Wochentage sind je Periode frei. Die Oberfläche bietet Montag bis Freitag an, Samstag und Sonntag nur, wenn die Periode oder eine gewählte Quelle sie schon enthält. Zum Verteilen braucht eine Periode mindestens einen Tag; die Oberfläche verlangt ihn schon beim Anlegen. Die Tage sind unabhängig voneinander: Wer montags Kurs A besucht, muss das mittwochs nicht tun.
- Das Programm arbeitet lokal, ohne externen Dienst und ohne Datenbankserver, unter Windows/x64, Linux/x64 und macOS/ARM64. Je Plattform genügt eine ausführbare Datei. Intel-macOS ist nicht vorgesehen.
- CLI und Desktop-Oberfläche sind zwei Programme mit demselben Kern und Datenbestand.
- HiGHS berechnet die Verteilung und ist im Programm [eingebaut](Lizenzprüfung-HiGHS.md); es braucht dafür weder Download noch Netz.
- Dateiformate bleiben vom Fachmodell getrennt, damit Excel später als weiterer Adapter hinzukommen kann.

## Glossar

| Begriff | Bedeutung |
| --- | --- |
| Schuljahr | Bündelt die jährlichen Schülerdaten; Startjahr 2026 heißt „2026/27“. |
| Periode | Planungszeitraum innerhalb eines Schuljahres, etwa ein Halbjahr. |
| Veranstaltungstag | Wochentag einer Periode, an dem alle Teilnehmer je einen Kurs besuchen. |
| Stammgruppe | Jahrgangsgemischte Klasse wie „Koalas“, meist über drei Klassenstufen (etwa 1–3). |
| Kurs | Name und Leitung, wiederverwendbar über Tage und Perioden. |
| Kursangebot | Durchführung eines Kurses an einem Veranstaltungstag mit eigenen Bedingungen und eigener Kapazität. |
| Teilnahme | Aufnahme eines Schülers in eine Periode; gilt für alle ihre Tage. |
| Wunsch | Gewünschtes Angebot mit Priorität; 1 ist der höchste Wunsch. |
| Zuteilung | Angebot, das ein Schüler an einem Tag tatsächlich besucht. |
| Tages-Score | Bewertung eines Tages nach der erfüllten Wunschpriorität. |
| Periodenmittel | Mittelwert der Tages-Scores eines Schülers über alle Tage einer Periode (Wunscherfüllungsgrad). |
| Historie | Mittelwert der gültigen früheren Perioden eines Schülers, wobei nur Tage mit Wunsch zählen. |

## Datenmodell

`||` bedeutet genau eins, `o{` null bis viele, `o|` null oder eins.

```mermaid
erDiagram
    SCHUELER ||--o{ SCHUELER_IM_SCHULJAHR : hat
    SCHULJAHR ||--o{ SCHUELER_IM_SCHULJAHR : umfasst
    SCHULJAHR ||--o{ PERIODE : umfasst
    SCHUELER_IM_SCHULJAHR ||--o{ TEILNAHME : nimmt_teil
    PERIODE ||--o{ TEILNAHME : enthaelt
    PERIODE ||--o{ VERANSTALTUNGSTAG : hat
    KURS ||--o{ ANGEBOT : hat
    VERANSTALTUNGSTAG ||--o{ ANGEBOT : umfasst
    ANGEBOT ||--o{ TEILNAHMEBEDINGUNG : hat
    TEILNAHME ||--o{ WUNSCH : aeussert
    ANGEBOT ||--o{ WUNSCH : betrifft
    TEILNAHME ||--o{ ZUTEILUNG : erhaelt
    ANGEBOT ||--o{ ZUTEILUNG : zugeordnet
    PERIODE ||--o| LAUFNACHWEIS : besitzt
    TEILNAHME ||--o| PERIODENMITTEL : erhaelt
```

- **Schüler** haben eine stabile ID über alle Schuljahre; Namen begründen keine Identität. Vorname, Nachname, Geschlecht und dauerhafte Attribute gehören zum Schüler, Klassenstufe, Stammgruppe, Status (aktiv, inaktiv, ausgeschieden) und jährliche Attribute zum Schuljahr. Das Geschlecht lässt sich nach dem Anlegen nicht mehr ändern. Ein Schüler lässt sich nicht löschen, solange Schuljahresdaten, Teilnahmen oder Ergebnisse auf ihn verweisen.
- **Schuljahre** haben ein eindeutiges, unveränderliches Startjahr und keinen eigenen Zeitraum. Perioden liegen zwischen dem 1. Januar des Startjahres und dem 31. Dezember des Folgejahres und überlappen einander auch über Schuljahre hinweg nicht. Die Periodendaten bestimmen die Reihenfolge der Historie, nicht das Startjahr.
- **Teilnehmer** einer neuen Periode sind zunächst alle aktiven Schüler des Schuljahres. Danach ändert sich die Liste nur ausdrücklich; Statuswechsel und neue Schüler führen zu einem Hinweis. Hinzufügen lässt sich jeder Schüler des Schuljahres, unabhängig vom Status.
- **Kurse** mit gleichem Namen sind derselbe Kurs. Bedingungen gehören immer zum Angebot, nie zum Kurs. Mehrere Angebote desselben Kurses am selben Tag sind möglich und werden über ihre Variante unterschieden.
- **Klassenstufe, Stammgruppe und Attribute** gelten in ihrem aktuellen Stand; frühere Werte innerhalb eines Schuljahres werden nicht gespeichert.
- **Stammgruppen** sind freiwillig und bestehen nur aus ihrem Namen; gleiche Schreibweise bedeutet gleiche Gruppe, überflüssiger Leerraum zählt nicht. Sie dienen der Anzeige und den Listen nach der Verteilung, sind keine Teilnahmebedingung und beeinflussen weder Wünsche noch Verteilung.

### Teilnahmebedingungen

Möglich sind Teilnehmergrenze, Klassenstufen, Geschlechter und Attribute mit einem erwarteten Wert. Alle Bedingungen eines Angebots müssen erfüllt sein; mehrere Klassenstufen oder Geschlechter in einer Bedingung sind Alternativen. Ohne Bedingung darf jeder teilnehmen. Eine Bedingung erlaubt die Teilnahme und erzwingt sie nicht.

Der Wert aus dem Schuljahr hat Vorrang vor dem dauerhaften, auch ein ausdrückliches `false`. Fehlt ein Attribut, ist die Bedingung nicht erfüllt, auch nicht bei erwartetem `false`. Werte werden nicht ineinander umgewandelt: `"ja"`, `1` und `true` sind verschieden. Neue Attribute brauchen keine Programmänderung. ODER-Verknüpfungen, Vergleiche und Formeln gibt es nicht.

## Schuljahre und Perioden anlegen

Beim **Schuljahr** kann ein früheres als Quelle dienen; die CLI verwendet das unmittelbar vorangehende, die Oberfläche das jüngste. Eine Vorschau schlägt vor:

- Aktive Schüler unter Klasse 10 sind ausgewählt und steigen eine Klasse auf, bei mehreren Jahren Abstand entsprechend mehr.
- Inaktive Schüler sind abgewählt und bleiben bei Aufnahme inaktiv.
- Zehntklässler sind abgewählt, lassen sich aber aufnehmen, etwa als Wiederholer. Liegen mehrere Jahre dazwischen, gilt das für alle, die rechnerisch über Klasse 10 hinaus wären.
- Ausgeschiedene Schüler fehlen.
- Stammgruppe und jährliche Attribute werden unverändert übernommen. Wer die Stammgruppe wechselt, etwa von Klassenstufe 3 auf 4 oder von 6 auf 7, wird danach von Hand umgestellt.

Auswahl, Klassenstufe, Stammgruppe, Status und Attribute lassen sich vor dem Speichern ändern; die Oberfläche bietet in der Vorschau nur Auswahl und Klassenstufe. Neue Schüler kommen erst danach hinzu.

Bei der **Periode** kann jede vorhandene als Quelle dienen. Tage, Wunschmaximum, Scores und Angebote samt Bedingungen werden vorgeschlagen, Bezeichnung und Zeitraum nicht. Angebote erhalten eigene IDs; Änderungen wirken nicht auf die Quelle zurück. Entfällt ein Tag, muss jedes seiner Angebote einem anderen Tag zugeordnet oder abgewählt werden; die Oberfläche übernimmt solche Angebote nicht. Teilnehmer, Wünsche und Ergebnisse werden nie übernommen.

Die Oberfläche leitet das Schuljahr aus dem Beginn der Periode ab: Ab dem 1. Juli zählt das neue. Fehlt es, entsteht es zusammen mit der Periode. Ein geänderter Beginn darf die Periode nicht in ein anderes Schuljahr verschieben.

## Wünsche

Je Tag sind null bis `max_wishes` Wünsche für verschiedene Angebote möglich, zunächst zwei. Wählbar sind Angebote des Tages, deren Bedingungen der Schüler erfüllt. Die Teilnehmergrenze beschränkt die Zuteilung, nicht die Wünsche: Ein überbuchter Wunsch bleibt gültig.

Beim **Import** gilt:

- Ungültige Wünsche werden mit Schüler, Tag, Priorität und Grund gemeldet und übersprungen. Sie verdrängen keine gespeicherten.
- Bei mehrfach gewünschtem Angebot bleibt die höchste Priorität. Verschiedene Angebote mit derselben Priorität entfallen alle.
- Ein neues Angebot ersetzt den gespeicherten Wunsch mit derselben Priorität. Ein schon gewünschtes Angebot rückt nur auf die angegebene Priorität. Die übrigen Wünsche behalten ihre Reihenfolge und füllen freie Prioritäten; nur was über das Maximum hinausgeht, entfällt.
- Danach wird lückenlos ab 1 nummeriert; auch ein einzelner Zweitwunsch rückt auf 1. Unveränderte gespeicherte Listen behalten ihre Prioritäten.
- Derselbe Import ein zweites Mal ändert nichts.
- `--strict` speichert nichts, wenn ein Wunsch zu bereinigen wäre oder gespeicherte Wünsche entfielen. Lücken allein sind kein Hindernis.

Fehlerhafte Grunddaten brechen jeden Import vollständig ab. Datensätze werden anhand ihrer ID aktualisiert oder ergänzt, Kurse auch anhand ihres Namens; nicht genannte bleiben erhalten. Für Attribute, Stammgruppe, Kursleitung und Variante eines genannten Datensatzes gilt:

- Fehlt das Feld, bleibt der gespeicherte Wert erhalten.
- Ein ausdrücklich leeres Feld löscht ihn.
- Angegebene Attribute ersetzen den ganzen Satz; nicht aufgeführte entfallen.
- Entfallen dadurch gespeicherte Werte, werden sie angezeigt und müssen bestätigt werden. `--strict` bricht deshalb nicht ab.

Bei neuen Datensätzen, beim vollständigen Ersatz und beim Wiederherstellen bedeutet ein fehlendes Feld „leer“.

## Verteilung

Zuerst wird geprüft, ob alle Teilnehmer an allen Tagen einen zulässigen Platz finden, auch bei Engpässen aus dem Zusammenspiel von Plätzen und Bedingungen. Geht das nicht, nennt die Meldung Tage, Ursache, betroffene Schüler und fehlende Plätze; die Verteilung startet nicht.

### Scores

Der Erstwunsch zählt immer 1, kein erfüllter Wunsch immer 0. Weitere Prioritäten haben je Periode festgelegte Werte dazwischen, zunächst 1/2 für den Zweitwunsch. Eine höhere Priorität zählt nie weniger als eine niedrigere. Alle Werte werden exakt als Brüche berechnet und gespeichert. Ob ein Wunsch erfüllt ist, entscheidet die Zuteilung, nicht der Score: Auch ein erfüllter Wunsch mit Score 0 gilt als erfüllt.

### Ziele

Verbindliche Reihenfolge; ein späteres Ziel entscheidet nur zwischen Verteilungen, die bei den früheren gleich gut sind:

1. Möglichst wenige Schüler ohne einen einzigen erfüllten Wunsch in der Periode.
2. Höchste historisch gewichtete Wunschabdeckung.
3. Höchste Summe aller Tages-Scores.

Für Ziel 2 gilt:

- `h_i` ist die Historie von Schüler i. Je gültiger früherer Periode zählt der Mittelwert seiner Tages-Scores über die Tage, für die er mindestens einen gültigen Wunsch hatte; daraus wird der Mittelwert gebildet, jede Periode gleich stark.
- Tage ohne Wunsch zählen nicht, eine Periode ganz ohne Wunsch entfällt. Sonst wäre später im Vorteil, wer keine Wünsche abgibt. Verworfene ungültige Wünsche gelten dabei als nicht abgegeben.
- Bleibt keine Periode übrig, gibt es keine Historie; das ist nicht dasselbe wie 0.
- `m` ist der Mittelwert der Historien aller Teilnehmer, die eine haben.
- `w_i = m - h_i`, ohne Historie `w_i = 0`.
- `c_i` ist 1, wenn Schüler i mindestens einen Wunsch erhält, sonst 0.
- Maximiert wird die Summe aller `w_i * c_i`.

Die Historie kann deshalb höher sein als das angezeigte Periodenmittel, das weiterhin alle Tage umfasst: Bei zwei Tagen und nur einem Wunsch, der erfüllt wurde, ist das Periodenmittel 1/2, für die Historie zählt 1.

Wer bisher schlechter wegkam, hat damit Vorrang, wenn nicht alle einen Wunsch erhalten können. Weitere erfüllte Wünsche desselben Schülers zählen hier nicht. Zwischen vollständig gleichwertigen Verteilungen gibt es keine weitere Auswahlregel. Die [Bewertungsfälle](../examples/evaluation/README.md) rechnen die Regeln an kleinen Beispielen vor.

### Zeitbudget

Prüfung und Optimierung haben zusammen standardmäßig 60 Sekunden. Läuft die Zeit ab, wird die beste vollständige Verteilung gespeichert und gekennzeichnet, falls die Optimalität nicht bewiesen ist. Gibt es keine, bleibt alles unverändert. Ein Zeitlimit beweist keine Unlösbarkeit.

Das eingebaute HiGHS prüft Zeitlimit und Abbruch nur zwischen seinen Rechenschritten. Kleine Überschreitungen sind zulässig (Entscheidung vom 25.12.2026); auch eine etwas zu spät gelieferte Verteilung wird gespeichert.

## Ergebnisse

- Je Periode gibt es ein Ergebnis mit Laufnachweis: Ziele, verwendete Scores, Wunschmaximum, Solverstatus und Historiengewichte. Eine neue Verteilung ersetzt beides gemeinsam und nummeriert die Wünsche der Periode lückenlos.
- Gespeichert wird nur vollständig geprüft und in einem Schritt. Hat sich der Datenbestand während der Berechnung geändert, wird das Ergebnis abgewiesen. Fehler und Abbruch lassen den alten Stand bestehen.
- Neue Scores wirken nicht auf frühere Perioden zurück.
- Ausgewiesen werden Durchschnitt, Minimum und Verteilung der Periodenmittel sowie die Schüler ohne erfüllten Wunsch, getrennt nach solchen ohne gültige Wünsche und solchen, bei denen keiner erfüllt wurde.

### Veraltung

Ändert sich etwas, wovon ein Ergebnis abhängt, wird es veraltet: Teilnehmer, Tage, Angebote, Bedingungen, Wünsche, Scores, berechtigungsrelevante Schülerdaten oder die Historie aus früheren Perioden. Klassenstufe und Attribute zählen nur, wenn eine Bedingung der Periode sie nennt. Ergebnisse von Schülern, die in einer früheren Periode keinen Wunsch hatten, gehören nicht dazu. Das setzt sich auf spätere Perioden fort. Ist ein Ergebnis schon veraltet, wirken weitere Änderungen daran nicht auf spätere gültige. Reine Anzeigedaten wie Namen oder Stammgruppen und ein erneuter Import derselben Daten ändern nichts. Veraltete Ergebnisse bleiben sichtbar und gekennzeichnet, zählen aber nicht zur Historie; ihre Zahl der Schüler ohne gültige Wünsche ist nicht mehr verfügbar, weil der damalige Wunschstand nicht gespeichert wird.

### Löschen und Ändern

Bevor Datensätze entfallen, werden die Folgen angezeigt und bestätigt; gespeichert wird in einem Schritt. In der CLI gilt das auch für entfallende Attribute, Stammgruppen, Kursleitungen, Varianten und Bedingungen, nicht aber für geänderte.

| Änderung | Folge |
| --- | --- |
| Teilnehmer entfernen | Seine Wünsche und Ergebnisse der Periode entfallen; die übrigen veralten. |
| Angebot löschen oder verschieben, Tag entfernen | Zugehörige Wünsche und Zuteilungen sowie alle Periodenmittel der Periode entfallen; die übrigen Zuteilungen veralten. |
| Bedingung, Klassenstufe oder Attribut ändern | Ungültig gewordene Wünsche entfallen in allen betroffenen Perioden; ein [vollständiger Ersatz](CLI-Schuljahre.md#import-und-export) bricht stattdessen ab. |
| Periode löschen | Teilnehmerliste, Tage, Angebote, Wünsche und Ergebnisse entfallen; Schüler, Kurse und Schuljahr bleiben. |
| Schuljahr löschen | Schuljahresdaten und alle Perioden entfallen; andere Schuljahre und Kurse bleiben. |

Wer einen Tag entfernt, muss seine Angebote zugleich verschieben oder löschen; nur mit der ganzen Periode entfallen sie von selbst. Ein Tag gehört fest zu seiner Periode und behält seinen Wochentag, sonst wanderten Wünsche und Ergebnisse ohne Hinweis mit; für einen anderen Wochentag braucht es einen neuen Tag (Entscheidung vom 25.12.2026). Ein Angebot lässt sich nur innerhalb seiner Periode verschieben; für eine andere Periode braucht es ein neues Angebot mit eigener ID. Auch sein Kurs steht fest, sonst gälten die Wünsche ohne Hinweis für den neuen Kurs.

Verbleibende Wünsche rücken auf. Schüler, auf die danach weder Schuljahresdaten noch ein Laufnachweis verweisen, löscht die Oberfläche mit und nennt ihre Zahl; das gilt auch, wenn eine neue Verteilung den letzten Laufnachweis ersetzt. Die CLI behält sie.
