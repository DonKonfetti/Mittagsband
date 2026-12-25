use mittagsband_core::{
    application::describe,
    context::{Cancelled, Context, DeadlineExceeded},
    domain::{Allocation, CourseAlias, JsonValue, Score, canonical_json, parse_json_value},
    json_value as json,
    model::{self, Condition, Dataset, Restriction, Wish},
    store::{
        PreparedChange, SchemaError, Snapshot, Store, decode_backup, encode_backup, reinitialize,
    },
};
use std::{path::PathBuf, time::Duration};

const EXAMPLE: &[u8] = include_bytes!("../../../examples/two-periods.json");
const PERIOD: &str = "current";

struct Database {
    path: PathBuf,
    store: Store,
    _dir: tempfile::TempDir,
}
impl Database {
    fn export(&self) -> Snapshot {
        self.store.export(&context()).unwrap()
    }
    fn import(&self, input: &Dataset, strict: bool) -> anyhow::Result<PreparedChange> {
        let ctx = context();
        let change =
            self.store
                .prepare_import(&ctx, &self.export(), &input.clone().into(), strict)?;
        self.store.commit(&ctx, &change)?;
        Ok(change)
    }
    /// Windows cannot delete a journal the store keeps open, so use its journal mode there.
    fn direct(&self) -> rusqlite::Connection {
        let db = rusqlite::Connection::open(&self.path).unwrap();
        #[cfg(windows)]
        db.execute_batch("PRAGMA journal_mode=PERSIST;").unwrap();
        db
    }
}
fn context() -> Context {
    Context::background()
}
fn empty() -> Database {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("directory with spaces/plan.sqlite");
    let store = Store::open(&context(), &path).unwrap();
    Database {
        path,
        store,
        _dir: dir,
    }
}
fn stored(snapshot: &Snapshot) -> Database {
    let db = empty();
    db.store
        .restore(&context(), &db.export(), snapshot)
        .unwrap();
    db
}
/// Two periods; the first one has complete results.
fn example() -> Snapshot {
    decode_backup(&context(), EXAMPLE).unwrap()
}
/// The same periods without wishes and results.
fn without_wishes() -> Snapshot {
    let mut input = example().input;
    input.wishes.clear();
    Snapshot {
        input,
        ..Snapshot::default()
    }
}
fn wish(student: &str, day: &str, priority: i64, offer: &str) -> Wish {
    Wish {
        student_id: student.into(),
        day_id: day.into(),
        priority,
        offer_id: offer.into(),
    }
}
fn wishes(list: &[Wish]) -> Dataset {
    Dataset {
        wishes: list.to_vec(),
        ..Dataset::default()
    }
}
/// The stored wishes of one student and day as offers in order of priority.
fn chosen(snapshot: &Snapshot, student: &str, day: &str) -> Vec<String> {
    let mut list: Vec<_> = snapshot
        .input
        .wishes
        .iter()
        .filter(|w| w.student_id == student && w.day_id == day)
        .collect();
    list.sort_by_key(|w| w.priority);
    assert!(list.iter().zip(1..).all(|(w, rank)| w.priority == rank));
    list.into_iter().map(|w| w.offer_id.clone()).collect()
}
fn nested(depth: usize, leaf: &str) -> String {
    format!("{}{leaf}{}", "[".repeat(depth), "]".repeat(depth))
}

#[test]
fn waiting_for_a_busy_database_honors_cancellation_and_deadline() {
    std::thread::scope(|scope| {
        for (deadline, reset) in [(false, false), (true, false), (false, true), (true, true)] {
            scope.spawn(move || {
                let db = stored(&example());
                let before = db.export();
                let change = db
                    .store
                    .prepare(&context(), &before, before.input.clone())
                    .unwrap();
                let blocker = rusqlite::Connection::open(&db.path).unwrap();
                blocker.execute_batch("BEGIN EXCLUSIVE").unwrap();
                let user = context();
                let ctx = if deadline {
                    user.with_timeout(Duration::from_millis(75))
                } else {
                    user.clone()
                };
                let error = std::thread::scope(|scope| {
                    if !deadline {
                        scope.spawn(|| {
                            std::thread::sleep(Duration::from_millis(30));
                            user.cancel();
                        });
                    }
                    if reset {
                        reinitialize(&ctx, &db.path).unwrap_err()
                    } else {
                        db.store.commit(&ctx, &change).unwrap_err()
                    }
                });
                assert_eq!(error.is::<DeadlineExceeded>(), deadline, "{error:#}");
                assert_eq!(error.is::<Cancelled>(), !deadline, "{error:#}");
                blocker.execute_batch("ROLLBACK").unwrap();
                assert_eq!(db.export(), before);
            });
        }
    });
}

