use super::*;
use app::SolverState;
use mittagsband_core::{context::Context, model::StudentStatus};
use planning::Takeover;
use std::time::Instant;

fn app(students: usize, pause: Duration) -> (tempfile::TempDir, Shared) {
    let directory = tempfile::tempdir().unwrap();
    let app = App::examples(directory.path(), students, None, pause).unwrap();
    (directory, Arc::new(app))
}
fn mia(period: &str) -> StudentInput {
    StudentInput {
        id: None,
        first: " Mia ".into(),
        last: "Sommer".into(),
        gender: "female".into(),
        grade: 4,
        group: " Eulen ".into(),
        status: StudentStatus::Active,
        marks: Some(vec!["Schülerrat".into()]),
        period: period.into(),
        participates: true,
    }
}
fn saved(reply: Reply) -> view::View {
    match reply {
        Reply::Saved(view) => *view,
        Reply::Confirm(n) => panic!("unerwartete Rückfrage: {n:?}"),
    }
}
fn code(error: anyhow::Error) -> String {
    application::describe(&error).code
}
fn period<'a>(view: &'a view::View, id: &str) -> &'a view::Period {
    view.periods.iter().find(|p| p.id == id).unwrap()
}

/// Bestand mit einem Kurs, zwei Varianten und einem Attribut, das kein Ja/Nein-Wert ist.
const OWN: &str = r#"{"schema_version":1,"school_years":[{"start_year":2026}],
"students":[{"id":"s\"1","first_name":"Mira","last_name":"Beispiel","gender":"female","attributes":{"haus":1}}],
"student_years":[{"start_year":2026,"student_id":"s\"1","grade":3,"status":"active","attributes":{}}],
"periods":[{"id":"p1","start_year":2026,"name":"Herbst","start":"2026-09-01","end":"2026-12-31","max_wishes":1,"scores":["1"]}],
"participations":[{"period_id":"p1","student_id":"s\"1"}],
"courses":[{"id":"c1","name":"Chor","leader":""}],"days":[{"id":"d1","period_id":"p1","weekday":2}],
"offers":[{"id":"o1","day_id":"d1","course_id":"c1","variant":"A"},{"id":"o2","day_id":"d1","course_id":"c1","variant":"B"}],
"restrictions":[{"offer_id":"o1","condition":{"attribute":{"attribute":"haus","value":1}}},
{"offer_id":"o2","condition":{"attribute":{"attribute":"Chor","value":false}}}],"wishes":[]}"#;

fn import_own(directory: &std::path::Path) {
    import_data(directory, OWN);
}
fn import_data(directory: &std::path::Path, data: &str) {
    let service = mittagsband_core::application::Service::new(directory, None);
    let ctx = Context::background();
    let (snapshot, input) = (
        service.snapshot(&ctx).unwrap(),
        serde_json::from_str(data).unwrap(),
    );
    let review = service.prepare_change(&ctx, &snapshot, input).unwrap();
    service.commit(&ctx, &review).unwrap();
}

#[test]
fn first_start_creates_nothing_until_confirmed_and_keeps_data_afterwards() {
    let directory = tempfile::tempdir().unwrap();
    let own = directory.path().join("neu");
    let app = App::own(&own, None);
    let start = app.start();
    assert!(start.view.is_none() && start.error.is_none() && !start.examples);
    assert_eq!(
        start.file,
        own.join("mittagsband.sqlite").display().to_string()
    );
    assert_eq!(code(app.reload().unwrap_err()), "not_initialized");
    assert!(!own.exists());

    assert!(app.create().unwrap().periods.is_empty());
    import_own(&own);
    let student = StudentInput {
        marks: Some(vec![]),
        ..mia("p1")
    };
    assert_eq!(app.reload().unwrap().periods.len(), 1);
    saved(app.save_student(student, false).unwrap());
    // Erneutes Anlegen und ein neuer Programmstart ersetzen nichts.
    assert_eq!(app.create().unwrap().students.len(), 2);
    let view = App::own(&own, None).start().view.unwrap();
    assert_eq!(view.students.len(), 2);
}

#[test]
fn unreadable_plan_is_reported_and_left_unchanged() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("mittagsband.sqlite");
    std::fs::write(&file, "keine Datenbank").unwrap();
    let app = App::own(directory.path(), None);
    let start = app.start();
    assert!(start.view.is_none() && start.error.is_some());
    assert!(app.create().is_err());
    assert_eq!(std::fs::read(&file).unwrap(), b"keine Datenbank");
}

#[test]
fn own_plan_never_uses_the_test_solver() {
    let directory = tempfile::tempdir().unwrap();
    let app = App::own(directory.path(), None);
    app.create().unwrap();
    import_own(directory.path());
    let start = app.start();
    assert_eq!(start.solver.state, SolverState::Missing);
    assert_eq!(code(app.allocate("p1").unwrap_err()), "solver_missing");
    assert!(app.reload().unwrap().periods[0].result.is_none());

    let absent = App::own(directory.path(), Some(directory.path().join("fehlt")));
    let state = absent.solver_state();
    assert_eq!(state.state, SolverState::Missing);
    assert!(state.offer.is_none());
}

#[test]
fn solver_download_needs_consent_and_can_be_cancelled() {
    let directory = tempfile::tempdir().unwrap();
    let mut app = App::own(directory.path(), None);
    app.create().unwrap();
    let offer = app.solver_state().offer.unwrap();
    assert!(offer.directory.contains(offer.version));
    for (url, own) in [
        ("tauri://localhost", !cfg!(windows)),
        ("tauri://localhost/index.html", !cfg!(windows)),
        ("http://tauri.localhost/index.html", cfg!(windows)),
        ("tauri://example/", false),
        ("tauri://localhost:81/", false),
        ("https://tauri.localhost/", false),
        ("http://tauri.localhost:81/", false),
        (offer.page, false),
        ("https://tauri.localhost.example/", false),
        ("file:///etc/hosts", false),
    ] {
        assert_eq!(crate::is_own_page(&url.parse().unwrap()), own, "{url}");
    }
    // Der echte Weg lehnt ohne Zustimmung vor jedem Netzzugriff ab.
    assert_eq!(
        code(app.install_solver(false).err().unwrap()),
        "consent_required"
    );
    assert!(!directory.path().join("solvers").exists());

    app.installer = Box::new(|_, ctx, consent| {
        assert!(consent);
        loop {
            ctx.check()?;
            std::thread::sleep(Duration::from_millis(5));
        }
    });
    let app = Arc::new(app);
    let running = std::thread::spawn({
        let app = app.clone();
        move || app.install_solver(true).err().unwrap()
    });
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(code(app.allocate("p1").unwrap_err()), "busy");
    app.shut_down();
    assert_eq!(code(running.join().unwrap()), "canceled");
    assert_eq!(app.solver_state().state, SolverState::Missing);
}

