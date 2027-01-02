use super::*;
use crate::{
    domain::{Attributes, Course, Offer, Score},
    model::{Condition, Student, StudentStatus, StudentYear},
    optimization::{Backend, Request, Solution},
};
use anyhow::{Result, bail};

pub(super) fn setup() -> (tempfile::TempDir, Service, Snapshot) {
    let dir = tempfile::tempdir().unwrap();
    let app = Service::new(dir.path(), None);
    let ctx = Context::background();
    app.init(&ctx).unwrap();
    let input = model::decode(
        &ctx,
        include_bytes!("../../../../examples/planning.json").as_slice(),
    )
    .unwrap();
    let db = app.open(&ctx).unwrap();
    let empty = db.export(&ctx).unwrap();
    db.restore(
        &ctx,
        &empty,
        &Snapshot {
            input,
            ..Snapshot::default()
        },
    )
    .unwrap();
    let snapshot = app.snapshot(&ctx).unwrap();
    (dir, app, snapshot)
}
/// Replace the student or add another one.
fn prepare_student(app: &Service, old: &Snapshot, student: Student) -> Result<Review> {
    let mut input = old.input.clone();
    input.students.retain(|s| s.id != student.id);
    input.students.push(student);
    app.prepare_change(&Context::background(), old, input)
}
fn prepare_student_year(app: &Service, old: &Snapshot, year: StudentYear) -> Result<Review> {
    let mut input = old.input.clone();
    (input.student_years)
        .retain(|y| (&y.student_id, y.start_year) != (&year.student_id, year.start_year));
    input.student_years.push(year);
    app.prepare_change(&Context::background(), old, input)
}
fn population(app: &Service, old: &Snapshot) -> Snapshot {
    let mut input = old.input.clone();
    for (id, grade, status) in [
        ("inactive", 4, StudentStatus::Inactive),
        ("ten", 10, StudentStatus::Active),
        ("inactive-ten", 10, StudentStatus::Inactive),
        ("departed", 6, StudentStatus::Departed),
        ("departed-ten", 10, StudentStatus::Departed),
    ] {
        let mut student = input.students[0].clone();
        student.id = id.into();
        student.last_name = id.into();
        input.students.push(student);
        let mut year = input.student_years[0].clone();
        year.student_id = id.into();
        year.grade = grade;
        year.status = status;
        input.student_years.push(year);
    }
    let ctx = Context::background();
    let review = app.prepare_change(&ctx, old, input).unwrap();
    app.commit(&ctx, &review).unwrap()
}
fn target_year(app: &Service, old: &Snapshot) -> Snapshot {
    let mut input = old.input.clone();
    input
        .school_years
        .push(model::SchoolYear { start_year: 2027 });
    let years: Vec<_> = input
        .student_years
        .iter()
        .map(|y| StudentYear {
            start_year: 2027,
            ..y.clone()
        })
        .collect();
    input.student_years.extend(years);
    let ctx = Context::background();
    let review = app.prepare_change(&ctx, old, input).unwrap();
    app.commit(&ctx, &review).unwrap()
}
fn dates(draft: &mut PeriodDraft) {
    draft.period.name = "Neue Periode".into();
    draft.period.start = "2027-01-01".into();
    draft.period.end = "2027-06-30".into();
}

#[test]
fn school_year_preview_uses_only_previous_year_and_all_status_grade_rules() {
    let (_dir, app, initial) = setup();
    let old = population(&app, &initial);
    let ctx = Context::background();
    let mut draft = app.draft_school_year(&ctx, 2027, true).unwrap();
    assert_eq!(draft.source_year(), Some(2026));
    assert_eq!(draft.rows().len(), 4);
    assert!(
        draft
            .rows()
            .iter()
            .all(|r| !r.student_id().starts_with("departed"))
    );
    for row in draft.rows() {
        match row.student_id() {
            "s1" => {
                assert!(row.selected);
                assert_eq!(row.grade, 4);
                assert_eq!(row.status, StudentStatus::Active);
            }
            "inactive" => {
                assert!(!row.selected);
                assert_eq!(row.grade, 5);
                assert_eq!(row.status, StudentStatus::Inactive);
            }
            "ten" => {
                assert!(!row.selected);
                assert_eq!(row.grade, 10);
                assert_eq!(row.display_status(), "ausgeschieden");
            }
            "inactive-ten" => {
                assert!(!row.selected);
                assert_eq!(row.status, StudentStatus::Inactive);
            }
            id => panic!("Unerwartet: {id}"),
        }
    }
    for row in draft.rows_mut() {
        row.selected = true;
        if row.student_id() == "s1" {
            row.grade = 3;
            row.attributes.insert("haus".into(), crate::json_value!(2));
        }
    }
    let review = app.prepare_school_year(&ctx, &draft).unwrap();
    assert_eq!(app.snapshot(&ctx).unwrap(), old);
    let result = app.commit(&ctx, &review).unwrap();
    assert_eq!(result.input.students, old.input.students);
    let imported: Vec<_> = result
        .input
        .student_years
        .iter()
        .filter(|y| y.start_year == 2027)
        .collect();
    assert_eq!(imported.len(), 4);
    assert_eq!(
        imported
            .iter()
            .find(|y| y.student_id == "s1")
            .unwrap()
            .grade,
        3
    );
    assert_eq!(
        imported
            .iter()
            .find(|y| y.student_id == "s1")
            .unwrap()
            .attributes["haus"],
        crate::json_value!(2)
    );
    assert_eq!(
        imported
            .iter()
            .find(|y| y.student_id == "inactive-ten")
            .unwrap()
            .status,
        StudentStatus::Inactive
    );
    assert_eq!(
        imported
            .iter()
            .find(|y| y.student_id == "ten")
            .unwrap()
            .status,
        StudentStatus::Active
    );
    assert_eq!(result.input.periods, old.input.periods);
    assert_eq!(
        result
            .input
            .student_years
            .iter()
            .filter(|y| y.start_year == 2026)
            .count(),
        6
    );
}

