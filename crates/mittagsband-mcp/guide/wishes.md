# Wünsche

- Ein Schüler wünscht sich Angebote einzeln für jeden Wochentag. Priorität 1 ist der höchste Wunsch.
- Je Tag sind höchstens `max_wishes` Wünsche möglich, jeder für ein anderes Angebot.
- Ändert sich eine Wunschliste oder wird die Periode neu verteilt, nummeriert Mittagsband lückenlos ab 1: Entfällt der Erstwunsch, wird aus Priorität 2 die 1. Unveränderte Listen, etwa aus einer Sicherung, können Lücken haben. Maßgeblich ist immer die gespeicherte Priorität.
- Gespeichert sind nur zulässige Wünsche. Erfüllt ein Schüler eine Bedingung später nicht mehr, entfällt der Wunsch.
- Die Platzzahl spielt für Wünsche keine Rolle, nur für die Verteilung.

## Ohne Wunsch

Wünsche sind freiwillig. Auch ohne Wunsch erhält jeder Teilnehmer an jedem Tag einen Platz, dann in einem Kurs, der noch frei und zulässig ist. Fehlende Wünsche sind deshalb kein Fehler, aber oft eine Erinnerung wert.

Achte auf den Unterschied:

- `without_wishes` ohne `weekday`: Schüler, die für **keinen** Tag einen Wunsch haben.
- `without_wishes` mit `weekday`: Schüler, denen an **diesem** Tag ein Wunsch fehlt. Für andere Tage können sie welche haben.

In `list_courses` nennt `days` die Teilnehmer ohne Wunsch je Tag. `get_overview` zählt nur die ganz ohne Wunsch.

## Nachfrage

`wishes_by_priority` bei jedem Angebot zählt die Wünsche: `[5, 2]` heißt fünf Erst- und zwei Zweitwünsche. Mehr Erstwünsche als Plätze bedeuten, dass nicht alle erfüllt werden können. Das ist normal und kein Engpass; ein Engpass liegt nur vor, wenn zulässige Plätze insgesamt fehlen. Das prüft `analyze_period`.

## Beispiele

Was wünscht sich ein Schüler am Dienstag?

```text zwei-perioden
get_wishes {"period_id": "current", "student_id": "student-a", "weekday": 2}
→ {"total": 1, "items": [{"weekday": 2, "wishes": [{"priority": 1, "course_name": "Basketball"}, {"priority": 2, "course_name": "Schach"}]}]}
```

Wer möchte am Donnerstag Schach?

```text zwei-perioden
get_wishes {"period_id": "current", "offer_id": "new-thu-chess"}
→ {"total": 2, "items": [{"student_id": "student-a", "wishes": [{"priority": 1}]}, {"student_id": "student-b", "wishes": [{"priority": 1}]}]}
```

Wem fehlen noch Wünsche?

```text zwei-perioden
find_students {"period_id": "current", "without_wishes": true}
→ {"total": 0, "items": []}
```
