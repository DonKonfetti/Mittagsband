# Bereitstellung von HiGHS

Mittagsband liefert HiGHS nicht mit. Entscheidung vom 07.10.2026: Der Solver wird bei Bedarf direkt aus den offiziellen Releases geladen, ausschließlich nach ausdrücklicher Zustimmung. Version und Prüfsummen sind festgelegt. Programm und Lizenztexte liegen danach unter `solvers/highs/<Version>/<Plattform>/` im Datenverzeichnis und werden offline wiederverwendet.

Grund: HiGHS 1.15.1 selbst steht unter der [MIT-Lizenz](https://github.com/ERGO-Code/HiGHS/blob/v1.15.1/LICENSE.txt). Wer das fertige Programm weiterverteilt, muss aber die Pflichten aller enthaltenen Komponenten erfüllen. Das statische Linux-Programm enthält unter anderem glibc (LGPL); welche Quellen und Materialien dafür mitzuliefern wären, ist nicht abschließend geprüft. Beim direkten Download verteilt Mittagsband diese Dateien nicht selbst.

Eigene Spiegelserver oder das Mitliefern des Solverordners wären wieder Weiterverteilung und bräuchten vorher eine neue Prüfung. Die Zustimmung des Benutzers ersetzt keine Lizenzpflichten. Dieses Dokument ist keine rechtliche Freigabe.
