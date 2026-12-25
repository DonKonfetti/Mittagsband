use super::*;
use crate::{
    application::{Current, describe},
    domain::Score,
    json_value,
    model::StudentStatus,
    store,
};
use std::{collections::BTreeMap, fs};

fn context() -> Context {
    Context::background()
}

fn example() -> Snapshot {
    let file = include_bytes!("../../../../../examples/two-periods.json");
    store::decode_backup(&context(), file.as_slice()).unwrap()
}

fn stored(snapshot: &Snapshot) -> (tempfile::TempDir, Service) {
    let directory = tempfile::tempdir().unwrap();
    let app = Service::new(directory.path(), None);
    app.restore_beside(&context(), &Current::Missing, snapshot)
        .unwrap();
    (directory, app)
}

fn reader(snapshot: &Snapshot) -> Reader {
    stored(snapshot).1.reader(&context()).unwrap()
}

/// Copies of student-b in both school years who take part in "current" without wishes.
fn add_students(snapshot: &mut Snapshot, count: usize) {
    let input = &mut snapshot.input;
    for number in 0..count {
        let id = format!("neu-{number:03}");
        let mut student = input.students[1].clone();
        student.id.clone_from(&id);
        student.first_name = format!("Kind {number:03}");
        student.last_name = "Muster".into();
        input.students.push(student);
        let years = input
            .student_years
            .iter()
            .filter(|y| y.student_id == "student-b");
        let years: Vec<_> = years
            .map(|y| StudentYear {
                student_id: id.clone(),
                ..y.clone()
            })
            .collect();
        input.student_years.extend(years);
        let period_id = "current".into();
        input.participations.push(crate::model::Participation {
            period_id,
            student_id: id,
        });
    }
}

fn edit_run(snapshot: &mut Snapshot, state: &str) {
    snapshot.allocation_runs[0].result_state = state.into();
}

/// Code and field of a failed answer.
fn problem<T>(result: Result<T>) -> (String, String) {
    let error = describe(&result.err().expect("Fehler erwartet"));
    (error.code, error.field.unwrap_or_default())
}

fn pair(code: &str, field: &str) -> (String, String) {
    (code.into(), field.into())
}

fn ids(list: &StudentList) -> Vec<&str> {
    list.page
        .items
        .iter()
        .map(|s| s.student_id.as_str())
        .collect()
}

fn in_current() -> StudentQuery {
    StudentQuery {
        period_id: Some("current".into()),
        ..Default::default()
    }
}

fn in_year(year: i16) -> StudentQuery {
    StudentQuery {
        start_year: Some(year),
        ..Default::default()
    }
}

fn results_of(period: &str, view: ResultView) -> ResultQuery {
    ResultQuery {
        period_id: period.into(),
        view,
        ..Default::default()
    }
}

#[test]
fn overview_without_a_plan_creates_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let app = Service::new(directory.path(), None);
    let overview = app.overview(&context()).unwrap();
    assert_eq!(overview.status, "not_initialized");
    assert_eq!(overview.revision, None);
    assert_eq!(overview.open_steps[0].code, "not_initialized");
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
    assert_eq!(problem(app.reader(&context())).0, "not_initialized");
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
}

#[test]
fn overview_lists_what_is_missing_in_order() {
    let codes = |snapshot: &Snapshot| -> Vec<_> {
        let overview = stored(snapshot).1.overview(&context()).unwrap();
        assert_eq!(overview.status, "ready");
        overview.open_steps.iter().map(|s| s.code).collect()
    };
    let mut snapshot = Snapshot::default();
    assert_eq!(codes(&snapshot), ["no_school_year"]);
    snapshot
        .input
        .school_years
        .push(crate::model::SchoolYear { start_year: 2026 });
    assert_eq!(codes(&snapshot), ["no_students", "no_period"]);

    let mut snapshot = example();
    assert_eq!(codes(&snapshot), ["not_allocated"]);
    add_students(&mut snapshot, 1);
    assert_eq!(codes(&snapshot), ["wishes_missing", "not_allocated"]);
    edit_run(&mut snapshot, "stale");
    assert_eq!(
        codes(&snapshot),
        ["result_stale", "wishes_missing", "not_allocated"]
    );

    let mut snapshot = example();
    let input = &mut snapshot.input;
    let thursday = |id: &str| id == "new-thu-chess" || id == "new-thu-sport";
    input.offers.retain(|o| !thursday(&o.id));
    input.restrictions.retain(|r| !thursday(&r.offer_id));
    input.wishes.retain(|w| !thursday(&w.offer_id));
    assert_eq!(codes(&snapshot), ["no_offers", "not_allocated"]);
    let overview = stored(&snapshot).1.overview(&context()).unwrap();
    assert!(overview.open_steps[0].message.ends_with(": Donnerstag."));
    let input = &mut snapshot.input;
    input.offers.retain(|o| !o.id.starts_with("new-"));
    input
        .restrictions
        .retain(|r| !r.offer_id.starts_with("new-"));
    input.wishes.retain(|w| !w.offer_id.starts_with("new-"));
    input.days.retain(|d| d.period_id != "current");
    input.participations.retain(|p| p.period_id != "current");
    assert_eq!(
        codes(&snapshot),
        ["no_weekdays", "no_participants", "not_allocated"]
    );
}

#[test]
fn overview_survives_unreadable_settings() {
    let (directory, app) = stored(&example());
    fs::write(directory.path().join("config.json"), "{").unwrap();
    let overview = app.overview(&context()).unwrap();
    assert!(overview.settings.is_none());
    assert_eq!(overview.open_steps[0].code, "settings_unreadable");
    assert_eq!(overview.school_years.len(), 2);
}

#[test]
fn a_damaged_plan_is_named_as_such() {
    let (_directory, app) = stored(&example());
    let path = app.active_path().unwrap();
    let mut file = fs::read(&path).unwrap();
    // The schema stays readable; part of the contents is gone.
    let half = file.len() / 2;
    file[half..].fill(0xA5);
    fs::write(&path, file).unwrap();
    assert_eq!(problem(app.reader(&context())).0, "database_damaged");
    assert_eq!(problem(app.overview(&context())).0, "database_damaged");
    fs::write(&path, "keine Datenbank").unwrap();
    assert_eq!(problem(app.reader(&context())).0, "database_damaged");
}