#[test]
fn missing_previous_year_or_disabled_copy_starts_empty() {
    let (_dir, app, old) = setup();
    let ctx = Context::background();
    for (year, copy) in [(2028, true), (2027, false)] {
        let draft = app.draft_school_year(&ctx, year, copy).unwrap();
        assert_eq!(draft.source_year(), None);
        assert!(draft.rows().is_empty());
    }
    assert!(app.draft_school_year(&ctx, 2026, true).is_err());
    assert!(app.draft_school_year(&ctx, 999, true).is_err());
    assert_eq!(app.snapshot(&ctx).unwrap(), old);
}

#[test]
fn explicit_school_year_source_can_skip_years_and_must_exist() {
    let (_dir, app, old) = setup();
    let ctx = Context::background();
    let original = std::sync::Arc::new(old);
    let error = Service::draft_school_year_from_source(&ctx, original.clone(), 2028, Some(2027))
        .unwrap_err();
    assert_eq!(super::describe(&error).code, "not_found");

    // Students only move up, so the source has to be an earlier year.
    let error = Service::draft_school_year_from_source(&ctx, original.clone(), 2025, Some(2026));
    let error = super::describe(&error.unwrap_err());
    let place = (&*error.code, error.field.as_deref());
    assert_eq!(place, ("invalid", Some("source_year")));

    let draft =
        Service::draft_school_year_from_source(&ctx, original.clone(), 2028, Some(2026)).unwrap();
    assert_eq!(draft.source_year(), Some(2026));
    let committed = app
        .commit(&ctx, &app.prepare_school_year(&ctx, &draft).unwrap())
        .unwrap();
    let copied = committed
        .input
        .student_years
        .iter()
        .find(|row| row.start_year == 2028)
        .unwrap();
    let source = &original.input.student_years[0];
    assert_eq!(copied.student_id, source.student_id);
    // Two years later the student is two grades further.
    assert_eq!(copied.grade, source.grade + 2);
    assert_eq!(copied.attributes, source.attributes);
    assert_eq!(committed.input.periods, original.input.periods);
}

#[test]
fn first_day_decides_about_the_school_year() {
    for (date, year) in [
        ("2026-06-30", Some(2025)),
        ("2026-07-01", Some(2026)),
        ("2027-01-31", Some(2026)),
        ("0202-09-01", None),
        ("2026-13-01", None),
        ("", None),
    ] {
        assert_eq!(crate::model::start_year_of(date), year, "{date}");
    }
}

#[test]
fn school_year_preview_is_editable_validated_and_revision_bound() {
    let (_dir, app, old) = setup();
    let ctx = Context::background();
    let mut draft = app.draft_school_year(&ctx, 2027, true).unwrap();
    draft.rows_mut()[0].grade = 11;
    assert_eq!(
        super::describe(&app.prepare_school_year(&ctx, &draft).unwrap_err()).code,
        "invalid"
    );
    draft.rows_mut()[0].grade = 4;
    let review = app.prepare_school_year(&ctx, &draft).unwrap();
    let mut student = old.input.students[0].clone();
    student.first_name = "Anderer Name".into();
    let changed = prepare_student(&app, &old, student).unwrap();
    app.commit(&ctx, &changed).unwrap();
    assert_eq!(
        super::describe(&app.commit(&ctx, &review).unwrap_err()).code,
        "conflict"
    );
    assert_eq!(
        super::describe(&app.prepare_school_year(&ctx, &draft).unwrap_err()).code,
        "conflict"
    );
}

#[test]
fn period_copy_uses_own_school_year_cohort_and_new_offer_ids() {
    let (_dir, app, initial) = setup();
    let old = population(&app, &initial);
    let old = target_year(&app, &old);
    let ctx = Context::background();
    let mut draft = app.draft_period(&ctx, 2027, Some("p1")).unwrap();
    assert!(draft.period.name.is_empty());
    assert!(draft.period.start.is_empty());
    assert!(draft.period.end.is_empty());
    assert_eq!(draft.weekdays(), &[2]);
    assert!(draft.offers().iter().all(|o| o.selected));
    assert_ne!(draft.offers()[0].id(), "o1");
    dates(&mut draft);
    let review = app.prepare_period(&ctx, &draft).unwrap();
    assert_eq!(app.snapshot(&ctx).unwrap(), old);
    let result = app.commit(&ctx, &review).unwrap();
    let participants: Vec<_> = result
        .input
        .participations
        .iter()
        .filter(|p| p.period_id == draft.period.id)
        .map(|p| p.student_id.as_str())
        .collect();
    assert_eq!(participants, vec!["s1", "ten"]);
    assert_eq!(result.input.courses, old.input.courses);
    assert_eq!(result.input.wishes, old.input.wishes);
    assert!(result.allocation_runs.is_empty());
    let offer = result
        .input
        .offers
        .iter()
        .find(|o| o.id == draft.offers()[0].id())
        .unwrap();
    assert_eq!(offer.course_id, "c1");
    assert_ne!(offer.day_id, "d1");
    let conditions: Vec<_> = result
        .input
        .restrictions
        .iter()
        .filter(|r| r.offer_id == offer.id)
        .map(|r| &r.condition)
        .collect();
    let source: Vec<_> = old
        .input
        .restrictions
        .iter()
        .filter(|r| r.offer_id == "o1")
        .map(|r| &r.condition)
        .collect();
    assert_eq!(conditions, source);
    assert_eq!(
        result.input.offers.iter().find(|o| o.id == "o1"),
        old.input.offers.first()
    );
}

