//! Full backups: verified reading, safe replacement and recovery of unreadable databases.
use super::{LAST, Service, generations, parent, restored};
use crate::{
    application::{Error, acquire_creation_lock, describe},
    context::Context,
    store::{self, SchemaError, Snapshot, Store, decode_backup, encode_backup, is_damage},
};
use anyhow::{Context as _, Result, ensure};
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};
use tempfile::{NamedTempFile, TempPath};

const SIDECARS: [&str; 3] = ["-journal", "-wal", "-shm"];
/// Name of a new database inside its temporary directory, see [`Service::staging`].
const STAGED: &str = "database.sqlite";

/// The stored state, as shown before restoring a backup.
#[derive(Clone, Debug, PartialEq)]
pub enum Current {
    Readable(Box<Snapshot>),
    /// The contents of this file are damaged.
    Unreadable(PathBuf),
    Missing,
}

/// Read and fully validate a backup without touching the current data.
pub fn read_backup(ctx: &Context, path: &Path) -> Result<Snapshot> {
    let file = File::open(path).map_err(|cause| unreadable(cause.into()))?;
    decode_backup(ctx, file).map_err(|cause| {
        let code = describe(&cause).code;
        if ["canceled", "time_limit", "backup_too_large"].contains(&code.as_str()) {
            cause
        } else if cause.is::<std::io::Error>() {
            unreadable(cause)
        } else {
            cause.context(Error::new(
                "backup_invalid",
                "Diese Datei ist keine vollständige Sicherung von Mittagsband oder sie ist beschädigt.",
            ))
        }
    })
}

fn unreadable(cause: anyhow::Error) -> anyhow::Error {
    cause.context(Error::new(
        "backup_unreadable",
        "Die Datei lässt sich nicht lesen. Prüfen Sie, ob der Datenträger noch angeschlossen ist.",
    ))
}

impl Service {
    /// Look at the stored state itself, not at what a caller loaded earlier. Databases that are
    /// locked, inaccessible or of a newer version are an error: a backup must not hide them.
    pub fn inspect(&self, ctx: &Context) -> Result<Current> {
        let look = || {
            if !self.has_database()? {
                return Ok(Current::Missing);
            }
            match self.snapshot(ctx) {
                Ok(snapshot) => Ok(Current::Readable(Box::new(snapshot))),
                Err(cause) if is_damaged(&cause) => Ok(Current::Unreadable(self.active_path()?)),
                Err(cause) => Err(cause),
            }
        };
        look().map_err(explain)
    }

    /// Replace all current data; `expected` protects against concurrent changes. Returns the
    /// stored state. An error means that nothing was saved, except for the code `unclear`.
    pub fn restore(
        &self,
        ctx: &Context,
        expected: &Snapshot,
        backup: &Snapshot,
    ) -> Result<Snapshot> {
        let _lock = self.lock_for_restore()?;
        let saved = self.restore_locked(ctx, expected, backup);
        self.outcome(saved, expected, backup)
    }

    pub(super) fn lock_for_restore(&self) -> Result<File> {
        self.base()?;
        crate::application::acquire_allocation_lock(&self.db_path)
    }

    /// Like [`Service::restore`] for a caller that holds the lock and settles the outcome.
    pub(super) fn restore_locked(
        &self,
        ctx: &Context,
        expected: &Snapshot,
        backup: &Snapshot,
    ) -> Result<Snapshot> {
        self.open(ctx)?.restore(ctx, expected, backup)
    }

    /// Continue with a backup if the database is missing or unreadable, provided that this is
    /// still as `seen`. The backup becomes a new file, which from then on is the active one, see
    /// [`Service::active_path`]. No existing file is changed, moved or removed, so neither a
    /// crash nor another program can cost any data.
    pub fn restore_beside(&self, ctx: &Context, seen: &Current, backup: &Snapshot) -> Result<()> {
        ctx.check()?;
        self.base()?;
        crate::config::init(&self.directory)?;
        let _lock = acquire_creation_lock(&self.db_path)?;
        if matches!(seen, Current::Readable(_)) || self.inspect(ctx)? != *seen {
            return Err(changed());
        }
        let target = self.free_path()?;
        let (parent, prefix) = self.staging()?;
        for leftover in self.leftovers()? {
            remove_staging(&leftover);
        }
        // Removes itself, also after an error.
        let staging = tempfile::Builder::new()
            .prefix(&prefix)
            .tempdir_in(parent)?;
        publish(ctx, backup, &staging.path().join(STAGED), &target)
    }