#[test]
fn figures_name_no_students() {
    let mut snapshot = example();
    // One seat for two students on Tuesday.
    for restriction in &mut snapshot.input.restrictions {
        if let Condition::MaxParticipants { value } = &mut restriction.condition
            && restriction.offer_id.starts_with("new-tue")
        {
            *value = i64::from(restriction.offer_id == "new-tue-chess");
        }
    }
    let (_directory, app) = stored(&snapshot);
    let reader = app.reader(&context()).unwrap();
    let analysis = AnalysisQuery {
        period_id: "current".into(),
        ..Default::default()
    };
    let courses = CourseQuery {
        period_id: "current".into(),
        ..Default::default()
    };
    for text in [
        serde_json::to_string(&app.overview(&context()).unwrap()),
        serde_json::to_string(&reader.analyze(&context(), &analysis).unwrap()),
        serde_json::to_string(&reader.list_courses(&courses).unwrap()),
        serde_json::to_string(
            &reader
                .results(&context(), &results_of("previous", ResultView::Summary))
                .unwrap(),
        ),
    ] {
        let text = text.unwrap();
        for private in ["Beispielkind", "student-", "Koalas", "Eulen"] {
            assert!(!text.contains(private), "{private}: {text}");
        }
    }
}

#[test]
fn students_by_period_or_year() {
    let mut snapshot = example();
    add_students(&mut snapshot, 1);
    snapshot
        .input
        .participations
        .retain(|p| p.student_id != "student-b" || p.period_id != "current");
    snapshot
        .input
        .wishes
        .retain(|w| w.student_id != "student-b" || !w.offer_id.starts_with("new"));
    let reader = reader(&snapshot);
    let find = |query: &StudentQuery| reader.find_students(query).unwrap();
    assert_eq!(ids(&find(&in_current())), ["student-a", "neu-000"]);
    let year = find(&in_year(2026));
    assert_eq!(ids(&year), ["student-a", "student-b", "neu-000"]);
    let periods: Vec<_> = year
        .page
        .items
        .iter()
        .map(|s| s.period_ids.clone().unwrap())
        .collect();
    assert_eq!(
        periods,
        [vec!["current".to_owned()], vec![], vec!["current".into()]]
    );
    assert_eq!(find(&in_year(2025)).page.items[0].grade, 3);
    assert_eq!(find(&in_current()).page.items[0].grade, 4);

    let both = StudentQuery {
        start_year: Some(2026),
        ..in_current()
    };
    for query in [StudentQuery::default(), both] {
        assert_eq!(
            problem(reader.find_students(&query)),
            pair("invalid", "period_id")
        );
    }
    assert_eq!(
        problem(reader.find_students(&in_year(2020))),
        pair("not_found", "start_year")
    );
    let unknown = StudentQuery {
        period_id: Some("x".into()),
        ..Default::default()
    };
    assert_eq!(
        problem(reader.find_students(&unknown)),
        pair("not_found", "period_id")
    );
}