#[test]
fn changing_days_requires_resolution_only_for_selected_offers() {
    let (_dir, app, old) = setup();
    let ctx = Context::background();
    let mut draft = app.draft_period(&ctx, 2026, Some("p1")).unwrap();
    dates(&mut draft);
    draft.set_weekdays(vec![4]).unwrap();
    assert_eq!(draft.offers()[0].weekday, None);
    assert!(app.prepare_period(&ctx, &draft).is_err());
    draft.offers_mut()[0].weekday = Some(4);
    assert!(app.prepare_period(&ctx, &draft).is_ok());
    draft.offers_mut()[0].weekday = None;
    draft.offers_mut()[0].selected = false;
    assert!(app.prepare_period(&ctx, &draft).is_ok());
    assert!(draft.set_weekdays(vec![2, 2]).is_err());
    assert!(draft.set_weekdays(vec![8]).is_err());
    assert_eq!(app.snapshot(&ctx).unwrap(), old);
}

#[test]
fn new_period_requires_own_name_dates_and_valid_unoccupied_window() {
    let (_dir, app, old) = setup();
    let ctx = Context::background();
    let mut draft = app.draft_period(&ctx, 2026, None).unwrap();
    assert!(app.prepare_period(&ctx, &draft).is_err());
    dates(&mut draft);
    draft.set_weekdays(vec![1, 5]).unwrap();
    assert!(app.prepare_period(&ctx, &draft).is_ok());
    draft.period.start = "2026-12-31".into();
    assert!(app.prepare_period(&ctx, &draft).is_err());
    draft.period.start = "2027-01-01".into();
    draft.period.end = "2028-01-01".into();
    assert!(app.prepare_period(&ctx, &draft).is_err());
    assert_eq!(app.snapshot(&ctx).unwrap(), old);
}

#[test]
fn later_new_or_active_students_only_receive_notices_for_existing_periods() {
    let (_dir, app, old) = setup();
    let ctx = Context::background();
    let mut student = old.input.students[0].clone();
    student.id = "new".into();
    student.first_name = "Neu".into();
    let review = prepare_student(&app, &old, student).unwrap();
    assert!(review.notices().is_empty());
    let current = app.commit(&ctx, &review).unwrap();
    let id = "new".to_string();
    let year = StudentYear {
        start_year: 2026,
        student_id: id.clone(),
        grade: 1,
        home_group: String::new(),
        status: StudentStatus::Active,
        attributes: Attributes::new(),
    };
    let review = prepare_student_year(&app, &current, year).unwrap();
    assert_eq!(review.notices()[0].code, "participation_missing");
    let current = app.commit(&ctx, &review).unwrap();
    assert!(
        !current
            .input
            .participations
            .iter()
            .any(|p| p.student_id == id)
    );
    let mut year = current.input.student_years[0].clone();
    year.student_id = "s1".into();
    year.status = StudentStatus::Inactive;
    let review = prepare_student_year(&app, &current, year).unwrap();
    assert_eq!(review.notices()[0].code, "participation_retained");
    let current = app.commit(&ctx, &review).unwrap();
    assert!(
        current
            .input
            .participations
            .iter()
            .any(|p| p.student_id == "s1")
    );
}

#[test]
fn inactive_student_can_be_added_and_removed_without_changing_status() {
    let (_dir, app, initial) = setup();
    let old = population(&app, &initial);
    let ctx = Context::background();
    let review = app
        .prepare_participation(&ctx, &old, "p1", "inactive", true)
        .unwrap();
    let current = app.commit(&ctx, &review).unwrap();
    assert_eq!(
        current
            .input
            .student_years
            .iter()
            .find(|y| y.student_id == "inactive")
            .unwrap()
            .status,
        StudentStatus::Inactive
    );
    let review = app
        .prepare_participation(&ctx, &current, "p1", "s1", false)
        .unwrap();
    assert_eq!(review.effects().removed_wishes.len(), 1);
    let current = app.commit(&ctx, &review).unwrap();
    assert!(current.input.wishes.is_empty());
    assert!(
        app.prepare_participation(&ctx, &current, "p1", "unknown", true)
            .is_err()
    );
}

