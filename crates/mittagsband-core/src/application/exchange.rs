//! Files that a program without a file dialog, such as the MCP server, may read and write: only
//! in one directory next to the data and in others that the user has named. Links are refused, and
//! nothing is ever replaced.
use super::{
    Error, Service, backup, files,
    reports::{ListQuery, Reader},
};
use crate::{
    context::Context,
    model,
    store::{self, Snapshot},
};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsStr,
    fs::{self, File},
    io::{ErrorKind, Write},
    path::{Component, Path, PathBuf},
};
use tempfile::NamedTempFile;

const OWN: &str = "austausch";
pub(super) const BACKUPS: &str = "sicherungen";

#[derive(Clone, Debug)]
pub struct Exchange {
    /// Created with the first export.
    own: PathBuf,
    allowed: Vec<PathBuf>,
    /// Backups that this program has written itself.
    backups: PathBuf,
}

impl Exchange {
    /// `allowed` are further directories named by the user.
    pub fn new(data_directory: &Path, allowed: Vec<PathBuf>) -> Self {
        Self {
            own: data_directory.join(OWN),
            allowed,
            backups: data_directory.join(BACKUPS),
        }
    }

    pub fn directories(&self) -> impl Iterator<Item = &Path> {
        std::iter::once(&self.own)
            .chain(&self.allowed)
            .map(PathBuf::as_path)
    }

    /// Open an existing file for reading. Relative names belong to the own directory.
    pub fn open(&self, name: &str) -> Result<File> {
        self.open_in(&self.directories().collect::<Vec<_>>(), name)
    }

    /// Like [`Exchange::open`], but also finds the backups written before a loss of data.
    pub fn open_backup(&self, name: &str) -> Result<File> {
        let directories = self.directories().chain([self.backups.as_path()]);
        self.open_in(&directories.collect::<Vec<_>>(), name)
    }

    fn open_in(&self, directories: &[&Path], name: &str) -> Result<File> {
        let (root, relative) = locate(directories, name)?;
        let path = checked(&root, &relative)?;
        if !is_file(&path)? {
            return Err(missing(&path));
        }
        let file = File::open(&path).map_err(|cause| {
            let message = format!(
                "Die Datei lässt sich nicht lesen: {}",
                plain(&path).display()
            );
            anyhow::Error::new(cause).context(Error::new("file_unreadable", &message).at("file"))
        })?;
        // What is open counts, not what was there a moment ago.
        let opened = same_file::Handle::from_file(file.try_clone()?)?;
        let there = same_file::Handle::from_path(&path)?;
        if opened != there || !path.canonicalize()?.starts_with(&root) {
            return Err(link(&path));
        }
        Ok(file)
    }

    /// Where a new file may appear.
    fn target(&self, name: &str, extension: &str) -> Result<PathBuf> {
        let (root, relative) = locate(&self.directories().collect::<Vec<_>>(), name)?;
        let named = |e: &OsStr| e.eq_ignore_ascii_case(extension);
        let hidden = relative.file_name().is_some_and(|name| {
            let name = name.to_string_lossy();
            name.starts_with('.') || name.chars().any(char::is_control)
        });
        if hidden || !relative.extension().is_some_and(named) {
            let message = format!("Der Dateiname muss auf .{extension} enden.");
            return Err(Error::new("invalid", &message).at("file").into());
        }
        let path = checked(&root, &relative)?;
        match path.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(path),
            Err(e) => Err(e.into()),
            Ok(_) => Err(exists()),
        }
    }
}