    /// Where the next database can appear without meeting remains of another one.
    fn free_path(&self) -> Result<PathBuf> {
        let base = self.base()?;
        let last = generations(&base)?.last().map(|(number, _)| *number);
        if last.is_none() && is_free(&base)? {
            return Ok(base);
        }
        for number in last.unwrap_or(0) + 1..=LAST {
            let path = restored(&base, number);
            if is_free(&path)? {
                return Ok(path);
            }
        }
        anyhow::bail!("Kein freier Name für die wiederhergestellte Planung")
    }

    /// Prefix of directories for databases that are not complete yet. They belong to whoever
    /// holds the lock.
    fn staging(&self) -> Result<(PathBuf, OsString)> {
        let base = self.base()?;
        let mut prefix = OsString::from(".");
        prefix.push(base.file_name().context("Datenbankname fehlt")?);
        prefix.push(".neu-");
        Ok((parent(&base).to_path_buf(), prefix))
    }

    /// An unfinished database contains personal data, so a crash must not leave it behind.
    pub(super) fn remove_leftovers(&self) {
        let Ok(found) = self.leftovers() else {
            return;
        };
        if !found.is_empty()
            && let Ok(_lock) = acquire_creation_lock(&self.db_path)
        {
            found.iter().for_each(|staging| remove_staging(staging));
        }
    }

    fn leftovers(&self) -> Result<Vec<PathBuf>> {
        let (parent, prefix) = self.staging()?;
        let mut found = vec![];
        for entry in fs::read_dir(parent)? {
            let entry = entry?;
            let name = entry.file_name();
            let ours = name
                .as_encoded_bytes()
                .starts_with(prefix.as_encoded_bytes());
            // Links would lead to files of someone else.
            if ours && entry.file_type()?.is_dir() {
                found.push(entry.path());
            }
        }
        Ok(found)
    }

    /// Write a private copy of `snapshot` next to the data; never overwrites an earlier one.
    pub fn keep_copy(&self, ctx: &Context, snapshot: &Snapshot, name: &str) -> Result<PathBuf> {
        let directory = self.directory.join(super::exchange::BACKUPS);
        store::private_directory(&directory)?;
        let mut file = NamedTempFile::with_prefix_in(".mittagsband-export-", &directory)?;
        store::private_file(file.path())?;
        encode_backup(ctx, &mut file, snapshot)?;
        verify(ctx, &mut file, snapshot)?;
        for number in 1.. {
            let target = directory.join(match number {
                1 => format!("{name}.json"),
                _ => format!("{name}-{number}.json"),
            });
            file = match file.persist_noclobber(&target) {
                Ok(_) => {
                    sync_directory(&directory)?;
                    return Ok(target);
                }
                Err(e) if e.error.kind() == ErrorKind::AlreadyExists => e.file,
                Err(e) => return Err(e.error.into()),
            };
        }
        unreachable!("one of the numbered names is free")
    }
}

fn publish(ctx: &Context, backup: &Snapshot, staged: &Path, target: &Path) -> Result<()> {
    {
        let store = Store::open(ctx, staged)?;
        store.restore(ctx, &store.export(ctx)?, backup)?;
        ensure!(
            store.export(ctx)?.same_records(backup),
            "Wiederhergestellte Datenbank weicht von der Sicherung ab"
        );
    }
    File::options().write(true).open(staged)?.sync_all()?;
    ctx.check()?;
    TempPath::try_from_path(staged)?
        .persist_noclobber(target)
        .map_err(|failed| match failed.error.kind() {
            ErrorKind::AlreadyExists => changed(),
            _ => failed.error.into(),
        })?;
    // The backup is the plan now. Should its name get lost in a power failure, the previous
    // state is still there, and SQLite makes the name permanent with its first change.
    let _ = sync_directory(parent(target));
    Ok(())
}

/// Removes only what a restore creates there.
fn remove_staging(staging: &Path) {
    let staged = staging.join(STAGED);
    let _ = fs::remove_file(&staged);
    for suffix in SIDECARS {
        let _ = fs::remove_file(with_suffix(&staged, suffix));
    }
    let _ = fs::remove_dir(staging);
}

fn changed() -> anyhow::Error {
    Error::new(
        "conflict",
        "Die Planung wurde inzwischen geändert. Bitte wählen Sie die Sicherung noch einmal.",
    )
    .into()
}

/// Whether the contents are at fault, rather than a lock, permissions or the disk.
pub(super) fn is_damaged(cause: &anyhow::Error) -> bool {
    let code = describe(cause).code;
    // Our own messages, such as a missing or locked database, say nothing about the contents.
    !cause.is::<Error>()
        && !["canceled", "time_limit"].contains(&code.as_str())
        && !is_newer(cause)
        && !cause.chain().any(|e| e.is::<std::io::Error>())
        && cause
            .chain()
            .filter_map(|e| e.downcast_ref::<rusqlite::Error>())
            .all(is_damage)
}