pub(super) struct Exact;
impl Backend for Exact {
    fn solve(&self, ctx: &Context, request: &Request) -> Result<Solution> {
        if request.model.variables > 18 {
            bail!("Testfall zu groß");
        }
        let terms = crate::optimization::objective_terms(&request.model.goals[request.goal]);
        let mut best = None;
        for mask in 0..(1usize << request.model.variables) {
            ctx.check()?;
            let values = (0..request.model.variables)
                .map(|i| mask & (1 << i) != 0)
                .collect::<Vec<_>>();
            if crate::optimization::verify_rows(&request.model, &request.frozen, &values).is_err() {
                continue;
            }
            let cost = crate::optimization::cost(&terms, &values);
            if best.as_ref().is_none_or(|(previous, _)| cost < *previous) {
                best = Some((cost, values));
            }
        }
        let (_, values) = best.ok_or_else(|| anyhow::anyhow!("Keine Testlösung"))?;
        Ok(Solution {
            status: "Optimal".into(),
            feasible: true,
            values,
        })
    }
}
struct TimedOut;
impl Backend for TimedOut {
    fn solve(&self, _: &Context, _: &Request) -> Result<Solution> {
        Ok(Solution {
            status: "Time limit reached".into(),
            ..Solution::default()
        })
    }
}

#[test]
fn analysis_and_allocation_use_stored_participants_despite_inactive_status() {
    let (_dir, app, old) = setup();
    let ctx = Context::background();
    let mut year = old.input.student_years[0].clone();
    year.status = StudentStatus::Inactive;
    let review = prepare_student_year(&app, &old, year).unwrap();
    let current = app.commit(&ctx, &review).unwrap();
    assert!(app.analyze(&ctx, "p1", 5).unwrap().feasible);
    let result = app
        .allocate_with_backend(&ctx, &current, "p1", 5, &Exact)
        .unwrap();
    assert_eq!(result.allocations.len(), 1);
    assert_eq!(result.period_results[0].score, Score::new("1").unwrap());
    assert_eq!(result.allocation_runs[0].status, "optimal");
    assert_eq!(result.allocation_runs[0].proven_stages, [1, 2, 3]);
}

#[test]
fn gap_priorities_are_normalized_atomically_when_allocating() {
    let (_dir, app, old) = setup();
    let ctx = Context::background();
    let mut snapshot = old.clone();
    snapshot.input.wishes[0].priority = 2;
    app.open(&ctx)
        .unwrap()
        .restore(&ctx, &old, &snapshot)
        .unwrap();
    let current = app.snapshot(&ctx).unwrap();
    let result = app
        .allocate_with_backend(&ctx, &current, "p1", 5, &Exact)
        .unwrap();
    assert_eq!(result.input.wishes[0].priority, 1);
    assert_eq!(result.allocations[0].priority, Some(1));
    assert_eq!(result.period_results[0].score, Score::new("1").unwrap());
}

#[test]
fn fulfilled_zero_score_wish_still_counts_as_fulfilled() {
    let (_dir, app, old) = setup();
    let ctx = Context::background();
    let mut input = old.input.clone();
    input.periods[0].scores[1] = Score::new("0").unwrap();
    input
        .restrictions
        .iter_mut()
        .find(|r| matches!(r.condition, Condition::MaxParticipants { .. }))
        .unwrap()
        .condition = Condition::MaxParticipants { value: 0 };
    input.courses.push(Course {
        id: "b".into(),
        name: "Offen".into(),
        leader: String::new(),
    });
    input.offers.push(Offer {
        id: "b-offer".into(),
        day_id: "d1".into(),
        course_id: "b".into(),
        variant: String::new(),
    });
    input.wishes.push(model::Wish {
        student_id: "s1".into(),
        day_id: "d1".into(),
        offer_id: "b-offer".into(),
        priority: 2,
    });
    let review = app.prepare_change(&ctx, &old, input).unwrap();
    let current = app.commit(&ctx, &review).unwrap();
    assert_eq!(current.input.wishes.len(), 2);
    let result = app
        .allocate_with_backend(&ctx, &current, "p1", 5, &Exact)
        .unwrap();
    assert_eq!(result.allocations[0].priority, Some(2));
    assert_eq!(result.allocations[0].score, Score::new("0").unwrap());
    assert_eq!(
        result.allocation_runs[0]
            .value
            .students_without_fulfilled_wish,
        0
    );
}

#[test]
fn canceled_initialization_creates_nothing() {
    let parent = tempfile::tempdir().unwrap();
    let directory = parent.path().join("daten");
    let app = Service::new(&directory, None);
    let ctx = Context::background();
    ctx.cancel();
    assert_eq!(error_code(app.init(&ctx)), "canceled");
    assert_eq!(error_code(app.reinitialize(&ctx)), "canceled");
    assert!(!directory.exists());
}

#[test]
fn cancellation_and_abandoned_previews_do_not_create_records() {
    let (_dir, app, old) = setup();
    let ctx = Context::background();
    let draft = app.draft_school_year(&ctx, 2027, true).unwrap();
    let review = app.prepare_school_year(&ctx, &draft).unwrap();
    assert_eq!(app.snapshot(&ctx).unwrap(), old);
    ctx.cancel();
    assert_eq!(
        super::describe(&app.commit(&ctx, &review).unwrap_err()).code,
        "canceled"
    );
    assert_eq!(app.snapshot(&Context::background()).unwrap(), old);
}

#[test]
fn backup_exports_are_atomic_and_protect_database_and_settings() {
    let (dir, app, old) = setup();
    let ctx = Context::background();
    for path in [&app.db_path, &app.directory.join("config.toml")] {
        assert!(app.export_backup(&ctx, path).is_err());
    }
    let path = dir.path().join("backup.json");
    app.export_backup(&ctx, &path).unwrap();
    assert_eq!(
        crate::store::decode_backup(&ctx, std::fs::File::open(path).unwrap()).unwrap(),
        old
    );
}

