//! Use cases of the CLI and the desktop interface.
use crate::{
    context::Context,
    model::{self, Dataset, Participation},
    store::{Effects, Losses, PreparedChange, Snapshot, Store},
};
use anyhow::Result;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

mod allocation;
mod backup;
mod calculation;
#[cfg(test)]
mod commit_tests;
mod copies;
mod drafts;
mod error;
mod exchange;
pub(crate) mod files;
mod lock;
mod marks;
mod operations;
mod periods;
mod plans;
pub mod reports;
#[cfg(test)]
mod tests;
pub use allocation::*;
pub use backup::{Current, read_backup};
use calculation::analyze_snapshot;
pub use calculation::{WishChoice, WishOptions};
pub use copies::{BEFORE_ALLOCATION, BEFORE_LOSS, KeptCopy};
pub use drafts::{OfferDraft, PeriodDraft, SchoolYearDraft, SchoolYearRow};
pub use error::{Error, describe};
pub use exchange::*;
pub use lock::acquire_allocation_lock;
use lock::acquire_creation_lock;
pub use marks::{AttributeChanges, has_mark, known_marks, mark_changes};
pub use operations::*;
pub use periods::{check_period, previous_school_year, scores_with_second};
pub use plans::*;

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Notice {
    pub code: String,
    pub student_id: String,
    pub period_id: String,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct Review {
    change: PreparedChange,
    notices: Vec<Notice>,
}
impl Review {
    fn new(expected: &Snapshot, change: PreparedChange) -> Self {
        let notices = notices(expected, change.snapshot());
        Self { change, notices }
    }
    pub fn effects(&self) -> &Effects {
        self.change.effects()
    }
    /// Stored records and values that disappear with this change.
    pub fn losses(&self) -> Losses {
        self.effects().losses()
    }
    pub fn notices(&self) -> &[Notice] {
        &self.notices
    }
    pub fn snapshot(&self) -> &Snapshot {
        self.change.snapshot()
    }
}

/// Marks databases created from a backup because the previous one was unreadable.
const DATABASE: &str = "mittagsband.sqlite";
const RESTORED: &str = "-wiederhergestellt-";
const LAST: u32 = 999_999;

pub struct Service {
    pub directory: PathBuf,
    /// The first database. Locks always refer to it; the data is in [`Service::active_path`].
    pub db_path: PathBuf,
}

/// Name of the database created from a backup as number `number` next to `base`.
fn restored(base: &Path, number: u32) -> PathBuf {
    let mut name = base.file_stem().unwrap_or_default().to_os_string();
    name.push(format!("{RESTORED}{number}"));
    // Otherwise `plan.db` and `plan.sqlite` would share their restored databases.
    if let Some(extension) = base.extension() {
        name.push(".");
        name.push(extension);
    }
    base.with_file_name(name)
}

fn parent(path: &Path) -> &Path {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    parent.unwrap_or(Path::new("."))
}

/// Databases created from backups next to `base`, oldest first. The names in the directory only
/// tell which numbers to look for: file systems differ in what they consider the same name.
fn generations(base: &Path) -> Result<Vec<(u32, PathBuf)>> {
    let entries = match std::fs::read_dir(parent(base)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        entries => entries?,
    };
    let mut numbers = std::collections::BTreeSet::new();
    for entry in entries {
        numbers.extend(numbers_in(&entry?.file_name()));
    }
    // Links are not ours and could lead to another plan.
    let found = numbers.into_iter().map(|n| (n, restored(base, n)));
    let regular = |path: &Path| path.symlink_metadata().is_ok_and(|meta| meta.is_file());
    Ok(found.filter(|(_, path)| regular(path)).collect())
}

/// All numbers that may belong to a restored database; the original name can contain the marker too.
fn numbers_in(name: &std::ffi::OsStr) -> Vec<u32> {
    let name = name.to_string_lossy().to_ascii_lowercase();
    let number = |rest: &str| {
        let digits = rest.split('.').next()?;
        let number: u32 = digits.parse().ok()?;
        let valid = (1..=LAST).contains(&number) && number.to_string() == digits;
        valid.then_some(number)
    };
    name.split(RESTORED).skip(1).filter_map(number).collect()
}

impl Service {
    pub fn new(directory: impl Into<PathBuf>, db_path: Option<PathBuf>) -> Self {
        let directory = directory.into();
        let db_path = db_path.unwrap_or_else(|| directory.join(DATABASE));
        Self { directory, db_path }
    }

    /// The first database itself, wherever a link leads, so that everyone finds the same ones
    /// next to it.
    fn base(&self) -> Result<PathBuf> {
        let link = self.db_path.symlink_metadata();
        let base = if link.is_ok_and(|meta| meta.is_symlink()) {
            self.db_path.canonicalize()
        } else {
            Ok(self.db_path.clone())
        };
        let base = base.map_err(|cause| {
            anyhow::Error::new(cause).context(Error::new(
                "database_unreadable",
                "Die Planung liegt an einem Ort, der gerade nicht erreichbar ist. Prüfen Sie, ob das Laufwerk verbunden ist.",
            ))
        })?;
        // Otherwise there would be two views of the same plan, each with its own lock.
        if base
            .file_name()
            .is_some_and(|name| !numbers_in(name).is_empty())
        {
            return Err(Error::new(
                "database_restored",
                "Diese Datei entstand aus einer Sicherung und gehört zu einer anderen Planungsdatei. Bitte deren Namen ohne den Zusatz „-wiederhergestellt-…“ angeben; Mittagsband verwendet dann von selbst die neueste.",
            )
            .into());
        }
        Ok(base)
    }

    /// The database in use: the latest one created from a backup, otherwise the first one.
    pub fn active_path(&self) -> Result<PathBuf> {
        let base = self.base()?;
        let latest = generations(&base)?.pop();
        Ok(latest.map_or(base, |(_, path)| path))
    }

    /// Whether there is a plan, readable or not.
    pub fn has_database(&self) -> Result<bool> {
        self.remove_leftovers();
        Ok(self.stored()?.is_some())
    }

    /// The database in use if it exists; unlike [`Service::has_database`] without cleaning up.
    fn stored(&self) -> Result<Option<PathBuf>> {
        let path = self.active_path()?;
        Ok(path.try_exists()?.then_some(path))
    }

    /// Check an export destination against all files of this plan.
    pub fn export_target(&self, destination: &Path) -> Result<PathBuf> {
        let mut target = files::export_target(&self.directory, &self.db_path, destination)?;
        let base = self.base()?;
        for (_, database) in generations(&base)? {
            target = files::export_target(&self.directory, &database, &target)?;
        }
        let name = target.file_name().unwrap_or_default();
        let json = |path: &Path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            // Windows drops these at the end.
            let name = name.trim_end_matches([' ', '.']).to_ascii_lowercase();
            name.ends_with(".json")
        };
        // A backup beside a database that is called .json itself would be taken for the current
        // plan. The rest of the name does not matter, as drives compare names differently.
        let beside = || same_file::is_same_file(parent(&target), parent(&base)).unwrap_or(true);
        anyhow::ensure!(
            numbers_in(name).is_empty() || json(&target) && !(json(&base) && beside()),
            "Dieser Dateiname ist für wiederhergestellte Planungen vorgesehen"
        );
        Ok(target)
    }

    /// Create an empty plan; `false` if there is one already.
    pub fn init(&self, ctx: &Context) -> Result<bool> {
        ctx.check()?;
        self.base()?;
        crate::config::init(&self.directory)?;
        if !self.has_database()? {
            // Someone else may be about to create a plan here.
            let _lock = acquire_creation_lock(&self.db_path)?;
            if self.stored()?.is_none() {
                self.create_database(ctx, &self.active_path()?)?;
                return Ok(true);
            }
        }
        Store::open(ctx, &self.active_path()?)?;
        Ok(false)
    }
    /// The caller holds the lock. A file that has appeared at `path` meanwhile stays untouched.
    fn create_database(&self, ctx: &Context, path: &Path) -> Result<()> {
        std::fs::File::create_new(path).map_err(|cause| match cause.kind() {
            std::io::ErrorKind::AlreadyExists => Error::new(
                "conflict",
                "Die Planung wurde inzwischen an anderer Stelle angelegt.",
            )
            .into(),
            _ => anyhow::Error::new(cause),
        })?;
        let created = crate::store::reinitialize(ctx, path);
        // The empty file of a failed attempt would be rejected from now on.
        if created.is_err() && path.metadata().is_ok_and(|meta| meta.len() == 0) {
            let _ = std::fs::remove_file(path);
        }
        created
    }
    /// Delete all data. An error means that nothing was deleted, except for the code `unclear`.
    pub fn reinitialize(&self, ctx: &Context) -> Result<()> {
        ctx.check()?;
        self.base()?;
        crate::config::init(&self.directory)?;
        let _lock = acquire_creation_lock(&self.db_path)?;
        match self.stored()? {
            Some(path) => crate::store::reinitialize(ctx, &path),
            None => self.create_database(ctx, &self.active_path()?),
        }
    }
    pub fn configuration(&self) -> Result<crate::config::Config> {
        crate::config::load(&self.directory)
    }
    pub fn open(&self, ctx: &Context) -> Result<Store> {
        ctx.check()?;
        if !self.has_database()? {
            return Err(not_initialized());
        }
        Store::open(ctx, &self.active_path()?).map_err(backup::explain_lock)
    }
    pub fn snapshot(&self, ctx: &Context) -> Result<Snapshot> {
        self.open(ctx)?.export(ctx).map_err(backup::explain_lock)
    }
    /// Like [`Service::snapshot`], but changes nothing in the data directory.
    fn read_only(&self, ctx: &Context) -> Result<Snapshot> {
        let path = self.stored()?.ok_or_else(not_initialized)?;
        // Even a reader makes SQLite create companion files in this mode. Under Windows they would
        // get the access rights of the directory instead of those of the database. If another
        // program changes the mode right after this check, they are still created, but empty: only
        // that program could write data into them, and it would create them with the same rights.
        if cfg!(windows) && crate::store::uses_wal(&path)? {
            return Err(Error::new(
                "database_wal_mode",
                "Ein anderes Programm hat die Planungsdatei auf den WAL-Modus umgestellt. Bitte die Planung einmal in der Oberfläche von Mittagsband öffnen; das stellt sie zurück.",
            )
            .into());
        }
        Store::read_only(ctx, &path)
    }

    /// The stored state if it is not the `shown` one: another program has changed the plan,
    /// created it or continued with a backup in a new file. Compares the records like saving
    /// does, so every state that would be a conflict is found, whatever file it is in and however
    /// coarse the timestamps of the file system are. Only reads; as for every reader, SQLite first
    /// rolls back a write that a crash has interrupted, see [`Store::read_only`].
    pub fn changed_since(
        &self,
        ctx: &Context,
        shown: Option<&Snapshot>,
    ) -> Result<Option<Snapshot>> {
        if shown.is_none() && self.stored()?.is_none() {
            return Ok(None);
        }
        let stored = self.read_only(ctx)?;
        Ok((Some(&stored) != shown).then_some(stored))
    }

    pub fn prepare_change(
        &self,
        ctx: &Context,
        expected: &Snapshot,
        proposed: Dataset,
    ) -> Result<Review> {
        let change = self
            .open(ctx)?
            .prepare(ctx, expected, proposed)
            .map_err(invalid)?;
        Ok(Review::new(expected, change))
    }
    pub fn prepare_import(
        &self,
        ctx: &Context,
        expected: &Snapshot,
        source: impl std::io::Read,
        strict: bool,
    ) -> Result<Review> {
        let input = model::decode_import(ctx, source).map_err(invalid)?;
        let change = self
            .open(ctx)?
            .prepare_import(ctx, expected, &input, strict)
            .map_err(invalid)?;
        Ok(Review::new(expected, change))
    }
    /// Returns the stored state. An error means that nothing was saved, except for the code
    /// `unclear`.
    pub fn commit(&self, ctx: &Context, review: &Review) -> Result<Snapshot> {
        let saved = self.open(ctx)?.commit(ctx, &review.change);
        self.outcome(saved, review.change.expected(), review.snapshot())
    }
    pub fn prepare_participation(
        &self,
        ctx: &Context,
        expected: &Snapshot,
        period: &str,
        student: &str,
        included: bool,
    ) -> Result<Review> {
        let mut input = expected.input.clone();
        let year = input
            .periods
            .iter()
            .find(|p| p.id == period)
            .ok_or_else(|| Error::new("not_found", "Periode nicht gefunden."))?
            .start_year;
        if !input
            .student_years
            .iter()
            .any(|y| y.start_year == year && y.student_id == student)
        {
            return Err(Error::new(
                "not_found",
                "Schüler ist in diesem Schuljahr nicht erfasst.",
            )
            .into());
        }
        input
            .participations
            .retain(|p| p.period_id != period || p.student_id != student);
        if included {
            input.participations.push(Participation {
                period_id: period.into(),
                student_id: student.into(),
            });
        }
        self.prepare_change(ctx, expected, input)
    }
    pub fn prepare_delete_period(
        &self,
        ctx: &Context,
        expected: &Snapshot,
        period: &str,
    ) -> Result<Review> {
        let mut input = expected.input.clone();
        if !input.periods.iter().any(|p| p.id == period) {
            return Err(Error::new("not_found", "Periode nicht gefunden.").into());
        }
        input.periods.retain(|p| p.id != period);
        self.prepare_change(ctx, expected, input)
    }
    pub fn prepare_delete_school_year(
        &self,
        ctx: &Context,
        expected: &Snapshot,
        year: i16,
    ) -> Result<Review> {
        let mut input = expected.input.clone();
        if !input.school_years.iter().any(|y| y.start_year == year) {
            return Err(Error::new("not_found", "Schuljahr nicht gefunden.").into());
        }
        input.school_years.retain(|y| y.start_year != year);
        self.prepare_change(ctx, expected, input)
    }
    /// Returns where the backup is. An error means that the destination is unchanged, except for
    /// the code `backup_unconfirmed`.
    pub fn export_backup(&self, ctx: &Context, destination: &Path) -> Result<PathBuf> {
        self.export(ctx, destination, true)
    }
    /// Like [`Self::export_backup`], but fails if the destination exists.
    pub fn export_new_backup(&self, ctx: &Context, destination: &Path) -> Result<PathBuf> {
        self.export(ctx, destination, false)
    }
    fn export(&self, ctx: &Context, destination: &Path, overwrite: bool) -> Result<PathBuf> {
        let target = self.export_target(destination)?;
        let snapshot = self.snapshot(ctx).map_err(backup::explain_reading)?;
        backup::write(ctx, &target, overwrite, |file| {
            crate::store::encode_backup(ctx, &mut *file, &snapshot)?;
            backup::verify(ctx, file, &snapshot)
        })?;
        Ok(target)
    }
    /// Like [`Self::export_backup`], but only the planning data without any results.
    pub fn export_input(&self, ctx: &Context, destination: &Path) -> Result<PathBuf> {
        let target = self.export_target(destination)?;
        let snapshot = self.snapshot(ctx).map_err(backup::explain_reading)?;
        backup::write(ctx, &target, true, |file| {
            model::encode(ctx, file, &snapshot.input)
        })?;
        Ok(target)
    }
}