#[test]
fn students_by_name_grade_group_and_status() {
    let mut snapshot = example();
    add_students(&mut snapshot, 2);
    snapshot.input.students[2].last_name = "Ärmel".into();
    snapshot
        .input
        .student_years
        .iter_mut()
        .rfind(|y| y.start_year == 2026)
        .unwrap()
        .status = StudentStatus::Inactive;
    let reader = reader(&snapshot);
    let find = |change: &dyn Fn(&mut StudentQuery)| {
        let mut query = in_current();
        change(&mut query);
        let list = reader.find_students(&query).unwrap();
        ids(&list)
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let named = |name: &str| find(&|q| q.name = Some(name.into()));
    assert_eq!(named("ÄRMEL, kind"), ["neu-000"]);
    assert_eq!(named("beispielkind"), ["student-a", "student-b"]);
    assert_eq!(named("Beispielkind Ärmel"), [""; 0]);
    assert_eq!(named(" "), find(&|_| ()));
    assert_eq!(find(&|q| q.grades = Some(vec![4])), ["student-a"]);
    assert_eq!(
        find(&|q| q.status = Some(StudentStatus::Inactive)),
        ["neu-001"]
    );
    assert_eq!(
        find(&|q| q.home_group = Some(" eulen ".into())),
        ["student-a"]
    );
    assert_eq!(find(&|q| q.home_group = Some(String::new())).len(), 3);
    let query = StudentQuery {
        home_group: Some("Pinguine".into()),
        ..in_current()
    };
    let error = describe(&reader.find_students(&query).unwrap_err());
    assert_eq!(
        (error.code.as_str(), error.field.as_deref()),
        ("not_found", Some("home_group"))
    );
    assert!(
        error.message.ends_with("Vorhanden: Eulen."),
        "{}",
        error.message
    );
}

#[test]
fn students_by_attribute_use_the_effective_value() {
    let mut snapshot = example();
    let permanent = &mut snapshot.input.students;
    permanent[0]
        .attributes
        .insert("basketball_member".into(), json_value!(false));
    permanent[1]
        .attributes
        .insert("chor".into(), json_value!("ja"));
    let reader = reader(&snapshot);
    let find = |name: &str, value: Option<domain::JsonValue>| {
        let attribute = Some(name.into());
        let query = StudentQuery {
            attribute,
            attribute_value: value,
            ..in_current()
        };
        let list = reader.find_students(&query)?;
        Ok(ids(&list)
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>())
    };
    assert_eq!(find("basketball_member", None).unwrap(), ["student-a"]);
    assert_eq!(
        find("basketball_member", Some(json_value!(false))).unwrap(),
        ["student-b"]
    );
    assert_eq!(find("haus", Some(json_value!(2))).unwrap(), ["student-b"]);
    assert_eq!(find("haus", Some(json_value!("2"))).unwrap(), [""; 0]);
    assert_eq!(find("chor", None).unwrap(), [""; 0]);
    assert_eq!(
        find("chor", Some(json_value!("ja"))).unwrap(),
        ["student-b"]
    );
    assert_eq!(problem(find("tanz", None)), pair("not_found", "attribute"));
    let query = StudentQuery {
        attribute_value: Some(json_value!(1)),
        ..in_current()
    };
    assert_eq!(
        problem(reader.find_students(&query)),
        pair("invalid", "attribute")
    );
}

#[test]
fn private_details_only_on_request_and_equal_names_are_marked() {
    let mut snapshot = example();
    add_students(&mut snapshot, 1);
    let input = &mut snapshot.input;
    let name = (
        input.students[0].first_name.to_uppercase(),
        input.students[0].last_name.clone(),
    );
    (input.students[2].first_name, input.students[2].last_name) = name;
    let reader = reader(&snapshot);
    let list = reader.find_students(&in_current()).unwrap();
    for student in &list.page.items {
        assert_eq!(student.same_name_exists, student.student_id != "student-b");
        assert_eq!((&student.gender, &student.home_group), (&None, &None));
        assert!(student.attributes.is_none() && student.year_attributes.is_none());
    }
    // Also if the filter leaves only one of them.
    let query = StudentQuery {
        grades: Some(vec![4]),
        ..in_current()
    };
    let list = reader.find_students(&query).unwrap();
    assert_eq!(ids(&list), ["student-a"]);
    assert!(list.page.items[0].same_name_exists);
    let include = Some(vec![StudentField::HomeGroup, StudentField::Attributes]);
    let query = StudentQuery {
        include,
        grades: Some(vec![4]),
        ..in_current()
    };
    let student = &reader.find_students(&query).unwrap().page.items[0];
    assert_eq!(student.home_group.as_deref(), Some("Eulen"));
    assert_eq!(
        student.year_attributes.as_ref().unwrap()["haus"],
        json_value!(1)
    );
    assert_eq!(student.gender, None);
}

#[test]
fn students_without_wishes_on_a_day_or_at_all() {
    let mut snapshot = example();
    add_students(&mut snapshot, 1);
    snapshot
        .input
        .wishes
        .retain(|w| w.student_id != "student-b" || w.day_id != "new-thu");
    let reader = reader(&snapshot);
    let find = |weekday| {
        let query = StudentQuery {
            without_wishes: Some(true),
            weekday,
            ..in_current()
        };
        let list = reader.find_students(&query)?;
        Ok(ids(&list)
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>())
    };
    assert_eq!(find(None).unwrap(), ["neu-000"]);
    assert_eq!(find(Some(2)).unwrap(), ["neu-000"]);
    assert_eq!(find(Some(4)).unwrap(), ["student-b", "neu-000"]);
    assert_eq!(problem(find(Some(1))), pair("not_found", "weekday"));
    let query = StudentQuery {
        weekday: Some(2),
        ..in_current()
    };
    assert_eq!(
        problem(reader.find_students(&query)),
        pair("invalid", "weekday")
    );
    let query = StudentQuery {
        without_wishes: Some(true),
        ..in_year(2026)
    };
    assert_eq!(
        problem(reader.find_students(&query)),
        pair("invalid", "period_id")
    );
}

#[test]
fn pages_cover_everything_once_and_notice_changes() {
    let mut snapshot = example();
    add_students(&mut snapshot, 103);
    let (_directory, app) = stored(&snapshot);
    let first = app.reader(&context()).unwrap();
    assert_eq!(
        first.find_students(&in_current()).unwrap().page.items.len(),
        PAGE
    );
    let mut found = vec![];
    let mut query = StudentQuery {
        limit: Some(40),
        ..in_current()
    };
    loop {
        // Every question reads the plan anew.
        let list = app
            .reader(&context())
            .unwrap()
            .find_students(&query)
            .unwrap();
        assert_eq!(list.page.total, 105);
        found.extend(ids(&list).into_iter().map(str::to_owned));
        // Another page size may continue as well.
        query.limit = Some(33);
        query.cursor = list.page.next_cursor;
        if query.cursor.is_none() {
            break;
        }
    }
    assert_eq!(found.len(), 105);
    found.sort();
    found.dedup();
    assert_eq!(found.len(), 105);

    let list = first
        .find_students(&StudentQuery {
            limit: Some(2),
            ..in_current()
        })
        .unwrap();
    let cursor = list.page.next_cursor;
    let other = StudentQuery {
        grades: Some(vec![3]),
        cursor: cursor.clone(),
        ..in_current()
    };
    assert_eq!(
        problem(first.find_students(&other)),
        pair("conflict", "cursor")
    );
    let old = app.snapshot(&context()).unwrap();
    let mut input = old.input.clone();
    input.courses[0].name.push('!');
    let review = app.prepare_change(&context(), &old, input).unwrap();
    app.commit(&context(), &review).unwrap();
    let same = StudentQuery {
        cursor,
        ..in_current()
    };
    let second = app.reader(&context()).unwrap();
    assert_eq!(
        problem(second.find_students(&same)),
        pair("conflict", "cursor")
    );
    for wrong in ["", "x", "5", "-abc", "-1-abc"] {
        let query = StudentQuery {
            cursor: Some(wrong.into()),
            ..in_current()
        };
        let (code, field) = problem(first.find_students(&query));
        assert!(
            ["invalid", "conflict"].contains(&code.as_str()) && field == "cursor",
            "{wrong}"
        );
    }
    for limit in [0, MAX_PAGE + 1] {
        let query = StudentQuery {
            limit: Some(limit),
            ..in_current()
        };
        assert_eq!(
            problem(first.find_students(&query)),
            pair("invalid", "limit")
        );
    }
}

#[test]
fn pages_end_early_when_entries_are_large() {
    let mut snapshot = example();
    add_students(&mut snapshot, 60);
    for student in &mut snapshot.input.students[2..] {
        student.last_name = "Ä".repeat(1_000);
    }
    // Too large for a page of its own, but it must not block the others.
    snapshot.input.students[30].last_name = "Z".repeat(PAGE_BYTES);
    let reader = reader(&snapshot);
    let mut found = 0;
    let mut query = StudentQuery {
        limit: Some(MAX_PAGE),
        ..in_current()
    };
    loop {
        let list = reader.find_students(&query).unwrap();
        let count = list.page.items.len();
        let size = serde_json::to_string(&list.page.items).unwrap().len();
        assert!(
            count == 1 || count > 1 && size < PAGE_BYTES + 1_000,
            "{count} {size}"
        );
        found += count;
        query.cursor = list.page.next_cursor;
        if query.cursor.is_none() {
            break;
        }
    }
    assert_eq!(found, 62);
}

#[test]
fn courses_show_seats_demand_and_unused_courses() {
    let mut snapshot = example();
    add_students(&mut snapshot, 1);
    let input = &mut snapshot.input;
    input.courses.push(domain::Course {
        id: "art".into(),
        name: "Atelier".into(),
        ..Default::default()
    });
    let unlimited = |r: &crate::model::Restriction| {
        r.offer_id == "new-thu-chess" && matches!(r.condition, Condition::MaxParticipants { .. })
    };
    input.restrictions.retain(|r| !unlimited(r));
    let reader = reader(&snapshot);
    let query = CourseQuery {
        period_id: "current".into(),
        ..Default::default()
    };
    let courses = reader.list_courses(&query).unwrap();
    let days = [(2, Some(4)), (4, None)].map(|(weekday, seats)| DayDemand {
        weekday,
        participants: 3,
        participants_without_wishes: 1,
        offers: 2,
        seats,
    });
    assert_eq!(courses.days, days);
    let names = |list: &CourseOverview| -> Vec<_> {
        list.page.items.iter().map(|c| c.name.clone()).collect()
    };
    assert_eq!(names(&courses), ["Basketball", "Schach"]);
    let chess = &courses.page.items[1];
    assert_eq!(chess.aliases, ["chess-copy"]);
    assert_eq!(chess.offers[0].wishes_by_priority, [1, 1]);
    assert_eq!(chess.offers[1].conditions.max_participants, None);
    let sport = &courses.page.items[0].offers[0].conditions;
    assert_eq!(sport.attributes["haus"], json_value!(1));

    let all = CourseQuery {
        include_not_offered: Some(true),
        ..query.clone()
    };
    assert_eq!(
        names(&reader.list_courses(&all).unwrap()),
        ["Atelier", "Basketball", "Schach"]
    );
    let one = CourseQuery {
        course_id: Some("art".into()),
        ..query.clone()
    };
    assert!(
        reader.list_courses(&one).unwrap().page.items[0]
            .offers
            .is_empty()
    );
    let day = CourseQuery {
        weekday: Some(4),
        ..query.clone()
    };
    let day = reader.list_courses(&day).unwrap();
    assert_eq!((day.days.len(), day.page.items[0].offers.len()), (1, 1));
    let query = CourseQuery {
        course_id: Some("x".into()),
        ..query
    };
    assert_eq!(
        problem(reader.list_courses(&query)),
        pair("not_found", "course_id")
    );
}

#[test]
fn wishes_by_student_day_and_offer() {
    let mut snapshot = example();
    add_students(&mut snapshot, 1);
    let reader = reader(&snapshot);
    let find = |student: Option<&str>, weekday, offer: Option<&str>| {
        let query = WishQuery {
            period_id: "current".into(),
            student_id: student.map(Into::into),
            weekday,
            offer_id: offer.map(Into::into),
            ..Default::default()
        };
        let lists = reader.wishes(&query)?;
        let rows = lists.page.items.iter().map(|l| {
            let wishes = l.wishes.iter().map(|w| (w.priority, w.offer_id.clone()));
            (
                l.student.student_id.clone(),
                l.weekday,
                wishes.collect::<Vec<_>>(),
            )
        });
        Ok(rows.collect::<Vec<_>>())
    };
    assert_eq!(find(None, None, None).unwrap().len(), 4);
    let own = find(Some("student-a"), Some(2), None).unwrap();
    let wishes = vec![(1, "new-tue-sport".to_owned()), (2, "new-tue-chess".into())];
    assert_eq!(own, [("student-a".to_owned(), 2, wishes)]);
    let offer = find(None, None, Some("new-tue-chess")).unwrap();
    assert_eq!(
        offer.iter().map(|(_, _, w)| w[0].0).collect::<Vec<_>>(),
        [2, 1]
    );
    assert!(find(Some("neu-000"), None, None).unwrap().is_empty());
    assert_eq!(
        problem(find(Some("x"), None, None)),
        pair("not_found", "student_id")
    );
    assert_eq!(
        problem(find(None, None, Some("old-tue-chess"))),
        pair("not_found", "offer_id")
    );
    assert_eq!(
        problem(find(None, Some(3), None)),
        pair("not_found", "weekday")
    );
}

#[test]
fn options_put_permitted_offers_first_and_explain_the_others() {
    let mut snapshot = example();
    add_students(&mut snapshot, 1);
    snapshot.input.participations.pop();
    let reader = reader(&snapshot);
    let query = |student: &str| WishOptionQuery {
        student_id: student.into(),
        period_id: "current".into(),
        weekday: Some(2),
        ..Default::default()
    };
    let options = reader.wish_options(&query("student-b")).unwrap();
    let [day] = options.page.items.as_slice() else {
        panic!("Ein Tag erwartet");
    };
    assert_eq!(day.wishes[0].course_name, "Schach");
    let offers: Vec<_> = day
        .offers
        .iter()
        .map(|o| (o.course_name.as_str(), o.eligible))
        .collect();
    assert_eq!(offers, [("Schach", true), ("Basketball", false)]);
    assert!(day.offers[0].reason.is_empty() && !day.offers[1].reason.is_empty());
    for stranger in ["neu-000", "x"] {
        let result = reader.wish_options(&query(stranger));
        assert_eq!(problem(result), pair("not_found", "student_id"));
    }
}

#[test]
fn a_bottleneck_is_an_answer_and_names_students_only_on_request() {
    let mut snapshot = example();
    add_students(&mut snapshot, 3);
    let reader = reader(&snapshot);
    let analyze = |query: AnalysisQuery| reader.analyze(&context(), &query);
    let query = AnalysisQuery {
        period_id: "current".into(),
        ..Default::default()
    };
    let analysis = analyze(query.clone()).unwrap();
    assert!(!analysis.feasible && analysis.bottleneck_students.is_none());
    let bottleneck = &analysis.bottlenecks[0];
    assert_eq!((bottleneck.weekday, bottleneck.missing_seats), (2, 2));
    assert_eq!(
        (bottleneck.affected_students, bottleneck.available_seats),
        (4, 2)
    );
    assert_eq!(bottleneck.affected_by_grade, BTreeMap::from([(3, 4)]));
    let [offer] = bottleneck.offers.as_slice() else {
        panic!("Ein Angebot erwartet");
    };
    assert_eq!(
        (offer.course_name.as_str(), offer.max_participants),
        ("Schach", Some(2))
    );

    let named = AnalysisQuery {
        students_on_weekday: Some(2),
        limit: Some(3),
        ..query.clone()
    };
    let page = analyze(named.clone()).unwrap().bottleneck_students.unwrap();
    assert_eq!((page.total, page.items.len()), (4, 3));
    let next = AnalysisQuery {
        cursor: page.next_cursor,
        ..named
    };
    assert_eq!(
        analyze(next)
            .unwrap()
            .bottleneck_students
            .unwrap()
            .items
            .len(),
        1
    );
    let limited = AnalysisQuery {
        limit: Some(3),
        ..query.clone()
    };
    assert_eq!(
        problem(analyze(limited)),
        pair("invalid", "students_on_weekday")
    );
    let previous = AnalysisQuery {
        period_id: "previous".into(),
        students_on_weekday: Some(2),
        ..Default::default()
    };
    let analysis = analyze(previous).unwrap();
    assert!(analysis.feasible && analysis.bottlenecks.is_empty());
    assert_eq!(analysis.bottleneck_students.unwrap().total, 0);

    let ctx = context();
    ctx.cancel();
    assert_eq!(problem(reader.analyze(&ctx, &query)).0, "canceled");
}

#[test]
fn results_in_every_view() {
    let reader = reader(&example());
    let ask = |query: ResultQuery| reader.results(&context(), &query);
    let summary = ask(results_of("previous", ResultView::Summary)).unwrap();
    assert!(summary.complete && summary.warning.is_none());
    assert_eq!(
        (summary.result_state.as_str(), summary.status.as_str()),
        ("valid", "feasible")
    );
    let ResultContent::Summary(content) = summary.content else {
        panic!("Kennzahlen erwartet");
    };
    let statistics = content.statistics.unwrap();
    assert_eq!(
        statistics.fulfilled_by_priority,
        BTreeMap::from([(1, 2), (2, 2)])
    );
    assert_eq!(statistics.students_without_wishes, Some(0));
    assert_eq!(statistics.total_score, Score::new("3").unwrap());
    assert!(
        content
            .offers
            .items
            .iter()
            .all(|o| (o.allocated, o.max_participants) == (1, Some(1)))
    );

    let members = |query: ResultQuery| match ask(query).unwrap().content {
        ResultContent::CourseLists(page) => page,
        _ => panic!("Kurslisten erwartet"),
    };
    let lists = results_of("previous", ResultView::CourseLists);
    let all = members(lists.clone());
    assert_eq!((all.total, all.items.len()), (4, 4));
    assert!(
        all.items
            .iter()
            .all(|c| c.students.len() == 1 && c.students[0].home_group.is_none())
    );
    let own = ResultQuery {
        student_id: Some("student-a".into()),
        ..lists.clone()
    };
    assert_eq!(members(own.clone()).total, 2);
    let day = members(ResultQuery {
        weekday: Some(4),
        include_home_group: Some(true),
        ..own
    });
    assert_eq!(
        day.items[0].students[0].home_group.as_deref(),
        Some("Koalas")
    );
    let group = |name: &str| ResultQuery {
        home_group: Some(name.into()),
        ..lists.clone()
    };
    assert_eq!(members(group("koalas")).total, 4);
    assert_eq!(
        problem(ask(group("Eulen"))),
        pair("not_found", "home_group")
    );

    let students = results_of("previous", ResultView::StudentLists);
    let one = ResultQuery {
        weekday: Some(4),
        student_id: Some("student-b".into()),
        ..students.clone()
    };
    let ResultContent::StudentLists(page) = ask(one).unwrap().content else {
        panic!("Schülerlisten erwartet");
    };
    let [student] = page.items.as_slice() else {
        panic!("Ein Schüler erwartet");
    };
    assert_eq!(student.period_score, Some(Score::new("3/4").unwrap()));
    assert_eq!(
        (student.fulfilled_wishes, student.allocations.len()),
        (2, 1)
    );
    let unlucky = ResultQuery {
        only_without_fulfilled_wish: Some(true),
        ..students
    };
    let ResultContent::StudentLists(page) = ask(unlucky).unwrap().content else {
        panic!("Schülerlisten erwartet");
    };
    assert_eq!(page.total, 0);

    let ResultContent::RunDetails(run) = ask(results_of("previous", ResultView::RunDetails))
        .unwrap()
        .content
    else {
        panic!("Laufnachweis erwartet");
    };
    assert_eq!((run.max_wishes, run.history.total), (2, 2));
}

#[test]
fn unsuitable_filters_and_missing_results_are_refused() {
    let reader = reader(&example());
    let ask = |query: ResultQuery| problem(reader.results(&context(), &query));
    let summary = results_of("previous", ResultView::Summary);
    assert_eq!(
        ask(ResultQuery {
            home_group: Some("Koalas".into()),
            ..summary.clone()
        }),
        pair("invalid", "home_group")
    );
    assert_eq!(
        ask(ResultQuery {
            weekday: Some(2),
            ..summary
        }),
        pair("invalid", "weekday")
    );
    let students = results_of("previous", ResultView::StudentLists);
    let offer_id = Some("old-tue-chess".into());
    assert_eq!(
        ask(ResultQuery {
            offer_id,
            ..students.clone()
        }),
        pair("invalid", "offer_id")
    );
    let student_id = Some("x".into());
    assert_eq!(
        ask(ResultQuery {
            student_id,
            ..students
        }),
        pair("not_found", "student_id")
    );
    assert_eq!(
        ask(results_of("current", ResultView::Summary)).0,
        "not_found"
    );
    assert_eq!(
        ask(results_of("x", ResultView::Summary)),
        pair("not_found", "period_id")
    );
}

#[test]
fn a_page_may_end_within_a_course() {
    let mut snapshot = example();
    add_students(&mut snapshot, 0);
    let reader = reader(&snapshot);
    let mut query = ResultQuery {
        limit: Some(1),
        ..results_of("previous", ResultView::CourseLists)
    };
    let mut seen = vec![];
    loop {
        let ResultContent::CourseLists(page) = reader.results(&context(), &query).unwrap().content
        else {
            panic!("Kurslisten erwartet");
        };
        assert_eq!((page.total, page.items.len()), (4, 1));
        seen.push(page.items[0].offer.offer_id.clone());
        query.cursor = page.next_cursor;
        if query.cursor.is_none() {
            break;
        }
    }
    assert_eq!(
        seen,
        [
            "old-tue-chess",
            "old-tue-sport",
            "old-thu-chess",
            "old-thu-sport"
        ]
    );
}

#[test]
fn stale_and_incomplete_results_carry_a_warning() {
    let mut snapshot = example();
    edit_run(&mut snapshot, "stale");
    let first = snapshot.clone();
    snapshot.allocations.pop();
    snapshot.period_results.clear();
    for (snapshot, complete) in [(first, true), (snapshot, false)] {
        let reader = reader(&snapshot);
        let summary = results_of("previous", ResultView::Summary);
        let results = reader.results(&context(), &summary).unwrap();
        assert_eq!(
            (results.result_state.as_str(), results.status.as_str()),
            ("stale", "unknown")
        );
        assert!(results.warning.is_some());
        assert_eq!(results.complete, complete);
        let ResultContent::Summary(content) = results.content else {
            panic!("Kennzahlen erwartet");
        };
        assert_eq!(content.statistics.is_some(), complete);
        // The limits can have changed since the allocation.
        for offer in &content.offers.items {
            assert_eq!(
                (offer.max_participants, offer.current_max_participants),
                (None, Some(1))
            );
        }
        if let Some(statistics) = content.statistics {
            assert_eq!(statistics.students_without_wishes, None);
        }
        let details = results_of("previous", ResultView::RunDetails);
        let ResultContent::RunDetails(run) = reader.results(&context(), &details).unwrap().content
        else {
            panic!("Laufnachweis erwartet");
        };
        assert!(run.history.items.is_empty() && run.proven_stages.is_empty());
    }
}

/// Every page with its size in bytes; `ask` answers for a cursor.
fn all_pages<T: Serialize>(mut ask: impl FnMut(Option<String>) -> Page<T>) -> Vec<Page<T>> {
    let mut pages = vec![ask(None)];
    while let Some(cursor) = pages.last().unwrap().next_cursor.clone() {
        pages.push(ask(Some(cursor)));
    }
    for page in &pages {
        let size = serde_json::to_string(&page.items).unwrap().len();
        assert!(size < PAGE_BYTES + 2_000, "{size}");
    }
    pages
}

/// Offers of "previous" on Tuesday without students and with long descriptions.
fn add_offers(snapshot: &mut Snapshot, count: usize) {
    let input = &mut snapshot.input;
    let offer = input.offers.iter().find(|o| o.id == "old-tue-chess");
    let offer = offer.unwrap().clone();
    for number in 0..count {
        input.offers.push(Offer {
            id: format!("extra-{number:03}"),
            variant: format!("{number:03} {}", "Ä".repeat(500)),
            ..offer.clone()
        });
    }
}

#[test]
fn many_offers_come_in_pages_without_gaps() {
    let mut snapshot = example();
    add_offers(&mut snapshot, 100);
    let reader = reader(&snapshot);
    let limit = Some(MAX_PAGE);

    let pages = all_pages(|cursor| {
        let query = WishOptionQuery {
            student_id: "student-a".into(),
            period_id: "previous".into(),
            limit,
            cursor,
            ..Default::default()
        };
        reader.wish_options(&query).unwrap().page
    });
    assert!(pages.len() > 1);
    let mut found = vec![];
    for page in &pages {
        assert_eq!(page.total, 104);
        for day in &page.items {
            assert!(!day.wishes.is_empty(), "{}", day.weekday);
            found.extend(day.offers.iter().map(|o| o.offer_id.clone()));
        }
    }
    let days: Vec<_> = pages.last().unwrap().items.iter().collect();
    assert_eq!(days.last().unwrap().weekday, 4);
    assert_eq!(found.len(), 104);
    found.sort();
    found.dedup();
    assert_eq!(found.len(), 104);

    let results = |view| {
        all_pages(|cursor| {
            let query = ResultQuery {
                limit,
                cursor,
                ..results_of("previous", view)
            };
            match reader.results(&context(), &query).unwrap().content {
                ResultContent::Summary(summary) => {
                    assert!(summary.statistics.is_some());
                    let Page {
                        total,
                        next_cursor,
                        items,
                    } = summary.offers;
                    Page {
                        total,
                        next_cursor,
                        items: items.into_iter().map(|o| (o, 0)).collect(),
                    }
                }
                ResultContent::CourseLists(page) => Page {
                    total: page.total,
                    next_cursor: page.next_cursor,
                    items: (page.items.into_iter())
                        .map(|c| (c.offer, c.students.len()))
                        .collect(),
                },
                _ => panic!("Angebote erwartet"),
            }
        })
    };
    for (view, students) in [(ResultView::Summary, 0), (ResultView::CourseLists, 4)] {
        let pages = results(view);
        assert!(pages.len() > 1, "{view:?}");
        let rows: Vec<_> = pages.iter().flat_map(|page| &page.items).collect();
        assert_eq!((pages[0].total, rows.len()), (104, 104));
        assert_eq!(rows.iter().map(|(_, count)| count).sum::<usize>(), students);
    }
}

#[test]
fn a_day_without_offers_stays_visible() {
    let mut snapshot = example();
    let input = &mut snapshot.input;
    let thursday = |id: &str| id.starts_with("new-thu-");
    input.offers.retain(|o| !thursday(&o.id));
    input.restrictions.retain(|r| !thursday(&r.offer_id));
    input.wishes.retain(|w| !thursday(&w.offer_id));
    let query = WishOptionQuery {
        student_id: "student-a".into(),
        period_id: "current".into(),
        ..Default::default()
    };
    let page = reader(&snapshot).wish_options(&query).unwrap().page;
    let days = page.items.iter().map(|d| (d.weekday, d.offers.len()));
    assert_eq!(days.collect::<Vec<_>>(), [(2, 2), (4, 0)]);
    assert_eq!(page.total, 3);
}

#[test]
fn groups_that_differ_only_by_case_are_told_apart() {
    let mut snapshot = example();
    add_students(&mut snapshot, 1);
    for (year, group) in (snapshot.input.student_years.iter_mut())
        .filter(|y| y.start_year == 2025)
        .zip(["Koalas", "KOALAS", ""])
    {
        year.home_group = group.into();
    }
    let reader = reader(&snapshot);
    let find = |group: &str| {
        let query = StudentQuery {
            home_group: Some(group.into()),
            ..in_year(2025)
        };
        let list = reader.find_students(&query)?;
        let first = list.page.items.iter().map(|s| s.student_id.clone());
        let query = ResultQuery {
            home_group: Some(group.into()),
            ..results_of("previous", ResultView::StudentLists)
        };
        let ResultContent::StudentLists(page) = reader.results(&context(), &query)?.content else {
            panic!("Schülerlisten erwartet");
        };
        let second = page.items.iter().map(|s| s.student.student_id.clone());
        Ok((first.collect::<Vec<_>>(), second.collect::<Vec<_>>()))
    };
    let only = |id: &str| (vec![id.to_owned()], vec![id.to_owned()]);
    assert_eq!(find(" Koalas ").unwrap(), only("student-a"));
    assert_eq!(find("KOALAS").unwrap(), only("student-b"));
    assert_eq!(find("").unwrap(), (vec!["neu-000".into()], vec![]));
    let error = describe(&find("koalas").unwrap_err());
    assert_eq!(
        (error.code.as_str(), error.field),
        ("invalid", Some("home_group".into()))
    );
    assert!(
        error.message.ends_with("angeben: KOALAS, Koalas."),
        "{}",
        error.message
    );
}

#[test]
fn an_explicit_null_is_no_attribute_value() {
    let reader = reader(&example());
    let find = |json: &str| reader.find_students(&serde_json::from_str(json).unwrap());
    assert_eq!(
        problem(find(
            r#"{"period_id": "current", "attribute": "haus", "attribute_value": null}"#
        )),
        pair("invalid", "attribute_value")
    );
    for value in ["null", "[1]", r#"{"x": 1}"#] {
        let query = format!(
            r#"{{"period_id": "current", "attribute": "tanz", "attribute_value": {value}}}"#
        );
        assert_eq!(problem(find(&query)), pair("invalid", "attribute_value"));
    }
    let sparse = r#"{"period_id": "current", "attribute": null, "attribute_value": null}"#;
    assert_eq!(find(sparse).unwrap().page.total, 2);
}

/// Reading leaves the files alone, also if another program is about to write.
#[test]
fn reading_changes_nothing_and_does_not_wait_for_a_prepared_change() {
    let (directory, app) = stored(&example());
    let path = app.active_path().unwrap();
    // Left behind by a crash while restoring a backup.
    let name = path.file_name().unwrap().to_str().unwrap();
    let staging = directory.path().join(format!(".{name}.neu-rest"));
    fs::create_dir(&staging).unwrap();
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    let state = || {
        let entries = fs::read_dir(directory.path()).unwrap();
        let mut entries: Vec<_> = entries
            .map(|entry| {
                let entry = entry.unwrap();
                let data = entry.metadata().unwrap();
                let content = fs::read(entry.path()).unwrap_or_default();
                (
                    entry.file_name(),
                    data.permissions(),
                    data.modified().unwrap(),
                    content,
                )
            })
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        entries
    };

    let writer = rusqlite::Connection::open(&path).unwrap();
    #[cfg(windows)]
    writer.execute_batch("PRAGMA journal_mode=PERSIST").unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    fs::set_permissions(&path, permissions.clone()).unwrap();
    let before = state();
    let started = std::time::Instant::now();
    assert_eq!(app.overview(&context()).unwrap().status, "ready");
    app.reader(&context()).unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(4));
    assert!(state() == before);
    writer.execute_batch("ROLLBACK").unwrap();
    drop(writer);

    #[cfg(unix)]
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o600);
    #[cfg(windows)]
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(&path, permissions).unwrap();
}

