//! Shared protections for CLI and desktop exports.
use anyhow::{Context as _, Result, bail};
use std::{
    io::Read,
    path::{Path, PathBuf},
};

pub(crate) fn export_target(dir: &Path, db: &Path, dest: &Path) -> Result<PathBuf> {
    let absolute = clean_absolute(dest)?;
    reject_own_files(&absolute)?;
    // Before `..` is removed: behind a link it leads somewhere else.
    let canonical = db.canonicalize();
    let db = clean_absolute(db)?;
    let sidecar = |suffix: &str| {
        let mut name = db.as_os_str().to_os_string();
        name.push(suffix);
        PathBuf::from(name)
    };
    let mut protected = vec![
        db.clone(),
        sidecar("-journal"),
        sidecar("-wal"),
        sidecar("-shm"),
        sidecar(".allocation.lock"),
        clean_absolute(&dir.join(crate::config::FILE))?,
    ];
    if let Ok(canonical) = canonical {
        protected.push(canonical.clone());
        for suffix in ["-journal", "-wal", "-shm", ".allocation.lock"] {
            let mut path = canonical.as_os_str().to_os_string();
            path.push(suffix);
            protected.push(PathBuf::from(path));
        }
    }
    for path in protected {
        if absolute == path || same_file::is_same_file(&absolute, &path).unwrap_or(false) {
            bail!(
                "Datenbank, Begleitdateien und Einstellungen dürfen nicht als Exportziel verwendet werden"
            );
        }
        // A sidecar need not exist yet. Resolve its parent instead of requiring the file.
        if resolved_target(&absolute)
            .zip(resolved_target(&path))
            .is_some_and(|(a, b)| a == b)
        {
            bail!("Exportziel verweist auf Datenbank, SQLite-Begleitdateien oder Konfiguration");
        }
    }
    Ok(absolute)
}

/// Whichever plan they belong to, an export never replaces a database, its companions or a log.
/// The log must stay free of personal data.
fn reject_own_files(target: &Path) -> Result<()> {
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    let name = name.to_ascii_lowercase();
    let companion = ["-journal", "-wal", "-shm", ".allocation.lock"]
        .iter()
        .any(|suffix| name.ends_with(suffix));
    // Also where no plan exists yet: the export would be taken for one.
    if name == super::DATABASE {
        bail!("Dieser Dateiname ist für die Planung vorgesehen. Bitte einen anderen wählen");
    }
    if crate::journal::is_own_name(&name) {
        bail!(
            "Dieser Dateiname ist für das Betriebsprotokoll vorgesehen. Bitte einen anderen wählen"
        );
    }
    let mut start = vec![];
    if target.is_file() {
        std::fs::File::open(target)
            .and_then(|file| file.take(16).read_to_end(&mut start))
            .context("Vorhandene Datei am Exportziel prüfen")?;
    }
    if companion || start == b"SQLite format 3\0" {
        bail!(
            "Am Exportziel liegt eine Datenbank oder eine ihrer Begleitdateien. Bitte einen anderen Namen wählen"
        );
    }
    Ok(())
}

fn clean_absolute(path: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let mut clean = PathBuf::new();
    for component in absolute.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                // Behind a link it leads to the parent of the link's target. Windows goes by the
                // names alone, and `absolute` has already done so there. Asking for the
                // whole way first refuses what the system would refuse.
                std::fs::metadata(clean.join(".."))
                    .and_then(|_| clean.canonicalize())
                    .with_context(|| format!("Ordner vor „..“ öffnen: {}", clean.display()))
                    .map(|real| clean = real)?;
                clean.pop();
            }
            component => clean.push(component.as_os_str()),
        }
    }
    Ok(clean)
}

/// Make contents permanent. Some network drives on macOS refuse the request to empty the cache of
/// the drive as well, which `sync_all` makes there; the plain one is all they offer.
pub(crate) fn sync(file: &std::fs::File) -> std::io::Result<()> {
    let result = file.sync_all();
    #[cfg(target_vendor = "apple")]
    if result.as_ref().is_err_and(sync_unsupported) {
        use std::os::fd::AsRawFd;
        // SAFETY: The descriptor belongs to `file`, which stays open during the call.
        return match unsafe { libc::fsync(file.as_raw_fd()) } {
            0 => Ok(()),
            _ => Err(std::io::Error::last_os_error()),
        };
    }
    result
}

