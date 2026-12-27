use super::*;
use crate::{
    application::{
        reports::{ResultContent, ResultQuery, ResultView},
        revision,
        tests::{Exact, setup},
    },
    optimization::{Request, Solution},
};
use std::fs;

struct Fixture {
    dir: tempfile::TempDir,
    app: Service,
}

fn ctx() -> Context {
    Context::background()
}

impl Fixture {
    /// One period with one student and no result.
    fn new() -> Self {
        let (dir, app, _) = setup();
        Self { dir, app }
    }
    fn stored(&self) -> Snapshot {
        self.app.read_only(&ctx()).unwrap()
    }
    fn order(&self, replaces: Option<(&str, usize, usize)>) -> AllocationOrder {
        AllocationOrder {
            base_revision: revision(&self.stored()).unwrap(),
            period_id: "p1".into(),
            time_budget_seconds: Some(5),
            replaces: replaces.map(|(name, allocations, deleted_students)| Replaced {
                period_name: name.into(),
                allocations,
                deleted_students,
            }),
        }
    }
    fn prepare(&self, replaces: Option<(&str, usize, usize)>) -> Result<PreparedAllocation> {
        self.app.prepare_allocation(&ctx(), &self.order(replaces))
    }
    fn calculate(&self, replaces: Option<(&str, usize, usize)>) -> CalculatedAllocation {
        let prepared = self.prepare(replaces).unwrap();
        let calculated = self.app.calculate_allocation(&ctx(), &prepared, &Exact);
        calculated.unwrap()
    }
    fn allocate(&self, replaces: Option<(&str, usize, usize)>) -> SavedAllocation {
        let calculated = self.calculate(replaces);
        self.app.save_allocation(&ctx(), &calculated).unwrap()
    }
    /// Another program changes something.
    fn rename(&self, name: &str) -> Snapshot {
        let old = self.stored();
        let mut input = old.input.clone();
        input.courses[0].name = name.into();
        let review = self.app.prepare_change(&ctx(), &old, input).unwrap();
        self.app.commit(&ctx(), &review).unwrap()
    }
    /// The student leaves, only the result still refers to them.
    fn remove_student(&self) {
        let old = self.stored();
        let mut input = old.input.clone();
        let mut other = input.students[0].clone();
        other.id = "s2".into();
        other.first_name = "Zweites".into();
        for year in &mut input.student_years {
            year.student_id = "s2".into();
        }
        for participation in &mut input.participations {
            participation.student_id = "s2".into();
        }
        input.wishes.clear();
        input.students.push(other);
        let review = self.app.prepare_change(&ctx(), &old, input).unwrap();
        self.app.commit(&ctx(), &review).unwrap();
    }
    fn copies(&self) -> Vec<PathBuf> {
        let entries = fs::read_dir(self.dir.path().join("sicherungen"));
        let entries = entries.into_iter().flatten();
        entries.map(|e| e.unwrap().path()).collect()
    }
}

fn error<T>(result: Result<T>) -> (String, String) {
    let error = describe(&result.err().expect("Fehler erwartet"));
    (error.code, error.field.unwrap_or_default())
}
fn is(code: &str, field: &str) -> (String, String) {
    (code.into(), field.into())
}

#[test]
fn a_first_result_is_saved_and_a_second_needs_the_right_numbers() {
    let f = Fixture::new();
    let no_result = f.prepare(Some(("Herbst", 0, 0)));
    assert_eq!(error(no_result), is("no_result", "period_id"));
    let saved = f.allocate(None);
    assert_eq!((saved.status.as_str(), saved.allocations), ("optimal", 1));
    assert_eq!(saved.revision, Some(revision(&f.stored()).unwrap()));
    assert_eq!(f.copies().len(), 0);

    let name = f.stored().input.periods[0].name.clone();
    for (replaces, expected) in [
        (None, is("result_exists", "period_id")),
        (Some(("Frühjahr", 1, 0)), is("invalid", "period_name")),
        (
            Some((name.as_str(), 2, 0)),
            is("invalid", "expected_allocations"),
        ),
        (
            Some((name.as_str(), 1, 1)),
            is("invalid", "expected_deleted_students"),
        ),
    ] {
        assert_eq!(error(f.prepare(replaces)), expected);
    }
    // A refused order leaves neither a backup nor a lock behind.
    assert_eq!(f.copies().len(), 0);
    let before = f.stored();
    let prepared = f.prepare(Some((&name, 1, 0))).unwrap();
    let copy = fs::File::open(prepared.backup().unwrap()).unwrap();
    assert_eq!(store::decode_backup(&ctx(), copy).unwrap(), before);
    assert_eq!(f.stored(), before);
}