#[test]
fn exact_values_survive_storage_edits_and_backups() {
    let ctx = context();
    let mut data = without_wishes();
    let attributes: std::collections::BTreeMap<String, JsonValue> = serde_json::from_str(
        r#"{"false":false,"null":null,"number":1.0,"spelling":5e0,"negative_zero":-0,"large":123456789012345678901234567890,"nested":{"list":[true,null,1e2,"<>&"]}}"#,
    )
    .unwrap();
    data.input.students[0].attributes = attributes.clone();
    data.input.student_years[0].attributes = attributes.clone();
    data.input.restrictions.push(Restriction {
        offer_id: data.input.offers[0].id.clone(),
        condition: Condition::Attribute {
            attribute: "spelling".into(),
            value: parse_json_value("5e0").unwrap(),
        },
    });
    let db = stored(&data);
    let mut change = Dataset::default();
    change.students.push(data.input.students[0].clone());
    change.students[0].first_name = "Umbenannt".into();
    db.import(&change, true).unwrap();
    let next = db.export();
    assert_eq!(next.input.students[0].first_name, "Umbenannt");
    assert_eq!(next.input.students[0].attributes, attributes);
    assert_eq!(next.input.student_years[0].attributes, attributes);
    let spelling = |name: &str| next.input.students[0].attributes[name].to_string();
    assert_eq!(spelling("spelling"), "5e0");
    assert_eq!(spelling("negative_zero"), "-0");
    assert_eq!(spelling("large"), "123456789012345678901234567890");
    assert!(next.input.restrictions.iter().any(
        |r| matches!(&r.condition, Condition::Attribute { value, .. } if value.to_string().as_str() == "5e0")
    ));
    let mut backup = vec![];
    encode_backup(&ctx, &mut backup, &next).unwrap();
    let copy = decode_backup(&ctx, backup.as_slice()).unwrap();
    assert_eq!(copy, next);
    assert_eq!(stored(&copy).export(), next);
}

#[test]
fn another_number_spelling_invalidates_saved_results() {
    let spelled = |text: &str| parse_json_value(text).unwrap();
    for kind in 0..3 {
        let mut data = example();
        let (student, year) = (&mut data.input.students, &mut data.input.student_years);
        let id = student[0].id.clone();
        for s in student.iter_mut() {
            s.attributes.insert("x".into(), spelled("5e0"));
        }
        for y in year.iter_mut().filter(|_| kind == 1) {
            y.attributes.insert("x".into(), spelled("5e0"));
        }
        // An offer without wishes or allocations, so that only its condition changes.
        let day = data.input.days[0].id.clone();
        data.input.offers.push(mittagsband_core::domain::Offer {
            id: "unused".into(),
            day_id: day,
            course_id: data.input.courses[0].id.clone(),
            ..Default::default()
        });
        let condition = |text: &str| Restriction {
            offer_id: "unused".into(),
            condition: Condition::Attribute {
                attribute: "x".into(),
                value: spelled(text),
            },
        };
        data.input.restrictions.push(condition("5e0"));
        let db = stored(&data);
        let old = db.export();
        let mut change = Dataset::default();
        match kind {
            0 => {
                let mut s = old
                    .input
                    .students
                    .iter()
                    .find(|s| s.id == id)
                    .unwrap()
                    .clone();
                s.attributes.insert("x".into(), spelled("5e+0"));
                change.students.push(s);
            }
            1 => {
                change.student_years = old.input.student_years.clone();
                for y in &mut change.student_years {
                    y.attributes.insert("x".into(), spelled("5e+0"));
                }
            }
            _ => change.restrictions.push(condition("5e+0")),
        }
        let report = db.import(&change, true).unwrap();
        assert_eq!(report.effects().stale_periods, ["previous"], "case {kind}");
        let next = db.export();
        assert_eq!(next.allocation_runs[0].result_state, "stale");
        // The former result stays readable.
        let scores = |s: &Snapshot| -> Vec<Score> {
            s.period_results.iter().map(|r| r.score.clone()).collect()
        };
        assert_eq!(scores(&next), scores(&old));
    }
}

