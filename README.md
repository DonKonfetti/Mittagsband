# Mittagsband

Mittagsband verteilt Schüler auf Kurse und berücksichtigt dabei Wünsche, Plätze, Teilnahmebedingungen und frühere Verteilungen. Das Programm läuft unter Windows/x64, Linux/x64 und macOS/ARM64. Die Planung liegt auf dem eigenen Rechner; Mittagsband selbst überträgt nichts ins Netz.

**Die Desktop-Oberfläche noch nicht für echte Schülerdaten verwenden:** Ihre [Abnahme](docs/Aufgabenpakete.md#desktop-oberfläche) steht aus. Über den MCP-Server gehen Daten an den Anbieter des KI-Agenten; auch dort [nur erfundene Daten verwenden](crates/mittagsband-mcp/README.md#datenschutz), bis die Schule das geklärt hat.

![Kursmatrix mit Plätzen und Klassenstufen je Wochentag](docs/bilder/kurse.png)

## Hintergrund

Im Mittagsband einer Schule finden an festen Wochentagen mehrere Kurse gleichzeitig statt. Jeder Schüler besucht an jedem dieser Tage genau einen Kurs und darf vorher Wünsche nennen. Beliebte Kurse haben aber zu wenig Plätze, manche stehen nur bestimmten Klassenstufen offen, und wer in einem Halbjahr leer ausging, soll im nächsten bessere Chancen haben.

Von Hand ist das mühsam, und ob es eine gerechtere Verteilung gäbe, lässt sich kaum erkennen. Mittagsband berechnet sie nach festen Regeln:

1. Möglichst wenige Schüler gehen ganz ohne erfüllten Wunsch aus.
2. Reicht es nicht für alle, haben die Vorrang, die bisher schlechter wegkamen.
3. Danach gewinnt die Verteilung mit den meisten Wunschpunkten. Ein Erstwunsch zählt dabei am meisten, weitere Wünsche zählen in der Regel weniger.

Die [fachliche Planung](docs/Mittagsband-Planung.md#ziele) beschreibt die Regeln genau, [Bewertungsfälle](examples/evaluation/README.md) rechnen sie an kleinen Beispielen vor.

## Funktionen

- **Planen:** Schuljahre und Perioden anlegen, Schüler ins nächste Schuljahr und Kurse aus einer früheren Periode übernehmen.
- **Bedingungen:** Kurse nach Plätzen, Klassenstufe, Geschlecht und eigenen Merkmalen begrenzen.
- **Prüfen:** Vor dem Verteilen feststellen, ob alle einen zulässigen Platz finden, und sonst zeigen, wo Plätze fehlen.
- **Verteilen:** Nach der besten Verteilung suchen. Reicht die Zeit nicht für den Nachweis, dass es keine bessere gibt, wird die beste gefundene gespeichert und gekennzeichnet. In einem Testfall mit 500 erfundenen Schülern dauerte die Verteilung mit der CLI je nach Rechner 1,5 bis 3,7 Sekunden ([Messwerte](docs/Entwicklung.md#dauer-einer-verteilung)).
- **Auswerten:** Kennzahlen und Listen nach Kurs und Schüler ausgeben, in der Desktop-Oberfläche auch nach Stammgruppe und zum Drucken.
- **Sichern:** Die ganze Planung in eine Datei speichern und wieder einspielen.

![Fertige Kurslisten nach dem Verteilen](docs/bilder/listen.png)

Bedienen lässt sich Mittagsband auf drei Wegen, die denselben Datenbestand verwenden: über die Desktop-Oberfläche, über die CLI und mit [KI-Agenten](#ki-agenten-anbinden). Zum Verteilen sind weder weitere Programme noch eine Internetverbindung nötig; der Solver HiGHS ist eingebaut.

## Installation

Die [Installationsanleitung](docs/Installation.md) zeigt, wie Sie eine veröffentlichte Version von der [Release-Seite](https://github.com/DonKonfetti/Mittagsband/releases) herunterladen, trotz der Warnungen von Windows und macOS starten, aktualisieren und entfernen. Wer möchte, kann Mittagsband auch [selbst bauen](docs/Entwicklung.md#bauen-und-starten).

## KI-Agenten anbinden

Ein KI-Agent auf dem eigenen Rechner kann die Planung über den mitgelieferten MCP-Server auswerten, pflegen und verteilen. Man schreibt ihm dann zum Beispiel:

- „Wer hat für den Herbst noch keinen Wunsch abgegeben?“
- „Trag diese Wunschliste ein.“
- „Wo fehlen am Montag Plätze?“
- „Verteile den Herbst und gib mir die Kurslisten als CSV.“

Eingerichtet wird das für Claude Code und Codex samt ChatGPT-Desktop in den Einstellungen der Oberfläche oder mit der CLI. Claude Desktop bekommt eine eigene Erweiterung; mit Claude Desktop und ChatGPT-Desktop ist die Anbindung unter Windows und macOS [erprobt](docs/MCP-Abnahme.md#ergebnisse).

Bevor der Agent Schüler, Kurse oder Wünsche ändert, zeigt ihm der Server die Folgen. Eine Sicherung entsteht, bevor Daten verloren gehen oder eine Verteilung ersetzt wird. Ob das KI-Programm vor einem Schritt nachfragt, hängt vom Schritt und von den [Freigaben](docs/MCP-Einrichtung.md#freigaben) dort ab; eine erste Verteilung kann ohne Rückfrage starten.

Der Server selbst öffnet keine Netzverbindung, **der Agent überträgt aber, was er liest, an seinen Anbieter**, auch Namen und Merkmale von Kindern. Die [Anleitung](docs/MCP-Einrichtung.md) führt durch Einrichtung, Datenschutz und einen Musterablauf.

## Dokumentation

| Bereich | Anleitung und Umfang | Für Entwickler |
| --- | --- | --- |
| Desktop-Oberfläche | [README](crates/mittagsband-desktop/README.md) | [Entwicklung](crates/mittagsband-desktop/Entwicklung.md), [Gestaltung](docs/Desktop-Stil.md) |
| CLI | [Handbuch](docs/CLI-Schuljahre.md) | [Prüfungen](docs/Entwicklung.md#tests) |
| MCP-Server | [KI-Agenten einrichten](docs/MCP-Einrichtung.md), [README](crates/mittagsband-mcp/README.md) | [Entwicklung](crates/mittagsband-mcp/Entwicklung.md), [Konzept](docs/MCP-Agentenanbindung.md) |
| Core | [Fachliche Planung](docs/Mittagsband-Planung.md), [Datenformat](docs/Datenformat.md) | [README](crates/mittagsband-core/README.md) |

Für das ganze Projekt:

- [Installation](docs/Installation.md): Herunterladen, Warnungen von Windows und macOS, Pfade, Aktualisieren und Entfernen
- [Entwicklung](docs/Entwicklung.md): Architektur, Bauen, Pakete, Releases und Tests
- [Aufgabenpakete](docs/Aufgabenpakete.md): Arbeitsstand und offene Punkte
- [Beispieldaten](examples/README.md)
- [Sicherheit](SECURITY.md): Sicherheitslücken vertraulich melden

## Lizenz

Mittagsband steht unter der [MIT-Lizenz](LICENSE). Die Lizenzen der verwendeten Rust-Pakete, der Rust-Standardbibliothek und weiterer eingebauter Teile stehen in den [Drittanbieter-Hinweisen](licenses/rust-THIRD_PARTY_NOTICES.txt). Die CLI zeigt sie mit `licenses`, die Oberfläche unter „Über Mittagsband“ → „Lizenzhinweise“. Was geprüft und was offen ist, steht in der [Lizenzprüfung](docs/Lizenzprüfung-HiGHS.md).
