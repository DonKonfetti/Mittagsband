//! Lokales Betriebsprotokoll: begrenzte Dateien im Datenverzeichnis und Fehlerursachen ohne
//! personenbezogene Daten.
use crate::{application, context, store};
use anyhow::Result;
use std::{
    fmt::Debug,
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError},
    },
    thread,
    time::{Duration, Instant},
};

mod entries;
pub use entries::{allow, failure, finished, flush, start};

/// Größe einer Datei und Anzahl der Dateien einschließlich der aktuellen.
const FILE_LIMIT: u64 = 1 << 20;
const FILES: usize = 5;
const LOCK: &str = "mittagsband.lock";
const LINE_LIMIT: usize = 8 << 10;
/// Zeilen, die noch nicht gespeichert werden konnten.
const PENDING_LIMIT: usize = 64 << 10;
/// Zeilen auf dem Weg zum Schreibthread. Ist er so weit im Rückstand, entfallen weitere.
const QUEUE: usize = 256;
const RETRY: Duration = Duration::from_secs(1);

/// Schreibt ganze Zeilen nach `logs/mittagsband.log`. Mehrere Programme dürfen gleichzeitig
/// schreiben. Aufrufer warten nie auf die Datei und erfahren nichts von Fehlern: Das Protokoll
/// darf keinen Vorgang stören.
pub struct Journal {
    sender: SyncSender<Message>,
    allowed: Arc<AtomicBool>,
}

enum Message {
    Line(Vec<u8>),
    /// Bestätigung und Zeitpunkt, ab dem niemand mehr darauf wartet.
    Flush(SyncSender<()>, Instant),
}

impl Journal {
    pub fn new(data: impl Into<PathBuf>, database: impl Into<PathBuf>) -> Self {
        let (sender, receiver) = mpsc::sync_channel(QUEUE);
        let allowed = Arc::new(AtomicBool::new(false));
        let files = Files::new(data.into(), database.into(), allowed.clone());
        // Ohne Thread fehlt der Empfänger; dann entfallen alle Zeilen.
        let _ = thread::Builder::new()
            .name("protokoll".into())
            .spawn(move || files.run(&receiver));
        Self { sender, allowed }
    }

    /// Der Benutzer hat zugestimmt, dass im Datenverzeichnis eine Planung entsteht.
    pub fn allow(&self) {
        self.allowed.store(true, Ordering::Relaxed);
    }

    /// Wartet höchstens so lange, bis alle bisherigen Zeilen geschrieben sind.
    pub fn flush(&self, patience: Duration) {
        let end = Instant::now() + patience;
        let (done, written) = mpsc::sync_channel(1);
        let mut message = Message::Flush(done, end);
        while let Err(TrySendError::Full(back)) = self.sender.try_send(message) {
            if Instant::now() >= end {
                return;
            }
            thread::sleep(Duration::from_millis(5));
            message = back;
        }
        let _ = written.recv_timeout(end.saturating_duration_since(Instant::now()));
    }
}

