//! Locks between processes that calculate, create or replace a database.
use super::Error;
use crate::store;
use anyhow::{Context as _, Result};
use std::{
    fs::{File, OpenOptions},
    path::{Path, PathBuf},
};

/// Locks the permanent sidecar; dropping the handle releases the OS lock.
/// Do not remove this path: concurrent processes must lock the same file.
pub fn acquire_allocation_lock(database: &Path) -> Result<File> {
    lock_database(
        resolve(database)?,
        "Für diese Datenbank läuft bereits eine Verteilung. Bitte Abschluss oder Abbruch abwarten.",
    )
}

/// The same lock for creating or replacing a database.
pub(crate) fn acquire_creation_lock(database: &Path) -> Result<File> {
    lock_database(
        resolve(database)?,
        "Die Planung wird gerade an anderer Stelle angelegt oder verteilt. Bitte warten Sie kurz und versuchen Sie es noch einmal.",
    )
}

/// The database may not exist yet.
fn resolve(database: &Path) -> Result<PathBuf> {
    match database.canonicalize() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let absolute = std::path::absolute(database)?;
            let parent = absolute.parent().context("Datenordner fehlt")?;
            store::private_directory(parent)?;
            Ok(parent
                .canonicalize()?
                .join(absolute.file_name().context("Datenbankname fehlt")?))
        }
        resolved => resolved.context("Datenbank auflösen"),
    }
}

fn lock_database(database: PathBuf, occupied: &str) -> Result<File> {
    let mut path = database.into_os_string();
    path.push(".allocation.lock");
    let mut options = OpenOptions::new();
    options.create(true).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(PathBuf::from(path))?;
    file.try_lock().map_err(|err| match err {
        std::fs::TryLockError::WouldBlock => anyhow::Error::new(Error::new("conflict", occupied)),
        std::fs::TryLockError::Error(e) => anyhow::Error::new(e).context("Verteilung sperren"),
    })?;
    Ok(file)
}
