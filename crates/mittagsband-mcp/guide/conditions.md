# Bedingungen und Merkmale

Bedingungen legen fest, wer an einem Angebot teilnehmen darf. Sie stehen in `list_courses` bei jedem Angebot unter `conditions`.

| Feld | Bedeutung |
| --- | --- |
| `max_participants` | Zahl der Plätze. Fehlt das Feld, ist sie unbegrenzt; 0 heißt kein Platz. |
| `grades` | Nur diese Klassenstufen |
| `genders` | Nur diese Geschlechter, so geschrieben wie beim Schüler |
| `attributes` | Merkmale mit genau diesem Wert |

Leere `conditions` heißen: Jeder darf teilnehmen, die Platzzahl ist unbegrenzt.

## Regeln

- **Alle Bedingungen gelten gemeinsam.** Mehrere Klassenstufen oder Geschlechter in einer Liste sind Alternativen. Andere ODER-Verknüpfungen, Vergleiche und Formeln gibt es nicht.
- **Bedingungen sind nie verhandelbar.** Weder ein Wunsch noch der Ausgleich früherer Perioden hebt sie auf.
- **Eine Bedingung erlaubt nur.** Wer sie erfüllt, muss den Kurs nicht besuchen.
- **Die Platzzahl begrenzt nur die Verteilung, nicht die Wünsche.** 40 Wünsche für 12 Plätze sind zulässig.
- Eine Stammgruppe kann keine Bedingung sein. Soll ein Kurs nur für eine Gruppe offenstehen, braucht es dafür ein Merkmal.

## Merkmale

Merkmale sind frei benannte Angaben zu einem Schüler, etwa `haus` oder `basketball_member`. Es gibt dauerhafte und solche eines Schuljahres.

- Der Wert des Schuljahres geht dem dauerhaften vor, auch wenn er `false` oder `null` ist.
- **Ein fehlendes Merkmal erfüllt keine Bedingung**, auch nicht eine, die `false` verlangt.
- `"ja"`, `1` und `true` sind verschiedene Werte und werden nicht umgewandelt. Prüfe bei unerwartet ausgeschlossenen Schülern zuerst, ob der Wert anders geschrieben ist.

`find_students` sucht mit `attribute` und `attribute_value` nach dem geltenden Wert. Ohne `attribute_value` gilt `true`. Die Merkmale selbst zeigt es nur mit `include: ["attributes"]`.

## Beispiele

Welche Bedingungen hat Basketball am Dienstag?

```text zwei-perioden
list_courses {"period_id": "current", "course_id": "sport", "weekday": 2}
→ {"items": [{"name": "Basketball", "offers": [{"offer_id": "new-tue-sport", "conditions": {"max_participants": 2, "grades": [1, 2, 3, 4, 5, 6], "attributes": {"basketball_member": true, "haus": 1}}}]}]}
```

Wer ist Basketball-Mitglied, und wer gehört zu Haus 2?

```text zwei-perioden
find_students {"period_id": "current", "attribute": "basketball_member"}
→ {"total": 1, "items": [{"student_id": "student-a"}]}

find_students {"period_id": "current", "attribute": "haus", "attribute_value": 2}
→ {"total": 1, "items": [{"student_id": "student-b"}]}
```

Warum darf ein Schüler einen Kurs nicht wählen?

```text zwei-perioden
get_wish_options {"period_id": "current", "student_id": "student-b", "weekday": 4}
→ {"total": 2, "items": [{"weekday": 4, "offers": [{"offer_id": "new-thu-chess", "eligible": true}, {"offer_id": "new-thu-sport", "eligible": false, "reason": "Schülerattribut \"basketball_member\" erfüllt die Teilnahmebedingung nicht; erwartet: true"}]}]}
```