#[test]
fn invalid_imports_leave_everything_unchanged() {
    let db = stored(&example());
    let old = db.export();
    type Change = fn(&mut Dataset, &Dataset);
    let cases: [(&str, Change); 7] = [
        ("unknown school year", |d, old| {
            d.student_years.push(old.student_years[0].clone());
            d.student_years[0].start_year = 2040;
        }),
        ("fixed gender", |d, old| {
            d.students.push(old.students[0].clone());
            d.students[0].gender = "other".into();
        }),
        ("fixed period of a day", |d, old| {
            d.days.push(old.days[0].clone());
            let other = |id: &str| if id == PERIOD { "previous" } else { PERIOD };
            d.days[0].period_id = other(&d.days[0].period_id).into();
            d.days[0].weekday = 5;
        }),
        ("unknown period of a day", |d, old| {
            d.days.push(old.days[0].clone());
            d.days[0].period_id = "missing".into();
        }),
        ("version", |d, _| d.schema_version = 99),
        ("contradictory courses", |d, old| {
            for name in ["Eins", "Zwei"] {
                d.courses.push(old.courses[0].clone());
                d.courses.last_mut().unwrap().name = name.into();
            }
        }),
        ("alias of an unknown course", |d, _| {
            d.course_aliases.push(CourseAlias {
                id: "alias".into(),
                course_id: "missing".into(),
            })
        }),
    ];
    for (name, change) in cases {
        let mut input = Dataset::default();
        change(&mut input, &old.input);
        assert!(db.import(&input, false).is_err(), "{name}");
        assert_eq!(db.export(), old, "{name}");
    }
}

