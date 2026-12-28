# Bewertungsfälle: knappe Plätze und Fairness

Neun vollständig synthetische Modellfälle. Sie verkleinern typische Konflikte auf zwei oder drei Schüler, damit jede Entscheidung von Hand nachvollziehbar ist. Sie ersetzen keine Bewertung echter Schuldaten.

Die am 09.10.2026 nach Bewertung von F02 bestätigte Reihenfolge lautet: möglichst wenige Schüler ohne einen einzigen erfüllten Wunsch, dann historisch gewichtete Wunschabdeckung, anschließend höchste Gesamtpunktzahl. Scores bleiben 1 für Erstwunsch, 1/2 für Zweitwunsch und 0 ohne erfüllten Wunsch. Ziel 2 summiert die historischen Zusatzgewichte für diejenigen Schüler, die mindestens einen Wunsch erhalten, einmal je Schüler und Periode. Es verwendet keine aktuellen Score-Mittelwerte. Ein positiver oder negativer Zielwert ist kein eigenständiges Gütesiegel. Wenn alle Schüler einen Wunsch erhalten, ist diese Stufe konstant und die Gesamtpunktzahl entscheidet.

[cases.json](cases.json) enthält die **von Hand abgeleiteten Erwartungen**. Die neun Eingabedateien enthalten bei Historienfällen vollständige frühere Zuteilungen, Wünsche und Periodenscores. Der Robotikplatz war dort ebenfalls knapp; frühere Scores werden nicht frei ohne zugehörige Zuteilungen erfunden.

## Überblick

Die Gesamtpunktzahl summiert alle Tages-Scores. Durchschnitt und Minimum beziehen sich auf die Periodenmittel je Schüler. „Ohne Wunsch“ zählt Schüler ohne einen einzigen erfüllten Wunsch in der aktuellen Periode, auch wenn sie keine Wünsche eingegeben haben.

| Fall | Schwerpunkt | Ohne Wunsch | Gesamtpunktzahl | Durchschnitt | Minimum | Historischer Zielwert |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| [F01](01-abdeckung.json) | Wunschabdeckung bei gleichen Punkten | 0 | 2 | 1/2 | 1/2 | 0 |
| [F02](02-historie-vor-score.json) | Historischer Ausgleich mit Aufrücken | 1 | 1 | 1/2 | 0 | 1/2 |
| [F03](03-historischer-ausgleich.json) | Historie bei gleichwertigen Wünschen | 1 | 1 | 1/2 | 0 | 1/2 |
| [F04](04-neue-schuelerin.json) | Mehrere Vorperioden und neue Schülerin | 1 | 2 | 2/3 | 0 | 1/8 |
| [F05](05-berechtigungen.json) | Attributbedingungen und Bereinigung | 0 | 3 | 1 | 1 | 0 |
| [F06](06-engpass.json) | Kombinierter Berechtigungsengpass | keine Verteilung | – | – | – | – |
| [F07](07-ohne-wuensche.json) | Teilnahme ohne Wünsche | 1 | 1 | 1/2 | 0 | 0 |
| [F08](08-gleichstand.json) | Gleichwertige Gewinner ohne Historie | 1 | 1 | 1/2 | 0 | 0 |
| [F09](09-tage-ohne-wunsch.json) | Tage und Perioden ohne Wunsch in der Historie | 2 | 1 | 1/3 | 0 | 1/4 |

Alle acht lösbaren Fälle erreichen drei nachgewiesene Ziele. Die zweite Stufe ist ohne Historie ein konstantes Ziel. F06 wird bereits in der Machbarkeitsprüfung mit einem fehlenden zulässigen Platz abgebrochen; es gibt keinen Score oder Solverstatus für eine fertige Verteilung.

## F01: Ein Wunsch für beide

Robotik hat am Dienstag und Donnerstag jeweils einen Platz. Anna wünscht Robotik an beiden Tagen als Erstwunsch. Ben hat ausschließlich am Dienstag einen Wunsch auf Robotik eingetragen, ursprünglich als Priorität 2. Nach der am 10.10.2026 bestätigten Bereinigung ist dieser alleinige gültige Wunsch Priorität 1. Die Kreativwerkstatt bietet genug Ersatzplätze.