#[test]
fn a_reason_does_not_tell_the_stored_gender() {
    let mut snapshot = example();
    let input = &mut snapshot.input;
    input.students[0].gender = "male".into();
    input.restrictions.push(crate::model::Restriction {
        offer_id: "new-tue-chess".into(),
        condition: Condition::Genders {
            value: vec!["female".into()],
        },
    });
    input.wishes.retain(|w| w.offer_id != "new-tue-chess");
    let query = WishOptionQuery {
        student_id: "student-a".into(),
        period_id: "current".into(),
        ..Default::default()
    };
    let options = reader(&snapshot).wish_options(&query).unwrap();
    let text = serde_json::to_string(&options).unwrap();
    assert!(text.contains("Geschlecht nicht zugelassen"), "{text}");
    assert!(!text.contains("\\\"male"), "{text}");
}

#[test]
fn many_offers_of_a_bottleneck_come_in_pages() {
    let mut snapshot = example();
    add_offers(&mut snapshot, 100);
    // Nobody finds a seat on Tuesday: every offer is full before it starts.
    let input = &mut snapshot.input;
    let tuesday: Vec<_> = (input.offers.iter())
        .filter(|o| o.day_id == "old-tue")
        .map(|o| o.id.clone())
        .collect();
    input.restrictions.retain(|r| {
        !tuesday.contains(&r.offer_id) || !matches!(r.condition, Condition::MaxParticipants { .. })
    });
    for offer_id in &tuesday {
        input.restrictions.push(crate::model::Restriction {
            offer_id: offer_id.clone(),
            condition: Condition::MaxParticipants { value: 0 },
        });
    }
    edit_run(&mut snapshot, "stale");
    let reader = reader(&snapshot);
    let query = AnalysisQuery {
        period_id: "previous".into(),
        ..Default::default()
    };
    let analysis = reader.analyze(&context(), &query).unwrap();
    let [bottleneck] = analysis.bottlenecks.as_slice() else {
        panic!("Ein Engpass erwartet");
    };
    assert!(bottleneck.offers_total > 100 && bottleneck.offers.len() == 10);
    assert!(analysis.bottleneck_offers.is_none());
    let pages = all_pages(|cursor| {
        let query = AnalysisQuery {
            offers_on_weekday: Some(2),
            limit: Some(MAX_PAGE),
            cursor,
            ..query.clone()
        };
        let analysis = reader.analyze(&context(), &query).unwrap();
        // The summary must not push the page itself out of view.
        assert!(analysis.bottlenecks[0].offers.is_empty());
        assert_eq!(
            analysis.bottlenecks[0].offers_total,
            bottleneck.offers_total
        );
        analysis.bottleneck_offers.unwrap()
    });
    assert!(pages.len() > 1);
    let found: BTreeSet<_> = (pages.iter().flat_map(|p| &p.items))
        .map(|o| &o.offer_id)
        .collect();
    assert_eq!(found.len(), bottleneck.offers_total);
    // Very long names shorten the summary as well.
    for offer in &mut snapshot.input.offers {
        if offer.id.starts_with("extra-") {
            offer.variant.push_str(&"Ä".repeat(3_000));
        }
    }
    let long = self::reader(&snapshot).analyze(&context(), &query).unwrap();
    let shown = &long.bottlenecks[0];
    assert!(shown.offers.len() < 10 && shown.offers_total == bottleneck.offers_total);
    assert!(serde_json::to_string(&long).unwrap().len() < PAGE_BYTES);
    let both = AnalysisQuery {
        students_on_weekday: Some(2),
        offers_on_weekday: Some(2),
        ..query
    };
    assert_eq!(
        problem(reader.analyze(&context(), &both)),
        pair("invalid", "offers_on_weekday")
    );
}

