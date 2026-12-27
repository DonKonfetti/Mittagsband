//! Transactional store of the planning data and its results.
use std::{
    io::{Read, Write},
    path::Path,
};

use anyhow::{Context as _, Result};
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::{
    context::Context,
    domain::{Allocation, AllocationRun, PeriodResult},
    model::{self, Dataset, Import},
    validation,
};

mod changes;
mod connection;
mod error;
mod merge;
mod permissions;
mod persistence;
mod results;
#[cfg(test)]
pub(crate) mod tests;
pub use changes::{
    ChangedValue, Effects, Losses, PreparedChange, RemovedValue, StudentDeleteBlock,
};
pub(crate) use changes::{check_depth, delete_blocks};
use connection::Database;
pub use error::ChangeError;
#[cfg(test)]
pub(crate) use error::{CommitFailed, faults};
pub(crate) use error::{SETTLED, is_open};
use error::{change_error, commit, commit_schema, context_result, schema_cookie};
pub(crate) use permissions::{private_directory, private_file};
pub use validation::RejectedWish;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub input: Dataset,
    #[serde(default)]
    pub allocations: Vec<Allocation>,
    #[serde(default)]
    pub period_results: Vec<PeriodResult>,
    #[serde(default)]
    pub allocation_runs: Vec<AllocationRun>,
}

impl Snapshot {
    pub fn validate(&self, ctx: &Context) -> Result<()> {
        model::validate(ctx, &self.input)?;
        results::validate(ctx, self)
    }

    /// Results of runs whose input has not changed since.
    pub fn valid_results(&self) -> impl Iterator<Item = &PeriodResult> {
        let valid: std::collections::HashSet<_> = (self.allocation_runs.iter())
            .filter(|run| run.result_state == "valid")
            .map(|run| run.period_id.as_str())
            .collect();
        (self.period_results.iter()).filter(move |r| valid.contains(r.period_id.as_str()))
    }

    /// Whether both hold the same records. A file may list them in any order, while a database
    /// always returns them sorted.
    pub fn same_records(&self, other: &Self) -> bool {
        fn same<T: PartialEq + Serialize>(a: &[T], b: &[T]) -> bool {
            let sorted = |records: &[T]| -> Vec<usize> {
                let mut order: Vec<_> = (0..records.len()).collect();
                order.sort_by_cached_key(|i| serde_json::to_string(&records[*i]).ok());
                order
            };
            a.len() == b.len() && (sorted(a).iter().zip(sorted(b))).all(|(i, k)| a[*i] == b[k])
        }
        let (a, b) = (&self.input, &other.input);
        a.schema_version == b.schema_version
            && same(&a.school_years, &b.school_years)
            && same(&a.students, &b.students)
            && same(&a.student_years, &b.student_years)
            && same(&a.periods, &b.periods)
            && same(&a.participations, &b.participations)
            && same(&a.courses, &b.courses)
            && same(&a.course_aliases, &b.course_aliases)
            && same(&a.days, &b.days)
            && same(&a.offers, &b.offers)
            && same(&a.restrictions, &b.restrictions)
            && same(&a.wishes, &b.wishes)
            && same(&self.allocations, &other.allocations)
            && same(&self.period_results, &other.period_results)
            && same(&self.allocation_runs, &other.allocation_runs)
    }
}

#[derive(Debug)]
pub struct SchemaError {
    pub version: Option<i64>,
    /// Warum die Version nicht lesbar war; steht nicht in der Meldung.
    pub cause: Option<rusqlite::Error>,
}
impl SchemaError {
    pub fn is_newer(&self) -> bool {
        self.version > Some(model::DATABASE_VERSION)
    }
}
impl std::fmt::Display for SchemaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Datenbankschema ist inkompatibel oder unvollständig: Version {} erforderlich (gefunden: {}). Bestehende Datei bleibt unverändert.",
            model::DATABASE_VERSION,
            self.version
                .map(|v| v.to_string())
                .unwrap_or_else(|| "unbekannt".into())
        )
    }
}
impl std::error::Error for SchemaError {}

pub struct Store {
    database: Database,
}

impl Store {
    /// Reject existing incompatible files before opening them for writing.
    pub fn open(ctx: &Context, path: &Path) -> Result<Self> {
        context_result(ctx, Self::open_inner(ctx, path))
    }

