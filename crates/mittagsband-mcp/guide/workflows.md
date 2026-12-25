# Schrittfolgen

Dieser Server liest nur. Änderungen, Sicherungen und Verteilungen macht der Benutzer in der Oberfläche oder mit der CLI. Beschreibe ihm bei Bedarf, was zu ändern ist, und lies danach neu.

## Immer zuerst

1. `get_overview` aufrufen und Schuljahr und Periode bestimmen. Gibt es mehrere und die Frage lässt offen, welche gemeint ist, nimm die Periode, in der das heutige Datum liegt, und nenne sie in der Antwort. Passt keine, frage nach.
2. Kennungen nur aus Antworten übernehmen.
3. Hat eine Antwort `next_cursor`, vor einer Aussage über „alle“ auch die übrigen Seiten lesen. `total` zählt die Einträge der ganzen Liste, nicht immer Kinder: in `find_students`, `student_lists` und `run_details` Schüler, in `list_courses` Kurse, in `get_wishes` Wunschlisten je Schüler und Tag, in `course_lists` Plätze, in `summary` und `get_wish_options` Angebote, in `analyze_period` die Schüler oder Angebote des Engpasses. In `course_lists` und `get_wish_options` zählt auch ein Kurs ohne Schüler oder ein Tag ohne Angebote mit. Wie viele Kinder einen Wunsch haben, sagt schon `get_overview` ohne Namen: `participants` minus `participants_without_wishes`.

## Was fehlt noch?

`open_steps` in der Übersicht nennt offene Schritte in sinnvoller Reihenfolge. Danach bei Bedarf `find_students` mit `without_wishes` und `analyze_period`. Fehlende Wünsche verhindern keine Verteilung, ein Engpass schon.

## Einen Schüler finden

1. `find_students` mit `name`; Vor- oder Nachname genügt.
2. Ein Treffer ohne `same_name_exists`: weiter mit seiner Kennung.
3. Mehrere Treffer oder gleiche Namen: Klassen nennen und fragen, wer gemeint ist. Nie auswählen, weil ein Treffer wahrscheinlicher wirkt.
4. Kein Treffer: kürzeren Namensteil versuchen und das Schuljahr prüfen. Mit `start_year` findest du auch Schüler, die an der Periode nicht teilnehmen.

## Ist die Periode bereit zum Verteilen?

1. `analyze_period` prüft die zulässigen Plätze.
2. Bei einem Engpass `offers`, `affected_by_grade` und `missing_seats` erklären und Abhilfe vorschlagen, siehe Thema `results`. Bedingungen anderer Angebote am selben Tag zeigt `list_courses`: Dort steht, warum sie diesen Schülern verschlossen sind.
3. Auf fehlende Wünsche hinweisen.

## Warum hat ein Schüler diesen Kurs bekommen?

1. `get_results` mit `view: "student_lists"` und `student_id`: Zuteilung und erfüllte Priorität.
2. `get_wishes` mit `student_id`: Was war gewünscht?
3. `get_wish_options`: Durfte er andere Angebote wählen?
4. `get_results` mit `view: "summary"`: War der gewünschte Kurs voll? Dafür brauchst du keine Namen anderer Kinder.
5. Mit Thema `scoring` erklären. Behaupte keine Begründung, die daraus nicht folgt: Sind mehrere Verteilungen gleich gut, entscheidet keine Regel zwischen ihnen.

Bei einem veralteten Ergebnis können sich Wünsche seit der Verteilung geändert haben. Auch die Platzzahlen von damals sind nicht gespeichert; `current_max_participants` ist die heutige Grenze. Dann lässt sich der Grund nicht sicher angeben.

## Listen für Lehrkräfte

`get_results` mit `view: "course_lists"` und `offer_id` oder `weekday` für Kurse, mit `view: "student_lists"` und `home_group` für eine Stammgruppe. Bei veraltetem Ergebnis zuerst darauf hinweisen. Fertige Drucklisten erzeugt die Oberfläche.

## Fehler

Antworten mit `code` und `message` sind Fehler. `field` nennt die falsche Angabe, `hint` den nächsten Schritt.

| `code` | Bedeutung |
| --- | --- |
| `invalid` | Angaben berichtigen und erneut aufrufen |
| `not_found` | Kennung unbekannt; nicht raten, sondern neu nachsehen |
| `conflict` | Planung hat sich geändert; ohne `cursor` neu beginnen |
| `not_initialized` | Es gibt noch keine Planung |
| `infeasible` | Bewiesen: nicht genug zulässige Plätze |
| `time_limit` | Die Zeit reichte nicht; sagt nichts über Lösbarkeit |
| `database_…` | Planung nicht lesbar; dem Benutzer die Meldung nennen |
| `internal` | Unerwarteter Fehler; einmal wiederholen, sonst den Benutzer auf das Betriebsprotokoll in `logs` hinweisen |
