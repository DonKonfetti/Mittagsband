//! The last step of saving reports an error, although the change is stored or rolled back.
use super::{
    tests::{Exact, setup},
    *,
};
use crate::store::faults::fail_next_commit;
use rusqlite::Connection;

fn ctx() -> Context {
    Context::background()
}
fn code<T>(result: Result<T>) -> String {
    describe(&result.err().expect("Fehler erwartet")).code
}
fn renamed(old: &Snapshot, name: &str) -> Dataset {
    let mut input = old.input.clone();
    input.courses[0].name = name.into();
    input
}

/// Every way to replace the planning data, starting from the same plan.
type Change = fn(&Service, &Context, &Snapshot) -> Result<Snapshot>;
const CHANGES: [(&str, Change); 4] = [
    ("commit", |app, ctx, old| {
        let review = app.prepare_change(ctx, old, renamed(old, "Neu"))?;
        app.commit(ctx, &review)
    }),
    ("restore", |app, ctx, old| {
        app.restore(ctx, old, &Snapshot::default())
    }),
    ("allocate", |app, ctx, old| {
        app.allocate_with_backend(ctx, old, "p1", 5, &Exact)
    }),
    ("reinitialize", |app, ctx, _| {
        app.reinitialize(ctx)?;
        app.snapshot(&Context::background())
    }),
];

#[test]
fn a_stored_change_is_a_success() {
    for (name, change) in CHANGES {
        let (_dir, app, old) = setup();
        fail_next_commit(true, || ());
        let saved = change(&app, &ctx(), &old).unwrap_or_else(|e| panic!("{name}: {e:#}"));
        assert_ne!(saved, old, "{name}");
        assert_eq!(saved, app.snapshot(&ctx()).unwrap(), "{name}");
    }
}

#[test]
fn a_change_that_was_rolled_back_is_not_saved() {
    for (name, change) in CHANGES {
        let (_dir, app, old) = setup();
        fail_next_commit(false, || ());
        assert_eq!(code(change(&app, &ctx(), &old)), "not_saved", "{name}");
        assert_eq!(app.snapshot(&ctx()).unwrap(), old, "{name}");
        // The next attempt works.
        change(&app, &ctx(), &old).unwrap_or_else(|e| panic!("{name}: {e:#}"));
    }
}

#[test]
fn a_late_cancellation_does_not_hide_a_stored_change() {
    for (name, change) in CHANGES {
        let (_dir, app, old) = setup();
        let canceled = ctx();
        let cancel = canceled.clone();
        fail_next_commit(true, move || cancel.cancel());
        let saved = change(&app, &canceled, &old).unwrap_or_else(|e| panic!("{name}: {e:#}"));
        assert_eq!(saved, app.snapshot(&ctx()).unwrap(), "{name}");
    }
}

/// Another program writes before the outcome can be determined.
#[test]
fn a_foreign_change_leaves_the_outcome_open() {
    for (name, change) in CHANGES {
        for stored in [true, false] {
            let (_dir, app, old) = setup();
            let database = app.active_path().unwrap();
            fail_next_commit(stored, move || {
                let other = Connection::open(database).unwrap();
                other
                    .execute_batch("INSERT INTO school_years(start_year) VALUES (2050)")
                    .unwrap();
            });
            let result = change(&app, &ctx(), &old);
            match (name, stored) {
                // The new schema is proof enough.
                ("reinitialize", true) => assert!(result.is_ok()),
                ("reinitialize", false) => assert_eq!(code(result), "not_saved"),
                _ => assert_eq!(code(result), "unclear", "{name} {stored}"),
            }
        }
    }
}

#[test]
fn an_unreadable_plan_leaves_the_outcome_open() {
    for (name, change) in CHANGES {
        let (_dir, app, old) = setup();
        let database = app.active_path().unwrap();
        fail_next_commit(true, move || std::fs::write(database, "kaputt").unwrap());
        assert_eq!(code(change(&app, &ctx(), &old)), "unclear", "{name}");
    }
}

#[test]
fn creating_a_plan_reports_what_happened() {
    type Create = fn(&Service) -> Result<bool>;
    let create: [(&str, Create); 2] = [
        ("init", |app| app.init(&ctx())),
        ("create_plan", |app| Ok(app.create_plan(&ctx())?.0)),
    ];
    for (name, create) in create {
        let dir = tempfile::tempdir().unwrap();
        let app = Service::new(dir.path(), None);
        fail_next_commit(false, || ());
        assert_eq!(code(create(&app)), "not_saved", "{name}");
        // An empty file would be rejected by every later attempt.
        assert!(!app.has_database().unwrap(), "{name}");
        fail_next_commit(true, || ());
        assert!(create(&app).unwrap(), "{name}");
        assert_eq!(app.snapshot(&ctx()).unwrap(), Snapshot::default());
        assert!(!create(&app).unwrap(), "{name}");
    }
}

/// An empty file of someone else is neither used nor removed.
#[test]
fn an_empty_file_is_still_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let app = Service::new(dir.path(), None);
    std::fs::write(&app.db_path, "").unwrap();
    assert_eq!(code(app.init(&ctx())), "schema_incompatible");
    assert_eq!(app.db_path.metadata().unwrap().len(), 0);
}

/// The plan looks the same before and after, but the additional table shows the difference.
#[test]
fn replacing_an_empty_plan_is_not_mistaken_for_done() {
    let dir = tempfile::tempdir().unwrap();
    let app = Service::new(dir.path(), None);
    app.init(&ctx()).unwrap();
    let extra = || {
        let db = Connection::open(&app.db_path).unwrap();
        let count = "SELECT count(*) FROM sqlite_schema WHERE name='fremd'";
        db.query_row(count, [], |r| r.get::<_, i64>(0)).unwrap()
    };
    let db = Connection::open(&app.db_path).unwrap();
    db.execute_batch("CREATE TABLE fremd(x)").unwrap();
    drop(db);
    fail_next_commit(false, || ());
    assert_eq!(code(app.reinitialize(&ctx())), "not_saved");
    assert_eq!(extra(), 1);
    fail_next_commit(true, || ());
    app.reinitialize(&ctx()).unwrap();
    assert_eq!(extra(), 0);
}

#[test]
fn plans_and_allocations_for_agents_settle_the_outcome_too() {
    for stored in [true, false] {
        let (_dir, app, old) = setup();
        let base = revision(&old).unwrap();
        let operations = decode_operations(&crate::json_value!([
            {"op": "create_course", "ref": "new:judo", "name": "Judo", "leader": "Frau Gurt"},
        ]))
        .unwrap();
        let plan = app.plan_changes(&ctx(), &base, &operations).unwrap();
        fail_next_commit(stored, || ());
        match app.apply_plan(&ctx(), &plan) {
            Ok(applied) => assert!(stored && applied.status == "saved"),
            result => assert!(!stored && code(result) == "not_saved"),
        }

        let order = AllocationOrder {
            base_revision: revision(&app.snapshot(&ctx()).unwrap()).unwrap(),
            period_id: "p1".into(),
            time_budget_seconds: Some(5),
            replaces: None,
        };
        let prepared = app.prepare_allocation(&ctx(), &order).unwrap();
        let calculated = app.calculate_allocation(&ctx(), &prepared, &Exact).unwrap();
        fail_next_commit(stored, || ());
        match app.save_allocation(&ctx(), &calculated) {
            Ok(saved) => assert!(stored && saved.allocations == 1),
            result => assert!(!stored && code(result) == "not_saved"),
        }
    }
}
