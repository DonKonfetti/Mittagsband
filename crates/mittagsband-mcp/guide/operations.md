# Änderungen planen und speichern

## Ablauf

1. `get_overview` liefert die `revision`. Kennungen kommen aus `find_students`, `list_courses` und den übrigen Lesewerkzeugen.
2. `prepare_changes` mit `base_revision` und allen zusammengehörigen Operationen. Es speichert nichts.
3. Dem Benutzer die Folgen nennen: `summary`, jeden Verlust, Ausgelassenes, Hinweise und veraltete Verteilungen. Fehlen Einträge (`next_cursor`), liefert sie `get_plan`.
4. Stimmt er zu oder hat er genau diese Änderungen schon freigegeben, das Werkzeug aus `requires` aufrufen und `summary` wörtlich wiederholen, bei Datenverlust auch `losses` als `expected_losses`.
5. Die Antwort nennt die neue `revision` für den nächsten Plan und unter `created` die endgültigen Kennungen.

Ein Plan gilt 30 Minuten und nur für den Stand, für den er entstand. Es gibt höchstens acht; ein weiterer verdrängt den ältesten. Kommt keine Antwort, denselben Aufruf wiederholen: Ein gespeicherter Plan wird nicht noch einmal gespeichert.

`status: "saved"` heißt: gespeichert, bei Datenverlust mit Sicherung in `backup`. `already_stored` heißt: Die Planung enthielt genau diesen Stand schon, etwa weil jemand dasselbe in der Oberfläche getan hat. Dieser Aufruf hat dann nichts gespeichert und **keine Sicherung** angelegt, außer `backup` nennt eine; sag das dem Benutzer.

## Operationen

Sie wirken nacheinander und gelten **ganz oder gar nicht**. Höchstens 500 je Plan.

| `op` | Wirkung |
| --- | --- |
| `create_school_year` | Mit `source_year` kommen die aktiven Schüler eine Klasse höher mit, samt Stammgruppe und Merkmalen. Inaktive und Schüler nach Klasse 10 bleiben draußen. `students` ändert einzelne: `selected`, Klasse, Stammgruppe, Status, Merkmale. |
| `create_period` | Teilnehmer sind die aktiven Schüler des Schuljahres. Mit `source_period_id` kommen Tage, Angebote, Bedingungen, Wunschzahl und Punkte mit, Wünsche und Ergebnisse nicht. `offers` ändert einzelne Angebote oder lässt sie weg (`selected: false`). |
| `update_period` | `weekdays` ersetzt die ganze Liste. Angebote an einem gestrichenen Tag entfallen mit ihren Wünschen. |
| `create_student` | Legt nur die Person an. Danach `set_student_year` für Klasse und Stammgruppe und `set_participation` für jede bestehende Periode. |
| `set_student_year` | Angaben eines Schuljahres. Ändert nie eine Teilnahme, auch nicht durch den Status. |
| `remove_student_from_year` | Beendet auch die Teilnahme an den Perioden des Schuljahres. |
| `create_course` | Mit `period_id` und `weekdays` entstehen gleich Angebote mit `max_participants` Plätzen. Einen Kurs, den es in einer anderen Periode schon gibt, bietet es zusätzlich an. |
| `update_course` | Name und Leitung gelten in **allen** Perioden. |
| `set_offer` | Neu mit `ref`, `course_id`, `period_id`, `weekday`; sonst `offer_id`. Kurs und Periode eines Angebots stehen fest. |
| `set_wishes` | Ersetzt die **ganze** Wunschliste eines Schülers an einem Tag. Die Reihenfolge ist die Priorität. |
| `delete_…`, `remove_…` | Entfernen samt allem, was daran hängt. Schüler und Kurse, die danach nirgends mehr vorkommen, werden gelöscht. |

## Felder

- **Weggelassenes bleibt unverändert.** `null` ist ein Fehler, außer als Wert eines Merkmals. Leere Texte bei `home_group`, `leader` und `variant` löschen die Angabe.
- **Neue Datensätze** erhalten mit `ref` eine vorläufige Kennung wie `"new:schach"`. Spätere Operationen desselben Plans setzen sie dort ein, wo sonst die Kennung steht, etwa als `course_id`. Nach dem Speichern gilt sie nicht mehr.
- Angebote, die `create_course` oder `create_period` mit anlegt, haben nur dann eine Kennung für Wünsche im selben Plan, wenn sie eine `ref` bekommen: bei `create_period` in `offers`, sonst das Angebot mit `set_offer` anlegen.
- `conditions` ändert nur genannte Bedingungen, siehe Thema `conditions`. `remove_conditions` entfernt Platzzahl, Klassen oder Geschlechter, `remove_attribute_conditions` einzelne Merkmale.
- `set_attributes` und `remove_attributes` ändern einzelne Merkmale. Bei `update_student` gelten sie dauerhaft, bei `set_student_year` für das Schuljahr. Schreibe Name und Wert genau wie bei anderen Schülern.
- Das Geschlecht eines Schülers lässt sich nicht ändern. Bei neuen Schülern fragen, nicht aus dem Namen schließen.

