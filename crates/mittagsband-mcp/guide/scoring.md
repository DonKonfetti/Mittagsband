# Punkte und Ziele der Verteilung

## Punkte

- Jede Periode legt mit `scores` fest, wie viele Punkte ein erfüllter Wunsch zählt: der erste Wert für Priorität 1, der zweite für Priorität 2 und so weiter. Üblich sind 1 und 1/2.
- Ein Platz ohne erfüllten Wunsch zählt 0 Punkte.
- **Ein erfüllter Wunsch bleibt erfüllt, auch wenn er 0 Punkte zählt.** Ob ein Wunsch erfüllt ist, zeigt `priority`, nicht `score`.
- Punkte sind exakte Brüche als Text, etwa `"1/2"` oder `"3/4"`. Rechne mit Brüchen und runde höchstens für die Anzeige.
- `period_score` ist der Mittelwert aller Tage eines Schülers in der Periode, auch der Tage ohne Wunsch.

## Reihenfolge der Ziele

Jede Verteilung hält die Bedingungen ein und gibt jedem Teilnehmer an jedem Tag einen Platz. Unter allen zulässigen entscheidet der Reihe nach:

1. **Möglichst viele Schüler mit mindestens einem erfüllten Wunsch** in der Periode.
2. **Ausgleich früherer Perioden:** Schüler, die bisher schlechter weggekommen sind, haben Vorrang bei der Frage, wer überhaupt einen Wunsch erfüllt bekommt.
3. **Höchste Gesamtpunktzahl.**

Ein späteres Ziel verschlechtert nie ein früheres. Deshalb kann eine Verteilung mit weniger Punkten die richtige sein, wenn dafür mehr Schüler einen Wunsch erfüllt bekommen. Bei mehreren gleich guten Verteilungen ist nicht festgelegt, welche entsteht; auf Namen oder Reihenfolge kommt es nicht an.

## Ausgleich im Einzelnen

- Zur Historie eines Schülers zählen gültige frühere Perioden, jede gleich stark. Je Periode zählt der Mittelwert der Tage, für die er einen Wunsch hatte. Tage ohne Wunsch zählen nicht: Wer nichts wünscht, erhält dafür später keinen Vorrang.
- Das Gewicht ist der Durchschnitt aller Teilnehmer mit Historie minus die eigene Historie. **Positiv heißt Vorrang**, weil der Schüler früher schlechter wegkam, negativ das Gegenteil.
- Ohne Historie ist das Gewicht 0. Das ist nicht dasselbe wie eine Historie von 0 Punkten.
- Veraltete Ergebnisse zählen nicht zur Historie.

Die verwendeten Gewichte zeigt `get_results` mit `view: "run_details"`: `mean` ist die Historie, `weight` das Gewicht. Fehlt `mean`, gab es keine Historie.

## Beispiel

Kurse und Punkte eines Schülers, dazu seine Gewichtung:

```text zwei-perioden
get_results {"period_id": "previous", "view": "student_lists", "student_id": "student-a"}
→ {"items": [{"period_score": "3/4", "fulfilled_wishes": 2, "allocations": [{"weekday": 2, "course_name": "Schach", "priority": 1, "score": "1"}, {"weekday": 4, "course_name": "Schach", "priority": 2, "score": "1/2"}]}]}

get_results {"period_id": "previous", "view": "run_details", "student_id": "student-a"}
→ {"scores": ["1", "1/2"], "items": [{"student_id": "student-a", "weight": "0"}]}
```
