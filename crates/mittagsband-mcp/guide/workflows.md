# Schrittfolgen

Wie sich Daten ändern lassen, steht im Thema `operations`, Import und Sicherung in `files`, das Verteilen in `allocation`.

## Immer zuerst

1. `get_overview` aufrufen und Schuljahr und Periode bestimmen. Gibt es mehrere und die Frage lässt offen, welche gemeint ist, nimm die Periode, in der das heutige Datum liegt, und nenne sie in der Antwort. Passt keine, frage nach.
2. Kennungen nur aus Antworten übernehmen.
3. Hat eine Antwort `next_cursor`, vor einer Aussage über „alle“ auch die übrigen Seiten lesen. `total` zählt die Einträge der ganzen Liste, nicht immer Kinder: in `find_students`, `student_lists` und `run_details` Schüler, in `list_courses` Kurse, in `get_wishes` Wunschlisten je Schüler und Tag, in `course_lists` Plätze, in `summary` und `get_wish_options` Angebote, in `analyze_period` die Schüler oder Angebote des Engpasses. In `course_lists` und `get_wish_options` zählt auch ein Kurs ohne Schüler oder ein Tag ohne Angebote mit. Wie viele Kinder einen Wunsch haben, sagt schon `get_overview` ohne Namen: `participants` minus `participants_without_wishes`.

## Was fehlt noch?

`open_steps` in der Übersicht nennt offene Schritte in sinnvoller Reihenfolge. Danach bei Bedarf `find_students` mit `without_wishes` und `analyze_period`. Fehlende Wünsche verhindern keine Verteilung, ein Engpass schon.

## Eine Planung von Anfang an

1. Meldet `get_overview` `not_initialized`, den Benutzer fragen und `initialize_planning` aufrufen.
2. Schuljahr mit `create_school_year`, danach Schüler mit Klasse und Stammgruppe. Die Reihenfolge spart Arbeit: Eine neue Periode nimmt alle Schüler auf, die dann schon aktiv im Schuljahr sind.
3. Periode mit Wochentagen, Wunschzahl und Punkten.
4. Kurse und je Tag Angebote mit Plätzen und Bedingungen.
5. Mit `analyze_period` prüfen, ob die Plätze reichen.
6. Wünsche eintragen, siehe unten.
7. Verteilen, wenn der Benutzer es möchte.

## Ein neues Schuljahr oder Halbjahr

1. Neues Schuljahr: `create_school_year` mit `source_year`. Die Liste der Übernommenen und Ausgelassenen mit dem Benutzer durchgehen. Neue Schüler danach anlegen.
2. Neue Periode: `create_period` mit `source_period_id`. Fragen, welche Kurse wieder stattfinden und ob Tage, Plätze oder Leitungen sich ändern.
3. Beides geht in einem Plan; erst die Schüler, dann die Periode.

## Eine Wunschliste übernehmen

1. `list_courses` für die Kennungen der Angebote je Wochentag, `find_students` mit `period_id` für die Schüler. Beides vollständig lesen.
2. Jede Zeile genau einem Schüler und jeden Kursnamen genau einem Angebot dieses Tages zuordnen. Offensichtliche Schreibfehler darfst du auflösen, musst sie dem Benutzer aber nennen.
3. **Nicht raten:** Bei gleichnamigen Schülern, unbekannten Kursen, zwei passenden Angeboten oder unklarem Tag alle Fragen sammeln und auf einmal stellen. Klare Zeilen kannst du schon planen.
4. Alle Listen als `set_wishes` in einen Plan, bei mehr als 500 in mehrere. Unzulässige Wünsche meldet der Server mit Grund; nicht einfach weglassen, sondern nachfragen.
5. Nach dem Speichern sagen, wer noch keine Wünsche hat.

## Einen Schüler finden

1. `find_students` mit `name`; Vor- oder Nachname genügt.
2. Ein Treffer ohne `same_name_exists`: weiter mit seiner Kennung.
3. Mehrere Treffer oder gleiche Namen: Klassen nennen und fragen, wer gemeint ist. Nie auswählen, weil ein Treffer wahrscheinlicher wirkt.
4. Kein Treffer: kürzeren Namensteil versuchen und das Schuljahr prüfen. Mit `start_year` findest du auch Schüler, die an der Periode nicht teilnehmen.