#[test]
fn unsuitable_orders_are_refused_before_the_calculation() {
    let f = Fixture::new();
    let good = f.order(None);
    let refused = |change: &dyn Fn(&mut AllocationOrder)| {
        let mut order = good.clone();
        change(&mut order);
        error(f.app.prepare_allocation(&ctx(), &order))
    };
    assert_eq!(refused(&|o| o.base_revision = "x".into()).0, "conflict");
    assert_eq!(
        refused(&|o| o.period_id = "x".into()),
        is("not_found", "period_id")
    );
    assert_eq!(
        refused(&|o| o.time_budget_seconds = Some(0)),
        is("invalid", "time_budget_seconds")
    );
    let lock = acquire_allocation_lock(&f.app.db_path).unwrap();
    assert_eq!(refused(&|_| ()).0, "database_in_use");
    drop(lock);

    // The budget comes from the settings unless the order names one.
    let settings = f.dir.path().join("config.json");
    fs::write(&settings, r#"{"time_budget_seconds": 7}"#).unwrap();
    let mut order = good.clone();
    assert_eq!(
        f.app.prepare_allocation(&ctx(), &order).unwrap().seconds(),
        5
    );
    order.time_budget_seconds = None;
    assert_eq!(
        f.app.prepare_allocation(&ctx(), &order).unwrap().seconds(),
        7
    );
    fs::write(&settings, "[]").unwrap();
    assert_eq!(refused(&|_| ()).0, "settings_unreadable");
    fs::remove_file(&settings).unwrap();

    let old = f.stored();
    let mut input = old.input.clone();
    for restriction in &mut input.restrictions {
        if let crate::model::Condition::MaxParticipants { value } = &mut restriction.condition {
            *value = 0;
        }
    }
    let review = f.app.prepare_change(&ctx(), &old, input).unwrap();
    f.app.commit(&ctx(), &review).unwrap();
    assert_eq!(error(f.prepare(None)).0, "infeasible");
}

#[test]
fn a_result_is_not_replaced_without_a_backup() {
    let f = Fixture::new();
    f.allocate(None);
    let before = f.stored();
    let name = before.input.periods[0].name.clone();
    fs::write(f.dir.path().join("sicherungen"), "").unwrap();
    assert_eq!(error(f.prepare(Some((&name, 1, 0)))).0, "not_saved");
    assert_eq!(f.stored(), before);
    // The lock is free again.
    acquire_allocation_lock(&f.app.db_path).unwrap();
}

#[test]
fn students_that_only_the_result_refers_to_are_announced_and_deleted() {
    let f = Fixture::new();
    f.allocate(None);
    f.remove_student();
    let query = ResultQuery {
        period_id: "p1".into(),
        view: ResultView::Replacement,
        ..ResultQuery::default()
    };
    let shown = f
        .app
        .reader(&ctx())
        .unwrap()
        .results(&ctx(), &query)
        .unwrap();
    let ResultContent::Replacement(shown) = shown.content else {
        panic!("Falsche Ansicht");
    };
    assert_eq!(shown.deleted_students, 1);
    assert_eq!(shown.students.total, 1);
    assert_eq!(shown.students.items[0].student_id, "s1");
    let filtered = ResultQuery {
        weekday: Some(1),
        ..query
    };
    let refused = f.app.reader(&ctx()).unwrap().results(&ctx(), &filtered);
    assert_eq!(error(refused), is("invalid", "weekday"));
    let name = f.stored().input.periods[0].name.clone();
    let wrong = f.prepare(Some((&name, shown.allocations, 0)));
    assert_eq!(error(wrong), is("invalid", "expected_deleted_students"));
    let saved = f.allocate(Some((&name, shown.allocations, 1)));
    assert_eq!((saved.allocations, saved.deleted_students), (1, 1));
    let students = f.stored().input.students;
    assert!(students.iter().all(|s| s.id != "s1"));
}

/// Finds nothing until the time is up or the calculation is canceled.
struct Endless;
impl Backend for Endless {
    fn solve(&self, ctx: &Context, _: &Request) -> Result<Solution> {
        loop {
            ctx.check()?;
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

#[test]
fn a_used_up_budget_does_not_prevent_saving_but_a_cancellation_does() {
    let f = Fixture::new();
    let before = f.stored();
    let mut order = f.order(None);
    order.time_budget_seconds = Some(1);
    let prepared = f.app.prepare_allocation(&ctx(), &order).unwrap();
    let calculated = f.app.calculate_allocation(&ctx(), &prepared, &Endless);
    let calculated = calculated.unwrap();

    let canceled = ctx();
    canceled.cancel();
    let refused = f.app.calculate_allocation(&canceled, &prepared, &Endless);
    assert_eq!(error(refused).0, "canceled");
    let refused = f.app.save_allocation(&canceled, &calculated);
    assert_eq!(error(refused).0, "canceled");
    assert_eq!(f.stored(), before);

    let saved = f.app.save_allocation(&ctx(), &calculated).unwrap();
    assert!(saved.timed_out && saved.status == "feasible");
}

/// Saving broke off in its last step; every state that can be stored by then.
#[test]
fn the_stored_state_decides_what_a_failed_commit_means() {
    type Prepare = fn(&Fixture, &CalculatedAllocation);
    // An empty code means that the result is saved.
    let states: [(&str, Prepare, &str); 6] = [
        ("unverändert", |_, _| (), "not_saved"),
        (
            "gespeichert",
            |f, calculated| {
                f.app.save_allocation(&ctx(), calculated).unwrap();
            },
            "",
        ),
        (
            "gespeichert und danach umbenannt",
            |f, calculated| {
                f.app.save_allocation(&ctx(), calculated).unwrap();
                f.rename("Anders");
            },
            "",
        ),
        (
            "gespeichert und danach veraltet",
            |f, calculated| {
                f.app.save_allocation(&ctx(), calculated).unwrap();
                f.remove_student();
            },
            "",
        ),
        (
            "anders geändert",
            |f, _| {
                f.rename("Anders");
            },
            "not_saved",
        ),
        (
            "nicht lesbar",
            |f, _| fs::write(f.app.active_path().unwrap(), "kaputt").unwrap(),
            "unclear",
        ),
    ];
    let causes: [fn() -> anyhow::Error; 2] = [
        || anyhow::anyhow!("Datenträger voll").context(store::CommitFailed),
        // Asked again.
        || Error::new("unclear", "unklar").into(),
    ];
    for (state, prepare, expected) in states {
        for cause in causes {
            let f = Fixture::new();
            let calculated = f.calculate(None);
            prepare(&f, &calculated);
            let code = match f.app.settle_allocation(&calculated, cause()) {
                Ok(saved) => {
                    assert_eq!(saved.allocations, 1);
                    // Of the saved state only, not of a later one.
                    assert_eq!(saved.revision.is_some(), state == "gespeichert");
                    String::new()
                }
                Err(error) => describe(&error).code,
            };
            assert_eq!(code, expected, "{state}: {:?}", cause());
        }
    }
}

/// Before the last step it is certain that nothing is stored, whatever the plan contains.
#[test]
fn an_earlier_error_never_means_saved() {
    let f = Fixture::new();
    f.allocate(None);
    let name = f.stored().input.periods[0].name.clone();
    let same = f.calculate(Some((&name, 1, 0)));
    assert!(same.next.same_records(&same.expected));
    let canceled = ctx();
    canceled.cancel();
    let result = f.app.save_allocation(&canceled, &same);
    assert_eq!(error(result).0, "canceled");
    let late = ctx().with_timeout(std::time::Duration::ZERO);
    assert_eq!(error(f.app.save_allocation(&late, &same)).0, "time_limit");
    assert!(f.app.save_allocation(&ctx(), &same).unwrap().unchanged);
    // After a failed last step the plan contains the result either way.
    let failed = anyhow::anyhow!("Datenträger voll").context(store::CommitFailed);
    assert!(f.app.settle_allocation(&same, failed).is_ok());
}

/// Old and new results that are hard to tell apart, after another program has changed the plan.
#[test]
fn a_replaced_result_is_not_taken_for_the_previous_one() {
    let f = Fixture::new();
    f.allocate(None);
    let name = f.stored().input.periods[0].name.clone();
    let same = f.calculate(Some((&name, 1, 0)));
    let renamed = f.rename("Anders");
    assert_eq!(same.is_in(&renamed), Some(true));

    // The same run with other seats.
    let mut other = same.clone();
    let mut next = (*same.next).clone();
    next.allocations[0].offer_id = "anderes".into();
    other.next = Arc::new(next);
    assert_eq!(other.is_in(&renamed), Some(false));
    let mut changed = (*other.next).clone();
    changed.input.courses[0].name = "Anders".into();
    assert_eq!(other.is_in(&changed), Some(true));
    changed.allocation_runs[0].result_state = "stale".into();
    assert_eq!(other.is_in(&changed), Some(true));

    // The previous result was the same, but stale.
    let mut again = same.clone();
    let mut expected = (*same.expected).clone();
    expected.allocation_runs[0].result_state = "stale".into();
    again.expected = Arc::new(expected);
    assert_eq!(again.is_in(&renamed), Some(true));
    let mut stale = renamed.clone();
    stale.allocation_runs[0].result_state = "stale".into();
    assert_eq!(again.is_in(&stale), None);

    // Nothing is left that would tell the two apart.
    changed.allocations.clear();
    assert_eq!(other.is_in(&changed), None);
    changed.input.periods.clear();
    assert_eq!(other.is_in(&changed), None);
}

#[test]
fn a_change_during_the_calculation_discards_the_result() {
    let f = Fixture::new();
    let calculated = f.calculate(None);
    let changed = f.rename("Anders");
    let refused = f.app.save_allocation(&ctx(), &calculated);
    assert_eq!(error(refused).0, "conflict");
    assert_eq!(f.stored(), changed);
}
