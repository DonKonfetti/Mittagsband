use super::*;
use crate::{
    application::{
        describe, revision,
        tests::{Exact, setup},
    },
    domain::{Course, Offer},
    json_value,
    model::{Condition, Dataset, Student, StudentYear},
};

/// A stored plan with two students in 2026: s1 (grade 3) takes part in p1 and has a wish there,
/// s2 (grade 5) is inactive and takes part in nothing.
struct Plan {
    _dir: tempfile::TempDir,
    app: Service,
    now: Snapshot,
}

impl Plan {
    fn new() -> Self {
        let (_dir, app, now) = setup();
        let mut plan = Self { _dir, app, now };
        plan.edit(|input| {
            let mut student = input.students[0].clone();
            student.id = "s2".into();
            input.students.push(student);
            let mut year = input.student_years[0].clone();
            year.student_id = "s2".into();
            year.grade = 5;
            year.status = StudentStatus::Inactive;
            input.student_years.push(year);
        });
        plan
    }
    fn edit(&mut self, change: impl FnOnce(&mut Dataset)) {
        let ctx = Context::background();
        let mut input = self.now.input.clone();
        change(&mut input);
        let review = self.app.prepare_change(&ctx, &self.now, input).unwrap();
        self.now = self.app.commit(&ctx, &review).unwrap();
    }
    fn allocate(&mut self) {
        let ctx = Context::background();
        let app = &self.app;
        self.now = app
            .allocate_with_backend(&ctx, &self.now, "p1", 5, &Exact)
            .unwrap();
    }
    fn prepare(&self, operations: JsonValue) -> Result<OperationReview> {
        let operations = decode_operations(&operations)?;
        self.app
            .prepare_operations(&Context::background(), &self.now, &operations)
    }
    /// Checks on the way that preparing saves nothing.
    fn save(&mut self, operations: JsonValue) -> OperationReview {
        let ctx = Context::background();
        let result = self.prepare(operations).unwrap();
        assert_eq!(self.app.snapshot(&ctx).unwrap(), self.now);
        self.now = self.app.commit(&ctx, result.review()).unwrap();
        result
    }
    /// Position, field and code of every error.
    fn errors(&self, operations: JsonValue) -> Vec<(usize, String, String)> {
        let error = self.prepare(operations).unwrap_err();
        let errors = error.downcast_ref::<OperationErrors>();
        let errors = errors.unwrap_or_else(|| panic!("{error:?}")).iter();
        errors.map(place).collect()
    }
    /// The only error of the only operation: field and code.
    fn error(&self, operation: JsonValue) -> (String, String) {
        let mut errors = self.errors(JsonValue::Array(vec![operation.clone()]));
        assert_eq!(errors.len(), 1, "{operation}");
        let (_, field, code) = errors.remove(0);
        (field, code)
    }
    fn student(&self, id: &str) -> Option<&Student> {
        self.now.input.students.iter().find(|s| s.id == id)
    }
    fn year(&self, id: &str, year: i16) -> Option<&StudentYear> {
        let mut years = self.now.input.student_years.iter();
        years.find(|y| y.student_id == id && y.start_year == year)
    }
    fn offer(&self, id: &str) -> &Offer {
        self.now.input.offers.iter().find(|o| o.id == id).unwrap()
    }
    fn conditions(&self, offer: &str) -> Vec<Condition> {
        let conditions = self.now.input.restrictions.iter();
        let conditions = conditions.filter(|r| r.offer_id == offer);
        conditions.map(|r| r.condition.clone()).collect()
    }
    /// Offers a student wants on a weekday of a period, by priority.
    fn wishes(&self, student: &str, period: &str, weekday: i64) -> Vec<&str> {
        let input = &self.now.input;
        let mut days = input.days.iter();
        let day = days.find(|d| d.period_id == period && d.weekday == weekday);
        let day = &day.unwrap().id;
        let wishes = input.wishes.iter();
        let mut wishes: Vec<_> = wishes
            .filter(|w| w.student_id == student && w.day_id == *day)
            .collect();
        wishes.sort_by_key(|w| w.priority);
        wishes.iter().map(|w| &*w.offer_id).collect()
    }
}

fn place(e: &OperationError) -> (usize, String, String) {
    let field = e.error.field.clone().unwrap_or_default();
    (e.operation_index, field, e.error.code.to_string())
}
fn at(index: usize, field: &str, code: &str) -> (usize, String, String) {
    (index, field.into(), code.into())
}
fn is(field: &str, code: &str) -> (String, String) {
    (field.into(), code.into())
}
fn cap(value: i64) -> Condition {
    Condition::MaxParticipants { value }
}
fn attribute(name: &str, value: JsonValue) -> Condition {
    let attribute = name.into();
    Condition::Attribute { attribute, value }
}

#[test]
fn example_of_the_concept_creates_course_offer_and_wishes_together() {
    let mut plan = Plan::new();
    plan.edit(|input| {
        input.student_years[0].grade = 5;
        let mut day = input.days[0].clone();
        day.id = "monday".into();
        day.weekday = 1;
        let mut offer = input.offers[0].clone();
        offer.id = "o7".into();
        offer.day_id.clone_from(&day.id);
        input.days.push(day);
        input.offers.push(offer);
    });
    plan.allocate();
    let result = plan.save(json_value!([
        {"op": "create_course", "ref": "new:basketball", "name": "Hockey", "leader": "Frau Beispiel"},
        {"op": "set_offer", "ref": "new:basketball-mo", "course_id": "new:basketball", "period_id": "p1",
         "weekday": 1, "conditions": {"max_participants": 20, "grades": [5, 6]}},
        {"op": "set_wishes", "student_id": "s1", "period_id": "p1", "weekday": 1,
         "offer_ids": ["new:basketball-mo", "o7"]}
    ]));
    assert!(result.losses().is_empty(), "{:?}", result.losses());
    assert_eq!(result.review().effects().stale_periods, ["p1"]);
    let created = result.created();
    assert_eq!(created.len(), 2);
    let offer = &created["new:basketball-mo"];
    assert!(!offer.starts_with(PROVISIONAL));
    assert_eq!(plan.offer(offer).course_id, created["new:basketball"]);
    let grades = Condition::Grades { value: vec![5, 6] };
    assert_eq!(plan.conditions(offer), [grades, cap(20)]);
    assert_eq!(plan.wishes("s1", "p1", 1), [offer.as_str(), "o7"]);
}

#[test]
fn every_operation_is_read_and_unreadable_ones_are_reported_together() {
    let valid = json_value!([
        {"op": "create_school_year", "start_year": 2027, "source_year": 2026,
         "students": [{"student_id": "s1", "selected": true, "grade": 4, "home_group": "", "status": "inactive",
                       "set_attributes": {"a": null}, "remove_attributes": ["b"]}]},
        {"op": "delete_school_year", "start_year": 2027},
        {"op": "create_period", "ref": "new:p", "name": "N", "start": "2027-01-01", "end": "2027-01-31",
         "start_year": 2026, "source_period_id": "p1", "weekdays": [1], "max_wishes": 1, "scores": ["1/2"],
         "offers": [{"source_offer_id": "o1", "selected": false, "weekday": 1, "variant": "V",
                     "conditions": {"genders": ["female"]}, "remove_conditions": ["grades"],
                     "remove_attribute_conditions": ["a"]}]},
        {"op": "update_period", "period_id": "p1", "name": "N"},
        {"op": "delete_period", "period_id": "p1"},
        {"op": "create_student", "ref": "new:s", "first_name": "A", "last_name": "B", "gender": "male"},
        {"op": "update_student", "student_id": "s1"},
        {"op": "set_student_year", "student_id": "s1", "start_year": 2026},
        {"op": "remove_student_from_year", "student_id": "s1", "start_year": 2026},
        {"op": "set_participation", "student_id": "s1", "period_id": "p1", "participates": true},
        {"op": "create_course", "ref": "new:c", "name": "C"},
        {"op": "update_course", "course_id": "c1"},
        {"op": "remove_course_from_period", "course_id": "c1", "period_id": "p1"},
        {"op": "set_offer", "offer_id": "o1", "conditions": {"attributes": {"a": 1}}},
        {"op": "delete_offer", "offer_id": "o1"},
        {"op": "set_wishes", "student_id": "s1", "period_id": "p1", "weekday": 1, "offer_ids": []}
    ]);
    let operations = decode_operations(&valid).unwrap();
    let names: Vec<_> = operations.iter().map(Operation::name).collect();
    assert_eq!(names, Operation::NAMES);

    let error = decode_operations(&json_value!([
        {"op": "delete_period", "period_id": "p1"},
        {"op": "delete_period"},
        {"op": "delete_period", "period_id": "p1", "extra": 1},
        {"op": "update_period", "period_id": "p1", "name": null},
        {"op": "set_offer", "offer_id": "o1", "conditions": {"grades": null}},
        {"op": "set_wishes", "student_id": "s1", "period_id": "p1", "weekday": "1", "offer_ids": []},
        {"op": "drop_table"},
        {"period_id": "p1"},
        "delete_period"
    ]));
    let error = error.unwrap_err();
    let errors = error.downcast_ref::<OperationErrors>().unwrap();
    let places: Vec<_> = errors.iter().map(place).collect();
    let expected = [
        at(1, "period_id", "invalid"),
        at(2, "extra", "invalid"),
        at(3, "name", "invalid"),
        at(4, "conditions.grades", "invalid"),
        at(5, "weekday", "invalid"),
        at(6, "op", "invalid"),
        at(7, "op", "invalid"),
        at(8, "", "invalid"),
    ];
    assert_eq!(places, expected);
    assert!(errors.iter().take(7).all(|e| e.hint.is_some()));
    // The described error is the first one, for adapters that know only one.
    assert_eq!(describe(&error).code, "invalid");
}

