# Bereitstellung von HiGHS

**Prototyp zu [Issue 11](https://github.com/DonKonfetti/Mittagsband/issues/11), Stand 25.12.2026:** HiGHS 1.16.1 wird aus dem Quellcode im Crate `highs-sys` gebaut und statisch in CLI und Oberfläche eingebunden. Mittagsband verteilt den Solver damit selbst. Das ersetzt die Entscheidung vom 07.10.2026, ihn nur herunterzuladen; ob es dabei bleibt, entscheidet sich nach der [nativen Abnahme](Aufgabenpakete.md#eingebautes-highs).

## Enthaltene Bestandteile

Geprüft sind der Quellcode und der Build unter Linux; HiPO, zlib und das Kommandozeilenprogramm von HiGHS sind abgeschaltet.

| Bestandteil | Lizenz |
| --- | --- |
| HiGHS | MIT |
| IPX und BASICLU (ERGO-Code) | MIT, wahlweise GPL 3; gewählt ist MIT |
| cuPDLP-C | MIT |
| pdqsort | zlib |

Die Texte liegen unter `licenses/sources/highs-sys-1.16.1/` und stehen in den [Drittanbieter-Hinweisen](../licenses/rust-THIRD_PARTY_NOTICES.txt), die beide Programme anzeigen. AMD, METIS, RCM, QDLDL und OpenBLAS gehören zu HiPO und werden nicht gebaut.

Laufzeitbibliotheken:

- **Linux:** glibc, libstdc++ und libgcc bleiben dynamisch gelinkt und kommen vom System. libstdc++ ist neu hinzugekommen.
- **macOS:** libc++ gehört zum System.
- **Windows:** Die Visual-C++-Laufzeit wird statisch gelinkt, damit die EXE ohne mitgelieferte DLL startet. Die Oberfläche nutzt nur die Universal CRT dynamisch, die zu Windows gehört.

Dieses Dokument ist keine rechtliche Freigabe. Offen bleiben die Bedingungen der statischen Visual-C++-Laufzeit, der fehlende Lizenztext der Rust-Anbindung `highs-sys` (das Projekt nennt nur „MIT OR Apache-2.0“ ohne Datei und Copyright-Vermerk) und die Punkte in Paket [T5](Aufgabenpakete.md#desktop-oberfläche). Bis dahin lädt die Pipeline weder CLI noch Oberfläche als Artefakt hoch.

## Externes HiGHS

`solver install` der CLI lädt weiterhin HiGHS 1.15.1 aus den offiziellen Releases, nur nach ausdrücklicher Zustimmung. Version und Prüfsummen sind festgelegt. Programm und Lizenztexte liegen danach unter `solvers/highs/<Version>/<Plattform>/` im Datenverzeichnis. Verwendet wird es nur, wenn `solver_path` darauf zeigt. Es dient als unabhängiger Vergleich in der Pipeline.

Dieses fertige Programm verteilt Mittagsband nicht weiter: Das statische Linux-Programm enthält unter anderem glibc (LGPL). Eigene Spiegelserver oder das Mitliefern des Solverordners bräuchten vorher eine neue Prüfung. Die Zustimmung des Benutzers ersetzt keine Lizenzpflichten.