| Schüler | Dienstag | Donnerstag | Periodenmittel |
| --- | --- | --- | ---: |
| Anna | Ersatzkurs, 0 | Robotik, Erstwunsch, 1 | 1/2 |
| Ben | Robotik, aufgerückter Erstwunsch, 1 | Ersatzkurs, 0 | 1/2 |

Jeder bekommt mindestens einen Wunsch; die Gesamtpunktzahl ist nun 2. Anna könnte stattdessen beide Robotikplätze bekommen: Die Punktzahl wäre ebenfalls 2, aber Ben bliebe ohne erfüllten Wunsch. Ziel 1 entscheidet für die dargestellte Verteilung. Die frühere Bewertung vor dem Aufrücken ergab 3/2 Punkte und bleibt nur als damalige Bewertung relevant. Zusätzliche Solver-Regressionstests prüfen weiterhin den Vorrang der Abdeckung trotz einer tatsächlich höheren alternativen Punktzahl.

**Fachlich bestätigt am 09.10.2026:** Beide sollen einen Wunsch erhalten. Die am 10.10.2026 bestätigte neue Nummerierung verändert Bens Score, nicht die gewünschte Zuteilung.

## F02 und F03: Historie entscheidet, wer einen Wunsch erhält

Anna hatte in der Vorperiode Score 0, Ben Score 1. Der historische Vergleichsmittelwert ist 1/2; Anna bekommt Gewicht +1/2, Ben −1/2. In der aktuellen Periode gibt es einen Robotikplatz und ausreichend Ersatzplätze.

| Fall | Annas Wunsch | Bens Wunsch | Robotikplatz | Aktuelle Scores Anna / Ben | Grund |
| --- | --- | --- | --- | --- | --- |
| F02 | Alleiniger Wunsch, von 2 auf 1 aufgerückt | Erstwunsch | Anna | 1 / 0 | Gleich viele Schüler mit erfülltem Wunsch; historische Abdeckung entscheidet vor der Gesamtpunktzahl. |
| F03 | Erstwunsch | Erstwunsch | Anna | 1 / 0 | Historische Abdeckung entscheidet; Gesamtpunktzahl ist ebenfalls gleich. |

Anna erhält in beiden Fällen einen Wunsch; der historische Zielwert ist +1/2. Bens hypothetischer Gewinn hätte Wert −1/2. Durch die neue Nummerierung ergibt F02 nun ebenfalls Score 1 für Anna. Eine neue Solver-Regression mit einem gültigen Erstwunsch ohne freien Platz prüft separat, dass historische Abdeckung auch bei unterschiedlich hohen Gesamtscores Vorrang behält; Kapazität 0 führt nicht zum Entfernen dieses Erstwunschs.

**F02 fachlich bewertet am 09.10.2026:** Das frühere Ergebnis (Ben erhält den Erstwunsch, Anna keinen Wunsch) wurde abgelehnt. Gewünscht ist Annas Zuteilung, weil zuvor keiner ihrer Wünsche erfüllt wurde. Anschließend hat der Benutzer die allgemeine Reihenfolge Wunschabdeckung → historisch gewichtete Wunschabdeckung → Gesamtpunktzahl bestätigt. Die neue Regel liefert genau dieses Ergebnis. Die Historie verwendet weiterhin alle gültigen Vorperioden gleich stark, seit dem 24.12.2026 aber nur Tage mit Wunsch (siehe F09); ohne Historie ist das Gewicht 0. F03 wurde am 10.10.2026 als gute, faire Zuteilung ausdrücklich bestätigt.

## F04: Alle Vorperioden zählen, fehlende Historie bleibt fehlend

Alle drei wünschen Robotik als Erstwunsch, zwei Plätze sind verfügbar.

| Schüler | Frühere Scores | Historischer Mittelwert | Zusatzgewicht | Aktueller Score |
| --- | --- | ---: | ---: | ---: |
| Anna | 0, danach 1 | 1/2 | +1/8 | 1 |
| Ben | 1, danach 1/2 | 3/4 | −1/8 | 0 |
| Clara | keine Historie | keine Historie | 0 | 1 |