#[test]
fn number_of_operations_is_limited() {
    let plan = Plan::new();
    let operation = json_value!({"op": "update_period", "period_id": "p1", "name": "Neu"});
    let list = |count| JsonValue::Array(vec![operation.clone(); count]);
    for unusable in [list(0), list(MAX_OPERATIONS + 1), json_value!({})] {
        let error = describe(&plan.prepare(unusable).unwrap_err());
        let place = (&*error.code, error.field.as_deref());
        assert_eq!(place, ("invalid", Some("operations")));
    }
    assert!(plan.prepare(list(MAX_OPERATIONS)).is_ok());
}

#[test]
fn attribute_values_stay_exact_and_null_is_a_value() {
    let mut plan = Plan::new();
    let operations = r#"[{"op": "update_student", "student_id": "s1", "remove_attributes": ["haus"],
        "set_attributes": {"genau": 1.10000000000000000000000001, "leer": null}},
        {"op": "set_offer", "offer_id": "o1", "conditions": {"attributes": {"genau": 1.10000000000000000000000001}}}]"#;
    let result = plan.save(serde_json::from_str(operations).unwrap());
    let attributes = &plan.student("s1").unwrap().attributes;
    assert_eq!(attributes.len(), 2);
    assert_eq!(attributes["leer"], JsonValue::Null);
    assert_eq!(
        attributes["genau"].to_string(),
        "1.10000000000000000000000001"
    );
    // The student still fulfils the condition, so the wish remains.
    assert_eq!(plan.wishes("s1", "p1", 2), ["o1"]);
    let losses = result.losses();
    assert_eq!(
        losses,
        Losses {
            values: 1,
            ..Losses::default()
        }
    );
    assert_eq!(
        result.review().effects().removed_values[0].field,
        "attributes"
    );
}

#[test]
fn all_faulty_operations_are_reported_without_consequential_errors() {
    let plan = Plan::new();
    let errors = plan.errors(json_value!([
        {"op": "create_student", "ref": "new:a", "first_name": "", "last_name": "B", "gender": "male"},
        {"op": "set_student_year", "student_id": "new:a", "start_year": 2026, "grade": 3},
        {"op": "set_participation", "student_id": "new:a", "period_id": "p1", "participates": true},
        {"op": "create_course", "ref": "new:c", "name": "Schach"},
        {"op": "set_offer", "ref": "new:o", "course_id": "new:c", "period_id": "p1", "weekday": 5},
        {"op": "set_wishes", "student_id": "s1", "period_id": "p1", "weekday": 2, "offer_ids": ["new:o"]},
        {"op": "set_student_year", "student_id": "s1", "start_year": 2026, "grade": 11},
        {"op": "delete_period", "period_id": "p9"}
    ]));
    let expected = [
        at(0, "first_name", "invalid"),
        at(4, "weekday", "not_found"),
        at(6, "grade", "invalid"),
        at(7, "period_id", "not_found"),
    ];
    assert_eq!(errors, expected);
}

#[test]
fn failed_operation_leaves_no_trace_for_the_following_ones() {
    let plan = Plan::new();
    // The first one fails after some of its fields; the second would fail on its remains.
    let errors = plan.errors(json_value!([
        {"op": "update_period", "period_id": "p1", "name": "Neu", "weekdays": [3], "start": "2027-09-01", "end": "2027-10-01"},
        {"op": "set_wishes", "student_id": "s1", "period_id": "p1", "weekday": 2, "offer_ids": ["o1"]}
    ]));
    assert_eq!(errors, [at(0, "start", "invalid")]);
}

#[test]
fn provisional_ids_are_unique_well_formed_and_only_known_afterwards() {
    let plan = Plan::new();
    let course = |reference: &str, name: &str| json_value!({"op": "create_course", "ref": reference, "name": name});
    for reference in ["", "a", "new:", "new: ", "NEW:a"] {
        assert_eq!(plan.error(course(reference, "A")), is("ref", "invalid"));
    }
    let errors = plan.errors(json_value!([
        {"op": "update_course", "course_id": "new:a", "name": "Früh"},
        course("new:a", "A"),
        course("new:a", "B"),
        {"op": "delete_offer", "offer_id": "new:b"},
    ]));
    let expected = [
        at(0, "course_id", "not_found"),
        at(2, "ref", "invalid"),
        at(3, "offer_id", "not_found"),
    ];
    assert_eq!(errors, expected);
    // The ID of a course is none of a student.
    let errors = plan.errors(json_value!([
        course("new:a", "A"),
        {"op": "update_student", "student_id": "new:a", "first_name": "X"},
    ]));
    assert_eq!(errors, [at(1, "student_id", "not_found")]);
}

#[test]
fn records_removed_in_the_same_list_have_no_final_id() {
    let plan = Plan::new();
    let result = plan.prepare(json_value!([
        {"op": "set_offer", "ref": "new:o", "course_id": "c1", "period_id": "p1", "weekday": 2},
        {"op": "delete_offer", "offer_id": "new:o"},
    ]));
    let result = result.unwrap();
    assert!(result.created().is_empty());
    assert!(result.losses().is_empty());
    assert_eq!(result.review().snapshot().input, plan.now.input);
}

#[test]
fn stale_base_and_cancellation_are_no_errors_of_an_operation() {
    let mut plan = Plan::new();
    let ctx = Context::background();
    let rename =
        |name: &str| json_value!([{"op": "update_period", "period_id": "p1", "name": name}]);
    let review = plan.prepare(rename("Alt")).unwrap();
    let old = plan.now.clone();
    plan.save(rename("Neu"));
    let error = plan.app.commit(&ctx, review.review()).unwrap_err();
    assert_eq!(describe(&error).code, "conflict");
    let operations = decode_operations(&rename("Alt")).unwrap();
    let error = plan.app.prepare_operations(&ctx, &old, &operations);
    assert_eq!(describe(&error.unwrap_err()).code, "conflict");
    assert_ne!(revision(&old).unwrap(), revision(&plan.now).unwrap());

    let canceled = Context::background();
    canceled.cancel();
    let error = plan
        .app
        .prepare_operations(&canceled, &plan.now, &operations);
    let error = error.unwrap_err();
    assert!(error.downcast_ref::<OperationErrors>().is_none());
    assert_eq!(describe(&error).code, "canceled");
}