/// The change may also have removed what the query asks for.
#[test]
fn a_cursor_reports_a_change_before_anything_else() {
    let snapshot = example();
    let query = StudentQuery {
        limit: Some(1),
        ..in_current()
    };
    let cursor = reader(&snapshot).find_students(&query).unwrap();
    let cursor = cursor.page.next_cursor;
    assert!(cursor.is_some());
    let empty = reader(&Snapshot::default());
    let period_id = "current".to_owned();
    let answers = [
        problem(empty.find_students(&StudentQuery {
            cursor: cursor.clone(),
            ..query
        })),
        problem(empty.list_courses(&CourseQuery {
            period_id: period_id.clone(),
            cursor: cursor.clone(),
            ..Default::default()
        })),
        problem(empty.wishes(&WishQuery {
            period_id: period_id.clone(),
            cursor: cursor.clone(),
            ..Default::default()
        })),
        problem(empty.wish_options(&WishOptionQuery {
            period_id: period_id.clone(),
            cursor: cursor.clone(),
            ..Default::default()
        })),
        problem(empty.results(
            &context(),
            &ResultQuery {
                cursor: cursor.clone(),
                ..results_of("current", ResultView::StudentLists)
            },
        )),
        problem(empty.analyze(
            &context(),
            &AnalysisQuery {
                period_id,
                students_on_weekday: Some(2),
                cursor,
                ..Default::default()
            },
        )),
    ];
    assert_eq!(answers, [(); 6].map(|()| pair("conflict", "cursor")));
}