pub(super) fn error_code<T: std::fmt::Debug>(result: Result<T>) -> String {
    crate::application::describe(&result.unwrap_err()).code
}

#[test]
fn unusable_backups_are_explained() {
    let (dir, app, old) = setup();
    let ctx = Context::background();
    let path = dir.path().join("backup.json");
    assert_eq!(error_code(read_backup(&ctx, &path)), "backup_unreadable");
    assert_eq!(
        error_code(read_backup(&ctx, dir.path())),
        "backup_unreadable"
    );
    // Planning data without results is an import, not a backup.
    let mut import = vec![];
    model::encode(&ctx, &mut import, &old.input).unwrap();
    std::fs::write(&path, import).unwrap();
    assert_eq!(error_code(read_backup(&ctx, &path)), "backup_invalid");
    app.export_backup(&ctx, &path).unwrap();
    assert_eq!(read_backup(&ctx, &path).unwrap(), old);
    let bytes = std::fs::read(&path).unwrap();
    std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
    assert_eq!(error_code(read_backup(&ctx, &path)), "backup_invalid");
    std::fs::write(&path, [0xff, 0xfe]).unwrap();
    assert_eq!(error_code(read_backup(&ctx, &path)), "backup_invalid");
    let canceled = Context::background();
    canceled.cancel();
    app.export_backup(&ctx, &path).unwrap();
    assert_eq!(error_code(read_backup(&canceled, &path)), "canceled");
}

#[test]
fn restore_replaces_everything_and_rejects_outdated_previews() {
    let (_dir, app, old) = setup();
    let ctx = Context::background();
    let empty = Snapshot::default();
    app.restore(&ctx, &old, &empty).unwrap();
    let restored = app.snapshot(&ctx).unwrap();
    assert!(restored.input.students.is_empty());
    assert_eq!(error_code(app.restore(&ctx, &old, &old)), "conflict");
    let lock = crate::application::acquire_allocation_lock(&app.db_path).unwrap();
    assert_eq!(error_code(app.restore(&ctx, &restored, &old)), "conflict");
    drop(lock);
    app.restore(&ctx, &restored, &old).unwrap();
    assert_eq!(app.snapshot(&ctx).unwrap(), old);
}

/// Database files and temporary leftovers, without the lock.
pub(super) fn names(directory: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(directory)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.contains("sqlite") && !n.ends_with(".lock") || n.starts_with('.'))
        // Windows keeps an inactive journal next to every database.
        .filter(|n| !cfg!(windows) || !n.ends_with(".sqlite-journal"))
        .collect();
    names.sort();
    names
}

#[test]
fn copies_before_a_restore_are_private_and_never_overwritten() {
    let (_dir, app, old) = setup();
    let ctx = Context::background();
    let first = app.keep_copy(&ctx, &old, "vorher").unwrap();
    let second = app.keep_copy(&ctx, &Snapshot::default(), "vorher").unwrap();
    assert!(first.ends_with("vorher.json") && second.ends_with("vorher-2.json"));
    assert_eq!(read_backup(&ctx, &first).unwrap(), old);
    assert_eq!(read_backup(&ctx, &second).unwrap(), Snapshot::default());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&first), 0o600);
        assert_eq!(mode(first.parent().unwrap()), 0o700);
    }
}

#[test]
fn new_backups_do_not_replace_files_and_have_a_size_limit() {
    let (dir, app, _) = setup();
    let ctx = Context::background();
    let path = dir.path().join("neu.json");
    std::fs::write(&path, "wichtig").unwrap();
    assert_eq!(
        error_code(app.export_new_backup(&ctx, &path)),
        "backup_exists"
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"wichtig");
    let large = std::fs::File::create(&path).unwrap();
    large
        .set_len(crate::domain::MAX_JSON_BYTES as u64 + 1)
        .unwrap();
    assert_eq!(error_code(read_backup(&ctx, &path)), "backup_too_large");
}

#[test]
fn oversized_exports_keep_the_destination_and_leave_no_temporary_file() {
    let (dir, app, old) = setup();
    let ctx = Context::background();
    let mut input = old.input.clone();
    input.students[0].first_name = "x".repeat(crate::domain::MAX_JSON_BYTES);
    let review = app.prepare_change(&ctx, &old, input).unwrap();
    app.commit(&ctx, &review).unwrap();
    let path = dir.path().join("backup.json");
    std::fs::write(&path, "wichtig").unwrap();
    let error = app.export_backup(&ctx, &path).unwrap_err();
    assert!(format!("{error:#}").contains("32 MiB"), "{error:#}");
    assert_eq!(std::fs::read(&path).unwrap(), b"wichtig");
    let left = std::fs::read_dir(dir.path()).unwrap().any(|entry| {
        let name = entry.unwrap().file_name();
        name.to_string_lossy().starts_with(".mittagsband-export-")
    });
    assert!(!left);
}

