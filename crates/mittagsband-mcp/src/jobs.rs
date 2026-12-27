//! Verteilungen im Hintergrund. Sie liegen nur im Speicher dieses Programms; höchstens eine läuft.
//!
//! Ein Auftrag endet immer in genau einem Zustand, und den bestimmt der gespeicherte Stand: Was
//! gespeichert ist, heißt nie abgebrochen oder fehlgeschlagen, auch wenn der Abbruch dazwischenkam.
use crate::plans::{Plans, lock};
use anyhow::Result;
use mittagsband_core::{
    application::{
        AllocationOrder, CalculatedAllocation, Error, PeriodName, PreparedAllocation,
        SavedAllocation, Service, describe, new_id,
    },
    context::{Cancelled, Context},
    journal,
    optimization::Backend,
};
use serde::Serialize;
use std::{
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, PoisonError},
    time::{Duration, Instant},
};

/// Frühere Aufträge bleiben abrufbar; ein weiterer verdrängt den ältesten.
const LIMIT: usize = 20;
/// So oft prüft eine wartende Abfrage, ob der Agent sie abgebrochen hat.
const TICK: Duration = Duration::from_millis(50);
/// So heißt die Berechnung im Betriebsprotokoll.
const NAME: &str = "allocation";

pub type Solver = Arc<dyn Backend + Send + Sync>;

pub struct Jobs {
    state: Mutex<State>,
    solver: Solver,
}

#[derive(Default)]
struct State {
    jobs: VecDeque<Arc<Job>>,
    /// Die Verbindung endet; nichts Neues beginnt.
    closed: bool,
}

pub struct Job {
    id: String,
    order: AllocationOrder,
    period: PeriodName,
    seconds: i64,
    backup: Option<PathBuf>,
    later_results: Vec<PeriodName>,
    started: Instant,
    ctx: Context,
    /// Fehlt, solange der Auftrag läuft.
    end: Mutex<Option<End>>,
    ended: Condvar,
}

struct End {
    after: Duration,
    outcome: Outcome,
}

#[derive(Clone)]
enum Outcome {
    Saved(SavedAllocation),
    Canceled,
    Failed(Error),
    /// Jede weitere Abfrage versucht, den Ausgang festzustellen, solange das Ergebnis noch da ist.
    Unclear(Option<Box<CalculatedAllocation>>, Error),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Running,
    Canceling,
    Saved,
    Canceled,
    Failed,
    Unclear,
}

/// Stand eines Auftrags; nennt keine Schüler.
#[derive(Serialize)]
pub struct View {
    pub job_id: String,
    pub status: Status,
    #[serde(flatten)]
    period: PeriodName,
    elapsed_seconds: u64,
    time_budget_seconds: i64,
    #[serde(skip)]
    pub cancel_requested: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    backup: Option<String>,
    /// Nur solange noch nicht feststeht, welche davon veralten.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    later_results: Vec<PeriodName>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<SavedAllocation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Error>,
}

/// Verweis auf den laufenden Auftrag, falls der Agent die Kennung nicht mehr kennt.
#[derive(Serialize)]
pub struct Running {
    job_id: String,
    #[serde(flatten)]
    period: PeriodName,
}

impl Jobs {
    pub fn new(solver: Solver) -> Self {
        Self {
            state: Mutex::default(),
            solver,
        }
    }