/// Each name exists, only not together.
#[test]
fn filters_without_a_common_match_find_nobody() {
    let mut snapshot = example();
    let years = &mut snapshot.input.student_years;
    for year in years.iter_mut().filter(|y| y.start_year == 2026) {
        let first = year.student_id == "student-a";
        year.home_group = if first { "Eulen" } else { "Falken" }.into();
        if !first {
            year.attributes.insert("chor".into(), json_value!(true));
        }
    }
    let reader = reader(&snapshot);
    let find = |group: &str| {
        let query = StudentQuery {
            home_group: Some(group.into()),
            attribute: Some("chor".into()),
            ..in_current()
        };
        reader.find_students(&query).unwrap().page.total
    };
    assert_eq!((find("Eulen"), find("Falken")), (0, 1));
}

/// Its companion files would not be protected there.
#[cfg(windows)]
#[test]
fn a_database_in_wal_mode_is_refused_until_the_program_has_opened_it() {
    let (directory, app) = stored(&example());
    let path = app.active_path().unwrap();
    let writer = rusqlite::Connection::open(&path).unwrap();
    writer.pragma_update(None, "journal_mode", "WAL").unwrap();
    drop(writer);
    let count = || fs::read_dir(directory.path()).unwrap().count();
    let before = count();
    assert_eq!(problem(app.reader(&context())).0, "database_wal_mode");
    assert_eq!(problem(app.overview(&context())).0, "database_wal_mode");
    // SQLite ignores what writing would require.
    let mut file = fs::read(&path).unwrap();
    assert_eq!(file[18..20], [2, 2]);
    file[18] = 1;
    fs::write(&path, &file).unwrap();
    assert_eq!(problem(app.reader(&context())).0, "database_wal_mode");
    assert_eq!(count(), before);
    file[18] = 2;
    fs::write(&path, &file).unwrap();
    app.snapshot(&context()).unwrap();
    app.reader(&context()).unwrap();
}

/// Mittagsband keeps this mode but never sets it. SQLite needs its companion files even to read.
#[cfg(unix)]
#[test]
fn a_database_in_wal_mode_is_readable_and_stays_private() {
    use std::os::unix::fs::PermissionsExt;
    let (directory, app) = stored(&example());
    let path = app.active_path().unwrap();
    let writer = rusqlite::Connection::open(&path).unwrap();
    writer.pragma_update(None, "journal_mode", "WAL").unwrap();
    drop(writer);
    assert!(store::uses_wal(&path).unwrap());
    let mut mixed = fs::read(&path).unwrap();
    mixed[18] = 1;
    let copy = directory.path().join("kopie");
    fs::write(&copy, mixed).unwrap();
    assert!(store::uses_wal(&copy).unwrap());
    fs::remove_file(copy).unwrap();
    let before = fs::read(&path).unwrap();
    app.reader(&context()).unwrap();
    assert!(fs::read(&path).unwrap() == before);
    for entry in fs::read_dir(directory.path()).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name().to_str().unwrap().contains(".sqlite-") {
            let mode = entry.metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "{:?}", entry.file_name());
        }
    }
}
