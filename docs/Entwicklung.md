# Entwicklung

Bauen, Pakete, Releases und Prüfungen für das ganze Projekt. Eigene Seiten haben der [Kern](../crates/mittagsband-core/README.md), die [Oberfläche](../crates/mittagsband-desktop/Entwicklung.md) und der [MCP-Server](../crates/mittagsband-mcp/Entwicklung.md). Was als Nächstes ansteht, führen die [Aufgabenpakete](Aufgabenpakete.md).

## Architektur

| Crate | Aufgabe |
| --- | --- |
| `crates/mittagsband-core` | Fachmodell, exakte Scores, Prüfung, Machbarkeit, Optimierung, SQLite, Dateiformate |
| `crates/mittagsband-cli` | Befehle und Terminalausgabe |
| `crates/mittagsband-desktop` | Oberfläche mit Tauri; eingebettete Dateien in einem WebView, ohne Webserver |
| `crates/mittagsband-mcp` | MCP-Server über stdio: Protokoll, Beschreibungen und Handbuch für KI-Agenten |

Alle fachlichen Regeln stehen im Kern. HiGHS rechnet im selben Prozess; Abbruch und Zeitlimit wirken deshalb nur zwischen zwei Rechenschritten, und ein Absturz im Solver beendet das Programm.

## Bauen und starten