Der Vergleichsmittelwert der bekannten Historien ist 5/8. Jede Vorperiode zählt gleich stark. Anna und Clara erhalten die Plätze: Clara bleibt mit Gewicht 0 neutral; sie erhält weder einen erfundenen historischen Score 0 noch ein künstliches Gewicht für Benachteiligung. Dass sie hier vor Ben mit negativem Gewicht liegt, folgt aus dem historischen Ausgleich.

**F04 fachlich bestätigt am 10.10.2026:** Der Benutzer bewertet die Zuteilung von Robotik an Anna und Clara sowie des Ersatzkurses an Ben als passend. Das neutrale Gewicht ohne Historie darf damit in diesem Fall vor einem negativen historischen Gewicht liegen. Die bestehenden Scores und historischen Gewichte bleiben unverändert.

## F05: Ein Wunsch kann keine Berechtigung ersetzen

Anna und Ben gehören zu Haus 1, Clara zu Haus 2. Nur Anna ist Basketball-Mitglied. Basketball verlangt das Attribut `basketball_member = true`; die Kreativwerkstatt verlangt `haus = 2`. Die Mitgliedschaft ist beim Schüler gespeichert, das Haus beim Schuljahr. Schach ist offen. Die Bedingungen liegen am jeweiligen Angebot.

| Schüler | Eingegebene Wünsche | Entfernt | Zuteilung | Score |
| --- | --- | --- | --- | ---: |
| Anna | 1: Basketball; 2: Kreativwerkstatt | Kreativwerkstatt: falsches Haus | Basketball | 1 |
| Ben | 1: Basketball; 2: Schach | Basketball: keine Mitgliedschaft | Schach, von Priorität 2 auf 1 aufgerückt | 1 |
| Clara | 1: Kreativwerkstatt; 2: Basketball | Basketball: keine Mitgliedschaft | Kreativwerkstatt | 1 |

Der normale Import entfernt drei Wünsche mit Warnung. `--strict` bricht den gesamten Import ab und erhält den vorherigen Datenstand. Weder hohe Wunschpriorität noch ein historisches Gewicht können eine Teilnahmebedingung aufheben. Nach der Bereinigung rückt Bens gültiger Schachwunsch auf 1 und erhält Score 1. Damit beträgt die Gesamtpunktzahl 3.

**F05 fachlich bewertet am 10.10.2026:** Der Benutzer ersetzt die frühere Prioritätserhaltung durch lückenloses Aufrücken, ausdrücklich auch bei fehlendem Erstwunsch. Hinweise benennen alte und neue Priorität; `--strict` bricht weiterhin bei ungültigen Wünschen ab, nicht wegen reiner Prioritätslücken. Historische gespeicherte Bewertungen werden nicht automatisch umgedeutet.

## F06: Drei Gesamtplätze helfen nicht bei nur einem zulässigen Platz

Anna und Ben gehören zu Haus 1. Ein Robotikplatz ist offen; zwei Plätze der Kreativwerkstatt sind nur für Haus 2 zugelassen. Es gibt drei Plätze für zwei Schüler, aber nur einen zulässigen Platz für beide. Die Analyse benennt Anna und Ben, zwei benötigte und einen verfügbaren Platz; ein Platz fehlt. Die Verteilung startet nicht.

**F06 fachlich bestätigt am 10.10.2026:** Der Abbruch vor der Verteilung ist korrekt; Teilnahmebedingungen werden nicht aufgehoben und vorhandene Ergebnisse bleiben erhalten.

## F07: Score 0 bedeutet nicht automatisch Unzufriedenheit

Anna wünscht Robotik und erhält den Erstwunsch. Ben hat keine Wünsche eingegeben und wird der Kreativwerkstatt zugeteilt. Er nimmt vollständig teil, erhält nach den bestehenden Regeln aber Score 0 und zählt in „ohne erfüllten Wunsch“ mit. Durchschnitt 1/2 und Minimum 0 zeigen deshalb allein nicht, ob ein eingegebener Wunsch leer ausgegangen ist. In F03 ist Bens Score ebenfalls 0, dort wurde sein eingegebener Wunsch tatsächlich nicht erfüllt.