## Folgen

| `effect` | Bedeutung |
| --- | --- |
| `lost` | Gespeichertes entfällt. Braucht `apply_destructive_plan`. |
| `rejected` | Unzulässiger Wunsch aus einem Import |
| `left_out` | Aus Vorjahr oder Vorperiode nicht übernommen, mit Grund |
| `stale` | Eine Verteilung passt nicht mehr und muss neu berechnet werden |
| `notice` | Zu klären, etwa eine Teilnahme trotz Status „inaktiv“ oder aktive Schüler, die in einer neuen Periode fehlen |
| `changed`, `taken_over`, `created` | Geändert, übernommen, neu |

Eine geänderte Wunschliste ist kein Verlust, eine geleerte schon. Auch eine neue Bedingung kann Wünsche kosten: Wer sie nicht erfüllt, verliert den Wunsch.

## Fehler

`errors` nennt je Fehler `operation_index` (ab 0), `field`, `message` und oft `references` mit betroffenen Kennungen und einen `hint`. Alle fehlerhaften Operationen berichtigen und die **ganze** Liste erneut senden. Lässt sich ein Fehler nur durch Raten beheben, den Benutzer fragen.

## Beispiele

Von null bis zum ersten Wunsch:

```text leer
initialize_planning {}
→ {"status": "created"}

prepare_changes {"base_revision": "<revision>", "operations": [{"op": "create_school_year", "start_year": 2026}, {"op": "create_student", "ref": "new:mila", "first_name": "Mila", "last_name": "Beispiel", "gender": "female"}, {"op": "set_student_year", "student_id": "new:mila", "start_year": 2026, "grade": 3, "home_group": "Koalas"}, {"op": "create_period", "ref": "new:herbst", "name": "Herbst", "start": "2026-09-01", "end": "2027-01-31", "weekdays": [2]}, {"op": "create_course", "ref": "new:schach", "name": "Schach"}, {"op": "set_offer", "ref": "new:schach-di", "course_id": "new:schach", "period_id": "new:herbst", "weekday": 2, "conditions": {"max_participants": 12, "grades": [3, 4]}}, {"op": "set_wishes", "student_id": "new:mila", "period_id": "new:herbst", "weekday": 2, "offer_ids": ["new:schach-di"]}]}
→ {"status": "planned", "requires": "apply_plan", "summary": "Neu: 1 Schuljahr (2026/27), 1 Periode („Herbst“), 1 Schüler, 1 Kurs, 1 Angebot, 1 Wunschliste.", "losses": {}}

apply_plan {"plan_id": "<plan_id>", "summary": "Neu: 1 Schuljahr (2026/27), 1 Periode („Herbst“), 1 Schüler, 1 Kurs, 1 Angebot, 1 Wunschliste."}
→ {"status": "saved"}

get_wishes {"period_id": "<new:herbst>"}
→ {"total": 1, "items": [{"wishes": [{"priority": 1, "course_name": "Schach"}]}]}
```

Basketball am Donnerstag nur noch bis Klasse 3. Das kostet einen Wunsch:

```text zwei-perioden
prepare_changes {"base_revision": "<revision>", "operations": [{"op": "set_offer", "offer_id": "new-thu-sport", "conditions": {"grades": [1, 2, 3]}}]}
→ {"requires": "apply_destructive_plan", "losses": {"wishes": 1}}

get_plan {"plan_id": "<plan_id>", "effect": "lost"}
→ {"total": 1, "items": [{"effect": "lost", "record": "wish", "student_id": "student-a", "offer_id": "new-thu-sport"}]}

apply_destructive_plan {"plan_id": "<plan_id>", "summary": "Verloren: 1 Wunsch. Geändert: 1 Angebot.", "expected_losses": {"wishes": 1}}
→ {"status": "saved"}
```