#[test]
fn solver_problems_are_explained() {
    use mittagsband_core::solver::InstallError;
    let directory = tempfile::tempdir().unwrap();
    let mut app = App::own(directory.path(), None);
    app.create().unwrap();
    for (error, expected) in [
        (InstallError::Download, "solver_download"),
        (InstallError::Checksum, "solver_checksum"),
        (InstallError::Storage, "solver_storage"),
    ] {
        app.installer = Box::new(move |_, _, _| Err(anyhow::anyhow!("Ursache").context(error)));
        assert_eq!(code(app.install_solver(true).err().unwrap()), expected);
    }

    // Eine veränderte Installation wird erkannt und lässt sich ersetzen.
    let folder = PathBuf::from(app.solver_state().offer.unwrap().directory);
    std::fs::create_dir_all(&folder).unwrap();
    let name = if cfg!(windows) { "highs.exe" } else { "highs" };
    std::fs::create_dir(folder.join(name)).unwrap();
    assert_eq!(app.solver_state().state, SolverState::Damaged);
    std::fs::remove_dir(folder.join(name)).unwrap();
    std::fs::write(folder.join(name), "beschädigt").unwrap();
    let state = app.solver_state();
    assert_eq!(state.state, SolverState::Damaged);
    assert!(state.offer.is_some());

    // Ein Programm, das sich nicht starten lässt.
    import_own(directory.path());
    let broken = App::own(directory.path(), Some(folder.join(name)));
    broken.reload().unwrap();
    assert_eq!(code(broken.allocate("p1").unwrap_err()), "solver_start");

    // Ein eingestellter Pfad hat Vorrang, deshalb hülfe ein Download nicht.
    let config = serde_json::json!({"solver_path": folder.join("fehlt")});
    std::fs::write(directory.path().join("config.json"), config.to_string()).unwrap();
    app.installer = Box::new(|_, _, _| panic!("Download trotz eingestelltem Pfad"));
    let state = app.install_solver(true).unwrap();
    assert_eq!(state.state, SolverState::Missing);
    assert!(state.offer.is_none());

    // Verschwindet das Programm erst beim Verteilen, ist die Ursache ebenfalls erkennbar.
    let gone = mittagsband_core::application::LocalBackend {
        directory: directory.path().into(),
        path: folder.join("fehlt"),
    };
    let snapshot = broken.current().unwrap();
    let error = broken
        .service
        .allocate_with_backend(&Context::background(), &snapshot, "p1", 5, &gone)
        .unwrap_err();
    assert_eq!(code(error), "solver_start");
}