/// The real directory and the path within it. The first directory belongs to this program, as do
/// those next to it; the user has named the others, wherever they lead.
fn locate(directories: &[&Path], name: &str) -> Result<(PathBuf, PathBuf)> {
    let path = Path::new(name);
    let found = if path.is_absolute() {
        directories.iter().find_map(|&root| {
            let real = root.canonicalize().ok();
            let shown = real.as_deref().map(plain);
            let roots = [Some(root), real.as_deref(), shown.as_deref()];
            let mut roots = roots.into_iter().flatten();
            let relative = roots.find_map(|root| path.strip_prefix(root).ok())?;
            Some((root, relative))
        })
    } else {
        Some((directories[0], path))
    };
    let usable = |path: &Path| {
        let mut parts = path.components();
        // A colon separates drives and hidden streams under Windows.
        parts.clone().next().is_some()
            && parts.all(|part| matches!(part, Component::Normal(name) if !name.to_string_lossy().contains(':')))
    };
    let Some((root, relative)) = found.filter(|(_, relative)| usable(relative)) else {
        let directories: Vec<_> = directories
            .iter()
            .map(|d| d.display().to_string())
            .collect();
        let message = format!(
            "Dateien sind nur in diesen Ordnern möglich: {}. Ein Name ohne Ordner meint den ersten.",
            directories.join(", ")
        );
        return Err(Error::new("path_not_allowed", &message).at("file").into());
    };
    if root.parent() == directories[0].parent() {
        match root.symlink_metadata() {
            Ok(meta) if meta.is_symlink() => return Err(link(root)),
            Err(e) if e.kind() == ErrorKind::NotFound => return Err(missing(root)),
            _ => {}
        }
    }
    let real = root.canonicalize().map_err(|cause| match cause.kind() {
        ErrorKind::NotFound => missing(root),
        _ => cause.into(),
    })?;
    Ok((real, relative.into()))
}

/// Follow the path without passing a link. The last part may be missing.
fn checked(root: &Path, relative: &Path) -> Result<PathBuf> {
    let mut path = root.to_path_buf();
    let count = relative.components().count();
    for (i, part) in relative.components().enumerate() {
        path.push(part);
        match path.symlink_metadata() {
            Ok(meta) if meta.is_symlink() => return Err(link(&path)),
            Ok(meta) if meta.is_dir() || i + 1 == count => {}
            Err(e) if e.kind() == ErrorKind::NotFound && i + 1 == count => {}
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e.into()),
            _ => return Err(missing(&path)),
        }
    }
    Ok(path)
}

