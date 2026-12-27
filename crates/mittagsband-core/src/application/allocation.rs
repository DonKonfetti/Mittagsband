//! Allocations in separate steps, for programs that calculate in the background, such as the MCP
//! server: check the order, calculate, save. Nothing is stored before the last step, and
//! afterwards it is always clear whether the result was stored, or said that it is not.
use super::{
    Error, Service, acquire_allocation_lock,
    backup::explain,
    calculation::{analyze_snapshot, budget_duration, calculate},
    describe,
    plans::{COPY_FAILED, READ_BACK, copy_name, not_saved},
};
use crate::{
    context::Context,
    domain::AllocationRun,
    model::Period,
    optimization::Backend,
    store::{self, Snapshot},
};
use anyhow::Result;
use serde::Serialize;
use std::{
    collections::{BTreeSet, HashSet},
    fs::File,
    path::PathBuf,
    sync::Arc,
};

/// What is to be calculated. Two equal orders ask for the same thing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllocationOrder {
    /// The state the caller has seen.
    pub base_revision: String,
    pub period_id: String,
    /// Otherwise the value from `config.json`.
    pub time_budget_seconds: Option<i64>,
    /// Only with this a stored result is replaced.
    pub replaces: Option<Replaced>,
}

/// What disappears with the stored result. The caller repeats it, so that it can be read in the
/// question whether to allow the call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replaced {
    pub period_name: String,
    pub allocations: usize,
    /// Students that nothing but the stored result refers to.
    pub deleted_students: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PeriodName {
    pub period_id: String,
    pub name: String,
}

impl PeriodName {
    fn new(period: &Period) -> Self {
        Self {
            period_id: period.id.clone(),
            name: period.name.clone(),
        }
    }
}

/// A checked order. As long as it exists, no other program can start an allocation.
#[derive(Debug)]
pub struct PreparedAllocation {
    expected: Arc<Snapshot>,
    period: PeriodName,
    seconds: i64,
    deleted_students: Vec<String>,
    later_results: Vec<PeriodName>,
    backup: Option<PathBuf>,
    _lock: File,
}

impl PreparedAllocation {
    pub fn period(&self) -> &PeriodName {
        &self.period
    }
    pub fn seconds(&self) -> i64 {
        self.seconds
    }
    /// Valid results of later periods; they can become stale.
    pub fn later_results(&self) -> &[PeriodName] {
        &self.later_results
    }
    /// State before the result is replaced.
    pub fn backup(&self) -> Option<&PathBuf> {
        self.backup.as_ref()
    }
}

/// A complete and checked result that is not stored yet.
#[derive(Clone, Debug)]
pub struct CalculatedAllocation {
    expected: Arc<Snapshot>,
    next: Arc<Snapshot>,
    period_id: String,
    deleted_students: usize,
}

/// A stored result, without names of students.
#[derive(Clone, Debug, Serialize)]
pub struct SavedAllocation {
    /// `optimal` or `feasible`.
    pub status: String,
    pub timed_out: bool,
    pub proven_stages: Vec<i64>,
    pub allocations: usize,
    pub deleted_students: usize,
    /// Results of later periods that no longer fit.
    pub stale_periods: Vec<PeriodName>,
    /// Missing if the plan could not be read again or has changed since.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    /// The new result equals the replaced one, so the order still fits the plan.
    #[serde(skip)]
    pub unchanged: bool,
}

impl Snapshot {
    fn has_result(&self, period: &str) -> bool {
        self.allocation_runs.iter().any(|r| r.period_id == period)
    }

    fn is_valid(&self, period: &str) -> bool {
        let mut runs = self.allocation_runs.iter();
        runs.any(|r| r.period_id == period && r.result_state == "valid")
    }

