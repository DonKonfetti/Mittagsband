# Sicherheit

Mittagsband ist für die Planung mit Schülerdaten gedacht. Sicherheitslücken deshalb bitte vertraulich melden, nicht in einem öffentlichen Issue oder Pull Request.

## Unterstützte Versionen

Unterstützt wird nur die jeweils neueste veröffentlichte Version. Ältere Versionen erhalten keine Korrekturen. Bis zur [Abnahme der Desktop-Oberfläche](docs/Aufgabenpakete.md#desktop-oberfläche) (T4) erscheinen nur Vorabversionen; sie sind nicht für echte Schülerdaten bestimmt.

Support und Reaktionszeiten werden nicht zugesagt.

## Sicherheitslücke melden

1. Im Repository den Bereich [„Security and quality“](https://github.com/DonKonfetti/Mittagsband/security) öffnen und „Report a vulnerability“ wählen oder direkt das [Meldeformular](https://github.com/DonKonfetti/Mittagsband/security/advisories/new) aufrufen. Nötig ist ein Konto bei GitHub.
2. Version, Betriebssystem und betroffenen Teil nennen: Desktop-Oberfläche, CLI oder MCP-Server.
3. Beschreiben, was ein Angreifer erreichen kann und wie sich das mit erfundenen Daten nachvollziehen lässt.

Die Meldung sehen zunächst nur Sie und die Verantwortlichen des Projekts.

## Keine echten Daten hochladen

**Laden Sie keine echten Schülerdaten hoch, auch nicht in einer vertraulichen Meldung.** Das gilt ebenso für:

- Planungsdateien, Sicherungen und Exporte
- Protokolle und Fehlermeldungen, aus denen Namen und andere persönliche Angaben nicht entfernt sind
- Bildschirmfotos mit echten Daten

Verwenden Sie erfundene Beispiele: Die Oberfläche lässt sich [mit 200 erfundenen Kindern starten](docs/Installation.md#erster-start), weitere [Beispieldaten](examples/README.md) liegen im Repository.

## Andere Fehler

Fehler ohne Bezug zur Sicherheit gehören in ein [Issue](https://github.com/DonKonfetti/Mittagsband/issues/new/choose). Auch dort nur erfundene Daten verwenden.
