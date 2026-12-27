//! Geprüfte Änderungen zwischen Vorschau und Übernahme. Sie liegen nur im Speicher dieses
//! Programms und sind nach einem Neustart unbekannt.
use anyhow::Result;
use mittagsband_core::{
    application::{Applied, Error, Plan, Service, describe, new_id},
    context::{Cancelled, Context},
    journal,
    store::Losses,
};
use std::{
    collections::{HashSet, VecDeque},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, TryLockError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// So lange bleibt ein Plan gültig.
pub const LIFETIME: Duration = Duration::from_secs(30 * 60);
/// Ein weiterer verdrängt den ältesten.
const LIMIT: usize = 8;
/// So viele Ergebnisse bleiben abrufbar, falls eine Antwort verloren ging.
const SAVED: usize = 100;

pub struct Plans {
    open: Mutex<VecDeque<Open>>,
    saved: Mutex<VecDeque<(String, Applied)>>,
    /// Jede in diesem Programmlauf vergebene Kennung.
    given: Mutex<HashSet<String>>,
    /// Hält, wer gerade schreibt.
    writing: Mutex<()>,
    closed: AtomicBool,
    lifetime: Duration,
}

struct Open {
    id: String,
    made: Instant,
    plan: Arc<Plan>,
}

/// Was unter einer Kennung bekannt ist.
pub enum Known {
    Open(Arc<Plan>, Duration),
    Saved(Applied),
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Plans {
    pub fn new(lifetime: Duration) -> Self {
        Self {
            open: Mutex::default(),
            saved: Mutex::default(),
            given: Mutex::default(),
            writing: Mutex::default(),
            closed: AtomicBool::new(false),
            lifetime,
        }
    }

    pub fn lifetime(&self) -> Duration {
        self.lifetime
    }

    /// Die Kennung ist kurz genug, um sie abzuschreiben, und zufällig, damit keine eines früheren
    /// Programmlaufs zu einem anderen Plan passt. Keine wird zweimal vergeben.
    pub fn add(&self, plan: Plan) -> Result<(String, Arc<Plan>)> {
        self.add_as(plan, || Ok(format!("plan_{}", &new_id()?[..12])))
    }

    fn add_as(
        &self,
        plan: Plan,
        mut next: impl FnMut() -> Result<String>,
    ) -> Result<(String, Arc<Plan>)> {
        let plan = Arc::new(plan);
        let mut open = self.open();
        let id = loop {
            let id = next()?;
            if lock(&self.given).insert(id.clone()) {
                break id;
            }
        };
        while open.len() >= LIMIT {
            open.pop_front();
        }
        open.push_back(Open {
            id: id.clone(),
            made: Instant::now(),
            plan: plan.clone(),
        });
        Ok((id, plan))
    }

    pub fn get(&self, id: &str) -> Result<Known> {
        let id = id.trim();
        if let Some((_, applied)) = lock(&self.saved).iter().find(|(known, _)| known == id) {
            return Ok(Known::Saved(applied.clone()));
        }
        let open = self.open();
        let found = open.iter().find(|known| known.id == id).ok_or_else(|| {
            let message = format!(
                "Dieser Plan ist nicht bekannt. Ein Plan gilt {} Minuten und nur bis zum Neustart des Servers; es gibt höchstens {LIMIT} zugleich. Dieser Aufruf hat nichts gespeichert.",
                self.lifetime.as_secs().div_ceil(60)
            );
            Error::new("plan_unknown", &message).at("plan_id")
        })?;
        let left = self.lifetime.saturating_sub(found.made.elapsed());
        Ok(Known::Open(found.plan.clone(), left))
    }

    /// Speichert den Plan, wenn die Angaben des Aufrufs zu ihm passen. `losses` nennt nur, wer
    /// ausdrücklich Datenverlust übernimmt.
    pub fn apply(
        &self,
        service: &Service,
        ctx: &Context,
        id: &str,
        summary: &str,
        losses: Option<Losses>,
    ) -> Result<Applied> {
        let _writing = self.write(ctx)?;
        let plan = match self.get(id)? {
            Known::Open(plan, _) => plan,
            Known::Saved(applied) => return Ok(applied),
        };
        check(&plan, summary, losses)?;
        // Eine Sicherung kann die erste Planung in diesem Ordner sein.
        journal::allow();
        let result = service.apply_plan(ctx, &plan);
        match &result {
            Ok(applied) => {
                let mut saved = lock(&self.saved);
                if saved.len() >= SAVED {
                    saved.pop_front();
                }
                saved.push_back((id.trim().into(), applied.clone()));
            }
            // Der Stand kommt nicht zurück; der Plan passt nie wieder.
            Err(error) if describe(error).code == "conflict" => {}
            Err(_) => return result,
        }
        self.open().retain(|known| known.id != id.trim());
        result
    }

    /// Nur ein Vorgang schreibt; weitere warten, bis sie abgebrochen werden.
    pub fn write(&self, ctx: &Context) -> Result<MutexGuard<'_, ()>> {
        loop {
            let writing = match self.writing.try_lock() {
                Ok(writing) => Some(writing),
                Err(TryLockError::Poisoned(writing)) => Some(writing.into_inner()),
                Err(TryLockError::WouldBlock) => None,
            };
            if self.closed.load(Ordering::Relaxed) {
                return Err(Cancelled.into());
            }
            ctx.check()?;
            if let Some(writing) = writing {
                return Ok(writing);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Lässt vor dem Programmende ein begonnenes Speichern zu Ende gehen, aber kein neues beginnen.
    pub fn close(&self, patience: Duration) {
        self.closed.store(true, Ordering::Relaxed);
        let end = Instant::now() + patience;
        let busy = || matches!(self.writing.try_lock(), Err(TryLockError::WouldBlock));
        while busy() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[cfg(test)]
    pub fn is_writing(&self) -> bool {
        matches!(self.writing.try_lock(), Err(TryLockError::WouldBlock))
    }

    fn open(&self) -> MutexGuard<'_, VecDeque<Open>> {
        let mut open = lock(&self.open);
        open.retain(|known| known.made.elapsed() < self.lifetime);
        open
    }
}

fn check(plan: &Plan, summary: &str, losses: Option<Losses>) -> Result<()> {
    match losses {
        None if plan.is_destructive() => {
            let message = "Dieser Plan entfernt oder ersetzt vorhandene Daten. Dafür ist apply_destructive_plan da. Es wurde nichts gespeichert.";
            return Err(Error::new("data_loss", message).at("plan_id").into());
        }
        Some(_) if !plan.is_destructive() => {
            let message = "Dieser Plan entfernt keine Daten. Dafür ist apply_plan da. Es wurde nichts gespeichert.";
            return Err(Error::new("no_data_loss", message).at("plan_id").into());
        }
        _ => {}
    }
    if summary.trim() != plan.summary() {
        let message = format!(
            "Die Zusammenfassung weicht vom Plan ab. Es wurde nichts gespeichert. Der Plan lautet: {}",
            plan.summary()
        );
        return Err(Error::new("invalid", &message).at("summary").into());
    }
    if let Some(losses) = losses
        && losses != plan.losses()
    {
        let message = format!(
            "Die Verlustzahlen weichen vom Plan ab. Es wurde nichts gespeichert. Der Plan nennt: {}",
            serde_json::to_string(&plan.losses())?
        );
        let error = Error::new("invalid", &message).at("expected_losses");
        return Err(error.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mittagsband_core::application::Operation;

    struct Fixture {
        _directory: tempfile::TempDir,
        service: Service,
        plans: Plans,
    }

    impl Fixture {
        fn new(lifetime: Duration) -> Self {
            let directory = tempfile::tempdir().unwrap();
            let service = Service::new(directory.path(), None);
            service.create_plan(&Context::background()).unwrap();
            Self {
                _directory: directory,
                service,
                plans: Plans::new(lifetime),
            }
        }
        fn revision(&self) -> String {
            let overview = self.service.overview(&Context::background());
            overview.unwrap().revision.unwrap()
        }
        fn plan(&self, year: i16, delete: bool) -> (String, Arc<Plan>) {
            self.plans.add(self.prepare(year, delete)).unwrap()
        }
        fn prepare(&self, year: i16, delete: bool) -> Plan {
            use mittagsband_core::application::{CreateSchoolYear, DeleteSchoolYear};
            let operation: Operation = if delete {
                DeleteSchoolYear { start_year: year }.into()
            } else {
                let start_year = year;
                CreateSchoolYear {
                    start_year,
                    ..CreateSchoolYear::default()
                }
                .into()
            };
            let ctx = Context::background();
            let plan = self
                .service
                .plan_changes(&ctx, &self.revision(), &[operation]);
            plan.unwrap()
        }
        fn apply(&self, id: &str, summary: &str, losses: Option<Losses>) -> Result<Applied> {
            let ctx = Context::background();
            (self.plans).apply(&self.service, &ctx, id, summary, losses)
        }
    }

    fn code<T>(result: Result<T>) -> (String, String) {
        let error = describe(&result.err().expect("Fehler erwartet"));
        (error.code, error.field.unwrap_or_default())
    }
    fn is(code: &str, field: &str) -> (String, String) {
        (code.into(), field.into())
    }

    #[test]
    fn only_the_shown_plan_is_saved_and_only_once() {
        let f = Fixture::new(LIFETIME);
        let (id, plan) = f.plan(2026, false);
        let start = f.revision();
        let none = Some(Losses::default());
        for (summary, losses, expected) in [
            (plan.summary(), none, is("no_data_loss", "plan_id")),
            ("Neu: 1 Schuljahr", None, is("invalid", "summary")),
            ("", None, is("invalid", "summary")),
        ] {
            assert_eq!(code(f.apply(&id, summary, losses)), expected);
        }
        assert_eq!(
            code(f.apply("plan_x", "", None)),
            is("plan_unknown", "plan_id")
        );
        assert_eq!(f.revision(), start);
        let first = f.apply(&id, plan.summary(), None).unwrap();
        assert_eq!(first.revision, Some(f.revision()));
        // Auch nachdem der Stand sich weiter geändert hat.
        let (next, plan) = f.plan(2027, false);
        f.apply(&next, plan.summary(), None).unwrap();
        let now = f.revision();
        assert_eq!(f.apply(&id, "", None).unwrap().revision, first.revision);
        assert!(matches!(f.plans.get(&id), Ok(Known::Saved(_))));
        assert_eq!(f.revision(), now);
    }

    #[test]
    fn losses_need_their_own_tool_and_the_right_numbers() {
        let f = Fixture::new(LIFETIME);
        let (id, plan) = f.plan(2026, false);
        f.apply(&id, plan.summary(), None).unwrap();
        let start = f.revision();
        let (id, plan) = f.plan(2026, true);
        let losses = plan.losses();
        assert_eq!(losses.school_years, 1);
        let wrong = Losses {
            students: 1,
            ..losses
        };
        for (losses, expected) in [
            (None, is("data_loss", "plan_id")),
            (Some(Losses::default()), is("invalid", "expected_losses")),
            (Some(wrong), is("invalid", "expected_losses")),
        ] {
            assert_eq!(code(f.apply(&id, plan.summary(), losses)), expected);
        }
        assert_eq!(f.revision(), start);
        let applied = f.apply(&id, plan.summary(), Some(losses)).unwrap();
        assert!(applied.backup.is_some());
    }

    #[test]
    fn no_plan_gets_a_known_id() {
        let f = Fixture::new(LIFETIME);
        let (saved, plan) = f.plan(2026, false);
        f.apply(&saved, plan.summary(), None).unwrap();
        let (open, _) = f.plan(2027, false);
        let mut ids = [saved, open.clone(), "plan_neu".into()].into_iter();
        let next = || Ok(ids.next().unwrap());
        let (id, _) = f.plans.add_as(f.prepare(2028, false), next).unwrap();
        assert_eq!(id, "plan_neu");
        assert!(f.plans.get(&open).is_ok());
    }

    #[test]
    fn plans_expire_and_make_room() {
        let f = Fixture::new(LIFETIME);
        let ids: Vec<_> = (0..=LIMIT).map(|_| f.plan(2026, false).0).collect();
        assert_eq!(code(f.plans.get(&ids[0])).0, "plan_unknown");
        assert!(ids[1..].iter().all(|id| f.plans.get(id).is_ok()));

        let f = Fixture::new(Duration::ZERO);
        let (id, plan) = f.plan(2026, false);
        assert_eq!(code(f.apply(&id, plan.summary(), None)).0, "plan_unknown");
    }

    #[test]
    fn a_plan_that_no_longer_fits_is_gone() {
        let f = Fixture::new(LIFETIME);
        let (first, plan) = f.plan(2026, false);
        let (second, other) = f.plan(2027, false);
        f.apply(&first, plan.summary(), None).unwrap();
        assert_eq!(code(f.apply(&second, other.summary(), None)).0, "conflict");
        assert_eq!(code(f.plans.get(&second)).0, "plan_unknown");
    }

    #[test]
    fn the_end_waits_for_a_save_and_allows_no_other() {
        let f = Fixture::new(LIFETIME);
        let (id, plan) = f.plan(2026, false);
        let writing = f.plans.write(&Context::background()).unwrap();
        let started = Instant::now();
        f.plans.close(Duration::from_millis(50));
        assert!(started.elapsed() >= Duration::from_millis(50));
        drop(writing);
        f.plans.close(Duration::from_secs(60));
        assert!(started.elapsed() < Duration::from_secs(30));
        assert_eq!(code(f.apply(&id, plan.summary(), None)).0, "canceled");
    }
}