    /// How the stored result was calculated, whether it is stale by now or not.
    fn result_run(&self, period: &str) -> Option<AllocationRun> {
        let mut runs = self.allocation_runs.iter();
        let mut run = runs.find(|r| r.period_id == period)?.clone();
        run.result_state = "valid".into();
        Some(run)
    }

    /// Student, day, offer, priority and score of each stored seat in this period.
    fn seats(&self, period: &str) -> BTreeSet<(&str, &str, &str, Option<i64>, String)> {
        let days = self.input.days.iter().filter(|d| d.period_id == period);
        let days: HashSet<_> = days.map(|d| d.id.as_str()).collect();
        let seats = self.allocations.iter();
        let seats = seats.filter(|a| days.contains(a.day_id.as_str()));
        seats
            .map(|a| {
                let (student, day) = (a.student_id.as_str(), a.day_id.as_str());
                (
                    student,
                    day,
                    a.offer_id.as_str(),
                    a.priority,
                    a.score.to_string(),
                )
            })
            .collect()
    }

    /// Number of stored seats in this period.
    pub(super) fn allocations_in(&self, period: &str) -> usize {
        let days = self.input.days.iter().filter(|d| d.period_id == period);
        let days: HashSet<_> = days.map(|d| d.id.as_str()).collect();
        let seats = self.allocations.iter();
        seats.filter(|a| days.contains(a.day_id.as_str())).count()
    }

    /// Later periods whose valid result can depend on this one.
    pub(super) fn later_results(&self, period: &Period) -> Vec<PeriodName> {
        let later = self.input.periods.iter();
        let later = later.filter(|p| p.start > period.end && self.is_valid(&p.id));
        let mut later: Vec<_> = later.collect();
        later.sort_by_key(|p| &p.start);
        later.into_iter().map(PeriodName::new).collect()
    }
}

impl Service {
    /// Check everything that does not need the calculation, and write a backup if a stored result
    /// is to be replaced.
    pub fn prepare_allocation(
        &self,
        ctx: &Context,
        order: &AllocationOrder,
    ) -> Result<PreparedAllocation> {
        let expected = self.expected(ctx, &order.base_revision)?;
        let seconds = self.allocation_seconds(order.time_budget_seconds)?;
        let id = order.period_id.as_str();
        let period = expected.input.periods.iter().find(|p| p.id == id);
        let period = period
            .ok_or_else(|| Error::new("not_found", "Periode nicht gefunden.").at("period_id"))?;
        let deleted_students = expected.students_only_in_run(id);
        check_replaced(&expected, period, deleted_students.len(), order)?;
        analyze_snapshot(ctx, &expected, id)?;
        // Another program holds it only while it calculates or replaces the plan.
        let lock = acquire_allocation_lock(&self.db_path);
        let lock = lock.map_err(|cause| match describe(&cause) {
            busy if busy.code == "conflict" => {
                cause.context(Error::new("database_in_use", &busy.message))
            }
            _ => explain(cause),
        })?;
        let backup = order.replaces.as_ref().map(|_| {
            self.keep_copy(ctx, &expected, &copy_name("vor-neuer-Verteilung"))
                .map_err(|cause| not_saved(cause, COPY_FAILED))
        });
        Ok(PreparedAllocation {
            period: PeriodName::new(period),
            later_results: expected.later_results(period),
            backup: backup.transpose()?,
            expected: Arc::new(expected),
            seconds,
            deleted_students,
            _lock: lock,
        })
    }

    fn allocation_seconds(&self, seconds: Option<i64>) -> Result<i64> {
        let settings = self.configuration().map_err(|cause| {
            cause.context(Error::new(
                "settings_unreadable",
                "Die Einstellungen in config.json sind nicht lesbar. Verteilungen sind erst nach der Korrektur möglich.",
            ))
        })?;
        let Some(seconds) = seconds else {
            return Ok(settings.time_budget_seconds);
        };
        budget_duration(seconds).map_err(|cause| {
            let error = describe(&cause).at("time_budget_seconds");
            cause.context(error)
        })?;
        Ok(seconds)
    }