#[test]
fn an_interrupted_write_is_rolled_back_on_the_next_start() {
    let (dir, app, old) = setup();
    let db = rusqlite::Connection::open(&app.db_path).unwrap();
    // Der kleine Cache schreibt noch vor dem Commit in die Datenbank.
    db.execute_batch(
        "PRAGMA journal_mode=DELETE; PRAGMA cache_size=1; BEGIN IMMEDIATE;
         CREATE TABLE filler(x); DELETE FROM wishes;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<500)
         INSERT INTO filler SELECT randomblob(1000) FROM n;",
    )
    .unwrap();
    // Eine Kopie im laufenden Schreibvorgang entspricht dem Stand nach einem Stromausfall.
    let crashed = Service::new(dir.path().join("absturz"), None);
    std::fs::create_dir(&crashed.directory).unwrap();
    for suffix in ["", "-journal"] {
        let name = |path: &Path| format!("{}{suffix}", path.display());
        std::fs::copy(name(&app.db_path), name(&crashed.db_path)).unwrap();
    }
    drop(db);
    assert_ne!(
        std::fs::metadata(&crashed.db_path).unwrap().len(),
        std::fs::metadata(&app.db_path).unwrap().len()
    );
    let ctx = Context::background();
    let copy = Service::new(dir.path().join("lesen"), None);
    std::fs::create_dir(&copy.directory).unwrap();
    for suffix in ["", "-journal"] {
        let name = |path: &Path| format!("{}{suffix}", path.display());
        std::fs::copy(name(&crashed.db_path), name(&copy.db_path)).unwrap();
    }
    assert_eq!(crashed.snapshot(&ctx).unwrap(), old);
    // Auch der lesende Zugang braucht dafür einmal Schreibrechte.
    assert_eq!(copy.reader(&ctx).unwrap().snapshot(), &old);
}

#[test]
fn a_locked_database_is_not_reported_as_incompatible() {
    let (_dir, app, old) = setup();
    let db = rusqlite::Connection::open(&app.db_path).unwrap();
    db.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let ctx = Context::background();
    let error = app.snapshot(&ctx).unwrap_err();
    assert_ne!(
        crate::application::describe(&error).code,
        "schema_incompatible"
    );
    db.execute_batch("ROLLBACK").unwrap();
    assert_eq!(app.snapshot(&ctx).unwrap(), old);
}

#[test]
fn schema_error_has_a_stable_classification_and_does_not_initialize_missing_data() {
    let dir = tempfile::tempdir().unwrap();
    let app = Service::new(dir.path(), None);
    let ctx = Context::background();
    assert_eq!(
        super::describe(&app.snapshot(&ctx).unwrap_err()).code,
        "not_initialized"
    );
    assert!(!app.db_path.exists());
    drop(crate::store::tests::foreign_database(&app.db_path));
    assert_eq!(
        super::describe(&app.open(&ctx).err().unwrap()).code,
        "schema_incompatible"
    );
}

#[test]
fn own_plan_is_allocated_with_highs() {
    let (_dir, app, old) = setup();
    let result = app
        .allocate(&Context::background(), &old, "p1", 30)
        .unwrap();
    assert_eq!(result.allocation_runs[0].status, "optimal");
    assert_eq!(result.allocations.len(), 1);
}

#[test]
fn feasible_fallback_is_saved() {
    let (_dir, app, old) = setup();
    let ctx = Context::background();
    let result = app
        .allocate_with_backend(&ctx, &old, "p1", 5, &TimedOut)
        .unwrap();
    assert!(result.allocation_runs[0].timed_out);
    assert_eq!(result.allocation_runs[0].status, "feasible");
    assert_eq!(result.allocations.len(), 1);
}

struct Action<'a>(Box<dyn Fn() -> Result<()> + 'a>);
impl Backend for Action<'_> {
    fn solve(&self, _: &Context, _: &Request) -> Result<Solution> {
        (self.0)()?;
        Ok(Solution {
            status: "Time limit reached".into(),
            ..Solution::default()
        })
    }
}

#[test]
fn solver_failures_cancellation_and_concurrent_edits_preserve_results() {
    let (_dir, app, initial) = setup();
    let ctx = Context::background();
    let old = app
        .allocate_with_backend(&ctx, &initial, "p1", 5, &Exact)
        .unwrap();
    let failure = Action(Box::new(|| bail!("Testfehler")));
    assert!(
        app.allocate_with_backend(&ctx, &old, "p1", 5, &failure)
            .is_err()
    );
    assert_eq!(app.snapshot(&ctx).unwrap(), old);
    let user = Context::background();
    let canceled = Action(Box::new(|| {
        user.cancel();
        Ok(())
    }));
    assert_eq!(
        super::describe(
            &app.allocate_with_backend(&user, &old, "p1", 5, &canceled)
                .unwrap_err()
        )
        .code,
        "canceled"
    );
    assert_eq!(app.snapshot(&ctx).unwrap(), old);
    let edit = Action(Box::new(|| {
        let mut student = old.input.students[0].clone();
        student.first_name = "Zwischenzeitlich".into();
        let review = prepare_student(&app, &old, student)?;
        app.commit(&ctx, &review)?;
        Ok(())
    }));
    assert_eq!(
        super::describe(
            &app.allocate_with_backend(&ctx, &old, "p1", 5, &edit)
                .unwrap_err()
        )
        .code,
        "conflict"
    );
    let changed = app.snapshot(&ctx).unwrap();
    assert_eq!(changed.allocations, old.allocations);
    assert_eq!(changed.input.students[0].first_name, "Zwischenzeitlich");
}