impl Write for &Journal {
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        let kept = line[..line.len().min(LINE_LIMIT)].to_vec();
        let _ = self.sender.try_send(Message::Line(kept));
        Ok(line.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Gehört dem Schreibthread.
struct Files {
    data: PathBuf,
    database: PathBuf,
    allowed: Arc<AtomicBool>,
    pending: Vec<u8>,
    /// Rechte vorgefundener Dateien sind geprüft.
    secured: bool,
    limit: u64,
}

impl Files {
    fn new(data: PathBuf, database: PathBuf, allowed: Arc<AtomicBool>) -> Self {
        Self {
            data,
            database,
            allowed,
            pending: Vec::new(),
            secured: false,
            limit: FILE_LIMIT,
        }
    }

    fn run(mut self, receiver: &Receiver<Message>) {
        loop {
            let next = if self.pending.is_empty() {
                receiver.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                receiver.recv_timeout(RETRY)
            };
            match next {
                Ok(Message::Line(line)) => self.append(&line),
                Ok(Message::Flush(done, end)) => {
                    self.save();
                    // Etwa solange ein anderes Programm die Sperre hält.
                    while !self.pending.is_empty() && self.ready() && Instant::now() < end {
                        thread::sleep(Duration::from_millis(5));
                        self.save();
                    }
                    let _ = done.try_send(());
                }
                Err(RecvTimeoutError::Timeout) => self.save(),
                Err(RecvTimeoutError::Disconnected) => return self.save(),
            }
        }
    }

    fn directory(&self) -> PathBuf {
        self.data.join("logs")
    }

    /// Vor der Zustimmung des Benutzers darf im Datenverzeichnis nichts entstehen.
    fn ready(&self) -> bool {
        self.planned() || self.allowed.load(Ordering::Relaxed) && self.data.is_dir()
    }

    /// Nach dem Einspielen einer Sicherung kann die Planung in einer Datei daneben liegen.
    fn planned(&self) -> bool {
        self.database.is_file()
            || application::Service::new(&self.data, Some(self.database.clone()))
                .active_path()
                .is_ok_and(|path| path.is_file())
    }

    fn append(&mut self, line: &[u8]) {
        let text = String::from_utf8_lossy(line);
        let line = format!("{} {}\n", std::process::id(), text.trim_end());
        if self.pending.len() + line.len() <= PENDING_LIMIT {
            self.pending.extend_from_slice(line.as_bytes());
        }
        self.save();
    }

    /// Bei Fehlern bleiben die Zeilen für den nächsten Versuch erhalten.
    fn save(&mut self) {
        if !self.pending.is_empty() && self.ready() && self.store().is_ok() {
            self.pending.clear();
        }
    }

    fn store(&mut self) -> Result<()> {
        let directory = self.directory();
        store::private_directory(&directory)?;
        // Die Sperre endet mit dem Schließen der Datei, auch nach einem Absturz.
        let _lock = lock(&directory.join(LOCK))?;
        let current = file(&directory, 0);
        if !self.secured {
            for known in (0..FILES).map(|n| file(&directory, n)) {
                if known.exists() {
                    private_file(&known)?;
                }
            }
            self.secured = true;
        }
        let size = fs::metadata(&current).map_or(0, |known| known.len());
        if size > 0 && size + self.pending.len() as u64 > self.limit {
            for number in (1..FILES).rev() {
                match fs::rename(file(&directory, number - 1), file(&directory, number)) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => {
                        return Err(error.into());
                    }
                    _ => {}
                }
            }
        }
        private_file(&current)?;
        add(&current, &self.pending)
    }
}

/// Nur mit gehaltener Sperre. Nach einem Fehler steht in der Datei wieder der vorherige Stand.
fn add(path: &Path, lines: &[u8]) -> Result<()> {
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    let found = file.seek(SeekFrom::End(0))?;
    // Ein Absturz mitten im Schreiben kann eine halbe Zeile hinterlassen, auch ein halbes Zeichen.
    let mut end = Vec::new();
    file.seek(SeekFrom::Start(found.saturating_sub(4)))?;
    file.read_to_end(&mut end)?;
    let size = found - half_character(&end) as u64;
    if size < found {
        file.set_len(size)?;
    }
    file.seek(SeekFrom::Start(size))?;
    let separator: &[u8] = if size == 0 || end.ends_with(b"\n") {
        b""
    } else {
        b"\n"
    };
    let written = file
        .write_all(separator)
        .and_then(|()| file.write_all(lines));
    if written.is_err() {
        file.set_len(size)?;
    }
    Ok(written?)
}

/// Länge eines unvollständigen UTF-8-Zeichens am Ende.
fn half_character(end: &[u8]) -> usize {
    let start = end.iter().rposition(|byte| byte & 0xC0 != 0x80);
    let last = &end[start.unwrap_or(0)..];
    match std::str::from_utf8(last) {
        Err(_) => last.len(),
        Ok(_) => 0,
    }
}

fn file(directory: &Path, number: usize) -> PathBuf {
    directory.join(file_name(number))
}

fn file_name(number: usize) -> String {
    match number {
        0 => "mittagsband.log".into(),
        _ => format!("mittagsband.{number}.log"),
    }
}

/// Ob ein Dateiname zum Protokoll gehört. Dort dürfen keine Exporte mit Schülerdaten landen.
pub(crate) fn is_own_name(name: &str) -> bool {
    name.eq_ignore_ascii_case(LOCK) || (0..FILES).any(|n| name.eq_ignore_ascii_case(&file_name(n)))
}

/// Auch eine schreibgeschützte Datei gehört wieder allein dem Benutzer.
fn private_file(path: &Path) -> Result<()> {
    if let Ok(known) = fs::metadata(path)
        && known.permissions().readonly()
    {
        #[cfg(unix)]
        let permissions = std::os::unix::fs::PermissionsExt::from_mode(0o600);
        // Die Warnung gilt nur für Unix. Unter Windows entfällt hier bloß der Schreibschutz.
        #[cfg(not(unix))]
        #[allow(clippy::permissions_set_readonly_false)]
        let permissions = {
            let mut permissions = known.permissions();
            permissions.set_readonly(false);
            permissions
        };
        fs::set_permissions(path, permissions)?;
    }
    store::private_file(path)
}

/// Wartet nur kurz; die Zeilen bleiben sonst bis zum nächsten Versuch im Speicher.
fn lock(path: &Path) -> Result<File> {
    private_file(path)?;
    // Nur anhängender Zugriff genügt Windows zum Sperren nicht.
    let file = OpenOptions::new().read(true).write(true).open(path)?;
    for _ in 0..20 {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(5)),
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
    }
    anyhow::bail!("Protokoll ist gesperrt")
}