    /// Runs until the time budget is used up. An error means that there is no result.
    pub fn calculate_allocation(
        &self,
        ctx: &Context,
        prepared: &PreparedAllocation,
        backend: &dyn Backend,
    ) -> Result<CalculatedAllocation> {
        let (expected, period) = (&prepared.expected, &prepared.period.period_id);
        let calculation = ctx.with_timeout(budget_duration(prepared.seconds)?);
        let (run, result) = calculate(&calculation, expected, period, backend)?;
        // The time budget only limits the calculation. Its result is worth the rest.
        let next = store::with_allocation(
            ctx,
            expected,
            &run,
            &result.allocations,
            &result.period_results,
            &prepared.deleted_students,
        )?;
        next.validate(ctx)?;
        Ok(CalculatedAllocation {
            expected: expected.clone(),
            next: Arc::new(next),
            period_id: period.clone(),
            deleted_students: prepared.deleted_students.len(),
        })
    }

    /// An error means that nothing was saved, except for the code `unclear`; then
    /// [`Service::settle_allocation`] can be asked again.
    pub fn save_allocation(
        &self,
        ctx: &Context,
        calculated: &CalculatedAllocation,
    ) -> Result<SavedAllocation> {
        let database = self.open(ctx);
        let saved = database
            .and_then(|database| database.restore(ctx, &calculated.expected, &calculated.next));
        match saved {
            Ok(()) => Ok(self.saved(calculated)),
            Err(cause) if cause.downcast_ref::<store::CommitFailed>().is_some() => {
                self.settle_allocation(calculated, cause)
            }
            Err(cause) if describe(&cause).code == "conflict" => {
                Err(cause.context(Error::new("conflict", CHANGED_MEANWHILE)))
            }
            Err(cause) => Err(not_saved(explain(cause), RESULT_NOT_SAVED)),
        }
    }

    /// The last step of saving reported the error `cause`, so only the stored state can tell
    /// whether it succeeded. Must not be asked after the next allocation was saved here, because
    /// that one can have the same result.
    pub fn settle_allocation(
        &self,
        calculated: &CalculatedAllocation,
        cause: anyhow::Error,
    ) -> Result<SavedAllocation> {
        let ctx = Context::background().with_timeout(READ_BACK);
        let stored = match self.read_only(&ctx) {
            // First, because a new result can equal the old one. Then nothing has changed either.
            Ok(stored) if stored == *calculated.expected => Some(false),
            Ok(stored) if stored.same_records(&calculated.next) => Some(true),
            // Another program has changed the plan before or after saving.
            Ok(stored) => calculated.is_in(&stored),
            Err(_) => None,
        };
        match stored {
            Some(true) => Ok(self.saved(calculated)),
            Some(false) => Err(cause.context(Error::new("not_saved", NOT_COMPLETED))),
            None => Err(cause.context(Error::new("unclear", UNCLEAR))),
        }
    }

    fn saved(&self, calculated: &CalculatedAllocation) -> SavedAllocation {
        let (old, next) = (&calculated.expected, &calculated.next);
        let run = calculated.run();
        let stale = next.input.periods.iter();
        let stale = stale.filter(|p| old.is_valid(&p.id) && !next.is_valid(&p.id));
        SavedAllocation {
            status: run.map(|r| r.status.clone()).unwrap_or_default(),
            timed_out: run.is_some_and(|r| r.timed_out),
            proven_stages: run.map(|r| r.proven_stages.clone()).unwrap_or_default(),
            allocations: next.allocations_in(&calculated.period_id),
            deleted_students: calculated.deleted_students,
            stale_periods: stale.map(PeriodName::new).collect(),
            revision: self.stored_revision(next),
            unchanged: next.same_records(old),
        }
    }
}