#[test]
fn replaced_wish_list_is_no_loss_but_an_emptied_one_is() {
    let mut plan = Plan::new();
    plan.save(json_value!([
        {"op": "create_course", "ref": "new:c", "name": "Schach", "period_id": "p1", "weekdays": [2]}
    ]));
    let other = plan.now.input.offers.iter().find(|o| o.id != "o1");
    let other = other.unwrap().id.clone();
    let wishes = |offers: JsonValue| json_value!({"op": "set_wishes", "student_id": "s1", "period_id": "p1", "weekday": 2, "offer_ids": offers});

    let one = |wishes| Losses {
        wishes,
        ..Losses::default()
    };
    let emptied = plan
        .prepare(json_value!([wishes(json_value!([]))]))
        .unwrap();
    assert_eq!(emptied.losses(), one(1));
    let twice = plan.prepare(json_value!([
        wishes(json_value!([other])),
        wishes(json_value!([]))
    ]));
    assert_eq!(twice.unwrap().losses(), one(1));
    let twice = plan.prepare(json_value!([
        wishes(json_value!([])),
        wishes(json_value!([other]))
    ]));
    assert_eq!(twice.unwrap().losses(), one(0));

    let result = plan.save(json_value!([wishes(json_value!([other]))]));
    assert_eq!(result.losses(), one(0));
    // The plain effects still name it.
    assert_eq!(result.review().effects().removed_wishes.len(), 1);
    assert_eq!(plan.wishes("s1", "p1", 2), [other.as_str()]);

    for (offers, hint) in [
        (json_value!([other, other]), "mehrfach"),
        (json_value!(["o1", "o1"]), "mehrfach"),
        (json_value!(["o9"]), "unbekanntes Kursangebot"),
        (json_value!(["o1", other, "o1"]), "1 bis 2"),
    ] {
        let error = plan.prepare(json_value!([wishes(offers)])).unwrap_err();
        let error = error.downcast_ref::<OperationErrors>().unwrap().first();
        assert_eq!(place(error), at(0, "offer_ids", "invalid"));
        let found = error.hint.as_ref().unwrap();
        assert!(
            found.contains(hint) || found.contains("mehrfach"),
            "{found}"
        );
    }
}

#[test]
fn wishes_made_unusable_before_a_new_list_count_as_loss() {
    let plan = Plan::new();
    let result = plan.prepare(json_value!([
        {"op": "set_offer", "offer_id": "o1", "conditions": {"grades": [9]}},
        {"op": "create_course", "ref": "new:c", "name": "Schach"},
        {"op": "set_offer", "ref": "new:o", "course_id": "new:c", "period_id": "p1", "weekday": 2},
        {"op": "set_wishes", "student_id": "s1", "period_id": "p1", "weekday": 2, "offer_ids": ["new:o"]}
    ]));
    assert_eq!(result.unwrap().losses().wishes, 1);
}

#[test]
fn later_operation_must_not_break_a_wish_list_of_the_same_list() {
    let plan = Plan::new();
    let list = json_value!({"op": "set_wishes", "student_id": "s1", "period_id": "p1", "weekday": 2, "offer_ids": ["o1"]});
    for later in [
        json_value!({"op": "set_offer", "offer_id": "o1", "conditions": {"grades": [9]}}),
        json_value!({"op": "set_participation", "student_id": "s1", "period_id": "p1", "participates": false}),
        json_value!({"op": "delete_offer", "offer_id": "o1"}),
        json_value!({"op": "delete_period", "period_id": "p1"}),
        json_value!({"op": "set_student_year", "student_id": "s1", "start_year": 2026, "remove_attributes": ["basketball"]}),
    ] {
        let errors = plan.errors(json_value!([list, later]));
        assert_eq!(errors, [at(0, "offer_ids", "invalid")], "{later}");
    }
    // Lists that stay valid survive later changes.
    let later = json_value!({"op": "set_offer", "offer_id": "o1", "conditions": {"grades": [3]}});
    assert!(plan.prepare(json_value!([list, later])).is_ok());
}

#[test]
fn deleting_a_period_names_every_loss() {
    let mut plan = Plan::new();
    plan.allocate();
    let result = plan.save(json_value!([{"op": "delete_period", "period_id": "p1"}]));
    let expected = Losses {
        periods: 1,
        participations: 1,
        days: 1,
        offers: 1,
        wishes: 1,
        allocations: 1,
        period_results: 1,
        allocation_runs: 1,
        ..Losses::default()
    };
    assert_eq!(result.losses(), expected);
    let json = crate::domain::to_json_value(&result.losses()).unwrap();
    assert_eq!(json.as_object().unwrap().len(), 8);
    // Students and courses remain; both are still in the school year or usable again.
    assert_eq!(plan.now.input.students.len(), 2);
    assert_eq!(plan.now.input.courses.len(), 1);
}

#[test]
fn deleting_a_school_year_also_deletes_students_without_other_data() {
    let mut plan = Plan::new();
    plan.edit(|input| {
        // Without any data already before: not our business.
        let mut unused = input.students[0].clone();
        unused.id = "unused".into();
        input.students.push(unused);
    });
    plan.save(json_value!([
        {"op": "create_school_year", "start_year": 2027, "source_year": 2026,
         "students": [{"student_id": "s2", "selected": false}]}
    ]));
    assert!(plan.year("s1", 2027).is_some() && plan.year("s2", 2027).is_none());
    let result = plan.save(json_value!([{"op": "delete_school_year", "start_year": 2026}]));
    assert_eq!(result.review().effects().deleted_students, ["s2"]);
    let students: Vec<_> = plan.now.input.students.iter().map(|s| &*s.id).collect();
    assert_eq!(students, ["s1", "unused"]);
    assert_eq!(
        plan.error(json_value!({"op": "delete_school_year", "start_year": 2026})),
        is("start_year", "not_found")
    );
}

#[test]
fn students_are_only_deleted_after_the_last_operation() {
    let mut plan = Plan::new();
    let remove =
        json_value!({"op": "remove_student_from_year", "student_id": "s1", "start_year": 2026});
    let result = plan.prepare(json_value!([remove])).unwrap();
    let losses = result.losses();
    let expected = Losses {
        students: 1,
        student_years: 1,
        participations: 1,
        wishes: 1,
        ..Losses::default()
    };
    assert_eq!(losses, expected);
    // Recorded again, the student stays, but without participation and wishes.
    plan.save(json_value!([
        remove,
        {"op": "set_student_year", "student_id": "s1", "start_year": 2026, "grade": 6}
    ]));
    assert_eq!(plan.year("s1", 2026).unwrap().grade, 6);
    assert_eq!(plan.year("s1", 2026).unwrap().home_group, "");
    assert!(plan.now.input.participations.is_empty() && plan.now.input.wishes.is_empty());
    let absent =
        json_value!({"op": "remove_student_from_year", "student_id": "s1", "start_year": 2027});
    assert_eq!(plan.error(absent), is("start_year", "not_found"));
}

#[test]
fn student_named_by_a_run_is_kept_until_that_run_is_gone() {
    let mut plan = Plan::new();
    plan.allocate();
    let remove =
        json_value!({"op": "remove_student_from_year", "student_id": "s1", "start_year": 2026});
    let result = plan.prepare(json_value!([remove])).unwrap();
    assert_eq!(result.losses().students, 0);
    let period = json_value!({"op": "delete_period", "period_id": "p1"});
    for order in [json_value!([remove, period]), json_value!([period, remove])] {
        let result = plan.prepare(order).unwrap();
        assert_eq!(result.review().effects().deleted_students, ["s1"]);
    }
}