fn not_initialized() -> anyhow::Error {
    Error::new(
        "not_initialized",
        "Datenbank fehlt; bitte zuerst initialisieren.",
    )
    .into()
}

fn invalid(error: anyhow::Error) -> anyhow::Error {
    let error = backup::explain_lock(error);
    if describe(&error).code != "internal" {
        error
    } else {
        let message = error.to_string();
        error.context(Error::new("invalid", &message))
    }
}

fn notices(old: &Snapshot, next: &Snapshot) -> Vec<Notice> {
    use model::StudentStatus;
    let mut notices = vec![];
    let old_years: HashMap<_, _> = old
        .input
        .student_years
        .iter()
        .map(|y| ((y.start_year, &y.student_id), y))
        .collect();
    for year in &next.input.student_years {
        let previous = old_years.get(&(year.start_year, &year.student_id));
        if previous.is_some_and(|p| p.status == year.status) {
            continue;
        }
        for period in next.input.periods.iter().filter(|p| {
            p.start_year == year.start_year && old.input.periods.iter().any(|old| old.id == p.id)
        }) {
            let included = next
                .input
                .participations
                .iter()
                .any(|p| p.period_id == period.id && p.student_id == year.student_id);
            let listed = (old.input.participations.iter())
                .any(|p| p.period_id == period.id && p.student_id == year.student_id);
            if listed != included {
                // Changed together with the status, so nobody needs to be told.
                continue;
            }
            let note = if previous.is_none() || year.status == StudentStatus::Active {
                if included && previous.is_none() {
                    None
                } else if included {
                    Some((
                        "participation_present",
                        "Der Schüler ist bereits in der gespeicherten Teilnehmerliste. Diese wurde nicht automatisch geändert.",
                    ))
                } else {
                    Some((
                        "participation_missing",
                        "Die bestehende Teilnehmerliste wurde nicht automatisch ergänzt. Bei Bedarf den Schüler manuell hinzufügen.",
                    ))
                }
            } else if previous.is_some() && year.status != StudentStatus::Active && included {
                Some((
                    "participation_retained",
                    "Die bestehende Periodenteilnahme bleibt erhalten. Bei Bedarf ausdrücklich entfernen.",
                ))
            } else {
                None
            };
            if let Some((code, message)) = note {
                notices.push(Notice {
                    code: code.into(),
                    student_id: year.student_id.clone(),
                    period_id: period.id.clone(),
                    message: message.into(),
                });
            }
        }
    }
    notices
}