/// Technische Ursachen eines Fehlers. Meldungen können Namen, Pfade oder Eingaben enthalten.
/// Deshalb erscheinen nur Kennzahlen bekannter Fehlerarten und Texte, die schon beim Übersetzen
/// des Programms feststanden.
pub fn causes(error: &anyhow::Error) -> String {
    let mut causes = Vec::new();
    // anyhow führt feste Texte als `&'static str`, zusammengesetzte dagegen als `String`. Der Typ
    // allein garantiert das nicht: Laufzeittexte dürfen deshalb nie mit `leak` dazu werden.
    if let Some(text) = error.downcast_ref::<&'static str>() {
        causes.push(format!("„{text}“"));
    }
    causes.extend(error.chain().filter_map(cause));
    if causes.is_empty() {
        return "nicht näher bekannt".into();
    }
    causes.join(" < ")
}

fn cause(error: &(dyn std::error::Error + 'static)) -> Option<String> {
    if let Some(e) = error.downcast_ref::<rusqlite::Error>() {
        return Some(match e.sqlite_error() {
            Some(e) => format!("SQLite {:?} {}", e.code, e.extended_code),
            None => format!("SQLite {}", variant(e)),
        });
    }
    if let Some(e) = error.downcast_ref::<io::Error>() {
        let number = e.raw_os_error().map(|n| format!(" {n}"));
        return Some(format!("E/A {:?}{}", e.kind(), number.unwrap_or_default()));
    }
    if let Some(e) = error.downcast_ref::<serde_json::Error>() {
        let (line, column) = (e.line(), e.column());
        return Some(format!("JSON {:?} {line}:{column}", e.classify()));
    }
    if let Some(e) = error.downcast_ref::<std::str::Utf8Error>() {
        return Some(format!("UTF-8 ab Byte {}", e.valid_up_to()));
    }
    if let Some(e) = error.downcast_ref::<application::Error>() {
        return Some(format!("Kern {}", e.code));
    }
    if let Some(e) = error.downcast_ref::<application::OperationErrors>() {
        // Ohne das Feld: Bei unbekannten Feldern stammt sein Name aus der Eingabe.
        let first = e.first();
        let (index, code, count) = (first.operation_index, &first.error.code, e.iter().count());
        return Some(format!("Operation {index} {code}, insgesamt {count}"));
    }
    if let Some(e) = error.downcast_ref::<store::ChangeError>() {
        return Some(format!("Speicher {}", e.code));
    }
    if let Some(e) = error.downcast_ref::<store::SchemaError>() {
        let version = e.version.map(|v| v.to_string());
        let cause = e.cause.as_ref().and_then(|e| cause(e));
        let cause = cause.map(|c| format!(" < {c}"));
        return Some(format!(
            "Schema {}{}",
            version.as_deref().unwrap_or("unbekannt"),
            cause.unwrap_or_default()
        ));
    }
    let known = [
        (error.is::<context::Cancelled>(), "Abbruch"),
        (error.is::<context::DeadlineExceeded>(), "Zeitbudget"),
    ];
    known.iter().find(|k| k.0).map(|k| k.1.into())
}

/// Nur der Name der Variante; ihre Felder können Daten enthalten.
fn variant(error: &impl Debug) -> String {
    let text = format!("{error:?}");
    text.chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;

    /// Ordner mit vorhandener Planung.
    fn planned() -> (tempfile::TempDir, Files) {
        let directory = tempfile::tempdir().unwrap();
        fs::write(directory.path().join("daten.sqlite"), "").unwrap();
        let files = files(directory.path());
        (directory, files)
    }
    fn files(directory: &Path) -> Files {
        let database = directory.join("daten.sqlite");
        Files::new(directory.into(), database, Arc::default())
    }
    fn read(files: &Files, number: usize) -> String {
        fs::read_to_string(file(&files.directory(), number)).unwrap()
    }

    #[test]
    fn nothing_is_created_before_consent_but_early_lines_are_kept() {
        let directory = tempfile::tempdir().unwrap();
        // Eine vorhandene Konfiguration ist noch keine Zustimmung.
        crate::config::init(directory.path()).unwrap();
        let mut files = files(directory.path());
        files.append(b"fr\xc3\xbch\n");
        for _ in 0..100 {
            files.append(&[b'x'; 2000]);
        }
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
        assert!(files.pending.len() <= PENDING_LIMIT);
        files.allowed.store(true, Ordering::Relaxed);
        files.append(b"danach");
        assert!(read(&files, 0).starts_with(&format!("{} früh\n", std::process::id())));
        assert!(files.pending.is_empty());

        fs::remove_dir_all(directory.path()).unwrap();
        files.append(b"nach dem Aufr\xc3\xa4umen");
        assert!(!directory.path().exists());
    }

    #[test]
    fn a_plan_restored_beside_the_missing_first_file_counts() {
        let directory = tempfile::tempdir().unwrap();
        let mut files = files(directory.path());
        fs::write(
            directory.path().join("daten-wiederhergestellt-1.sqlite"),
            "",
        )
        .unwrap();
        files.append(b"neu");
        assert!(read(&files, 0).ends_with(" neu\n"));
    }

    #[test]
    fn a_folder_in_place_of_the_plan_is_no_consent() {
        for name in ["daten.sqlite", "daten-wiederhergestellt-1.sqlite"] {
            let directory = tempfile::tempdir().unwrap();
            fs::create_dir(directory.path().join(name)).unwrap();
            files(directory.path()).append(b"neu");
            assert!(!directory.path().join("logs").exists(), "{name}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn new_and_existing_files_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let (_directory, mut files) = planned();
        let logs = files.directory();
        fs::create_dir(&logs).unwrap();
        let old = [
            (file(&logs, 0), 0o644),
            (file(&logs, 3), 0o444),
            (logs.join(LOCK), 0o444),
        ];
        for (path, mode) in old {
            fs::write(&path, "alt\n").unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }
        files.limit = 1;
        files.append(b"neu");
        for number in [0, 1, 4] {
            let mode = fs::metadata(file(&logs, number)).unwrap().permissions();
            assert_eq!(mode.mode() & 0o777, 0o600, "{number}");
        }
    }

    #[test]
    fn size_is_limited_and_the_newest_lines_remain() {
        let (_directory, mut files) = planned();
        files.limit = 200;
        for number in 0..100 {
            files.append(format!("Zeile {number}\n").as_bytes());
        }
        assert!(read(&files, 0).ends_with("Zeile 99\n"));
        for number in 0..FILES {
            assert!(read(&files, number).len() <= 200);
        }
        assert!(!file(&files.directory(), FILES).exists());
    }

    #[test]
    fn half_a_line_does_not_damage_the_next() {
        let (_directory, mut files) = planned();
        fs::create_dir(files.directory()).unwrap();
        fs::write(file(&files.directory(), 0), "ganz\nhal").unwrap();
        files.append(b"neu");
        let expected = format!("ganz\nhal\n{} neu\n", std::process::id());
        assert_eq!(read(&files, 0), expected);

        // Nur das halbe Zeichen entfällt, ein ganzes am Ende bleibt.
        for (left, kept) in [
            (&b"ganz\nh\xc3"[..], "ganz\nh\n"),
            (b"h\xe2\x80", "h\n"),
            (b"\xf0\x9f\x98", ""),
            ("hö".as_bytes(), "hö\n"),
        ] {
            fs::write(file(&files.directory(), 0), left).unwrap();
            files.append(b"neu");
            let expected = format!("{kept}{} neu\n", std::process::id());
            assert_eq!(read(&files, 0), expected);
        }
    }

    #[test]
    fn flush_waits_for_another_program_within_its_patience() {
        let (directory, files) = planned();
        fs::create_dir(files.directory()).unwrap();
        let held = lock(&files.directory().join(LOCK)).unwrap();
        let journal = Journal::new(directory.path(), &files.database);
        (&journal).write_all(b"zuletzt").unwrap();
        let other = thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        journal.flush(Duration::from_secs(30));
        assert!(read(&files, 0).ends_with(" zuletzt\n"));
        other.join().unwrap();
    }

    #[test]
    fn parallel_programs_keep_every_line_while_rotating() {
        const FOLDER: &str = "MITTAGSBAND_TEST_JOURNAL";
        const LINES: usize = 50;
        if let Some(folder) = std::env::var_os(FOLDER) {
            let mut files = files(Path::new(&folder));
            files.limit = 2000;
            for number in 0..LINES {
                files.append(format!("Zeile {number}.").as_bytes());
            }
            while !files.pending.is_empty() {
                files.save();
            }
            return;
        }
        let (directory, files) = planned();
        let name = "journal::tests::parallel_programs_keep_every_line_while_rotating";
        let programs: Vec<_> = (0..4)
            .map(|_| {
                std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", name])
                    .env(FOLDER, directory.path())
                    .stdout(std::process::Stdio::null())
                    .spawn()
                    .unwrap()
            })
            .collect();
        for mut program in programs {
            assert!(program.wait().unwrap().success());
        }
        let text: String = (0..FILES)
            .filter_map(|n| fs::read_to_string(file(&files.directory(), n)).ok())
            .collect();
        assert!(file(&files.directory(), 1).exists());
        assert_eq!(text.lines().count(), 4 * LINES);
        assert!(
            text.lines()
                .all(|l| l.ends_with('.') && l.matches("Zeile").count() == 1)
        );
    }

    #[test]
    fn callers_never_wait_for_a_locked_or_broken_log() {
        let (directory, files) = planned();
        let logs = files.directory();
        fs::write(&logs, "kein Ordner").unwrap();
        let journal = Journal::new(directory.path(), &files.database);
        (&journal).write_all(b"eins").unwrap();
        journal.flush(Duration::from_millis(50));
        // Ohne Planung schreibt der Thread nichts. Nach seiner Antwort ist auch der letzte Versuch
        // vorbei; sonst legte er den Ordner womöglich gleichzeitig an.
        let away = directory.path().join("weg.sqlite");
        fs::rename(&files.database, &away).unwrap();
        let (done, idle) = mpsc::sync_channel(1);
        let message = Message::Flush(done, Instant::now());
        journal.sender.send(message).unwrap();
        idle.recv().unwrap();
        fs::remove_file(&logs).unwrap();
        fs::create_dir(&logs).unwrap();

        let held = lock(&logs.join(LOCK)).unwrap();
        fs::rename(&away, &files.database).unwrap();
        let started = Instant::now();
        for _ in 0..QUEUE * 2 {
            (&journal).write_all(b"zwei").unwrap();
        }
        assert!(started.elapsed() < Duration::from_millis(90));
        journal.flush(Duration::from_millis(50));
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(!file(&logs, 0).exists());
        drop(held);
        // Auch ohne weiteren Eintrag folgt ein neuer Versuch.
        let end = Instant::now() + Duration::from_secs(60);
        while !file(&logs, 0).exists() && Instant::now() < end {
            thread::sleep(Duration::from_millis(20));
        }
        journal.flush(Duration::from_secs(5));
        let text = read(&files, 0);
        assert!(text.contains(" eins\n") && text.contains(" zwei\n"));
    }

    #[test]
    fn causes_name_technical_details_but_no_data() {
        let name = "Zyxine Geheim";
        let io = io::Error::from_raw_os_error(2);
        let error = anyhow::Error::from(io).context(format!("Datei von {name} lesen"));
        assert_eq!(causes(&error), "E/A NotFound 2");
        let fixed = error.context("Sicherung lesen");
        assert_eq!(causes(&fixed), "„Sicherung lesen“ < E/A NotFound 2");

        let operations = crate::json_value!([
            {"op": "delete_period", "period_id": "p1"},
            {"op": "delete_period", "period_id": 1, name: name},
            {"op": name},
        ]);
        let error = application::decode_operations(&operations).unwrap_err();
        assert!(error.to_string().contains(name));
        assert_eq!(causes(&error), "Operation 1 invalid, insgesamt 2");

        let json = serde_json::from_str::<i64>(&format!("\"{name}\"")).unwrap_err();
        assert!(json.to_string().contains(name));
        assert_eq!(causes(&json.into()), "JSON Data 1:15");

        let connection = rusqlite::Connection::open_in_memory().unwrap();
        let column = connection
            .query_row("SELECT ?1 AS \"Zyxine Geheim\"", [name], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap_err();
        assert!(column.to_string().contains(name));
        assert_eq!(causes(&column.into()), "SQLite InvalidColumnType");
        let table = connection.execute("DELETE FROM geheim", []).unwrap_err();
        assert_eq!(causes(&table.into()), "SQLite Unknown 1");

        let bytes = [name.as_bytes(), b"\xff"].concat();
        let text = std::str::from_utf8(&bytes).unwrap_err();
        assert_eq!(causes(&text.into()), "UTF-8 ab Byte 13");

        let known = application::Error::new("not_found", name);
        assert_eq!(causes(&known.into()), "Kern not_found");
        assert_eq!(causes(&anyhow!("Schüler {name}")), "nicht näher bekannt");
        assert_eq!(causes(&io::Error::other(name).into()), "E/A Other");
    }
}