#[test]
fn school_year_takes_students_over_with_single_corrections() {
    let mut plan = Plan::new();
    plan.save(json_value!([
        {"op": "create_student", "ref": "new:a", "first_name": " Ada ", "last_name": "Neu", "gender": "female"},
        {"op": "set_student_year", "student_id": "new:a", "start_year": 2026, "grade": 9},
        {"op": "create_school_year", "start_year": 2028, "source_year": 2026, "students": [
            {"student_id": "s1", "home_group": " Pandas ", "set_attributes": {"neu": 1}, "remove_attributes": ["basketball"]},
            {"student_id": "s2", "selected": true, "grade": 8, "status": "active"}
        ]}
    ]));
    let year = plan.year("s1", 2028).unwrap();
    // Two years later, two grades further.
    assert_eq!((year.grade, year.home_group.as_str()), (5, "Pandas"));
    assert_eq!(
        JsonValue::Object(year.attributes.clone()),
        json_value!({"neu": 1})
    );
    let year = plan.year("s2", 2028).unwrap();
    assert_eq!((year.grade, year.status), (8, StudentStatus::Active));
    // Beyond grade 10 after two years, so not proposed.
    let ada = plan
        .now
        .input
        .students
        .iter()
        .find(|s| s.first_name == "Ada");
    assert!(plan.year(&ada.unwrap().id, 2028).is_none());

    let year = |students: JsonValue| json_value!({"op": "create_school_year", "start_year": 2027, "source_year": 2026, "students": students});
    for (students, field, code) in [
        (
            json_value!([{"student_id": "x"}]),
            "students[0].student_id",
            "not_found",
        ),
        (
            json_value!([{"student_id": "s1"}, {"student_id": "s1"}]),
            "students[1].student_id",
            "invalid",
        ),
        (
            json_value!([{"student_id": "s1", "grade": 0}]),
            "students[0].grade",
            "invalid",
        ),
        (
            json_value!([{"student_id": "s1", "remove_attributes": ["x"]}]),
            "students[0].remove_attributes",
            "not_found",
        ),
    ] {
        assert_eq!(plan.error(year(students)), is(field, code));
    }
    for (start, source, field, code) in [
        (2026, 2025, "start_year", "invalid"),
        (2030, 2029, "source_year", "not_found"),
        (2027, 2028, "source_year", "invalid"),
        (999, 2026, "start_year", "invalid"),
    ] {
        let operation =
            json_value!({"op": "create_school_year", "start_year": start, "source_year": source});
        assert_eq!(plan.error(operation), is(field, code), "{start} {source}");
    }
}

#[test]
fn new_school_year_and_period_follow_from_each_other() {
    let mut plan = Plan::new();
    let period = json_value!({"op": "create_period", "ref": "new:p", "name": " Herbst 27 ", "start": "2027-09-01",
        "end": "2027-12-31", "source_period_id": "p1"});
    let error = plan.prepare(json_value!([period])).unwrap_err();
    let first = error.downcast_ref::<OperationErrors>().unwrap().first();
    assert_eq!(place(first), at(0, "start_year", "not_found"));
    assert!(first.hint.as_ref().unwrap().contains("create_school_year"));

    let result = plan.save(json_value!([
        {"op": "create_school_year", "start_year": 2027, "source_year": 2026},
        period,
        {"op": "set_participation", "student_id": "s1", "period_id": "new:p", "participates": false}
    ]));
    let id = &result.created()["new:p"];
    let input = &plan.now.input;
    let new = input.periods.iter().find(|p| p.id == *id).unwrap();
    let old = &input.periods[0];
    assert_eq!((new.name.as_str(), new.start_year), ("Herbst 27", 2027));
    assert_eq!((new.max_wishes, &new.scores), (old.max_wishes, &old.scores));
    // The only active student left again.
    assert!(input.participations.iter().all(|p| p.period_id == "p1"));
    let day = input.days.iter().find(|d| d.period_id == *id).unwrap();
    let offer = input.offers.iter().find(|o| o.day_id == day.id).unwrap();
    assert_eq!(plan.conditions(&offer.id), plan.conditions("o1"));
    assert!(result.losses().is_empty());
}

#[test]
fn copied_period_can_be_adjusted() {
    let mut plan = Plan::new();
    let create = |extra: JsonValue| {
        let mut operation = json_value!({"op": "create_period", "ref": "new:p", "name": "Frühling",
            "start": "2027-02-01", "end": "2027-06-30", "source_period_id": "p1"});
        let fields = operation.as_object_mut().unwrap();
        fields.extend(extra.as_object().unwrap().clone());
        operation
    };
    // Nobody may guess where the offers of a missing day go. Days can follow later, though.
    let empty = create(
        json_value!({"weekdays": [], "offers": [{"source_offer_id": "o1", "selected": false}]}),
    );
    assert!(plan.prepare(json_value!([empty])).is_ok());
    assert_eq!(
        plan.error(create(json_value!({"weekdays": [4]}))),
        is("offers", "invalid")
    );
    let days = json_value!({"offers": [{"source_offer_id": "o1", "weekday": 8}]});
    assert_eq!(plan.error(create(days)), is("offers[0].weekday", "invalid"));
    for (extra, field, code) in [
        (json_value!({"weekdays": [8]}), "weekdays", "invalid"),
        (json_value!({"max_wishes": 0}), "max_wishes", "invalid"),
        (json_value!({"scores": ["1"]}), "scores", "invalid"),
        (json_value!({"name": " "}), "name", "invalid"),
        (json_value!({"start": "2026-12-01"}), "start", "invalid"),
        (json_value!({"end": "2027-01-01"}), "end", "invalid"),
        (
            json_value!({"source_period_id": "p9"}),
            "source_period_id",
            "not_found",
        ),
        (
            json_value!({"offers": [{"source_offer_id": "o9"}]}),
            "offers[0].source_offer_id",
            "not_found",
        ),
        (
            json_value!({"offers": [{"source_offer_id": "o1"}, {"source_offer_id": "o1"}]}),
            "offers[1].source_offer_id",
            "invalid",
        ),
        (
            json_value!({"offers": [{"source_offer_id": "o1", "conditions": {"grades": [11]}}]}),
            "offers[0].conditions.grades",
            "invalid",
        ),
        (
            json_value!({"offers": [{"source_offer_id": "o1", "remove_conditions": ["grades"]}]}),
            "offers[0].remove_conditions",
            "not_found",
        ),
    ] {
        assert_eq!(
            plan.error(create(extra.clone())),
            is(field, code),
            "{extra}"
        );
    }
    let result = plan.save(json_value!([create(json_value!({"weekdays": [4], "max_wishes": 3, "offers": [
        {"source_offer_id": "o1", "weekday": 4, "variant": " Halle ", "conditions": {"max_participants": 5},
         "remove_attribute_conditions": ["basketball"]}]}))]));
    let id = &result.created()["new:p"];
    let input = &plan.now.input;
    let period = input.periods.iter().find(|p| p.id == *id).unwrap();
    let scores: Vec<_> = period.scores.iter().map(|s| s.0.as_str()).collect();
    assert_eq!(scores, ["1", "1/2", "1/4"]);
    let day = input.days.iter().find(|d| d.period_id == *id).unwrap();
    assert_eq!(day.weekday, 4);
    let offer = input.offers.iter().find(|o| o.day_id == day.id).unwrap();
    assert_eq!(offer.variant, "Halle");
    assert_eq!(plan.conditions(&offer.id), [cap(5)]);
}

#[test]
fn period_keeps_its_school_year_and_unmentioned_fields() {
    let mut plan = Plan::new();
    let update = |fields: JsonValue| {
        let mut operation = json_value!({"op": "update_period", "period_id": "p1"});
        operation
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        operation
    };
    let before = plan.now.input.periods[0].clone();
    plan.save(json_value!([update(json_value!({"max_wishes": 1}))]));
    let after = &plan.now.input.periods[0];
    assert_eq!(
        (&after.name, &after.start, &after.end),
        (&before.name, &before.start, &before.end)
    );
    assert_eq!(after.scores, before.scores[..1]);
    for (fields, field) in [
        (
            json_value!({"start": "2027-07-01", "end": "2027-08-01"}),
            "start",
        ),
        (json_value!({"start": "unbekannt"}), "start"),
        (json_value!({"name": ""}), "name"),
        (json_value!({"weekdays": [2, 2]}), "weekdays"),
    ] {
        assert_eq!(
            plan.error(update(fields.clone())),
            is(field, "invalid"),
            "{fields}"
        );
    }
    // The error names the date that was given.
    plan.save(json_value!([
        {"op": "create_period", "ref": "new:p", "name": "Danach", "start": "2027-05-01", "end": "2027-05-31"}
    ]));
    for (fields, field) in [
        (json_value!({"end": "2027-05-01"}), "end"),
        (json_value!({"start": "2027-06-15"}), "start"),
        (
            json_value!({"start": before.start, "end": "2027-05-01"}),
            "start",
        ),
    ] {
        assert_eq!(
            plan.error(update(fields.clone())),
            is(field, "invalid"),
            "{fields}"
        );
    }
}