    fn open_inner(ctx: &Context, path: &Path) -> Result<Self> {
        ctx.check()?;
        if path.exists() {
            // Reading first leaves databases of other versions untouched.
            let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            match check_schema(&db) {
                // After a crash SQLite must roll back the interrupted write before reading.
                Err(cause) if needs_recovery(&cause) => {
                    drop(db);
                    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
                    check_schema(&db)?;
                }
                result => result?,
            }
        }
        let database = Database::open(ctx, path)?;
        {
            let mut db = database.lock(ctx)?;
            Database::configure(&mut db, ctx)?;
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let tables: i64 = tx.query_row(
                "SELECT count(*) FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%'",
                [],
                |r| r.get(0),
            )?;
            if tables == 0 {
                let before = schema_cookie(&tx)?;
                tx.execute_batch(include_str!("schema.sql"))?;
                ctx.check()?;
                commit_schema(tx, path, before, UNCLEAR)?;
            } else {
                check_schema(&tx)?;
                ctx.check()?;
                // Nothing was written, so a failure leaves nothing open.
                tx.commit()?;
            }
        }
        Ok(Self { database })
    }

    /// Read the stored state without write access: neither the file nor its permissions change,
    /// and a prepared change of another program does not block reading.
    pub fn read_only(ctx: &Context, path: &Path) -> Result<Snapshot> {
        let read = |flags| -> Result<Snapshot> {
            ctx.check()?;
            let mut db = Connection::open_with_flags(path, flags)?;
            Database::configure(&mut db, ctx)?;
            let tx = db.transaction()?;
            check_schema(&tx)?;
            let snapshot = persistence::load(ctx, &tx)?;
            tx.commit()?;
            Ok(snapshot)
        };
        let snapshot = match read(OpenFlags::SQLITE_OPEN_READ_ONLY) {
            // Only after a crash: SQLite must roll back the interrupted write before reading.
            Err(cause) if needs_recovery(&cause) => read(OpenFlags::SQLITE_OPEN_READ_WRITE),
            result => result,
        };
        let snapshot = context_result(ctx, snapshot)?;
        context_result(ctx, snapshot.validate(ctx))?;
        Ok(snapshot)
    }

    pub fn export(&self, ctx: &Context) -> Result<Snapshot> {
        let snapshot = self.read(ctx)?;
        context_result(ctx, snapshot.validate(ctx))?;
        Ok(snapshot)
    }

    /// Read one consistent state without checking its contents.
    fn read(&self, ctx: &Context) -> Result<Snapshot> {
        context_result(
            ctx,
            (|| {
                let mut db = self.database.lock(ctx)?;
                Database::configure(&mut db, ctx)?;
                let tx = db.transaction()?;
                let snapshot = persistence::load(ctx, &tx)?;
                tx.commit()?;
                Ok(snapshot)
            })(),
        )
    }

    /// Compute the exact effects to display before user confirmation.
    pub fn prepare(
        &self,
        ctx: &Context,
        expected: &Snapshot,
        proposed: Dataset,
    ) -> Result<PreparedChange> {
        self.require(ctx, expected)?;
        prepare(ctx, expected, proposed)
    }

    /// The proposed state is validated completely; the stored one only has to match.
    fn require(&self, ctx: &Context, expected: &Snapshot) -> Result<()> {
        if self.read(ctx)? != *expected {
            return Err(conflict());
        }
        Ok(())
    }

    /// Merge mentioned records; unspecified records and fields remain unchanged.
    pub fn prepare_import(
        &self,
        ctx: &Context,
        expected: &Snapshot,
        input: &Import,
        strict: bool,
    ) -> Result<PreparedChange> {
        self.require(ctx, expected)?;
        prepare_import(ctx, expected, input, strict)
    }

    /// The prepared value binds confirmation to its original revision and effects.
    /// Returns the stored state, like all functions that replace it.
    pub fn commit(&self, ctx: &Context, prepared: &PreparedChange) -> Result<Snapshot> {
        // `changes::prepare` has validated this immutable state completely.
        self.replace_validated(ctx, &prepared.expected, &prepared.next)
    }

    /// Store a solver candidate after checking it completely and invalidate affected later runs.
    /// Deletes the given students in the same transaction; fails without saving anything if a
    /// remaining record still refers to one of them.
    pub fn save_allocation(
        &self,
        ctx: &Context,
        expected: &Snapshot,
        run: &AllocationRun,
        allocations: &[Allocation],
        results: &[PeriodResult],
        deleted_students: &[String],
    ) -> Result<Snapshot> {
        let next = with_allocation(ctx, expected, run, allocations, results, deleted_students)?;
        self.replace(ctx, expected, &next)
    }

    /// Explicit full backup restoration; it does not merge anything.
    pub fn restore(
        &self,
        ctx: &Context,
        expected: &Snapshot,
        snapshot: &Snapshot,
    ) -> Result<Snapshot> {
        self.replace(ctx, expected, snapshot)
    }

