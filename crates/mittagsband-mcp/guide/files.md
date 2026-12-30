# Dateien: Sicherung, Import und Listen

## Ordner

Der Server liest und schreibt nur in den Ordnern, die `get_overview` unter `exchange_directories` nennt. Der erste, `austausch` im Datenordner, entsteht mit dem ersten Export. Ein Dateiname ohne Ordner meint ihn, sonst braucht es den vollständigen Pfad. Verknüpfungen und andere Ordner lehnt der Server ab. Liegt eine Datei woanders, bitte den Benutzer, sie dorthin zu legen.

Kann der Benutzer dir eine Liste direkt zeigen, etwa Wünsche aus einer Tabelle, brauchst du keinen Import: Mach Operationen daraus, siehe Thema `operations`.

## Schreiben

`export_file` schreibt eine neue Datei und nennt nur Pfad und Umfang. Eine vorhandene Datei ersetzt es nie; nimm dann einen anderen Namen. Beim Fehler `backup_unconfirmed` ist die Datei da, der Datenträger hat sie aber nicht dauerhaft bestätigt; sag das dem Benutzer.

| `kind` | Inhalt | Endung |
| --- | --- | --- |
| `backup` | Alles samt Ergebnissen, für `prepare_restore` | `.json` |
| `planning_data` | Planungsdaten ohne Ergebnisse, für `prepare_import` | `.json` |
| `course_lists` | Je Angebot die Schüler der Verteilung | `.csv` |
| `student_lists` | Je Schüler die Kurse aller Tage | `.csv` |

Listen brauchen `period_id` und eine Verteilung; `home_group` beschränkt sie auf eine Stammgruppe. Excel öffnet sie direkt. Sehen zwei Angebote oder Schüler in der Liste gleich aus, steht ihre Kennung dabei: in einer eigenen Spalte mit „ID “ davor, beim Angebot in der Schülerliste als „[Kennung …]“. Das gilt auch für Kurse, deren Namen Excel als Zahl oder Datum liest, etwa „1.2.“. Bei veraltetem Ergebnis steht `warning` in der Antwort und „veraltet“ in jeder Zeile; sag das dem Benutzer.

## Sicherung einspielen

1. `prepare_restore` prüft die Datei. `replacement` vergleicht den Umfang vorher und nachher, `items` nennt jede Änderung gegenüber der jetzigen Planung, auch jede andere Zuteilung, seitenweise wie bei `get_plan`. Fehlt die Planung oder ist sie beschädigt, nennt `items` alles aus der Sicherung als neu.
2. Die Sicherung **ersetzt die ganze Planung**, auch alles, was seitdem dazukam. Deshalb braucht sie bei vorhandenen Daten immer `apply_destructive_plan`, selbst wenn `losses` leer ist. Dann ist `expected_losses` `{}`.

Vor jedem Datenverlust legt der Server selbst eine Sicherung in `sicherungen` an und nennt ihren Pfad in `backup`. Mit diesem Pfad macht `prepare_restore` den Verlust rückgängig. Scheitert das Speichern danach, bleibt die Sicherung trotzdem liegen; der Server löscht keine. Ist die Planungsdatei beschädigt, bleibt sie liegen, und die Sicherung wird zur neuen Planung.

## Importieren

`prepare_import` führt Planungsdaten mit den vorhandenen zusammen: Gleiche Kennung heißt derselbe Datensatz. Was die Datei nicht nennt, bleibt. Fehlen bei einem vorhandenen Datensatz `attributes`, `home_group`, `leader` oder `variant`, bleiben auch diese Werte; angegebene `attributes` ersetzen dagegen den ganzen Satz. Unzulässige Wünsche werden ausgelassen und als `rejected` genannt, auch wenn sonst nichts zu speichern ist (`status`: `unchanged`); entfällt dabei auch der gespeicherte, steht er zusätzlich als `lost` da; mit `strict: true` verhindern sie den Import. Der Wochentag eines vorhandenen Tages steht fest; für einen anderen einen neuen Tag anlegen.

Eine Datei enthält `schema_version: 1` und diese Listen, jede freiwillig. Alle Felder sind Pflicht, außer `attributes`, `home_group`, `leader` und `variant`. `scores` nennt für jeden der `max_wishes` Wünsche die Punkte, beginnt mit 1 und steigt nie an, etwa `["1", "1/2"]`:

| Liste | Felder |
| --- | --- |
| `school_years` | `start_year` |
| `students` | `id`, `first_name`, `last_name`, `gender`, `attributes` |
| `student_years` | `start_year`, `student_id`, `grade`, `home_group`, `status`, `attributes` |
| `periods` | `id`, `start_year`, `name`, `start`, `end`, `max_wishes`, `scores` |
| `participations` | `period_id`, `student_id` |
| `courses` | `id`, `name`, `leader` |
| `days` | `id`, `period_id`, `weekday` |
| `offers` | `id`, `day_id`, `course_id`, `variant` |
| `restrictions` | `offer_id`, `condition`: eines von `{"max_participants": {"value": 12}}`, `{"grades": {"value": [3, 4]}}`, `{"genders": {"value": ["female"]}}`, `{"attribute": {"attribute": "haus", "value": 1}}` |
| `wishes` | `student_id`, `day_id`, `offer_id`, `priority` |

Für neue Datensätze eigene, eindeutige Kennungen vergeben. Teilnehmer entstehen hier nicht von selbst: Ohne Eintrag in `participations` nimmt niemand an einer Periode teil.

Ein Import eignet sich für viele neue Schüler auf einmal. Kursaliase (`course_aliases`) lassen sich nur so ändern.

## Beispiele

```text zwei-perioden
export_file {"kind": "backup", "file": "vor-umbau.json"}
→ {"status": "written", "contents": {"students": 2, "periods": 2}}

export_file {"kind": "student_lists", "file": "herbst.csv", "period_id": "previous"}
→ {"status": "written", "rows": 2}

prepare_import {"base_revision": "<revision>", "data": {"schema_version": 1, "students": [{"id": "carla", "first_name": "Carla", "last_name": "Beispiel", "gender": "female"}], "student_years": [{"start_year": 2026, "student_id": "carla", "grade": 5, "status": "active"}], "participations": [{"period_id": "current", "student_id": "carla"}]}}
→ {"status": "planned", "requires": "apply_plan", "summary": "Neu: 1 Schüler, 1 Teilnahme."}

apply_plan {"plan_id": "<plan_id>", "summary": "Neu: 1 Schüler, 1 Teilnahme."}
→ {"status": "saved"}

prepare_restore {"file": "vor-umbau.json"}
→ {"status": "planned", "requires": "apply_destructive_plan", "losses": {"students": 1, "student_years": 1, "participations": 1}, "replacement": {"before": {"students": 3}, "after": {"students": 2}}}
```