#[test]
fn second_allocation_prefers_student_with_lower_historical_coverage() {
    let (_dir, app, old) = setup();
    let ctx = Context::background();
    let mut input = old.input.clone();
    let mut student = input.students[0].clone();
    student.id = "s2".into();
    input.students.push(student);
    let mut year = input.student_years[0].clone();
    year.student_id = "s2".into();
    input.student_years.push(year);
    input.participations.push(Participation {
        period_id: "p1".into(),
        student_id: "s2".into(),
    });
    let mut wish = input.wishes[0].clone();
    wish.student_id = "s2".into();
    input.wishes.push(wish);
    input
        .restrictions
        .iter_mut()
        .find(|r| matches!(r.condition, Condition::MaxParticipants { .. }))
        .unwrap()
        .condition = Condition::MaxParticipants { value: 1 };
    input.courses.push(Course {
        id: "open".into(),
        name: "Offen".into(),
        leader: String::new(),
    });
    input.offers.push(Offer {
        id: "open-offer".into(),
        day_id: "d1".into(),
        course_id: "open".into(),
        variant: String::new(),
    });
    let review = app.prepare_change(&ctx, &old, input).unwrap();
    let current = app.commit(&ctx, &review).unwrap();
    let first = app
        .allocate_with_backend(&ctx, &current, "p1", 5, &Exact)
        .unwrap();
    let loser = first
        .period_results
        .iter()
        .find(|r| r.score == Score::new("0").unwrap())
        .unwrap()
        .student_id
        .clone();
    let mut draft = app.draft_period(&ctx, 2026, Some("p1")).unwrap();
    dates(&mut draft);
    let review = app.prepare_period(&ctx, &draft).unwrap();
    let second = app.commit(&ctx, &review).unwrap();
    assert_eq!(second.allocations, first.allocations);
    assert_eq!(second.allocation_runs, first.allocation_runs);
    let target = second
        .input
        .offers
        .iter()
        .find(|o| o.course_id == "c1" && o.id != "o1")
        .unwrap();
    let mut input = second.input.clone();
    for id in ["s1", "s2"] {
        input.wishes.push(model::Wish {
            student_id: id.into(),
            day_id: target.day_id.clone(),
            offer_id: target.id.clone(),
            priority: 1,
        });
    }
    let review = app.prepare_change(&ctx, &second, input).unwrap();
    let second = app.commit(&ctx, &review).unwrap();
    let result = app
        .allocate_with_backend(&ctx, &second, &draft.period.id, 5, &Exact)
        .unwrap();
    assert_eq!(
        result
            .allocations
            .iter()
            .find(|a| a.student_id == loser && a.day_id == target.day_id)
            .unwrap()
            .priority,
        Some(1)
    );
    let run = result
        .allocation_runs
        .iter()
        .find(|r| r.period_id == draft.period.id)
        .unwrap();
    assert_eq!(run.value.weighted_fairness, "1/2");
    assert_eq!(run.proven_stages, [1, 2, 3]);
}

#[test]
fn ineligible_wish_options_and_capacity_zero_are_distinct() {
    let (_dir, app, old) = setup();
    let ctx = Context::background();
    let mut input = old.input.clone();
    input.student_years[0]
        .attributes
        .insert("basketball".into(), crate::json_value!(false));
    let review = app.prepare_change(&ctx, &old, input).unwrap();
    let current = app.commit(&ctx, &review).unwrap();
    let choices = app.wish_choices(&ctx, &current, "s1", "d1").unwrap();
    assert!(!choices.choices[0].eligible);
    assert_eq!(
        super::describe(&app.analyze(&ctx, "p1", 5).unwrap_err()).code,
        "infeasible"
    );
    let mut input = old.input.clone();
    input
        .restrictions
        .iter_mut()
        .find(|r| matches!(r.condition, Condition::MaxParticipants { .. }))
        .unwrap()
        .condition = Condition::MaxParticipants { value: 0 };
    let review = app.prepare_change(&ctx, &current, input).unwrap();
    let current = app.commit(&ctx, &review).unwrap();
    let choices = app.wish_choices(&ctx, &current, "s1", "d1").unwrap();
    assert!(choices.choices[0].eligible);
    assert_eq!(
        super::describe(&app.analyze(&ctx, "p1", 5).unwrap_err()).code,
        "infeasible"
    );
}

#[test]
fn creation_without_copy_can_start_empty_and_later_be_configured() {
    let (_dir, app, _old) = setup();
    let ctx = Context::background();
    let mut draft = app.draft_period(&ctx, 2026, None).unwrap();
    dates(&mut draft);
    assert!(draft.offers().is_empty());
    let review = app.prepare_period(&ctx, &draft).unwrap();
    let current = app.commit(&ctx, &review).unwrap();
    assert_eq!(
        current
            .input
            .participations
            .iter()
            .filter(|p| p.period_id == draft.period.id)
            .count(),
        1
    );
    assert_eq!(
        super::describe(&app.analyze(&ctx, &draft.period.id, 5).unwrap_err()).code,
        "invalid"
    );
}

#[test]
fn reactivation_also_reports_existing_participation_without_recreating_it() {
    let (_dir, app, old) = setup();
    let ctx = Context::background();
    let mut year = old.input.student_years[0].clone();
    year.status = StudentStatus::Inactive;
    let review = prepare_student_year(&app, &old, year).unwrap();
    let current = app.commit(&ctx, &review).unwrap();
    let mut year = current.input.student_years[0].clone();
    year.status = StudentStatus::Active;
    let review = prepare_student_year(&app, &current, year).unwrap();
    assert_eq!(review.notices()[0].code, "participation_present");
    let result = app.commit(&ctx, &review).unwrap();
    assert_eq!(result.input.participations, old.input.participations);
}

