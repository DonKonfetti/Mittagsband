use super::*;
use crate::{
    context::Context,
    domain::{JsonValue, parse_json_value},
};

fn fixture() -> Dataset {
    decode(
        &Context::background(),
        include_bytes!("../../../../examples/planning.json").as_slice(),
    )
    .unwrap()
}

#[test]
fn full_input_roundtrip_preserves_names_and_exact_attributes() {
    let ctx = Context::background();
    let mut data = fixture();
    data.students[0].attributes.insert(
        "number".into(),
        parse_json_value("9007199254740993").unwrap(),
    );
    data.student_years[0]
        .attributes
        .insert("decimal".into(), parse_json_value("1.000e+2").unwrap());
    let mut bytes = Vec::new();
    encode(&ctx, &mut bytes, &data).unwrap();
    let restored = decode(&ctx, bytes.as_slice()).unwrap();
    assert_eq!(restored, data);
    assert_eq!(
        restored.student_years[0].attributes["decimal"].to_string(),
        "1.000e+2"
    );
    assert_eq!(restored.students[0].display_name(), "Mira Beispiel");
}

#[test]
fn status_codes_are_explicit_and_unknown_codes_fail() {
    for (status, code, json) in [
        (StudentStatus::Active, 1, "\"active\""),
        (StudentStatus::Inactive, 2, "\"inactive\""),
        (StudentStatus::Departed, 3, "\"departed\""),
    ] {
        assert_eq!(status.database_code(), code);
        assert_eq!(StudentStatus::from_database_code(code).unwrap(), status);
        assert_eq!(serde_json::to_string(&status).unwrap(), json);
    }
    for code in [i64::MIN, -1, 0, 4, i64::MAX] {
        assert!(StudentStatus::from_database_code(code).is_err());
    }
}

#[test]
fn only_version_three_and_known_fields_are_accepted() {
    let ctx = Context::background();
    for input in [
        "{}",
        "[]",
        "null",
        r#"{"schema_version":2}"#,
        r#"{"schema_version":1,"groups":[]}"#,
        r#"{"schema_version":1,"group_periods":[]}"#,
    ] {
        assert!(decode(&ctx, input.as_bytes()).is_err(), "{input}");
    }
    let base = serde_json::to_value(fixture()).unwrap();
    for (field, value) in [
        ("name", serde_json::json!("Old name")),
        ("status", serde_json::json!("active")),
    ] {
        let mut bad = base.clone();
        bad["students"][0][field] = value;
        assert!(decode(&ctx, serde_json::to_vec(&bad).unwrap().as_slice()).is_err());
    }
    let mut bad = base;
    bad["restrictions"][1]["condition"]["attribute"]["source"] = serde_json::json!("group");
    assert!(decode(&ctx, serde_json::to_vec(&bad).unwrap().as_slice()).is_err());
}