fn is_newer(cause: &anyhow::Error) -> bool {
    cause
        .downcast_ref::<SchemaError>()
        .is_some_and(SchemaError::is_newer)
}

/// Why an undamaged database does not open.
pub(super) fn explain(cause: anyhow::Error) -> anyhow::Error {
    use rusqlite::ErrorCode::{DatabaseBusy, DatabaseLocked};
    let locked =
        |e: &rusqlite::Error| matches!(e.sqlite_error_code(), Some(DatabaseBusy | DatabaseLocked));
    let (code, message) = if is_newer(&cause) {
        (
            "database_newer",
            "Die Planung stammt aus einer neueren Version von Mittagsband. Bitte öffnen Sie sie mit der neueren Version.",
        )
    } else if describe(&cause).code != "internal" {
        return cause;
    } else if cause.chain().filter_map(|e| e.downcast_ref()).any(locked) {
        (
            "database_in_use",
            "Ein anderes Programm verwendet die Planung gerade. Bitte schließen Sie es und versuchen Sie es noch einmal.",
        )
    } else {
        (
            "database_unreadable",
            "Mittagsband kann gerade nicht auf die Planung zugreifen. Prüfen Sie, ob das Laufwerk verbunden ist und ob Sie den Ordner öffnen dürfen.",
        )
    };
    cause.context(Error::new(code, message))
}

/// Why a plan cannot be read, for programs that offer no rescue themselves.
pub(super) fn explain_reading(cause: anyhow::Error) -> anyhow::Error {
    if is_damaged(&cause) {
        cause.context(Error::new(
            "database_damaged",
            "Die Planungsdatei ist beschädigt oder stammt aus einem anderen Stand von Mittagsband. Stattdessen lässt sich eine Sicherung einspielen; die beschädigte Datei bleibt dabei erhalten.",
        ))
    } else {
        explain(cause)
    }
}

/// Make sure the written file holds exactly `expected` before it gets its final name.
pub(super) fn verify(ctx: &Context, file: &mut NamedTempFile, expected: &Snapshot) -> Result<()> {
    file.flush()?;
    file.as_file().sync_all()?;
    ensure!(
        read_backup(ctx, file.path())? == *expected,
        "Zurückgelesene Sicherung weicht vom gespeicherten Stand ab"
    );
    Ok(())
}

/// Give a finished export its name without replacing anything.
pub(super) fn persist_new(file: NamedTempFile, target: &Path) -> Result<()> {
    let Err(failed) = file.persist_noclobber(target) else {
        return Ok(());
    };
    if failed.error.kind() == ErrorKind::AlreadyExists {
        return Err(exists());
    }
    // Some drives cannot rename without replacing, but all can refuse existing files.
    copy_new(&fs::read(failed.file.path())?, target, File::sync_all)
}

fn copy_new(
    contents: &[u8],
    target: &Path,
    finish: impl FnOnce(&File) -> std::io::Result<()>,
) -> Result<()> {
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut copy = options.open(target).map_err(|cause| match cause.kind() {
        ErrorKind::AlreadyExists => exists(),
        _ => cause.into(),
    })?;
    let copied = (|| {
        copy.write_all(contents)?;
        finish(&copy)?;
        ensure!(
            fs::read(target)? == contents,
            "Kopierte Sicherung weicht ab"
        );
        Ok(())
    })();
    if copied.is_err() {
        // An incomplete backup must not look like a good one. Someone else's file stays.
        let ours = same_file::Handle::from_file(copy)?;
        if same_file::Handle::from_path(target).is_ok_and(|there| there == ours) {
            drop(ours);
            let _ = fs::remove_file(target);
        }
    }
    copied
}

fn exists() -> anyhow::Error {
    Error::new(
        "backup_exists",
        "Eine Datei mit diesem Namen gibt es dort schon. Wählen Sie bitte einen anderen Namen.",
    )
    .into()
}

/// Make new names in a directory permanent. Windows has no counterpart, and some network drives
/// do not support it.
pub(super) fn sync_directory(path: &Path) -> Result<()> {
    #[cfg(unix)]
    match File::open(path).and_then(|directory| directory.sync_all()) {
        Err(e) if ![ErrorKind::InvalidInput, ErrorKind::Unsupported].contains(&e.kind()) => {
            return Err(anyhow::Error::new(e).context("Ordner dauerhaft speichern"));
        }
        _ => {}
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Whether neither a database nor remains of one are there. Dangling links count as well.
fn is_free(database: &Path) -> Result<bool> {
    for suffix in ["", SIDECARS[0], SIDECARS[1], SIDECARS[2]] {
        match fs::symlink_metadata(with_suffix(database, suffix)) {
            Ok(_) => return Ok(false),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(true)
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    name.into()
}

#[cfg(test)]
#[path = "backup_tests.rs"]
mod tests;