    fn replace(&self, ctx: &Context, expected: &Snapshot, next: &Snapshot) -> Result<Snapshot> {
        context_result(ctx, next.validate(ctx))?;
        self.replace_validated(ctx, expected, next)
    }

    fn replace_validated(
        &self,
        ctx: &Context,
        expected: &Snapshot,
        next: &Snapshot,
    ) -> Result<Snapshot> {
        context_result(
            ctx,
            (|| {
                let mut db = self.database.lock(ctx)?;
                Database::configure(&mut db, ctx)?;
                let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
                if persistence::load(ctx, &tx)? != *expected {
                    return Err(conflict());
                }
                persistence::save(ctx, &tx, next)?;
                // Read before the last step: afterwards a failure would hide that it is saved.
                let stored = persistence::load(ctx, &tx)?;
                ctx.check()?;
                commit(tx)?;
                Ok(stored)
            })(),
        )
    }
}

/// The state after replacing the result of one period; see [`Store::save_allocation`].
pub(crate) fn with_allocation(
    ctx: &Context,
    expected: &Snapshot,
    run: &AllocationRun,
    allocations: &[Allocation],
    results: &[PeriodResult],
    deleted_students: &[String],
) -> Result<Snapshot> {
    use std::collections::{BTreeMap, BTreeSet, HashSet};
    ctx.check()?;
    let days: HashSet<_> = expected
        .input
        .days
        .iter()
        .filter(|d| d.period_id == run.period_id)
        .map(|d| d.id.as_str())
        .collect();
    if run.result_state != "valid"
        || days.is_empty()
        || allocations
            .iter()
            .any(|a| !days.contains(a.day_id.as_str()))
        || results.iter().any(|r| r.period_id != run.period_id)
    {
        return Err(change_error(
            "invalid",
            "Gültige vollständige Verteilung einer vorhandenen Periode erwartet",
        ));
    }
    // Valid results belong to the current wishes, so these decide for both.
    let wished = changes::students_with_wish(&expected.input, &run.period_id);
    let old_scores: BTreeMap<_, _> = expected
        .valid_results()
        .filter(|r| r.period_id == run.period_id && wished.contains(r.student_id.as_str()))
        .map(|r| Ok((r.student_id.as_str(), r.score.try_rat()?)))
        .collect::<Result<_>>()?;
    let new_scores: BTreeMap<_, _> = results
        .iter()
        .filter(|r| wished.contains(r.student_id.as_str()))
        .map(|r| Ok((r.student_id.as_str(), r.score.try_rat()?)))
        .collect::<Result<_>>()?;
    let mut next = expected.clone();
    next.input
        .students
        .retain(|s| !deleted_students.contains(&s.id));
    let period_days = days.iter().map(|d| d.to_string()).collect();
    next.input.wishes = validation::normalize_wishes(ctx, &next.input.wishes, &period_days)?;
    next.allocations
        .retain(|a| !days.contains(a.day_id.as_str()));
    next.allocations.extend_from_slice(allocations);
    next.period_results.retain(|r| r.period_id != run.period_id);
    next.period_results.extend_from_slice(results);
    next.allocation_runs
        .retain(|r| r.period_id != run.period_id);
    next.allocation_runs.push(run.clone());
    if old_scores != new_scores {
        changes::invalidate(
            ctx,
            expected,
            &mut next,
            &BTreeSet::from([run.period_id.clone()]),
        )?;
        // The new root is checked as valid; only its dependents remain stale.
        if let Some(current) = next
            .allocation_runs
            .iter_mut()
            .find(|r| r.period_id == run.period_id)
        {
            *current = run.clone();
        }
    }
    Ok(next)
}

/// Like [`Store::prepare`] for a state that the caller has just read.
pub(crate) fn prepare(
    ctx: &Context,
    expected: &Snapshot,
    proposed: Dataset,
) -> Result<PreparedChange> {
    changes::prepare(ctx, expected, proposed, vec![], vec![])
}

