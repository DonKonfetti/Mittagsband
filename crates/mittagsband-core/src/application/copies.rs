//! Copies that [`Service::keep_copy`] has written before data was replaced or lost. They contain
//! personal data, also of students deleted since, so the user must be able to find and delete them.
use super::{
    Error, Service,
    exchange::{BACKUPS, link},
};
use anyhow::{Context as _, Result};
use std::{fs, io::ErrorKind, path::PathBuf, time::SystemTime};

/// Beginnings of the file names tell users and interfaces why a copy exists.
pub const BEFORE_LOSS: &str = "vor-Datenverlust";
pub const BEFORE_ALLOCATION: &str = "vor-neuer-Verteilung";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptCopy {
    /// File name within the directory of the copies.
    pub name: String,
    pub written: SystemTime,
}

impl Service {
    /// All copies, the latest first. Nothing is created.
    pub fn copies(&self) -> Result<Vec<KeptCopy>> {
        let directory = self.copies_directory();
        match directory.symlink_metadata() {
            // Deleting must never reach into other directories.
            Ok(meta) if meta.is_symlink() => return Err(link(&directory)),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(vec![]),
            other => other.context("Ordner der Kopien prüfen")?,
        };
        let mut copies = vec![];
        for entry in fs::read_dir(&directory).context("Ordner der Kopien lesen")? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            // Unfinished copies start with a dot.
            if name.starts_with('.') || !name.ends_with(".json") {
                continue;
            }
            // Does not follow links.
            let meta = match entry.metadata() {
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                meta => meta?,
            };
            if meta.is_file() {
                let written = meta.modified()?;
                copies.push(KeptCopy { name, written });
            }
        }
        copies.sort_by(|a, b| (b.written, &b.name).cmp(&(a.written, &a.name)));
        Ok(copies)
    }

    /// Where a copy from [`Self::copies`] is. Other names and paths are refused.
    pub fn copy_path(&self, name: &str) -> Result<PathBuf> {
        if self.copies()?.iter().any(|copy| copy.name == name) {
            return Ok(self.copies_directory().join(name));
        }
        let message = "Diese Kopie gibt es nicht mehr.";
        Err(Error::new("not_found", message).into())
    }

    /// The plan itself stays as it is.
    pub fn delete_copy(&self, name: &str) -> Result<()> {
        let path = self.copy_path(name)?;
        fs::remove_file(path).map_err(|cause| {
            let message = "Die Kopie ließ sich nicht löschen. Prüfen Sie, ob ein anderes Programm sie geöffnet hat und ob Sie dort schreiben dürfen.";
            anyhow::Error::new(cause).context(Error::new("copy_not_deleted", message))
        })
    }

    pub(super) fn copies_directory(&self) -> PathBuf {
        self.directory.join(BACKUPS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{application::describe, context::Context, store::Snapshot};
    use std::{path::Path, time::Duration};

    fn names(app: &Service) -> Vec<String> {
        let copies = app.copies().unwrap().into_iter();
        copies.map(|copy| copy.name).collect()
    }
    fn code<T: std::fmt::Debug>(result: Result<T>) -> String {
        describe(&result.unwrap_err()).code
    }
    fn keep(app: &Service, name: &str) -> PathBuf {
        let ctx = Context::background();
        app.keep_copy(&ctx, &Snapshot::default(), name).unwrap()
    }
    fn date(path: &Path, seconds: u64) -> SystemTime {
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(time).unwrap();
        time
    }

    #[test]
    fn copies_are_listed_latest_first_and_deleted_one_by_one() {
        let root = tempfile::tempdir().unwrap();
        let app = Service::new(root.path(), None);
        assert_eq!(names(&app), [""; 0]);
        assert!(!root.path().join(BACKUPS).exists());

        let old = keep(&app, "b-alt");
        date(&old, 1_000);
        let written = date(&keep(&app, "a-neu"), 2_000);
        assert_eq!(names(&app), ["a-neu.json", "b-alt.json"]);
        assert_eq!(app.copies().unwrap()[0].written, written);
        assert_eq!(app.copy_path("b-alt.json").unwrap(), old);

        app.delete_copy("b-alt.json").unwrap();
        assert_eq!(names(&app), ["a-neu.json"]);
        assert_eq!(code(app.delete_copy("b-alt.json")), "not_found");
    }

    #[test]
    fn nothing_but_copies_is_listed_or_deleted() {
        let root = tempfile::tempdir().unwrap();
        let app = Service::new(root.path(), None);
        keep(&app, "vorher");
        let directory = app.copies_directory();
        fs::create_dir(directory.join("ordner.json")).unwrap();
        let outside = root.path().join("fremd.json");
        for path in [
            &outside,
            &directory.join(".mittagsband-export-1.json"),
            &directory.join("notiz.txt"),
        ] {
            fs::write(path, "bleibt").unwrap();
        }
        assert_eq!(names(&app), ["vorher.json"]);
        let absolute = outside.to_str().unwrap();
        for name in [
            "",
            ".",
            "../fremd.json",
            absolute,
            "notiz.txt",
            "ordner.json",
        ] {
            assert_eq!(code(app.copy_path(name)), "not_found", "{name}");
            assert_eq!(code(app.delete_copy(name)), "not_found", "{name}");
        }
        assert!(outside.exists() && directory.join("notiz.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn links_lead_to_no_other_files() {
        let root = tempfile::tempdir().unwrap();
        let app = Service::new(root.path().join("planung"), None);
        let other = Service::new(root.path().join("andere"), None);
        let foreign = keep(&other, "fremd");
        keep(&app, "vorher");
        let directory = app.copies_directory();
        std::os::unix::fs::symlink(&foreign, directory.join("link.json")).unwrap();
        assert_eq!(names(&app), ["vorher.json"]);

        fs::remove_dir_all(&directory).unwrap();
        std::os::unix::fs::symlink(foreign.parent().unwrap(), &directory).unwrap();
        assert_eq!(code(app.copies()), "path_not_allowed");
        assert_eq!(code(app.delete_copy("fremd.json")), "path_not_allowed");
        assert!(foreign.exists());
    }
}
