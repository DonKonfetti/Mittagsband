# Lizenzprüfung der Programme

Stand 27.12.2026 für CLI, MCP-Server und Oberfläche ([Issue 20](https://github.com/DonKonfetti/Mittagsband/issues/20)). Dieses Dokument hält fest, was belegt und was offen ist. **Es ist keine rechtliche Freigabe.**

Alle drei Programme teilen sich eine Datei mit [Drittanbieter-Hinweisen](../licenses/rust-THIRD_PARTY_NOTICES.txt). Sie nennt auch Pakete, die nur beim Bauen oder auf anderen Plattformen gebraucht werden. Was davon in den Programmen steckt, zählen die [Stücklisten](Entwicklung.md#stückliste-sbom) auf; ihre Angaben zu eingebetteten Bestandteilen beruhen auf diesem Dokument.

## Bereitstellung von HiGHS

HiGHS 1.16.1 wird aus dem Quellcode im Crate `highs-sys` gebaut und statisch in CLI, MCP-Server und Oberfläche eingebunden ([Issue 11](https://github.com/DonKonfetti/Mittagsband/issues/11)). Mittagsband verteilt den Solver damit selbst. Das ersetzt die Entscheidung vom 07.10.2026, ihn nur herunterzuladen. Ein externes HiGHS lädt und startet Mittagsband nicht mehr.

### Enthaltene Bestandteile

Geprüft sind der Quellcode und der Build unter Linux; HiPO, zlib und das Kommandozeilenprogramm von HiGHS sind abgeschaltet.

| Bestandteil | Lizenz |
| --- | --- |
| HiGHS | MIT |
| IPX und BASICLU (ERGO-Code) | MIT, wahlweise GPL 3; gewählt ist MIT |
| cuPDLP-C | MIT |
| pdqsort | zlib |
| Rust-Anbindung `highs-sys` | MIT oder Apache 2.0; gewählt ist Apache 2.0 |

Die Texte liegen unter `licenses/sources/highs-sys-1.16.1/` und stehen in den Drittanbieter-Hinweisen. AMD, METIS, RCM, QDLDL und OpenBLAS gehören zu HiPO und werden nicht gebaut; zstr braucht zlib, CLI11 das Kommandozeilenprogramm.

**`highs-sys`:** Das Crate nennt „MIT OR Apache-2.0“ nur in `Cargo.toml`; eine Lizenzdatei und einen Copyright-Vermerk gibt es weder dort noch im [Projekt](https://github.com/rust-or/highs-sys). MIT verlangt, „the above copyright notice“ beizulegen, und den gibt es nicht. [Apache 2.0](https://www.apache.org/licenses/LICENSE-2.0) verlangt in Abschnitt 4 für ein fertiges Programm den Lizenztext und eine vorhandene `NOTICE`-Datei; die fehlt hier. Der beigelegte Text erfüllt diese Pflichten, soweit erkennbar. Es bleibt ein Rest: Die Lizenz ist nur durch die Metadaten belegt. Eine Nachfrage beim Projekt stellt Mittagsband nicht (Entscheidung vom 27.12.2026).

### Laufzeitbibliotheken

- **Linux:** glibc, libstdc++ und libgcc bleiben dynamisch gelinkt und kommen vom System, ebenso WebKitGTK und GTK der Oberfläche. RPM und DEB fordern sie als Pakete der Distribution an und bringen keine Bibliothek mit; die Pipeline prüft den Inhalt. Ein AppImage gibt es deshalb nicht.
- **macOS:** libc++ gehört zum System.
- **Windows:** Die Visual-C++-Laufzeit wird statisch gelinkt, damit die EXE ohne mitgelieferte DLL startet. Die Oberfläche nutzt nur die Universal CRT dynamisch, die zu Windows gehört. Bedingungen: [unten](#statische-visual-c-laufzeit).

## Weitere Bestandteile

| Bestandteil | Ergebnis |
| --- | --- |
| Rust-Standardbibliothek 1.98.0 | Texte für die Bibliothek selbst und alles, was sie in die Programme bringt, einschließlich `compiler_builtins`, `libm` und LLVM compiler-rt. Die Übersicht `COPYRIGHT-library.html` aus der Toolchain ist lückenhaft und deshalb nicht die Grundlage. Auswahl und Quellen: [SOURCE.txt](../licenses/sources/rust-std-1.98.0/SOURCE.txt) |
| MPL-2.0-Pakete | Bei jedem steht der Link auf das Quellarchiv genau dieser Version bei crates.io ([MPL 2.0](https://www.mozilla.org/en-US/MPL/2.0/), Abschnitt 3.2). Das Skript erkennt sie an der Lizenzangabe; zurzeit sind es `cssparser`, `cssparser-macros`, `dtoa-short`, `option-ext` und `selectors`. Mittagsband ändert sie nicht. |
| WebView2-Loader (nur Oberfläche unter Windows) | Er stammt aus dem SDK [1.0.3800.47](https://www.nuget.org/packages/Microsoft.Web.WebView2/1.0.3800.47): Alle Loader-Dateien im Crate `webview2-com-sys` 0.39.1 sind bytegleich mit denen im NuGet-Paket. Dessen `LICENSE.txt` erlaubt die Weitergabe in Binärform, wenn Vermerk, Bedingungen und Haftungsausschluss beiliegen. Sie und `NOTICE.txt` liegen bei; beide sind mit denen von 1.0.4443.33 identisch. |
| Unicode-Daten | Mehrere Crates enthalten Tabellen aus Unicode 16 bis 18, legen den Vermerk dazu aber nicht oder in älterer Fassung bei. Ein eigener Abschnitt nennt Versionen, Vermerke und die aktuelle [Unicode-Lizenz](https://www.unicode.org/license.txt). |
| SQLite 3.54.1 | [Gemeinfrei](https://sqlite.org/copyright.html); der Vermerk steht bei `libsqlite3-sys`. |
| Fremder Code innerhalb von Crates | Das Skript sucht Lizenzdateien auch in Unterordnern. So kamen Texte bei `regex-syntax`, `rfd`, `tracing-core` und `wayland-protocols` hinzu. Für den Code von Google in `brotli-decompressor` liegt die im Crate fehlende MIT-Lizenz bei. Vermerke, die nur in Quelldateien stehen, sind im Skript einzeln benannt (`SOURCE_NOTICES`), etwa der BSD-Code in `futures-channel` und der aus musl in `tracing-subscriber`. Gefunden hat sie eine Textsuche in den eingebundenen Crates; neue Fälle erkennt das Skript nicht selbst. |

## Statische Visual-C++-Laufzeit

Zwei Einstellungen binden Code von Microsoft in die EXE-Dateien ein: `+crt-static` in [.cargo/config.toml](../.cargo/config.toml) bei allen dreien und Tauris Vorgabe `build.windows.staticVCRuntime` bei der Oberfläche. Tauri fordert `libcmt.lib` und `libvcruntime.lib` an, lässt die Universal CRT aber dynamisch. Geprüft sind die Originalbedingungen für Visual Studio 2022, das die Pipeline verwendet.

**Belegt:**

- **Was eingebunden ist:** CLI und MCP-Server importieren keine DLL der Universal CRT, die Oberfläche importiert sie als `api-ms-win-crt-….dll` ([Lauf 51947643696](https://github.com/DonKonfetti/Mittagsband/actions/runs/51947643696), Schritte „needs no Visual C++ runtime“). Die ersten beiden enthalten sie also statisch. Keines der drei importiert die Visual-C++-Laufzeit als DLL.
- **Woraus die Programme gelinkt sind:** Visual C++ 14.44.35207 und das Windows SDK 10.0.26100.0. `scripts/package.py` schreibt beides und die Zahl der übernommenen Objektdateien in das Protokoll jedes Paketbaus ([Lauf 52165273027](https://github.com/DonKonfetti/Mittagsband/actions/runs/52165273027), Schritt „Build programs and packages“):

  | Bibliothek | CLI | MCP-Server | Oberfläche |
  | --- | --- | --- | --- |
  | `libcmt.lib` | 49 | 49 | 51 |
  | `libvcruntime.lib` | 30 | 30 | 28 |
  | `libcpmt.lib` | 32 | 32 | 32 |
  | `libucrt.lib` | 225 | 226 | – |

- **Universal CRT (`libucrt.lib`, CLI und MCP-Server):** Die [Liste zum Windows SDK](https://learn.microsoft.com/en-us/legal/windows-sdk/redist) erlaubt ausdrücklich, die `.lib`-Dateien unter `Lib\<version>\ucrt\x64` als Teil des eigenen Programms weiterzugeben. Die [SDK-Bedingungen](https://learn.microsoft.com/en-us/legal/windows-sdk/license) verlangen unter anderem: nur das gelinkte Ergebnis weitergeben, einen eigenen Copyright-Vermerk anzeigen, Weiterverteiler und Endnutzer auf Bedingungen verpflichten, die den Code mindestens ebenso schützen, und Microsoft von Ansprüchen freistellen.
- **Visual Studio:** Die Lizenzen für [Enterprise und Professional](https://visualstudio.microsoft.com/license-terms/vs2022-ga-proenterprise/) und für [Community](https://visualstudio.microsoft.com/license-terms/vs2022-ga-community/) erlauben im Abschnitt „Distributable Code“ die Weitergabe von Code aus der [Liste für 2022](https://learn.microsoft.com/en-us/visualstudio/releases/2022/redistribution). Auch sie verlangen Bedingungen für Weiterverteiler und Endnutzer, Enterprise und Professional zusätzlich die Freistellung.
- Die [Dokumentation der Laufzeit](https://learn.microsoft.com/en-us/cpp/c-runtime-library/crt-library-features) beschreibt das statische Linken als vorgesehenen Weg und nennt nur die Debug-Fassungen „Not redistributable“.

**Nicht belegt:**

- Die Liste für Visual Studio 2022 nennt DLLs, Merge-Module und Installationspakete, aber **keine der statischen Bibliotheken** `libcmt.lib`, `libvcruntime.lib` und `libcpmt.lib`. Eine ausdrückliche Erlaubnis für sie wurde nicht gefunden. In einer [Anfrage dazu](https://learn.microsoft.com/en-us/answers/questions/949795/distributing-application-statically-linked-to-vc-r) fand auch ein Mitarbeiter von Microsoft keine Regelung.
- **C++-Standardbibliothek (`libcpmt.lib`):** Microsoft veröffentlicht ihren [Quellcode](https://github.com/microsoft/STL) unter [Apache 2.0 mit LLVM-Ausnahme](https://github.com/microsoft/STL/blob/main/LICENSE.txt); einzelne Dateien tragen [weitere Vermerke](https://github.com/microsoft/STL/blob/main/NOTICE.txt). Die Ausnahme befreit Code, der beim Übersetzen in das Programm gelangt, etwa aus Headern, von der Pflicht zum Beilegen. Ob diese Lizenz auch für die mit Visual Studio gelieferte fertige Bibliothek gilt, ist nicht belegt.
- **SDK-Version:** Die geprüften SDK-Bedingungen nennen das SDK für Windows 10. Der Runner linkt mit 10.0.26100.0, dem SDK für Windows 11. Ob dafür andere Bedingungen gelten, ist nicht geprüft.
- Mittagsband steht unter MIT und verpflichtet Endnutzer zu nichts. Ob das der Forderung nach schützenden Bedingungen genügt, ist offen. Sie gälte auch für mitgelieferte DLLs.
- Die Programme baut ein GitHub-Runner mit Visual Studio Enterprise. Ob dessen Lizenz das Recht zur Weitergabe einschließt, ist nicht geprüft.

**Entscheidung vom 27.12.2026:** Die Laufzeit bleibt statisch gelinkt; das Projekt nimmt das verbleibende Risiko an. Die Punkte unter „Nicht belegt“ sind damit nicht geklärt. Nicht gewählt sind eine Nachfrage bei Microsoft und dynamisches Linken mit einer [von Microsoft installierten Laufzeit](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist): Die EXE liefe dann nicht mehr ohne diese Installation, und kleine Startdateien von Microsoft blieben auch dann eingebunden.

## Zugang zu den Hinweisen

Die CLI zeigt sie mit `licenses`, die Oberfläche unter „Über Mittagsband“ → „Lizenzhinweise“. **Der MCP-Server bekommt keine eigene Ausgabe:** Ihn startet der Agent und kein Mensch, stdout gehört dem Protokoll, und im gemeinsamen Paket liegen die Datei und die CLI bei. Wer den Server allein weitergibt, muss die Datei beilegen.

**Pakete:** `scripts/package.py` legt jedem Paket `LICENSE` und `rust-THIRD_PARTY_NOTICES.txt` bei, und die Pipeline vergleicht beide mit dem Repository.

| Paket | Ort der Dateien |
| --- | --- |
| RPM und DEB | `/usr/share/licenses/mittagsband`; im DEB zusätzlich `/usr/share/doc/mittagsband/copyright` |
| ZIP für Windows | neben den Programmen |
| ZIP für macOS | neben der App und in ihr unter `Contents/Resources`, damit sie beim Verschieben dabeibleiben |

## Offen

- Veröffentlichung des ersten Releases, siehe Paket [T5](Aufgabenpakete.md#desktop-oberfläche). Während eines Laufs mit einem Tag stehen die Pakete einen Tag lang als Artefakte bereit, auch ohne dass ein Entwurf entsteht. Der [Release-Workflow](Entwicklung.md#release) lädt nur die geprüften Pakete, die Erweiterungen für Claude Desktop und die [Stücklisten](Entwicklung.md#stückliste-sbom) hoch; Pakete und Erweiterungen enthalten die Lizenzhinweise.