    /// Startet die Verteilung. Kommt derselbe Auftrag noch einmal, weil eine Antwort verloren ging,
    /// liefert er den schon gestarteten, solange dieser läuft oder sein Ergebnis gespeichert ist.
    pub fn start(
        &self,
        service: &Arc<Service>,
        plans: &Arc<Plans>,
        ctx: &Context,
        order: AllocationOrder,
    ) -> Result<View> {
        // Auch die Sicherung ist ein Speichern, und zwei Starts dürfen sich nicht überholen.
        let _writing = plans.write(ctx)?;
        let known = self.latest(|job| job.order == order);
        if let Some(running) = self.latest(Job::is_running) {
            if running.order == order && !running.ctx.is_cancelled() {
                return Ok(running.view());
            }
            let message = "Es läuft schon eine Verteilung oder sie wird gerade abgebrochen. Es wurde nichts gestartet.";
            let error = Error::new("allocation_running", message);
            return Err(error.about("job_id", running.id.clone()).into());
        }
        // Gleicht das neue Ergebnis dem ersetzten, passt derselbe Auftrag auch danach noch zum Stand.
        if let Some(job) = &known {
            job.settle(service);
            let view = job.view();
            if view.result.as_ref().is_some_and(|r| r.unchanged) {
                return Ok(view);
            }
        }
        let prepared = match service.prepare_allocation(ctx, &order) {
            Err(error) if describe(&error).code == "conflict" => {
                // Der Stand hat sich geändert, vielleicht durch genau diesen Auftrag.
                let Some(job) = known else { return Err(error) };
                job.settle(service);
                let view = job.view();
                return match view.status {
                    Status::Saved | Status::Unclear => Ok(view),
                    _ => Err(error),
                };
            }
            prepared => prepared?,
        };
        self.settle_all(service);
        // Nach einem Abbruch dieses Aufrufs wüsste niemand von dem Auftrag.
        ctx.check()?;
        let job = Arc::new(Job {
            id: format!("job_{}", &new_id()?[..12]),
            order,
            period: prepared.period().clone(),
            seconds: prepared.seconds(),
            backup: prepared.backup().cloned(),
            later_results: prepared.later_results().to_vec(),
            started: Instant::now(),
            ctx: Context::background(),
            end: Mutex::default(),
            ended: Condvar::new(),
        });
        let work = {
            let (job, solver) = (job.clone(), self.solver.clone());
            let (service, plans) = (service.clone(), plans.clone());
            move || job.run(&service, &plans, prepared, &*solver)
        };
        let mut state = lock(&self.state);
        if state.closed {
            return Err(Cancelled.into());
        }
        std::thread::Builder::new()
            .name("verteilung".into())
            .spawn(work)?;
        while state.jobs.len() >= LIMIT {
            state.jobs.pop_front();
        }
        state.jobs.push_back(job.clone());
        drop(state);
        Ok(job.view())
    }

    /// Wartet höchstens `patience` auf das Ende. Der Abbruch dieser Abfrage lässt den Auftrag
    /// weiterlaufen.
    pub fn get(
        &self,
        service: &Service,
        ctx: &Context,
        id: &str,
        patience: Duration,
    ) -> Result<View> {
        let job = self.find(id)?;
        job.wait(ctx, patience)?;
        job.settle(service);
        Ok(job.view())
    }

    pub fn cancel(&self, id: &str) -> Result<()> {
        self.find(id)?.ctx.cancel();
        Ok(())
    }

    pub fn running(&self) -> Option<Running> {
        let job = self.latest(Job::is_running)?;
        Some(Running {
            job_id: job.id.clone(),
            period: job.period.clone(),
        })
    }

    /// Die Verbindung endet: abbrechen, was läuft, und nichts Neues beginnen.
    pub fn close(&self) {
        let mut state = lock(&self.state);
        state.closed = true;
        state.jobs.iter().for_each(|job| job.ctx.cancel());
    }

    /// Lässt den Solver aufhören, aber wartet nicht ewig auf ihn; mit dem Programm endet auch er.
    pub fn wait(&self, patience: Duration) {
        if let Some(job) = self.latest(Job::is_running) {
            let _ = job.wait(&Context::background(), patience);
        }
    }

    fn latest(&self, wanted: impl Fn(&Job) -> bool) -> Option<Arc<Job>> {
        let state = lock(&self.state);
        state.jobs.iter().rev().find(|job| wanted(job)).cloned()
    }

    /// Danach kann ein neuer Auftrag dasselbe Ergebnis speichern; es zählt nie für einen früheren.
    fn settle_all(&self, service: &Service) {
        let jobs: Vec<_> = lock(&self.state).jobs.iter().cloned().collect();
        for job in jobs {
            job.settle(service);
            if let Some(Outcome::Unclear(calculated, _)) =
                lock(&job.end).as_mut().map(|end| &mut end.outcome)
            {
                *calculated = None;
            }
        }
    }

    fn find(&self, id: &str) -> Result<Arc<Job>> {
        self.latest(|job| job.id == id.trim()).ok_or_else(|| {
            let message = "Diese Verteilung ist nicht bekannt. Der Server merkt sich die letzten 20 und nur bis zu seinem Neustart.";
            Error::new("job_unknown", message).at("job_id").into()
        })
    }
}

impl Job {
    fn is_running(&self) -> bool {
        lock(&self.end).is_none()
    }

