# Datenmodell und Wörterbuch

```text
Schuljahr ─┬─ Schüler im Schuljahr (Klasse, Stammgruppe, Status, Merkmale) ── Schüler (Name, Geschlecht, Merkmale)
           └─ Periode ─┬─ Teilnahme (Schüler)
                       └─ Veranstaltungstag ── Angebot ─┬─ Kurs (Name, Leitung)
                                                        ├─ Bedingungen
                                                        └─ Wünsche, Zuteilungen
```

## Schuljahr und Periode

- Ein Schuljahr hat nur ein Startjahr: `start_year` 2026 ist das Schuljahr 2026/27.
- Eine Periode ist ein Zeitraum innerhalb eines Schuljahres, meist ein Halbjahr. Sie hat feste Wochentage, eine Höchstzahl an Wünschen je Tag (`max_wishes`) und Punkte je Priorität (`scores`).
- Perioden überschneiden sich nie, auch nicht über Schuljahre hinweg.
- Wochentage sind Zahlen: 1 = Montag, 2 = Dienstag, 3 = Mittwoch, 4 = Donnerstag, 5 = Freitag, 6 = Samstag, 7 = Sonntag.

## Schüler

- Name, Geschlecht und dauerhafte Merkmale (`attributes`) gehören zum Schüler. Klassenstufe (`grade`, 1 bis 10), Stammgruppe (`home_group`), Status und jährliche Merkmale (`year_attributes`) gelten je Schuljahr.
- Eine Stammgruppe ist eine jahrgangsgemischte Klasse wie „Koalas“. Sie dient nur Anzeige und Listen. Sie ist keine Bedingung und beeinflusst keine Verteilung. Ein leerer Text heißt: keine Stammgruppe eingetragen.
- Der Name ist keine eindeutige Kennung. Steht bei einem Treffer `same_name_exists`, gibt es im Schuljahr weitere Schüler mit diesem Namen. Unterscheide sie nach Klasse und frage den Benutzer, wen er meint.

## Status und Teilnahme

- `active`, `inactive` und `departed` (ausgeschieden) sind Angaben zum Schuljahr. Der Status bestimmt nur die erste Teilnehmerliste einer neuen Periode.
- Wer an einer Periode teilnimmt, steht getrennt davon fest. Ein Schüler, der später inaktiv wird, bleibt Teilnehmer, bis der Benutzer ihn entfernt. Zähle Teilnehmer deshalb mit `period_id`, nicht über den Status.
- Jeder Teilnehmer erhält an jedem Tag der Periode genau einen Platz.

## Kurs und Angebot

- Ein Kurs (`course_id`) gilt für alle Perioden und hat nur Name und Leitung.
- Ein Angebot (`offer_id`) ist ein Kurs an einem Wochentag einer Periode. Plätze und Bedingungen gehören zum Angebot. Derselbe Kurs kann am Dienstag andere Bedingungen haben als am Donnerstag.
- `variant` unterscheidet mehrere Angebote desselben Kurses am selben Tag, etwa zwei Gruppen.
- `aliases` sind weitere Kennungen desselben Kurses aus Importdateien und für Fragen meist unwichtig.

## Wörterbuch

| Benutzer sagen | Gemeint ist |
| --- | --- |
| Halbjahr, Trimester, Zeitraum | Periode, `period_id` |
| Klasse, Jahrgang, Stufe | `grade` |
| Stammgruppe, Lerngruppe oder ein Gruppenname wie „Koalas“ | `home_group` |
| AG, Kurs, Angebot | Kurs oder Angebot; mit Wochentag ist das Angebot gemeint |
| Plätze, Kapazität, Grenze | `max_participants` |
| Haken, Häkchen, „hat … “ | Merkmal mit dem Wert `true` |
| Erstwunsch, Zweitwunsch | Priorität 1, Priorität 2 |
| Losen, zuteilen, verteilen | Verteilung einer Periode |

## Beispiele

Die Beispiele aller Themen verwenden erfundene Daten. Gezeigt ist jeweils nur ein Teil der Antwort.

```text zwei-perioden
get_overview {}
→ {"school_years": [{"start_year": 2026, "periods": [{"period_id": "current", "weekdays": [2, 4], "participants": 2}]}]}
```

Welche Schüler nehmen teil, und wer ist mit „Beispielkind A“ gemeint?

```text zwei-perioden
find_students {"period_id": "current"}
→ {"total": 2, "items": [{"student_id": "student-a", "grade": 4}, {"student_id": "student-b", "grade": 3}]}

find_students {"start_year": 2026, "name": "a beispielkind", "include": ["home_group"]}
→ {"total": 1, "items": [{"student_id": "student-a", "home_group": "Eulen", "period_ids": ["current"]}]}
```
