use crate::{guide, guide::Topic, tools::TOOLS};
use mittagsband_core::{
    application::{Current, Service},
    context::Context,
    store,
};
use serde_json::Value;
use std::collections::BTreeSet;

const PERIODS: &[u8] = include_bytes!("../../../examples/two-periods.json");
const BOTTLENECK: &[u8] = include_bytes!("../../../examples/evaluation/06-engpass.json");

/// Beispieldaten nach der Kennzeichnung des Codeblocks im Handbuch.
fn example(name: &str) -> (tempfile::TempDir, Service) {
    let ctx = Context::background();
    let directory = tempfile::tempdir().unwrap();
    let service = Service::new(directory.path(), None);
    match name {
        "zwei-perioden" => {
            let backup = store::decode_backup(&ctx, PERIODS).unwrap();
            service
                .restore_beside(&ctx, &Current::Missing, &backup)
                .unwrap();
        }
        "engpass" => {
            service.init(&ctx).unwrap();
            let empty = service.snapshot(&ctx).unwrap();
            let review = service
                .prepare_import(&ctx, &empty, BOTTLENECK, true)
                .unwrap();
            service.commit(&ctx, &review).unwrap();
        }
        _ => panic!("Unbekannte Beispieldaten: {name}"),
    }
    (directory, service)
}

fn answer(service: &Service, tool: &str, input: &str) -> anyhow::Result<String> {
    let tool = TOOLS.iter().find(|t| t.name == tool).unwrap();
    tool.run(service, &Context::background(), input)
}

/// `expected` ist ein Ausschnitt: Felder und Listeneinträge dürfen fehlen, nicht abweichen.
fn contains(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::Object(actual), Value::Object(expected)) => expected
            .iter()
            .all(|(key, value)| actual.get(key).is_some_and(|a| contains(a, value))),
        (Value::Array(actual), Value::Array(expected)) => {
            let mut rest = actual.iter();
            expected.is_empty() == actual.is_empty()
                && expected
                    .iter()
                    .all(|value| rest.any(|a| contains(a, value)))
        }
        _ => actual == expected,
    }
}

#[test]
fn every_example_of_the_guide_is_true() {
    let mut used = BTreeSet::new();
    for topic in Topic::ALL {
        let mut lines = topic.text().lines();
        while let Some(line) = lines.next() {
            let Some(name) = line.strip_prefix("```text ") else {
                continue;
            };
            let (_directory, service) = example(name);
            let block: Vec<_> = lines.by_ref().take_while(|l| *l != "```").collect();
            for pair in block.split(|line| line.is_empty()) {
                let [call, expected] = pair else {
                    panic!("Aufruf und Antwort erwartet: {pair:?}");
                };
                let (tool, input) = call.split_once(' ').unwrap();
                let expected = expected.strip_prefix("→ ").unwrap();
                let expected: Value = serde_json::from_str(expected).unwrap();
                let actual = answer(&service, tool, input).unwrap();
                let actual: Value = serde_json::from_str(&actual).unwrap();
                assert!(contains(&actual, &expected), "{call}\n{actual:#}");
                used.insert(tool);
            }
        }
    }
    // Jedes Werkzeug außer dem Handbuch selbst kommt in einem Beispiel vor.
    let tools: BTreeSet<_> = TOOLS.iter().map(|t| t.name).collect();
    let missing: Vec<_> = tools.difference(&used).copied().collect();
    assert_eq!(missing, ["get_guide"]);
}

#[test]
fn an_example_with_a_wrong_answer_is_noticed() {
    let actual = serde_json::json!({"total": 2, "items": [{"id": "a"}, {"id": "b"}]});
    for (expected, right) in [
        (serde_json::json!({"items": [{"id": "b"}]}), true),
        (
            serde_json::json!({"items": [{"id": "b"}, {"id": "a"}]}),
            false,
        ),
        (serde_json::json!({"items": []}), false),
        (serde_json::json!({"total": 3}), false),
        (serde_json::json!({"next": null}), false),
    ] {
        assert_eq!(contains(&actual, &expected), right, "{expected}");
    }
}

