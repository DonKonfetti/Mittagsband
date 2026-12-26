use super::*;
use crate::{
    application::{
        decode_operations,
        tests::{Exact, setup},
    },
    domain::JsonValue,
    json_value,
    store::encode_backup,
};
use std::fs;

struct Fixture {
    dir: tempfile::TempDir,
    app: Service,
    now: Snapshot,
}

impl Fixture {
    fn new() -> Self {
        let (dir, app, now) = setup();
        let mut fixture = Self { dir, app, now };
        fixture.now = fixture
            .app
            .allocate_with_backend(&Context::background(), &fixture.now, "p1", 5, &Exact)
            .unwrap();
        fixture
    }
    fn base(&self) -> String {
        revision(&self.stored()).unwrap()
    }
    fn stored(&self) -> Snapshot {
        self.app.read_only(&Context::background()).unwrap()
    }
    /// Checks on the way that planning writes nothing.
    fn plan(&self, operations: JsonValue) -> Plan {
        let operations = decode_operations(&operations).unwrap();
        let before = (self.stored(), self.files());
        let ctx = Context::background();
        let plan = self.app.plan_changes(&ctx, &self.base(), &operations);
        assert_eq!((self.stored(), self.files()), before);
        plan.unwrap()
    }
    fn import(&self, data: &JsonValue, strict: bool) -> Result<Plan> {
        let data = data.to_string();
        let ctx = Context::background();
        (self.app).plan_import(&ctx, &self.base(), data.as_bytes(), strict)
    }
    fn restore(&self, backup: &Snapshot) -> Plan {
        let ctx = Context::background();
        let mut bytes = vec![];
        encode_backup(&ctx, &mut bytes, backup).unwrap();
        self.app.plan_restore(&ctx, bytes.as_slice()).unwrap()
    }
    fn apply(&self, plan: &Plan) -> Result<Applied> {
        self.app.apply_plan(&Context::background(), plan)
    }
    fn files(&self) -> Vec<String> {
        let entries = fs::read_dir(self.dir.path()).unwrap();
        let mut names: Vec<_> = entries
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

fn code<T>(result: Result<T>) -> String {
    describe(&result.err().expect("Fehler erwartet")).code
}
fn texts(plan: &Plan, effect: Effect) -> Vec<&str> {
    let list = plan.consequences.iter().filter(|c| c.effect == effect);
    list.map(|c| c.text.as_str()).collect()
}

fn only(plan: &Plan) -> Vec<(Effect, &str)> {
    let list = plan.consequences.iter();
    list.map(|c| (c.effect, c.text.as_str())).collect()
}

#[test]
fn a_plan_is_saved_once_and_reports_final_ids() {
    let f = Fixture::new();
    let plan = f.plan(json_value!([
        {"op": "create_course", "ref": "new:judo", "name": "Judo", "leader": "Frau Gurt"},
        {"op": "set_offer", "ref": "new:judo-di", "course_id": "new:judo", "period_id": "p1",
         "weekday": 2, "conditions": {"max_participants": 5}},
        {"op": "set_wishes", "student_id": "s1", "period_id": "p1", "weekday": 2,
         "offer_ids": ["new:judo-di", "o1"]},
    ]));
    assert!(!plan.is_destructive() && !plan.is_unchanged());
    assert_eq!(plan.losses(), Losses::default());
    assert_eq!(plan.stale_periods(), ["p1"]);
    assert_eq!(
        plan.summary(),
        "Neu: 1 Kurs, 1 Angebot. Geändert: 1 Wunschliste. Veraltet: 1 Verteilung („Herbst“)."
    );
    assert_eq!(
        only(&plan),
        [
            (
                Effect::Stale,
                "„Herbst“: Die Verteilung veraltet und muss neu berechnet werden"
            ),
            (
                Effect::Changed,
                "„Herbst“, Dienstag, Mira Beispiel: 1. „Judo“, 2. „Basketball“; bisher 1. „Basketball“"
            ),
            (Effect::Created, "Kurs „Judo“, Leitung Frau Gurt"),
            (Effect::Created, "„Herbst“, Dienstag: Judo"),
        ]
    );
    let offer = json_value!(
        serde_json::from_str::<JsonValue>(&serde_json::to_string(&plan.consequences[3]).unwrap())
            .unwrap()
    );
    assert_eq!(
        offer,
        json_value!({"effect": "created", "record": "offer", "text": "„Herbst“, Dienstag: Judo",
            "ref": "new:judo-di", "period_id": "p1", "conditions": {"max_participants": 5}})
    );

    let applied = f.apply(&plan).unwrap();
    let names: Vec<_> = applied.created.keys().collect();
    assert_eq!(names, ["new:judo", "new:judo-di"]);
    assert_eq!(applied.revision, Some(f.base()));
    assert_eq!((applied.backup, applied.damaged_file), (None, None));
    let stored = f.stored();
    // The answer may have got lost.
    let again = f.apply(&plan).unwrap();
    assert_eq!(again.revision, applied.revision);
    assert_eq!(again.status, "already_stored");
    assert_eq!(f.stored(), stored);
}

#[test]
fn a_plan_only_fits_the_state_it_was_made_for() {
    let f = Fixture::new();
    let ctx = Context::background();
    let rename =
        |name: &str| json_value!([{"op": "update_student", "student_id": "s1", "last_name": name}]);
    let (first, second) = (f.plan(rename("Erst")), f.plan(rename("Zweit")));
    f.apply(&first).unwrap();
    let error = describe(&f.apply(&second).unwrap_err());
    assert_eq!(error.code, "conflict");
    assert_eq!(error.references["base_revision"], [f.base()]);
    assert_eq!(f.stored().input.students[0].last_name, "Erst");

    let operations = decode_operations(&rename("Dritt")).unwrap();
    let error = f.app.plan_changes(&ctx, "alt", &operations).unwrap_err();
    let error = describe(&error);
    assert_eq!(error.code, "conflict");
    assert_eq!(error.references["base_revision"], [f.base()]);
    let unchanged = f.plan(rename("Erst"));
    assert!(unchanged.is_unchanged());
    assert_eq!(f.apply(&unchanged).unwrap().status, "already_stored");
}

/// Nobody may believe in a backup that does not exist.
#[test]
fn a_state_reached_by_someone_else_is_not_called_saved() {
    let f = Fixture::new();
    let operation = json_value!([{"op": "delete_period", "period_id": "p1"}]);
    let (first, second) = (f.plan(operation.clone()), f.plan(operation));
    let applied = f.apply(&first).unwrap();
    assert_eq!((applied.status, applied.message), ("saved", None));
    let other = f.apply(&second).unwrap();
    assert_eq!(other.status, "already_stored");
    assert!(other.message.unwrap().contains("keine Sicherung"));
    assert_eq!((other.backup, other.revision), (None, applied.revision));
}

#[test]
fn new_students_and_years_are_shown_with_all_values() {
    let f = Fixture::new();
    let plan = f.plan(json_value!([
        {"op": "create_student", "ref": "new:n", "first_name": "Nils", "last_name": "Neu",
         "gender": "male", "set_attributes": {"haus": 2}},
        {"op": "set_student_year", "student_id": "new:n", "start_year": 2026, "grade": 2,
         "home_group": "Eulen", "status": "inactive", "set_attributes": {"basketball": false}},
        {"op": "create_school_year", "start_year": 2027, "source_year": 2026, "students": [
            {"student_id": "s1", "home_group": "Eulen", "set_attributes": {"neu": true},
             "remove_attributes": ["basketball"]}]},
    ]));
    assert_eq!(
        texts(&plan, Effect::Created),
        [
            "Schuljahr 2027/28",
            "Nils Neu, Geschlecht male, Merkmal haus 2; 2026/27: Klasse 2, inaktiv, Stammgruppe „Eulen“, Merkmal basketball false"
        ]
    );
    assert_eq!(
        texts(&plan, Effect::TakenOver),
        [
            "Mira Beispiel in das Schuljahr 2027/28: Klasse 3 → 4, aktiv; Stammgruppe „Koalas“ → „Eulen“; Merkmal neu neu true; ohne Merkmal basketball"
        ]
    );
}

#[test]
fn no_notice_contradicts_a_participation_in_the_same_plan() {
    let f = Fixture::new();
    let year = |status: &str| json_value!({"op": "set_student_year", "student_id": "s1", "start_year": 2026, "status": status});
    let part = |participates: bool| json_value!({"op": "set_participation", "student_id": "s1", "period_id": "p1", "participates": participates});
    let notices = |plan: &Plan| texts(plan, Effect::Notice).len();
    let plan = f.plan(json_value!([year("inactive")]));
    assert_eq!(notices(&plan), 1);
    let plan = f.plan(json_value!([year("inactive"), part(false)]));
    assert_eq!(notices(&plan), 0);
    f.apply(&plan).unwrap();
    assert_eq!(notices(&f.plan(json_value!([year("active")]))), 1);
    let plan = f.plan(json_value!([year("active"), part(true)]));
    assert_eq!(notices(&plan), 0);
}

/// The database refuses such values. That must not come up only after the user has agreed.
#[test]
fn a_backup_that_cannot_be_stored_is_refused_at_once() {
    let f = Fixture::new();
    let mut backup = f.stored();
    let deep = format!("{}1{}", "[".repeat(1001), "]".repeat(1001));
    let deep = crate::domain::parse_json_value(&deep).unwrap();
    backup.input.students[0]
        .attributes
        .insert("tief".into(), deep);
    let ctx = Context::background();
    let mut bytes = vec![];
    encode_backup(&ctx, &mut bytes, &backup).unwrap();
    let error = f.app.plan_restore(&ctx, bytes.as_slice()).unwrap_err();
    assert_eq!(describe(&error).code, "backup_invalid");
    assert!(error.to_string().contains("\"tief\""), "{error}");
}

#[test]
fn losses_need_a_backup_first() {
    let f = Fixture::new();
    let plan = f.plan(json_value!([{"op": "delete_period", "period_id": "p1"}]));
    assert!(plan.is_destructive());
    assert_eq!((plan.losses().periods, plan.losses().wishes), (1, 1));
    assert!(
        plan.summary()
            .starts_with("Verloren: 1 Periode („Herbst“), ")
    );
    assert_eq!(
        only(&plan),
        [(
            Effect::Lost,
            "Periode „Herbst“ entfällt; es entfallen auch Teilnehmer: 1, Veranstaltungstage: 1, Angebote: 1, Wünsche: 1, Zuteilungen: 1, Periodenmittel: 1, Laufnachweise: 1"
        )]
    );
    // Something else is in the place of the directory.
    let before = f.stored();
    let copies = f.dir.path().join("sicherungen");
    fs::write(&copies, "").unwrap();
    assert_eq!(code(f.apply(&plan)), "not_saved");
    assert_eq!(f.stored(), before);
    fs::remove_file(&copies).unwrap();

    let applied = f.apply(&plan).unwrap();
    let copy = std::path::PathBuf::from(applied.backup.unwrap());
    assert!(copy.starts_with(&copies));
    let copy = decode_backup(&Context::background(), fs::File::open(copy).unwrap()).unwrap();
    assert_eq!(copy, before);
    assert!(f.stored().input.periods.is_empty());
    // Back to where we were, which again replaces everything.
    let back = f.restore(&copy);
    assert!(back.is_destructive());
    assert!(back.losses().is_empty());
    assert!(f.apply(&back).unwrap().backup.is_some());
    assert!(f.stored().same_records(&before));
    assert!(f.restore(&copy).is_unchanged());
}

/// Whoever is asked for consent must be able to see what the numbers stand for.
#[test]
fn every_loss_is_named() {
    let f = Fixture::new();
    for (operations, texts) in [
        (
            json_value!([{"op": "delete_school_year", "start_year": 2026}]),
            vec![
                "Schuljahr 2026/27 entfällt; es entfallen auch Schülerangaben: 1, Perioden: 1",
                "Periode „Herbst“ entfällt; es entfallen auch Teilnehmer: 1, Veranstaltungstage: 1, Angebote: 1, Wünsche: 1, Zuteilungen: 1, Periodenmittel: 1, Laufnachweise: 1",
                "Mira Beispiel wird mit allen Angaben gelöscht, weil kein Schuljahr und keine Verteilung den Schüler mehr nennt",
            ],
        ),
        (
            json_value!([{"op": "set_offer", "offer_id": "o1", "conditions": {"grades": [9]}}]),
            vec![
                "„Herbst“, Dienstag, Mira Beispiel: Wunsch 1 Basketball entfällt, Klassenstufe 3 nicht zugelassen; erlaubt: [9]",
            ],
        ),
        (
            json_value!([{"op": "set_offer", "offer_id": "o1", "remove_conditions": ["max_participants"],
                "remove_attribute_conditions": ["basketball"]}]),
            vec![
                r#"„Herbst“, Dienstag: Basketball: Bedingungen {"max_participants":20,"attributes":{"basketball":true}} entfallen"#,
            ],
        ),
        (
            json_value!([{"op": "set_wishes", "student_id": "s1", "period_id": "p1", "weekday": 2, "offer_ids": []}]),
            vec![
                "„Herbst“, Dienstag, Mira Beispiel: Wunsch 1 Basketball entfällt, weil die Wunschliste geleert wird",
            ],
        ),
        (
            json_value!([{"op": "set_participation", "student_id": "s1", "period_id": "p1", "participates": false}]),
            vec![
                "„Herbst“: Mira Beispiel nimmt nicht mehr teil (entfallende Wünsche: 1)",
                "„Herbst“: Teile der Verteilung entfallen (Zuteilungen: 1, Periodenmittel: 1, Laufnachweise: 0)",
            ],
        ),
        (
            json_value!([{"op": "update_period", "period_id": "p1", "weekdays": [3]}]),
            vec![
                "„Herbst“: Dienstag ist kein Veranstaltungstag mehr",
                "„Herbst“, Dienstag: Angebot Basketball entfällt",
                "„Herbst“, Dienstag, Mira Beispiel: Wunsch 1 Basketball entfällt, weil das Angebot entfällt",
                "„Herbst“: Teile der Verteilung entfallen (Zuteilungen: 1, Periodenmittel: 1, Laufnachweise: 0)",
            ],
        ),
        (
            json_value!([{"op": "remove_course_from_period", "course_id": "c1", "period_id": "p1"}]),
            vec![
                "„Herbst“, Dienstag: Angebot Basketball entfällt",
                "Kurs „Basketball“ entfällt ganz",
                "„Herbst“, Dienstag, Mira Beispiel: Wunsch 1 Basketball entfällt, weil das Angebot entfällt",
                "„Herbst“: Teile der Verteilung entfallen (Zuteilungen: 1, Periodenmittel: 1, Laufnachweise: 0)",
            ],
        ),
        (
            json_value!([
                {"op": "update_course", "course_id": "c1", "leader": ""},
                {"op": "set_student_year", "student_id": "s1", "start_year": 2026, "home_group": ""},
                {"op": "update_student", "student_id": "s1", "remove_attributes": ["haus"]},
            ]),
            vec![
                "Kurs „Basketball“: Leitung \"Beispielleitung\" entfällt",
                "Mira Beispiel, Schuljahr 2026/27: Stammgruppe \"Koalas\" entfällt",
                "Mira Beispiel: Merkmal haus 1 entfällt",
            ],
        ),
    ] {
        let plan = f.plan(operations.clone());
        assert!(plan.is_destructive(), "{operations}");
        assert!(plan.summary().starts_with("Verloren: "), "{operations}");
        let mut found = self::texts(&plan, Effect::Lost);
        let mut expected = texts;
        found.sort_unstable();
        expected.sort_unstable();
        assert_eq!(found, expected, "{operations}");
        // The summary also appears where names have no business.
        for name in ["Mira", "Beispielleitung", "Koalas"] {
            assert!(!plan.summary().contains(name), "{}", plan.summary());
        }
    }
}

#[test]
fn a_new_year_names_who_and_what_was_taken_over() {
    let f = Fixture::new();
    let mut input = f.stored().input;
    for (id, grade, status) in [
        ("zehn", 10, crate::model::StudentStatus::Active),
        ("weg", 5, crate::model::StudentStatus::Departed),
        ("pause", 5, crate::model::StudentStatus::Inactive),
    ] {
        let (mut student, mut year) = (input.students[0].clone(), input.student_years[0].clone());
        (student.id, student.last_name) = (id.into(), id.into());
        (year.student_id, year.grade, year.status) = (id.into(), grade, status);
        input.students.push(student);
        input.student_years.push(year);
    }
    let ctx = Context::background();
    let review = f.app.prepare_change(&ctx, &f.stored(), input).unwrap();
    f.app.commit(&ctx, &review).unwrap();
    let plan = f.plan(json_value!([
        {"op": "create_school_year", "start_year": 2027, "source_year": 2026},
        {"op": "create_period", "ref": "new:p", "name": "Herbst 27", "start": "2027-09-01",
         "end": "2027-12-31", "source_period_id": "p1",
         "offers": [{"source_offer_id": "o1", "ref": "new:o"}]},
        {"op": "set_wishes", "student_id": "s1", "period_id": "new:p", "weekday": 2,
         "offer_ids": ["new:o"]},
    ]));
    assert_eq!(
        plan.summary(),
        "Neu: 1 Schuljahr (2027/28), 1 Periode („Herbst 27“), 1 Wunschliste. Übernommen: 1 Schüler, 1 Angebot. Ausgelassen: 3 Schüler."
    );
    assert_eq!(
        only(&plan),
        [
            (
                Effect::LeftOut,
                "Mira pause (bisher Klasse 5) kommt nicht in das Schuljahr 2027/28: inaktiv"
            ),
            (
                Effect::LeftOut,
                "Mira zehn (bisher Klasse 10) kommt nicht in das Schuljahr 2027/28: wäre über Klasse 10 hinaus"
            ),
            (
                Effect::LeftOut,
                "Mira weg (bisher Klasse 5) kommt nicht in das Schuljahr 2027/28: ausgeschieden"
            ),
            (
                Effect::TakenOver,
                "Mira Beispiel in das Schuljahr 2027/28: Klasse 3 → 4, aktiv"
            ),
            (Effect::TakenOver, "„Herbst 27“, Dienstag: Basketball"),
            (
                Effect::Created,
                "„Herbst 27“, Dienstag, Mira Beispiel: 1. „Basketball“"
            ),
            (Effect::Created, "Schuljahr 2027/28"),
            (
                Effect::Created,
                "Periode „Herbst 27“ im Schuljahr 2027/28, 2027-09-01 bis 2027-12-31 (Tage: Dienstag; Wünsche je Tag: 2; Punkte: 1, 1/2; Teilnehmer: 1)"
            ),
        ]
    );
    let applied = f.apply(&plan).unwrap();
    let stored = f.stored();
    let offer = &applied.created["new:o"];
    assert!(stored.input.wishes.iter().any(|w| w.offer_id == *offer));
}

#[test]
fn consequences_come_in_pages_of_the_same_plan() {
    let f = Fixture::new();
    let plan = f.plan(json_value!([{"op": "update_period", "period_id": "p1", "weekdays": [3]}]));
    let first = plan.consequences(None, None, Some(2)).unwrap();
    assert_eq!(
        (first.total, first.items.len()),
        (plan.consequences.len(), 2)
    );
    let cursor = first.next_cursor.unwrap();
    let rest = plan.consequences(None, Some(&cursor), None).unwrap();
    assert_eq!(rest.items.len(), plan.consequences.len() - 2);
    assert!(rest.next_cursor.is_none());
    let lost = plan.consequences(Some(Effect::Lost), None, None).unwrap();
    assert_eq!(lost.total, plan.counts()[&Effect::Lost]);
    for (plan, effect) in [
        (&plan, Some(Effect::Lost)),
        (
            &f.plan(json_value!([{"op": "update_period", "period_id": "p1", "weekdays": [3]}])),
            None,
        ),
    ] {
        assert_eq!(
            code(plan.consequences(effect, Some(&cursor), None)),
            "invalid"
        );
    }
}

#[test]
fn an_import_shows_what_it_changes_and_what_it_cannot_use() {
    let f = Fixture::new();
    let mut data = serde_json::to_value(&f.stored().input).unwrap();
    data["students"][0]["attributes"] = serde_json::json!({"neu": 1});
    data["wishes"] = serde_json::json!([]);
    let json =
        |value: &serde_json::Value| crate::domain::parse_json_value(&value.to_string()).unwrap();
    let plan = f.import(&json(&data), true).unwrap();
    assert!(plan.is_destructive());
    assert_eq!(
        texts(&plan, Effect::Lost),
        ["Mira Beispiel: Merkmal haus 1 entfällt"]
    );
    assert_eq!(
        texts(&plan, Effect::Changed),
        ["Mira Beispiel: Merkmal neu neu 1"]
    );
    f.apply(&plan).unwrap();

    // A wish that is not allowed.
    data["student_years"][0]["attributes"]["basketball"] = false.into();
    data["wishes"] =
        serde_json::json!([{"student_id": "s1", "offer_id": "o1", "day_id": "d1", "priority": 1}]);
    assert_eq!(code(f.import(&json(&data), true)), "invalid");
    let plan = f.import(&json(&data), false).unwrap();
    // It is stored as well, so it is both lost and rejected.
    assert_eq!(
        texts(&plan, Effect::Rejected),
        [
            "„Herbst“, Dienstag, Mira Beispiel: Wunsch 1 Basketball wird nicht übernommen, Schülerattribut \"basketball\" erfüllt die Teilnahmebedingung nicht; erwartet: true"
        ]
    );
    assert_eq!(
        texts(&plan, Effect::Lost),
        [
            "„Herbst“, Dienstag, Mira Beispiel: Wunsch 1 Basketball entfällt, Schülerattribut \"basketball\" erfüllt die Teilnahmebedingung nicht; erwartet: true"
        ]
    );
    // The same wish for someone who had none.
    data["students"][0]["id"] = "s9".into();
    data["student_years"][0]["student_id"] = "s9".into();
    data["participations"][0]["student_id"] = "s9".into();
    data["wishes"][0]["student_id"] = "s9".into();
    let plan = f.import(&json(&data), false).unwrap();
    assert!(!plan.is_destructive());
    assert_eq!(
        plan.summary(),
        "Neu: 1 Schüler, 1 Teilnahme. Unzulässig und nicht übernommen: 1 Wunsch. Veraltet: 1 Verteilung („Herbst“)."
    );
    let rejected = plan
        .consequences(Some(Effect::Rejected), None, None)
        .unwrap();
    // The ID is not stored yet.
    assert_eq!(rejected.items[0].ids.student_id, None);

    let ctx = Context::background();
    for wrong in ["", "[]", "{\"schema_version\": 1, \"studnets\": []}"] {
        let error = f
            .app
            .plan_import(&ctx, &f.base(), wrong.as_bytes(), true)
            .unwrap_err();
        assert_eq!(describe(&error).code, "invalid", "{wrong}: {error:#}");
    }
}

#[test]
fn an_import_names_a_period_in_another_year_but_moves_no_day() {
    let f = Fixture::new();
    let prepared = json_value!({"schema_version": 1, "school_years": [{"start_year": 2027}],
        "student_years": [{"start_year": 2027, "student_id": "s1", "grade": 4, "status": "active",
            "attributes": {"basketball": true}}],
        "days": [{"id": "empty", "period_id": "p1", "weekday": 5}]});
    f.apply(&f.import(&prepared, true).unwrap()).unwrap();
    let before = f.stored();
    // Wishes and results belong to the weekday they were made for.
    for (id, weekday) in [("empty", 4), ("d1", 3)] {
        let day = json_value!({"schema_version": 1, "days": [{"id": id, "period_id": "p1", "weekday": weekday}]});
        let error = f.import(&day, false).unwrap_err();
        assert_eq!(describe(&error).code, "invalid");
        assert!(error.to_string().contains("festen Wochentag"), "{error}");
    }
    assert_eq!(f.stored(), before);

    let period = json_value!({"schema_version": 1, "periods": [{"id": "p1", "start_year": 2027,
        "name": "Herbst", "start": "2027-09-01", "end": "2027-12-31", "max_wishes": 2,
        "scores": ["1", "1/2"]}]});
    let plan = f.import(&period, true).unwrap();
    assert_eq!(
        texts(&plan, Effect::Changed),
        [
            "Periode „Herbst“: Schuljahr 2026/27 → 2027/28; Beginn 2026-09-01 → 2027-09-01; Ende 2026-12-31 → 2027-12-31"
        ]
    );
}

#[test]
fn an_import_of_only_unusable_wishes_says_why() {
    let f = Fixture::new();
    let data = json_value!({"schema_version": 1, "wishes": [
        {"student_id": "s1", "day_id": "d1", "offer_id": "fehlt", "priority": 1}]});
    let plan = f.import(&data, false).unwrap();
    assert!(plan.is_unchanged());
    assert_eq!(
        plan.summary(),
        "Nichts zu speichern: 1 Wunsch ist unzulässig, alles andere steht schon in der Planung."
    );
    assert_eq!(texts(&plan, Effect::Rejected).len(), 1);
}

/// Equal numbers before and after do not mean that nothing changes.
#[test]
fn a_backup_names_everything_it_replaces() {
    let f = Fixture::new();
    let now = f.stored();
    type Alter = fn(&mut Snapshot);
    let cases: [(Alter, Effect, &str); 17] = [
        (
            |s| s.input.students[0].first_name = "Mara".into(),
            Effect::Changed,
            "Mara Beispiel: Vorname „Mira“ → „Mara“",
        ),
        (
            |s| s.input.students[0].gender = "male".into(),
            Effect::Changed,
            "Mira Beispiel: Geschlecht female → male",
        ),
        (
            |s| s.input.student_years[0].grade = 4,
            Effect::Changed,
            "Mira Beispiel, Schuljahr 2026/27: Klasse 3 → 4",
        ),
        (
            |s| s.input.student_years[0].home_group = "Eulen".into(),
            Effect::Changed,
            "Mira Beispiel, Schuljahr 2026/27: Stammgruppe „Koalas“ → „Eulen“",
        ),
        (
            |s| s.input.periods[0].name = "Winter".into(),
            Effect::Changed,
            "Periode „Herbst“: Name „Herbst“ → „Winter“",
        ),
        (
            |s| s.input.days[0].weekday = 3,
            Effect::Changed,
            "Veranstaltungstag „Herbst“, Dienstag → „Herbst“, Mittwoch",
        ),
        (
            |s| s.input.courses[0].leader = "Neu".into(),
            Effect::Changed,
            "Kurs „Basketball“: Leitung „Beispielleitung“ → „Neu“",
        ),
        (
            |s| s.input.offers[0].variant = "Spät".into(),
            Effect::Changed,
            "„Herbst“, Dienstag: Basketball (Spät): Variante neu „Spät“",
        ),
        (
            |s| s.input.wishes.clear(),
            Effect::Lost,
            "„Herbst“, Dienstag, Mira Beispiel: Wunsch 1 Basketball entfällt, weil er in der Sicherung fehlt",
        ),
        (
            |s| {
                s.input.participations.clear();
                s.input.wishes.clear();
            },
            Effect::Lost,
            "„Herbst“: Mira Beispiel nimmt nicht mehr teil (entfallende Wünsche: 1)",
        ),
        (
            |s| {
                s.allocations.clear();
                s.period_results.clear();
            },
            Effect::Lost,
            "„Herbst“: Teile der Verteilung entfallen (Zuteilungen: 1, Periodenmittel: 1, Laufnachweise: 0)",
        ),
        (
            |s| {
                s.allocations.clear();
                s.period_results.clear();
                s.allocation_runs.clear();
            },
            Effect::Lost,
            "„Herbst“: Teile der Verteilung entfallen (Zuteilungen: 1, Periodenmittel: 1, Laufnachweise: 1)",
        ),
        (
            |s| s.input.wishes[0].priority = 2,
            Effect::Changed,
            "„Herbst“, Dienstag, Mira Beispiel: 2. „Basketball“; bisher 1. „Basketball“",
        ),
        (
            |s| {
                let mut other = s.input.periods[0].clone();
                (other.id, other.name) = ("p2".into(), "Winter".into());
                s.input.periods.push(other);
                let mut day = s.input.days[0].clone();
                (day.id, day.period_id) = ("d2".into(), "p2".into());
                s.input.days.push(day);
                s.input.offers[0].day_id = "d2".into();
            },
            Effect::Changed,
            "„Winter“, Dienstag: Basketball: Periode „Herbst“ → „Winter“",
        ),
        (
            |s| s.allocation_runs[0].result_state = "stale".into(),
            Effect::Stale,
            "„Herbst“: Die Verteilung veraltet und muss neu berechnet werden",
        ),
        (
            |s| s.allocations[0].score = crate::domain::Score::new("1/2").unwrap(),
            Effect::Changed,
            "„Herbst“: Die Verteilung der Sicherung ersetzt die jetzige",
        ),
        (
            |s| *s = Snapshot::default(),
            Effect::Lost,
            "Mira Beispiel wird mit allen Angaben gelöscht, weil der Schüler in der Sicherung fehlt",
        ),
    ];
    for (alter, effect, text) in cases {
        let mut other = now.clone();
        alter(&mut other);
        let change = PreparedChange::replacement(&now, &other).unwrap();
        let review = Review::new(&now, change);
        let list = consequences::list(&review, Origin::Backup);
        let found = list.iter().any(|c| c.effect == effect && c.text == text);
        assert!(found, "{text}: {list:#?}");
    }
    let mut renamed = now.clone();
    renamed.input.students[0].first_name = "Mara".into();
    let plan = f.restore(&renamed);
    assert!(plan.is_destructive() && plan.losses().is_empty());
    assert_eq!(plan.counts(), BTreeMap::from([(Effect::Changed, 1)]));
    let mut alias = now.clone();
    let mut course = alias.input.courses[0].clone();
    (course.id, course.name) = ("c2".into(), "Schach".into());
    alias.input.courses.push(course);
    let mut before = alias.clone();
    for (snapshot, course) in [(&mut before, "c1"), (&mut alias, "c2")] {
        let (id, course_id) = ("alt".into(), course.into());
        snapshot.input.course_aliases = vec![crate::domain::CourseAlias { id, course_id }];
    }
    let change = PreparedChange::replacement(&before, &alias).unwrap();
    let list = consequences::list(&Review::new(&before, change), Origin::Backup);
    assert_eq!(list.len(), 1);
    assert_eq!(
        list[0].text,
        "Weitere Kennung alt: Kurs „Basketball“ → „Schach“"
    );
    // And back from nothing.
    let empty = Snapshot::default();
    let review = Review::new(&empty, PreparedChange::replacement(&empty, &now).unwrap());
    let list = consequences::list(&review, Origin::Backup);
    let created = list.iter().filter(|c| c.effect == Effect::Created);
    let created: Vec<_> = created.map(|c| c.text.as_str()).collect();
    for start in [
        "„Herbst“: Die Verteilung kommt aus der Sicherung; Zustand gültig; Ergebnis nachweislich bestmöglich; ",
        "„Herbst“, Mira Beispiel: Dienstag „Basketball“ (Wunsch 1, Punkte 1); Periodenmittel 1; Historie keine mit Gewicht 0",
    ] {
        let found = created.iter().any(|text| text.starts_with(start));
        assert!(found, "{start}: {created:#?}");
    }
}

#[test]
fn a_backup_fills_an_empty_or_missing_plan_and_saves_a_damaged_one() {
    let ctx = Context::background();
    let backup = Fixture::new().stored();
    let dir = tempfile::tempdir().unwrap();
    let app = Service::new(dir.path(), None);
    let f = Fixture {
        dir,
        app,
        now: Snapshot::default(),
    };
    let missing = f.restore(&backup);
    assert!(f.files().is_empty());
    let names = |plan: &Plan| {
        let students = plan.consequences.iter().filter(|c| c.record == "student");
        students
            .map(|c| (c.effect, c.text.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&missing).len(), backup.input.students.len());
    assert!(!missing.is_destructive() && missing.replacement().unwrap().before.is_none());
    let (created, empty) = f.app.create_plan(&ctx).unwrap();
    assert!(created && empty == Some(f.base()));
    assert_eq!(f.app.create_plan(&ctx).unwrap(), (false, empty));
    // An empty plan has appeared in the meantime.
    assert_eq!(code(f.apply(&missing)), "conflict");
    let plan = f.restore(&backup);
    assert!(!plan.is_destructive());
    let applied = f.apply(&plan).unwrap();
    assert_eq!((applied.revision, applied.backup), (Some(f.base()), None));

    let database = f.app.active_path().unwrap();
    fs::write(
        &database,
        "kein SQLite, aber lang genug für einen Dateikopf",
    )
    .unwrap();
    assert_eq!(code(f.app.create_plan(&ctx)), "database_damaged");
    let plan = f.restore(&backup);
    assert!(plan.is_destructive() && plan.losses().is_empty());
    assert_eq!(names(&plan), names(&missing));
    let applied = f.apply(&plan).unwrap();
    assert_eq!(applied.damaged_file, Some(database.display().to_string()));
    assert!(database.exists());
    assert!(f.stored().same_records(&backup));

    for (wrong, expected) in [("{}", "backup_invalid"), ("", "backup_invalid")] {
        let error = f.app.plan_restore(&ctx, wrong.as_bytes());
        assert_eq!(code(error), expected);
    }
}

/// While another program saves, nobody may claim that something was stored.
#[test]
fn a_locked_plan_stays_as_it_is() {
    let f = Fixture::new();
    let plan = f.plan(json_value!([{"op": "delete_period", "period_id": "p1"}]));
    let before = f.stored();
    let other = rusqlite::Connection::open(f.app.active_path().unwrap()).unwrap();
    // Reading is still possible.
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let ctx = Context::background().with_timeout(Duration::from_millis(300));
    let code = code(f.app.apply_plan(&ctx, &plan));
    assert!(
        ["time_limit", "database_in_use"].contains(&code.as_str()),
        "{code}"
    );
    // Another program may have put its own file there, so no backup is ever deleted.
    let copies = fs::read_dir(f.dir.path().join("sicherungen")).unwrap();
    assert_eq!(copies.count(), 1);
    drop(other);
    assert_eq!(f.stored(), before);
    f.apply(&plan).unwrap();
}

/// What looks the same in a sentence has to be told apart in another way.
#[test]
fn different_values_never_look_the_same() {
    let f = Fixture::new();
    let mut now = f.stored();
    let long = "x".repeat(100);
    now.input.courses[0].leader = format!("{long}a");
    let nested = |end: &str| json_value!({"notiz": format!("{long}{end}")});
    let attributes = &mut now.input.students[0].attributes;
    attributes.insert("akte".into(), nested("a"));
    let mut twin = now.input.offers[0].clone();
    twin.id = "zwilling".into();
    now.input.offers.push(twin);
    let mut other = now.input.periods[0].clone();
    other.id = "p0".into();
    (other.start_year, other.start, other.end) = (2025, "2025-09-01".into(), "2025-12-01".into());
    now.input.periods.push(other);

    let mut next = now.clone();
    next.input.courses[0].leader = format!("{long}b");
    let attributes = &mut next.input.students[0].attributes;
    attributes.insert("akte".into(), nested("b"));
    next.input.wishes[0].offer_id = "zwilling".into();
    next.input.periods[0].max_wishes += 1;
    let change = PreparedChange::replacement(&now, &next).unwrap();
    let list = consequences::list(&Review::new(&now, change), Origin::Backup);
    let changed = list.iter().filter(|c| c.effect == Effect::Changed);
    let changed: Vec<_> = changed.map(|c| c.text.as_str()).collect();
    let x = "x".repeat(15);
    for expected in [
        format!("Leitung „…{x}a“ → „…{x}b“"),
        format!("Merkmal akte …{x}a"),
        "1. „Basketball“ [Kennung zwilling]; bisher 1. „Basketball“ [Kennung o1]".into(),
        format!("Periode „Herbst“ (ab {})", now.input.periods[0].start),
    ] {
        let found = changed.iter().any(|text| text.contains(&expected));
        assert!(found, "{expected}: {changed:#?}");
    }

    let mut spaces = now.clone();
    spaces.input.courses[0].leader = "A  B".into();
    let mut single = now.clone();
    single.input.courses[0].leader = "A B".into();
    let change = PreparedChange::replacement(&spaces, &single).unwrap();
    let list = consequences::list(&Review::new(&spaces, change), Origin::Backup);
    assert_eq!(list[0].text, "Kurs „Basketball“: Leitung „A  B“ → „A B“");
}

#[test]
fn a_new_period_names_who_is_missing() {
    let f = Fixture::new();
    let now = f.stored();
    let mut next = now.clone();
    let mut period = now.input.periods[0].clone();
    (period.id, period.name) = ("p2".into(), "Winter".into());
    next.input.periods.push(period);
    let [mut away, mut idle] = [0, 0].map(|i| now.input.students[i].clone());
    (away.id, away.first_name) = ("away".into(), "Ada".into());
    (idle.id, idle.first_name) = ("idle".into(), "Ida".into());
    for (student, status) in [
        (&away, model::StudentStatus::Active),
        (&idle, model::StudentStatus::Inactive),
    ] {
        let mut year = now.input.student_years[0].clone();
        year.student_id.clone_from(&student.id);
        year.status = status;
        next.input.student_years.push(year);
    }
    next.input.students.extend([away, idle]);
    let notices = |next: &Snapshot| {
        let change = PreparedChange::replacement(&now, next).unwrap();
        let list = consequences::list(&Review::new(&now, change), Origin::Backup);
        let list = list.into_iter().filter(|c| c.effect == Effect::Notice);
        list.map(|c| c.text)
            .filter(|text| text.starts_with("„Winter“"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        notices(&next),
        ["„Winter“: Niemand nimmt teil, auch keiner der aktiven Schüler des Schuljahres (2)"]
    );
    let mut participation = now.input.participations[0].clone();
    participation.period_id = "p2".into();
    next.input.participations.push(participation.clone());
    participation.student_id = "idle".into();
    next.input.participations.push(participation);
    assert_eq!(
        notices(&next),
        [
            "„Winter“: Ada Beispiel nimmt nicht teil",
            "„Winter“: Ida Beispiel nimmt teil, Status inaktiv"
        ]
    );
}

#[test]
fn a_backup_names_every_changed_seat() {
    let f = Fixture::new();
    let now = f.stored();
    let score = |text: &str| crate::domain::Score::new(text).unwrap();
    let list = |alter: &dyn Fn(&mut Snapshot)| {
        let mut other = now.clone();
        let mut chess = other.input.courses[0].clone();
        (chess.id, chess.name) = ("c2".into(), "Schach".into());
        other.input.courses.push(chess);
        let mut offer = other.input.offers[0].clone();
        (offer.id, offer.course_id) = ("o2".into(), "c2".into());
        other.input.offers.push(offer);
        let before = other.clone();
        alter(&mut other);
        let change = PreparedChange::replacement(&before, &other).unwrap();
        let list = consequences::list(&Review::new(&before, change), Origin::Backup);
        let list = list.into_iter().filter(|c| c.effect != Effect::Notice);
        list.map(|c| (c.effect, c.record, c.text))
            .collect::<Vec<_>>()
    };
    let mean = score("1/2");
    let changed = list(&|s| {
        let seat = &mut s.allocations[0];
        (seat.offer_id, seat.priority, seat.score) = ("o2".into(), None, score("0"));
        s.period_results[0].score = mean.clone();
        s.allocation_runs[0].value.total_score = score("0");
    });
    assert_eq!(
        changed,
        [
            (
                Effect::Changed,
                "result",
                "„Herbst“: Die Verteilung der Sicherung ersetzt die jetzige; Gesamtpunktzahl 1 → 0".into()
            ),
            (
                Effect::Changed,
                "allocation",
                "„Herbst“, Mira Beispiel: Dienstag „Basketball“ (Wunsch 1, Punkte 1) → „Schach“ (kein Wunsch, Punkte 0); Periodenmittel 1 → 1/2".into()
            ),
        ]
    );
    let lost = list(&|s| {
        s.allocations.clear();
        s.period_results.clear();
        s.allocation_runs.clear();
    });
    let lost: Vec<_> = lost
        .iter()
        .map(|(e, _, text)| (*e, text.as_str()))
        .collect();
    assert_eq!(lost.len(), 2);
    assert_eq!(lost[0].0, Effect::Lost);
    assert!(
        lost[0]
            .1
            .contains("(Zuteilungen: 1, Periodenmittel: 1, Laufnachweise: 1)")
    );
    assert_eq!(lost[1].0, Effect::Lost);
    assert!(lost[1].1.starts_with(
        "„Herbst“, Mira Beispiel: Dienstag „Basketball“ (Wunsch 1, Punkte 1) entfällt; Periodenmittel 1 entfällt"
    ));
}

#[test]
fn single_values_are_counted_even_if_listed_together() {
    let f = Fixture::new();
    f.apply(&f.plan(json_value!([
        {"op": "update_student", "student_id": "s1", "set_attributes": {"a": 1, "b": 2}}
    ])))
    .unwrap();
    let plan = f.plan(json_value!([
        {"op": "update_student", "student_id": "s1", "remove_attributes": ["a", "b"]}
    ]));
    assert_eq!(plan.losses().values, 2);
    assert!(
        plan.summary().starts_with("Verloren: 2 Angaben."),
        "{}",
        plan.summary()
    );
    assert_eq!(texts(&plan, Effect::Lost).len(), 1);
}

#[test]
fn names_that_only_look_alike_carry_an_id() {
    let f = Fixture::new();
    let mut now = f.stored();
    for (id, name, variant) in [("k1", "Kunst", "AG"), ("k2", "Kunst (AG)", "")] {
        let mut course = now.input.courses[0].clone();
        (course.id, course.name) = (id.into(), name.into());
        now.input.courses.push(course);
        let mut offer = now.input.offers[0].clone();
        (offer.id, offer.course_id) = (format!("o-{id}"), id.into());
        offer.variant = variant.into();
        now.input.offers.push(offer);
    }
    now.input.wishes[0].offer_id = "o-k1".into();
    let mut next = now.clone();
    next.input.wishes[0].offer_id = "o-k2".into();
    let mut twin = now.input.students[0].clone();
    twin.id = "s2".into();
    next.input.students.push(twin);
    let change = PreparedChange::replacement(&now, &next).unwrap();
    let list = consequences::list(&Review::new(&now, change), Origin::Backup);
    let text = "„Herbst“, Dienstag, Mira Beispiel [Kennung s1]: 1. „Kunst (AG)“ [Kennung o-k2]; bisher 1. „Kunst (AG)“ [Kennung o-k1]";
    assert!(list.iter().any(|c| c.text == text), "{list:#?}");
}

#[test]
fn a_takeover_keeps_the_source_it_was_made_from() {
    let f = Fixture::new();
    let plan = f.plan(json_value!([
        {"op": "create_school_year", "start_year": 2027, "source_year": 2026},
        {"op": "set_student_year", "student_id": "s1", "start_year": 2026, "grade": 7,
         "home_group": "Eulen"},
    ]));
    assert_eq!(
        texts(&plan, Effect::TakenOver),
        ["Mira Beispiel in das Schuljahr 2027/28: Klasse 3 → 4, aktiv"]
    );
    assert_eq!(
        texts(&plan, Effect::Changed),
        ["Mira Beispiel, Schuljahr 2026/27: Klasse 3 → 7; Stammgruppe „Koalas“ → „Eulen“"]
    );
}

/// A busy lock leaves the plan usable, and a state that is already there is no conflict.
#[test]
fn a_restore_tells_a_lock_from_a_conflict() {
    let ctx = Context::background();
    let f = Fixture::new();
    let mut backup = f.stored();
    backup.input.students[0].first_name = "Mara".into();
    let plan = f.restore(&backup);
    let lock = crate::application::acquire_allocation_lock(&f.app.db_path).unwrap();
    let files = f.files();
    assert_eq!(code(f.apply(&plan)), "database_in_use");
    // No useless copy.
    assert_eq!(f.files(), files);
    drop(lock);
    assert_eq!(f.apply(&plan).unwrap().status, "saved");

    let dir = tempfile::tempdir().unwrap();
    let app = Service::new(dir.path(), None);
    let f = Fixture {
        dir,
        app,
        now: Snapshot::default(),
    };
    let plans = [f.restore(&backup), f.restore(&backup)];
    let lock = crate::application::acquire_creation_lock(&f.app.db_path).unwrap();
    assert_eq!(code(f.apply(&plans[0])), "database_in_use");
    drop(lock);
    assert_eq!(f.apply(&plans[0]).unwrap().status, "saved");
    let again = f.apply(&plans[1]).unwrap();
    assert_eq!((again.status, again.backup), ("already_stored", None));
    assert_eq!(again.revision, Some(f.base()));
    assert!(f.app.read_only(&ctx).unwrap().same_records(&backup));
}

/// Names, order and priorities before and after come from the state they belong to.
#[test]
fn a_backup_describes_each_side_as_it_is_stored() {
    let f = Fixture::new();
    let mut now = f.stored();
    let mut course = now.input.courses[0].clone();
    (course.id, course.name) = ("c2".into(), "Schach".into());
    now.input.courses.push(course);
    let mut offer = now.input.offers[0].clone();
    (offer.id, offer.course_id) = ("o2".into(), "c2".into());
    now.input.offers.push(offer);
    let mut second = now.input.wishes[0].clone();
    (second.offer_id, second.priority) = ("o2".into(), 2);
    now.input.wishes.push(second);
    let lists = |alter: &dyn Fn(&mut Snapshot)| {
        let mut other = now.clone();
        alter(&mut other);
        let change = PreparedChange::replacement(&now, &other).unwrap();
        let review = Review::new(&now, change);
        let list = consequences::list(&review, Origin::Backup);
        let list = list.into_iter();
        let list = list.filter(|c| ["wish_list", "allocation"].contains(&c.record));
        let texts: Vec<_> = list.map(|c| (c.effect, c.text)).collect();
        (texts, review.losses())
    };
    let start = "„Herbst“, Dienstag, Mira Beispiel";
    // A gap stays, or the second wish moves up.
    let (gap, _) = lists(&|s| {
        s.input.wishes.remove(0);
    });
    assert_eq!(gap, []);
    let (moved, _) = lists(&|s| {
        s.input.wishes.remove(0);
        s.input.wishes[0].priority = 1;
    });
    let text = format!("{start}: 1. „Schach“; bisher 1. „Basketball“, 2. „Schach“");
    assert_eq!(moved, [(Effect::Changed, text)]);
    // One course has the name of two.
    let (comma, _) = lists(&|s| {
        s.input.wishes.pop();
        s.input.wishes[0].offer_id = "o2".into();
        s.input.courses[1].name = "Basketball, Schach".into();
        s.allocations[0].offer_id = "o2".into();
    });
    assert_eq!(
        comma,
        [
            (
                Effect::Changed,
                format!("{start}: 1. „Basketball, Schach“; bisher 1. „Basketball“, 2. „Schach“")
            ),
            (
                Effect::Changed,
                "„Herbst“, Mira Beispiel: Dienstag „Basketball“ (Wunsch 1, Punkte 1) → „Basketball, Schach“ (Wunsch 1, Punkte 1)".into()
            ),
        ]
    );
    // Renamed and replaced at once.
    let (renamed, _) = lists(&|s| {
        s.input.courses[0].name = "Brettspiele".into();
        s.input.wishes.remove(0);
        s.input.wishes[0].priority = 1;
        s.allocations[0].offer_id = "o2".into();
    });
    let texts: Vec<_> = renamed.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(texts.len(), 2);
    assert!(
        texts
            .iter()
            .all(|t| t.contains("„Basketball“") && !t.contains("Brettspiele"))
    );
    // Renaming alone changes neither wishes nor seats.
    let (name, _) = lists(&|s| s.input.courses[0].name = "Brettspiele".into());
    assert_eq!(name, []);
    let (history, losses) = lists(&|s| s.allocation_runs[0].history.clear());
    assert_eq!(history.len(), 1);
    assert_eq!((history[0].0, losses.values), (Effect::Lost, 1));
}

#[test]
fn a_takeover_names_values_that_nobody_can_look_up() {
    let f = Fixture::new();
    let group = |name: &str| {
        json_value!({"op": "set_student_year", "student_id": "s1", "start_year": 2026,
            "home_group": name})
    };
    let plan = f.plan(json_value!([
        group("Eulen Neu"),
        {"op": "create_school_year", "start_year": 2027, "source_year": 2026},
        group("Koalas"),
    ]));
    assert_eq!(
        texts(&plan, Effect::TakenOver),
        [
            "Mira Beispiel in das Schuljahr 2027/28: Klasse 3 → 4, aktiv; damit gilt: Klasse 4, aktiv, Stammgruppe „Eulen Neu“, Merkmal basketball true"
        ]
    );
}

#[test]
fn a_long_value_hides_no_other_lost_attribute() {
    let f = Fixture::new();
    let long = "x".repeat(200);
    f.apply(&f.plan(json_value!([
        {"op": "update_student", "student_id": "s1", "set_attributes": {"ag": long, "z": false}}
    ])))
    .unwrap();
    let plan = f.plan(json_value!([
        {"op": "update_student", "student_id": "s1", "remove_attributes": ["ag", "z"]}
    ]));
    let lost = texts(&plan, Effect::Lost);
    assert_eq!(lost.len(), 1);
    assert!(lost[0].contains("Merkmal ag \"xxx") && lost[0].ends_with("Merkmal z false entfällt"));
}

/// In a backup the same ID can stand for another course or weekday.
#[test]
fn a_backup_shows_what_known_ids_now_stand_for() {
    let f = Fixture::new();
    let mut now = f.stored();
    let mut course = now.input.courses[0].clone();
    (course.id, course.name) = ("c2".into(), "Schach".into());
    now.input.courses.push(course);
    let list = |next: &Snapshot| {
        let change = PreparedChange::replacement(&now, next).unwrap();
        let review = Review::new(&now, change);
        let list = consequences::list(&review, Origin::Backup);
        let list: Vec<_> = list.into_iter().map(|c| (c.effect, c.text)).collect();
        (list, review.losses())
    };
    let has = |list: &[(Effect, String)], effect, text: &str| {
        let found = list.iter().any(|(e, t)| *e == effect && t == text);
        assert!(found, "{text}: {list:#?}");
    };
    let mut other = now.clone();
    other.input.offers[0].course_id = "c2".into();
    let (changes, _) = list(&other);
    has(
        &changes,
        Effect::Changed,
        "„Herbst“, Mira Beispiel: Dienstag „Basketball“ (Wunsch 1, Punkte 1) → „Schach“ (Wunsch 1, Punkte 1)",
    );
    has(
        &changes,
        Effect::Changed,
        "„Herbst“, Dienstag, Mira Beispiel: 1. „Schach“; bisher 1. „Basketball“",
    );

    let mut moved = now.clone();
    moved.input.days[0].weekday = 4;
    moved.input.wishes.clear();
    let (changes, losses) = list(&moved);
    has(
        &changes,
        Effect::Lost,
        "„Herbst“, Dienstag, Mira Beispiel: Wunsch 1 Basketball entfällt, weil er in der Sicherung fehlt",
    );
    let seat = "„Basketball“ (Wunsch 1, Punkte 1)";
    has(
        &changes,
        Effect::Changed,
        &format!("„Herbst“, Mira Beispiel: Platz Dienstag {seat} → Donnerstag {seat}"),
    );
    assert_eq!((losses.wishes, losses.allocations), (1, 0));

    let score = crate::domain::Score::new("1").unwrap();
    now.allocation_runs[0].history[0].mean = Some(score);
    let mut before = now.clone();
    before.allocation_runs[0].history[0].mean = None;
    let change = PreparedChange::replacement(&now, &before).unwrap();
    assert_eq!(change.effects().losses().values, 1);
    let list = consequences::list(&Review::new(&now, change), Origin::Backup);
    let history = list.iter().find(|c| c.record == "allocation").unwrap();
    assert_eq!(history.effect, Effect::Lost);
    assert!(history.text.contains("Historie 1 mit Gewicht 0 → keine"));
}

#[test]
fn offers_left_out_say_where_they_come_from() {
    let f = Fixture::new();
    f.apply(&f.plan(json_value!([
        {"op": "update_period", "period_id": "p1", "weekdays": [2, 4]},
        {"op": "set_offer", "ref": "new:do", "course_id": "c1", "period_id": "p1", "weekday": 4}
    ])))
    .unwrap();
    let input = f.stored().input;
    let thursday = input.offers.iter().find(|o| o.id != "o1").unwrap();
    let variant = |name: &str| json_value!({"op": "set_offer", "offer_id": "o1", "variant": name});
    let copy = |offers: JsonValue| {
        json_value!({"op": "create_period", "ref": "new:p", "name": "Winter",
            "start": "2027-02-01", "end": "2027-06-30", "source_period_id": "p1",
            "offers": offers})
    };
    let left_out = |operations: JsonValue| texts(&f.plan(operations), Effect::LeftOut).join("|");
    let id = thursday.id.as_str();
    assert_eq!(
        left_out(json_value!([copy(
            json_value!([{"source_offer_id": id, "selected": false}])
        )])),
        "„Winter“: Angebot „Basketball“ vom Donnerstag wird nicht übernommen"
    );
    assert_eq!(
        left_out(json_value!([
            variant("Profis"),
            copy(json_value!([{"source_offer_id": "o1", "selected": false}])),
            variant(""),
        ])),
        "„Winter“: Angebot „Basketball“ (Profis) vom Dienstag wird nicht übernommen"
    );
    assert_eq!(
        left_out(json_value!([
            copy(json_value!([{"source_offer_id": "o1", "ref": "new:o"}])),
            {"op": "delete_offer", "offer_id": "new:o"},
        ])),
        "„Winter“: Angebot „Basketball“ vom Dienstag wird nicht übernommen"
    );
    assert_eq!(
        left_out(json_value!([
            {"op": "create_school_year", "start_year": 2027, "source_year": 2026},
            {"op": "remove_student_from_year", "student_id": "s1", "start_year": 2027},
        ])),
        "Mira Beispiel (bisher Klasse 3) kommt nicht in das Schuljahr 2027/28: im selben Plan wieder entfernt"
    );
}

/// Paths of all values, and of everything that can be missing.
fn walk(value: &serde_json::Value, path: &str, values: &mut Vec<String>, parts: &mut Vec<String>) {
    use serde_json::Value;
    let mut inner = |name: String, value: &Value| {
        let path = format!("{path}/{name}");
        parts.push(path.clone());
        walk(value, &path, values, parts);
    };
    match value {
        Value::Object(fields) => fields.iter().for_each(|(name, v)| inner(name.clone(), v)),
        Value::Array(list) => {
            let list = list.iter().enumerate();
            list.for_each(|(i, v)| inner(i.to_string(), v));
        }
        _ => values.push(path.into()),
    }
}

/// Every snapshot that differs in one value: another one, one that is used elsewhere in the same
/// place, exchanged with that one, or none.
fn variants(snapshot: &Snapshot) -> Vec<(String, Snapshot)> {
    use serde_json::{Value, json};
    let stored = serde_json::to_value(snapshot).unwrap();
    let (mut values, mut parts) = (vec![], vec![]);
    walk(&stored, "", &mut values, &mut parts);
    let field = |path: &str| path.rsplit('/').next().unwrap().to_owned();
    let list = |path: &str| path.split('/').take(3).collect::<Vec<_>>().join("/");
    let mut out = vec![];
    let mut add = |name: String, changed: Value| {
        if let Ok(next) = serde_json::from_value::<Snapshot>(changed)
            && next.input.schema_version == snapshot.input.schema_version
            && next != *snapshot
        {
            out.push((name, next));
        }
    };
    for path in values
        .iter()
        .filter(|path| *path != "/input/schema_version")
    {
        let before = stored.pointer(path).unwrap();
        let mut others = match before {
            Value::String(text) => vec![
                json!(format!("{text}x")),
                json!("1/3"),
                json!("2027-01-01"),
                json!("inactive"),
                json!("stale"),
            ],
            Value::Number(number) => vec![json!(number.as_i64().unwrap() + 1)],
            Value::Bool(value) => vec![json!(!value)],
            _ => vec![],
        };
        if let Some(kind) = field(path).strip_suffix("_id") {
            let ids = stored["input"][format!("{kind}s")].as_array();
            others.extend(ids.into_iter().flatten().map(|record| record["id"].clone()));
        }
        if field(path) == "id" {
            // Which one a new record gets is of no interest.
            others.truncate(1);
        }
        for other in others {
            let mut changed = stored.clone();
            *changed.pointer_mut(path).unwrap() = other.clone();
            add(format!("{path} = {other}"), changed);
        }
        for second in &values {
            if second > path && field(second) == field(path) && list(second) == list(path) {
                let mut changed = stored.clone();
                *changed.pointer_mut(path).unwrap() = stored.pointer(second).unwrap().clone();
                *changed.pointer_mut(second).unwrap() = before.clone();
                add(format!("{path} <-> {second}"), changed);
            }
        }
    }
    for path in &parts {
        let mut changed = stored.clone();
        let (parent, name) = path.rsplit_once('/').unwrap();
        match changed.pointer_mut(parent).unwrap() {
            Value::Object(fields) => drop(fields.remove(name)),
            Value::Array(list) => drop(list.remove(name.parse().unwrap())),
            _ => unreachable!(),
        }
        add(format!("ohne {path}"), changed);
    }
    out
}

/// Two courses, offers and wishes and an alias.
fn varied(f: &Fixture) -> Snapshot {
    let mut now = f.stored();
    let mut course = now.input.courses[0].clone();
    (course.id, course.name) = ("c2".into(), "Schach".into());
    now.input.courses.push(course);
    let mut offer = now.input.offers[0].clone();
    (offer.id, offer.course_id) = ("o2".into(), "c2".into());
    now.input.offers.push(offer);
    let mut wish = now.input.wishes[0].clone();
    (wish.offer_id, wish.priority) = ("o2".into(), 2);
    now.input.wishes.push(wish);
    let (id, course_id) = ("alt".into(), "c1".into());
    now.input.course_aliases = vec![crate::domain::CourseAlias { id, course_id }];
    now
}

/// Everything that is counted as lost has to be named, on its own or in the number of a period.
fn named_losses(list: &[consequences::Consequence]) -> Losses {
    let mut named = Losses::default();
    for line in list.iter().filter(|c| c.effect == Effect::Lost) {
        let number = |label: &str| {
            let rest = line.text.split_once(&format!("{label}: "));
            let digits = rest.map(|(_, rest)| rest.split(|c: char| !c.is_ascii_digit()));
            let first = digits.and_then(|mut digits| digits.next());
            first.map_or(0, |n| n.parse::<usize>().unwrap())
        };
        named.wishes += number("Wünsche");
        named.allocations += number("Zuteilungen");
        named.period_results += number("Periodenmittel");
        named.allocation_runs += number("Laufnachweise");
        match line.record {
            "school_year" => {
                named.school_years += 1;
                named.student_years += number("Schülerangaben");
            }
            "period" => {
                named.periods += 1;
                named.participations += number("Teilnehmer");
                named.days += number("Veranstaltungstage");
                named.offers += number("Angebote");
            }
            "student" if line.text.contains("wird mit allen Angaben gelöscht") => {
                named.students += 1;
            }
            "student_year" if line.text.ends_with(" entfallen") => named.student_years += 1,
            "participation" => named.participations += 1,
            "day" => named.days += 1,
            "course" if line.text.ends_with(" entfällt ganz") => named.courses += 1,
            "course_alias" => named.course_aliases += 1,
            "offer" if line.text.ends_with(" entfällt") && line.text.contains(": Angebot ") => {
                named.offers += 1;
            }
            "wish" => named.wishes += 1,
            _ => {}
        }
    }
    named
}

/// The same for files that are merged. They can contain what is not allowed.
#[test]
fn an_import_hides_no_value() {
    let now = varied(&Fixture::new());
    let ctx = Context::background();
    let single = variants(&now);
    let mut all = single.clone();
    for (first, next) in single.iter().filter(|(name, _)| name.contains("/wishes/")) {
        let second = variants(next).into_iter();
        let second = second.filter(|(name, _)| name.contains("/wishes/"));
        all.extend(second.map(|(name, next)| (format!("{first} + {name}"), next)));
    }
    let mut problems = vec![];
    let mut seen = std::collections::HashMap::new();
    let mut tried = 0;
    for (name, file) in all {
        let bytes = serde_json::to_vec(&file.input).unwrap();
        let Ok(input) = model::decode_import(&ctx, bytes.as_slice()) else {
            continue;
        };
        let Ok(change) = store::prepare_import(&ctx, &now, &input, false) else {
            continue;
        };
        tried += 1;
        let review = Review::new(&now, change);
        let rejected = review.effects().rejected_wishes.clone();
        let list = consequences::list(&review, Origin::Import);
        if list.is_empty() && !(review.snapshot().same_records(&now) && rejected.is_empty()) {
            problems.push(format!("{name}: nicht sichtbar"));
        }
        let lost = list.iter().any(|c| c.effect == Effect::Lost);
        if lost == review.losses().is_empty() {
            problems.push(format!(
                "{name}: Verlust {lost}, gezählt {:?}",
                review.losses()
            ));
        }
        // Values have a sentence for each record, and the years of a student go with it.
        let counted = Losses {
            values: 0,
            ..review.losses()
        };
        let mut named = named_losses(&list);
        if counted.students > 0 {
            named.student_years = counted.student_years;
        }
        if named != counted {
            problems.push(format!("{name}: genannt {named:?}, gezählt {counted:?}"));
        }
        let mut rejected: Vec<_> = rejected.iter().map(|r| format!("{r:?}")).collect();
        rejected.sort();
        let shown = serde_json::to_string(&list).unwrap();
        let state = (review.snapshot().clone(), rejected);
        let (other, same) = seen
            .entry(shown)
            .or_insert_with(|| (name.clone(), state.clone()));
        if !same.0.same_records(&state.0) || same.1 != state.1 {
            problems.push(format!("{name}: sieht aus wie {other}"));
        }
    }
    assert!(tried > 1000, "{tried}");
    let first: Vec<_> = problems.iter().take(40).collect();
    assert!(problems.is_empty(), "{} {first:#?}", problems.len());
}

/// Changes and removes every stored value, alone and together with a second one. Each change has
/// to be visible, no two may look the same, and what is called lost has to be counted.
#[test]
fn a_backup_hides_no_value() {
    let now = varied(&Fixture::new());
    let ctx = Context::background();
    let mut problems = vec![];
    let mut single = vec![];
    for (name, next) in variants(&now) {
        let review = Review::new(&now, PreparedChange::replacement(&now, &next).unwrap());
        if consequences::list(&review, Origin::Backup).is_empty() {
            problems.push(format!("{name}: nicht sichtbar"));
        }
        // Others, such as unknown IDs, never get into a plan.
        if next.validate(&ctx).is_ok() {
            single.push((name, next));
        }
    }
    let mut all = single.clone();
    for (first, next) in &single {
        for (second, next) in variants(next) {
            if next.validate(&ctx).is_ok() && next != now {
                all.push((format!("{first} + {second}"), next));
            }
        }
    }
    assert!(all.len() > 5000, "{}", all.len());
    let mut seen = std::collections::HashMap::<String, (String, Snapshot)>::new();
    for (name, next) in all {
        let review = Review::new(&now, PreparedChange::replacement(&now, &next).unwrap());
        let list = consequences::list(&review, Origin::Backup);
        let lost = list.iter().any(|c| c.effect == Effect::Lost);
        if lost == review.losses().is_empty() {
            problems.push(format!(
                "{name}: Verlust {lost}, gezählt {:?}",
                review.losses()
            ));
        }
        // Values have a sentence for each record, and the years of a student go with it.
        let counted = Losses {
            values: 0,
            ..review.losses()
        };
        let mut named = named_losses(&list);
        if counted.students > 0 {
            named.student_years = counted.student_years;
        }
        if named != counted {
            problems.push(format!("{name}: genannt {named:?}, gezählt {counted:?}"));
        }
        let shown = serde_json::to_string(&list).unwrap();
        if let Some((other, same)) = seen.get(&shown) {
            if !same.same_records(&next) {
                problems.push(format!("{name}: sieht aus wie {other}"));
            }
        } else {
            seen.insert(shown, (name, next));
        }
    }
    let first: Vec<_> = problems.iter().take(40).collect();
    assert!(problems.is_empty(), "{} {first:#?}", problems.len());
}

#[test]
fn a_replaced_wish_is_not_mistaken_for_a_rejected_one() {
    let mut now = varied(&Fixture::new());
    let other = now.input.wishes.pop().unwrap();
    let ctx = Context::background();
    let mut file = now.input.clone();
    file.wishes[0].priority = 3;
    file.wishes.push(other);
    file.wishes[1].priority = 1;
    let file = serde_json::to_vec(&file).unwrap();
    let file = model::decode_import(&ctx, file.as_slice()).unwrap();
    let change = store::prepare_import(&ctx, &now, &file, false).unwrap();
    let list = consequences::list(&Review::new(&now, change), Origin::Import);
    let find = |effect| {
        list.iter()
            .find(|c| c.effect == effect)
            .unwrap()
            .text
            .as_str()
    };
    let start = "„Herbst“, Dienstag, Mira Beispiel: Wunsch";
    assert_eq!(
        find(Effect::Lost),
        format!("{start} 1 Basketball entfällt, weil andere Wünsche an seine Stelle treten")
    );
    let rejected = format!("{start} 3 Basketball wird nicht übernommen, ");
    assert!(find(Effect::Rejected).starts_with(&rejected));
}

#[test]
fn a_school_year_made_twice_leaves_out_everybody_once() {
    let f = Fixture::new();
    let create = |selected: bool| {
        json_value!({"op": "create_school_year", "start_year": 2027, "source_year": 2026,
            "students": [{"student_id": "s1", "selected": selected}]})
    };
    let plan = f.plan(json_value!([
        create(true),
        {"op": "delete_school_year", "start_year": 2027},
        create(false),
    ]));
    assert_eq!(
        texts(&plan, Effect::LeftOut),
        ["Mira Beispiel (bisher Klasse 3) kommt nicht in das Schuljahr 2027/28: abgewählt"]
    );
}

#[test]
fn periods_and_days_that_look_the_same_carry_an_id() {
    let mut now = varied(&Fixture::new());
    let mut spring = now.input.periods[0].clone();
    spring.id = "p2".into();
    (spring.start, spring.end) = ("2027-02-01".into(), "2027-06-30".into());
    now.input.periods.push(spring);
    let mut next = now.clone();
    // Name and dates move to the other period together with the day.
    let [first, second] = &mut next.input.periods[..] else {
        panic!()
    };
    std::mem::swap(&mut first.start, &mut second.start);
    std::mem::swap(&mut first.end, &mut second.end);
    next.input.days[0].period_id = "p2".into();
    let change = PreparedChange::replacement(&now, &next).unwrap();
    let list = consequences::list(&Review::new(&now, change), Origin::Backup);
    for record in ["day", "wish_list"] {
        let line = list
            .iter()
            .find(|c| c.record == record && c.effect == Effect::Changed);
        let text = &line.unwrap().text;
        assert!(
            text.contains("[Kennung p1]") && text.contains("[Kennung p2]"),
            "{text}"
        );
    }
}

/// Every list of up to three wishes in a file, also with repetitions and contradictions: What is
/// said about a stored wish has to be true for that one, and every submitted one is accounted for.
#[test]
fn lost_and_rejected_wishes_are_told_apart() {
    let mut now = varied(&Fixture::new());
    for (course, name, offer) in [("c3", "Musik", "o3"), ("c4", "Kunst", "o4")] {
        let mut record = now.input.courses[0].clone();
        (record.id, record.name) = (course.into(), name.into());
        now.input.courses.push(record);
        let mut record = now.input.offers[0].clone();
        (record.id, record.course_id) = (offer.into(), course.into());
        now.input.offers.push(record);
    }
    let ctx = Context::background();
    let mut choices = vec![];
    for offer in ["o1", "o2", "o3", "o4"] {
        for priority in 1..=3 {
            let mut wish = now.input.wishes[0].clone();
            (wish.offer_id, wish.priority) = (offer.into(), priority);
            choices.push(wish);
        }
    }
    let mut lists = vec![vec![]];
    let mut from = 0;
    for _ in 0..3 {
        let known = lists.len();
        for i in from..known {
            for wish in &choices {
                let mut list = lists[i].clone();
                list.push(wish.clone());
                lists.push(list);
            }
        }
        from = known;
    }
    // The case of a review: no submitted wish for the lost offer is possible.
    let wish = |offer: usize, priority: usize| choices[offer * 3 + priority - 1].clone();
    lists.push(vec![wish(2, 2), wish(1, 1), wish(1, 2), wish(3, 1)]);
    for wishes in lists {
        let named = wishes.len();
        let mut file = now.input.clone();
        file.wishes = wishes.clone();
        let file = serde_json::to_vec(&file).unwrap();
        let file = model::decode_import(&ctx, file.as_slice()).unwrap();
        let change = store::prepare_import(&ctx, &now, &file, false).unwrap();
        let review = Review::new(&now, change);
        let list = consequences::list(&review, Origin::Import);
        let texts = |effect| -> Vec<_> {
            let list = list.iter().filter(|c| c.effect == effect);
            list.map(|c| c.text.as_str()).collect()
        };
        let lost = texts(Effect::Lost);
        assert_eq!(lost.len(), review.losses().wishes, "{wishes:?}");
        let reason = "entfällt, weil andere Wünsche an seine Stelle treten";
        assert!(
            lost.iter().all(|t| t.ends_with(reason)),
            "{wishes:?} {lost:?}"
        );
        let taken = wishes.iter().filter(|w| {
            let stored = &review.snapshot().input.wishes;
            stored.iter().any(|s| s.offer_id == w.offer_id)
        });
        let rejected = texts(Effect::Rejected).len();
        assert!(rejected + taken.count() >= named, "{wishes:?} {list:#?}");
        assert_eq!(rejected, review.effects().rejected_wishes.len());
    }
}

#[test]
fn a_stored_wish_that_is_submitted_again_can_be_lost_and_rejected() {
    let f = Fixture::new();
    let import = |file: &serde_json::Value| {
        let (ctx, file) = (Context::background(), file.to_string());
        (f.app).plan_import(&ctx, &f.base(), file.as_bytes(), false)
    };
    let mut file = serde_json::to_value(&f.stored().input).unwrap();
    let list = file["restrictions"].as_array_mut().unwrap();
    list.clear();
    list.push(serde_json::json!({"offer_id": "o1", "condition": {"grades": {"value": [4]}}}));
    let plan = import(&file).unwrap();
    let start = "„Herbst“, Dienstag, Mira Beispiel: Wunsch 1 Basketball";
    let [lost] = texts(&plan, Effect::Lost)[..] else {
        panic!("{:?}", plan.consequences)
    };
    assert!(lost.starts_with(&format!("{start} entfällt, ")), "{lost}");
    assert!(!lost.contains("andere Wünsche"), "{lost}");
    let [rejected] = texts(&plan, Effect::Rejected)[..] else {
        panic!("{:?}", plan.consequences)
    };
    assert!(rejected.starts_with(&format!("{start} wird nicht übernommen, ")));
    // Without the wish in the file nothing was submitted that could be rejected.
    file["wishes"] = serde_json::json!([]);
    let plan = import(&file).unwrap();
    assert_eq!(texts(&plan, Effect::Lost), [lost]);
    assert!(texts(&plan, Effect::Rejected).is_empty());
}

#[test]
fn a_day_that_comes_back_does_not_disappear() {
    let f = Fixture::new();
    let days = |weekdays: &[i64]| json_value!({"op": "update_period", "period_id": "p1", "weekdays": weekdays});
    let plan = f.plan(json_value!([
        days(&[4]),
        days(&[2, 4]),
        {"op": "set_offer", "ref": "new:di", "course_id": "c1", "period_id": "p1", "weekday": 2},
    ]));
    let lost = texts(&plan, Effect::Lost);
    let all = format!("{:#?}", plan.consequences);
    assert_eq!(
        lost[0],
        "„Herbst“: Dienstag bleibt Veranstaltungstag, der bisherige Eintrag wird aber ersetzt"
    );
    assert!(
        lost[1].contains("Angebot Basketball [Kennung o1] entfällt"),
        "{all}"
    );
    assert!(!all.contains("kein Veranstaltungstag"), "{all}");
    assert!(!all.contains("Dienstag ist Veranstaltungstag"), "{all}");
    assert!(all.contains("Donnerstag ist Veranstaltungstag"), "{all}");
}

/// Two periods that look the same after exchanging their dates, each with a Tuesday.
fn exchanged_periods() -> [Snapshot; 2] {
    let mut now = Fixture::new().stored();
    let mut spring = now.input.periods[0].clone();
    spring.id = "p2".into();
    (spring.start, spring.end) = ("2027-02-01".into(), "2027-06-30".into());
    now.input.periods.push(spring);
    let mut day = now.input.days[0].clone();
    (day.id, day.period_id) = ("d9".into(), "p2".into());
    now.input.days.push(day);
    let mut participation = now.input.participations[0].clone();
    participation.period_id = "p2".into();
    now.input.participations.push(participation);
    now.allocations.clear();
    now.period_results.clear();
    now.allocation_runs.clear();
    let mut next = now.clone();
    let [first, second] = &mut next.input.periods[..] else {
        panic!()
    };
    std::mem::swap(&mut first.start, &mut second.start);
    std::mem::swap(&mut first.end, &mut second.end);
    [now, next]
}

#[test]
fn an_offer_in_another_period_that_looks_the_same_shows_it() {
    let [now, mut next] = exchanged_periods();
    next.input.offers[0].day_id = "d9".into();
    next.input.wishes.clear();
    let change = PreparedChange::replacement(&now, &next).unwrap();
    let list = consequences::list(&Review::new(&now, change), Origin::Backup);
    let mut offers = list.iter().filter(|c| c.record == "offer");
    let text = &offers.next().unwrap().text;
    let change =
        "Periode „Herbst“ (ab 2026-09-01) [Kennung p1] → „Herbst“ (ab 2026-09-01) [Kennung p2]";
    assert!(text.contains(change), "{text}");
}

#[test]
fn only_wishes_that_disappear_are_counted_with_a_participation_or_period() {
    let [now, mut next] = exchanged_periods();
    // The day moves together with its wish.
    next.input.days[0].period_id = "p2".into();
    next.input.days.pop();
    next.input.participations.remove(0);
    let list = |next: &Snapshot| {
        let change = PreparedChange::replacement(&now, next).unwrap();
        let review = Review::new(&now, change);
        assert_eq!(review.losses().wishes, 0);
        consequences::list(&review, Origin::Backup)
    };
    let find = |list: Vec<consequences::Consequence>, record: &str| {
        let mut list = list.into_iter();
        let found = list.find(|c| c.record == record && c.effect == Effect::Lost);
        found.unwrap().text
    };
    let text = find(list(&next), "participation");
    assert!(text.ends_with("(entfallende Wünsche: 0)"), "{text}");
    next.input.periods.remove(0);
    let text = find(list(&next), "period");
    let counts = " Teilnehmer: 1, Veranstaltungstage: 0, Angebote: 0, Wünsche: 0,";
    assert!(text.contains(counts), "{text}");
}

#[test]
fn unknown_ids_stay_short_and_different() {
    let f = Fixture::new();
    let import = |day: &str| {
        let wish =
            json_value!({"student_id": "s1", "day_id": day, "offer_id": "o1", "priority": 1});
        let file = json_value!({"schema_version": 1, "wishes": [wish]});
        let plan = f.import(&file, false).unwrap();
        texts(&plan, Effect::Rejected)[0].to_owned()
    };
    let long = "x".repeat(50_000);
    let [first, second] = ["a", "b"].map(|end| import(&format!("{long}{end}")));
    assert!(first.chars().count() < 300, "{first}");
    assert_ne!(first, second);
    let wish = json_value!({"student_id": "s1", "day_id": long, "offer_id": "o1", "priority": 1});
    let file = json_value!({"schema_version": 1, "wishes": [wish]});
    let error = f.import(&file, true).err().unwrap().to_string();
    assert!(error.chars().count() < 400, "{error}");
}

#[test]
fn a_backup_can_put_another_day_in_the_place_of_a_lost_one() {
    let [now, mut next] = exchanged_periods();
    next.input.periods = now.input.periods.clone();
    next.input.days.remove(0);
    next.input.days[0].period_id = "p1".into();
    next.input.offers.clear();
    next.input.wishes.clear();
    next.input.restrictions.clear();
    let change = PreparedChange::replacement(&now, &next).unwrap();
    let list = consequences::list(&Review::new(&now, change), Origin::Backup);
    let days: Vec<_> = list.iter().filter(|c| c.record == "day").collect();
    let texts: Vec<_> = days.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "„Herbst“ (ab 2026-09-01): Dienstag bleibt Veranstaltungstag, der bisherige Eintrag wird aber ersetzt",
            "Veranstaltungstag „Herbst“ (ab 2027-02-01), Dienstag → „Herbst“ (ab 2026-09-01), Dienstag",
        ]
    );
}

#[test]
fn courses_that_look_the_same_carry_an_id() {
    let now = varied(&Fixture::new());
    let mut next = now.clone();
    let [first, second] = &mut next.input.courses[..] else {
        panic!()
    };
    std::mem::swap(&mut first.name, &mut second.name);
    next.input.course_aliases[0].course_id = "c2".into();
    let change = PreparedChange::replacement(&now, &next).unwrap();
    let list = consequences::list(&Review::new(&now, change), Origin::Backup);
    let alias = list.iter().find(|c| c.record == "course_alias").unwrap();
    assert_eq!(
        alias.text,
        "Weitere Kennung alt: Kurs „Basketball“ [Kennung c1] → „Basketball“ [Kennung c2]"
    );
}

/// A repeated wish is no promise that one of them stays.
#[test]
fn the_reason_for_a_repeated_wish_promises_nothing() {
    let now = varied(&Fixture::new());
    let ctx = Context::background();
    let mut file = now.input.clone();
    let wish = |offer: &str, priority| {
        let mut wish = now.input.wishes[0].clone();
        (wish.offer_id, wish.priority) = (offer.into(), priority);
        wish
    };
    file.wishes = vec![wish("o1", 1), wish("o1", 2), wish("o2", 1)];
    let file = serde_json::to_vec(&file).unwrap();
    let file = model::decode_import(&ctx, file.as_slice()).unwrap();
    let change = store::prepare_import(&ctx, &now, &file, false).unwrap();
    let list = consequences::list(&Review::new(&now, change), Origin::Import);
    let rejected = list.iter().filter(|c| c.effect == Effect::Rejected);
    let rejected: Vec<_> = rejected.map(|c| c.text.as_str()).collect();
    assert_eq!(rejected.len(), 3);
    assert!(
        rejected.iter().all(|t| !t.contains("erhalten")),
        "{rejected:?}"
    );
}

#[test]
fn a_lost_course_does_not_hide_its_other_ids() {
    let now = varied(&Fixture::new());
    let mut next = now.clone();
    next.input.course_aliases.clear();
    next.input.courses.remove(0);
    next.input.offers.remove(0);
    next.input.wishes.remove(0);
    next.input.restrictions.clear();
    let change = PreparedChange::replacement(&now, &next).unwrap();
    let list = consequences::list(&Review::new(&now, change), Origin::Backup);
    let text = "Kurs „Basketball“: Die weitere Kennung alt entfällt";
    assert!(list.iter().any(|c| c.text == text), "{list:#?}");
}

#[test]
fn an_offer_left_out_is_not_mistaken_for_one_of_a_new_course() {
    let f = Fixture::new();
    let plan = f.plan(json_value!([
        {"op": "create_period", "ref": "new:p", "source_period_id": "p1", "start_year": 2026,
            "name": "Frühjahr", "start": "2027-02-01", "end": "2027-06-30",
            "offers": [{"source_offer_id": "o1", "selected": false}]},
        {"op": "update_course", "course_id": "c1", "name": "Brettspiele"},
        {"op": "create_course", "ref": "new:c", "name": "Basketball"},
        {"op": "set_offer", "ref": "new:o", "course_id": "new:c", "period_id": "new:p", "weekday": 2},
    ]));
    let left_out = texts(&plan, Effect::LeftOut);
    assert!(
        left_out[0].contains("Basketball“ [Kurskennung c1]"),
        "{left_out:?}"
    );
    let created = texts(&plan, Effect::Created);
    let marked = |t: &&&str| t.contains("Basketball [Kurskennung new:c]");
    assert_eq!(created.iter().filter(marked).count(), 1, "{created:?}");
}

/// Removes up to three records together with everything that needs them.
#[test]
fn every_counted_loss_is_named() {
    fn prune(s: &mut Snapshot) {
        let i = &mut s.input;
        let year = |year| i.school_years.iter().any(|y| y.start_year == year);
        i.student_years.retain(|y| year(y.start_year));
        i.periods.retain(|p| year(p.start_year));
        let student = |id: &String| i.students.iter().any(|s| s.id == *id);
        i.student_years.retain(|y| student(&y.student_id));
        let years = &i.student_years;
        let periods = &i.periods;
        let enrolled = |period: &String, student: &String| {
            let period = periods.iter().find(|p| p.id == *period);
            period.is_some_and(|p| {
                let mut years = years.iter();
                years.any(|y| y.student_id == *student && y.start_year == p.start_year)
            })
        };
        (i.participations).retain(|p| enrolled(&p.period_id, &p.student_id));
        i.days
            .retain(|d| periods.iter().any(|p| p.id == d.period_id));
        let (days, courses) = (&i.days, &i.courses);
        i.offers.retain(|o| {
            days.iter().any(|d| d.id == o.day_id) && courses.iter().any(|c| c.id == o.course_id)
        });
        let offers = &i.offers;
        (i.restrictions).retain(|r| offers.iter().any(|o| o.id == r.offer_id));
        (i.course_aliases).retain(|a| courses.iter().any(|c| c.id == a.course_id));
        let participations = &i.participations;
        let part = |day: &String, student: &String| {
            let day = days.iter().find(|d| d.id == *day);
            day.is_some_and(|d| {
                let mut all = participations.iter();
                all.any(|p| p.period_id == d.period_id && p.student_id == *student)
            })
        };
        let offered = |id: &String| offers.iter().any(|o| o.id == *id);
        (i.wishes).retain(|w| offered(&w.offer_id) && part(&w.day_id, &w.student_id));
        (s.allocations).retain(|a| offered(&a.offer_id) && part(&a.day_id, &a.student_id));
        (s.period_results).retain(|r| {
            let mut all = participations.iter();
            all.any(|p| p.period_id == r.period_id && p.student_id == r.student_id)
        });
        (s.allocation_runs).retain(|r| periods.iter().any(|p| p.id == r.period_id));
    }
    fn removals(from: &Snapshot) -> Vec<Snapshot> {
        let mut out = vec![];
        macro_rules! each {
            ($($list:ident).+) => {
                for index in 0..from.$($list).+.len() {
                    let mut next = from.clone();
                    next.$($list).+.remove(index);
                    prune(&mut next);
                    out.push(next);
                }
            };
        }
        each!(input.school_years);
        each!(input.students);
        each!(input.student_years);
        each!(input.periods);
        each!(input.participations);
        each!(input.days);
        each!(input.courses);
        each!(input.course_aliases);
        each!(input.offers);
        each!(input.wishes);
        each!(allocations);
        each!(period_results);
        each!(allocation_runs);
        out
    }
    let mut now = varied(&Fixture::new());
    let mut spring = now.input.periods[0].clone();
    (spring.id, spring.name) = ("p2".into(), "Winter".into());
    now.input.periods.push(spring);
    let mut day = now.input.days[0].clone();
    (day.id, day.period_id) = ("d9".into(), "p2".into());
    now.input.days.push(day);
    let mut offer = now.input.offers[0].clone();
    (offer.id, offer.day_id) = ("o9".into(), "d9".into());
    now.input.offers.push(offer);
    let mut participation = now.input.participations[0].clone();
    participation.period_id = "p2".into();
    now.input.participations.push(participation);
    let ctx = Context::background();
    let one = removals(&now);
    let two: Vec<_> = one.iter().flat_map(removals).collect();
    let three: Vec<_> = two.iter().flat_map(removals).collect();
    let mut seen = std::collections::HashSet::new();
    let mut kinds = Losses::default();
    for next in one.into_iter().chain(two).chain(three) {
        let change = PreparedChange::replacement(&now, &next).unwrap();
        let review = Review::new(&now, change);
        if !seen.insert(revision(&next).unwrap()) || next.validate(&ctx).is_err() {
            continue;
        }
        let list = consequences::list(&review, Origin::Backup);
        let counted = Losses {
            values: 0,
            ..review.losses()
        };
        let mut named = named_losses(&list);
        if counted.students > 0 {
            named.student_years = counted.student_years;
        }
        assert_eq!(named, counted, "{list:#?}");
        kinds.periods += counted.periods;
        kinds.course_aliases += counted.course_aliases;
        kinds.allocation_runs += counted.allocation_runs;
        kinds.students += counted.students;
        kinds.school_years += counted.school_years;
    }
    assert!(seen.len() > 200, "{}", seen.len());
    for number in [
        kinds.periods,
        kinds.course_aliases,
        kinds.allocation_runs,
        kinds.students,
        kinds.school_years,
    ] {
        assert!(number > 0, "{kinds:?}");
    }
}

/// Texts of the changed seats when a backup exchanges what a seat stands for.
fn seats(now: &Snapshot, next: &Snapshot) -> Vec<String> {
    let change = PreparedChange::replacement(now, next).unwrap();
    let list = consequences::list(&Review::new(now, change), Origin::Backup);
    let list = list.into_iter().filter(|c| c.record == "allocation");
    list.map(|c| c.text).collect()
}

#[test]
fn a_seat_in_an_offer_that_looks_the_same_is_shown() {
    let mut now = Fixture::new().stored();
    // Only the middle differs, which a short form does not show.
    let long = |middle: &str| format!("{}{middle}{}", "a".repeat(100), "z".repeat(100));
    let mut twin = now.input.offers[0].clone();
    twin.id = long("2");
    let old = std::mem::replace(&mut now.input.offers[0].id, long("1"));
    now.input.offers.push(twin);
    for restriction in &mut now.input.restrictions {
        assert_eq!(restriction.offer_id, old);
        restriction.offer_id = long("1");
    }
    now.input.wishes[0].offer_id = long("1");
    now.allocations[0].offer_id = long("1");
    let mut next = now.clone();
    next.allocations[0].offer_id = long("2");
    let seats = seats(&now, &next);
    assert_eq!(seats.len(), 1);
    let (was, now) = seats[0].split_once(" → ").unwrap();
    let id = |text: &str| text.split_once("[Kennung ").unwrap().1.to_owned();
    assert_ne!(id(was), id(now), "{seats:?}");
}

#[test]
fn a_seat_in_another_course_with_the_same_label_is_shown() {
    let mut now = Fixture::new().stored();
    let mut course = now.input.courses[0].clone();
    (course.id, course.name) = ("c2".into(), "Schach".into());
    now.input.courses.push(course);
    now.input.courses[0].name = "Schach (Fortgeschritten)".into();
    let mut next = now.clone();
    next.input.offers[0].course_id = "c2".into();
    next.input.offers[0].variant = "Fortgeschritten".into();
    assert_eq!(
        seats(&now, &next),
        [
            "„Herbst“, Mira Beispiel: Dienstag „Schach (Fortgeschritten)“ [Kurskennung c1] (Wunsch 1, Punkte 1) → „Schach (Fortgeschritten)“ [Kurskennung c2] (Wunsch 1, Punkte 1)"
        ]
    );
}