#[test]
fn removing_a_day_loses_its_offers_unless_they_were_moved_before() {
    let plan = Plan::new();
    let days =
        |days: JsonValue| json_value!({"op": "update_period", "period_id": "p1", "weekdays": days});
    let losses = |operations| plan.prepare(operations).unwrap().losses();
    let lost = losses(json_value!([days(json_value!([4]))]));
    assert_eq!((lost.days, lost.offers, lost.wishes), (1, 1, 1));
    let moved = losses(json_value!([
        days(json_value!([2, 4])),
        {"op": "set_offer", "offer_id": "o1", "weekday": 4},
        days(json_value!([4]))
    ]));
    // Wishes belong to the day and do not move along.
    let expected = Losses {
        days: 1,
        wishes: 1,
        ..Losses::default()
    };
    assert_eq!(moved, expected);
}

#[test]
fn students_change_only_where_mentioned() {
    let mut plan = Plan::new();
    let result = plan.save(json_value!([
        {"op": "update_student", "student_id": "s1", "first_name": " Mia ", "gender": "female"},
        {"op": "set_student_year", "student_id": "s1", "start_year": 2026, "home_group": "", "set_attributes": {"neu": true}}
    ]));
    let (student, year) = (plan.student("s1").unwrap(), plan.year("s1", 2026).unwrap());
    assert_eq!(
        (&*student.first_name, &*student.last_name),
        ("Mia", "Beispiel")
    );
    assert_eq!((year.grade, year.home_group.as_str()), (3, ""));
    assert_eq!(
        JsonValue::Object(year.attributes.clone()),
        json_value!({"basketball": true, "neu": true})
    );
    assert_eq!(
        result.losses(),
        Losses {
            values: 1,
            ..Losses::default()
        }
    );
    let changed = &result.review().effects().changed_values;
    assert_eq!(changed.len(), 1);
    assert_eq!(
        (changed[0].field, &changed[0].after),
        ("first_name", &json_value!("Mia"))
    );

    for (operation, field, code) in [
        (
            json_value!({"op": "update_student", "student_id": "s1", "gender": "male"}),
            "gender",
            "invalid",
        ),
        (
            json_value!({"op": "update_student", "student_id": "s1", "last_name": " "}),
            "last_name",
            "invalid",
        ),
        (
            json_value!({"op": "update_student", "student_id": "s9"}),
            "student_id",
            "not_found",
        ),
        (
            json_value!({"op": "update_student", "student_id": "s1", "remove_attributes": ["x"]}),
            "remove_attributes",
            "not_found",
        ),
        (
            json_value!({"op": "update_student", "student_id": "s1", "set_attributes": {"haus": 2}, "remove_attributes": ["haus"]}),
            "remove_attributes",
            "invalid",
        ),
        (
            json_value!({"op": "set_student_year", "student_id": "s1", "start_year": 2030, "grade": 3}),
            "start_year",
            "not_found",
        ),
        (
            json_value!({"op": "set_participation", "student_id": "s9", "period_id": "p1", "participates": true}),
            "student_id",
            "not_found",
        ),
        (
            json_value!({"op": "create_student", "ref": "new:a", "first_name": "A", "last_name": "B", "gender": " "}),
            "gender",
            "invalid",
        ),
    ] {
        assert_eq!(
            plan.error(operation.clone()),
            is(field, code),
            "{operation}"
        );
    }
}

#[test]
fn new_student_year_needs_a_grade_and_joins_no_period() {
    let mut plan = Plan::new();
    let create = json_value!({"op": "create_student", "ref": "new:a", "first_name": "A", "last_name": "B", "gender": "male"});
    let errors = plan.errors(json_value!([create, {"op": "set_student_year", "student_id": "new:a", "start_year": 2026}]));
    assert_eq!(errors, [at(1, "grade", "invalid")]);
    let year = json_value!({"op": "set_student_year", "student_id": "new:a", "start_year": 2026, "grade": 3});
    let result = plan.save(json_value!([create, year]));
    let id = &result.created()["new:a"];
    assert_eq!(plan.now.input.participations.len(), 1);
    let join = json_value!({"op": "set_participation", "student_id": id, "period_id": "p1", "participates": true});
    // Joining twice makes no difference.
    plan.save(json_value!([join, join]));
    assert_eq!(plan.now.input.participations.len(), 2);
}

#[test]
fn known_course_is_offered_again_instead_of_created_twice() {
    let mut plan = Plan::new();
    plan.save(json_value!([
        {"op": "create_period", "ref": "new:p", "name": "Frühling", "start": "2027-02-01", "end": "2027-06-30", "weekdays": [1, 3], "max_wishes": 1}
    ]));
    let new = plan.now.input.periods.iter().find(|p| p.id != "p1");
    let new = new.unwrap().id.clone();
    let course = |fields: JsonValue| {
        let mut operation =
            json_value!({"op": "create_course", "ref": "new:c", "name": " basketball "});
        operation
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        operation
    };
    let result = plan.save(json_value!([course(
        json_value!({"period_id": new, "weekdays": [1, 3], "max_participants": 9})
    )]));
    assert_eq!(result.created()["new:c"], "c1");
    let courses = &plan.now.input.courses;
    assert_eq!(courses.len(), 1);
    // Without a new leader, the known one stays.
    assert_eq!(
        (&*courses[0].name, &*courses[0].leader),
        ("Basketball", "Beispielleitung")
    );
    let offers: Vec<_> = plan
        .now
        .input
        .offers
        .iter()
        .filter(|o| o.id != "o1")
        .collect();
    assert_eq!(offers.len(), 2);
    assert!(offers.iter().all(|o| plan.conditions(&o.id) == [cap(9)]));

    for (fields, field, code) in [
        (json_value!({}), "name", "invalid"),
        (
            json_value!({"period_id": "p1", "weekdays": [2]}),
            "name",
            "invalid",
        ),
        (
            json_value!({"name": "Neu", "period_id": "p1"}),
            "weekdays",
            "invalid",
        ),
        (
            json_value!({"name": "Neu", "period_id": "p1", "weekdays": [2, 2]}),
            "weekdays",
            "invalid",
        ),
        (
            json_value!({"name": "Neu", "period_id": "p1", "weekdays": [8]}),
            "weekdays",
            "invalid",
        ),
        (
            json_value!({"name": "Neu", "period_id": "p1", "weekdays": [6]}),
            "weekdays",
            "not_found",
        ),
        (
            json_value!({"name": "Neu", "weekdays": [2]}),
            "period_id",
            "invalid",
        ),
        (
            json_value!({"name": "Neu", "period_id": "p1", "weekdays": [2], "max_participants": -1}),
            "max_participants",
            "invalid",
        ),
        (json_value!({"name": " "}), "name", "invalid"),
    ] {
        assert_eq!(
            plan.error(course(fields.clone())),
            is(field, code),
            "{fields}"
        );
    }
}

#[test]
fn course_is_renamed_everywhere_and_deleted_with_its_last_offer() {
    let mut plan = Plan::new();
    let result = plan.save(json_value!([
        {"op": "create_course", "ref": "new:c", "name": "Schach"},
        {"op": "update_course", "course_id": "c1", "name": "BASKETBALL", "leader": ""}
    ]));
    assert_eq!(
        result.losses(),
        Losses {
            values: 1,
            ..Losses::default()
        }
    );
    let chess = result.created()["new:c"].clone();
    let rename = json_value!({"op": "update_course", "course_id": "c1", "name": "schach"});
    assert_eq!(plan.error(rename), is("name", "invalid"));

    let remove =
        json_value!({"op": "remove_course_from_period", "course_id": "c1", "period_id": "p1"});
    let offer = json_value!({"op": "set_offer", "ref": "new:o", "course_id": "c1", "period_id": "p1", "weekday": 2});
    let again = plan.prepare(json_value!([remove, offer])).unwrap();
    assert_eq!((again.losses().courses, again.losses().offers), (0, 1));
    let result = plan.save(json_value!([remove]));
    let losses = result.losses();
    assert_eq!((losses.courses, losses.offers, losses.wishes), (1, 1, 1));
    // The course nobody offers was not mentioned and stays.
    let courses: Vec<_> = plan.now.input.courses.iter().map(|c| &c.id).collect();
    assert_eq!(courses, [&chess]);
    // It belongs to no period, so that removing it there must not delete it.
    let absent =
        json_value!({"op": "remove_course_from_period", "course_id": chess, "period_id": "p1"});
    assert_eq!(plan.error(absent), is("course_id", "not_found"));
}