#[test]
fn home_group_is_optional_normalized_and_always_written() {
    let ctx = Context::background();
    let base = serde_json::to_value(fixture()).unwrap();
    assert_eq!(base["student_years"][0]["home_group"], "Koalas");
    let read = |value: Option<serde_json::Value>| {
        let mut data = base.clone();
        let year = data["student_years"][0].as_object_mut().unwrap();
        year.remove("home_group");
        if let Some(value) = value {
            year.insert("home_group".into(), value);
        }
        let bytes = serde_json::to_vec(&data).unwrap();
        decode(&ctx, bytes.as_slice()).map(|d| d.student_years[0].home_group.clone())
    };
    use serde_json::json;
    for (value, expected) in [
        (None, ""),
        (Some(json!(null)), ""),
        (Some(json!("")), ""),
        (Some(json!(" \t")), ""),
        (Some(json!(" Rote Füchse\u{85}")), "Rote Füchse"),
        (Some(json!("Rote \n\tFüchse")), "Rote Füchse"),
        (Some(json!("Rote\0Füchse\u{1b}")), "Rote Füchse"),
    ] {
        assert_eq!(read(value.clone()).unwrap(), expected, "{value:?}");
    }
    assert!(read(Some(json!(7))).is_err());
    let mut data = fixture();
    data.student_years[0].home_group.clear();
    let text = serde_json::to_string(&data).unwrap();
    assert!(text.contains(r#""home_group":"""#));
    // A database edited by hand must not split a group invisibly.
    for name in ["Koalas ", "Rote  Füchse", "Rote\nFüchse", "Rote\0Füchse"] {
        data.student_years[0].home_group = name.into();
        let error = validate(&ctx, &data).unwrap_err();
        assert!(error.to_string().contains("Stammgruppe"), "{error}");
    }
}

#[test]
fn periods_use_inclusive_global_boundaries_and_school_year_window() {
    let ctx = Context::background();
    let mut data = fixture();
    data.periods[0].start = "2026-01-01".into();
    data.periods[0].end = "2027-12-31".into();
    validate(&ctx, &data).unwrap();
    for (start, end) in [
        ("2025-12-31", "2026-12-31"),
        ("2026-01-01", "2028-01-01"),
        ("2026-02-29", "2026-03-01"),
        ("2027-01-02", "2027-01-01"),
    ] {
        let mut bad = data.clone();
        bad.periods[0].start = start.into();
        bad.periods[0].end = end.into();
        assert!(validate(&ctx, &bad).is_err(), "{start} {end}");
    }
    data = fixture();
    data.school_years.push(SchoolYear { start_year: 2027 });
    let mut next = data.periods[0].clone();
    next.id = "p2".into();
    next.start_year = 2027;
    next.start = "2027-01-01".into();
    next.end = "2027-01-31".into();
    data.periods.push(next);
    validate(&ctx, &data).unwrap();
    data.periods[0].end = "2027-01-01".into();
    assert!(validate(&ctx, &data).is_err());
}

#[test]
fn inactive_and_departed_participants_remain_eligible() {
    let ctx = Context::background();
    for status in [StudentStatus::Inactive, StudentStatus::Departed] {
        let mut data = fixture();
        data.student_years[0].status = status;
        validate(&ctx, &data).unwrap();
    }
    let mut data = fixture();
    data.participations.clear();
    assert!(validate(&ctx, &data).is_err());
}

#[test]
fn school_year_attribute_overrides_false_and_missing_never_matches_false() {
    let ctx = Context::background();
    let mut data = fixture();
    data.students[0]
        .attributes
        .insert("basketball".into(), JsonValue::Bool(true));
    data.student_years[0]
        .attributes
        .insert("basketball".into(), JsonValue::Bool(false));
    assert!(validate(&ctx, &data).is_err());
    data.restrictions[1].condition = Condition::Attribute {
        attribute: "basketball".into(),
        value: JsonValue::Bool(false),
    };
    validate(&ctx, &data).unwrap();
    data.student_years[0].attributes.clear();
    assert!(validate(&ctx, &data).is_err());
    data.students[0].attributes.clear();
    assert!(validate(&ctx, &data).is_err());
}

#[test]
fn zero_capacity_does_not_invalidate_wishes() {
    let mut data = fixture();
    data.restrictions[0].condition = Condition::MaxParticipants { value: 0 };
    validate(&Context::background(), &data).unwrap();
}

#[test]
fn duplicate_entities_and_foreign_references_fail() {
    let ctx = Context::background();
    let base = fixture();
    let mut cases = vec![];
    let mut bad = base.clone();
    bad.school_years.push(bad.school_years[0].clone());
    cases.push(bad);
    let mut bad = base.clone();
    bad.students.push(bad.students[0].clone());
    cases.push(bad);
    let mut bad = base.clone();
    bad.student_years.push(bad.student_years[0].clone());
    cases.push(bad);
    let mut bad = base.clone();
    bad.participations.push(bad.participations[0].clone());
    cases.push(bad);
    let mut bad = base.clone();
    bad.student_years[0].start_year = 2025;
    cases.push(bad);
    let mut bad = base.clone();
    bad.offers[0].day_id = "other".into();
    cases.push(bad);
    let mut bad = base.clone();
    bad.wishes[0].priority = 3;
    cases.push(bad);
    let mut bad = base.clone();
    bad.wishes.push(bad.wishes[0].clone());
    cases.push(bad);
    let mut bad = base.clone();
    bad.restrictions.push(bad.restrictions[0].clone());
    cases.push(bad);
    let mut bad = base.clone();
    bad.students[0].first_name = " ".into();
    cases.push(bad);
    let mut bad = base.clone();
    bad.student_years[0].grade = 11;
    cases.push(bad);
    let mut bad = base;
    bad.days.push(Day {
        id: "d2".into(),
        period_id: "p1".into(),
        weekday: 3,
    });
    bad.wishes[0].day_id = "d2".into();
    cases.push(bad);
    for (index, bad) in cases.iter().enumerate() {
        assert!(validate(&ctx, bad).is_err(), "Fall {index}");
    }
}

#[test]
fn failed_export_writes_nothing_and_cancellation_is_propagated() {
    let mut data = fixture();
    data.schema_version = 2;
    let mut bytes = vec![];
    assert!(encode(&Context::background(), &mut bytes, &data).is_err());
    assert!(bytes.is_empty());
    let ctx = Context::background();
    ctx.cancel();
    assert!(
        validate(&ctx, &fixture())
            .unwrap_err()
            .downcast_ref::<crate::context::Cancelled>()
            .is_some()
    );
}

#[test]
fn names_do_not_define_identity() {
    let mut data = fixture();
    let mut same_name = data.students[0].clone();
    same_name.id = "s2".into();
    data.students.push(same_name);
    validate(&Context::background(), &data).unwrap();
}

#[test]
fn attribute_types_and_all_conditions_are_binding() {
    let ctx = Context::background();
    let mut data = fixture();
    data.restrictions.push(Restriction {
        offer_id: "o1".into(),
        condition: Condition::Grades { value: vec![3] },
    });
    data.restrictions.push(Restriction {
        offer_id: "o1".into(),
        condition: Condition::Genders {
            value: vec!["female".into()],
        },
    });
    validate(&ctx, &data).unwrap();
    data.student_years[0].grade = 4;
    assert!(validate(&ctx, &data).is_err());
    data.student_years[0].grade = 3;
    data.students[0].gender = "male".into();
    assert!(validate(&ctx, &data).is_err());
    data.students[0].gender = "female".into();
    data.student_years[0]
        .attributes
        .insert("basketball".into(), JsonValue::String("true".into()));
    assert!(validate(&ctx, &data).is_err());
}

#[test]
fn conditions_keep_exact_numeric_spelling_and_deep_attribute_trees() {
    let ctx = Context::background();
    let mut data = fixture();
    let deep = format!("{}1.000e+2{}", "[".repeat(500), "]".repeat(500));
    let value = parse_json_value(&deep).unwrap();
    data.student_years[0]
        .attributes
        .insert("tree".into(), value.clone());
    data.restrictions.push(Restriction {
        offer_id: "o1".into(),
        condition: Condition::Attribute {
            attribute: "tree".into(),
            value,
        },
    });
    let mut output = vec![];
    encode(&ctx, &mut output, &data).unwrap();
    let restored = decode(&ctx, output.as_slice()).unwrap();
    assert_eq!(restored, data);
    assert_eq!(
        restored.student_years[0].attributes["tree"].to_string(),
        deep
    );
}

#[test]
fn strict_shapes_reject_numeric_status_and_period_attribute_overrides() {
    let ctx = Context::background();
    let base = serde_json::to_value(fixture()).unwrap();
    let mut invalid = base.clone();
    invalid["student_years"][0]["status"] = serde_json::json!(1);
    assert!(decode(&ctx, serde_json::to_vec(&invalid).unwrap().as_slice()).is_err());
    let mut invalid = base;
    invalid["participations"][0]["attributes"] = serde_json::json!({"haus": 2});
    assert!(decode(&ctx, serde_json::to_vec(&invalid).unwrap().as_slice()).is_err());
}

#[test]
fn course_aliases_survive_roundtrip_and_cannot_collide_with_other_courses() {
    let ctx = Context::background();
    let mut data = fixture();
    data.course_aliases.push(CourseAlias {
        id: "old-course".into(),
        course_id: "c1".into(),
    });
    let mut output = vec![];
    encode(&ctx, &mut output, &data).unwrap();
    assert_eq!(decode(&ctx, output.as_slice()).unwrap(), data);
    data.course_aliases[0].course_id = "missing".into();
    assert!(validate(&ctx, &data).is_err());
}

/// A document with `depth` nested lists as attribute value.
fn deep_document(depth: usize) -> String {
    let data = fixture();
    let mut value = serde_json::to_value(&data).unwrap();
    value["students"][0]["attributes"] = serde_json::json!({"deep": "TIEF"});
    let deep = format!("{}5e0{}", "[".repeat(depth), "]".repeat(depth));
    value.to_string().replace("\"TIEF\"", &deep)
}

#[test]
fn depth_limit_includes_the_surrounding_document() {
    let ctx = Context::background();
    // Document, student list, student and attributes contribute four levels.
    let depth = crate::domain::MAX_JSON_DEPTH - 4;
    let data = decode(&ctx, deep_document(depth).as_bytes()).unwrap();
    let mut bytes = vec![];
    encode(&ctx, &mut bytes, &data).unwrap();
    assert_eq!(decode(&ctx, bytes.as_slice()).unwrap(), data);
    assert!(decode(&ctx, deep_document(depth + 1).as_bytes()).is_err());
}

#[test]
fn size_limit_is_the_same_for_import_and_export() {
    let ctx = Context::background();
    let limit = crate::domain::MAX_JSON_BYTES;
    let mut data = fixture();
    let mut bytes = vec![];
    encode(&ctx, &mut bytes, &data).unwrap();
    data.courses[0].leader = "x".repeat(limit - bytes.len() + data.courses[0].leader.len());
    bytes.clear();
    encode(&ctx, &mut bytes, &data).unwrap();
    assert_eq!(bytes.len(), limit);
    assert_eq!(decode(&ctx, bytes.as_slice()).unwrap(), data);
    // Additional white space counts as well.
    bytes.push(b' ');
    let error = decode(&ctx, bytes.as_slice()).unwrap_err();
    assert!(error.to_string().contains("32 MiB"));
    data.courses[0].leader.push('x');
    let mut output = b"previous output".to_vec();
    let error = encode(&ctx, &mut output, &data).unwrap_err();
    assert!(error.to_string().contains("32 MiB"));
    assert_eq!(output, b"previous output");
}

#[test]
fn read_and_write_errors_keep_their_cause() {
    struct Failed;
    impl std::io::Read for Failed {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("synthetic I/O failure"))
        }
    }
    impl std::io::Write for Failed {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("synthetic I/O failure"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let ctx = Context::background();
    let errors = [
        decode(&ctx, Failed).unwrap_err(),
        encode(&ctx, Failed, &fixture()).unwrap_err(),
    ];
    for error in errors {
        assert!(error.downcast_ref::<std::io::Error>().is_some());
    }
}

#[test]
fn records_must_be_objects() {
    let ctx = Context::background();
    for (list, record) in [
        ("courses", r#"["c1","Basketball"]"#),
        ("students", r#"["s1","Mira","Beispiel","female"]"#),
        ("wishes", "null"),
    ] {
        let text = format!(r#"{{"schema_version":1,"{list}":[{record}]}}"#);
        let error = decode_import(&ctx, text.as_bytes()).unwrap_err();
        let expected = format!("JSON-Import: {list}, Eintrag 1: Objekt erwartet");
        assert_eq!(error.to_string(), expected);
    }
}