#[test]
fn the_guide_stays_short_and_names_only_what_exists() {
    // Sonst bekämen Agenten unter Windows einen anderen Text.
    assert!(!guide::INSTRUCTIONS.contains('\r'));
    let first = guide::INSTRUCTIONS.split("\n\n").next().unwrap();
    assert!(first.chars().count() < 512, "{}", first.chars().count());
    assert!(guide::INSTRUCTIONS.chars().count() < 4096);
    let tools: BTreeSet<_> = TOOLS.iter().map(|t| t.name).collect();
    let texts = Topic::ALL
        .map(Topic::text)
        .into_iter()
        .chain([guide::INSTRUCTIONS]);
    for text in texts {
        assert!(text.split_whitespace().count() <= 1500);
        let words = text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'));
        for word in words.filter(|w| {
            [
                "get_", "find_", "list_", "analyze_", "prepare_", "apply_", "start_a",
            ]
            .iter()
            .any(|start| w.starts_with(start))
        }) {
            assert!(tools.contains(word), "Unbekanntes Werkzeug {word}");
        }
    }
    for topic in Topic::ALL {
        assert!(topic.text().starts_with("# "));
        assert!(!topic.title().is_empty());
        let input = format!(r#"{{"topic": "{}"}}"#, topic.name());
        let (_directory, service) = example("engpass");
        assert_eq!(answer(&service, "get_guide", &input).unwrap(), topic.text());
    }
}

#[test]
fn schemas_are_flat_and_describe_every_field() {
    for tool in &TOOLS {
        let tool = tool.describe();
        assert!(
            tool.description
                .as_deref()
                .is_some_and(|d| d.chars().count() < 1024)
        );
        let hints = serde_json::to_value(tool.annotations.as_ref().unwrap()).unwrap();
        for (hint, value) in [
            ("readOnlyHint", true),
            ("destructiveHint", false),
            ("openWorldHint", false),
        ] {
            assert_eq!(hints[hint], value, "{} {hint}", tool.name);
        }
        let schema = Value::Object(tool.input_schema.as_ref().clone());
        assert_eq!(schema["type"], "object");
        assert_eq!(schema["additionalProperties"], false);
        for (name, field) in schema["properties"].as_object().unwrap() {
            let description = field["description"].as_str();
            assert!(
                description.is_some_and(|d| !d.is_empty()),
                "{} {name}",
                tool.name
            );
        }
        let text = schema.to_string();
        for foreign in [
            "$ref",
            "$defs",
            "$schema",
            "\"null\"",
            "null",
            "writeOnly",
            "int64",
        ] {
            assert!(!text.contains(foreign), "{} {foreign}: {text}", tool.name);
        }
    }
    let find = |name: &str| {
        let tool = TOOLS.iter().find(|t| t.name == name).unwrap().describe();
        Value::Object(tool.input_schema.as_ref().clone())
    };
    let students = find("find_students");
    let field = |name: &str| &students["properties"][name];
    assert_eq!(field("limit")["minimum"], 1);
    assert_eq!(field("limit")["maximum"], 200);
    assert_eq!(field("weekday")["maximum"], 7);
    assert_eq!(
        field("status")["enum"],
        serde_json::json!(["active", "inactive", "departed"])
    );
    assert_eq!(field("start_year").get("maximum"), None);
    assert_eq!(
        field("attribute_value")["anyOf"].as_array().unwrap().len(),
        3
    );
    assert_eq!(students.get("required"), None);
    assert_eq!(
        find("get_results")["required"],
        serde_json::json!(["period_id", "view"])
    );
}

#[test]
fn wrong_arguments_and_the_values_of_absent_fields() {
    let (_directory, service) = example("zwei-perioden");
    let code = |tool: &str, input: &str| {
        let error = answer(&service, tool, input).unwrap_err();
        mittagsband_core::application::describe(&error).code
    };
    for (tool, input) in [
        ("get_overview", r#"{"period_id": "current"}"#),
        ("get_guide", r#"{"topic": "operations"}"#),
        ("find_students", r#"{"period": "current"}"#),
        ("get_wishes", "{}"),
        ("get_results", r#"{"period_id": "current"}"#),
        ("find_students", r#"{"period_id": 1}"#),
    ] {
        assert_eq!(code(tool, input), "invalid", "{tool} {input}");
    }
    let null = r#"{"period_id": "current", "attribute": "haus", "attribute_value": null}"#;
    assert_eq!(code("find_students", null), "invalid");
    // Manche Agenten senden jedes freiwillige Feld als `null`.
    let sparse = r#"{"period_id": "current", "name": null, "limit": null, "include": null, "attribute": null, "attribute_value": null}"#;
    assert_eq!(
        answer(&service, "find_students", sparse).unwrap(),
        answer(&service, "find_students", r#"{"period_id": "current"}"#).unwrap()
    );
}

#[test]
fn no_answer_after_the_time_is_up() {
    let (_directory, service) = example("engpass");
    let guide = TOOLS.iter().find(|t| t.name == "get_guide").unwrap();
    let ctx = Context::background().with_timeout(std::time::Duration::ZERO);
    // Auch kein verspäteter Fehler, der von der abgelaufenen Zeit ablenkt.
    for input in [r#"{"topic": "model"}"#, r#"{"topic": "x"}"#] {
        let error = guide.run(&service, &ctx, input).unwrap_err();
        let error = mittagsband_core::application::describe(&error);
        assert_eq!(error.code, "time_limit");
    }
}

#[test]
fn options_select_the_directory() {
    let options = |args: &[&str]| crate::options(args.iter().map(Into::into));
    let own = std::env::temp_dir().join("Meine Planung");
    let found = options(&["--data-dir", own.to_str().unwrap()]).unwrap();
    assert_eq!(found, Some(own));
    assert!(options(&[]).unwrap().unwrap().ends_with(".mittagsband"));
    assert_eq!(options(&["--help"]).unwrap(), None);
    for wrong in [
        &["--data-dir"][..],
        &["--data-dir", ""],
        &["--db", "x"],
        &["planung"],
    ] {
        assert!(options(wrong).is_err(), "{wrong:?}");
    }
}