/// Like [`Store::prepare_import`] for a state that the caller has just read.
pub(crate) fn prepare_import(
    ctx: &Context,
    expected: &Snapshot,
    input: &Import,
    strict: bool,
) -> Result<PreparedChange> {
    if input.data.schema_version != model::SCHEMA_VERSION {
        return Err(change_error(
            "invalid",
            format!("schema_version {} erforderlich", model::SCHEMA_VERSION),
        ));
    }
    let (proposed, rejected, adjustments) = merge::merge_input(ctx, &expected.input, input)?;
    let prepared = changes::prepare(ctx, expected, proposed, rejected, adjustments)?;
    if strict {
        const ABORTED: &str = "Strikter Import abgebrochen, nichts gespeichert.";
        let effects = prepared.effects();
        if let Some(first) = effects.rejected_wishes.first() {
            let more = match effects.rejected_wishes.len() - 1 {
                0 => String::new(),
                n => format!(" (und {n} weitere)"),
            };
            return Err(change_error("invalid", format!("{ABORTED} {first}{more}")));
        }
        if !effects.removed_wishes.is_empty() {
            return Err(change_error(
                "invalid",
                format!("{ABORTED} Gespeicherte Wünsche würden entfernt."),
            ));
        }
    }
    Ok(prepared)
}

const UNCLEAR: &str = "Ob die Planung angelegt wurde, ist unklar. Bitte noch einmal nachsehen.";

fn conflict() -> anyhow::Error {
    change_error(
        "conflict",
        "Die Daten wurden seit der Vorschau geändert; bitte neu laden.",
    )
}

/// Errors caused by the contents of the file, not by a lock, permissions or the disk.
pub(crate) fn is_damage(error: &rusqlite::Error) -> bool {
    use rusqlite::ErrorCode::*;
    match error.sqlite_error() {
        // Unexpected values are reported by the driver itself.
        None => true,
        // The generic code 1 stands for missing tables and columns.
        Some(e) => matches!(e.code, NotADatabase | DatabaseCorrupt) || e.extended_code & 0xff == 1,
    }
}

/// Whether the file header asks for a write-ahead log. Mittagsband never sets this mode itself.
/// Like SQLite, this only looks at the version required for reading.
pub(crate) fn uses_wal(path: &Path) -> std::io::Result<bool> {
    let mut header = vec![];
    std::fs::File::open(path)?
        .take(20)
        .read_to_end(&mut header)?;
    Ok(header.get(19) == Some(&2))
}

fn needs_recovery(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<rusqlite::Error>()
        .is_some_and(|e| e.sqlite_error_code() == Some(rusqlite::ErrorCode::ReadOnly))
}

fn check_schema(db: &Connection) -> Result<()> {
    let (version, cause) =
        match db.query_row("SELECT MAX(version) FROM schema_migrations", [], |r| {
            r.get::<_, i64>(0)
        }) {
            Ok(version) => (Some(version), None),
            // A locked or inaccessible database says nothing about its schema.
            Err(cause) if !is_damage(&cause) => return Err(cause.into()),
            Err(cause) => (None, Some(cause)),
        };
    if version != Some(model::DATABASE_VERSION) {
        return Err(SchemaError { version, cause }.into());
    }
    // Version 1 changed before the first release; older files lack one of these columns.
    let columns: i64 = db.query_row("SELECT count(*) FROM pragma_table_info('student_years') WHERE (name='status' AND type='INTEGER') OR (name='home_group' AND type='TEXT')", [], |r| r.get(0))?;
    if columns != 2 {
        return Err(SchemaError { version, cause }.into());
    }
    Ok(())
}

pub fn encode_backup(ctx: &Context, mut output: impl Write, snapshot: &Snapshot) -> Result<()> {
    snapshot.validate(ctx)?;
    let mut text = crate::domain::canonical_json(snapshot)?;
    text.push('\n');
    if text.len() > crate::domain::MAX_JSON_BYTES {
        return Err(change_error(
            "backup_too_large",
            "Die Planung ist für eine Sicherung zu groß: Erlaubt sind höchstens 32 MiB.",
        ));
    }
    ctx.check()?;
    output
        .write_all(text.as_bytes())
        .context("Backup schreiben")
}

pub fn decode_backup(ctx: &Context, input: impl Read) -> Result<Snapshot> {
    ctx.check()?;
    let mut bytes = vec![];
    input
        .take((crate::domain::MAX_JSON_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > crate::domain::MAX_JSON_BYTES {
        return Err(change_error(
            "backup_too_large",
            "Die Datei ist zu groß: Eine Sicherung von Mittagsband hat höchstens 32 MiB.",
        ));
    }
    let value = crate::domain::parse_json_value(std::str::from_utf8(&bytes)?)?;
    let snapshot: Snapshot =
        crate::domain::from_json_value(&value).context("Vollständiges Backup erwartet")?;
    snapshot.validate(ctx)?;
    Ok(snapshot)
}

/// Recreate the schema only after the caller has explicitly authorized deletion.
pub fn reinitialize(ctx: &Context, path: &Path) -> Result<()> {
    context_result(
        ctx,
        connection::recreate(ctx, path, include_str!("schema.sql")),
    )
}