/// Whether the drive cannot do it at all, as opposed to a failure.
#[cfg(unix)]
pub(super) fn sync_unsupported(error: &std::io::Error) -> bool {
    let codes = [
        libc::EINVAL,
        libc::ENOSYS,
        libc::ENOTSUP,
        libc::EOPNOTSUPP,
        libc::ENOTTY,
    ];
    error
        .raw_os_error()
        .is_some_and(|code| codes.contains(&code))
}

fn resolved_target(path: &Path) -> Option<PathBuf> {
    path.canonicalize()
        .ok()
        .or_else(|| Some(path.parent()?.canonicalize().ok()?.join(path.file_name()?)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn export_rejects_database_config_sidecars_and_aliases() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("data.sqlite");
        for suffix in ["", "-journal", "-wal", "-shm"] {
            let protected = PathBuf::from(format!("{}{suffix}", db.display()));
            fs::write(&protected, b"protected").unwrap();
            assert!(export_target(dir.path(), &db, &protected).is_err());
            let alias = dir.path().join(format!("alias{suffix}.json"));
            fs::hard_link(&protected, &alias).unwrap();
            assert!(export_target(dir.path(), &db, &alias).is_err());
            #[cfg(unix)]
            {
                let link = dir.path().join(format!("symlink{suffix}.json"));
                std::os::unix::fs::symlink(&protected, &link).unwrap();
                assert!(export_target(dir.path(), &db, &link).is_err());
            }
        }
        assert!(export_target(dir.path(), &db, &dir.path().join(crate::config::FILE)).is_err());
        assert!(export_target(dir.path(), &db, &dir.path().join("backup.json")).is_ok());
    }

    #[test]
    fn export_rejects_absent_protected_files_with_parent_components() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("data.sqlite");
        fs::write(&db, b"protected").unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();
        for name in [
            "data.sqlite",
            "data.sqlite-journal",
            "data.sqlite-wal",
            "data.sqlite-shm",
            "config.toml",
            "logs/mittagsband.log",
            "logs/Mittagsband.4.LOG",
            "logs/mittagsband.lock",
        ] {
            let dest = dir.path().join("sub").join("..").join(name);
            assert!(
                export_target(dir.path(), &db, &dest).is_err(),
                "{}",
                dest.display()
            );
        }
        #[cfg(unix)]
        {
            let alias = dir.path().join("alias");
            std::os::unix::fs::symlink(dir.path(), &alias).unwrap();
            for name in ["data.sqlite-wal", "data.sqlite-shm", "config.toml"] {
                assert!(export_target(dir.path(), &db, &alias.join(name)).is_err());
            }
            // `..` behind a link leads to the parent of its target.
            let other = tempfile::tempdir().unwrap();
            fs::create_dir(other.path().join("ziel")).unwrap();
            let link = dir.path().join("verweis");
            std::os::unix::fs::symlink(other.path().join("ziel"), &link).unwrap();
            let database = other.path().join("data.sqlite");
            fs::write(&database, b"protected").unwrap();
            let through = link.join("../data.sqlite");
            assert!(export_target(dir.path(), &through, &database).is_err());
            let target = export_target(dir.path(), &db, &link.join("../sicherung.json")).unwrap();
            let expected = other.path().canonicalize().unwrap().join("sicherung.json");
            assert_eq!(target, expected);

            // The system refuses these as well.
            let closed = other.path().join("ohne-suche");
            fs::create_dir(&closed).unwrap();
            let mode = std::os::unix::fs::PermissionsExt::from_mode(0o600);
            fs::set_permissions(&closed, mode).unwrap();
            // Not for root.
            if fs::metadata(closed.join("..")).is_err() {
                let target = closed.join("../sicherung.json");
                assert!(export_target(dir.path(), &db, &target).is_err());
            }
            fs::write(other.path().join("datei"), "").unwrap();
            let file = dir.path().join("dateilink");
            std::os::unix::fs::symlink(other.path().join("datei"), &file).unwrap();
            let gone = dir.path().join("lose");
            std::os::unix::fs::symlink(other.path().join("fehlt"), &gone).unwrap();
            for through in [file, gone, other.path().join("datei")] {
                let target = through.join("../sicherung.json");
                assert!(export_target(dir.path(), &db, &target).is_err());
            }
        }
    }
}
