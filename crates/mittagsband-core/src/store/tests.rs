use super::*;
use crate::{
    domain::{
        AllocationHistory, AllocationValue, CourseAlias, OBJECTIVE_POLICY, Score, parse_json_value,
    },
    model::{Condition, Participation, StudentStatus},
};
use rusqlite::Connection;

fn fixture() -> Snapshot {
    let ctx = Context::background();
    let input = model::decode(
        &ctx,
        include_bytes!("../../../../examples/planning.json").as_slice(),
    )
    .unwrap();
    let mut snapshot = Snapshot {
        input,
        ..Snapshot::default()
    };
    let mut student = snapshot.input.students[0].clone();
    student.id = "s2".into();
    student.first_name = "Alex".into();
    snapshot.input.students.push(student);
    let mut year = snapshot.input.student_years[0].clone();
    year.student_id = "s2".into();
    snapshot.input.student_years.push(year);
    snapshot.input.participations.push(Participation {
        period_id: "p1".into(),
        student_id: "s2".into(),
    });
    let mut wish = snapshot.input.wishes[0].clone();
    wish.student_id = "s2".into();
    snapshot.input.wishes.push(wish);
    for id in ["s1", "s2"] {
        snapshot.allocations.push(Allocation {
            student_id: id.into(),
            day_id: "d1".into(),
            offer_id: "o1".into(),
            priority: Some(1),
            score: Score::new("1").unwrap(),
        });
        snapshot.period_results.push(PeriodResult {
            student_id: id.into(),
            period_id: "p1".into(),
            score: Score::new("1").unwrap(),
        });
    }
    snapshot.allocation_runs.push(AllocationRun {
        period_id: "p1".into(),
        objective_policy: OBJECTIVE_POLICY.into(),
        result_state: "valid".into(),
        max_wishes: 2,
        scores: vec![Score::new("1").unwrap(), Score::new("1/2").unwrap()],
        status: "optimal".into(),
        proven_stages: vec![1, 2, 3],
        stage_statuses: vec!["Optimal".into(); 3],
        value: AllocationValue {
            students_without_fulfilled_wish: 0,
            total_score: Score::new("2").unwrap(),
            weighted_fairness: "0".into(),
        },
        history: ["s1", "s2"]
            .map(|id| AllocationHistory {
                student_id: id.into(),
                mean: None,
                weight: "0".into(),
            })
            .to_vec(),
        ..AllocationRun::default()
    });
    snapshot.validate(&ctx).unwrap();
    snapshot
}

fn setup(snapshot: &Snapshot) -> (tempfile::TempDir, Store, Snapshot) {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::background();
    let store = Store::open(&ctx, &dir.path().join("db.sqlite")).unwrap();
    let empty = store.export(&ctx).unwrap();
    store.restore(&ctx, &empty, snapshot).unwrap();
    let loaded = store.export(&ctx).unwrap();
    (dir, store, loaded)
}

fn rejected(prepared: &PreparedChange) -> Vec<model::Wish> {
    let wishes = prepared.effects().rejected_wishes.iter();
    wishes.map(|r| r.wish.clone()).collect()
}

/// A database of another version; its contents must never be touched.
pub(crate) fn foreign_database(path: &Path) -> Connection {
    let db = Connection::open(path).unwrap();
    db.execute_batch("CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY); INSERT INTO schema_migrations VALUES(99);")
        .unwrap();
    db
}

/// Windows cannot delete a journal the store keeps open, so use its journal mode there.
fn second_connection(directory: &Path) -> Connection {
    let db = Connection::open(directory.join("db.sqlite")).unwrap();
    #[cfg(windows)]
    db.execute_batch("PRAGMA journal_mode=PERSIST;").unwrap();
    db
}

#[test]
fn full_sqlite_and_backup_roundtrip_keeps_exact_values_and_run_evidence() {
    let mut original = fixture();
    original.input.students[0].attributes.insert(
        "exact".into(),
        parse_json_value("9007199254740993").unwrap(),
    );
    original.input.student_years[0]
        .attributes
        .insert("decimal".into(), parse_json_value("1.000e+2").unwrap());
    original.input.restrictions.push(model::Restriction {
        offer_id: "o1".into(),
        condition: Condition::Grades {
            value: vec![1, 2, 3],
        },
    });
    original.input.restrictions.push(model::Restriction {
        offer_id: "o1".into(),
        condition: Condition::Genders {
            value: vec!["female".into()],
        },
    });
    let (_dir, _store, snapshot) = setup(&original);
    let ctx = Context::background();
    let mut bytes = vec![];
    encode_backup(&ctx, &mut bytes, &snapshot).unwrap();
    assert_eq!(decode_backup(&ctx, bytes.as_slice()).unwrap(), snapshot);
    assert_eq!(
        snapshot.input.student_years[0].attributes["decimal"].to_string(),
        "1.000e+2"
    );
    assert_eq!(snapshot.allocation_runs, original.allocation_runs);
}

