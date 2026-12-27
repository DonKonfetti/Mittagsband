//! Jeder Zeitpunkt eines Auftrags mit jedem Ereignis, das dann eintreten kann. Die Zeilen stehen im
//! Konzept unter „Lange Berechnungen“.
//!
//! | | vor dem Speichern | währenddessen | danach |
//! | --- | --- | --- | --- |
//! | `cancel_job` | abgebrochen | ganz alt oder ganz neu, richtig gemeldet | gespeichert |
//! | Verbindungsende | abgebrochen | ebenso | gespeichert |
//! | Zeitlimit | gespeichert | gespeichert | gespeichert |
//! | Fremde Änderung | `conflict` | `conflict` | gespeichert |
//! | Fehler | fehlgeschlagen | fehlgeschlagen oder unklar | gespeichert |
use super::*;
use mittagsband_core::{
    application::{Current, revision},
    context::DeadlineExceeded,
    optimization::{Highs, Model, Request, Row, Solution, Term},
    store::{self, Snapshot},
};
use std::sync::atomic::{AtomicBool, Ordering};

const LONG: Duration = Duration::from_secs(20);
const PERIODS: &[u8] = include_bytes!("../../../examples/two-periods.json");

/// Rechnet, bis der Test es erlaubt.
#[derive(Default)]
struct Gate {
    reached: AtomicBool,
    open: AtomicBool,
    /// Bemerkt einen Abbruch erst am nächsten Prüfpunkt, also mit `open`.
    slow: bool,
    failure: Option<fn() -> Result<Solution>>,
}