#[test]
fn invalid_new_wishes_never_replace_valid_stored_ones() {
    let mut data = without_wishes();
    data.input.wishes = vec![wish("student-a", "new-tue", 1, "new-tue-chess")];
    let db = stored(&data);
    let old = db.export();
    let input = wishes(&[
        wish("student-a", "new-tue", 1, "missing"),
        wish("student-a", "new-tue", 2, "new-thu-chess"),
    ]);
    let error = db.import(&input, true).err().unwrap().to_string();
    assert!(error.contains("nichts gespeichert"), "{error}");
    assert!(error.contains(r#"Wunsch 1 ("missing")"#), "{error}");
    assert!(error.contains("1 weitere"), "{error}");
    assert_eq!(db.export(), old);
    let change = db.import(&input, false).unwrap();
    let rejected = &change.effects().rejected_wishes;
    let texts: Vec<_> = rejected.iter().map(|r| r.to_string()).collect();
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(texts[0].contains("unbekanntes Kursangebot"), "{texts:?}");
    assert!(texts[1].contains("Wunsch 2"), "{texts:?}");
    assert!(texts[1].contains("statt, nicht am"), "{texts:?}");
    assert!(change.effects().removed_wishes.is_empty());
    assert_eq!(db.export(), old);
}

#[test]
fn imported_wish_lists_are_cleaned_and_merged() {
    let mut data = without_wishes();
    for period in &mut data.input.periods {
        period.max_wishes = 3;
        period.scores = ["1", "1/2", "1/4"].map(|s| Score::new(s).unwrap()).to_vec();
    }
    data.input.restrictions.clear();
    for id in ["art", "music"] {
        let mut offer = data.input.offers[0].clone();
        offer.id = id.into();
        offer.day_id = "new-tue".into();
        data.input.offers.push(offer);
    }
    let day = "new-tue";
    let w = |priority, offer: &str| wish("student-b", day, priority, offer);
    let (chess, sport) = ("new-tue-chess", "new-tue-sport");
    type Case<'a> = (&'a str, Vec<Wish>, Vec<Wish>, Vec<&'a str>, usize);
    let cases: Vec<Case> = vec![
        (
            "repeated offer keeps its best rank",
            vec![],
            vec![w(3, chess), w(1, chess), w(2, sport)],
            vec![chess, sport],
            1,
        ),
        (
            "identical entries",
            vec![],
            vec![w(1, chess), w(1, chess)],
            vec![chess],
            1,
        ),
        (
            "same rank for different offers",
            vec![],
            vec![w(1, chess), w(1, sport)],
            vec![],
            2,
        ),
        (
            "rank beyond the limit",
            vec![],
            vec![w(4, chess), w(3, sport)],
            vec![sport],
            1,
        ),
        ("gap", vec![], vec![w(2, chess)], vec![chess], 0),
        (
            "second wish does not displace the first",
            vec![w(1, chess)],
            vec![w(2, sport)],
            vec![chess, sport],
            0,
        ),
        (
            "moving a stored wish",
            vec![w(1, chess)],
            vec![w(3, chess)],
            vec![chess],
            0,
        ),
        (
            "swapping",
            vec![w(1, chess), w(2, sport)],
            vec![w(1, sport), w(2, chess)],
            vec![sport, chess],
            0,
        ),
        (
            "a new offer replaces the wish with the same rank",
            vec![w(1, chess), w(2, sport), w(3, "art")],
            vec![w(2, "music")],
            vec![chess, "music", "art"],
            0,
        ),
        (
            "a moved offer only shifts the others",
            vec![w(1, chess), w(2, sport), w(3, "art")],
            vec![w(2, chess)],
            vec![sport, chess, "art"],
            0,
        ),
        (
            "moving to the end",
            vec![w(1, chess), w(2, sport), w(3, "art")],
            vec![w(3, chess)],
            vec![sport, "art", chess],
            0,
        ),
        (
            "a new offer and a moved one",
            vec![w(1, chess), w(2, sport)],
            vec![w(1, "art"), w(2, chess)],
            vec!["art", chess, sport],
            0,
        ),
        (
            "only the last wish exceeds a full list",
            vec![w(1, chess), w(2, sport), w(3, "art")],
            vec![w(1, "music"), w(2, chess)],
            vec!["music", chess, sport],
            0,
        ),
        (
            "gaps in the stored list are closed first",
            vec![w(3, chess)],
            vec![w(2, sport)],
            vec![chess, sport],
            0,
        ),
    ];
    for (name, before, incoming, expected, rejected) in cases {
        data.input.wishes = before;
        let db = stored(&data);
        let old = db.export();
        let input = wishes(&incoming);
        let strict = db
            .store
            .prepare_import(&context(), &old, &input.clone().into(), true);
        let change = db.import(&input, false).unwrap();
        let lossy = rejected > 0 || !change.effects().removed_wishes.is_empty();
        assert_eq!(strict.is_err(), lossy, "{name}");
        assert_eq!(change.effects().rejected_wishes.len(), rejected, "{name}");
        let saved = db.export();
        assert_eq!(chosen(&saved, "student-b", day), expected, "{name}");
        // The same file once more does not change anything.
        let again = db.import(&input, false).unwrap();
        assert!(again.effects().removed_wishes.is_empty(), "{name}");
        assert_eq!(db.export(), saved, "{name}");
    }
}

#[test]
fn a_full_list_does_not_hide_why_a_stored_wish_is_dropped() {
    let mut data = without_wishes();
    data.input.restrictions.clear();
    let day = "new-tue";
    let mut offers = data.input.offers[0].clone();
    offers.day_id = day.into();
    for id in ["a", "b", "c", "d", "e", "f"] {
        offers.id = id.into();
        data.input.offers.push(offers.clone());
    }
    for period in &mut data.input.periods {
        period.max_wishes = 4;
        period.scores = vec![Score::new("1").unwrap(); 4];
    }
    let list = |offers: [&str; 4]| -> Vec<Wish> {
        (1..)
            .zip(offers)
            .map(|(rank, offer)| wish("student-b", day, rank, offer))
            .collect()
    };
    data.input.wishes = list(["a", "b", "c", "d"]);
    let db = stored(&data);
    let mut input = wishes(&list(["e", "f", "a", "b"]));
    input.restrictions.push(Restriction {
        offer_id: "d".into(),
        condition: Condition::Grades { value: vec![10] },
    });
    let change = db.import(&input, false).unwrap();
    let effects = change.effects();
    let rejected: Vec<_> = effects
        .rejected_wishes
        .iter()
        .map(|r| &r.wish.offer_id)
        .collect();
    assert_eq!(rejected, ["d"]);
    assert_eq!(effects.removed_wishes.len(), 2);
    assert_eq!(chosen(&db.export(), "student-b", day), ["e", "f", "a", "b"]);
}

#[test]
fn inconsistent_results_are_never_saved() {
    let db = stored(&example());
    let old = db.export();
    let (run, allocations, results) = (
        old.allocation_runs[0].clone(),
        old.allocations.clone(),
        old.period_results.clone(),
    );
    let save = |run: &_, allocations: &[Allocation], results: &[_]| {
        db.store
            .save_allocation(&context(), &old, run, allocations, results, &[])
    };
    for case in 0..6 {
        let (mut run, mut allocations, mut results) =
            (run.clone(), allocations.clone(), results.clone());
        match case {
            0 => drop(allocations.pop()),
            1 => allocations[0].offer_id = "missing".into(),
            2 => allocations[0].score = Score::new("-1").unwrap(),
            3 => results[0].score = Score::new("1/7").unwrap(),
            4 => run.value.total_score = Score::new("99").unwrap(),
            _ => run.history.clear(),
        }
        assert!(save(&run, &allocations, &results).is_err(), "case {case}");
        assert_eq!(db.export(), old, "case {case}");
    }
    save(&run, &allocations, &results).unwrap();
    db.import(
        &Dataset {
            students: vec![model::Student {
                first_name: "Zwischenzeitlich".into(),
                ..old.input.students[0].clone()
            }],
            ..Dataset::default()
        },
        true,
    )
    .unwrap();
    let current = db.export();
    let error = save(&run, &allocations, &results).unwrap_err();
    assert_eq!(describe(&error).code, "conflict");
    assert_eq!(db.export(), current);
}

#[test]
fn foreign_databases_are_only_replaced_on_explicit_request() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("other.sqlite");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY); INSERT INTO schema_migrations VALUES(99); CREATE TABLE sentinel(value TEXT); INSERT INTO sentinel VALUES('retained');").unwrap();
    let error = Store::open(&context(), &path).err().unwrap();
    assert!(error.is::<SchemaError>());
    let kept: String = db
        .query_row("SELECT value FROM sentinel", [], |r| r.get(0))
        .unwrap();
    assert_eq!(kept, "retained");
    reinitialize(&context(), &path).unwrap();
    let store = Store::open(&context(), &path).unwrap();
    assert!(store.export(&context()).unwrap().input.periods.is_empty());
    let sentinel = "SELECT count(*) FROM sqlite_schema WHERE name='sentinel'";
    let left: i64 = db.query_row(sentinel, [], |r| r.get(0)).unwrap();
    assert_eq!(left, 0);
}