#[test]
fn course_can_be_removed_after_its_last_offer_in_the_same_list() {
    let plan = Plan::new();
    let result = plan.prepare(json_value!([
        {"op": "delete_offer", "offer_id": "o1"},
        {"op": "remove_course_from_period", "course_id": "c1", "period_id": "p1"}
    ]));
    let losses = result.unwrap().losses();
    assert_eq!((losses.courses, losses.offers, losses.wishes), (1, 1, 1));
}

#[test]
fn offer_keeps_unmentioned_conditions_and_same_meaning_keeps_results() {
    let mut plan = Plan::new();
    let offer = |fields: JsonValue| {
        let mut operation = json_value!({"op": "set_offer", "offer_id": "o1"});
        operation
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        operation
    };
    plan.save(json_value!([offer(
        json_value!({"conditions": {"grades": [4, 3], "genders": ["male", "female"]}})
    )]));
    let before = plan.conditions("o1");
    assert_eq!(before.len(), 4);
    assert!(before.contains(&cap(20)) && before.contains(&attribute("basketball", true.into())));
    plan.allocate();
    let same = json_value!([offer(
        json_value!({"conditions": {"max_participants": 20, "grades": [3, 4], "genders": ["female", "male"],
        "attributes": {"basketball": true}}})
    )]);
    let result = plan.save(same);
    assert!(result.review().effects().stale_periods.is_empty());
    assert_eq!(plan.conditions("o1"), before);

    let result = plan.save(json_value!([offer(
        json_value!({"conditions": {"max_participants": 7},
        "remove_conditions": ["grades", "genders"], "remove_attribute_conditions": ["basketball"]})
    )]));
    assert_eq!(plan.conditions("o1"), [cap(7)]);
    assert_eq!(result.review().effects().stale_periods, ["p1"]);
    assert_eq!(result.losses().values, 3);
    assert_eq!(
        result.review().effects().removed_values[0].field,
        "conditions"
    );
    assert_eq!(
        result.review().effects().changed_values[0].field,
        "conditions"
    );

    for (fields, field, code) in [
        (
            json_value!({"remove_conditions": ["grades"]}),
            "remove_conditions",
            "not_found",
        ),
        (
            json_value!({"remove_attribute_conditions": ["x"]}),
            "remove_attribute_conditions",
            "not_found",
        ),
        (
            json_value!({"remove_conditions": ["max_participants"], "conditions": {"max_participants": 1}}),
            "remove_conditions",
            "invalid",
        ),
        (
            json_value!({"conditions": {"max_participants": -1}}),
            "conditions.max_participants",
            "invalid",
        ),
        (
            json_value!({"conditions": {"grades": []}}),
            "conditions.grades",
            "invalid",
        ),
        (
            json_value!({"conditions": {"genders": []}}),
            "conditions.genders",
            "invalid",
        ),
        (json_value!({"weekday": 5}), "weekday", "not_found"),
        (json_value!({"ref": "new:o"}), "offer_id", "invalid"),
    ] {
        assert_eq!(
            plan.error(offer(fields.clone())),
            is(field, code),
            "{fields}"
        );
    }
}

#[test]
fn offer_keeps_its_course_and_period() {
    let mut plan = Plan::new();
    let result = plan.save(json_value!([
        {"op": "create_course", "ref": "new:c", "name": "Schach"},
        {"op": "create_period", "ref": "new:p", "name": "Frühling", "start": "2027-02-01", "end": "2027-06-30", "weekdays": [2], "max_wishes": 1}
    ]));
    let (course, period) = (&result.created()["new:c"], &result.created()["new:p"]);
    let other = json_value!({"op": "set_offer", "offer_id": "o1", "course_id": course});
    assert_eq!(plan.error(other), is("course_id", "invalid"));
    let other = json_value!({"op": "set_offer", "offer_id": "o1", "period_id": period});
    assert_eq!(plan.error(other), is("period_id", "invalid"));
    // Naming the stored ones only confirms them.
    let same = json_value!([{"op": "set_offer", "offer_id": "o1", "course_id": "c1", "period_id": "p1", "variant": " A "}]);
    plan.save(same);
    assert_eq!(plan.offer("o1").variant, "A");
    for missing in ["course_id", "period_id", "weekday"] {
        let mut operation = json_value!({"op": "set_offer", "ref": "new:o", "course_id": "c1", "period_id": "p1", "weekday": 2});
        operation.as_object_mut().unwrap().remove(missing);
        assert_eq!(plan.error(operation), is(missing, "invalid"));
    }
    let neither = json_value!({"op": "set_offer", "course_id": "c1"});
    assert_eq!(plan.error(neither), is("offer_id", "invalid"));
}

#[test]
fn errors_are_serialized_with_position_field_code_and_hint() {
    let plan = Plan::new();
    let error = plan.prepare(json_value!([
        {"op": "set_wishes", "student_id": "s1", "period_id": "p1", "weekday": 2, "offer_ids": ["x"]}
    ]));
    let error = error.unwrap_err();
    let json =
        crate::domain::to_json_value(error.downcast_ref::<OperationErrors>().unwrap()).unwrap();
    assert_eq!(json[0]["operation_index"], json_value!(0));
    assert_eq!(
        (&json[0]["code"], &json[0]["field"]),
        (&json_value!("invalid"), &json_value!("offer_ids"))
    );
    assert!(json[0]["message"].as_str().is_some() && json[0]["hint"].as_str().is_some());
    assert!(error.to_string().starts_with("operations[0].offer_ids: "));
}

#[test]
fn unreadable_values_are_named_with_their_path() {
    for (operation, field, cause) in [
        (
            json_value!({"op": "set_offer", "offer_id": "o1", "conditions": {"genders": ["x"], "grades": [1, false]}}),
            "conditions.grades[1]",
            "boolean",
        ),
        (
            json_value!({"op": "set_offer", "offer_id": "o1", "conditions": {"attributes": 1}}),
            "conditions.attributes",
            "JSON-Objekt",
        ),
        (
            json_value!({"op": "create_school_year", "start_year": 2027, "students": [{"student_id": "s1"}, {"grade": 1}]}),
            "students[1].student_id",
            "missing",
        ),
        (
            json_value!({"op": "create_student", "ref": "new:a", "first_name": {"text": "Ada"}, "last_name": "B", "gender": "male"}),
            "first_name",
            "map",
        ),
        (
            json_value!({"op": "create_school_year", "start_year": 99999}),
            "start_year",
            "99999",
        ),
        (
            json_value!({"op": "set_offer", "offer_id": "o1", "remove_conditions": ["grades", "attributes"]}),
            "remove_conditions[1]",
            "attributes",
        ),
        // An optional value of the right type does not hide a missing one.
        (
            json_value!({"op": "create_student", "ref": "new:a", "first_name": "A", "gender": "male"}),
            "last_name",
            "missing",
        ),
    ] {
        let error = decode_operations(&JsonValue::Array(vec![operation.clone()])).unwrap_err();
        let error = error.downcast_ref::<OperationErrors>().unwrap().first();
        assert_eq!(place(error), at(0, field, "invalid"), "{operation}");
        let hint = error.hint.as_ref().unwrap();
        assert!(hint.contains(cause) && !hint.contains("column"), "{hint}");
    }
}