/// Stable revision of a loaded snapshot for stateless adapter requests.
pub fn revision(snapshot: &Snapshot) -> Result<String> {
    use sha2::{Digest, Sha256};
    let text = crate::domain::canonical_json(snapshot)?;
    Ok(format!("{:x}", Sha256::digest(text)))
}

/// Build saved results from a single consistent snapshot, including stale partial runs.
pub fn result_report(
    ctx: &Context,
    snapshot: &Snapshot,
    period: &str,
) -> Result<crate::results::Report> {
    snapshot.validate(ctx)?;
    if !snapshot.input.periods.iter().any(|p| p.id == period) {
        return Err(Error::new("not_found", "Periode nicht gefunden.").into());
    }
    crate::results::build(snapshot, period).map_err(|cause| {
        cause.context(Error::new(
            "not_found",
            "Für diese Periode liegen keine gespeicherten Ergebnisse vor.",
        ))
    })
}

/// Count records needed for a complete report using the saved participant list.
pub fn report_coverage(
    snapshot: &Snapshot,
    report: &crate::results::Report,
) -> (usize, usize, bool) {
    let participants = snapshot
        .input
        .participations
        .iter()
        .filter(|p| p.period_id == report.period_id)
        .count();
    let days = snapshot
        .input
        .days
        .iter()
        .filter(|d| d.period_id == report.period_id)
        .count();
    let partial = report.allocations.len() != participants * days
        || report.period_results.len() != participants;
    (participants, days, partial)
}

pub fn new_id() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("Kennung erzeugen: {e}"))?;
    Ok(bytes.iter().map(|v| format!("{v:02x}")).collect())
}
