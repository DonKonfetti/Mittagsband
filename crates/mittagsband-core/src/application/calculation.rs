use super::{Error, Service, invalid};
use crate::{
    config::{self, Config},
    context::Context,
    domain::{AllocationRun, OBJECTIVE_POLICY},
    feasibility,
    model::Wish,
    optimization, solver,
    store::Snapshot,
    validation::Eligibility,
};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WishChoice {
    pub offer_id: String,
    pub course_name: String,
    pub variant: String,
    pub eligible: bool,
    pub reason: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WishOptions {
    pub choices: Vec<WishChoice>,
    pub wishes: Vec<Wish>,
    pub max_wishes: i64,
}

/// Check the data and that the period can be calculated at all.
fn require_calculable(ctx: &Context, snapshot: &Snapshot, period: &str) -> Result<()> {
    snapshot.validate(ctx).map_err(invalid)?;
    if !snapshot.input.periods.iter().any(|p| p.id == period) {
        return Err(Error::new("not_found", "Periode nicht gefunden.").into());
    }
    if !snapshot.input.days.iter().any(|d| d.period_id == period) {
        return Err(Error::new("invalid", "Für diese Periode fehlt ein Veranstaltungstag.").into());
    }
    Ok(())
}

impl Service {
    pub fn analyze(
        &self,
        ctx: &Context,
        period: &str,
        seconds: i64,
    ) -> Result<feasibility::Report> {
        let calculation = ctx.with_timeout(budget_duration(seconds)?);
        let snapshot = self.snapshot(&calculation)?;
        analyze_snapshot(&calculation, &snapshot, period)
    }
    pub fn wish_choices(
        &self,
        ctx: &Context,
        snapshot: &Snapshot,
        student: &str,
        day: &str,
    ) -> Result<WishOptions> {
        snapshot.validate(ctx).map_err(invalid)?;
        let input = &snapshot.input;
        let missing = || {
            Error::new(
                "not_found",
                "Schülerteilnahme oder Veranstaltungstag nicht gefunden.",
            )
        };
        let period = (input.days.iter())
            .find(|d| d.id == day)
            .and_then(|d| input.periods.iter().find(|p| p.id == d.period_id))
            .ok_or_else(missing)?;
        if !(input.participations.iter())
            .any(|p| p.student_id == student && p.period_id == period.id)
        {
            return Err(missing().into());
        }
        let eligibility = Eligibility::new(input);
        let choices = (input.offers.iter())
            .filter(|o| o.day_id == day)
            .map(|offer| {
                let reason = eligibility.reason(student, offer);
                let course = input.courses.iter().find(|c| c.id == offer.course_id);
                WishChoice {
                    offer_id: offer.id.clone(),
                    course_name: course.map(|c| c.name.clone()).unwrap_or_default(),
                    variant: offer.variant.clone(),
                    eligible: reason.is_empty(),
                    reason,
                }
            })
            .collect();
        let mut wishes: Vec<_> = (input.wishes.iter())
            .filter(|w| w.student_id == student && w.day_id == day)
            .cloned()
            .collect();
        wishes.sort_by_key(|w| w.priority);
        Ok(WishOptions {
            choices,
            wishes,
            max_wishes: period.max_wishes,
        })
    }
    pub fn allocate(
        &self,
        ctx: &Context,
        expected: &Snapshot,
        period: &str,
        seconds: i64,
        solver_path: &str,
    ) -> Result<Snapshot> {
        self.allocate_with_backend(
            ctx,
            expected,
            period,
            seconds,
            &LocalBackend {
                directory: self.directory.clone(),
                path: solver_path.into(),
            },
        )
    }
    pub fn allocate_with_backend(
        &self,
        ctx: &Context,
        expected: &Snapshot,
        period: &str,
        seconds: i64,
        backend: &dyn optimization::Backend,
    ) -> Result<Snapshot> {
        self.allocate_deleting(ctx, expected, period, seconds, backend, &[])
    }
    /// Like [`Self::allocate_with_backend`], but also delete students that only the replaced
    /// run referred to, see [`Snapshot::students_only_in_run`]. The caller must have announced this.
    pub fn allocate_deleting(
        &self,
        ctx: &Context,
        expected: &Snapshot,
        period: &str,
        seconds: i64,
        backend: &dyn optimization::Backend,
        deleted_students: &[String],
    ) -> Result<Snapshot> {
        let calculation = ctx.with_timeout(budget_duration(seconds)?);
        let db = self.open(&calculation)?;
        let _lock = super::acquire_allocation_lock(&self.db_path)?;
        let current = db.export(&calculation)?;
        if current != *expected {
            return Err(Error::new(
                "conflict",
                "Daten wurden geändert; Verteilung erneut starten.",
            )
            .into());
        }
        require_calculable(&calculation, &current, period)?;
        let history: Vec<_> = current.valid_results().cloned().collect();
        let result = optimization::run(&calculation, &current.input, &history, period, backend)?;
        let configuration = current
            .input
            .periods
            .iter()
            .find(|p| p.id == period)
            .ok_or_else(|| Error::new("not_found", "Periode nicht gefunden."))?;
        let run = AllocationRun {
            objective_policy: OBJECTIVE_POLICY.into(),
            period_id: period.into(),
            result_state: "valid".into(),
            max_wishes: configuration.max_wishes,
            scores: configuration.scores.clone(),
            status: result.status,
            timed_out: result.timed_out,
            proven_stages: result.proven_stages,
            stage_statuses: result.stage_statuses,
            value: result.value,
            history: result.history,
        };
        db.save_allocation(
            ctx,
            &current,
            &run,
            &result.allocations,
            &result.period_results,
            deleted_students,
        )?;
        // The result is saved already, so a late cancellation must not hide it.
        db.export(&Context::background().with_timeout(Duration::from_secs(5)))
    }
}

fn analyze_snapshot(
    ctx: &Context,
    snapshot: &Snapshot,
    period: &str,
) -> Result<feasibility::Report> {
    require_calculable(ctx, snapshot, period)?;
    let problem = feasibility::build(ctx, &snapshot.input, period)?;
    feasibility::check(ctx, &problem)
}

pub struct LocalBackend {
    pub directory: PathBuf,
    pub path: PathBuf,
}
impl optimization::Backend for LocalBackend {
    fn solve(
        &self,
        ctx: &Context,
        request: &optimization::Request,
    ) -> Result<optimization::Solution> {
        let path = if !self.path.as_os_str().is_empty() {
            self.path.clone()
        } else {
            solver::Provider::new(self.directory.clone()).installed()?.ok_or_else(|| Error::new("solver_missing", "HiGHS fehlt; zuerst solver install ausführen und dem Download ausdrücklich zustimmen"))?
        };
        optimization::Highs { path }.solve(ctx, request)
    }
}

fn budget_duration(seconds: i64) -> Result<Duration> {
    config::budget(seconds).map_err(|cause| {
        cause.context(Error::new(
            "invalid",
            "Zeitbudget muss eine gültige positive Sekundenzahl sein.",
        ))
    })
}

pub fn solver_status(dir: &Path, cfg: &Config) -> Result<Option<PathBuf>> {
    if !cfg.solver_path.is_empty() {
        let path = PathBuf::from(&cfg.solver_path);
        if !path.is_file() {
            bail!("konfigurierter Solverpfad ungültig: {}", path.display());
        }
        return Ok(Some(path));
    }
    solver::Provider::new(dir.to_path_buf()).installed()
}