/// Windows writes real paths as `\\?\C:\…`. Users and other programs do not expect that.
fn plain(path: &Path) -> PathBuf {
    let text = path.to_str().and_then(|text| text.strip_prefix(r"\\?\"));
    match text {
        Some(text) if text.as_bytes().get(1) == Some(&b':') => text.into(),
        _ => path.into(),
    }
}

fn is_file(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(meta) => Ok(meta.is_file()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn missing(path: &Path) -> anyhow::Error {
    let message = format!(
        "Datei oder Ordner nicht gefunden: {}",
        plain(path).display()
    );
    Error::new("not_found", &message).at("file").into()
}

fn link(path: &Path) -> anyhow::Error {
    let message = format!(
        "Verknüpfungen sind hier nicht erlaubt, weil sie in andere Ordner führen können: {}",
        plain(path).display()
    );
    Error::new("path_not_allowed", &message).at("file").into()
}

fn exists() -> anyhow::Error {
    let message = "Eine Datei mit diesem Namen gibt es dort schon; sie wird nie ersetzt. Bitte einen anderen Namen wählen.";
    Error::new("file_exists", message).at("file").into()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ExportQuery {
    /// backup: vollständige Sicherung samt Ergebnissen (.json). planning_data: Planungsdaten ohne Ergebnisse, für prepare_import (.json). course_lists: wer welchen Kurs besucht (.csv). student_lists: Kurse je Schüler (.csv).
    pub kind: ExportKind,
    /// Name der neuen Datei mit Endung, etwa „kurslisten-herbst.csv“. Ohne Ordner landet sie in austausch im Datenordner; sonst vollständiger Pfad in einem freigegebenen Ordner aus get_overview.
    pub file: String,
    /// Kennung der Periode, für beide Listen nötig.
    pub period_id: Option<String>,
    /// Nur diese Stammgruppe, für beide Listen.
    pub home_group: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ExportKind {
    #[default]
    Backup,
    PlanningData,
    CourseLists,
    StudentLists,
}

/// What was written. The contents stay in the file.
#[derive(Clone, Debug, Serialize)]
pub struct Exported {
    pub status: &'static str,
    pub kind: ExportKind,
    pub path: String,
    pub bytes: usize,
    /// Rows of a list without its heading.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rows: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contents: Option<Extent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<&'static str>,
}

/// How much a plan contains.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Extent {
    pub school_years: Vec<i16>,
    pub periods: usize,
    pub students: usize,
    pub courses: usize,
    pub offers: usize,
    pub wishes: usize,
    pub allocated_periods: usize,
}

impl Extent {
    pub fn of(snapshot: &Snapshot) -> Self {
        let input = &snapshot.input;
        let mut years: Vec<_> = input.school_years.iter().map(|y| y.start_year).collect();
        years.sort_unstable();
        Self {
            school_years: years,
            periods: input.periods.len(),
            students: input.students.len(),
            courses: input.courses.len(),
            offers: input.offers.len(),
            wishes: input.wishes.len(),
            allocated_periods: snapshot.allocation_runs.len(),
        }
    }
}

impl Service {
    /// Write the current state or lists of it to a new file.
    pub fn export_file(
        &self,
        ctx: &Context,
        exchange: &Exchange,
        query: &ExportQuery,
    ) -> Result<Exported> {
        let reader = self.reader(ctx)?;
        let mut exported = Exported {
            status: "written",
            kind: query.kind,
            path: String::new(),
            bytes: 0,
            rows: None,
            contents: None,
            warning: None,
        };
        let (extension, bytes) = match query.kind {
            ExportKind::Backup | ExportKind::PlanningData => {
                for (field, given) in [
                    ("period_id", query.period_id.is_some()),
                    ("home_group", query.home_group.is_some()),
                ] {
                    if given {
                        let message = format!(
                            "{field} gilt nur für Listen; diese Datei enthält immer die ganze Planung."
                        );
                        return Err(Error::new("invalid", &message).at(field).into());
                    }
                }
                exported.contents = Some(Extent::of(reader.snapshot()));
                ("json", encode(ctx, reader.snapshot(), query.kind)?)
            }
            ExportKind::CourseLists | ExportKind::StudentLists => {
                let (bytes, rows) = lists(ctx, &reader, query, &mut exported)?;
                exported.rows = Some(rows);
                ("csv", bytes)
            }
        };
        store::private_directory(&exchange.own)?;
        let target = exchange.target(&query.file, extension)?;
        let target = self.export_target(&target).map_err(|cause| {
            let message = cause.to_string();
            cause.context(Error::new("invalid", &message).at("file"))
        })?;
        write_new(ctx, &target, &bytes)?;
        exported.path = plain(&target).display().to_string();
        exported.bytes = bytes.len();
        Ok(exported)
    }
}

fn encode(ctx: &Context, snapshot: &Snapshot, kind: ExportKind) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    if kind == ExportKind::Backup {
        store::encode_backup(ctx, &mut bytes, snapshot)?;
        ensure!(
            store::decode_backup(ctx, bytes.as_slice())? == *snapshot,
            "Sicherung weicht vom gespeicherten Stand ab"
        );
    } else {
        model::encode(ctx, &mut bytes, &snapshot.input)?;
    }
    Ok(bytes)
}

fn lists(
    ctx: &Context,
    reader: &Reader,
    query: &ExportQuery,
    exported: &mut Exported,
) -> Result<(Vec<u8>, usize)> {
    let period_id = query.period_id.clone().ok_or_else(|| {
        Error::new("invalid", "Für Listen ist eine Periode nötig.").at("period_id")
    })?;
    let table = reader.list_table(
        ctx,
        &ListQuery {
            period_id,
            home_group: query.home_group.clone(),
            by_course: query.kind == ExportKind::CourseLists,
        },
    )?;
    exported.warning = table.warning;
    Ok((table.to_csv(), table.rows.len()))
}

/// The file appears complete or not at all.
fn write_new(ctx: &Context, target: &Path, bytes: &[u8]) -> Result<()> {
    let parent = target.parent().context("Exportordner fehlt")?;
    let mut file = NamedTempFile::with_prefix_in(".mittagsband-export-", parent)?;
    file.write_all(bytes)?;
    file.flush()?;
    files::sync(file.as_file())?;
    ensure!(
        fs::read(file.path())? == bytes,
        "Geschriebene Datei weicht vom Inhalt ab"
    );
    ctx.check()?;
    let file = backup::persist_new(file, target).map_err(|cause| {
        if super::describe(&cause).code == "backup_exists" {
            exists()
        } else {
            cause
        }
    })?;
    // The file is there. A failure now must not pass for a missing one.
    let _ = files::sync(&file);
    let _ = backup::sync_directory(parent);
    Ok(())
}

#[cfg(test)]
#[path = "exchange_tests.rs"]
mod tests;