#[test]
fn provisional_id_only_stands_for_its_own_kind() {
    let mut plan = Plan::new();
    // Course and student share an ID, which imports allow.
    plan.edit(|input| {
        input.courses.push(Course {
            id: "s1".into(),
            name: "Schach".into(),
            leader: String::new(),
        });
    });
    let course = json_value!({"op": "create_course", "ref": "new:c", "name": "Schach", "period_id": "p1", "weekdays": [2]});
    for (operation, field) in [
        (
            json_value!({"op": "update_student", "student_id": "new:c", "first_name": "Falsch"}),
            "student_id",
        ),
        (
            json_value!({"op": "delete_period", "period_id": "new:c"}),
            "period_id",
        ),
        (
            json_value!({"op": "delete_offer", "offer_id": "new:c"}),
            "offer_id",
        ),
        (
            json_value!({"op": "set_participation", "student_id": "new:c", "period_id": "p1", "participates": true}),
            "student_id",
        ),
    ] {
        let errors = plan.errors(json_value!([course, operation]));
        assert_eq!(errors, [at(1, field, "not_found")], "{operation}");
    }
    let result = plan.save(json_value!([course]));
    assert_eq!(result.created()["new:c"], "s1");
    // A failed one of another kind is no reason to stay silent either.
    let errors = plan.errors(json_value!([
        {"op": "create_course", "ref": "new:x", "name": ""},
        {"op": "update_student", "student_id": "new:x"},
        {"op": "update_course", "course_id": "new:x"},
    ]));
    assert_eq!(
        errors,
        [at(0, "name", "invalid"), at(1, "student_id", "not_found")]
    );
}

#[test]
fn repeated_reference_does_not_hide_errors_of_the_first_one() {
    let plan = Plan::new();
    let errors = plan.errors(json_value!([
        {"op": "create_course", "ref": "new:c", "name": "A"},
        {"op": "create_course", "ref": "new:c", "name": "B"},
        {"op": "update_course", "course_id": "new:c", "name": ""},
    ]));
    assert_eq!(errors, [at(1, "ref", "invalid"), at(2, "name", "invalid")]);
}

#[test]
fn the_last_reason_decides_whether_a_wish_is_lost() {
    let mut plan = Plan::new();
    let result = plan.save(json_value!([
        {"op": "create_course", "ref": "new:c", "name": "Schach"},
        {"op": "set_offer", "ref": "new:o", "course_id": "new:c", "period_id": "p1", "weekday": 2},
        {"op": "set_wishes", "student_id": "s1", "period_id": "p1", "weekday": 2, "offer_ids": ["o1", "new:o"]}
    ]));
    let other = result.created()["new:o"].clone();
    let wishes = |offers: &[&str]| json_value!({"op": "set_wishes", "student_id": "s1", "period_id": "p1", "weekday": 2, "offer_ids": offers});
    let lost = |operations| plan.prepare(operations).unwrap().losses().wishes;
    let exclude = json_value!({"op": "set_offer", "offer_id": "o1", "conditions": {"grades": [9]}});
    // Replaced, wanted again and then made unusable.
    let operations = json_value!([
        wishes(&[&other]),
        wishes(&["o1"]),
        exclude,
        wishes(&[&other])
    ]);
    assert_eq!(lost(operations), 1);
    // Only left out; the order before does not matter.
    let operations = json_value!([wishes(&[&other, "o1"]), wishes(&[&other])]);
    assert_eq!(lost(operations), 0);
    let operations = json_value!([wishes(&[&other]), exclude]);
    assert_eq!(lost(operations), 0);
}

#[test]
fn values_the_database_cannot_store_are_rejected_before_saving() {
    let mut plan = Plan::new();
    let nested = |depth: usize| {
        let text = format!("{}{}", "[".repeat(depth), "]".repeat(depth));
        json_value!({"tief": crate::domain::parse_json_value(&text).unwrap()})
    };
    plan.save(json_value!([
        {"op": "update_student", "student_id": "s1", "set_attributes": nested(1000)},
        {"op": "set_offer", "offer_id": "o1", "conditions": {"attributes": nested(1000)}},
    ]));
    let deep = nested(1001);
    for (operation, field) in [
        (
            json_value!({"op": "update_student", "student_id": "s1", "set_attributes": deep}),
            "set_attributes",
        ),
        (
            json_value!({"op": "set_student_year", "student_id": "s1", "start_year": 2026, "set_attributes": deep}),
            "set_attributes",
        ),
        (
            json_value!({"op": "create_student", "ref": "new:a", "first_name": "A", "last_name": "B", "gender": "male", "set_attributes": deep}),
            "set_attributes",
        ),
        (
            json_value!({"op": "set_offer", "offer_id": "o1", "conditions": {"attributes": deep}}),
            "conditions.attributes",
        ),
        (
            json_value!({"op": "create_school_year", "start_year": 2027, "source_year": 2026,
            "students": [{"student_id": "s1", "set_attributes": deep}]}),
            "students[0].set_attributes",
        ),
    ] {
        assert_eq!(plan.error(operation), is(field, "invalid"));
    }
    // The same limit applies to every other change, such as an import.
    let mut input = plan.now.input.clone();
    input.students[0].attributes = deep.as_object().unwrap().clone();
    let error = plan
        .app
        .prepare_change(&Context::background(), &plan.now, input);
    assert_eq!(describe(&error.unwrap_err()).code, "invalid");
}

#[test]
fn lists_do_not_pass_for_objects() {
    let plan = Plan::new();
    for (operation, field) in [
        (
            json_value!({"op": "set_offer", "offer_id": "o1", "conditions": []}),
            "conditions",
        ),
        (
            json_value!({"op": "create_school_year", "start_year": 2027, "source_year": 2026, "students": [["s1"]]}),
            "students[0]",
        ),
        (
            json_value!({"op": "create_period", "ref": "new:p", "name": "N", "start": "2027-02-01", "end": "2027-06-30",
                "source_period_id": "p1", "offers": [{"source_offer_id": "o1", "conditions": []}]}),
            "offers[0].conditions",
        ),
    ] {
        assert_eq!(plan.error(operation), is(field, "invalid"));
    }
}