fn wait_until(problem: &str, ready: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !ready() {
        assert!(Instant::now() < end, "{problem}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Laufende HiGHS-Prozesse dieses Tests; nur unter Linux feststellbar.
fn solver_running(program: &std::path::Path) -> Option<bool> {
    let program = std::fs::canonicalize(program).unwrap();
    let running = |entry: std::fs::DirEntry| {
        std::fs::read_link(entry.path().join("exe")).is_ok_and(|exe| exe == program)
    };
    let mut entries = std::fs::read_dir("/proc").ok()?;
    cfg!(target_os = "linux").then(|| entries.any(|e| e.is_ok_and(running)))
}

/// Lädt das echte HiGHS über denselben Weg wie die Oberfläche in einen temporären Ordner:
/// MITTAGSBAND_ACCEPT_HIGHS_DOWNLOAD=1 cargo test --release --locked echtes_highs -- --ignored
#[test]
#[ignore = "Lädt HiGHS nur mit ausdrücklicher Zustimmung über MITTAGSBAND_ACCEPT_HIGHS_DOWNLOAD"]
fn echtes_highs_installieren_und_verteilen() {
    let consent = std::env::var("MITTAGSBAND_ACCEPT_HIGHS_DOWNLOAD").is_ok_and(|v| v == "1");
    assert!(consent, "Zustimmung zum Download fehlt");
    let directory = tempfile::tempdir().unwrap();
    let app = App::own(directory.path(), None);
    app.create().unwrap();
    import_own(directory.path());
    app.reload().unwrap();
    let state = app.install_solver(true).unwrap();
    assert_eq!(state.state, SolverState::Ready);
    let view = app.allocate("p1").unwrap();
    let result = view.periods[0].result.as_ref().unwrap();
    assert!(result.optimal && !result.timed_out && !result.stale);

    // Größerer Bestand mit demselben Programm, danach Abbruch.
    let folder = directory
        .path()
        .join("solvers/highs")
        .join(mittagsband_core::solver::VERSION)
        .join(mittagsband_core::solver::platform());
    let name = if cfg!(windows) { "highs.exe" } else { "highs" };
    let examples = tempfile::tempdir().unwrap();
    let app = App::examples(
        examples.path(),
        200,
        Some(folder.join(name)),
        Duration::ZERO,
    );
    let app = Arc::new(app.unwrap());
    let start = Instant::now();
    let view = app.allocate("p3").unwrap();
    let p = period(&view, "p3");
    let result = p.result.as_ref().unwrap();
    println!(
        "200 Schüler: {:?}, optimal {}, Zeitlimit {}",
        start.elapsed(),
        result.optimal,
        result.timed_out
    );
    assert!(p.part.iter().all(|s| result.assign[s].len() == 3));
    assert!(result.optimal || result.timed_out);

    // Abbruch eines nachweislich laufenden Prozesses; 1000 Schüler rechnen lange genug.
    let examples = tempfile::tempdir().unwrap();
    let program = folder.join(name);
    let app = App::examples(examples.path(), 1000, Some(program.clone()), Duration::ZERO);
    let app = Arc::new(app.unwrap());
    let running = std::thread::spawn({
        let app = app.clone();
        move || app.allocate("p3")
    });
    // Vorher gäbe es noch nichts abzubrechen. Den Prozess selbst sieht der Test nur unter Linux.
    wait_until("Verteilung startet nicht", || app.is_busy());
    wait_until("HiGHS startet nicht", || {
        solver_running(&program) != Some(false)
    });
    app.shut_down();
    assert_eq!(code(running.join().unwrap().unwrap_err()), "canceled");
    assert_ne!(solver_running(&program), Some(true));
    assert!(period(&app.reload().unwrap(), "p3").result.is_none());
}

#[test]
fn variants_and_other_attributes_stay_visible_and_untouched() {
    let directory = tempfile::tempdir().unwrap();
    let app = App::own(directory.path(), None);
    app.create().unwrap();
    import_own(directory.path());
    let view = app.reload().unwrap();
    assert_eq!(view.marks.iter().collect::<Vec<_>>(), ["Chor"]);
    let offers = &view.periods[0].offers;
    assert_eq!((&*offers[0].variant, &*offers[1].variant), ("A", "B"));
    assert_eq!(
        (&*offers[0].other[0], &*offers[1].other[0]),
        ("haus: 1", "ohne Chor")
    );
    let input = StudentInput {
        id: Some("s\"1".into()),
        marks: Some(vec!["Chor".into()]),
        ..mia("p1")
    };
    saved(app.save_student(input, false).unwrap());
    let stored = app.snapshot_input();
    assert_eq!(stored.students[0].attributes["haus"].as_i64(), Some(1));
}

#[test]
fn only_yes_no_values_are_changed_and_a_required_no_is_stored() {
    let directory = tempfile::tempdir().unwrap();
    let app = App::own(directory.path(), None);
    app.create().unwrap();
    import_own(directory.path());
    app.reload().unwrap();
    // Ein zweiter Schüler mit haus = Ja macht „haus“ zum Merkmal; bei Mira bleibt es eine Zahl.
    let second = StudentInput {
        marks: Some(vec!["haus".into()]),
        ..mia("p1")
    };
    let view = saved(app.save_student(second, false).unwrap());
    assert_eq!(view.years[&2026]["s\"1"].other, ["haus"]);
    let input = |marks: &[&str]| StudentInput {
        id: Some("s\"1".into()),
        marks: Some(marks.iter().map(|m| m.to_string()).collect()),
        ..mia("p1")
    };
    let eligible = || {
        let options = app.wish_options("p1", "s\"1").unwrap();
        options[&2].iter().map(|o| o.eligible).collect::<Vec<_>>()
    };
    assert_eq!(eligible(), [true, false]);
    // „haus“ angehakt: Die Zahl bleibt trotzdem. „Chor“ abgewählt: Nein steht ausdrücklich da.
    saved(app.save_student(input(&["haus"]), false).unwrap());
    assert_eq!(eligible(), [true, true]);
    saved(app.save_student(input(&["Chor"]), false).unwrap());
    assert_eq!(eligible(), [true, false]);
    saved(app.save_student(input(&[]), false).unwrap());
    assert_eq!(eligible(), [true, true]);
}

#[test]
fn a_new_home_group_alone_does_not_store_a_required_no() {
    let input = |group: &str, marks: &[&str]| StudentInput {
        id: Some("s\"1".into()),
        first: "Mira".into(),
        last: "Beispiel".into(),
        grade: 3,
        group: group.into(),
        marks: Some(marks.iter().map(|m| m.to_string()).collect()),
        ..mia("p1")
    };
    let own = || {
        let directory = tempfile::tempdir().unwrap();
        let app = App::own(directory.path(), None);
        app.create().unwrap();
        import_own(directory.path());
        app.reload().unwrap();
        (directory, app)
    };
    let stored = |app: &App| app.snapshot_input().student_years[0].clone();
    let (_directory, app) = own();
    for group in [" Rote  Füchse ", "Rote Füchse "] {
        saved(app.save_student(input(group, &[]), false).unwrap());
        assert_eq!(stored(&app).home_group, "Rote Füchse");
        assert!(stored(&app).attributes.is_empty());
    }
    // Gleichzeitig geänderte Merkmale gelten.
    saved(app.save_student(input("Eulen", &["Chor"]), false).unwrap());
    assert_eq!(stored(&app).attributes["Chor"].as_bool(), Some(true));
    // Ohne neue Stammgruppe hält das Formular ein verlangtes Nein wie bisher fest.
    saved(app.save_student(input("Eulen", &[]), false).unwrap());
    assert_eq!(stored(&app).attributes["Chor"].as_bool(), Some(false));

    // Ändert sich noch etwas, entscheidet die Stammgruppe samt Leerraum nicht mit.
    let others: [fn(&mut StudentInput); 4] = [
        |i| i.grade = 4,
        |i| i.first = "Mia".into(),
        |i| i.status = StudentStatus::Inactive,
        |i| i.participates = false,
    ];
    for (n, other) in others.into_iter().enumerate() {
        for group in ["Eulen", "Eulen ", "Dachse"] {
            let (_directory, app) = own();
            saved(app.save_student(input("Eulen", &[]), false).unwrap());
            assert!(stored(&app).attributes.is_empty());
            let mut changed = input(group, &[]);
            other(&mut changed);
            saved(app.save_student(changed, false).unwrap());
            let no = stored(&app)
                .attributes
                .get("Chor")
                .and_then(|v| v.as_bool());
            assert_eq!(no, Some(false), "{n} {group:?}");
        }
    }
}

#[test]
fn saved_change_is_not_reported_as_failed_when_rereading_fails() {
    let (directory, app) = app(20, Duration::ZERO);
    let before = app.snapshot_input();
    saved(app.save_student(mia("p3"), false).unwrap());
    let after = app.snapshot_input();
    let failed = || Err(anyhow::anyhow!("Lesen gescheitert"));
    assert!(app.outcome(failed(), |s| s.input == after).is_ok());
    let error = app.outcome(failed(), |s| s.input == before).unwrap_err();
    assert_eq!(code(error), "internal");
    let conflict = Err(Error::new("conflict", "").into());
    assert_eq!(
        code(app.outcome(conflict, |_| true).unwrap_err()),
        "conflict"
    );
    std::fs::remove_file(directory.path().join("mittagsband.sqlite")).unwrap();
    assert_eq!(
        code(app.outcome(failed(), |_| true).unwrap_err()),
        "unclear"
    );
}

fn autumn() -> PeriodInput {
    PeriodInput {
        id: None,
        name: " Herbst ".into(),
        start: "2026-09-01".into(),
        end: "2027-01-29".into(),
        days: vec![1, 3],
        wishes: 3,
        source: None,
        students: vec![],
    }
}
fn field(error: anyhow::Error) -> String {
    let error = application::describe(&error);
    assert_eq!(error.code, "invalid");
    error.field.unwrap()
}
fn confirm(reply: Reply) -> app::Losses {
    match reply {
        Reply::Confirm(losses) => losses,
        Reply::Saved(_) => panic!("ohne Rückfrage gespeichert"),
    }
}
fn empty() -> (tempfile::TempDir, App) {
    let directory = tempfile::tempdir().unwrap();
    let app = App::own(directory.path(), None);
    app.create().unwrap();
    (directory, app)
}

#[test]
fn first_period_creates_its_school_year_and_can_be_edited() {
    let (_directory, app) = empty();
    let plan = app.plan_period(&autumn()).unwrap();
    assert_eq!((plan.year, plan.source, plan.rows.len()), (2026, None, 0));
    assert!(app.view().periods.is_empty());
    let view = saved(app.save_period(&autumn(), false).unwrap());
    let p = view.periods[0].clone();
    assert_eq!((&*p.name, p.year, p.max), ("Herbst", 2026, 3));
    let scores = app.snapshot_input().periods[0].scores.clone();
    assert_eq!(
        scores.iter().map(|s| &*s.0).collect::<Vec<_>>(),
        ["1", "1/2", "1/4"]
    );

    let edit = PeriodInput {
        id: Some(p.id.clone()),
        days: vec![3, 5],
        wishes: 1,
        ..autumn()
    };
    let p = saved(app.save_period(&edit, false).unwrap()).periods[0].clone();
    assert_eq!((p.days, p.max), (vec![3, 5], 1));
    for (wrong, name) in [
        (
            PeriodInput {
                name: " ".into(),
                ..autumn()
            },
            "name",
        ),
        (
            PeriodInput {
                start: String::new(),
                ..autumn()
            },
            "start",
        ),
        (
            PeriodInput {
                end: "2026-08-31".into(),
                ..autumn()
            },
            "end",
        ),
        (
            PeriodInput {
                end: "2029-01-01".into(),
                ..autumn()
            },
            "end",
        ),
        (
            PeriodInput {
                start: "2027-01-29".into(),
                end: "2027-02-01".into(),
                ..autumn()
            },
            "start",
        ),
    ] {
        assert_eq!(field(app.plan_period(&wrong).unwrap_err()), name);
        assert_eq!(field(app.save_period(&wrong, true).unwrap_err()), name);
    }
}

#[test]
fn next_school_year_takes_over_chosen_students_and_courses() {
    let (_directory, app) = app(60, Duration::ZERO);
    let before = app.view();
    let input = PeriodInput {
        start: "2028-09-01".into(),
        end: "2029-01-31".into(),
        days: vec![1, 5],
        source: Some("p3".into()),
        ..autumn()
    };
    let plan = app.plan_period(&input).unwrap();
    assert_eq!((plan.year, plan.source), (2028, Some(2026)));
    // Zwei Schuljahre weiter: Wer in Klasse 9 war, verlässt die Schule.
    for row in &plan.rows {
        assert_eq!(row.leaves, row.previous > 8);
        assert_eq!(row.grade, (row.previous + 2).min(10));
        assert!(!(row.leaves && row.selected));
    }
    let chosen: Vec<_> = plan.rows.iter().filter(|r| r.selected).collect();
    let students = chosen.iter().skip(1).map(|r| Takeover {
        id: r.id.clone(),
        grade: r.grade,
    });
    let input = PeriodInput {
        students: students.collect(),
        ..input
    };
    let view = saved(app.save_period(&input, false).unwrap());
    let new = view.periods.iter().find(|p| p.year == 2028).unwrap();
    assert_eq!(new.part.len(), chosen.len() - 1);
    assert!(!new.part.contains(&chosen[0].id));
    // Die Stammgruppe kommt unverändert mit, auch wenn die Klassenstufe darüber hinausgeht.
    for (id, year) in &view.years[&2028] {
        assert_eq!(year.group, before.years[&2026][id].group);
        assert!(!year.group.is_empty());
    }
    let old = period(&before, "p3");
    let kept = old.offers.iter().filter(|o| o.day != 3).count();
    assert_eq!(new.offers.len(), kept);
    assert_eq!(
        serde_json::to_value(period(&view, "p3")).unwrap(),
        serde_json::to_value(old).unwrap()
    );
}

#[test]
fn courses_and_offers_are_maintained_with_shared_names() {
    let (_directory, app) = empty();
    let first = saved(app.save_period(&autumn(), false).unwrap()).periods[0]
        .id
        .clone();
    let course = CourseInput {
        id: None,
        name: "Chor".into(),
        lead: "Frau Winter".into(),
        period: first.clone(),
        days: vec![1, 3],
        cap: Some(20),
    };
    let view = saved(app.save_course(&course, false).unwrap());
    let offer = view.periods[0].offers[0].clone();
    assert_eq!((view.periods[0].offers.len(), offer.cap), (2, Some(20)));
    let again = CourseInput {
        name: "chor ".into(),
        ..course.clone()
    };
    assert_eq!(field(app.save_course(&again, false).unwrap_err()), "name");
    let no_day = CourseInput {
        name: "Garten".into(),
        days: vec![],
        ..course.clone()
    };
    assert_eq!(field(app.save_course(&no_day, false).unwrap_err()), "days");

    // In einer anderen Periode ist es derselbe Kurs.
    let spring = PeriodInput {
        start: "2027-02-01".into(),
        end: "2027-07-01".into(),
        ..autumn()
    };
    let view = saved(app.save_period(&spring, false).unwrap());
    let second = view
        .periods
        .iter()
        .find(|p| p.start == "2027-02-01")
        .unwrap()
        .id
        .clone();
    let reused = CourseInput {
        period: second.clone(),
        lead: String::new(),
        ..again
    };
    let view = saved(app.save_course(&reused, false).unwrap());
    assert_eq!(view.courses.len(), 1);
    assert_eq!(view.courses[&offer.course].lead, "Frau Winter");

    let mut input = OfferInput {
        id: Some(offer.id.clone()),
        course: offer.course.clone(),
        period: first.clone(),
        day: offer.day,
        cap: None,
        grades: vec![6, 5],
        genders: vec!["female".into()],
        marks: vec!["Schülerrat".into()],
    };
    let view = saved(app.save_offer(&input, false).unwrap());
    let stored = period(&view, &first)
        .offers
        .iter()
        .find(|o| o.id == offer.id)
        .unwrap()
        .clone();
    assert_eq!(
        (stored.cap, &*stored.grades, &*stored.marks),
        (None, &[5, 6][..], &["Schülerrat".to_string()][..])
    );
    input.cap = Some(-1);
    assert_eq!(code(app.save_offer(&input, false).unwrap_err()), "invalid");

    assert_eq!(
        confirm(app.delete_offer(&offer.id, false).unwrap()).offers,
        1
    );
    saved(app.delete_offer(&offer.id, true).unwrap());
    let view = saved(app.remove_course(&first, &offer.course, true).unwrap());
    assert!(period(&view, &first).offers.is_empty());
    assert_eq!(view.courses.len(), 1);
    let view = saved(app.remove_course(&second, &offer.course, true).unwrap());
    assert!(view.courses.is_empty());
}

#[test]
fn conditions_unknown_to_the_form_survive_editing() {
    let (directory, app) = empty();
    import_own(directory.path());
    app.reload().unwrap();
    let input = OfferInput {
        id: Some("o1".into()),
        course: "c1".into(),
        period: "p1".into(),
        day: 2,
        cap: Some(9),
        grades: vec![],
        genders: vec![],
        marks: vec![],
    };
    let view = saved(app.save_offer(&input, false).unwrap());
    let offer = &view.periods[0].offers[0];
    assert_eq!(
        (offer.cap, &*offer.other[0], &*offer.variant),
        (Some(9), "haus: 1", "A")
    );
}

#[test]
fn every_loss_is_announced_before_it_happens() {
    let (_directory, app) = app(60, Duration::ZERO);
    let view = app.allocate("p3").unwrap();
    let before = serde_json::to_value(&view).unwrap();
    let p = period(&view, "p3").clone();
    let without = p.part.iter().find(|s| !p.wishes.contains_key(*s)).unwrap();
    // Auch ohne Wünsche ginge die Zuteilung verloren.
    let losses = confirm(app.set_participation("p3", without, false, false).unwrap());
    assert_eq!((losses.wishes, losses.allocations), (0, 3));
    let input = PeriodInput {
        id: Some("p3".into()),
        name: p.name.clone(),
        start: p.start.clone(),
        end: p.end.clone(),
        days: vec![1, 3],
        wishes: p.max,
        source: None,
        students: vec![],
    };
    let losses = confirm(app.save_period(&input, false).unwrap());
    assert!(losses.wishes > 0 && losses.offers > 0 && losses.allocations > 0);
    let offer = &p.offers[0];
    let input = OfferInput {
        id: Some(offer.id.clone()),
        course: offer.course.clone(),
        period: "p3".into(),
        day: offer.day,
        cap: offer.cap,
        grades: vec![1],
        genders: vec![],
        marks: vec![],
    };
    assert!(confirm(app.save_offer(&input, false).unwrap()).wishes > 0);
    confirm(app.delete_period("p3", false).unwrap());
    let only_2026 = |view: &view::View| {
        let ids = view.years[&2026].keys();
        ids.filter(|id| !view.years[&2025].contains_key(*id))
            .cloned()
            .collect::<Vec<_>>()
    };
    let gone = only_2026(&view);
    let losses = confirm(app.delete_school_year(2026, false).unwrap());
    assert!(!gone.is_empty() && losses.students == gone.len());
    confirm(app.remove_student(without, 2026, false).unwrap());
    assert_eq!(serde_json::to_value(app.view()).unwrap(), before);

    let view = saved(app.delete_period("p3", true).unwrap());
    assert!(view.periods.iter().all(|p| p.id != "p3") && view.years.contains_key(&2026));
    let view = saved(app.delete_school_year(2026, true).unwrap());
    assert!(!view.years.contains_key(&2026) && view.years.contains_key(&2025));
    assert!(gone.iter().all(|id| !view.students.contains_key(id)));
    assert_eq!(view.students.len(), view.years[&2025].len());
    let view = saved(app.delete_school_year(2025, true).unwrap());
    assert!(view.students.is_empty() && view.years.is_empty());
}

#[test]
fn deleting_names_lost_courses_means_and_later_results() {
    let (_directory, app) = app(60, Duration::ZERO);
    let view = app.allocate("p3").unwrap();
    // Dieselben Schüler nehmen an p3 teil, deshalb veraltet auch die spätere Verteilung.
    let losses = confirm(app.remove_course("p2", "c1", false).unwrap());
    assert_eq!((losses.offers, losses.courses), (2, 0));
    assert_eq!(losses.means, period(&view, "p2").part.len());
    assert_eq!(losses.stale, ["p2", "p3"]);
    for p in ["p1", "p2"] {
        saved(app.remove_course(p, "c1", true).unwrap());
    }
    let losses = confirm(app.remove_course("p3", "c1", false).unwrap());
    assert_eq!(losses.courses, 1);
    let view = saved(app.remove_course("p3", "c1", true).unwrap());
    assert!(!view.courses.contains_key("c1"));
}

#[test]
fn student_kept_only_by_an_allocation_disappears_with_it() {
    for whole_year in [true, false] {
        let (_directory, app) = app(60, Duration::ZERO);
        let view = app.view();
        let only = |id: &&String| !view.years[&2025].contains_key(*id);
        let id = view.years[&2026].keys().find(only).unwrap().clone();
        app.allocate("p3").unwrap();
        let losses = confirm(app.remove_student(&id, 2026, false).unwrap());
        assert_eq!(losses.students, 0);
        let view = saved(app.remove_student(&id, 2026, true).unwrap());
        assert!(view.students.contains_key(&id) && !view.years[&2026].contains_key(&id));
        if whole_year {
            let losses = confirm(app.delete_school_year(2026, false).unwrap());
            assert!(losses.students > 0);
            let view = saved(app.delete_school_year(2026, true).unwrap());
            assert!(!view.students.contains_key(&id));
            continue;
        }
        let periods: Vec<_> = view.periods.iter().filter(|p| p.year == 2026).collect();
        for p in &periods {
            saved(app.delete_period(&p.id, true).unwrap());
        }
        assert!(!app.view().students.contains_key(&id));
        assert_eq!(app.view().years[&2026].len(), view.years[&2026].len());
    }
}

#[test]
fn allocating_again_deletes_students_kept_only_by_the_old_run() {
    let (_directory, app) = app(60, Duration::ZERO);
    let view = app.allocate("p3").unwrap();
    let only = |id: &&String| !view.years[&2025].contains_key(*id);
    let id = view.years[&2026].keys().find(only).unwrap().clone();
    let leftover = |view: &view::View, id: &str| period(view, id).result.as_ref().unwrap().leftover;
    assert_eq!(leftover(&view, "p2"), 0);
    let view = saved(app.remove_student(&id, 2026, true).unwrap());
    // Beide Läufe des Schuljahres verweisen noch auf den Schüler.
    assert_eq!((leftover(&view, "p2"), leftover(&view, "p3")), (0, 0));
    let view = app.allocate("p2").unwrap();
    assert!(view.students.contains_key(&id));
    assert_eq!(leftover(&view, "p3"), 1);
    let count = view.students.len();
    let view = app.allocate("p3").unwrap();
    assert!(!view.students.contains_key(&id));
    assert_eq!((view.students.len(), leftover(&view, "p3")), (count - 1, 0));
}

#[test]
fn moving_a_period_never_changes_its_school_year() {
    let (_directory, app) = empty();
    let june = PeriodInput {
        start: "2027-06-30".into(),
        end: "2027-07-01".into(),
        ..autumn()
    };
    let view = saved(app.save_period(&june, false).unwrap());
    assert_eq!(view.periods[0].year, 2026);
    let edit = |start: &str| PeriodInput {
        id: Some(view.periods[0].id.clone()),
        start: start.into(),
        ..june.clone()
    };
    let error = app.save_period(&edit("2027-07-01"), true).unwrap_err();
    assert_eq!(field(error), "start");
    saved(app.save_period(&edit("2027-06-01"), false).unwrap());
}

#[test]
fn period_of_another_school_year_rule_stays_editable() {
    let (directory, app) = empty();
    let mut data: serde_json::Value = serde_json::from_str(OWN).unwrap();
    data["periods"][0]["start"] = "2026-05-01".into();
    data["periods"][0]["max_wishes"] = 21.into();
    data["periods"][0]["scores"] = vec!["1"; 21].into();
    data["restrictions"] = serde_json::json!([
        {"offer_id":"o1","condition":{"grades":{"value":[6, 3]}}},
        {"offer_id":"o1","condition":{"max_participants":{"value":0}}}]);
    import_data(directory.path(), &data.to_string());
    app.reload().unwrap();
    let edit = PeriodInput {
        id: Some("p1".into()),
        name: "Umbenannt".into(),
        start: "2026-05-04".into(),
        end: "2026-12-31".into(),
        days: vec![2],
        wishes: 21,
        source: None,
        students: vec![],
    };
    saved(app.save_period(&edit, false).unwrap());
    let input = app.snapshot_input();
    assert_eq!(input.periods[0].name, "Umbenannt");
    assert!(input.periods[0].scores.iter().all(|s| s.0 == "1"));
    // Dieselben Klassen in anderer Reihenfolge sind keine Änderung.
    let offer = OfferInput {
        id: Some("o1".into()),
        course: "c1".into(),
        period: "p1".into(),
        day: 2,
        cap: Some(0),
        grades: vec![3, 6],
        genders: vec![],
        marks: vec![],
    };
    saved(app.save_offer(&offer, false).unwrap());
    assert_eq!(app.snapshot_input().restrictions, input.restrictions);
}

#[test]
fn removed_student_disappears_or_can_be_taken_back() {
    let (_directory, app) = app(20, Duration::ZERO);
    let view = saved(app.save_student(mia("p3"), false).unwrap());
    let id = view
        .students
        .iter()
        .find(|(_, s)| s.last == "Sommer")
        .unwrap()
        .0
        .clone();
    let view = saved(app.remove_student(&id, 2026, true).unwrap());
    assert!(!view.students.contains_key(&id));

    let known = |view: &view::View| {
        let both = |id: &&String| {
            view.years[&2025].contains_key(*id) && view.years[&2026].contains_key(*id)
        };
        view.students.keys().find(both).unwrap().clone()
    };
    let id = known(&view);
    let student = &view.students[&id];
    let back = StudentInput {
        id: Some(id.clone()),
        first: student.first.clone(),
        last: student.last.clone(),
        gender: student.gender.clone(),
        marks: None,
        ..mia("p3")
    };
    let view = saved(app.remove_student(&id, 2026, true).unwrap());
    assert!(view.students.contains_key(&id) && !view.years[&2026].contains_key(&id));
    let view = saved(app.save_student(back, false).unwrap());
    assert_eq!(view.years[&2026][&id].grade, 4);
    assert_eq!(view.years[&2026][&id].group, "Eulen");
    assert!(period(&view, "p3").part.contains(&id));
}

#[test]
fn home_group_is_changed_and_cleared_without_affecting_results() {
    let (_directory, app) = app(60, Duration::ZERO);
    let view = app.view();
    let id = view.years[&2026].keys().next().unwrap().clone();
    let (student, year) = (&view.students[&id], &view.years[&2026][&id]);
    let earlier = view.years[&2025].get(&id).map(|y| y.group.clone());
    assert!(!period(&view, "p2").result.as_ref().unwrap().stale);
    for group in ["Neue Gruppe", ""] {
        let input = StudentInput {
            id: Some(id.clone()),
            first: student.first.clone(),
            last: student.last.clone(),
            gender: student.gender.clone(),
            grade: year.grade,
            group: group.into(),
            marks: Some(year.marks.clone()),
            ..mia("p2")
        };
        // Keine Rückfrage: Dabei gehen weder Wünsche noch Zuteilungen verloren.
        let next = saved(app.save_student(input, false).unwrap());
        assert_eq!(next.years[&2026][&id].group, group);
        assert_eq!(next.years[&2025].get(&id).map(|y| y.group.clone()), earlier);
        assert_eq!(
            serde_json::to_value(period(&next, "p2")).unwrap(),
            serde_json::to_value(period(&view, "p2")).unwrap()
        );
    }
}

#[test]
fn new_student_is_saved_with_wish_and_allocated() {
    let (_directory, app) = app(60, Duration::ZERO);
    let view = saved(app.save_student(mia("p3"), false).unwrap());
    let (id, student) = view
        .students
        .iter()
        .find(|(_, s)| s.last == "Sommer")
        .unwrap();
    assert_eq!(student.first, "Mia");
    assert_eq!(view.years[&2026][id].marks, ["Schülerrat"]);
    assert_eq!(view.years[&2026][id].group, "Eulen");
    assert!(period(&view, "p3").part.contains(id));
    assert!(!period(&view, "p2").part.contains(id));

    let view = saved(
        app.set_wishes("p3", id, 1, vec!["p3-d1-c7".into()])
            .unwrap(),
    );
    assert_eq!(period(&view, "p3").wishes[id][&1], ["p3-d1-c7"]);
    let view = app.allocate("p3").unwrap();
    let p = period(&view, "p3");
    let result = p.result.as_ref().unwrap();
    assert!(!result.stale && !result.optimal);
    assert!(p.part.iter().all(|s| result.assign[s].len() == 3));
    // Auch Schüler ohne Wünsche erhalten jeden Tag einen Platz.
    assert!(p.part.iter().any(|s| !p.wishes.contains_key(s)));
}

#[test]
fn losing_wishes_requires_confirmation_and_changes_nothing_before() {
    let (_directory, app) = app(60, Duration::ZERO);
    let before = serde_json::to_value(app.view()).unwrap();
    let student = period(&app.view(), "p3")
        .wishes
        .keys()
        .next()
        .unwrap()
        .clone();
    let reply = app.set_participation("p3", &student, false, false).unwrap();
    assert!(matches!(reply, Reply::Confirm(n) if n.wishes > 0));
    assert_eq!(serde_json::to_value(app.view()).unwrap(), before);
    let view = saved(app.set_participation("p3", &student, false, true).unwrap());
    assert!(!period(&view, "p3").part.contains(&student));
}

#[test]
fn ineligible_wish_is_rejected_by_the_core() {
    let (_directory, app) = app(60, Duration::ZERO);
    let view = app.view();
    let (young, _) = view.years[&2026]
        .iter()
        .find(|(_, y)| y.grade == 1)
        .unwrap();
    let basketball = "p3-d1-c0";
    let options = app.wish_options("p3", young).unwrap();
    assert!(
        !options[&1]
            .iter()
            .find(|o| o.offer == basketball)
            .unwrap()
            .eligible
    );
    let error = app.set_wishes("p3", young, 1, vec![basketball.into()]);
    assert_eq!(code(error.unwrap_err()), "invalid");
}

#[test]
fn removing_a_mark_keeps_other_attributes() {
    let (_directory, app) = app(60, Duration::ZERO);
    let id = saved(app.save_student(mia("p3"), false).unwrap())
        .students
        .iter()
        .find(|(_, s)| s.last == "Sommer")
        .unwrap()
        .0
        .clone();
    let mut input = mia("p3");
    input.id = Some(id.clone());
    input.marks = Some(vec!["Haus 1".into()]);
    let view = saved(app.save_student(input, false).unwrap());
    assert_eq!(view.years[&2026][&id].marks, ["Haus 1"]);
}

#[test]
fn cancelled_allocation_stops_quickly_and_keeps_the_result() {
    let (_directory, app) = app(60, Duration::from_secs(30));
    let before = serde_json::to_value(app.view()).unwrap();
    let running = std::thread::spawn({
        let app = app.clone();
        move || app.allocate("p3")
    });
    wait_until("Verteilung startet nicht", || app.is_busy());
    assert_eq!(code(app.allocate("p3").unwrap_err()), "busy");
    let start = Instant::now();
    app.shut_down();
    assert_eq!(code(running.join().unwrap().unwrap_err()), "canceled");
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!(serde_json::to_value(app.view()).unwrap(), before);
}

#[test]
fn concurrent_change_is_reported_and_reloaded() {
    let (directory, app) = app(60, Duration::ZERO);
    let other = mittagsband_core::application::Service::new(directory.path(), None);
    let ctx = Context::background();
    let snapshot = other.snapshot(&ctx).unwrap();
    let review = other.prepare_delete_period(&ctx, &snapshot, "p1").unwrap();
    other.commit(&ctx, &review).unwrap();
    assert_eq!(
        code(app.save_student(mia("p3"), false).unwrap_err()),
        "conflict"
    );
    assert_eq!(app.reload().unwrap().periods.len(), 2);
    saved(app.save_student(mia("p3"), false).unwrap());
}

#[test]
fn test_solver_scales_to_large_schools() {
    let (_directory, app) = app(500, Duration::ZERO);
    let view = app.allocate("p3").unwrap();
    let p = period(&view, "p3");
    let assign = &p.result.as_ref().unwrap().assign;
    let without = p
        .wishes
        .keys()
        .filter(|s| assign[*s].values().all(|(_, priority)| priority.is_none()))
        .count();
    assert_eq!(assign.len(), p.part.len());
    assert_eq!(without, 0);
}

/// Nur zum Messen: cargo test --release -- --ignored --nocapture zeiten
#[test]
#[ignore = "Messung, keine Prüfung"]
fn zeiten_des_speicherns() {
    let directory = tempfile::tempdir().unwrap();
    let service = mittagsband_core::application::Service::new(directory.path(), None);
    let ctx = Context::background();
    service.init(&ctx).unwrap();
    let snapshot = demo::fill(&ctx, &service, 500).unwrap();
    for _ in 0..3 {
        let start = Instant::now();
        let review = service
            .prepare_participation(&ctx, &snapshot, "p3", "s0001", true)
            .unwrap();
        let prepared = start.elapsed();
        service.commit(&ctx, &review).unwrap();
        let committed = start.elapsed();
        view::build(&snapshot);
        println!(
            "Prüfen {prepared:?}, Speichern samt Neulesen {:?}, Ansicht {:?}",
            committed - prepared,
            start.elapsed() - committed
        );
    }
}

/// Befehle wie aus der Oberfläche aufrufen.
fn bridge(
    app: Shared,
) -> impl Fn(&str, serde_json::Value) -> Result<serde_json::Value, serde_json::Value> {
    let tauri = configure(tauri::test::mock_builder(), app)
        .build(tauri::generate_context!())
        .unwrap();
    let window = WebviewWindowBuilder::new(&tauri, "main", Default::default())
        .build()
        .unwrap();
    move |command, body| {
        let _running = &tauri;
        tauri::test::get_ipc_response(
            &window,
            tauri::webview::InvokeRequest {
                cmd: command.into(),
                callback: tauri::ipc::CallbackFn(0),
                error: tauri::ipc::CallbackFn(1),
                url: if cfg!(any(windows, target_os = "android")) {
                    "http://tauri.localhost"
                } else {
                    "tauri://localhost"
                }
                .parse()
                .unwrap(),
                body: body.into(),
                headers: Default::default(),
                invoke_key: tauri::test::INVOKE_KEY.to_string(),
            },
        )
        .map(|body| body.deserialize::<serde_json::Value>().unwrap())
    }
}

#[test]
fn commands_answer_over_the_webview_bridge() {
    let (_directory, app) = app(20, Duration::ZERO);
    let invoke = bridge(app);
    let loaded = invoke("load", serde_json::json!({})).unwrap();
    assert_eq!(loaded["examples"], true);
    assert_eq!(loaded["solver"]["state"], "test");
    assert_eq!(loaded["view"]["periods"].as_array().unwrap().len(), 3);
    let error = invoke("allocate", serde_json::json!({"period": "fehlt"})).unwrap_err();
    assert_eq!(error["code"], "not_found");
    let licenses = invoke("licenses", serde_json::json!({})).unwrap();
    for package in ["rusqlite", "tauri", "wry"] {
        let heading = format!("\n{package} ");
        assert!(licenses.as_str().unwrap().contains(&heading), "{package}");
    }
}

/// Protokoll und Panic-Hook gelten für den ganzen Prozess, daher läuft der Test in einem eigenen.
#[test]
fn log_explains_failures_without_personal_data() {
    const CHILD: &str = "MITTAGSBAND_TEST_PROTOKOLL";
    if std::env::var_os(CHILD).is_none() {
        let name = "tests::log_explains_failures_without_personal_data";
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--nocapture"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let own = root.path().join("Zyxine");
    let app = Arc::new(App::own(&own, None));
    config::init(&own).unwrap();
    logging::start(&own, &app.service.db_path, false);
    let invoke = bridge(app.clone());
    invoke("load", serde_json::json!({})).unwrap();
    logging::flush();
    let before = std::fs::read_dir(&own).unwrap().count();
    assert_eq!(before, 1, "vor der Zustimmung entsteht nichts");
    invoke("create", serde_json::json!({})).unwrap();
    import_own(&own);
    invoke("reload", serde_json::json!({})).unwrap();
    let student = |grade: i64| {
        serde_json::json!({"confirmed": true, "student": {"id": null, "first": "Zyxine",
            "last": "Geheim", "gender": "female", "grade": grade, "group": "Zyxgruppe",
            "status": "active", "marks": ["Zyxmerkmal"], "period": "p1", "participates": true}})
    };
    invoke("save_student", student(4)).unwrap();
    invoke("save_student", student(99)).unwrap_err();
    invoke("allocate", serde_json::json!({"period": "Zyxperiode"})).unwrap_err();
    let page = |kind: &str| serde_json::json!({"kind": kind, "positions": [[12, 34], [5, 6]]});
    invoke("report_error", page("TypeError")).unwrap();
    invoke("report_error", page("Zyxine\nGeheim")).unwrap();
    let text = String::from("Zyxine Geheim");
    assert!(
        std::thread::spawn(move || panic!("Absturz bei {text}"))
            .join()
            .is_err()
    );
    let tauri = tauri::test::mock_app();
    tauri.manage(app.clone());
    let failed =
        tauri::async_runtime::block_on(work(tauri.state(), "test", |_| -> anyhow::Result<()> {
            panic!("fester Text")
        }));
    assert_eq!(failed.unwrap_err().code, "internal");
    std::fs::write(&app.service.db_path, "Zyxine Geheim").unwrap();
    for suffix in ["-wal", "-shm"] {
        let mut file = app.service.db_path.clone().into_os_string();
        file.push(suffix);
        let _ = std::fs::remove_file(file);
    }
    invoke("load", serde_json::json!({})).unwrap();

    logging::flush();
    let log = std::fs::read_to_string(own.join("logs/mittagsband.log")).unwrap();
    println!("{log}");
    for expected in [
        "Programm gestartet version=",
        "Vorgang beendet vorgang=\"load\"",
        "Vorgang beendet vorgang=\"save_student\"",
        "vorgang=\"allocate\"",
        "Fehler in der Oberfläche art=\"TypeError\" app_js=\"12:34 < 5:6\"",
        "Fehler in der Oberfläche art=\"unbekannt\"",
        "src/tests.rs:",
        "Vorgang abgestürzt vorgang=\"test\"",
        "ursache=\"Schema unbekannt < SQLite NotADatabase 26\"",
    ] {
        assert!(log.contains(expected), "{expected} fehlt");
    }
    let lower = log.to_lowercase();
    for secret in ["zyx", "geheim"] {
        assert!(!lower.contains(secret), "{secret} steht im Protokoll");
    }
}

#[test]
fn command_line_is_checked() {
    let parse = |args: &[&str]| options(args.iter().map(Into::into));
    assert!(parse(&["--help"]).unwrap().is_none());
    assert_eq!(
        parse(&["--beispiele", "500"]).unwrap().unwrap().examples,
        Some(500)
    );
    assert!(parse(&["--beispiele", "viele"]).is_err());
    assert!(parse(&["--beispiele", "0"]).is_err());
    assert!(parse(&["--beispiele", "5", "--data-dir", "x"]).is_err());
    assert_eq!(parse(&["--data-dir", "x"]).unwrap().unwrap().data_dir, "x");
    assert!(parse(&["--data-dir", ""]).is_err());
    assert!(parse(&["--menueintrag"]).unwrap().unwrap().menu);
    assert!(parse(&["--solver"]).is_err());
    assert!(parse(&["--unbekannt"]).is_err());
}

#[test]
fn a_backup_brings_back_the_saved_plan_and_keeps_the_replaced_one() {
    let directory = tempfile::tempdir().unwrap();
    let app = App::own(directory.path(), None);
    app.create().unwrap();
    import_own(directory.path());
    app.reload().unwrap();
    let before = app.snapshot_input();
    assert!(crate::backup::file_name("../x").is_err());
    let name = crate::backup::file_name("2026-12-23").unwrap();

    // Eine fehlende Endung wird ergänzt, eine andere Datei dabei nie überschrieben.
    let stick = directory.path().join("stick");
    std::fs::create_dir(&stick).unwrap();
    let file = stick.join(&name);
    let bare = stick.join(name.trim_end_matches(".json"));
    assert_eq!(app.save_backup(&bare).unwrap(), file.display().to_string());
    assert_eq!(code(app.save_backup(&bare).unwrap_err()), "backup_exists");
    app.save_backup(&file).unwrap();
    for bad in [
        stick.join("fehlt/x.json"),
        directory.path().join("config.json"),
    ] {
        assert_eq!(code(app.save_backup(&bad).unwrap_err()), "backup_storage");
    }

    // Ohne vorherige Auswahl gibt es nichts einzuspielen.
    assert_eq!(code(app.restore_backup("", "1").unwrap_err()), "conflict");
    saved(app.delete_school_year(2026, true).unwrap());
    let refused = app.read_backup(&file).unwrap().id;
    let preview = app.read_backup(&file).unwrap();
    assert_eq!(preview.backup.years, [2026]);
    assert_eq!(preview.current.unwrap().periods, 0);
    assert!(app.restore_backup(&preview.id, "../x").is_err());
    // Die Zustimmung gilt nur für die gezeigte Vorschau.
    assert_eq!(
        code(app.restore_backup(&refused, "1").unwrap_err()),
        "conflict"
    );
    let stamp = "2026-12-23-120000";
    let kept = app
        .restore_backup(&preview.id, stamp)
        .unwrap()
        .kept
        .unwrap();
    app.reload().unwrap();
    assert_eq!(app.snapshot_input(), before);
    assert_eq!(
        code(app.restore_backup(&preview.id, "1").unwrap_err()),
        "conflict"
    );

    // Auch das Einspielen lässt sich mit der automatischen Kopie zurücknehmen. Die zweite Kopie
    // in derselben Sekunde ersetzt die erste nicht.
    let id = app.read_backup(kept.as_ref()).unwrap().id;
    let second = app.restore_backup(&id, stamp).unwrap().kept.unwrap();
    app.reload().unwrap();
    assert!(app.snapshot_input().periods.is_empty());
    assert_ne!(kept, second);
    assert!(std::path::Path::new(&kept).exists());

    // Schon ein leeres Schuljahr ist eine Planung, die ersetzt würde.
    let fresh = tempfile::tempdir().unwrap();
    let other = App::own(fresh.path(), None);
    other.create().unwrap();
    let replaces = |app: &App| app.read_backup(&file).unwrap().replaces;
    assert_eq!(replaces(&other), crate::backup::Replaces::Nothing);
    let year = r#"{"schema_version":1,"school_years":[{"start_year":2026}]}"#;
    import_data(fresh.path(), year);
    assert_eq!(replaces(&other), crate::backup::Replaces::Plan);

    let id = app.read_backup(&file).unwrap().id;
    app.discard_backup(&id);
    assert_eq!(code(app.restore_backup(&id, "1").unwrap_err()), "conflict");
}

#[test]
fn changes_after_the_preview_stop_the_restore() {
    let directory = tempfile::tempdir().unwrap();
    let app = App::own(directory.path(), None);
    app.create().unwrap();
    let file = directory.path().join("leer.json");
    app.save_backup(&file).unwrap();
    let id = app.read_backup(&file).unwrap().id;
    import_own(directory.path());
    assert_eq!(code(app.restore_backup(&id, "1").unwrap_err()), "conflict");
    // Die nächste Vorschau zeigt den gespeicherten Stand, auch ohne neu zu laden.
    let preview = app.read_backup(&file).unwrap();
    assert_eq!(preview.current.unwrap().periods, 1);
    let kept = app.restore_backup(&preview.id, "2").unwrap().kept.unwrap();
    assert_eq!(app.read_backup(kept.as_ref()).unwrap().backup.periods, 1);
}

#[test]
fn an_unreadable_plan_is_not_mistaken_for_the_one_loaded_before() {
    let directory = tempfile::tempdir().unwrap();
    let app = App::own(directory.path(), None);
    app.create().unwrap();
    import_own(directory.path());
    assert!(app.start().view.is_some());
    let file = directory.path().join("sicherung.json");
    app.save_backup(&file).unwrap();
    std::fs::write(&app.service.db_path, "keine Datenbank").unwrap();
    let start = app.start();
    assert!(start.damaged && start.error.is_some());
    assert_eq!(code(app.current().unwrap_err()), "not_initialized");
    let preview = app.read_backup(&file).unwrap();
    assert!(preview.current.is_none());
    assert_eq!(preview.replaces, crate::backup::Replaces::Unreadable);
    let kept = app.restore_backup(&preview.id, "1").unwrap().kept.unwrap();
    assert_eq!(std::path::Path::new(&kept), app.service.db_path);
    assert_eq!(std::fs::read(&kept).unwrap(), b"keine Datenbank");
    let start = app.start();
    assert_eq!(start.view.unwrap().periods.len(), 1);
    assert_ne!(start.file, kept);
}

#[test]
fn a_backup_is_only_offered_for_damaged_plans() {
    let directory = tempfile::tempdir().unwrap();
    let app = App::own(directory.path(), None);
    assert!(!app.start().damaged);
    // Vorhanden, aber nicht zu öffnen: Das kann auch an Rechten oder am Laufwerk liegen.
    std::fs::create_dir(&app.service.db_path).unwrap();
    let start = app.start();
    assert_eq!(start.error.unwrap().code, "database_unreadable");
    assert!(!start.damaged);
    std::fs::remove_dir(&app.service.db_path).unwrap();
    std::fs::write(&app.service.db_path, "keine Datenbank").unwrap();
    assert!(app.start().damaged);
}

#[test]
fn closing_waits_for_a_running_backup() {
    let directory = tempfile::tempdir().unwrap();
    let app = App::own(directory.path(), None);
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        let writing = app.writing.lock().unwrap();
        scope.spawn(|| {
            app.shut_down();
            assert!(done.load(std::sync::atomic::Ordering::SeqCst));
        });
        std::thread::sleep(Duration::from_millis(100));
        done.store(true, std::sync::atomic::Ordering::SeqCst);
        drop(writing);
    });
}

#[test]
fn a_running_backup_keeps_the_window_open_but_not_forever() {
    let backups = crate::Backups::default();
    let running = backups.begin().unwrap();
    assert!(backups.busy() && !backups.close());
    drop(running);
    assert!(!backups.busy() && backups.close());
    // Eine Auswahl im letzten Moment beginnt nichts mehr.
    assert!(backups.begin().is_none());

    let backups = crate::Backups::default();
    let _hanging = backups.begin().unwrap();
    let Some(long_ago) = Instant::now().checked_sub(Duration::from_secs(61)) else {
        return;
    };
    backups.activity().since = Some(long_ago);
    assert!(!backups.busy() && backups.close());
}

#[test]
fn backups_open_a_new_computer() {
    let source = tempfile::tempdir().unwrap();
    let app = App::own(source.path(), None);
    app.create().unwrap();
    import_own(source.path());
    app.reload().unwrap();
    let file = source.path().join("sicherung.json");
    app.save_backup(&file).unwrap();
    let expected = app.snapshot_input();

    let target = tempfile::tempdir().unwrap();
    let app = App::own(&target.path().join("neu"), None);
    let preview = app.read_backup(&file).unwrap();
    assert!(preview.current.is_none());
    assert_eq!(preview.replaces, crate::backup::Replaces::Nothing);
    assert!(!app.service.directory.exists());
    assert_eq!(app.restore_backup(&preview.id, "1").unwrap().kept, None);
    app.reload().unwrap();
    assert_eq!(app.snapshot_input(), expected);
}

#[test]
fn examples_have_no_backups() {
    let directory = tempfile::tempdir().unwrap();
    let app = App::examples(directory.path(), 5, None, Duration::ZERO).unwrap();
    let file = directory.path().join("x.json");
    assert_eq!(code(app.save_backup(&file).unwrap_err()), "invalid");
    assert_eq!(code(app.read_backup(&file).unwrap_err()), "invalid");
    assert_eq!(code(app.restore_backup("", "1").unwrap_err()), "invalid");
}

#[test]
fn an_imported_course_disappears_with_its_last_offer() {
    let (directory, app) = empty();
    let mut data: serde_json::Value = serde_json::from_str(OWN).unwrap();
    data["courses"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"id": "c2", "name": "Garten", "leader": ""}));
    data["course_aliases"] = serde_json::json!([
        {"id": "extern", "course_id": "c1"},
        {"id": "garten", "course_id": "c2"},
    ]);
    let service = &app.service;
    let ctx = Context::background();
    let snapshot = service.snapshot(&ctx).unwrap();
    let review = service.prepare_import(&ctx, &snapshot, data.to_string().as_bytes(), true);
    let stored = service.commit(&ctx, &review.unwrap()).unwrap();
    assert_eq!(stored.input.course_aliases.len(), 2);
    app.reload().unwrap();

    let view = saved(app.remove_course("p1", "c1", true).unwrap());
    assert!(period(&view, "p1").offers.is_empty());
    assert_eq!(view.courses.keys().collect::<Vec<_>>(), ["c2"]);
    let stored = service.snapshot(&ctx).unwrap().input.course_aliases;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].course_id, "c2");
    drop(directory);
}