#[test]
fn reset_keeps_existing_connections_on_the_same_database() {
    let db = stored(&example());
    let old = db.export();
    reinitialize(&context(), &db.path).unwrap();
    let blank = db.export();
    assert!(blank.input.periods.is_empty());
    db.store.restore(&context(), &blank, &old).unwrap();
    let other = Store::open(&context(), &db.path).unwrap();
    assert_eq!(other.export(&context()).unwrap(), old);
}

#[test]
fn cancellation_prevents_file_creation_and_writes() {
    let dir = tempfile::tempdir().unwrap();
    let cancelled = context();
    cancelled.cancel();
    let path = dir.path().join("never/db.sqlite");
    assert!(Store::open(&cancelled, &path).is_err());
    assert!(reinitialize(&cancelled, &path).is_err());
    assert!(!path.parent().unwrap().exists());
    let db = stored(&example());
    let old = db.export();
    let mut input = old.input.clone();
    input.courses[0].leader = "Andere Leitung".into();
    let change = db.store.prepare(&context(), &old, input).unwrap();
    for error in [
        db.store.commit(&cancelled, &change).unwrap_err(),
        reinitialize(&cancelled, &db.path).unwrap_err(),
    ] {
        assert!(error.is::<Cancelled>(), "{error:#}");
    }
    assert_eq!(db.export(), old);
}

#[test]
fn directory_and_nonregular_sidecar_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    assert!(Store::open(&context(), dir.path()).is_err());
    let path = dir.path().join("db.sqlite");
    std::fs::create_dir(dir.path().join("db.sqlite-wal")).unwrap();
    assert!(Store::open(&context(), &path).is_err());
}