**Entscheidung vom 10.10.2026:** Der Benutzer möchte beide Gruppen zusätzlich getrennt ausweisen. Gezählt wird je Schüler über die gesamte aktuelle Periode nach der Wunschvalidierung. F07 erhält die Teilzahlen „ohne gültige Wünsche: 1“ und „mit gültigen Wünschen, keiner erfüllt: 0“; F03 erhält „0“ und „1“. Die bisherige Gesamtzahl bleibt bestehen. Scores, historische Gewichtung und Solverziele werden dafür nicht geändert. Bei veralteten Ergebnissen fehlen verlässliche historische Wunschdaten; die neuen Teilzahlen stehen dann auf `null` und erscheinen im Text als nicht verfügbar.

## F08: Gleiche Zielwerte legen noch keinen bestimmten Gewinner fest

Anna und Ben haben keine Historie, wünschen beide Robotik als Erstwunsch und konkurrieren um einen Platz. Eine erhält Robotik, die andere einen Ersatzkurs. Beide möglichen Verteilungen haben dieselben drei Zielwerte. Die Tests akzeptieren beide Identitäten und behaupten keinen Anspruch aufgrund von Namen, IDs oder Dateireihenfolge.

**F08 fachlich bestätigt am 10.10.2026:** Beide gleichwertigen Verteilungen werden akzeptiert. Der Solver darf einen der beiden Gewinner liefern; vorerst wird keine zusätzliche Auswahlregel eingeführt.

## F09: Wer keine Wünsche abgibt, erhält dafür keinen Vorrang

Die Vorperiode hatte zwei Kurstage mit je einem Robotikplatz. Anna gab keine Wünsche ab, Ben nur für Montag, Clara für beide Tage. In der aktuellen Periode wünschen sich alle drei den einzigen Robotikplatz.

| Schüler | Montag früher | Mittwoch früher | Periodenmittel | Historie | Zusatzgewicht | Aktueller Score |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| Anna | kein Wunsch, 0 | kein Wunsch, 0 | 0 | keine | 0 | 0 |
| Ben | erfüllt, 1 | kein Wunsch, 0 | 1/2 | 1 | −1/4 | 0 |
| Clara | nicht erfüllt, 0 | erfüllt, 1 | 1/2 | 1/2 | +1/4 | 1 |

Der Vergleichsmittelwert der bekannten Historien ist 3/4. Clara erhält den Platz, weil nur bei ihr ein Wunsch offenblieb. Würden Tage ohne Wunsch mit 0 zählen, hätte Anna mit +1/3 Vorrang, obwohl ihr nichts entgangen ist. Würden nur ganz leere Perioden entfallen, lägen alle drei gleichauf.

**Regel fachlich entschieden am 24.12.2026**: Zur Historie zählen nur Tage mit gültigem Wunsch. Wünsche, die alle ungültig waren, gelten als nicht abgegeben. Tages-Scores, Periodenmittel und Statistik bleiben unverändert. Der Fall selbst ist aus dieser Regel abgeleitet und noch nicht einzeln bewertet.

## Prüfung

F02 bis F04 und F09 enthalten gespeicherte Ergebnisse früherer Perioden und werden mit `restore` übernommen, die übrigen Fälle mit `import`. Der unabhängige Prüfer führt alle neun Fälle mit der gebauten Anwendung und ihrem eingebauten HiGHS aus und vergleicht die Ergebnisse mit `cases.json`. Der [Aufruf](../../docs/Entwicklung.md#unabhängige-cli-abnahme) steht auf der Seite „Entwicklung“.

- Die regulären Rust-Tests lösen die kleinen Modelle ohne Solver und enumerieren zusätzlich **alle zulässigen Zuteilungen aus den Rohdaten**, unabhängig von Solvermodell, produktiver Berechtigungsprüfung und Scoreberechnung.
- Der Prüfer kontrolliert jede Zuteilung, Scores, Historiengewichte, Zielwerte und Ergebnislisten. Gezielte Negativtests weisen falsche Erwartungen und Berichte zurück.
- Die CI führt beides auf allen drei Plattformen aus, den Prüfer mit echtem HiGHS.

F01 bis F08 sind fachlich bewertet und bestätigt; bei F09 ist die zugrunde liegende Regel bestätigt.