#[test]
fn change_preview_reports_new_wish_from_nonparticipant_before_commit() {
    let (_dir, app, old) = setup();
    let ctx = Context::background();
    let mut input = old.input.clone();
    let mut student = input.students[0].clone();
    student.id = "not-participating".into();
    input.students.push(student);
    let mut year = input.student_years[0].clone();
    year.student_id = "not-participating".into();
    input.student_years.push(year);
    let wish = model::Wish {
        student_id: "not-participating".into(),
        day_id: "d1".into(),
        offer_id: "o1".into(),
        priority: 1,
    };
    input.wishes.push(wish.clone());
    let review = app.prepare_change(&ctx, &old, input).unwrap();
    assert_eq!(review.effects().rejected_wishes[0].wish, wish);
    assert!(review.effects().removed_wishes.is_empty());
    assert_eq!(app.snapshot(&ctx).unwrap(), old);
    let next = app.commit(&ctx, &review).unwrap();
    assert_eq!(next.input.wishes, old.input.wishes);
}

#[test]
fn importing_initial_periods_and_participants_has_no_participation_notices() {
    let (_source_dir, _source_app, snapshot) = setup();
    let dir = tempfile::tempdir().unwrap();
    let app = Service::new(dir.path(), None);
    let ctx = Context::background();
    app.init(&ctx).unwrap();
    let empty = app.snapshot(&ctx).unwrap();
    let review = app.prepare_change(&ctx, &empty, snapshot.input).unwrap();
    assert!(review.notices().is_empty());
}

#[test]
fn changes_of_other_programs_are_found_and_nothing_else() {
    let (dir, app, shown) = setup();
    let ctx = Context::background();
    let other = Service::new(dir.path(), None);
    let files = names(dir.path());
    assert_eq!(app.changed_since(&ctx, Some(&shown)).unwrap(), None);

    // Same number of records and characters.
    let mut student = shown.input.students[0].clone();
    student.first_name = student.first_name.chars().rev().collect();
    let review = prepare_student(&other, &shown, student).unwrap();
    let changed = other.commit(&ctx, &review).unwrap();
    let found = app.changed_since(&ctx, Some(&shown)).unwrap();
    assert_eq!(found.as_ref(), Some(&changed));
    assert_eq!(app.changed_since(&ctx, Some(&changed)).unwrap(), None);
    assert_eq!(app.changed_since(&ctx, None).unwrap(), Some(changed));
    assert_eq!(names(dir.path()), files);
}

#[test]
fn looking_for_changes_neither_creates_nor_hides_anything() {
    let (_dir, _, shown) = setup();
    let ctx = Context::background();
    let dir = tempfile::tempdir().unwrap();
    let app = Service::new(dir.path().join("neu"), None);
    assert_eq!(app.changed_since(&ctx, None).unwrap(), None);
    // The plan shown before is gone: an error, not an empty state.
    assert_eq!(
        error_code(app.changed_since(&ctx, Some(&shown))),
        "not_initialized"
    );
    assert!(!app.directory.exists());

    app.init(&ctx).unwrap();
    let db = rusqlite::Connection::open(&app.db_path).unwrap();
    db.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let short = Context::background().with_timeout(std::time::Duration::from_millis(200));
    assert!(app.changed_since(&short, Some(&shown)).is_err());
    db.execute_batch("ROLLBACK").unwrap();
    let found = app.changed_since(&ctx, Some(&shown)).unwrap();
    assert_eq!(found, Some(Snapshot::default()));
}

/// A lock is no mistake of the user.
#[test]
fn a_lock_during_the_preview_does_not_make_the_change_invalid() {
    let busy = rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(5), None);
    assert_eq!(describe(&invalid(busy.into())).code, "database_in_use");
    assert_eq!(describe(&invalid(anyhow::anyhow!("x"))).code, "invalid");
}

/// Another program may hold the plan before we open it, and a reader only stops the last step.
#[test]
fn a_locked_plan_is_reported_and_stays_as_it_is() {
    type Change = fn(&Service, &Snapshot) -> Result<Snapshot>;
    let changes: [(&str, Change); 3] = [
        ("commit", |app, old| {
            let mut input = old.input.clone();
            input.courses[0].name = "Neu".into();
            let review = app.prepare_change(&Context::background(), old, input)?;
            app.commit(&Context::background(), &review)
        }),
        ("restore", |app, old| {
            app.restore(&Context::background(), old, &Snapshot::default())
        }),
        ("allocate", |app, old| {
            app.allocate_with_backend(&Context::background(), old, "p1", 60, &Exact)
        }),
    ];
    let locks = [
        "BEGIN EXCLUSIVE",
        "BEGIN IMMEDIATE",
        "BEGIN; SELECT count(*) FROM students",
    ];
    // Every attempt waits for several seconds.
    std::thread::scope(|scope| {
        for (name, change) in changes {
            for lock in locks {
                scope.spawn(move || {
                    let (_dir, app, old) = setup();
                    let other = rusqlite::Connection::open(&app.db_path).unwrap();
                    other.execute_batch(lock).unwrap();
                    let code = error_code(change(&app, &old));
                    assert_eq!(code, "database_in_use", "{name}: {lock}");
                    other.execute_batch("ROLLBACK").unwrap();
                    let stored = app.snapshot(&Context::background()).unwrap();
                    assert_eq!(stored, old, "{name}: {lock}");
                    change(&app, &old).unwrap_or_else(|e| panic!("{name}: {e:#}"));
                });
            }
        }
    });
}
