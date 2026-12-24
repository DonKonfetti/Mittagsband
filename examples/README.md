# Beispieldaten

Alle Namen und Daten sind erfunden.

- [`planning.json`](planning.json): kleiner importierbarer Datensatz für den Einstieg. Das [Datenformat](../docs/Datenformat.md) beschreibt den Aufbau.
- [`evaluation/`](evaluation/README.md): neun kleine Bewertungsfälle mit handgerechneten Erwartungen für knappe Plätze, Teilnahmebedingungen, historische Benachteiligung und fehlende Wünsche.
- [`two-periods.json`](two-periods.json): Sicherung mit zwei Perioden und gespeicherter Historie für Speicher- und Prüftests.

Dateien mit reinen Planungsdaten lassen sich mit `import` übernehmen. Dateien mit gespeicherten Ergebnissen (`two-periods.json` und die Bewertungsfälle F02 bis F04 und F09) sind Sicherungen; dafür dient `restore`.