    fn run(
        &self,
        service: &Service,
        plans: &Plans,
        prepared: PreparedAllocation,
        solver: &dyn Backend,
    ) {
        let calculated = shielded(|| service.calculate_allocation(&self.ctx, &prepared, solver));
        let calculated = calculated.unwrap_or_else(|| {
            let message = "Die Berechnung ist unerwartet abgebrochen. Es wurde nichts gespeichert.";
            Err(Error::new("internal", message).into())
        });
        let calculated = match calculated {
            Ok(calculated) => calculated,
            Err(error) => {
                drop(prepared);
                return self.finish(Err(error), None);
            }
        };
        // Bis der Ausgang feststeht, speichert hier niemand sonst, und das Programm endet nicht.
        let writing = plans.write(&self.ctx);
        let saved = match &writing {
            Err(_) => Err(Cancelled.into()),
            Ok(_) => shielded(|| service.save_allocation(&self.ctx, &calculated)).unwrap_or_else(
                || {
                    let message = "Das Speichern ist unerwartet abgebrochen. Ob das Ergebnis gespeichert wurde, ist unklar.";
                    Err(Error::new("unclear", message).into())
                },
            ),
        };
        // Wer das Ende sieht, darf sofort die nächste Verteilung starten.
        drop(prepared);
        self.finish(saved, Some(calculated));
        drop(writing);
    }

    fn finish(&self, result: Result<SavedAllocation>, calculated: Option<CalculatedAllocation>) {
        journal::finished(NAME, self.started, &result);
        let outcome = self.outcome(result, calculated);
        *lock(&self.end) = Some(End {
            after: self.started.elapsed(),
            outcome,
        });
        self.ended.notify_all();
    }

    fn outcome(
        &self,
        result: Result<SavedAllocation>,
        calculated: Option<CalculatedAllocation>,
    ) -> Outcome {
        let error = match result {
            Ok(saved) => return Outcome::Saved(saved),
            Err(error) => describe(&error),
        };
        if error.code == "unclear" {
            Outcome::Unclear(calculated.map(Box::new), error)
        } else if self.ctx.is_cancelled() {
            // Gespeichert ist nichts. Welcher Schritt den Abbruch bemerkt hat, ist gleichgültig.
            Outcome::Canceled
        } else {
            Outcome::Failed(error)
        }
    }

    /// Stellt einen unklaren Ausgang fest, wenn das inzwischen geht.
    fn settle(&self, service: &Service) {
        let (calculated, error) = match lock(&self.end).as_ref().map(|end| &end.outcome) {
            Some(Outcome::Unclear(Some(calculated), error)) => (calculated.clone(), error.clone()),
            _ => return,
        };
        // Ohne die Sperre: Das Lesen kann dauern.
        let result = service.settle_allocation(&calculated, error.into());
        let outcome = self.outcome(result, Some(*calculated));
        // Inzwischen kann ein neuer Auftrag begonnen haben; dann gilt, was vorher feststand.
        if let Some(end) = lock(&self.end).as_mut()
            && matches!(end.outcome, Outcome::Unclear(Some(_), _))
        {
            end.outcome = outcome;
        }
    }

    fn wait(&self, ctx: &Context, patience: Duration) -> Result<()> {
        let until = Instant::now() + patience;
        let mut end = lock(&self.end);
        while end.is_none() {
            ctx.check()?;
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let waited = self.ended.wait_timeout(end, left.min(TICK));
            end = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        Ok(())
    }

    fn view(&self) -> View {
        let end = lock(&self.end);
        let cancel_requested = self.ctx.is_cancelled();
        let (status, result, error) = match end.as_ref().map(|end| &end.outcome) {
            None if cancel_requested => (Status::Canceling, None, None),
            None => (Status::Running, None, None),
            Some(Outcome::Saved(saved)) => (Status::Saved, Some(saved.clone()), None),
            Some(Outcome::Canceled) => (Status::Canceled, None, None),
            Some(Outcome::Failed(error)) => (Status::Failed, None, Some(error.clone())),
            Some(Outcome::Unclear(_, error)) => (Status::Unclear, None, Some(error.clone())),
        };
        let elapsed = end
            .as_ref()
            .map_or_else(|| self.started.elapsed(), |e| e.after);
        View {
            job_id: self.id.clone(),
            status,
            period: self.period.clone(),
            elapsed_seconds: elapsed.as_secs(),
            time_budget_seconds: self.seconds,
            cancel_requested,
            backup: self.backup.as_ref().map(|path| path.display().to_string()),
            later_results: if end.is_none() {
                self.later_results.clone()
            } else {
                vec![]
            },
            result,
            error,
        }
    }
}

/// `None` nach einem Absturz; den Ort hält der Panic-Hook fest.
fn shielded<T>(work: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(work)).ok()
}

#[cfg(test)]
#[path = "jobs_tests.rs"]
mod tests;