#[cfg(unix)]
#[test]
fn database_and_preexisting_sidecars_have_private_modes() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plan.sqlite");
    drop(Store::open(&context(), &path).unwrap());
    let journal = dir.path().join("plan.sqlite-journal");
    fs::write(&journal, []).unwrap();
    for file in [&path, &journal] {
        fs::set_permissions(file, fs::Permissions::from_mode(0o666)).unwrap();
    }
    let _store = Store::open(&context(), &path).unwrap();
    for file in [&path, &journal] {
        if file.exists() {
            assert_eq!(
                fs::metadata(file).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
}

#[test]
fn corrupted_stored_scores_are_reported() {
    let db = stored(&example());
    let changed = db
        .direct()
        .execute("UPDATE period_scores SET score='1e999999'", [])
        .unwrap();
    assert!(changed > 0);
    assert!(db.store.export(&context()).is_err());
}

// Keep the process boundary: stack exhaustion aborts rather than unwinding.
#[test]
fn deep_json_storage_lifecycle_does_not_overflow_a_small_stack() {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "deep_json_storage_lifecycle_child",
            "--nocapture",
        ])
        .env("MITTAGSBAND_DEEP_STORE_CHILD", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "deep JSON child failed: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("deep storage lifecycle complete"));
}
#[test]
fn deep_json_storage_lifecycle_child() {
    if std::env::var_os("MITTAGSBAND_DEEP_STORE_CHILD").is_none() {
        return;
    }
    let lifecycle = || {
        let ctx = context();
        let value = parse_json_value(&nested(995, "5e0")).unwrap();
        let mut data = example();
        for student in &mut data.input.students {
            student.attributes.insert("deep".into(), value.clone());
        }
        for year in &mut data.input.student_years {
            year.attributes.insert("deep".into(), value.clone());
        }
        data.input.restrictions.push(Restriction {
            offer_id: data.input.offers[0].id.clone(),
            condition: Condition::Attribute {
                attribute: "deep".into(),
                value: value.clone(),
            },
        });
        let db = stored(&data);
        let before = db.export();
        assert_eq!(before.input.students, data.input.students);
        assert_eq!(before.input.student_years, data.input.student_years);
        assert_eq!(
            before.input.restrictions.len(),
            data.input.restrictions.len()
        );
        let mut backup = vec![];
        encode_backup(&ctx, &mut backup, &before).unwrap();
        let copy = decode_backup(&ctx, backup.as_slice()).unwrap();
        assert_eq!(stored(&copy).export(), before);
        // A wish for the offer with this condition would be lost, so change another student value.
        // No condition names it, but the comparison still reads the deep value of the condition.
        let mut change = Dataset::default();
        change.students.push(before.input.students[0].clone());
        change.students[0].attributes.insert(
            "other".into(),
            parse_json_value(&nested(995, "5e+0")).unwrap(),
        );
        let review = db.import(&change, true).unwrap();
        assert!(review.effects().stale_periods.is_empty());
        let changed = db.export();
        assert_eq!(changed.allocation_runs[0].result_state, "valid");
        // The JSON format permits 10,000 container levels. SQLite independently limits
        // json_valid to 1,000; deeper values are rejected without changing anything.
        let deepest_text = nested(9_990, "5e0");
        let deepest = parse_json_value(&deepest_text).unwrap();
        change.students[0]
            .attributes
            .insert("deep".into(), deepest.clone());
        assert!(db.import(&change, false).is_err());
        assert_eq!(db.export(), changed);
        // Databases edited by other programs must also be read and backed up safely.
        let sql = db.direct();
        sql.execute_batch("PRAGMA ignore_check_constraints=ON")
            .unwrap();
        let updated = sql
            .execute(
                "UPDATE student_attributes SET value_json=? WHERE student_id=? AND name='other'",
                [&deepest_text, &changed.input.students[0].id],
            )
            .unwrap();
        assert_eq!(updated, 1);
        let exported = db.export();
        let first = &exported.input.students[0];
        assert_eq!(first.attributes["other"], deepest);
        assert_eq!(
            canonical_json(&first.attributes["other"]).unwrap(),
            deepest_text
        );
        let mut backup = vec![];
        encode_backup(&ctx, &mut backup, &exported).unwrap();
        assert_eq!(decode_backup(&ctx, backup.as_slice()).unwrap(), exported);
        println!("deep storage lifecycle complete");
    };
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(lifecycle)
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn new_conditions_and_attributes_of_the_same_import_apply_to_its_wishes() {
    let db = stored(&without_wishes());
    let offer = "new-thu-chess";
    let mut input = wishes(&[wish("student-b", "new-thu", 1, offer)]);
    input.restrictions.push(Restriction {
        offer_id: offer.into(),
        condition: Condition::Attribute {
            attribute: "neu".into(),
            value: json!(true),
        },
    });
    assert!(db.import(&input, true).is_err());
    let mut student = db.export().input.students[1].clone();
    student.attributes.insert("neu".into(), json!(true));
    input.students.push(student);
    db.import(&input, true).unwrap();
    assert_eq!(chosen(&db.export(), "student-b", "new-thu"), [offer]);
}