#[test]
fn schema_enforces_numeric_status_relations_immutable_year_and_overlap() {
    let (dir, _store, _) = setup(&fixture());
    let db = second_connection(dir.path());
    db.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    assert_eq!(
        db.query_row(
            "SELECT typeof(status) FROM student_years LIMIT 1",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "integer"
    );
    for sql in [
        "UPDATE student_years SET status=0",
        "UPDATE student_years SET status=4",
        "UPDATE student_years SET status='active'",
        "UPDATE school_years SET start_year=2027",
        "INSERT INTO participations VALUES('p1',2027,'s1')",
        "INSERT INTO periods VALUES('p2',2026,'P','2026-12-31','2027-01-31',2)",
        "UPDATE allocations SET offer_id='missing'",
    ] {
        assert!(db.execute(sql, []).is_err(), "{sql}");
    }
    let tables:i64=db.query_row("SELECT count(*) FROM sqlite_schema WHERE name IN('groups','group_periods','enrollments')",[],|r|r.get(0)).unwrap();
    assert_eq!(tables, 0);
}

#[test]
fn old_files_are_rejected_without_changing_a_byte() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.sqlite");
    let ctx = Context::background();
    drop(foreign_database(&path));
    let before = std::fs::read(&path).unwrap();
    assert!(Store::open(&ctx, &path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert!(decode_backup(&ctx, br#"{"schema_version":2}"#.as_slice()).is_err());
}

#[test]
fn version_one_without_home_groups_is_rejected_unchanged() {
    let drop_column = "ALTER TABLE student_years DROP COLUMN home_group;";
    // SQLite would turn a group named "42" into a number.
    let wrong_type = "ALTER TABLE student_years DROP COLUMN home_group;
        ALTER TABLE student_years ADD COLUMN home_group INTEGER NOT NULL DEFAULT 0;";
    for sql in [drop_column, wrong_type] {
        let (dir, store, _) = setup(&fixture());
        drop(store);
        let path = dir.path().join("db.sqlite");
        let db = second_connection(dir.path());
        db.execute_batch(sql).unwrap();
        drop(db);
        let before = std::fs::read(&path).unwrap();
        let error = Store::open(&Context::background(), &path).err().unwrap();
        assert!(error.downcast_ref::<SchemaError>().is_some(), "{error:#}");
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[test]
fn home_group_changes_keep_wishes_and_results_valid() {
    let (dir, store, old) = setup(&fixture());
    let ctx = Context::background();
    let mut input = old.input.clone();
    for (i, year) in input.student_years.iter_mut().enumerate() {
        year.home_group = format!("Gruppe {i}");
    }
    let prepared = store.prepare(&ctx, &old, input.clone()).unwrap();
    let effects = prepared.effects();
    assert!(effects.stale_periods.is_empty() && effects.removed_wishes.is_empty());
    store.commit(&ctx, &prepared).unwrap();
    drop(store);
    let store = Store::open(&ctx, &dir.path().join("db.sqlite")).unwrap();
    let saved = store.export(&ctx).unwrap();
    assert_eq!(saved.input, input);
    assert_eq!(saved.allocation_runs, old.allocation_runs);
    assert_eq!(saved.allocations, old.allocations);
}

#[test]
fn entries_without_their_parent_are_reported_and_never_dropped() {
    let (dir, store, _) = setup(&fixture());
    let ctx = Context::background();
    let db = second_connection(dir.path());
    for (table, columns, values) in [
        (
            "allocation_run_scores",
            "period_id,position,score",
            "'?',1,'1'",
        ),
        ("restriction_grades", "offer_id,position,grade", "'?',1,3"),
        (
            "student_attributes",
            "student_id,name,value_json",
            "'?','a','1'",
        ),
    ] {
        db.execute_batch(&format!(
            "PRAGMA foreign_keys=OFF; INSERT INTO {table}({columns}) VALUES({values});"
        ))
        .unwrap();
        let error = store.export(&ctx).unwrap_err();
        assert!(
            error.to_string().contains("übergeordnete"),
            "{table}: {error}"
        );
        let parent = columns.split(',').next().unwrap();
        db.execute(&format!("DELETE FROM {table} WHERE {parent}='?'"), [])
            .unwrap();
        store.export(&ctx).unwrap();
    }
}

#[test]
fn preview_is_revision_bound_and_aborting_it_changes_nothing() {
    let (dir, store, old) = setup(&fixture());
    let ctx = Context::background();
    let mut input = old.input.clone();
    input.participations.pop();
    let prepared = store.prepare(&ctx, &old, input).unwrap();
    assert_eq!(store.export(&ctx).unwrap(), old);
    assert_eq!(prepared.effects().removed_allocations.len(), 1);
    let other = Store::open(&ctx, &dir.path().join("db.sqlite")).unwrap();
    let mut updated = old.clone();
    updated.input.students[0].first_name = "Neu".into();
    other.restore(&ctx, &old, &updated).unwrap();
    assert!(
        store
            .commit(&ctx, &prepared)
            .unwrap_err()
            .downcast_ref::<ChangeError>()
            .is_some_and(|e| e.code == "conflict")
    );
    assert_eq!(store.export(&ctx).unwrap(), updated);
}

#[test]
fn removing_participant_keeps_other_means_stale() {
    let (_dir, store, old) = setup(&fixture());
    let ctx = Context::background();
    let mut input = old.input.clone();
    input.participations.retain(|p| p.student_id != "s1");
    let prepared = store.prepare(&ctx, &old, input).unwrap();
    store.commit(&ctx, &prepared).unwrap();
    let result = store.export(&ctx).unwrap();
    assert_eq!(result.input.wishes.len(), 1);
    assert_eq!(result.allocations.len(), 1);
    assert_eq!(result.period_results.len(), 1);
    assert_eq!(result.period_results[0].student_id, "s2");
    assert_eq!(result.allocation_runs[0].result_state, "stale");
    assert_eq!(result.allocation_runs[0].history.len(), 2);
    let mut bytes = vec![];
    encode_backup(&ctx, &mut bytes, &result).unwrap();
    assert_eq!(decode_backup(&ctx, bytes.as_slice()).unwrap(), result);
}

#[test]
fn deleting_or_moving_offer_resets_all_means_and_keeps_stale_run() {
    let ctx = Context::background();
    for move_offer in [false, true] {
        let (_dir, store, old) = setup(&fixture());
        let mut input = old.input.clone();
        if move_offer {
            input.days.push(crate::domain::Day {
                id: "d2".into(),
                period_id: "p1".into(),
                weekday: 4,
            });
            input.offers[0].day_id = "d2".into();
        } else {
            input.offers.clear();
        }
        let prepared = store.prepare(&ctx, &old, input).unwrap();
        store.commit(&ctx, &prepared).unwrap();
        let result = store.export(&ctx).unwrap();
        assert!(result.input.wishes.is_empty());
        assert!(result.allocations.is_empty());
        assert!(result.period_results.is_empty());
        assert_eq!(result.allocation_runs[0].result_state, "stale");
    }
}

#[test]
fn deleting_day_requires_offer_resolution_and_resets_means() {
    let (_dir, store, old) = setup(&fixture());
    let ctx = Context::background();
    let mut input = old.input.clone();
    input.days.clear();
    assert!(store.prepare(&ctx, &old, input.clone()).is_err());
    input.offers.clear();
    let prepared = store.prepare(&ctx, &old, input).unwrap();
    store.commit(&ctx, &prepared).unwrap();
    let result = store.export(&ctx).unwrap();
    assert!(result.allocations.is_empty());
    assert!(result.period_results.is_empty());
    assert_eq!(result.allocation_runs[0].result_state, "stale");
}

#[test]
fn school_year_and_period_cascades_preserve_global_students_and_courses() {
    let ctx = Context::background();
    for delete_year in [false, true] {
        let (_dir, store, old) = setup(&fixture());
        let mut input = old.input.clone();
        if delete_year {
            input.school_years.clear();
        } else {
            input.periods.clear();
        }
        let prepared = store.prepare(&ctx, &old, input).unwrap();
        assert_eq!(prepared.effects().deleted_periods, vec!["p1"]);
        store.commit(&ctx, &prepared).unwrap();
        let result = store.export(&ctx).unwrap();
        assert_eq!(result.input.students.len(), 2);
        assert_eq!(result.input.courses.len(), 1);
        assert!(result.input.participations.is_empty());
        assert!(result.input.offers.is_empty());
        assert!(result.input.wishes.is_empty());
        assert!(result.allocation_runs.is_empty());
        assert_eq!(result.input.student_years.is_empty(), delete_year);
    }
}

#[test]
fn referenced_student_deletion_is_blocked_even_when_deleting_year() {
    let (_dir, store, old) = setup(&fixture());
    let ctx = Context::background();
    let mut input = old.input.clone();
    input.students.clear();
    input.school_years.clear();
    assert!(store.prepare(&ctx, &old, input).is_err());
    assert_eq!(store.export(&ctx).unwrap(), old);
}

#[test]
fn display_and_status_changes_do_not_stale_or_change_participants() {
    let (_dir, store, old) = setup(&fixture());
    let ctx = Context::background();
    let mut input = old.input.clone();
    input.students[0].first_name = "Neuer Vorname".into();
    input.periods[0].name = "Neuer Titel".into();
    input.courses[0].leader = "Andere Leitung".into();
    input.student_years[0].status = StudentStatus::Inactive;
    let prepared = store.prepare(&ctx, &old, input).unwrap();
    assert!(prepared.effects().stale_periods.is_empty());
    store.commit(&ctx, &prepared).unwrap();
    let result = store.export(&ctx).unwrap();
    assert_eq!(result.input.participations, old.input.participations);
    assert_eq!(result.allocation_runs[0].result_state, "valid");
}

#[test]
fn invalid_or_cancelled_restore_and_sql_error_roll_back() {
    let (dir, store, old) = setup(&fixture());
    let ctx = Context::background();
    let mut invalid = old.clone();
    invalid.period_results[0].score = Score::new("0").unwrap();
    assert!(store.restore(&ctx, &old, &invalid).is_err());
    let cancelled = Context::background();
    cancelled.cancel();
    assert!(store.restore(&cancelled, &old, &old).is_err());
    let mut input = old.input.clone();
    input.courses[0].name = "Neuer Name".into();
    let prepared = store.prepare(&ctx, &old, input).unwrap();
    let db = second_connection(dir.path());
    db.execute_batch("CREATE TRIGGER reject_course BEFORE INSERT ON courses BEGIN SELECT RAISE(ABORT,'Testfehler'); END").unwrap();
    assert!(store.commit(&ctx, &prepared).is_err());
    assert_eq!(store.export(&ctx).unwrap(), old);
}

fn with_future() -> Snapshot {
    let mut snapshot = fixture();
    let mut period = snapshot.input.periods[0].clone();
    period.id = "p2".into();
    period.start = "2027-01-01".into();
    period.end = "2027-06-30".into();
    snapshot.input.periods.push(period);
    let mut day = snapshot.input.days[0].clone();
    day.id = "d2".into();
    day.period_id = "p2".into();
    snapshot.input.days.push(day);
    let mut offer = snapshot.input.offers[0].clone();
    offer.id = "o2".into();
    offer.day_id = "d2".into();
    snapshot.input.offers.push(offer);
    for id in ["s1", "s2"] {
        snapshot.input.participations.push(Participation {
            period_id: "p2".into(),
            student_id: id.into(),
        });
        snapshot.input.wishes.push(model::Wish {
            student_id: id.into(),
            day_id: "d2".into(),
            priority: 1,
            offer_id: "o2".into(),
        });
        let mut allocation = snapshot
            .allocations
            .iter()
            .find(|a| a.student_id == id)
            .unwrap()
            .clone();
        allocation.day_id = "d2".into();
        allocation.offer_id = "o2".into();
        snapshot.allocations.push(allocation);
        let mut result = snapshot
            .period_results
            .iter()
            .find(|r| r.student_id == id)
            .unwrap()
            .clone();
        result.period_id = "p2".into();
        snapshot.period_results.push(result);
    }
    let mut run = snapshot.allocation_runs[0].clone();
    run.period_id = "p2".into();
    for history in &mut run.history {
        history.mean = Some(Score::new("1").unwrap());
    }
    snapshot.allocation_runs.push(run);
    snapshot.validate(&Context::background()).unwrap();
    snapshot
}

#[test]
fn only_results_of_valid_runs_count_as_history() {
    let mut snapshot = with_future();
    assert!(snapshot.valid_results().eq(snapshot.period_results.iter()));
    snapshot.allocation_runs[0].result_state = "stale".into();
    let expected = (snapshot.period_results.iter()).filter(|r| r.period_id == "p2");
    assert!(snapshot.valid_results().eq(expected));
}

#[test]
fn removing_old_period_or_participant_stales_dependent_later_runs() {
    let ctx = Context::background();
    for remove_period in [false, true] {
        let (_dir, store, old) = setup(&with_future());
        let mut input = old.input.clone();
        if remove_period {
            input.periods.retain(|p| p.id != "p1");
        } else {
            input
                .participations
                .retain(|p| p.period_id != "p1" || p.student_id != "s1");
        }
        let prepared = store.prepare(&ctx, &old, input).unwrap();
        store.commit(&ctx, &prepared).unwrap();
        let result = store.export(&ctx).unwrap();
        assert_eq!(
            result
                .allocation_runs
                .iter()
                .find(|r| r.period_id == "p2")
                .unwrap()
                .result_state,
            "stale"
        );
    }
}

#[test]
fn changes_to_conditions_clean_wishes_and_normalize_only_affected_lists() {
    let mut original = fixture();
    let mut offer = original.input.offers[0].clone();
    offer.id = "open".into();
    original.input.offers.push(offer);
    for id in ["s1", "s2"] {
        original.input.wishes.push(model::Wish {
            student_id: id.into(),
            day_id: "d1".into(),
            priority: 2,
            offer_id: "open".into(),
        });
    }
    let (_dir, store, old) = setup(&original);
    let ctx = Context::background();
    let mut input = old.input.clone();
    let restriction = input
        .restrictions
        .iter_mut()
        .find(|r| matches!(r.condition, Condition::Attribute { .. }))
        .unwrap();
    restriction.condition = Condition::Attribute {
        attribute: "basketball".into(),
        value: crate::domain::JsonValue::Bool(false),
    };
    let prepared = store.prepare(&ctx, &old, input).unwrap();
    assert_eq!(prepared.effects().removed_wishes.len(), 2);
    assert_eq!(prepared.effects().priority_adjustments.len(), 2);
    store.commit(&ctx, &prepared).unwrap();
    let result = store.export(&ctx).unwrap();
    assert!(
        result
            .input
            .wishes
            .iter()
            .all(|w| w.offer_id == "open" && w.priority == 1)
    );
    assert_eq!(result.period_results.len(), 2);
    assert_eq!(result.allocation_runs[0].result_state, "stale");
}

#[test]
fn strict_import_rejects_new_invalid_wishes_and_keeps_unspecified_records() {
    let (_dir, store, old) = setup(&fixture());
    let ctx = Context::background();
    let mut input = model::Dataset::default();
    input.student_years.push(old.input.student_years[0].clone());
    input.student_years[0].grade = 4;
    let prepared = store
        .prepare_import(&ctx, &old, &input.clone().into(), true)
        .unwrap();
    assert_eq!(prepared.snapshot().input.students.len(), 2);
    assert_eq!(prepared.snapshot().input.student_years[1].grade, 3);
    store.commit(&ctx, &prepared).unwrap();
    let old = store.export(&ctx).unwrap();
    let mut input = model::Dataset::default();
    let mut wish = old.input.wishes[0].clone();
    wish.priority = 3;
    input.wishes.push(wish);
    assert!(
        store
            .prepare_import(&ctx, &old, &input.clone().into(), true)
            .is_err()
    );
    assert_eq!(store.export(&ctx).unwrap(), old);
    let mut input = model::Dataset::default();
    let mut year = old.input.student_years[0].clone();
    year.attributes
        .insert("basketball".into(), crate::domain::JsonValue::Bool(false));
    input.student_years.push(year);
    assert!(
        store
            .prepare_import(&ctx, &old, &input.clone().into(), true)
            .is_err()
    );
    let prepared = store
        .prepare_import(&ctx, &old, &input.clone().into(), false)
        .unwrap();
    assert_eq!(prepared.effects().removed_wishes.len(), 1);
}

#[test]
fn adding_participant_keeps_existing_means_and_stales_future() {
    let (_dir, store, old) = setup(&with_future());
    let ctx = Context::background();
    let mut input = old.input.clone();
    let mut student = input.students[0].clone();
    student.id = "s3".into();
    input.students.push(student);
    let mut year = input.student_years[0].clone();
    year.student_id = "s3".into();
    year.status = StudentStatus::Inactive;
    input.student_years.push(year);
    input.participations.push(Participation {
        period_id: "p1".into(),
        student_id: "s3".into(),
    });
    let prepared = store.prepare(&ctx, &old, input).unwrap();
    store.commit(&ctx, &prepared).unwrap();
    let result = store.export(&ctx).unwrap();
    assert_eq!(result.period_results.len(), 4);
    assert!(
        result
            .allocation_runs
            .iter()
            .all(|r| r.result_state == "stale")
    );
}

#[test]
fn saving_same_candidate_keeps_future_valid_and_bad_candidate_writes_nothing() {
    let (_dir, store, old) = setup(&with_future());
    let ctx = Context::background();
    let allocations: Vec<_> = old
        .allocations
        .iter()
        .filter(|a| a.day_id == "d1")
        .cloned()
        .collect();
    let results: Vec<_> = old
        .period_results
        .iter()
        .filter(|r| r.period_id == "p1")
        .cloned()
        .collect();
    let run = &old.allocation_runs[0];
    store
        .save_allocation(&ctx, &old, run, &allocations, &results, &[])
        .unwrap();
    assert_eq!(store.export(&ctx).unwrap(), old);
    // Ein Schüler, auf den noch etwas verweist, wird nicht mitgelöscht und nichts gespeichert.
    let student = [old.input.students[0].id.clone()];
    assert!(
        store
            .save_allocation(&ctx, &old, run, &allocations, &results, &student)
            .is_err()
    );
    assert_eq!(store.export(&ctx).unwrap(), old);
    assert!(
        store
            .save_allocation(&ctx, &old, run, &allocations[..1], &results, &[])
            .is_err()
    );
    assert_eq!(store.export(&ctx).unwrap(), old);
    let mut tampered = run.clone();
    tampered.value.total_score = Score::new("0").unwrap();
    assert!(
        store
            .save_allocation(&ctx, &old, &tampered, &allocations, &results, &[])
            .is_err()
    );
}

#[test]
fn stale_partial_snapshot_restores_without_recalculation() {
    let mut original = fixture();
    original.allocations.clear();
    original.period_results.clear();
    let run = &mut original.allocation_runs[0];
    run.result_state = "stale".into();
    run.status = "feasible".into();
    run.proven_stages.clear();
    run.stage_statuses.clear();
    run.history.clear();
    let (_dir, store, loaded) = setup(&original);
    assert_eq!(loaded.allocation_runs, original.allocation_runs);
    let ctx = Context::background();
    let mut bytes = vec![];
    encode_backup(&ctx, &mut bytes, &loaded).unwrap();
    let decoded = decode_backup(&ctx, bytes.as_slice()).unwrap();
    store.restore(&ctx, &loaded, &decoded).unwrap();
    assert_eq!(store.export(&ctx).unwrap(), loaded);
}

#[test]
fn failed_backup_export_writes_nothing_and_duplicate_wishes_cannot_be_normalized_away() {
    let (_dir, store, old) = setup(&fixture());
    let ctx = Context::background();
    let mut invalid = old.clone();
    invalid.allocations[0].score = Score::new("0").unwrap();
    let mut output = vec![];
    assert!(encode_backup(&ctx, &mut output, &invalid).is_err());
    assert!(output.is_empty());
    let mut input = old.input.clone();
    input.wishes.push(input.wishes[0].clone());
    assert!(store.prepare(&ctx, &old, input).is_err());
}

#[test]
fn new_ineligible_wish_is_reported_and_strict_import_rejects_it() {
    let (_dir, store, old) = setup(&fixture());
    let ctx = Context::background();
    let mut input = model::Dataset::default();
    let mut offer = old.input.offers[0].clone();
    offer.id = "closed".into();
    input.offers.push(offer);
    input.restrictions.push(model::Restriction {
        offer_id: "closed".into(),
        condition: Condition::Attribute {
            attribute: "missing".into(),
            value: crate::domain::JsonValue::Bool(true),
        },
    });
    input.wishes.push(model::Wish {
        student_id: "s1".into(),
        day_id: "d1".into(),
        priority: 2,
        offer_id: "closed".into(),
    });
    assert!(
        store
            .prepare_import(&ctx, &old, &input.clone().into(), true)
            .is_err()
    );
    let prepared = store
        .prepare_import(&ctx, &old, &input.clone().into(), false)
        .unwrap();
    assert_eq!(prepared.effects().rejected_wishes.len(), 1);
    assert!(prepared.effects().removed_wishes.is_empty());
    assert_eq!(store.export(&ctx).unwrap(), old);
}

#[test]
fn changed_candidate_invalidates_later_history_and_replaces_root_atomically() {
    let (_dir, store, old) = setup(&with_future());
    let ctx = Context::background();
    let mut input = old.input.clone();
    input.wishes.retain(|w| w.day_id != "d1");
    let prepared = store.prepare(&ctx, &old, input).unwrap();
    store.commit(&ctx, &prepared).unwrap();
    let stale = store.export(&ctx).unwrap();
    let mut allocations: Vec<_> = stale
        .allocations
        .iter()
        .filter(|a| a.day_id == "d1")
        .cloned()
        .collect();
    for a in &mut allocations {
        a.priority = None;
        a.score = Score::new("0").unwrap();
    }
    let mut means: Vec<_> = stale
        .period_results
        .iter()
        .filter(|r| r.period_id == "p1")
        .cloned()
        .collect();
    for m in &mut means {
        m.score = Score::new("0").unwrap();
    }
    let mut run = old.allocation_runs[0].clone();
    run.value.total_score = Score::new("0").unwrap();
    run.value.students_without_fulfilled_wish = 2;
    store
        .save_allocation(&ctx, &stale, &run, &allocations, &means, &[])
        .unwrap();
    let result = store.export(&ctx).unwrap();
    assert_eq!(result.allocation_runs[0].result_state, "valid");
    assert_eq!(result.allocation_runs[1].result_state, "stale");
    assert_eq!(result.period_results[0].score, Score::new("0").unwrap());
}

#[test]
fn overridden_permanent_attributes_do_not_affect_results() {
    let mut snapshot = with_future();
    snapshot.input.student_years[0]
        .attributes
        .insert("haus".into(), crate::json_value!(2));
    let (_dir, store, old) = setup(&snapshot);
    let ctx = Context::background();
    let mut input = old.input.clone();
    input.students[0]
        .attributes
        .insert("haus".into(), crate::json_value!(3));
    let prepared = store.prepare(&ctx, &old, input).unwrap();
    assert!(prepared.effects().stale_periods.is_empty());
}

#[test]
fn student_data_affects_only_results_of_periods_with_a_condition_on_it() {
    let ctx = Context::background();
    // Nobody wishes for this offer, so a changed eligibility rejects no wish.
    let with_condition = |day: &str, condition: Condition| {
        let mut snapshot = with_future();
        let mut offer = snapshot.input.offers[0].clone();
        offer.id = "unwished".into();
        offer.day_id = day.into();
        snapshot.input.offers.push(offer);
        snapshot.input.restrictions.push(model::Restriction {
            offer_id: "unwished".into(),
            condition,
        });
        snapshot
    };
    let grades = || Condition::Grades { value: vec![4] };
    let member = || Condition::Attribute {
        attribute: "member".into(),
        value: crate::json_value!(null),
    };
    let stale = |snapshot: &Snapshot, change: fn(&mut model::Dataset)| {
        let (_dir, store, old) = setup(snapshot);
        let mut input = old.input.clone();
        change(&mut input);
        let prepared = store.prepare(&ctx, &old, input).unwrap();
        assert!(prepared.effects().removed_wishes.is_empty());
        prepared.effects().stale_periods.clone()
    };
    let next_grade = |input: &mut model::Dataset| input.student_years[0].grade = 4;
    // An explicit null is a value, unlike a missing attribute.
    let join = |input: &mut model::Dataset| {
        let attributes = &mut input.students[0].attributes;
        attributes.insert("member".into(), crate::json_value!(null));
    };
    assert!(stale(&with_future(), next_grade).is_empty());
    assert!(stale(&with_future(), join).is_empty());
    assert!(stale(&with_condition("d1", member()), next_grade).is_empty());
    assert!(stale(&with_condition("d1", grades()), join).is_empty());
    // The later period follows through its history, but never the other way round.
    for (day, expected) in [("d1", vec!["p1", "p2"]), ("d2", vec!["p2"])] {
        assert_eq!(stale(&with_condition(day, grades()), next_grade), expected);
        assert_eq!(stale(&with_condition(day, member()), join), expected);
    }
}

#[test]
fn an_offer_keeps_its_course() {
    let ctx = Context::background();
    let mut snapshot = fixture();
    let mut course = snapshot.input.courses[0].clone();
    course.id = "c2".into();
    course.name = "Schach".into();
    snapshot.input.courses.push(course);
    snapshot.input.course_aliases.push(CourseAlias {
        id: "external".into(),
        course_id: "c1".into(),
    });
    let (_dir, store, old) = setup(&snapshot);
    let mut input = old.input.clone();
    input.offers[0].course_id = "c2".into();
    let import = |course: &str| {
        let text = format!(
            r#"{{"schema_version":1,"offers":[{{"id":"o1","day_id":"d1","course_id":"{course}"}}]}}"#
        );
        let input = model::decode_import(&ctx, text.as_bytes()).unwrap();
        store.prepare_import(&ctx, &old, &input, false)
    };
    for error in [
        store.prepare(&ctx, &old, input.clone()).unwrap_err(),
        import("c2").unwrap_err(),
    ] {
        assert!(error.to_string().contains("festen Kurs"), "{error}");
    }
    // Another ID of the same course changes nothing.
    assert_eq!(import("external").unwrap().snapshot().input, old.input);
    // A new offer replaces the former one together with its wishes.
    input.offers[0].id = "o-new".into();
    let prepared = store.prepare(&ctx, &old, input).unwrap();
    assert_eq!(prepared.effects().deleted_offers, ["o1"]);
    assert_eq!(prepared.effects().removed_wishes.len(), 2);
}

#[test]
fn direct_cascade_removes_school_year_dependents_and_protects_global_students() {
    let (dir, _store, _) = setup(&fixture());
    let db = second_connection(dir.path());
    db.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    assert!(
        db.execute("DELETE FROM students WHERE id='s1'", [])
            .is_err()
    );
    db.execute("DELETE FROM school_years WHERE start_year=2026", [])
        .unwrap();
    for table in [
        "periods",
        "participations",
        "student_years",
        "offers",
        "wishes",
        "allocations",
        "period_results",
        "allocation_runs",
        "allocation_run_history",
    ] {
        assert_eq!(
            db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0,
            "{table}"
        );
    }
    assert_eq!(
        db.query_row("SELECT count(*) FROM students", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );
}

#[test]
fn students_can_be_deleted_only_together_with_their_last_references() {
    let (_dir, store, old) = setup(&with_future());
    let ctx = Context::background();
    let mut input = old.input.clone();
    input.students.clear();
    assert!(store.prepare(&ctx, &old, input.clone()).is_err());
    // Ohne Schuljahresdaten schützt noch der Laufnachweis.
    input.student_years.clear();
    input.participations.clear();
    let error = store.prepare(&ctx, &old, input.clone()).unwrap_err();
    assert!(error.to_string().contains("Laufnachweis"), "{error}");
    input.school_years.clear();
    assert!(store.prepare(&ctx, &old, input.clone()).is_err());
    input.periods.clear();
    let prepared = store.prepare(&ctx, &old, input).unwrap();
    let deleted = old.input.students.iter().map(|s| s.id.clone());
    assert_eq!(
        prepared.effects().deleted_students,
        deleted.collect::<Vec<_>>()
    );
    store.commit(&ctx, &prepared).unwrap();
    let next = store.export(&ctx).unwrap();
    assert!(next.input.students.is_empty() && next.allocation_runs.is_empty());
}

#[test]
fn merging_courses_preserves_canonical_identity_and_maps_offer_aliases() {
    let (_dir, store, old) = setup(&fixture());
    let ctx = Context::background();
    let mut input = model::Dataset::default();
    let mut course = old.input.courses[0].clone();
    course.id = "alias".into();
    input.courses.push(course);
    let mut offer = old.input.offers[0].clone();
    offer.id = "o-new".into();
    offer.course_id = "alias".into();
    input.offers.push(offer);
    let prepared = store
        .prepare_import(&ctx, &old, &input.clone().into(), true)
        .unwrap();
    let next = prepared.snapshot();
    assert_eq!(next.input.courses.len(), 1);
    assert_eq!(
        next.input
            .offers
            .iter()
            .find(|o| o.id == "o-new")
            .unwrap()
            .course_id,
        "c1"
    );
}

#[test]
fn partial_json_import_is_validated_against_the_stored_snapshot() {
    let (_dir, store, old) = setup(&fixture());
    let ctx = Context::background();
    let input=model::decode_import(&ctx,br#"{"schema_version":1,"student_years":[{"start_year":2026,"student_id":"s1","grade":4,"status":"active","attributes":{"basketball":true}}]}"#.as_slice()).unwrap();
    assert!(model::validate(&ctx, &input.data).is_err());
    let prepared = store.prepare_import(&ctx, &old, &input, true).unwrap();
    store.commit(&ctx, &prepared).unwrap();
    let result = store.export(&ctx).unwrap();
    assert_eq!(result.input.student_years[0].grade, 4);
    assert_eq!(result.input.student_years[1].grade, 3);
    // No condition of this period names the grade.
    assert_eq!(result.allocation_runs[0].result_state, "valid");
}

#[test]
fn history_references_protect_students_after_participation_is_removed() {
    let (dir, store, old) = setup(&fixture());
    let ctx = Context::background();
    let mut input = old.input.clone();
    input.participations.clear();
    input.student_years.clear();
    let prepared = store.prepare(&ctx, &old, input).unwrap();
    store.commit(&ctx, &prepared).unwrap();
    let next = store.export(&ctx).unwrap();
    let db = second_connection(dir.path());
    db.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    assert!(
        db.execute("DELETE FROM students WHERE id='s1'", [])
            .is_err()
    );
    let mut invalid = next.clone();
    invalid.input.students.retain(|s| s.id != "s1");
    assert!(store.restore(&ctx, &next, &invalid).is_err());
}

/// A student only takes part in the later period, then also in the former one. Returns the state
/// of the later run after the first allocation of the former period with this student.
fn later_state_after_first_score(wished: bool) -> String {
    let mut snapshot = with_future();
    let mut student = snapshot.input.students[0].clone();
    student.id = "s3".into();
    snapshot.input.students.push(student);
    let mut year = snapshot.input.student_years[0].clone();
    year.student_id = "s3".into();
    snapshot.input.student_years.push(year);
    snapshot
        .input
        .participations
        .retain(|p| p.period_id != "p2");
    snapshot.input.participations.push(Participation {
        period_id: "p2".into(),
        student_id: "s3".into(),
    });
    snapshot.input.wishes.retain(|w| w.day_id != "d2");
    snapshot.input.wishes.push(model::Wish {
        student_id: "s3".into(),
        day_id: "d2".into(),
        offer_id: "o2".into(),
        priority: 1,
    });
    snapshot.allocations.retain(|a| a.day_id != "d2");
    let mut allocation = snapshot.allocations[0].clone();
    allocation.student_id = "s3".into();
    allocation.day_id = "d2".into();
    allocation.offer_id = "o2".into();
    snapshot.allocations.push(allocation);
    snapshot.period_results.retain(|r| r.period_id != "p2");
    snapshot.period_results.push(PeriodResult {
        student_id: "s3".into(),
        period_id: "p2".into(),
        score: Score::new("1").unwrap(),
    });
    snapshot.allocation_runs[1].history = vec![AllocationHistory {
        student_id: "s3".into(),
        mean: None,
        weight: "0".into(),
    }];
    snapshot.allocation_runs[1].value.total_score = Score::new("1").unwrap();
    let (_dir, store, old) = setup(&snapshot);
    let ctx = Context::background();
    let mut input = old.input.clone();
    input.participations.push(Participation {
        period_id: "p1".into(),
        student_id: "s3".into(),
    });
    if wished {
        let mut wish = input.wishes[0].clone();
        assert_eq!(wish.day_id, "d1");
        wish.student_id = "s3".into();
        input.wishes.push(wish);
    }
    let prepared = store.prepare(&ctx, &old, input).unwrap();
    store.commit(&ctx, &prepared).unwrap();
    let current = store.export(&ctx).unwrap();
    assert_eq!(current.allocation_runs[1].result_state, "valid");
    let mut allocations: Vec<_> = current
        .allocations
        .iter()
        .filter(|a| a.day_id == "d1")
        .cloned()
        .collect();
    let mut a = allocations[0].clone();
    a.student_id = "s3".into();
    if !wished {
        a.priority = None;
        a.score = Score::new("0").unwrap();
    }
    let score = a.score.clone();
    allocations.push(a);
    let mut means: Vec<_> = current
        .period_results
        .iter()
        .filter(|r| r.period_id == "p1")
        .cloned()
        .collect();
    means.push(PeriodResult {
        student_id: "s3".into(),
        period_id: "p1".into(),
        score,
    });
    let mut run = old.allocation_runs[0].clone();
    run.history.push(AllocationHistory {
        student_id: "s3".into(),
        mean: None,
        weight: "0".into(),
    });
    if wished {
        run.value.total_score = Score::new("3").unwrap();
    } else {
        run.value.students_without_fulfilled_wish = 1;
    }
    store
        .save_allocation(&ctx, &current, &run, &allocations, &means, &[])
        .unwrap();
    let result = store.export(&ctx).unwrap();
    assert_eq!(result.allocation_runs[0].result_state, "valid");
    result.allocation_runs[1].result_state.clone()
}

#[test]
fn first_score_for_added_student_invalidates_a_later_run_that_previously_had_no_history() {
    assert_eq!(later_state_after_first_score(true), "stale");
}

#[test]
fn results_without_a_wish_are_no_history_and_keep_later_runs_valid() {
    assert_eq!(later_state_after_first_score(false), "valid");
}

#[test]
fn backup_rejects_ambiguous_course_names_before_writing() {
    let mut snapshot = fixture();
    let mut course = snapshot.input.courses[0].clone();
    course.id = "duplicate".into();
    snapshot.input.courses.push(course);
    let mut bytes = vec![];
    assert!(encode_backup(&Context::background(), &mut bytes, &snapshot).is_err());
    assert!(bytes.is_empty());
}

#[test]
fn nonparticipant_wish_is_reported_in_lenient_import_and_rejected_in_strict_import() {
    let mut source = fixture();
    source.allocations.clear();
    source.period_results.clear();
    source.allocation_runs.clear();
    source.input.participations.retain(|p| p.student_id != "s2");
    source.input.wishes.retain(|w| w.student_id != "s2");
    let (_dir, store, old) = setup(&source);
    let ctx = Context::background();
    let wish = model::Wish {
        student_id: "s2".into(),
        day_id: "d1".into(),
        offer_id: "o1".into(),
        priority: 1,
    };
    let mut input = model::Dataset::default();
    input.wishes.push(wish.clone());
    assert!(
        store
            .prepare_import(&ctx, &old, &input.clone().into(), true)
            .is_err()
    );
    assert_eq!(store.export(&ctx).unwrap(), old);
    let prepared = store
        .prepare_import(&ctx, &old, &input.clone().into(), false)
        .unwrap();
    assert_eq!(rejected(&prepared), vec![wish]);
    assert!(prepared.effects().removed_wishes.is_empty());
    store.commit(&ctx, &prepared).unwrap();
    assert_eq!(store.export(&ctx).unwrap().input.wishes, old.input.wishes);
}

#[test]
fn wishes_follow_an_offer_only_if_the_same_import_names_its_new_day() {
    let mut source = fixture();
    source.allocations.clear();
    source.period_results.clear();
    source.allocation_runs.clear();
    source.input.days.push(crate::domain::Day {
        id: "other-day".into(),
        period_id: "p1".into(),
        weekday: 4,
    });
    let mut offer = source.input.offers[0].clone();
    offer.id = "other".into();
    offer.day_id = "other-day".into();
    source.input.offers.push(offer);
    let wish = |day: &str, offer: &str, priority| model::Wish {
        student_id: "s1".into(),
        day_id: day.into(),
        offer_id: offer.into(),
        priority,
    };
    source.input.wishes = vec![wish("d1", "o1", 1), wish("other-day", "other", 1)];
    let (_dir, store, old) = setup(&source);
    let ctx = Context::background();
    let mut input = model::Dataset::default();
    let mut moved = old.input.offers[0].clone();
    assert_eq!((moved.id.as_str(), moved.day_id.as_str()), ("o1", "d1"));
    moved.day_id = "other-day".into();
    input.offers.push(moved);

    // A wish for the former day is reported and does not displace anything.
    input.wishes = vec![wish("d1", "o1", 1)];
    assert!(
        store
            .prepare_import(&ctx, &old, &input.clone().into(), true)
            .is_err()
    );
    let prepared = store
        .prepare_import(&ctx, &old, &input.clone().into(), false)
        .unwrap();
    assert_eq!(rejected(&prepared), vec![wish("d1", "o1", 1)]);
    assert_eq!(prepared.effects().removed_wishes, [wish("d1", "o1", 1)]);
    let kept = &prepared.snapshot().input.wishes;
    assert_eq!(*kept, [wish("other-day", "other", 1)]);

    // A wish for the new day applies at once, so repeating the import changes nothing.
    for (priority, replaced) in [(2, false), (1, true)] {
        input.wishes = vec![wish("other-day", "o1", priority)];
        let first = store
            .prepare_import(&ctx, &old, &input.clone().into(), false)
            .unwrap();
        assert!(rejected(&first).is_empty());
        let lost = first
            .effects()
            .removed_wishes
            .contains(&wish("other-day", "other", 1));
        assert_eq!(lost, replaced);
        let ctx = Context::background();
        let (_dir, store, _) = setup(&source);
        store.commit(&ctx, &first).unwrap();
        let saved = store.export(&ctx).unwrap();
        assert!(saved.input.wishes.iter().any(|w| w.offer_id == "o1"));
        let again = store
            .prepare_import(&ctx, &saved, &input.clone().into(), true)
            .unwrap();
        assert_eq!(*again.snapshot(), saved);
    }
}

/// Every list with up to `most` of these offers at different priorities.
fn rankings<'a>(offers: &[&'a str], ranks: i64, most: usize) -> Vec<Vec<(&'a str, i64)>> {
    let mut lists = vec![vec![]];
    for offer in offers {
        for list in lists.clone() {
            for rank in 1..=ranks {
                if list.len() < most && list.iter().all(|(_, used)| *used != rank) {
                    let mut longer = list.clone();
                    longer.push((*offer, rank));
                    lists.push(longer);
                }
            }
        }
    }
    lists
}

#[test]
fn repeating_any_import_changes_nothing_and_keeps_every_wish_with_a_free_priority() {
    let ctx = Context::background();
    let mut stored = Snapshot {
        input: fixture().input,
        ..Snapshot::default()
    };
    let input = &mut stored.input;
    input.wishes.clear();
    input.restrictions.clear();
    input.days.push(crate::domain::Day {
        id: "other-day".into(),
        period_id: "p1".into(),
        weekday: 4,
    });
    let offer = std::mem::take(&mut input.offers).remove(0);
    for id in ["a", "b", "c", "x"] {
        let mut offer = offer.clone();
        offer.id = id.into();
        input.offers.push(offer);
    }
    input.periods[0].max_wishes = 3;
    input.periods[0].scores = vec![Score::new("1").unwrap(); 3];
    let list = |ranks: &[(&str, i64)]| -> Vec<model::Wish> {
        (ranks.iter())
            .map(|(offer, priority)| model::Wish {
                student_id: "s1".into(),
                day_id: "d1".into(),
                offer_id: (*offer).into(),
                priority: *priority,
            })
            .collect()
    };
    let import = |old: &Snapshot, input: &model::Dataset| {
        let (next, rejected, adjustments) =
            merge::merge_input(&ctx, &old.input, &input.clone().into()).unwrap();
        let prepared = changes::prepare(&ctx, old, next, rejected, adjustments).unwrap();
        prepared.snapshot().clone()
    };
    // The import may also lower the limit and make the stored offer "a" unusable.
    for (max, change) in [(3, ""), (2, ""), (3, "moved"), (2, "moved"), (3, "barred")] {
        let mut base = model::Dataset::default();
        let mut period = stored.input.periods[0].clone();
        period.max_wishes = max;
        period.scores.truncate(max as usize);
        base.periods.push(period);
        let mut offer = stored.input.offers[0].clone();
        match change {
            "moved" => {
                offer.day_id = "other-day".into();
                base.offers.push(offer);
            }
            "barred" => base.restrictions.push(model::Restriction {
                offer_id: offer.id,
                condition: Condition::Genders {
                    value: vec!["nobody".into()],
                },
            }),
            _ => {}
        }
        for before in rankings(&["a", "b", "c"], 3, 3) {
            let mut old = stored.clone();
            old.input.wishes = list(&before);
            old.input.wishes.sort_by_key(|w| w.priority);
            for named in rankings(&["a", "b", "x"], 3, 2) {
                let name = format!("{before:?} + {named:?}, max {max}, {change}");
                let mut input = base.clone();
                input.wishes = list(&named);
                let first = import(&old, &input);
                assert_eq!(import(&first, &input), first, "{name}");

                let mut result = first.input.wishes;
                result.sort_by_key(|w| w.priority);
                let result: Vec<_> = result.iter().map(|w| w.offer_id.as_str()).collect();
                let usable = |offer: &str| change.is_empty() || offer != "a";
                let named: Vec<_> = (named.into_iter())
                    .filter(|(offer, priority)| usable(offer) && *priority <= max)
                    .collect();
                let known = |offer: &str| before.iter().any(|(stored, _)| *stored == offer);
                let mut kept: Vec<_> = (before.iter())
                    .filter(|(offer, priority)| {
                        usable(offer)
                            && (named.iter())
                                .all(|n| n.0 != *offer && (n.1 != *priority || known(n.0)))
                    })
                    .collect();
                kept.sort_by_key(|(_, priority)| *priority);
                assert!(named.iter().all(|n| result.contains(&n.0)), "{name}");
                let count = (named.len() + kept.len()).min(max as usize);
                assert_eq!(result.len(), count, "{name}");
                // The other wishes keep their order; only the last ones may not fit any more.
                let others = result.iter().filter(|r| named.iter().all(|n| n.0 != **r));
                assert!(
                    others.eq(kept.iter().map(|k| &k.0).take(count - named.len())),
                    "{name}"
                );
            }
        }
    }
}

#[test]
fn moving_period_across_another_period_stales_both_old_and_new_history_dependents() {
    let ctx = Context::background();
    for (period, start, end) in [
        ("p1", "2027-07-01", "2027-12-31"),
        ("p2", "2026-01-01", "2026-06-30"),
    ] {
        let (_dir, store, old) = setup(&with_future());
        let mut input = old.input.clone();
        let moved = input.periods.iter_mut().find(|p| p.id == period).unwrap();
        moved.start = start.into();
        moved.end = end.into();
        let prepared = store.prepare(&ctx, &old, input).unwrap();
        assert_eq!(prepared.effects().stale_periods.len(), 2);
        store.commit(&ctx, &prepared).unwrap();
        let next = store.export(&ctx).unwrap();
        assert!(
            next.allocation_runs
                .iter()
                .all(|r| r.result_state == "stale")
        );
    }
}

#[test]
fn invalid_wish_references_are_reported_leniently_and_abort_strict_import() {
    let (_dir, store, old) = setup(&fixture());
    let ctx = Context::background();
    for (day, offer) in [("d1", "missing-offer"), ("missing-day", "o1")] {
        let wish = model::Wish {
            student_id: "s1".into(),
            day_id: day.into(),
            offer_id: offer.into(),
            priority: 2,
        };
        let mut input = model::Dataset::default();
        input.wishes.push(wish.clone());
        assert!(
            store
                .prepare_import(&ctx, &old, &input.clone().into(), true)
                .is_err()
        );
        let prepared = store
            .prepare_import(&ctx, &old, &input.clone().into(), false)
            .unwrap();
        assert_eq!(rejected(&prepared), vec![wish]);
        assert_eq!(store.export(&ctx).unwrap(), old);
    }
}

#[test]
fn attributes_and_scores_stay_with_their_own_records() {
    let mut original = fixture();
    let number = |n: i64| crate::json_value!(n);
    // Insertion order differs from the stored order on purpose.
    original.input.students.reverse();
    for (i, student) in (1..).zip(&mut original.input.students) {
        student
            .attributes
            .extend([("a".into(), number(i)), ("b".into(), number(i * 10))]);
    }
    for (i, year) in (1..).zip(&mut original.input.student_years) {
        year.attributes.insert("a".into(), number(i * 100));
    }
    let (_dir, _store, loaded) = setup(&original);
    for student in &original.input.students {
        assert!(loaded.input.students.contains(student));
    }
    for year in &original.input.student_years {
        assert!(loaded.input.student_years.contains(year));
    }
    assert!(loaded.input.students.is_sorted_by_key(|s| &s.id));
    assert_eq!(loaded.input.periods, original.input.periods);
    assert_eq!(loaded.input.courses, original.input.courses);
    assert_eq!(loaded.input.offers, original.input.offers);
}

#[test]
fn state_too_deep_for_a_backup_is_not_stored() {
    let ctx = Context::background();
    let (_dir, store, old) = setup(&fixture());
    // Valid on its own, but too deep inside the complete document.
    let depth = 9_999;
    let text = format!("{}{}", "[".repeat(depth), "]".repeat(depth));
    let mut next = old.clone();
    next.input.students[0]
        .attributes
        .insert("deep".into(), parse_json_value(&text).unwrap());
    let error = store.restore(&ctx, &old, &next).unwrap_err();
    assert!(error.to_string().contains("maximale Tiefe"), "{error:#}");
    assert_eq!(store.export(&ctx).unwrap(), old);
}

#[test]
fn commit_detects_a_change_made_after_the_preview() {
    let ctx = Context::background();
    let (_dir, store, old) = setup(&fixture());
    let mut first = old.input.clone();
    first.students[0].first_name = "Erste".into();
    let mut second = old.input.clone();
    second.students[0].first_name = "Zweite".into();
    let first = store.prepare(&ctx, &old, first).unwrap();
    let second = store.prepare(&ctx, &old, second).unwrap();
    store.commit(&ctx, &first).unwrap();
    let error = store.commit(&ctx, &second).unwrap_err();
    assert_eq!(crate::application::describe(&error).code, "conflict");
    assert_eq!(store.export(&ctx).unwrap(), *first.snapshot());
}

#[test]
fn partial_imports_keep_and_resolve_stored_course_aliases() {
    let ctx = Context::background();
    let mut snapshot = fixture();
    snapshot.input.course_aliases = vec![crate::domain::CourseAlias {
        id: "external".into(),
        course_id: "c1".into(),
    }];
    let (_dir, store, old) = setup(&snapshot);
    let external = |next: &Snapshot| {
        let aliases = &next.input.course_aliases;
        aliases
            .iter()
            .any(|a| a.id == "external" && a.course_id == "c1")
    };
    let empty = model::Dataset::default();
    let prepared = store
        .prepare_import(&ctx, &old, &empty.clone().into(), true)
        .unwrap();
    store.commit(&ctx, &prepared).unwrap();
    let stored = store.export(&ctx).unwrap();
    assert!(external(&stored));

    // An offer may still use the other ID, without naming the course again.
    let mut offer = stored.input.offers[0].clone();
    offer.id = "o-new".into();
    offer.course_id = "external".into();
    let input = model::Dataset {
        offers: vec![offer],
        ..Default::default()
    };
    let prepared = store
        .prepare_import(&ctx, &stored, &input.clone().into(), true)
        .unwrap();
    let next = prepared.snapshot();
    let added = next.input.offers.iter().find(|o| o.id == "o-new").unwrap();
    assert_eq!(added.course_id, "c1");
    assert!(external(next));

    // The ID stays with its course even if an import gives it another one.
    let mut other = stored.input.courses[0].clone();
    other.id = "c-new".into();
    other.name = "Neuer Kurs".into();
    let input = model::Dataset {
        courses: vec![other],
        course_aliases: vec![crate::domain::CourseAlias {
            id: "external".into(),
            course_id: "c-new".into(),
        }],
        ..Default::default()
    };
    let error = store.prepare_import(&ctx, &stored, &input.clone().into(), false);
    assert!(error.err().unwrap().to_string().contains("external"));
}

#[test]
fn aliases_of_a_course_stored_under_another_id_point_to_that_course() {
    let ctx = Context::background();
    let (_dir, store, old) = setup(&fixture());
    let alias = |id: &str, course_id: &str| crate::domain::CourseAlias {
        id: id.into(),
        course_id: course_id.into(),
    };
    let mut course = old.input.courses[0].clone();
    course.id = "extern".into();
    let mut input = model::Dataset {
        courses: vec![course],
        course_aliases: vec![alias("extern", "extern"), alias("older", "extern")],
        ..Default::default()
    };
    let prepared = store
        .prepare_import(&ctx, &old, &input.clone().into(), true)
        .unwrap();
    assert_eq!(
        prepared.snapshot().input.course_aliases,
        [alias("extern", "c1"), alias("older", "c1")]
    );
    assert_eq!(prepared.snapshot().input.courses, old.input.courses);

    input.course_aliases = vec![alias("unknown", "unknown")];
    assert!(
        store
            .prepare_import(&ctx, &old, &input.clone().into(), false)
            .is_err()
    );
}

#[test]
fn waiting_for_the_shared_connection_honors_the_deadline() {
    let (_dir, store, _) = setup(&fixture());
    let _held = store.database.lock(&Context::background()).unwrap();
    let ctx = Context::background().with_timeout(std::time::Duration::from_millis(30));
    let error = store.export(&ctx).unwrap_err();
    assert!(error.is::<crate::context::DeadlineExceeded>(), "{error:#}");
}

/// All optional fields are filled; `c1` is also known as `alias`.
fn with_optional_fields() -> Snapshot {
    let mut snapshot = fixture();
    snapshot.input.offers[0].variant = "A".into();
    snapshot.input.course_aliases.push(CourseAlias {
        id: "alias".into(),
        course_id: "c1".into(),
    });
    snapshot
}

/// A file that mentions one stored record of each kind, with the given optional fields.
fn mentioned(attributes: &str, year: &str, leader: &str, variant: &str) -> model::Import {
    let text = format!(
        r#"{{"schema_version":1,
        "students":[{{"id":"s1","first_name":"Neu","last_name":"Beispiel","gender":"female"{attributes}}}],
        "student_years":[{{"start_year":2026,"student_id":"s1","grade":3,"status":"active"{year}}}],
        "courses":[{{"id":"c1","name":"Basketball"{leader}}}],
        "offers":[{{"id":"o1","day_id":"d1","course_id":"c1"{variant}}}]}}"#
    );
    model::decode_import(&Context::background(), text.as_bytes()).unwrap()
}

#[test]
fn import_keeps_fields_the_file_does_not_mention() {
    let (_dir, store, old) = setup(&with_optional_fields());
    let ctx = Context::background();
    let input = mentioned("", "", "", "");
    let prepared = store.prepare_import(&ctx, &old, &input, true).unwrap();
    assert!(prepared.effects().removed_values.is_empty());
    assert!(prepared.effects().stale_periods.is_empty());
    let mut expected = old.clone();
    expected.input.students[0].first_name = "Neu".into();
    assert_eq!(*prepared.snapshot(), expected);
    store.commit(&ctx, &prepared).unwrap();
    let again = store.prepare_import(&ctx, &expected, &input, true).unwrap();
    assert_eq!(*again.snapshot(), expected);
    // A complete replacement describes the whole state, so missing means empty there.
    let mut data = expected.input.clone();
    data.students[0] = input.data.students[0].clone();
    data.student_years[0] = input.data.student_years[0].clone();
    data.courses = input.data.courses.clone();
    data.offers = input.data.offers.clone();
    data.wishes.clear();
    let replaced = store.prepare(&ctx, &expected, data).unwrap();
    let next = &replaced.snapshot().input;
    assert!(next.students[0].attributes.is_empty() && next.student_years[0].attributes.is_empty());
    assert!(next.student_years[0].home_group.is_empty());
    assert!(next.courses[0].leader.is_empty() && next.offers[0].variant.is_empty());
    let removed = replaced.effects().removed_values.iter();
    let removed: Vec<_> = removed.map(|v| v.to_string()).collect();
    assert_eq!(
        removed,
        [
            r#"Schüler "s1": Gespeicherte Attribute entfallen: {"haus":1}"#,
            r#"Schüler "s1", Schuljahr 2026: Gespeicherte Attribute entfallen: {"basketball":true}"#,
            r#"Schüler "s1", Schuljahr 2026: Gespeicherte Stammgruppe entfällt: "Koalas""#,
            r#"Kurs "c1": Gespeicherte Kursleitung entfällt: "Beispielleitung""#,
            r#"Angebot "o1": Gespeicherte Variante entfällt: "A""#,
        ]
    );
}

#[test]
fn omitted_fields_of_new_records_are_empty() {
    let (_dir, store, old) = setup(&with_optional_fields());
    let ctx = Context::background();
    let text = r#"{"schema_version":1,
        "students":[{"id":"s3","first_name":"Neu","last_name":"Beispiel","gender":"female"}],
        "student_years":[{"start_year":2026,"student_id":"s3","grade":3,"status":"active"}],
        "courses":[{"id":"c2","name":"Schach"}],
        "offers":[{"id":"o2","day_id":"d1","course_id":"c2"}]}"#;
    let input = model::decode_import(&ctx, text.as_bytes()).unwrap();
    let prepared = store.prepare_import(&ctx, &old, &input, true).unwrap();
    assert!(prepared.effects().removed_values.is_empty());
    let next = &prepared.snapshot().input;
    assert!(next.students[2].attributes.is_empty() && next.student_years[2].attributes.is_empty());
    assert!(next.student_years[2].home_group.is_empty());
    assert!(next.courses[1].leader.is_empty() && next.offers[1].variant.is_empty());
    assert_eq!(next.offers[0].variant, "A");
}

#[test]
fn removed_values_are_shown_without_control_characters() {
    let value = RemovedValue {
        collection: "offers",
        id: "o1".into(),
        start_year: None,
        field: "variant",
        value: "a\n\u{9b}b".into(),
    };
    let text = r#"Angebot "o1": Gespeicherte Variante entfällt: "a\n\u009bb""#;
    assert_eq!(value.to_string(), text);
}

#[test]
fn import_reports_values_removed_by_empty_or_partial_fields() {
    let (_dir, store, old) = setup(&with_optional_fields());
    let ctx = Context::background();
    let summary = |input: &model::Import, strict| {
        let prepared = store.prepare_import(&ctx, &old, input, strict).unwrap();
        let values = prepared.effects().removed_values.iter();
        let values: Vec<_> = values
            .map(|v| (v.collection, v.start_year, v.value.to_string()))
            .collect();
        (values, prepared.snapshot().input.clone())
    };
    let student = ("students", None, r#"{"haus":1}"#.to_string());
    let leader = ("courses", None, r#""Beispielleitung""#.to_string());
    let variant = ("offers", None, r#""A""#.to_string());
    // An explicit null is empty as well. `strict` only concerns wishes.
    for (attributes, text) in [("{}", r#""""#), ("null", "null")] {
        let input = mentioned(
            &format!(r#","attributes":{attributes}"#),
            "",
            &format!(r#","leader":{text}"#),
            &format!(r#","variant":{text}"#),
        );
        let (values, next) = summary(&input, true);
        assert_eq!(values, [student.clone(), leader.clone(), variant.clone()]);
        assert!(next.students[0].attributes.is_empty());
        assert!(next.courses[0].leader.is_empty() && next.offers[0].variant.is_empty());
    }
    let input = mentioned(r#","attributes":{"neu":1}"#, "", "", "");
    let (values, next) = summary(&input, true);
    assert_eq!(values, [student]);
    assert_eq!(next.students[0].attributes.len(), 1);
    // Changed values are replaced, not removed.
    let input = mentioned(
        r#","attributes":{"haus":2}"#,
        "",
        r#","leader":"X""#,
        r#","variant":"B""#,
    );
    let (values, next) = summary(&input, true);
    assert_eq!(values, []);
    assert_eq!(next.courses[0].leader, "X");
    let input = mentioned("", r#","attributes":{"basketball":true,"neu":1}"#, "", "");
    assert_eq!(summary(&input, true).0, []);
    let group = ("student_years", Some(2026), r#""Koalas""#.to_string());
    for (text, removed, left) in [
        (r#""""#, vec![group.clone()], ""),
        (r#""  ""#, vec![group.clone()], ""),
        ("null", vec![group], ""),
        (r#"" Eulen ""#, vec![], "Eulen"),
    ] {
        let input = mentioned("", &format!(r#","home_group":{text}"#), "", "");
        let (values, next) = summary(&input, true);
        assert_eq!(values, removed, "{text}");
        assert_eq!(next.student_years[0].home_group, left);
        assert_eq!(next.student_years[0].attributes.len(), 1);
        assert_eq!(next.wishes, old.input.wishes);
    }
    // The wish depends on the attribute of the school year.
    for (attributes, left) in [("{}", 0), ("null", 0), (r#"{"neu":1}"#, 1)] {
        let input = mentioned("", &format!(r#","attributes":{attributes}"#), "", "");
        let error = store.prepare_import(&ctx, &old, &input, true).unwrap_err();
        assert!(error.to_string().contains("basketball"), "{error}");
        let (values, next) = summary(&input, false);
        let year = r#"{"basketball":true}"#.to_string();
        assert_eq!(values, [("student_years", Some(2026), year)]);
        assert_eq!(next.student_years[0].attributes.len(), left);
    }
}

#[test]
fn only_attributes_missing_from_the_new_set_count_as_removed() {
    let mut snapshot = with_optional_fields();
    let stored = parse_json_value(r#"{"basketball":true,"alt":1,"weg":[2]}"#).unwrap();
    let stored = stored.as_object().unwrap();
    snapshot.input.students[0].attributes = stored.clone();
    snapshot.input.student_years[0].attributes = stored.clone();
    let (_dir, store, old) = setup(&snapshot);
    let ctx = Context::background();
    // One attribute stays, one changes, one is new and one is missing.
    let text = r#"{"basketball":true,"alt":"1","neu":null}"#;
    let next = parse_json_value(text).unwrap();
    let field = format!(r#","attributes":{text}"#);
    for (collection, input) in [
        ("students", mentioned(&field, "", "", "")),
        ("student_years", mentioned("", &field, "", "")),
    ] {
        let prepared = store.prepare_import(&ctx, &old, &input, true).unwrap();
        let [removed] = &prepared.effects().removed_values[..] else {
            panic!("{:?}", prepared.effects().removed_values);
        };
        assert_eq!(removed.collection, collection);
        assert_eq!(removed.value.to_string(), r#"{"weg":[2]}"#);
        let data = &prepared.snapshot().input;
        let (changed, kept) = match collection {
            "students" => (
                &data.students[0].attributes,
                &data.student_years[0].attributes,
            ),
            _ => (
                &data.student_years[0].attributes,
                &data.students[0].attributes,
            ),
        };
        assert_eq!(Some(changed), next.as_object());
        assert_eq!(kept, stored);
    }
}

#[test]
fn omitted_leader_is_kept_for_every_identity_of_a_course() {
    let (_dir, store, old) = setup(&with_optional_fields());
    let ctx = Context::background();
    let import = |courses: &str| {
        let text = format!(r#"{{"schema_version":1,"courses":[{courses}]}}"#);
        let input = model::decode_import(&ctx, text.as_bytes()).unwrap();
        let prepared = store.prepare_import(&ctx, &old, &input, true)?;
        anyhow::Ok(prepared.snapshot().input.courses.clone())
    };
    let known = r#"{"id":"other","name":"Basketball"}"#;
    for course in [
        known,
        r#"{"id":"alias","name":"Basketball"}"#,
        r#"{"id":"alias","name":"Umbenannt"}"#,
        r#"{"id":"c1","name":"Umbenannt"}"#,
    ] {
        let courses = import(course).unwrap();
        assert_eq!(courses.len(), 1);
        assert_eq!(courses[0].leader, "Beispielleitung", "{course}");
    }
    // Repeated records are compared after the stored value is known, in any order.
    let named = |leader| format!(r#"{{"id":"other","name":"Basketball","leader":"{leader}"}}"#);
    for (leader, valid) in [("Beispielleitung", true), ("", false), ("X", false)] {
        for text in [
            format!("{known},{}", named(leader)),
            format!("{},{known}", named(leader)),
        ] {
            assert_eq!(import(&text).is_ok(), valid, "{text}");
        }
    }
    let courses = import(r#"{"id":"c2","name":"Schach"}"#).unwrap();
    assert_eq!(courses[1].leader, "");
}

#[test]
fn course_names_are_stored_without_surrounding_whitespace() {
    let (_dir, store, old) = setup(&with_optional_fields());
    let ctx = Context::background();
    let text = r#"{"schema_version":1,"courses":[{"id":"other","name":" Basketball\u0085"}]}"#;
    let input = model::decode_import(&ctx, text.as_bytes()).unwrap();
    let prepared = store.prepare_import(&ctx, &old, &input, true).unwrap();
    assert_eq!(prepared.snapshot().input.courses, old.input.courses);
    // Otherwise a later import could not tell which course it means.
    for name in [" Basketball", "Basketball\u{85}", " "] {
        let mut other = old.clone();
        other.input.courses[0].name = name.into();
        let error = store.restore(&ctx, &old, &other).unwrap_err();
        assert!(error.to_string().contains("Leerraum"), "{error}");
        assert!(store.prepare(&ctx, &old, other.input).is_err());
    }
}

#[test]
fn exported_planning_data_mentions_empty_fields() {
    let (_dir, store, mut old) = setup(&with_optional_fields());
    let ctx = Context::background();
    old.input.students[0].attributes.clear();
    old.input.courses[0].leader.clear();
    old.input.offers[0].variant.clear();
    let mut file = vec![];
    model::encode(&ctx, &mut file, &old.input).unwrap();
    let input = model::decode_import(&ctx, file.as_slice()).unwrap();
    assert_eq!(input, old.input.clone().into());
    let stored = store.export(&ctx).unwrap();
    let prepared = store.prepare_import(&ctx, &stored, &input, true).unwrap();
    assert_eq!(prepared.snapshot().input, old.input);
}

#[test]
fn changes_to_a_stale_former_period_keep_later_results_valid() {
    let ctx = Context::background();
    let mut snapshot = with_future();
    snapshot.allocation_runs[0].result_state = "stale".into();
    for history in &mut snapshot.allocation_runs[1].history {
        history.mean = None;
    }
    let (_dir, store, old) = setup(&snapshot);
    for remove_period in [false, true] {
        let mut input = old.input.clone();
        if remove_period {
            input.periods.retain(|p| p.id != "p1");
        } else {
            input
                .wishes
                .retain(|w| w.day_id != "d1" || w.student_id != "s1");
        }
        let prepared = store.prepare(&ctx, &old, input).unwrap();
        assert!(prepared.effects().stale_periods.is_empty());
    }
}

#[test]
fn a_saved_change_is_recognized_although_the_database_sorts_its_records() {
    let (_dir, store, old) = setup(&fixture());
    let ctx = Context::background();
    let mut input = old.input.clone();
    let mut student = input.students[0].clone();
    student.id = "a-first".into();
    input.students.push(student);
    let prepared = store.prepare(&ctx, &old, input).unwrap();
    store.commit(&ctx, &prepared).unwrap();
    let saved = store.export(&ctx).unwrap();
    assert!(saved.input != prepared.snapshot().input);
    assert!(saved.same_records(prepared.snapshot()));
    assert!(!old.same_records(prepared.snapshot()));
}

#[test]
fn import_names_overwritten_values_without_counting_them_as_loss() {
    let mut snapshot = with_optional_fields();
    let stored = parse_json_value(r#"{"haus":1,"bleibt":true}"#).unwrap();
    snapshot.input.students[0].attributes = stored.as_object().unwrap().clone();
    let (_dir, store, old) = setup(&snapshot);
    let ctx = Context::background();
    let text = r#"{"schema_version":1,
        "students":[{"id":"s1","first_name":"Neu","last_name":"Beispiel","gender":"female",
            "attributes":{"haus":2,"bleibt":true,"dazu":1}}],
        "student_years":[{"start_year":2026,"student_id":"s1","grade":4,"status":"active","home_group":"Eulen"}],
        "courses":[{"id":"c1","name":"Basketball","leader":"Neue Leitung"}],
        "restrictions":[{"offer_id":"o1","condition":{"max_participants":{"value":5}}}]}"#;
    let input = model::decode_import(&ctx, text.as_bytes()).unwrap();
    let prepared = store.prepare_import(&ctx, &old, &input, true).unwrap();
    assert!(prepared.effects().losses().is_empty());
    let changed = prepared.effects().changed_values.iter();
    let changed: Vec<_> = changed
        .map(|v| {
            let key = (v.collection, v.start_year, v.field);
            (key, v.before.to_string(), v.after.to_string())
        })
        .collect();
    let expected = [
        (("students", None, "first_name"), r#""Mira""#, r#""Neu""#),
        (
            ("students", None, "attributes"),
            r#"{"haus":1}"#,
            r#"{"haus":2}"#,
        ),
        (("student_years", Some(2026), "grade"), "3", "4"),
        (
            ("student_years", Some(2026), "home_group"),
            r#""Koalas""#,
            r#""Eulen""#,
        ),
        (
            ("courses", None, "leader"),
            r#""Beispielleitung""#,
            r#""Neue Leitung""#,
        ),
        (
            ("offers", None, "conditions"),
            r#"[{"max_participants":{"value":20}}]"#,
            r#"[{"max_participants":{"value":5}}]"#,
        ),
    ];
    let expected = expected.map(|(key, before, after)| (key, before.into(), after.into()));
    assert_eq!(changed, expected);
    // The same file again changes nothing.
    store.commit(&ctx, &prepared).unwrap();
    let old = store.export(&ctx).unwrap();
    let again = store.prepare_import(&ctx, &old, &input, true).unwrap();
    assert!(again.effects().changed_values.is_empty());
}

#[test]
fn removed_courses_aliases_and_conditions_are_losses() {
    let (_dir, store, old) = setup(&with_optional_fields());
    let ctx = Context::background();
    let mut data = old.input.clone();
    data.restrictions.clear();
    let prepared = store.prepare(&ctx, &old, data.clone()).unwrap();
    let losses = prepared.effects().losses();
    let expected = Losses {
        values: 2,
        ..Losses::default()
    };
    assert_eq!(losses, expected);
    let [removed] = &prepared.effects().removed_values[..] else {
        panic!("{:?}", prepared.effects().removed_values);
    };
    assert_eq!(
        (removed.collection, removed.field),
        ("offers", "conditions")
    );
    assert!(
        removed
            .to_string()
            .starts_with(r#"Angebot "o1": Gespeicherte Bedingungen entfallen: "#)
    );

    data.course_aliases.clear();
    let prepared = store.prepare(&ctx, &old, data.clone()).unwrap();
    assert_eq!(prepared.effects().deleted_course_aliases, ["alias"]);
    data.offers.clear();
    data.wishes.clear();
    data.courses.clear();
    let prepared = store.prepare(&ctx, &old, data).unwrap();
    let losses = prepared.effects().losses();
    let expected = Losses {
        courses: 1,
        course_aliases: 1,
        offers: 1,
        wishes: 2,
        allocations: 2,
        period_results: 2,
        ..Losses::default()
    };
    // The conditions of a deleted offer go with it and are not counted again.
    assert_eq!(losses, expected);
    assert_eq!(prepared.effects().deleted_courses, ["c1"]);
}

#[test]
fn import_names_overwritten_wish_priorities() {
    let mut snapshot = fixture();
    snapshot.allocations.clear();
    snapshot.period_results.clear();
    snapshot.allocation_runs.clear();
    let data = &mut snapshot.input;
    let mut offer = data.offers[0].clone();
    offer.id = "o2".into();
    data.offers.push(offer);
    let mut wish = data.wishes[0].clone();
    wish.priority = 1;
    data.wishes[0] = wish.clone();
    data.wishes.truncate(1);
    wish.priority = 2;
    wish.offer_id = "o2".into();
    data.wishes.push(wish.clone());
    let (_dir, store, old) = setup(&snapshot);
    let ctx = Context::background();
    let mut swapped = old.input.wishes.clone();
    for wish in &mut swapped {
        wish.priority = 3 - wish.priority;
    }
    let wishes = serde_json::to_string(&swapped).unwrap();
    let text = format!(r#"{{"schema_version":1,"wishes":{wishes}}}"#);
    let input = model::decode_import(&ctx, text.as_bytes()).unwrap();
    let prepared = store.prepare_import(&ctx, &old, &input, true).unwrap();
    assert!(prepared.effects().losses().is_empty());
    let changed = prepared.effects().changed_values.iter().map(|v| {
        assert_eq!(
            (v.collection, v.field, &v.id),
            ("wishes", "priority", &wish.student_id)
        );
        assert_eq!(v.day_id.as_ref(), Some(&wish.day_id));
        let priorities = (v.before.to_string(), v.after.to_string());
        (v.offer_id.clone().unwrap(), priorities)
    });
    let mut changed: Vec<_> = changed.collect();
    changed.sort();
    let expected = [("o1", ("1", "2")), ("o2", ("2", "1"))];
    let expected = expected.map(|(id, (a, b))| (id.to_string(), (a.to_string(), b.to_string())));
    assert_eq!(changed, expected);
}

#[test]
fn order_of_grades_and_genders_changes_nothing() {
    let mut snapshot = fixture();
    let condition = |grades: &str| {
        let text = format!(r#"{{"offer_id":"o1","condition":{{"grades":{{"value":{grades}}}}}}}"#);
        serde_json::from_str::<model::Restriction>(&text).unwrap()
    };
    snapshot
        .input
        .restrictions
        .push(condition("[1,2,3,4,5,6,7]"));
    let (_dir, store, old) = setup(&snapshot);
    let ctx = Context::background();
    let restriction = serde_json::to_string(&condition("[7,6,5,4,3,2,1]")).unwrap();
    let text = format!(r#"{{"schema_version":1,"restrictions":[{restriction}]}}"#);
    let input = model::decode_import(&ctx, text.as_bytes()).unwrap();
    let prepared = store.prepare_import(&ctx, &old, &input, true).unwrap();
    assert_eq!(*prepared.snapshot(), old);
    assert!(prepared.effects().changed_values.is_empty());
    assert!(prepared.effects().stale_periods.is_empty());
}