#[test]
fn unreadable_nested_values_are_found_quickly() {
    let depth = 5_000;
    let text = format!("{}1{}", r#"{"a":"#.repeat(depth), "}".repeat(depth));
    let value = crate::domain::parse_json_value(&text).unwrap();
    let operation = json_value!({"op": "delete_period", "period_id": value});
    let started = std::time::Instant::now();
    let error = decode_operations(&json_value!([operation])).unwrap_err();
    let error = error.downcast_ref::<OperationErrors>().unwrap().first();
    assert_eq!(place(error), at(0, "period_id", "invalid"));
    assert!(started.elapsed().as_secs() < 5);
}

#[test]
fn wishes_move_up_before_a_lower_limit_counts() {
    let mut plan = Plan::new();
    let result = plan.save(json_value!([
        {"op": "create_course", "ref": "new:c", "name": "Schach"},
        {"op": "set_offer", "ref": "new:o", "course_id": "new:c", "period_id": "p1", "weekday": 2},
        {"op": "set_wishes", "student_id": "s1", "period_id": "p1", "weekday": 2, "offer_ids": ["o1", "new:o"]}
    ]));
    let other = result.created()["new:o"].clone();
    let limit = json_value!({"op": "update_period", "period_id": "p1", "max_wishes": 1});
    let delete = json_value!({"op": "delete_offer", "offer_id": "o1"});
    let exclude = json_value!({"op": "set_offer", "offer_id": "o1", "conditions": {"grades": [9]}});
    for first in [&delete, &exclude] {
        for operations in [json_value!([first, limit]), json_value!([limit, first])] {
            let result = plan.prepare(operations).unwrap();
            let wishes = &result.review().snapshot().input.wishes;
            assert_eq!(wishes.len(), 1);
            assert_eq!((&wishes[0].offer_id, wishes[0].priority), (&other, 1));
            assert_eq!(result.losses().wishes, 1);
        }
    }
    // Replacing the remaining wish is no further loss.
    let result = plan.prepare(json_value!([
        delete, limit,
        {"op": "set_offer", "ref": "new:n", "course_id": "c1", "period_id": "p1", "weekday": 2},
        {"op": "set_wishes", "student_id": "s1", "period_id": "p1", "weekday": 2, "offer_ids": ["new:n"]}
    ]));
    assert_eq!(result.unwrap().losses().wishes, 1);
    // Whether the list is set before or after the others change does not matter.
    let list = json_value!({"op": "set_wishes", "student_id": "s1", "period_id": "p1", "weekday": 2, "offer_ids": ["o1"]});
    for operations in [json_value!([limit, list]), json_value!([list, limit])] {
        assert_eq!(plan.prepare(operations).unwrap().losses().wishes, 0);
    }
    // Without a removed wish, the last one is lost as before.
    let result = plan.prepare(json_value!([limit])).unwrap();
    assert_eq!(result.review().snapshot().input.wishes[0].offer_id, "o1");
    assert_eq!(result.losses().wishes, 1);
}

#[test]
fn refused_references_do_not_hide_errors_of_stored_records() {
    let mut plan = Plan::new();
    plan.edit(|input| {
        let mut student = input.students[0].clone();
        student.id = "new:s".into();
        input.students.push(student);
    });
    let student = |reference: &str| json_value!({"op": "create_student", "ref": reference, "first_name": "", "last_name": "B", "gender": "male"});
    let errors = plan.errors(json_value!([
        student("new:s"),
        {"op": "update_student", "student_id": "new:s", "first_name": ""},
    ]));
    assert_eq!(
        errors,
        [at(0, "ref", "invalid"), at(1, "first_name", "invalid")]
    );
    // The first failure decides about the kind.
    let errors = plan.errors(json_value!([
        student("new:x"),
        {"op": "create_course", "ref": "new:x", "name": "A"},
        {"op": "update_student", "student_id": "new:x"},
        {"op": "update_course", "course_id": "new:x"},
    ]));
    let expected = [
        at(0, "first_name", "invalid"),
        at(1, "ref", "invalid"),
        at(3, "course_id", "not_found"),
    ];
    assert_eq!(errors, expected);
}

#[test]
fn wishes_survive_what_a_later_operation_revokes() {
    let mut plan = Plan::new();
    let result = plan.save(json_value!([
        {"op": "update_period", "period_id": "p1", "weekdays": [2, 3]},
        {"op": "create_course", "ref": "new:c", "name": "Schach"},
        {"op": "set_offer", "ref": "new:o", "course_id": "new:c", "period_id": "p1", "weekday": 2},
        {"op": "set_wishes", "student_id": "s1", "period_id": "p1", "weekday": 2, "offer_ids": ["o1", "new:o"]}
    ]));
    let other = result.created()["new:o"].clone();
    let part = |participates: bool| json_value!({"op": "set_participation", "student_id": "s1", "period_id": "p1", "participates": participates});
    let day = |weekday: i64| json_value!({"op": "set_offer", "offer_id": "o1", "weekday": weekday});
    let wishes = |offers: &[&str]| json_value!({"op": "set_wishes", "student_id": "s1", "period_id": "p1", "weekday": 2, "offer_ids": offers});
    for (end, revoke, lost) in [(part(false), part(true), 2), (day(3), day(2), 1)] {
        let result = plan.prepare(json_value!([end])).unwrap();
        assert_eq!(result.losses().wishes, lost, "{end}");
        let result = plan.prepare(json_value!([end, revoke])).unwrap();
        assert!(result.losses().is_empty(), "{end}");
        assert_eq!(
            result.review().snapshot().input.wishes,
            plan.now.input.wishes
        );
        // The same applies to lists set before or in between.
        let list = wishes(&[&other, "o1"]);
        assert!(plan.prepare(json_value!([list, end, revoke])).is_ok());
        let result = plan.prepare(json_value!([end, revoke, wishes(&[&other])]));
        assert_eq!(result.unwrap().losses().wishes, 0, "{end}");
    }
    // When exactly the list changes does not matter.
    let result = plan.prepare(json_value!([day(3), wishes(&[&other]), day(2)]));
    assert_eq!(result.unwrap().losses().wishes, 0);
    let result = plan.prepare(json_value!([day(3), wishes(&[&other])]));
    assert_eq!(result.unwrap().losses().wishes, 1);
    let result = plan.prepare(json_value!([day(3), wishes(&[]), day(2)]));
    assert_eq!(result.unwrap().losses().wishes, 2);
    // Not revoked, and the day is gone as well.
    let result = plan.prepare(json_value!([
        day(3),
        {"op": "update_period", "period_id": "p1", "weekdays": [3]}
    ]));
    let result = result.unwrap();
    assert!(result.review().snapshot().input.wishes.is_empty());
    assert_eq!(result.losses().wishes, 2);
}

#[test]
fn broken_wish_list_names_the_actual_reason() {
    let mut plan = Plan::new();
    let result = plan.save(json_value!([
        {"op": "create_course", "ref": "new:c", "name": "Schach"},
        {"op": "set_offer", "ref": "new:o", "course_id": "new:c", "period_id": "p1", "weekday": 2}
    ]));
    let other = result.created()["new:o"].clone();
    let list = json_value!({"op": "set_wishes", "student_id": "s1", "period_id": "p1", "weekday": 2, "offer_ids": ["o1", other]});
    let exclude = json_value!({"op": "set_offer", "offer_id": "o1", "conditions": {"grades": [9]}});
    let limit = json_value!({"op": "update_period", "period_id": "p1", "max_wishes": 1});
    let leave = json_value!({"op": "set_participation", "student_id": "s1", "period_id": "p1", "participates": false});
    for (operations, reason) in [
        (json_value!([list, exclude, limit]), "Klassenstufe"),
        (json_value!([list, limit]), "erlaubt: 1 bis 1"),
        (json_value!([list, leave]), "keine Schülerteilnahme"),
    ] {
        let error = plan.prepare(operations).unwrap_err();
        let error = error.downcast_ref::<OperationErrors>().unwrap().first();
        assert_eq!(place(error), at(0, "offer_ids", "invalid"));
        let hint = error.hint.as_ref().unwrap();
        assert!(hint.contains(reason), "{hint}");
    }
}

#[test]
fn a_copied_offer_can_be_wished_for_in_the_same_list() {
    let mut plan = Plan::new();
    let create = |offer: JsonValue| {
        json_value!({"op": "create_period", "ref": "new:p", "name": "Frühling", "start": "2027-02-01",
            "end": "2027-06-30", "source_period_id": "p1", "offers": [offer]})
    };
    let wish = json_value!({"op": "set_wishes", "student_id": "s1", "period_id": "new:p",
        "weekday": 2, "offer_ids": ["new:o"]});
    for (offer, code) in [
        (
            json_value!({"source_offer_id": "o1", "ref": "o"}),
            "invalid",
        ),
        (
            json_value!({"source_offer_id": "o1", "ref": "new:p"}),
            "invalid",
        ),
        (
            json_value!({"source_offer_id": "o1", "ref": "new:o", "selected": false}),
            "invalid",
        ),
    ] {
        // What follows from it is not reported.
        let errors = plan.errors(json_value!([create(offer.clone()), wish.clone()]));
        assert_eq!(errors, [at(0, "offers[0].ref", code)], "{offer}");
    }
    let offer = json_value!({"source_offer_id": "o1", "ref": "new:o"});
    let result = plan.save(json_value!([create(offer), wish]));
    let (period, offer) = (&result.created()["new:p"], &result.created()["new:o"]);
    assert_eq!(plan.wishes("s1", period, 2), [offer]);
}

#[test]
fn errors_name_the_records_they_are_about() {
    let plan = Plan::new();
    let error = plan
        .prepare(json_value!([
            {"op": "update_course", "course_id": "c9", "name": "x"},
            {"op": "set_offer", "offer_id": "o1", "course_id": "c9"},
            {"op": "set_wishes", "student_id": "s1", "period_id": "p1", "weekday": 2, "offer_ids": ["o9"]},
        ]))
        .unwrap_err();
    let errors = error.downcast_ref::<OperationErrors>().unwrap();
    let places: Vec<_> = errors.iter().map(place).collect();
    assert_eq!(
        places,
        [
            at(0, "course_id", "not_found"),
            at(1, "course_id", "invalid"),
            at(2, "offer_ids", "invalid"),
        ]
    );
    let last = errors.iter().last().unwrap();
    assert_eq!(last.error.references["offer_id"], ["o9"]);
}