## Ist die Periode bereit zum Verteilen?

1. `analyze_period` prüft die zulässigen Plätze.
2. Bei einem Engpass `offers`, `affected_by_grade` und `missing_seats` erklären und Abhilfe vorschlagen, siehe Thema `results`. Bedingungen anderer Angebote am selben Tag zeigt `list_courses`: Dort steht, warum sie diesen Schülern verschlossen sind.
3. Auf fehlende Wünsche hinweisen.
4. Möchte der Benutzer verteilen, weiter mit Thema `allocation`.

## Warum hat ein Schüler diesen Kurs bekommen?

1. `get_results` mit `view: "student_lists"` und `student_id`: Zuteilung und erfüllte Priorität.
2. `get_wishes` mit `student_id`: Was war gewünscht?
3. `get_wish_options`: Durfte er andere Angebote wählen?
4. `get_results` mit `view: "summary"`: War der gewünschte Kurs voll? Dafür brauchst du keine Namen anderer Kinder.
5. Mit Thema `scoring` erklären. Behaupte keine Begründung, die daraus nicht folgt: Sind mehrere Verteilungen gleich gut, entscheidet keine Regel zwischen ihnen.

Bei einem veralteten Ergebnis können sich Wünsche seit der Verteilung geändert haben. Auch die Platzzahlen von damals sind nicht gespeichert; `current_max_participants` ist die heutige Grenze. Dann lässt sich der Grund nicht sicher angeben.

## Listen für Lehrkräfte

`get_results` mit `view: "course_lists"` und `offer_id` oder `weekday` für Kurse, mit `view: "student_lists"` und `home_group` für eine Stammgruppe. Bei veraltetem Ergebnis zuerst darauf hinweisen. Als Datei für Excel schreibt sie `export_file`, siehe Thema `files`; so gehen keine Namen durch den Chat. Drucken kann nur die Oberfläche.

## Fehler

Antworten mit `code` und `message` sind Fehler. `field` nennt die falsche Angabe, `hint` den nächsten Schritt.

| `code` | Bedeutung |
| --- | --- |
| `invalid` | Angaben berichtigen und erneut aufrufen |
| `not_found` | Kennung unbekannt; nicht raten, sondern neu nachsehen |
| `conflict` | Planung hat sich geändert; ohne `cursor` neu beginnen, Änderungen neu planen |
| `not_initialized` | Es gibt noch keine Planung |
| `plan_unknown` | Plan abgelaufen, verdrängt oder vor einem Neustart entstanden. Blieb ein früherer Aufruf ohne Antwort, zuerst mit `get_overview` nachsehen, ob er gespeichert hat; sonst neu planen |
| `data_loss` | Der Plan entfernt Daten; Zustimmung einholen, dann `apply_destructive_plan` |
| `not_saved` | Speichern oder die Sicherung davor misslang; die Planung ist unverändert |
| `unclear` | Unklar, ob gespeichert wurde; denselben Aufruf wiederholen |
| `path_not_allowed`, `file_exists` | Anderen Ordner oder Namen wählen |
| `result_exists` | Es gibt schon ein Ergebnis; `get_results` mit `view: "replacement"` zeigen, fragen, dann `replace_allocation` |
| `no_result` | Es gibt noch kein Ergebnis; `start_allocation` verwenden |
| `allocation_running` | Eine Verteilung läuft oder bricht gerade ab; mit `get_job` abwarten |
| `job_unknown` | Server neu gestartet oder Kennung falsch; `get_overview` zeigt, was gilt |
| `settings_unreadable` | `config.toml` ist fehlerhaft; dem Benutzer die Meldung nennen, er korrigiert sie von Hand |
| `infeasible` | Bewiesen: nicht genug zulässige Plätze |
| `time_limit` | Die Zeit reichte nicht; sagt nichts über Lösbarkeit |
| `database_in_use` | Ein anderes Programm speichert oder verteilt gerade; kurz warten und denselben Aufruf wiederholen, ein Plan bleibt gültig |
| Andere `database_…` | Planung nicht lesbar; dem Benutzer die Meldung nennen |
| `internal` | Unerwarteter Fehler; einmal wiederholen, sonst den Benutzer auf das Betriebsprotokoll in `logs` hinweisen |