Fertige Pakete liegen jedem veröffentlichten [Release](https://github.com/DonKonfetti/Mittagsband/releases) bei, siehe [Installation](Installation.md). Dieser Abschnitt beschreibt den Bau aus dem Quelltext.

Die Toolchain steht in `rust-toolchain.toml`. SQLite und HiGHS werden mitkompiliert. Das braucht einen C- und C++-Compiler, CMake und libclang (Fedora: `gcc-c++ cmake clang-libs`, Ubuntu: `g++ cmake libclang-dev`, Windows: Visual Studio Build Tools, CMake und LLVM, macOS: Xcode und CMake). Die Desktop-Oberfläche braucht unter Linux zusätzlich die Entwicklungspakete von WebKitGTK 4.1; die [Pipeline](../.github/workflows/rust.yml) nennt sie.

```sh
# Desktop-Oberfläche mit 200 erfundenen Schülern, ohne eigene Daten anzufassen
cargo run --release --locked -p mittagsband-desktop -- --beispiele 200

# CLI mit eigenem Datenordner
cargo build --release --locked -p mittagsband-cli
target/release/mittagsband --data-dir ./planung init
target/release/mittagsband --data-dir ./planung import --input examples/planning.json --strict
target/release/mittagsband --data-dir ./planung analyze --period p1
target/release/mittagsband --data-dir ./planung allocate --period p1
```

Die Programme heißen `mittagsband`, `mittagsband-desktop` und `mittagsband-mcp`, unter Windows mit der Endung `.exe`. Ohne `--data-dir` verwenden alle `.mittagsband` im Benutzerverzeichnis.

### HiGHS nur einmal kompilieren

HiGHS braucht am längsten. Cargo kompiliert es für jede Kombination von Features neu, mit der es die Hilfs-Crates von `highs-sys` baut, etwa `syn` und `regex`. Von sich aus wählt es für CLI, MCP-Server und Oberfläche verschiedene. Die `build-dependencies` in der [Cargo.toml des Kerns](../crates/mittagsband-core/Cargo.toml) gleichen sie an und haben sonst keinen Zweck.

Nach Änderungen an Abhängigkeiten kann die Liste unvollständig sein. Die Programme bleiben dann richtig, nur das Bauen dauert länger. Die Pipeline warnt in diesem Fall im Paketjob. Welche Features abweichen, zeigt ein Vergleich der Ausgaben von `cargo tree --locked -e normal,build --no-dedupe --prefix none -f '{p} {f}' -p mittagsband-cli` mit denen für `mittagsband-mcp` und `mittagsband-desktop`. Maßgeblich sind nur die Crates aus `cargo tree --locked -e normal,build -p highs-sys`.

## Pakete

`python3 scripts/package.py` baut die drei Programme einzeln und legt sie mit den Lizenzhinweisen als Paket für das eigene System in `dist/` ab. Unter Linux entstehen ohne Angabe beide Formate, mit `rpm` oder `deb` dahinter nur das eine. Die Pipeline verwendet denselben Aufruf.

| System | Paket | Zusätzlich nötig für dieses Format |
| --- | --- | --- |
| Fedora/x64 | `.rpm` mit Menüeintrag | `rpm-build` |
| Debian, Ubuntu/x64 | `.deb` mit Menüeintrag | `dpkg-dev` |
| Windows/x64 | `.zip`, ohne Installation nutzbar | – |
| macOS/ARM64 | `.zip` mit `Mittagsband.app`; CLI und MCP-Server liegen darin unter `Contents/MacOS` | `tauri-cli` 2 |

Ein Linux-Paket läuft nur auf Systemen, deren glibc mindestens so neu ist wie die beim Bauen. Unter Fedora baut `python3 scripts/package.py rpm` daher ein Paket für den eigenen Rechner. Pakete für andere entstehen wie in der Pipeline unter Ubuntu 22.04, auch im Container (`docker` geht ebenso):

```sh
podman build -t mittagsband-paketbau packaging
podman run --rm --security-opt label=disable -v "$PWD:/source" mittagsband-paketbau
```

Die fertigen Pakete prüfen, unter Linux in einem neuen Container und ohne etwas auf dem eigenen Rechner zu installieren. `dist/` behält Pakete früherer Versionen; dann den genauen Namen angeben:

```sh
bash scripts/check-linux-package.sh dist/Mittagsband-*.rpm registry.fedoraproject.org/fedora:45 /tmp/bilder
bash scripts/check-linux-package.sh dist/Mittagsband-*.deb docker.io/library/ubuntu:22.04 /tmp/bilder
bash scripts/check-zip.sh dist/Mittagsband-*.zip ./neuer-ordner   # Windows (Git Bash) und macOS
```

## Prüfungen vor dem Merge

`main` verlangt bei Pull Requests die Jobs für Linux und Windows sowie „macOS passed or had no runner“. GitHub stellt für macOS oft keinen Rechner bereit und bricht den Job dann nach etwa 15 Minuten ab. Dieser letzte Job läuft unter Linux und wertet mit `scripts/macos_gate.py` den macOS-Job aus. Unter macOS erledigt ein einziger Job Tests und Pakete, damit GitHub nur einen Rechner finden muss:

| macOS-Job | Merge |
| --- | --- |
| bestanden | möglich |
| mangels Rechner nicht gelaufen | möglich, mit Warnung am Lauf |
| mangels Rechner nicht gelaufen, aber zuvor am selben Commit gescheitert oder mitten im Lauf abgebrochen | gesperrt, bis er besteht |
| alles andere, auch von Hand oder durch einen neueren Lauf abgebrochen | gesperrt |

Den fehlenden Rechner erkennt das Skript an der Meldung, die GitHub an den Job hängt. Ihr Wortlaut ist nicht dokumentiert. Ändert er sich, sperrt der Job, und `NO_RUNNER` im Skript ist anzupassen. Der Lauf insgesamt bleibt auch dann rot, wenn der Merge möglich ist.

Zusätzlich verlangt `main` den Job „Dependency Review“, der [neue verwundbare Abhängigkeiten](#abhängigkeiten-aktualisieren) abweist, und Ergebnisse der [Codeanalyse](#codeanalyse-mit-codeql) ohne schwere Befunde.

Ein Pull Request bringt seine Workflows und Prüfskripte selbst mit und könnte die Pflichtjobs damit aushebeln. Änderungen unter `.github` und `scripts` deshalb vor dem Merge eigens darauf ansehen.

Ein macOS-Fehler kann so unbemerkt auf `main` gelangen. Für ein [Release](#release) und für die native Abnahme eines Aufgabenpakets muss der macOS-Job gelaufen und bestanden sein.

## Release

Ein Tag `v<Version>` auf `main` startet den [Release-Workflow](../.github/workflows/release.yml). Er führt die ganze Pipeline aus und legt erst danach einen Entwurf an: mit den dort geprüften Paketen, den Erweiterungen für Claude Desktop, einer [Stückliste](#stückliste-sbom) je System und `SHA256SUMS`. Für jede dieser Dateien hinterlegt er vorher eine [Attestierung](#attestierungen-und-unveränderliche-releases) und prüft sie. Der Entwurf ist nur für Mitarbeitende mit Schreibrecht sichtbar, bis ihn jemand von Hand veröffentlicht.

1. Die Version in `Cargo.toml` per Pull Request setzen, `Cargo.lock` mit committen. Vorabversionen haben genau einen Bindestrich, etwa `0.2.0-rc.1`.
2. Den gemergten Commit auf `main` heraussuchen: `git fetch origin`, `git log --oneline -5 origin/main`. Auf den Lauf für `main` muss niemand warten, denn der Release-Workflow führt dieselben Prüfungen auf allen Systemen selbst aus. Ist der Lauf für diesen Commit schon gescheitert, nicht nur mangels Rechner, zuerst den Fehler beheben.
3. Genau diesen Commit markieren, nicht `origin/main`, das inzwischen weiter sein kann: `git tag v0.1.0 <Commit>`, `git push origin v0.1.0`.
4. Den Entwurf erst veröffentlichen, wenn der Workflow vollständig bestanden ist und die Dateien ausprobiert sind. Den Tag bis dahin nicht verschieben: Der Entwurf nennt den Commit, aus dem die Pakete stammen, und `git ls-remote origin 'refs/tags/v0.1.0*'` muss denselben zeigen (bei annotierten Tags die Zeile mit `^{}`). Nach der Veröffentlichung sind Tag und Dateien [gesperrt](#attestierungen-und-unveränderliche-releases).

Ob ein Release möglich ist, entscheidet allein sein eigener Lauf, und dort muss auch macOS bestehen. Vorher entsteht kein Entwurf. Fehlte GitHub ein Rechner oder brach etwas zufällig ab, die gescheiterten Jobs erneut starten. Die Pakete der übrigen Systeme liegen dafür ab dem Ende ihres Paketjobs nur einen Tag lang als Artefakte am Lauf; ist eines abgelaufen, alle Jobs erneut starten. Muss sich dagegen der Quelltext ändern, den Tag löschen (`git push origin :refs/tags/v0.1.0`, `git tag -d v0.1.0`), den Fehler per Pull Request beheben und den neuen Commit markieren.

Passt der Tag nicht genau zur Version oder liegt der Commit nicht auf `main`, bricht der Workflow vor dem Bauen ab. Gibt es für den Tag schon einen Entwurf oder ein Release, ändert er daran nichts und schlägt am Ende fehl. Für einen neuen Versuch mit derselben Version den Entwurf samt Tag löschen (`gh release delete v0.1.0 --cleanup-tag`) und den Tag neu setzen. Vorher nachsehen, dass es noch ein Entwurf ist: Der Befehl löscht auch veröffentlichte Releases, und deren Tag ist danach [verbraucht](#attestierungen-und-unveränderliche-releases).

Fällt nur der letzte Job aus, genügt es, ihn erneut zu starten. Waren die Dateien schon attestiert, bekommen sie dabei eine zweite Attestierung; das stört nicht. Bricht er beim Hochladen ab, bleibt ein unvollständiger Entwurf zurück; ihn vorher ohne den Tag löschen (`gh release delete v0.1.0`). Die Artefakte liegen auch dann einen Tag lang am Lauf, wenn ein anderes System durchfällt, und angemeldete GitHub-Benutzer können sie herunterladen. Läufe für Pull Requests und `main` laden keine Programme hoch.

Bis zur Abnahme T4 ist jedes Release eine Vorabversion mit dem Hinweis „nicht für echte Schülerdaten“. Danach `--prerelease` im Workflow und den Hinweis in [release-notes.md](../packaging/release-notes.md) entfernen.

### Stückliste (SBOM)

`Mittagsband-<Version>-<System>.cdx.json` zählt maschinenlesbar auf, was in den Programmen steckt, etwa damit ein Werkzeug sie mit bekannten Schwachstellen vergleichen kann. Es gibt eine Datei je System; RPM und DEB enthalten dieselben Programme und teilen sich eine. Die Lizenzhinweise und ihre Prüfung bleiben maßgeblich, die Stückliste ersetzt sie nicht.

Der Paketjob erzeugt sie mit `scripts/sbom.py` aus dem ausgecheckten Commit, auch bei Pull Requests. Nur ein Release lädt sie hoch. Von Hand, nach `cargo fetch --locked` und ohne offene Änderungen:

```sh
python3 scripts/sbom.py write                         # für das eigene System nach dist/
python3 scripts/sbom.py write --all --output <Ordner> # für alle drei Systeme
python3 scripts/sbom.py linked target/release         # nach dem Paketbau: Bibliotheken der Programme vergleichen
```

| Bestandteil | In der Datei |
| --- | --- |
| direkte und indirekte normale Abhängigkeiten | ja, mit Version und Prüfsumme aus `Cargo.lock`; jedes Programm wird wie beim Bauen einzeln mit seinen Features aufgelöst |
| HiGHS samt IPX, BASICLU, cuPDLP-C und pdqsort, SQLite, Rust-Standardbibliothek, WebView2-Loader | ja; die Versionen stammen aus den gelockten Quellen und aus `licenses/sources`. BASICLU und pdqsort nennen keine, das ist als Lücke vermerkt |
| statische Visual-C++-Laufzeit unter Windows, in CLI und MCP-Server auch die Universal CRT | ja, aber ohne Version, denn die hängt vom Build-Rechner ab. Sie steht im Protokoll des Paketbaus |
| Bibliotheken des Systems, etwa glibc und WebKitGTK | als `isExternal`, ohne Version; sie gehören nicht zum Paket |
| Build- und Testabhängigkeiten, Prozedurmakros | nein; sie laufen nur beim Bauen. Auch wenn von ihnen erzeugter Code im Programm steht, zählen sie nicht als Bestandteil |

- **Programme:** Die Eigenschaft `mittagsband:program` sagt, welche der drei Programme einen Bestandteil enthalten, `mittagsband:package` am Programm, in welchen Paketen es liegt. Die `.mcpb`-Erweiterung enthält nur `mittagsband-mcp`. Der Graph unter `dependencies` gilt für alle drei zusammen und eignet sich nicht für diese Zuordnung.
- **Lücken:** Sie stehen als `mittagsband:gap` am Bestandteil oder unter `metadata`. Nicht einzeln aufgeführt sind zur Laufzeit nachgeladene Bibliotheken, Hilfscode der C- und C++-Compiler sowie fremder Code, den Autoren in ihre Crates übernommen haben.
- **Gleicher Commit, gleiche Datei:** Zeit und Seriennummer leiten sich vom Commit ab, und nichts hängt vom Rechner ab. Jeder Paketjob erzeugt alle drei Dateien und gibt ihre SHA-256-Summen aus; sie müssen in den Protokollen aller Systeme gleich sein. Lokale Pfade, E-Mail-Adressen sowie URLs mit Benutzer oder Abfrage, die Zugangsdaten enthalten könnten, weist das Skript ab.
- **Format:** CycloneDX 1.7, weil erst diese Version mit `isExternal` Bibliotheken kennzeichnen kann, die das System stellt. Das Skript prüft jede Datei gegen das [offizielle Schema](../scripts/cyclonedx/SOURCE.txt), das unverändert im Repository liegt. Python bringt keinen Prüfer für JSON-Schemas mit; `scripts/json_schema.py` beherrscht alles, was dieses Schema verwendet, und bricht bei unbekannten Schlüsselwörtern ab. So braucht die Prüfung weder Netzzugriff noch weitere Pakete und läuft bei jedem Erzeugen.

Ändert sich ein eingebetteter Bestandteil, bricht das Skript ab, statt veraltete Angaben zu schreiben: wenn zu einer neuen Version von `highs-sys`, `libsqlite3-sys`, `webview2-com-sys` oder Rust das geprüfte Verzeichnis unter `licenses/sources` fehlt, wenn HiGHS andere fremde Bestandteile nennt oder wenn ein Crate neu nativen Code mitbringt. Dann den Bestandteil prüfen, die [Lizenzprüfung](Lizenzprüfung-HiGHS.md) ergänzen und die Listen im Skript anpassen. `linked` bemerkt ebenso, wenn die Programme andere Bibliotheken von Microsoft oder des Systems verwenden.

### Attestierungen und unveränderliche Releases

Der letzte Job signiert mit [`actions/attest`](https://github.com/actions/attest), aus welchem Repository, Workflow, Tag und Commit die Dateien stammen, auch `SHA256SUMS`. Danach prüft er jede Datei und legt erst dann den Entwurf an. Nur dieser Job darf signieren. Die Attestierungen sind sofort öffentlich, auch wenn der Entwurf später verworfen wird. Ob eine Datei zum aktuellen Stand gehört, zeigt deshalb erst die Prüfung mit dem Commit:

```sh
gh attestation verify <Datei> -R DonKonfetti/Mittagsband \
  --signer-workflow DonKonfetti/Mittagsband/.github/workflows/release.yml \
  --source-ref refs/tags/v0.1.0 --source-digest <Commit>
```

In den Einstellungen des Repositorys sind [unveränderliche Releases](https://docs.github.com/en/code-security/concepts/supply-chain-security/immutable-releases) aktiviert. Entwürfe bleiben änderbar. Mit der Veröffentlichung sperrt GitHub Tag und Dateien, auch bei Vorabversionen; nur Titel, Hinweise und die Kennzeichnung als Vorabversion oder neuestes Release lassen sich noch ändern. Wird ein solches Release gelöscht, lässt sich sein Tag nie wieder verwenden. Korrekturen deshalb immer als neue Version veröffentlichen.

Nach der Veröffentlichung prüfen:

```sh
gh api repos/DonKonfetti/Mittagsband/releases/tags/v0.1.0 --jq .immutable   # true
gh release verify-asset v0.1.0 <Datei> -R DonKonfetti/Mittagsband
```

Attestierungen ersetzen weder eine Signatur für Windows noch die Notarisierung durch Apple.

## Sicherheitsmeldungen

Die [Sicherheitshinweise](../SECURITY.md) nennen den vertraulichen Meldeweg. Meldungen stehen auf GitHub im Bereich „Security and quality“ unter „Advisories“, gefundene Zugangsdaten unter „Secret scanning“, Befunde der Codeanalyse unter „Code scanning“, bekannte Schwachstellen in [Abhängigkeiten](#abhängigkeiten-aktualisieren) unter „Dependabot“.

### Sicherheitslücken

1. **Sichten:** Mit erfundenen Daten nachvollziehen. Rückfragen nur in der Meldung selbst stellen. Trifft sie zu, mit „Accept and open as draft“ annehmen, sonst mit Begründung schließen.
2. **Betroffene Versionen ermitteln:** Veröffentlichte Versionen und `main` prüfen und im Entwurf des Advisorys eintragen.
3. **Vertraulich beheben:** In der Meldung mit „Start a temporary private fork“ einen privaten Fork anlegen und die Korrektur dort als Pull Request vorbereiten. Branches und Commits im öffentlichen Repository würden die Lücke verraten. Im privaten Fork [läuft keine Pipeline](https://docs.github.com/en/code-security/tutorials/fix-reported-vulnerabilities/collaborate-in-a-fork), deshalb alle [Tests](#tests) von Hand ausführen. Sind veröffentlichte Versionen betroffen, dort auch schon die Versionsnummer für das nächste [Release](#release) erhöhen.
4. **Mergen:** Vorher den Text des Advisorys fertigstellen, denn ab jetzt wird die Lücke erkennbar. In der Meldung „Merge pull request(s)“ wählen; der Lauf für `main` holt die Prüfungen auf allen Systemen nach. GitHub kann diesen Merge ablehnen, weil die Pflichtprüfungen für `main` fehlen. Dann die Regeln nicht lockern, sondern die fertige Korrektur als normalen Pull Request einreichen und mergen, sobald er besteht. Sie ist dann schon mit dem Push des Branches öffentlich, sonst erst mit dem Merge.
5. **Veröffentlichen:** Waren veröffentlichte Versionen betroffen, sofort nach dem Merge das Release erstellen und veröffentlichen, dann das Advisory mit betroffenen und korrigierten Versionen.

### Zugangsdaten

Secret Scanning durchsucht das Repository nach Mustern bekannter Anbieter. Push Protection weist Pushes ab, die Zugangsdaten nach einem Teil dieser Muster enthalten. Allgemeine Muster, etwa private Schlüssel, erkennen beide hier nicht: Diese Suche bietet GitHub nur für Repositorys von Organisationen an, ebenso die erweiterte Gültigkeitsprüfung für Zugangsdaten anderer Anbieter.

- **Push abgewiesen:** Die Zugangsdaten aus allen betroffenen lokalen Commits entfernen. Die Sperre nur umgehen, wenn es nachweislich keine echten Zugangsdaten sind.
- **Schon veröffentlicht:** Zuerst beim Anbieter widerrufen oder ersetzen und prüfen, ob sie missbraucht wurden. Sie aus der Historie zu entfernen, genügt nicht, denn Kopien können längst bestehen. Danach den Befund mit dem passenden Grund schließen.

Zum Testen nie echte Zugangsdaten einchecken.

### Codeanalyse mit CodeQL

CodeQL untersucht Rust, JavaScript, Python und die Workflows auf Sicherheitslücken: bei Pull Requests, nach jedem Merge auf `main` und wöchentlich, solange es in den letzten 180 Tagen einen Push oder Pull Request gab. Es ersetzt weder Tests noch das Nachdenken über Vertrauensgrenzen, etwa bei Tauri und im MCP-Server. Eingerichtet ist es als „Default Setup“ in den Einstellungen von GitHub, nicht als Workflow im Repository. `gh api repos/DonKonfetti/Mittagsband/code-scanning/default-setup` zeigt die Einstellungen:

- **Query Suite `extended`:** sucht gründlicher als `default`, dafür mit mehr Fehlalarmen.
- **Threat Model `remote`:** Nur Daten aus dem Netz gelten als nicht vertrauenswürdig. `remote_and_local` wertet auch Dateien, Argumente und Umgebungsvariablen so. Am 01.01.2027 brachte es 86 weitere Befunde, aber keinen Fehler: Ihre Quellen waren Testordner und Testdateien, Argumente eigener Skripte und Umgebungsvariablen des Benutzers. Weitere Tests dieser Art könnten damit den Merge sperren. Nach der Rückkehr zu `remote` führt GitHub diese Befunde als „fixed“, obwohl sich am Code nichts geändert hat.

Mittagsband liest fast nur lokale Eingaben. CodeQL verfolgt sie mit `remote` nicht; Änderungen an Import, Sicherungen und MCP-Eingaben deshalb weiter von Hand darauf prüfen.

Das Ruleset „main schützen“ verlangt für den Merge Ergebnisse von CodeQL. Es sperrt, solange sie fehlen, die Analyse läuft oder ein Sicherheitsbefund ab „high“ offen ist. Dabei zählen [laut GitHub](https://docs.github.com/en/code-security/concepts/code-scanning/merge-protection) nur Befunde, deren Zeilen alle im Diff des Pull Requests liegen. Zwei Arten von Pull Requests brauchen einen eigenen Blick:

- **Dependabot:** Die Sperre gilt dort nicht, wenn wie hier das Default Setup analysiert. Vor dem Merge selbst nach Befunden sehen.
- **Forks:** Das Default Setup [analysiert sie nicht](https://docs.github.com/en/code-security/concepts/code-scanning/setup-types). Nach der Regel bliebe der Merge mangels Ergebnis gesperrt; erprobt ist das nicht. Die Änderung selbst prüfen. Ist der Merge gesperrt, sie über einen Branch in diesem Repository als eigenen Pull Request einreichen, sonst nach dem Merge den Lauf auf `main` ansehen.

Jeden Befund am Code beurteilen:

- **Echter Fehler:** Mit Regressionstest beheben. Steckt er schon in `main`, vorher entscheiden, ob er wie eine gemeldete [Sicherheitslücke](#sicherheitslücken) vertraulich zu behandeln ist. GitHub schließt den Befund nach dem nächsten Lauf von selbst.
- **Fehlalarm:** Auf GitHub als „False positive“ schließen, in Tests als „Used in tests“, und konkret begründen, warum an dieser Stelle nichts passieren kann. Tests nicht umschreiben, nur damit CodeQL schweigt.
- **Unklar:** Offen lassen und klären.

## Tests

```sh
cargo fmt --all -- --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --release --locked -p mittagsband-cli
python3 scripts/rust-notices.py --check
python3 -m unittest discover -s scripts -p 'test_*.py'
python3 scripts/check-cli.py --binary target/release/mittagsband
```

`-p mittagsband-cli` und `-p mittagsband-mcp` in getrennten Aufrufen bauen, sonst enthält auch die CLI die Schemas des Servers. Ohne WebKitGTK bei `test` und `clippy` `--exclude mittagsband-desktop` ergänzen. Die Python-Prüfer brauchen Python 3.10 oder neuer und keine weiteren Pakete. `check-cli.py` prüft die gebaute CLI mit Import, Backup, Datenbankinhalt und Berichten. Die Fenstertests beschreibt die [Entwicklerseite der Oberfläche](../crates/mittagsband-desktop/Entwicklung.md#prüfen).

Diese Tests verwenden temporäre Daten, rechnen auch mit dem eingebauten HiGHS und laden nichts herunter. Die [Pipeline](../.github/workflows/rust.yml) führt sie auf allen drei Zielplattformen aus. `check-cli.py` und die CLI-Abnahme laufen dort im Paketjob („Desktop“, unter macOS „macOS“) mit der CLI, die auch in die Pakete kommt.

### Unabhängige CLI-Abnahme

```sh
python3 scripts/acceptance.py --binary target/release/mittagsband \
  --work-dir /tmp/mittagsband-abnahme-neu --output /tmp/mittagsband-abnahme.json
```

Das Arbeitsverzeichnis darf noch nicht bestehen. Der Prüfer verteilt 300 und 500 erfundene Schüler in je zwei Perioden und rechnet Zulässigkeit, Scores, Historie, Zielwerte und Listen aus den Rohdaten nach. Er prüft auch abgebrochene und fehlgeschlagene Läufe, Backups und veraltete Ergebnisse sowie die neun Bewertungsfälle. Gleichwertige optimale Verteilungen gelten als richtig.

Grenzen: Bei den großen Fällen prüft er den Optimalitätsnachweis des Solvers auf Widersprüche, beweist das Optimum aber nicht selbst. Gemessene Laufzeiten sind Einzelwerte. Unter Windows braucht der Abbruchtest eine gemeinsame Konsole; fehlt sie, beendet er den Prozess und vermerkt das im Bericht.

### Testabdeckung

Der [Workflow](../.github/workflows/coverage.yml) „Testabdeckung“ misst nach Änderungen auf `main` und auf Wunsch von Hand, welchen Rust-Code die Unit- und Integrationstests ausführen. Folgen zwei Änderungen schnell aufeinander, bricht der neuere Lauf den älteren ab. Der Workflow läuft nicht bei Pull Requests, sperrt keinen Merge und lädt nichts zu anderen Diensten hoch. Eine Mindestquote gibt es nicht.

Die Zusammenfassung des Laufs zeigt Zeilen, Funktionen und Regionen gesamt und je Crate; `scripts/coverage_summary.py` rechnet sie aus dem Bericht zusammen. Was in einer Datei fehlt, zeigen die Berichte als HTML und LCOV. Sie liegen 30 Tage lang als Artefakt am Lauf, ohne die gebauten Programme.

Lokal unter Linux dieselbe Messung mit `cargo-llvm-cov` in der Version aus dem Workflow, entweder als [fertiges Programm](https://github.com/taiki-e/cargo-llvm-cov/releases) oder mit `cargo install cargo-llvm-cov --version 0.9.4 --locked`. Die `llvm-tools` stehen absichtlich nicht in `rust-toolchain.toml`, denn nur die Messung braucht sie:

```sh
rustup component add llvm-tools
cargo llvm-cov clean --workspace   # sonst zählen frühere Läufe mit
cargo llvm-cov --workspace --locked --no-fail-fast --no-report --continuous-mode
mkdir -p target/coverage
cargo llvm-cov report --html --output-dir target/coverage   # target/coverage/html/index.html
cargo llvm-cov report --lcov --output-path target/coverage/lcov.info
cargo llvm-cov report --json --summary-only --output-path target/coverage/summary.json
python3 scripts/coverage_summary.py target/coverage/summary.json
```

Das baut alles noch einmal mit Messpunkten nach `target/llvm-cov-target` (rund 2 GB); `cargo llvm-cov clean` ohne `--workspace` räumt es ganz weg.

Programme, die ein Test startet, zählen mit, auch der MCP-Server als eigener Prozess und die CLI als Kopie in einem anderen Ordner. Manche Tests beenden den Server hart. Normalerweise gingen seine Daten dabei verloren; mit `--continuous-mode` schreibt er sie laufend. Die Meldung „LLVM Profile Error“ bei „Running unittests src/main.rs“ des MCP-Servers ist dabei harmlos: Dieses Testprogramm enthält keine Tests und nichts zu messen.

Grenzen:

- **Nur Linux:** Code für Windows und macOS fehlt im Bericht ganz. Die Werte sagen nichts darüber, ob er getestet ist.
- **Nur `cargo test`:** Die Fenstertests, `check-cli.py`, die CLI-Abnahme und die mit `ignored` gekennzeichneten Tests laufen nicht mit. Die Befehle der Oberfläche und Teile der CLI wirken dadurch schlechter getestet, als sie sind.
- **Nur Rust:** JavaScript, Python und das C++ von HiGHS sind nicht erfasst. Zweige und Doctests bräuchten eine Nightly-Toolchain.
- **Testcode:** Eigene Testdateien zählen nicht mit, Testmodule innerhalb einer Quelldatei schon. Sie verschieben die Werte leicht.
- **Ausgeführt heißt nicht geprüft:** Eine hohe Abdeckung belegt nicht, dass ein Test das Ergebnis kontrolliert. Zwischen zwei Läufen schwanken die Werte um einzelne Zeilen, weil manche Tests vom Zeitverlauf abhängen.

## Dauer einer Verteilung

Zeit für `allocate` in der zweiten Periode, einschließlich Laden, Prüfen und Speichern. Alle Ergebnisse waren nachweislich optimal.

| Schüler | Entwicklungsrechner (Ryzen 7 7700X, Linux) | [Pipeline](https://github.com/DonKonfetti/Mittagsband/actions/runs/52185322893): Linux / macOS / Windows |
| --- | --- | --- |
| 100 | 0,3 s | – |
| 300 | 0,8 s | 1,2 / 1,4 / 1,9 s |
| 500 | 1,5 s | 2,3 / 2,9 / 3,7 s |
| 1.000 | 3,9 s | – |
| 2.000 | 11,3 s | – |

Stand 28.12.2026. Auf dem Entwicklungsrechner sind es Mittelwerte aus zwei bis drei Läufen, in der Pipeline Einzelwerte. Gerechnet wurde mit den erfundenen Daten aus `fixture` in `scripts/acceptance.py`: drei Kurstage mit je 41 bis 43 Angeboten, höchstens drei Wünsche je Tag und eine frühere Periode als Historie. Über 500 Schülern wuchsen die Plätze im selben Verhältnis mit, sonst reichten sie nicht für alle.

Die Zahlen zeigen nur die Größenordnung. Knappe Plätze und viele Bedingungen können die Berechnung verlängern. Was nach Ablauf der Zeit gilt, steht unter [Zeitbudget](Mittagsband-Planung.md#zeitbudget).

Eine feste Obergrenze für die Schülerzahl gibt es nicht. Die Prüfung vor dem Verteilen bricht aber ab, wenn es in einer Periode mehr als eine Million zulässige Kombinationen aus Schüler und Angebot gibt. Bei 120 Angeboten, die allen offenstehen, wären das gut 8.300 Schüler.

## Abhängigkeiten aktualisieren

Dependabot meldet bekannte Schwachstellen in den Rust-Paketen aus `Cargo.lock`, auch in indirekt verwendeten. Die [Konfiguration](../.github/dependabot.yml) und die Einstellungen von GitHub legen fest, wofür Pull Requests entstehen:

| Abhängigkeit | Pull Requests von Dependabot |
| --- | --- |
| Rust-Pakete | nur bei bekannten Schwachstellen, sofern es eine passende korrigierte Version gibt |
| GitHub Actions | wöchentlich, kleinere Updates gesammelt |

Für Actions, die auf eine Commit-SHA festgelegt sind, gibt es [keine Meldungen](https://docs.github.com/en/code-security/reference/supply-chain-security/dependency-graph-supported-package-ecosystems). Umso wichtiger sind die wöchentlichen Updates. Neue Actions ebenso auf die SHA festlegen und die Version als Kommentar dahinter schreiben, etwa `# v7.0.1`; Dependabot aktualisiert beides. Es liest `.github/workflows`, aber nicht `.github/actions`. Externe Actions deshalb nur in den Workflows verwenden.

**Pull Requests von Dependabot** nie automatisch freigeben oder mergen. Vorher:

1. Die Änderungen der neuen Version ansehen, bei Actions auch, ob die SHA zur genannten Version gehört.
2. Bei Rust-Paketen den Branch auschecken, die [Lizenzhinweise](#lizenzhinweise-pflegen) erneuern und mit in den Branch pushen. Ohne das scheitert die Pipeline meist an der Lizenzprüfung. Die Prüfung nicht abschwächen. Nach einem fremden Commit [aktualisiert Dependabot den Branch nicht mehr von selbst](https://docs.github.com/en/code-security/how-tos/secure-your-supply-chain/manage-your-dependency-security/manage-dependabot-prs); `@dependabot recreate` verwirft den Commit.
3. Nach Befunden von [CodeQL](#codeanalyse-mit-codeql) sehen, denn sie sperren diese Pull Requests nicht.
4. Titel und Beschreibung an die [Regeln für Commit-Meldungen](../AGENTS.md#commit-meldungen) anpassen. Dependabot setzt nur den Typ davor und schreibt englisch.

**Von Hand** bleiben:

- gewöhnliche Updates der Rust-Pakete, gesammelt und etwa monatlich: `cargo update`, danach die Lizenzhinweise erneuern und alle [Tests](#tests) ausführen. HiGHS, SQLite, Tauri und `rmcp` nur bewusst anheben, denn an ihnen hängen Kompatibilität und Lizenztexte. Danach auch prüfen, ob [HiGHS nur einmal kompiliert](#highs-nur-einmal-kompilieren) wird. Meldet `scripts/sbom.py` einen geänderten Bestandteil, siehe [Stückliste](#stückliste-sbom).
- die Rust-Version in `rust-toolchain.toml`, Ubuntu 22.04 als Grundlage der Pakete sowie die Tauri-CLI und `cargo-llvm-cov`, deren Downloads die Workflows mit einer SHA256-Summe prüfen.

**Dependency Review:** Der [Workflow](../.github/workflows/dependency-review.yml) vergleicht bei jedem Pull Request die Abhängigkeiten mit denen des Zielbranches, auch erneut, wenn der Zielbranch wechselt. Er scheitert, wenn eine neue oder geänderte Version eine bekannte Schwachstelle ab „high“ hat, auch bei Build- und Testabhängigkeiten. Ältere Schwachstellen im Zielbranch beanstandet er nicht. Dependabot überwacht dagegen den Stand von `main` laufend, auch auf Schwachstellen, die erst nach dem Merge bekannt werden. Der Bericht von Dependency Review kann Pakete ohne erkannte Lizenz aufzählen; gesperrt wird deswegen nicht. Für Lizenzen bleibt `scripts/rust-notices.py --check` maßgeblich. Bei Pull Requests externer Beitragender aus Forks startet er wie die übrige Pipeline erst, wenn jemand mit Schreibrecht [den Lauf freigibt](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/approve-runs-from-forks). Erprobt ist das nicht.

Schlägt Dependency Review an, eine korrigierte Version verwenden oder auf die Abhängigkeit verzichten. Gibt es keine korrigierte Version und betrifft die Schwachstelle Mittagsband nachweislich nicht, lässt sich die einzelne Meldung mit `allow-ghsas` im Workflow ausnehmen, mit Begründung als Kommentar. Die Schwelle nicht senken.

## Lizenzhinweise pflegen

Nach Änderungen an Abhängigkeiten `cargo fetch --locked` und `python3 scripts/rust-notices.py` ausführen, mit `python3 scripts/rust-notices.py --check` prüfen und das Ergebnis mit committen. Das gilt auch für Pull Requests von [Dependabot](#abhängigkeiten-aktualisieren). Enthält ein Crate seine Lizenzdatei nicht oder bringt es fremden Code mit, liegen die Texte unter `licenses/sources/`. Ein Wechsel der Rust-Version braucht dort ein neues Verzeichnis `rust-std-<Version>`; die [Anleitung](../licenses/sources/rust-std-1.98.0/SOURCE.txt) liegt beim bisherigen.