impl CalculatedAllocation {
    fn run(&self) -> Option<&AllocationRun> {
        let mut runs = self.next.allocation_runs.iter();
        runs.find(|r| r.period_id == self.period_id)
    }

    /// Whether a plan that has changed again since holds this result or still the previous one.
    /// `None` if that cannot be told. No other program can have calculated in the meantime.
    fn is_in(&self, stored: &Snapshot) -> Option<bool> {
        let period = self.period_id.as_str();
        stored.input.periods.iter().find(|p| p.id == period)?;
        // Later changes make a result stale and can take students out of it, but add nothing.
        let holds = |result: &Snapshot| {
            result.result_run(period) == stored.result_run(period)
                && stored.seats(period).is_subset(&result.seats(period))
        };
        let (previous, new) = (&*self.expected, &*self.next);
        match (holds(previous), holds(new)) {
            (false, true) => Some(true),
            (true, false) => Some(false),
            (true, true) => match [previous, new, stored].map(|s| s.is_valid(period)) {
                // Only a new calculation makes a stale result valid again.
                [false, true, true] => Some(true),
                // Whoever replaces a result with the same one has changed nothing.
                [true, true, _] if previous.seats(period) == new.seats(period) => Some(false),
                _ => None,
            },
            (false, false) => None,
        }
    }
}

/// The caller has to know what gets lost.
fn check_replaced(
    expected: &Snapshot,
    period: &Period,
    deleted: usize,
    order: &AllocationOrder,
) -> Result<()> {
    let replaced = match (&order.replaces, expected.has_result(&period.id)) {
        (None, false) => return Ok(()),
        (None, true) => {
            let message = "Für diese Periode ist schon eine Verteilung gespeichert. Es wurde nichts gestartet. Ersetzen kann sie nur replace_allocation.";
            return Err(Error::new("result_exists", message).at("period_id").into());
        }
        (Some(_), false) => {
            let message = "Für diese Periode ist keine Verteilung gespeichert. Dafür ist start_allocation da. Es wurde nichts gestartet.";
            return Err(Error::new("no_result", message).at("period_id").into());
        }
        (Some(replaced), true) => replaced,
    };
    let allocations = expected.allocations_in(&period.id);
    let wrong = if replaced.period_name.trim() != period.name.trim() {
        Some((
            "period_name",
            format!("Die Periode heißt „{}“.", period.name),
        ))
    } else if replaced.allocations != allocations {
        let message = format!("Gespeicherte Zuteilungen der Periode: {allocations}.");
        Some(("expected_allocations", message))
    } else if replaced.deleted_students != deleted {
        let message = format!("Schüler, die mit dem Ergebnis gelöscht würden: {deleted}.");
        Some(("expected_deleted_students", message))
    } else {
        None
    };
    match wrong {
        None => Ok(()),
        Some((field, message)) => {
            let message = format!("{message} Die Angabe weicht ab; es wurde nichts gestartet.");
            Err(Error::new("invalid", &message).at(field).into())
        }
    }
}

const CHANGED_MEANWHILE: &str = "Die Planung wurde während der Berechnung geändert. Das neue Ergebnis passt nicht mehr dazu und wurde verworfen; gespeichert wurde nichts.";
const RESULT_NOT_SAVED: &str = "Das Ergebnis ließ sich nicht speichern, die Planung ist unverändert. Prüfen Sie, ob auf dem Datenträger noch Platz ist und ob Sie im Datenordner schreiben dürfen.";
const NOT_COMPLETED: &str = "Das Speichern ließ sich nicht abschließen. Das neue Ergebnis ist nicht gespeichert. Prüfen Sie, ob auf dem Datenträger noch Platz ist und ob Sie im Datenordner schreiben dürfen.";
const UNCLEAR: &str = "Ob das Ergebnis gespeichert wurde, ist unklar. Bitte noch einmal nachsehen.";

#[cfg(test)]
#[path = "allocation_tests.rs"]
mod tests;
