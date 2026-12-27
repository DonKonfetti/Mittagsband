# Ergebnisse und Beweislage

Je Periode gibt es höchstens ein gespeichertes Ergebnis. `get_results` zeigt es in fünf Ansichten:

| `view` | Inhalt | Namen |
| --- | --- | --- |
| `summary` | Kennzahlen, dazu je Angebot die Belegung in `items` | nein |
| `course_lists` | Wer besucht welches Angebot? | ja |
| `student_lists` | Welche Kurse und Punkte hat ein Schüler? | ja |
| `run_details` | Womit wurde gerechnet: Punkte, bewiesene Ziele, Ausgleichsgewichte | ja |
| `replacement` | Was eine neue Verteilung ersetzen und löschen würde, siehe Thema `allocation` | nur gelöschte Schüler |

Beginne mit `summary`. Nimm für einzelne Personen, Kurse oder Gruppen die Filter statt der ganzen Liste. Filter, die eine Ansicht nicht kennt, weist der Server ab.

## Gültig oder veraltet

`result_state` ist `valid` oder `stale`. **Veraltet** heißt: Seit der Verteilung hat sich etwas geändert, das ihr Ergebnis beeinflusst, etwa Teilnehmer, Angebote, Bedingungen, Wünsche, Punkte oder eine frühere Periode. Namen und Stammgruppen gehören nicht dazu.

Gib veraltete Listen nicht als aktuell aus, sondern sage dazu, dass die Periode neu verteilt werden muss. Sie können Lücken haben; dann ist `complete` falsch und die Kennzahlen fehlen. Wie viele Schüler damals keine Wünsche hatten, ist nicht mehr bekannt, ebenso die damaligen Platzzahlen: Statt `max_participants` steht dort `current_max_participants`, die heutige Grenze. Schließe daraus nicht, dass ein Kurs damals voll oder überfüllt war. In `run_details` fehlen dann die bewiesenen Ziele und die Gewichte.

## Was bewiesen ist

Diese Aussagen sind verschieden und dürfen nicht vermischt werden:

| Aussage | Woran erkennbar |
| --- | --- |
| **Machbar:** Alle können zugleich einen zulässigen Platz finden. | `analyze_period`: `feasible` ist wahr |
| **Nicht machbar:** bewiesen, mit Engpass | `analyze_period`: `feasible` ist falsch |
| **Optimal:** Kein besseres Ergebnis ist möglich. | `status` ist `optimal`; `proven_stages` nennt alle drei Ziele |
| **Vollständig, aber nicht als bestes bewiesen** | `status` ist `feasible`; oft mit `timed_out` |
| **Unbekannt** | `status` ist `unknown`, bei veralteten Ergebnissen |

Ein Zeitlimit beweist nichts. Es heißt weder, dass es keine Lösung gibt, noch dass das Ergebnis schlecht ist.

## Kennzahlen

- `students_without_fulfilled_wish` zählt alle Schüler ohne einen einzigen erfüllten Wunsch. Darin stecken zwei Gruppen: `students_without_wishes` hatten gar keinen Wunsch, `students_with_wishes_but_none_fulfilled` gingen leer aus. Nenne sie getrennt; 0 Punkte allein sind kein Zeichen für Unzufriedenheit.
- `fulfilled_by_priority` und `seats_without_wish` zählen Plätze, nicht Schüler. Bei zwei Tagen hat jeder Schüler zwei Plätze.
- `average_period_score` und `lowest_period_score` beziehen sich auf die Mittelwerte je Schüler.
- `priority` ist die Priorität des erfüllten Wunsches; `null` heißt, der Platz war nicht gewünscht.

## Engpässe

Ein Engpass ist eine Gruppe von Schülern, der zusammen zu wenige zulässige Plätze offenstehen. `offers` nennt die einzigen Angebote für diese Gruppe, `missing_seats` die fehlenden Plätze. Die Liste ist gekürzt, wenn `offers_total` größer ist; dann liefert `offers_on_weekday` alle. Es hilft, dort Plätze oder ein weiteres zulässiges Angebot zu schaffen oder eine Bedingung zu lockern, die diese Schüler ausschließt. Mehr Plätze in anderen Angeboten helfen nicht. Danach neu prüfen: Hinter einem behobenen Engpass kann ein weiterer liegen. Mit Engpass startet keine Verteilung.

## Beispiele

```text zwei-perioden
get_results {"period_id": "previous", "view": "summary"}
→ {"result_state": "valid", "status": "feasible", "complete": true, "statistics": {"students": 2, "students_without_fulfilled_wish": 0, "fulfilled_by_priority": {"1": 2, "2": 2}, "average_period_score": "3/4"}, "total": 4, "items": [{"offer_id": "old-tue-chess", "allocated": 1, "max_participants": 1}]}

get_results {"period_id": "previous", "view": "course_lists", "weekday": 2, "offer_id": "old-tue-chess"}
→ {"total": 1, "items": [{"course_name": "Schach", "allocated": 1, "students": [{"student_id": "student-a", "grade": 3, "priority": 1}]}]}
```

Drei Plätze für zwei Schüler, trotzdem ein Engpass: Nur Robotik steht beiden offen.

```text engpass
analyze_period {"period_id": "current"}
→ {"feasible": false, "days": [{"weekday": 2, "participants": 2, "assignable": 1}], "bottlenecks": [{"weekday": 2, "missing_seats": 1, "affected_students": 2, "available_seats": 1, "affected_by_grade": {"4": 2}, "offers_total": 1, "offers": [{"course_name": "Robotik", "max_participants": 1}]}]}
```