impl Backend for Gate {
    fn solve(&self, ctx: &Context, _: &Request) -> Result<Solution> {
        self.reached.store(true, Ordering::SeqCst);
        while !self.open.load(Ordering::SeqCst) {
            if !self.slow {
                ctx.check()?;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        if let Some(failure) = self.failure {
            return failure();
        }
        // Wie HiGHS nach Ablauf der Zeit; die erste vollständige Verteilung gilt.
        Ok(Solution {
            status: "Time limit reached".into(),
            ..Solution::default()
        })
    }
}

struct Fixture {
    _directory: tempfile::TempDir,
    service: Arc<Service>,
    plans: Arc<Plans>,
    jobs: Jobs,
    gate: Arc<Gate>,
    before: Snapshot,
}

fn ctx() -> Context {
    Context::background()
}

fn until(what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + LONG;
    while !done() {
        assert!(Instant::now() < end, "Nicht eingetreten: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn code<T>(result: Result<T>) -> String {
    describe(&result.err().expect("Fehler erwartet")).code
}

impl Fixture {
    fn new(gate: Gate) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let service = Service::new(directory.path(), None);
        let backup = store::decode_backup(&ctx(), PERIODS).unwrap();
        service
            .restore_beside(&ctx(), &Current::Missing, &backup)
            .unwrap();
        let gate = Arc::new(gate);
        Self {
            _directory: directory,
            before: service.snapshot(&ctx()).unwrap(),
            service: Arc::new(service),
            plans: Arc::new(Plans::new(crate::plans::LIFETIME)),
            jobs: Jobs::new(gate.clone()),
            gate,
        }
    }
    fn stored(&self) -> Snapshot {
        self.service.snapshot(&ctx()).unwrap()
    }
    fn order(&self, seconds: i64) -> AllocationOrder {
        AllocationOrder {
            base_revision: revision(&self.before).unwrap(),
            period_id: "current".into(),
            time_budget_seconds: Some(seconds),
            replaces: None,
        }
    }
    fn begin(&self, order: AllocationOrder) -> Result<View> {
        self.jobs.start(&self.service, &self.plans, &ctx(), order)
    }
    /// Ein Auftrag, dessen Solver gerade rechnet.
    fn solving(&self) -> String {
        let view = self.begin(self.order(60)).unwrap();
        assert_eq!(view.status, Status::Running);
        until("Solver rechnet", || {
            self.gate.reached.load(Ordering::SeqCst)
        });
        view.job_id
    }
    fn finish_solving(&self) {
        self.gate.open.store(true, Ordering::SeqCst);
    }
    /// Ein Auftrag, der speichern will und an der Sperre eines anderen Programms wartet.
    fn saving(&self, seconds: i64) -> (String, rusqlite::Connection) {
        let id = self.begin(self.order(seconds)).unwrap().job_id;
        let other = rusqlite::Connection::open(self.service.active_path().unwrap()).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        self.finish_solving();
        until("Speichern beginnt", || self.plans.is_writing());
        // Bis an die Sperre.
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(self.look(&id, 0).status, Status::Running);
        (id, other)
    }
    fn saved(&self) -> String {
        self.finish_solving();
        let id = self.begin(self.order(60)).unwrap().job_id;
        assert_eq!(self.end(&id).status, Status::Saved);
        id
    }
    fn look(&self, id: &str, seconds: u64) -> View {
        let patience = Duration::from_secs(seconds);
        self.jobs.get(&self.service, &ctx(), id, patience).unwrap()
    }
    fn end(&self, id: &str) -> View {
        let view = self.look(id, LONG.as_secs());
        assert!(![Status::Running, Status::Canceling].contains(&view.status));
        view
    }
    /// Wie das Programm nach dem Ende der Verbindung.
    fn disconnect(&self) {
        self.jobs.close();
        self.plans.close(LONG);
        self.jobs.wait(LONG);
    }
    /// Was gemeldet wird, stimmt mit dem gespeicherten Stand überein, und die Sperre ist frei.
    fn consistent(&self, view: &View) {
        let stored = self.stored();
        if view.status == Status::Saved {
            assert_eq!(stored.allocation_runs.len(), 2);
            let result = view.result.as_ref().unwrap();
            assert_eq!(result.revision, Some(revision(&stored).unwrap()));
        } else {
            assert_eq!(stored, self.before);
            assert!(view.result.is_none());
        }
        assert_eq!(view.error.is_some(), view.status == Status::Failed);
        mittagsband_core::application::acquire_allocation_lock(&self.service.db_path).unwrap();
    }
}

fn rename(other: &rusqlite::Connection) {
    let changed = other.execute("UPDATE courses SET name = 'Fremd' WHERE id = 'chess'", []);
    assert_eq!(changed.unwrap(), 1);
}

#[test]
fn a_cancellation_before_saving_waits_for_the_solver_and_saves_nothing() {
    let f = Fixture::new(Gate {
        slow: true,
        ..Gate::default()
    });
    let id = f.solving();
    f.jobs.cancel(&id).unwrap();
    assert_eq!(f.look(&id, 0).status, Status::Canceling);
    // Bis zum nächsten Prüfpunkt beginnt nichts Neues, auch nicht derselbe Auftrag.
    for seconds in [60, 61] {
        let refused = f.begin(f.order(seconds)).err().unwrap();
        let refused = describe(&refused);
        assert_eq!(refused.code, "allocation_running");
        assert_eq!(refused.references["job_id"], std::slice::from_ref(&id));
    }
    f.finish_solving();
    let view = f.end(&id);
    assert_eq!(view.status, Status::Canceled);
    f.consistent(&view);
    // Danach rechnet derselbe Auftrag von vorn.
    let again = f.begin(f.order(60)).unwrap();
    assert_ne!(again.job_id, id);
    let view = f.end(&again.job_id);
    assert_eq!(view.status, Status::Saved);
    f.consistent(&view);
}

#[test]
fn the_end_of_the_connection_before_saving_saves_nothing_and_allows_nothing_new() {
    let f = Fixture::new(Gate::default());
    let id = f.solving();
    f.disconnect();
    let view = f.look(&id, 0);
    assert_eq!(view.status, Status::Canceled);
    f.consistent(&view);
    assert_eq!(code(f.begin(f.order(60))), "canceled");

    // Auf einen Solver, der nicht aufhört, wartet das Programm nur kurz.
    let f = Fixture::new(Gate {
        slow: true,
        ..Gate::default()
    });
    let id = f.solving();
    f.jobs.close();
    let started = Instant::now();
    f.jobs.wait(Duration::from_millis(50));
    assert!(started.elapsed() < LONG / 2);
    assert_eq!(f.look(&id, 0).status, Status::Canceling);
    // Selbst wenn er doch noch ein Ergebnis liefert, wird es nicht gespeichert.
    f.finish_solving();
    let view = f.end(&id);
    assert_eq!(view.status, Status::Canceled);
    f.consistent(&view);
}

#[test]
fn a_time_limit_never_hides_a_saved_result() {
    // Vor dem Speichern: Die beste bekannte Verteilung gilt.
    let f = Fixture::new(Gate::default());
    let id = f.begin(f.order(1)).unwrap().job_id;
    let view = f.end(&id);
    assert_eq!(view.status, Status::Saved);
    let result = view.result.as_ref().unwrap();
    assert!(result.timed_out && result.status == "feasible");
    f.consistent(&view);

    // Während des Speicherns: Die Rechenzeit begrenzt nur die Berechnung.
    let f = Fixture::new(Gate::default());
    let (id, other) = f.saving(1);
    std::thread::sleep(Duration::from_millis(1200));
    other.execute_batch("ROLLBACK").unwrap();
    let view = f.end(&id);
    assert_eq!(view.status, Status::Saved);
    f.consistent(&view);
}

#[test]
fn a_change_by_another_program_discards_the_result() {
    let f = Fixture::new(Gate::default());
    let during_solving = f.solving();
    let other = rusqlite::Connection::open(f.service.active_path().unwrap()).unwrap();
    rename(&other);
    f.finish_solving();
    let view = f.end(&during_solving);
    assert_eq!(view.status, Status::Failed);
    assert_eq!(view.error.unwrap().code, "conflict");
    assert_eq!(f.stored().allocation_runs, f.before.allocation_runs);
    // Derselbe Auftrag passt nicht mehr, und gespeichert hat ihn niemand.
    assert_eq!(code(f.begin(f.order(60))), "conflict");

    let f = Fixture::new(Gate::default());
    let (id, other) = f.saving(60);
    rename(&other);
    other.execute_batch("COMMIT").unwrap();
    let view = f.end(&id);
    assert_eq!(view.status, Status::Failed);
    assert_eq!(view.error.unwrap().code, "conflict");
    assert_eq!(f.stored().allocation_runs, f.before.allocation_runs);
}

#[test]
fn a_failing_solver_saves_nothing_and_blocks_nothing() {
    let failures: [fn() -> Result<Solution>; 2] = [
        || anyhow::bail!("HiGHS-Fehler"),
        || panic!("Absturz im Test"),
    ];
    for failure in failures {
        let f = Fixture::new(Gate {
            failure: Some(failure),
            ..Gate::default()
        });
        let id = f.solving();
        f.finish_solving();
        let view = f.end(&id);
        assert_eq!(view.status, Status::Failed);
        assert_eq!(view.error.as_ref().unwrap().code, "internal");
        f.consistent(&view);
        // Ein Abbruch danach ändert den Befund nicht.
        f.jobs.cancel(&id).unwrap();
        assert_eq!(f.look(&id, 0).status, Status::Failed);
        assert!(f.begin(f.order(60)).is_ok());
    }
}

#[test]
fn a_cancellation_while_saving_is_reported_as_it_ended() {
    let events: [fn(&Fixture, &str); 2] = [
        |f, id| f.jobs.cancel(id).unwrap(),
        |f, _| {
            f.disconnect();
            // Danach läuft nichts mehr.
            assert!(f.jobs.running().is_none());
        },
    ];
    for event in events {
        // Die Sperre endet vor, mit oder nach dem Abbruch.
        for hold in [0, 1, 200] {
            let f = Fixture::new(Gate::default());
            let (id, other) = f.saving(60);
            std::thread::scope(|scope| {
                scope.spawn(move || {
                    std::thread::sleep(Duration::from_millis(hold));
                    drop(other);
                });
                event(&f, &id);
            });
            let view = f.end(&id);
            assert!([Status::Saved, Status::Canceled].contains(&view.status));
            f.consistent(&view);
        }
    }
}

#[test]
fn a_lasting_lock_is_a_failure_with_its_reason() {
    let f = Fixture::new(Gate::default());
    let (id, other) = f.saving(60);
    let view = f.end(&id);
    drop(other);
    assert_eq!(view.status, Status::Failed);
    assert_eq!(view.error.as_ref().unwrap().code, "database_in_use");
    f.consistent(&view);
}

#[test]
fn nothing_after_saving_changes_the_outcome() {
    let events: [fn(&Fixture, &str); 4] = [
        |f, id| f.jobs.cancel(id).unwrap(),
        |f, _| f.disconnect(),
        |f, _| rename(&rusqlite::Connection::open(f.service.active_path().unwrap()).unwrap()),
        |f, _| std::fs::write(f.service.active_path().unwrap(), "kaputt").unwrap(),
    ];
    for event in events {
        let f = Fixture::new(Gate::default());
        let id = f.saved();
        f.consistent(&f.look(&id, 0));
        event(&f, &id);
        assert_eq!(f.look(&id, 0).status, Status::Saved);
    }
}

/// Nach einem unklaren Ausgang klärt jede weitere Abfrage, was gilt.
#[test]
fn an_unclear_outcome_is_settled_by_asking_again() {
    for (saves, canceled, expected) in [
        (true, false, Status::Saved),
        (true, true, Status::Saved),
        (false, false, Status::Failed),
        (false, true, Status::Canceled),
    ] {
        let f = Fixture::new(Gate::default());
        f.finish_solving();
        let order = f.order(60);
        let prepared = f.service.prepare_allocation(&ctx(), &order).unwrap();
        let calculated = (f.service).calculate_allocation(&ctx(), &prepared, &*f.gate);
        let calculated = calculated.unwrap();
        let job = Arc::new(Job {
            id: "job_x".into(),
            order: order.clone(),
            period: prepared.period().clone(),
            seconds: 60,
            backup: None,
            later_results: vec![],
            started: Instant::now(),
            ctx: ctx(),
            end: Mutex::default(),
            ended: Condvar::new(),
        });
        drop(prepared);
        lock(&f.jobs.state).jobs.push_back(job.clone());
        if canceled {
            job.ctx.cancel();
        }
        if saves {
            f.service.save_allocation(&ctx(), &calculated).unwrap();
        }
        let unclear = Error::new("unclear", "unklar");
        job.finish(Err(unclear.into()), Some(calculated));
        assert_eq!(job.view().status, Status::Unclear);
        // Solange der Stand nicht lesbar ist, bleibt es dabei.
        let path = f.service.active_path().unwrap();
        let away = path.with_extension("weg");
        std::fs::rename(&path, &away).unwrap();
        assert_eq!(f.look("job_x", 0).status, Status::Unclear);
        std::fs::rename(&away, &path).unwrap();
        if saves {
            // Auch der wiederholte Start klärt es.
            let again = f.begin(order).unwrap();
            assert_eq!((again.job_id.as_str(), again.status), ("job_x", expected));
        }
        let view = f.look("job_x", 0);
        assert_eq!(view.status, expected);
        f.consistent(&view);
        if expected == Status::Failed {
            assert_eq!(view.error.unwrap().code, "not_saved");
        }
    }
}

#[test]
fn a_repeated_order_starts_nothing_twice() {
    let f = Fixture::new(Gate::default());
    let id = f.solving();
    // Die Antwort ging verloren; der Auftrag läuft noch oder ist schon fertig.
    assert_eq!(f.begin(f.order(60)).unwrap().job_id, id);
    // Ein anderer Auftrag wartet nicht heimlich.
    assert_eq!(code(f.begin(f.order(61))), "allocation_running");
    f.finish_solving();
    assert_eq!(f.end(&id).status, Status::Saved);
    let again = f.begin(f.order(60)).unwrap();
    assert_eq!((again.job_id, again.status), (id.clone(), Status::Saved));
    assert_eq!(code(f.begin(f.order(61))), "conflict");
    // Mit dem neuen Stand ist es ein anderer Auftrag.
    let mut next = f.order(60);
    next.base_revision = revision(&f.stored()).unwrap();
    assert_eq!(code(f.begin(next)), "result_exists");
    // Stellt jemand den alten Stand wieder her, zählt das frühere Ergebnis nicht.
    (f.service).restore(&ctx(), &f.stored(), &f.before).unwrap();
    let fresh = f.begin(f.order(60)).unwrap();
    assert_ne!(fresh.job_id, id);
    let view = f.end(&fresh.job_id);
    assert_eq!(view.status, Status::Saved);
    f.consistent(&view);
}

/// Das neue Ergebnis gleicht dem alten; am Stand ist der Ausgang dann nicht zu erkennen.
#[test]
fn an_unchanged_result_is_reported_as_it_ended_and_not_calculated_twice() {
    let f = Fixture::new(Gate::default());
    f.saved();
    let before = f.stored();
    let current = before.input.periods.iter().find(|p| p.id == "current");
    let order = AllocationOrder {
        base_revision: revision(&before).unwrap(),
        replaces: Some(mittagsband_core::application::Replaced {
            period_name: current.unwrap().name.clone(),
            allocations: 4,
            deleted_students: 0,
        }),
        ..f.order(60)
    };
    let job = f.begin(order.clone()).unwrap();
    let view = f.end(&job.job_id);
    assert_eq!(view.status, Status::Saved);
    assert_eq!(f.stored(), before);
    // Auch wenn sich der neue Stand nach dem Speichern nicht lesen ließ.
    let known = f.jobs.find(&job.job_id).unwrap();
    if let Some(Outcome::Saved(saved)) = lock(&known.end).as_mut().map(|end| &mut end.outcome) {
        saved.revision = None;
    }
    let again = f.begin(order.clone()).unwrap();
    assert_eq!((again.job_id, again.backup), (job.job_id, job.backup));

    // Ein anderer Auftrag; diesmal hält ein anderes Programm die Sperre bis nach dem Abbruch.
    let other = rusqlite::Connection::open(f.service.active_path().unwrap()).unwrap();
    f.gate.open.store(false, Ordering::SeqCst);
    let order = AllocationOrder {
        time_budget_seconds: Some(61),
        ..order
    };
    let id = f.begin(order).unwrap().job_id;
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    f.finish_solving();
    until("Speichern beginnt", || f.plans.is_writing());
    std::thread::sleep(Duration::from_millis(100));
    f.jobs.cancel(&id).unwrap();
    let view = f.end(&id);
    drop(other);
    assert_eq!(view.status, Status::Canceled);
    assert_eq!(f.stored(), before);
}

/// Ein späterer Auftrag kann dasselbe Ergebnis speichern. Dem früheren gehört es nicht.
#[test]
fn an_unclear_outcome_is_settled_before_the_next_job() {
    let f = Fixture::new(Gate::default());
    f.finish_solving();
    let order = f.order(60);
    let prepared = f.service.prepare_allocation(&ctx(), &order).unwrap();
    let calculated = (f.service).calculate_allocation(&ctx(), &prepared, &*f.gate);
    let job = Arc::new(Job {
        id: "job_x".into(),
        order,
        period: prepared.period().clone(),
        seconds: 60,
        backup: None,
        later_results: vec![],
        started: Instant::now(),
        ctx: ctx(),
        end: Mutex::default(),
        ended: Condvar::new(),
    });
    drop(prepared);
    lock(&f.jobs.state).jobs.push_back(job.clone());
    let unclear = Error::new("unclear", "unklar");
    job.finish(Err(unclear.into()), Some(calculated.unwrap()));
    let next = f.begin(f.order(61)).unwrap().job_id;
    assert_eq!(f.end(&next).status, Status::Saved);
    let view = f.look("job_x", 0);
    assert_eq!(view.status, Status::Failed);
    assert_eq!(view.error.unwrap().code, "not_saved");
}

#[test]
fn a_cancellation_does_not_wait_for_another_save() {
    let f = Fixture::new(Gate::default());
    let id = f.solving();
    let export = f.plans.write(&ctx()).unwrap();
    f.finish_solving();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(f.look(&id, 0).status, Status::Running);
    f.jobs.cancel(&id).unwrap();
    let view = f.end(&id);
    assert_eq!(view.status, Status::Canceled);
    f.consistent(&view);
    drop(export);
}

#[test]
fn a_canceled_question_leaves_the_job_alone() {
    let f = Fixture::new(Gate::default());
    let id = f.solving();
    let question = ctx();
    question.cancel();
    let answer = f.jobs.get(&f.service, &question, &id, LONG);
    assert_eq!(code(answer), "canceled");
    // Auch ein abgebrochener Start hinterlässt keinen Auftrag.
    assert_eq!(f.look(&id, 0).status, Status::Running);
    f.finish_solving();
    assert_eq!(f.end(&id).status, Status::Saved);

    let f = Fixture::new(Gate::default());
    let refused = f.jobs.start(&f.service, &f.plans, &question, f.order(60));
    assert_eq!(code(refused), "canceled");
    assert!(f.jobs.running().is_none());
}

#[test]
fn only_the_last_jobs_are_known() {
    let f = Fixture::new(Gate {
        failure: Some(|| anyhow::bail!("HiGHS-Fehler")),
        ..Gate::default()
    });
    f.finish_solving();
    let ids: Vec<_> = (0..=LIMIT)
        .map(|_| {
            let id = f.begin(f.order(60)).unwrap().job_id;
            assert_eq!(f.end(&id).status, Status::Failed);
            id
        })
        .collect();
    let get = |id: &str| f.jobs.get(&f.service, &ctx(), id, Duration::ZERO);
    assert_eq!(code(get(&ids[0])), "job_unknown");
    assert!(ids[1..].iter().all(|id| get(id).is_ok()));
    assert_eq!(code(f.jobs.cancel("job_x")), "job_unknown");
}

/// Reicht die Zeit nicht einmal für die erste Verteilung, gibt es nichts zu speichern.
#[test]
fn without_any_result_the_time_limit_is_the_reason() {
    let f = Fixture::new(Gate::default());
    let id = f.saved();
    let job = f.jobs.find(&id).unwrap();
    let outcome = job.outcome(Err(DeadlineExceeded.into()), None);
    assert!(matches!(outcome, Outcome::Failed(error) if error.code == "time_limit"));
}

/// Lässt HiGHS statt der Verteilung eine Aufgabe rechnen, die es in der Zeit nicht beweist.
#[derive(Default)]
struct Laborious(AtomicBool);

impl Backend for Laborious {
    fn solve(&self, ctx: &Context, _: &Request) -> Result<Solution> {
        let mut seed = 1u64;
        let mut coefficient = || {
            seed = (seed.wrapping_mul(6364136223846793005)).wrapping_add(1442695040888963407);
            (seed >> 33) as i64 % 900 + 100
        };
        let variables = 200;
        let rows = (0..30).map(|_| {
            let terms: Vec<_> = (0..variables)
                .map(|variable| Term {
                    variable,
                    coefficient: coefficient(),
                })
                .collect();
            Row {
                bound: terms.iter().map(|t| t.coefficient).sum::<i64>() / 2,
                terms,
                operator: "<=".into(),
            }
        });
        let rows = rows.collect();
        let profit = (0..variables).map(|_| -coefficient()).collect();
        self.0.store(true, Ordering::SeqCst);
        let request = Request {
            model: Model {
                variables,
                rows,
                goals: [profit, vec![0; variables], vec![0; variables]],
            },
            goal: 0,
            start: vec![false; variables],
            frozen: vec![],
            seconds: 60.0,
        };
        Highs.solve(ctx, &request)
    }
}

#[test]
fn highs_allocates() {
    let mut f = Fixture::new(Gate::default());
    f.jobs = Jobs::new(Arc::new(Highs));
    let id = f.begin(f.order(60)).unwrap().job_id;
    let view = f.end(&id);
    assert_eq!(view.status, Status::Saved);
    assert_eq!(view.result.as_ref().unwrap().status, "optimal");
    f.consistent(&view);
}

#[test]
fn highs_stops_in_the_middle_of_its_work() {
    let events: [fn(&Fixture, &str); 2] =
        [|f, id| f.jobs.cancel(id).unwrap(), |f, _| f.disconnect()];
    for event in events {
        let mut f = Fixture::new(Gate::default());
        let highs = Arc::new(Laborious::default());
        f.jobs = Jobs::new(highs.clone());
        let id = f.begin(f.order(60)).unwrap().job_id;
        until("HiGHS rechnet", || highs.0.load(Ordering::SeqCst));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(f.look(&id, 0).status, Status::Running);
        let started = Instant::now();
        event(&f, &id);
        let view = f.end(&id);
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(view.status, Status::Canceled);
        f.consistent(&view);
    }
}
