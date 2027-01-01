# CLI-Handbuch

`mittagsband help` zeigt alle Befehle und Optionen, `mittagsband --version` die Version. Die Regeln für Wünsche, Übernahmen und Veraltung stehen in der [Planung](Mittagsband-Planung.md), der Aufbau der Dateien im [Datenformat](Datenformat.md).

## Einstieg

Wo die CLI nach der Installation liegt und wie sie sich unter Windows und macOS aufrufen lässt, steht in der [Installationsanleitung](Installation.md#cli-und-mcp-server-finden).

```sh
mittagsband --data-dir ./planung init
mittagsband --data-dir ./planung import --input examples/planning.json --strict
mittagsband --data-dir ./planung analyze --period p1
mittagsband --data-dir ./planung allocate --period p1
mittagsband --data-dir ./planung export --output backup.json
```

Globale Optionen stehen vor dem Befehl. Ohne `--data-dir` gilt `.mittagsband` im Benutzerverzeichnis.

## Dateien

| Datei im Datenverzeichnis | Inhalt |
| --- | --- |
| `mittagsband.sqlite` | Planung; gemeinsam mit der Desktop-Oberfläche. `--db DATEI` wählt eine andere. |
| `mittagsband-wiederhergestellt-1.sqlite` | Entsteht, wenn die Oberfläche eine beschädigte Planung durch eine Sicherung ersetzt. Beide Programme verwenden dann die Datei mit der höchsten Nummer. |
| `mittagsband.sqlite.allocation.lock` | Leere Sperrdatei; verhindert zwei Verteilungen zugleich. |
| `config.toml` | `time_budget_seconds` (Standard 60) wird von Hand gepflegt, `theme` (`system`, `light` oder `dark`) auch von der Oberfläche; Kommentare und andere Einträge bleiben dabei erhalten. Die CLI beachtet `theme` nicht. Kommentare beginnen mit `#`. Unbekannte Einstellungen ignoriert das Programm; die CLI nennt sie auf stderr. Ungültiges TOML und Zeitbudgets, die keine positive ganze Zahl sind, führen zum Abbruch. |

Wunschmaximum und Scores gehören zur Periode, nicht in `config.toml`.

`init` legt Verzeichnis, Konfiguration und Datenbank an und lässt vorhandene Daten bestehen. Andere Befehle legen keine Datenbank an. Leere, fremde oder mit einer anderen Version angelegte Dateien werden unverändert abgewiesen. Handelt es sich um eine leere Datei oder eine SQLite-Datenbank, baut `init --force` sie neu auf:

```sh
# Achtung: löscht den gesamten Inhalt dieser Datenbank, auch fremde Tabellen.
mittagsband --data-dir ./planung init --force
```

Vorher andere Programme schließen und eine Sicherung anlegen. Das geschieht in einem Schritt; Konfiguration und andere Datenbanken bleiben erhalten. Während einer Verteilung wird das Zurücksetzen abgelehnt. Auch eine beschädigte Datenbank wird geleert, soweit SQLite sie noch lesen kann; soll sie erhalten bleiben, vorher kopieren. Kann SQLite die Datei nicht lesen, endet der Befehl mit einem Fehler: Datei verschieben oder mit `--db` einen anderen Pfad wählen.

Nur der angemeldete Benutzer darf Datenbank und Begleitdateien lesen; bestehende Datenbanken erhalten diesen Schutz beim Öffnen. Für `config.toml` gilt das nur unter Linux und macOS und nur, wenn das Programm sie angelegt hat; sonst gelten die Rechte der Datei oder des Ordners. Ist die Datenbank gerade belegt, wartet ein Befehl bis zu fünf Sekunden.

Meldet das Betriebssystem erst beim letzten Schritt des Speicherns einen Fehler, liest der Befehl den gespeicherten Stand nach. Ist die Änderung gespeichert, endet er wie sonst mit Exitcode 0. Sonst nennt die Meldung, dass nichts geändert wurde oder dass der Ausgang unklar ist; dann den Stand prüfen, etwa mit `export`, bevor der Befehl wiederholt wird. Das gilt auch für `init --force`.

## Vorschauen, Bestätigung und Revision

Alle Änderungsbefehle unterstützen `--dry-run`, `--yes`, `--json` und `--revision HASH`. Vorschauen sind immer JSON und verändern keine Daten. Eine interaktive Bestätigung steht auf stderr und benötigt eine vollständige affirmative Antwort mit Enter. Ohne Terminal ist `--yes` erforderlich. Ein normaler Import benötigt nur dann eine zusätzliche Bestätigung, wenn gespeicherte Datensätze oder Werte entfernt werden. Warnungen, Prioritätsanpassungen und Veraltungshinweise stehen ebenfalls auf stderr. JSON-Berichte, Exporte und Vorschauen enthalten keine Terminaldekoration oder zusätzlichen Statuszeilen.

Ein Vorschauobjekt enthält `plan`, `effects`, `notices` und gegebenenfalls `preview`. Der Plan bindet den ursprünglichen Datenstand an den vollständigen Zielbestand. `apply` übernimmt die darin festgelegten IDs; es erzeugt keine Übernahmeentwürfe erneut. Die angezeigten Folgen werden beim Anwenden noch einmal gegen den ursprünglichen Bestand geprüft. Änderungen seit der Vorschau führen zum Konflikt, ohne zu speichern. Ist eine Vorschau wegen der aufgeführten Folgen größer als 32 MiB, lehnt `apply` sie ab; dann nur den Inhalt von `plan` als Datei übergeben.

```sh
mittagsband --data-dir ./planung school-year create --year 2027 --copy-previous --dry-run > schuljahr-plan.json
mittagsband --data-dir ./planung apply --input schuljahr-plan.json --yes --json
```

Die Bestätigungsantwort mit `--json` enthält `status`, die neue `revision`, `created_periods` und `created_school_years`. Der Plan selbst hat die Versionsnummer `plan_version: 1`, `expected_revision` und ein Ziel `target.input` oder `target.backup`. `apply` akzeptiert das vollständige Vorschauobjekt oder direkt dessen `plan`-Objekt. Änderungen an der Plandatei gelten als neue Eingabe; vor Speicherung wird sie erneut geprüft und die Folgen werden angezeigt.

## Schuljahresübernahme

`school-year create --year 2027` legt ein zunächst leeres Schuljahr 2027/28 an. Mit `--copy-previous` werden Schüler ausschließlich aus 2026/27 vorgeschlagen. Fehlt dieses Schuljahr, ist die Vorschau leer. Aktive Schüler unter Klasse 10 sind ausgewählt; inaktive Schüler und Zehntklässler sind abgewählt. Bereits ausgeschiedene Schüler fehlen. Stammgruppe und Schuljahresattribute werden unverändert übernommen. Neue Schüler werden nach dem Anlegen über einen Planungseingaben-Import erfasst.

`--rows DATEI` bearbeitet Vorschläge vor der Bestätigung. Beispiel:

```json
[
  {"student_id":"s1","selected":true,"grade":3,"home_group":"Koalas","status":"inactive","attributes":{"haus":1}}
]
```

Erlaubt sind `student_id` und die optionalen Felder `selected`, `grade`, `home_group`, `status`, `attributes`. Nicht angegebene Werte bleiben beim Vorschlag. `""` oder `null` bei `home_group` entfernt die Stammgruppe. `attributes` ersetzt den vorgeschlagenen Attributsatz vollständig; `{}` entfernt alle Schuljahresattribute. Unbekannte Felder, doppelte Bearbeitungen und Schüler außerhalb der Vorschau sind Fehler. Statuswerte in JSON heißen `active`, `inactive`, `departed`; in SQLite werden sie als 1, 2, 3 gespeichert.

## Periodenübernahme

```sh
mittagsband --data-dir ./planung period create --year 2027 --name Herbst --start 2027-09-01 --end 2027-12-31 --source p1 --dry-run > perioden-plan.json
mittagsband --data-dir ./planung apply --input perioden-plan.json --yes --json
```

Ohne `--source` beginnt die Periode ohne Angebote. Ohne `--days` wird die Tagesauswahl der Quelle übernommen; `--days 2,4` wählt Dienstag und Donnerstag. `--max-wishes` und `--scores 1,1/2` überschreiben die vorgeschlagenen Werte. Bezeichnung, Beginn und Ende werden immer neu angegeben. Die Daten müssen innerhalb der beiden Kalenderjahre des Schuljahres liegen; Perioden dürfen sich global nicht überschneiden.

Alle Quellangebote sind zunächst ausgewählt. `--offers DATEI` kann Auswahl, Tageszuordnung, Variante und Bedingungen ändern. Dieses Beispiel verschiebt das Angebot `o1` auf Donnerstag; dazu muss der Tag gewählt sein, etwa mit `--days 2,4`:

```json
[
  {"source_offer_id":"o1","weekday":4}
]
```

`"selected": false` wählt ein Angebot ab. Unbekannte Angebote sind Fehler. Erlaubt sind `source_offer_id` und optional `selected`, `weekday` (1–7 oder null), `variant`, `conditions`. Bedingungen haben die Form aus dem [Datenformat](Datenformat.md#planungsdaten). Entfernte Wochentage erzeugen offene Zuordnungen. Jedes ausgewählte Angebot muss einem gewählten Tag zugeordnet sein; sonst wird nicht gespeichert. Neue Angebots- und Tages-IDs werden im endgültigen Plan festgelegt; Kursidentitäten bleiben erhalten. Die Teilnehmerliste wird aus den aktiven Schülern des eigenen Schuljahres gebildet. Wünsche, Quellteilnehmer und Ergebnisse werden nie übernommen.

## Teilnehmer und Löschen

- `participant add|remove --period ID --student ID` ändert die Teilnehmerliste unabhängig vom Status des Schülers.
- `period delete --period ID` und `school-year delete --year 2027` löschen mit Folgenvorschau und Bestätigung.

## Import und Export

`import --input DATEI` führt Datensätze anhand ihrer IDs zusammen, Kurse auch anhand ihres Namens; nicht genannte bleiben erhalten. Ungültige, doppelte und widersprüchliche Wünsche werden nach den [Importregeln](Mittagsband-Planung.md#wünsche) bereinigt. Auf stderr nennt jede `Warnung:` Schüler, Tag, Priorität, Angebot und Grund; geänderte Prioritäten erscheinen als `Hinweis:`. In der Vorschau stehen verworfene Wünsche unter `effects.rejected_wishes`, entfallende gespeicherte unter `effects.removed_wishes`, überschriebene Werte mit altem und neuem Stand unter `effects.changed_values`. Überschriebene brauchen keine Bestätigung. Entfielen gespeicherte Datensätze oder Werte, ist eine Bestätigung nötig. Mit `--strict` wird nichts gespeichert, wenn Wünsche entfielen oder zu bereinigen wären.

Fehlen bei einem genannten Datensatz `attributes`, `home_group`, `leader` oder `variant`, bleiben die gespeicherten Werte erhalten. `{}` bei `attributes`, `""` bei den übrigen sowie `null` bei allen löschen sie. Angegebene `attributes` ersetzen den ganzen Satz: Aus `{"haus": 1}` wird mit `{"neu": 1}` nur noch `{"neu": 1}`. Entfallende Werte stehen als `Hinweis:` auf stderr und in der Vorschau unter `effects.removed_values`; sie sind zu bestätigen, ohne Terminal mit `--yes`. `--strict` bricht ihretwegen nicht ab, erspart die Bestätigung aber auch nicht.

Stammgruppen lassen sich so für viele Schüler auf einmal eintragen. `grade` und `status` sind dabei Pflicht:

```json
{"schema_version":1,"student_years":[
  {"start_year":2026,"student_id":"s1","grade":3,"status":"active","home_group":"Koalas"}
]}
```

`export --output DATEI` schreibt ein vollständiges Backup, `--output -` auf stdout. Eine vorhandene Datei wird ohne Rückfrage überschrieben; für mehrere Sicherungsstände also verschiedene Namen verwenden. Mehr als 32 MiB werden abgelehnt, die vorhandene Datei bleibt dann erhalten. Unter Linux und macOS ist die Datei nur für den angemeldeten Benutzer freigegeben, sofern Laufwerk und Ordner nichts anderes vorgeben; unter Windows gelten die Rechte des Ordners. `restore --input DATEI` ersetzt den gesamten Bestand und zeigt vorher die Zahlen vor und nach der Wiederherstellung. `import` nimmt keine Backups an, `restore` keine reinen Planungsdaten.

`export --input-only --output DATEI` schreibt nur die Planungsdaten. Bearbeitet lassen sie sich mit `replace-input --input DATEI --dry-run` als vollständiger Ersatz planen: Fehlende Datensätze werden dabei entfernt, fehlende `attributes`, `home_group`, `leader` und `variant` geleert. Die Folgen stehen in der Vorschau, auch entfallende Kurse, Kursaliase, Laufnachweise und Bedingungen. Gespeicherte Wünsche zu entfernten oder verschobenen Angeboten, entfernten Tagen und Teilnahmen entfallen von selbst, auch wenn sie noch in der Datei stehen. Jeder andere ungültige Wunsch bricht ab, auch ein gespeicherter, den eine geänderte Bedingung im selben Ersatz ungültig macht: Er muss aus der Datei entfernt werden. Wer einen Schüler entfernt, muss zugleich seine Schuljahresdaten und Teilnahmen entfernen. Nennt ihn der Laufnachweis einer verbleibenden Periode, geht das nicht. Ohne Plan braucht `replace-input` zusätzlich `--revision HASH`.

## Verteilen und Ergebnisse

- `analyze --period ID` prüft, ob alle Teilnehmer an allen Tagen einen Platz finden, und nennt sonst die Engpässe. Es speichert nichts.
- `allocate --period ID [--time-budget SEKUNDEN]` verteilt und speichert. Scheitert nur die Ausgabe, etwa an einer geschlossenen Pipe, meldet der Befehl einen Fehler; das Ergebnis ist trotzdem gespeichert.
- `results --period ID` zeigt das gespeicherte Ergebnis.

`status` ist `optimal`, wenn alle drei Ziele bewiesen sind, sonst `feasible`; `proven_stages` nennt die bewiesenen, `timed_out` ein erreichtes Zeitlimit. `result_state: "stale"` kennzeichnet veraltete Ergebnisse; ihr Lauf beweist nichts mehr, der Status ist dann `unknown`.

Mit `--json` enthält der Bericht `schema_version`, Kurs- und Schülerlisten, Kennzahlen, Zuteilungen, Periodenmittel und unter `allocation_run` den Laufnachweis. Die Schülerlisten nennen unter `home_group` die Stammgruppe im Schuljahr der Periode; ohne Stammgruppe fehlt das Feld. Scores sind exakte Zeichenketten. In `statistics` zählt `participants` die Teilnehmerliste, `students` die vorhandenen Periodenmittel und `missing_period_scores` die fehlenden. `students_without_fulfilled_wish` teilt sich auf in `students_without_valid_wishes` und `students_with_valid_wishes_but_none_fulfilled`; bei veralteten Ergebnissen sind diese beiden `null`. `partial` kennzeichnet unvollständige veraltete Bestände; dann sind auch die drei Zielwerte in `value` und die Wunschkennzahlen `null`. Fehlende Mittel sind `null`, nicht 0.

## KI-Agenten

`mcp install`, `mcp status` und `mcp uninstall` tragen den MCP-Server in Claude Code und Codex ein, zeigen den Stand und entfernen ihn. Hinweise und Befehle stehen auf stderr. Fehlt das Programm des Agenten, gibt `install` den fertigen Eintrag auf stdout aus und endet mit einem Fehler. `--db` gilt hier nicht. Mehr in der [Anleitung](MCP-Einrichtung.md).

## Ausgabe

Farben und Animationen gibt es nur, wenn stdout und stderr Terminals sind. JSON, Exporte und Umleitungen bleiben frei davon. `--no-color` oder eine nicht leere Umgebungsvariable `NO_COLOR` schaltet Farben aus, `--no-progress` die Animation. Warnungen, Hinweise und Fortschritt stehen auf stderr.
