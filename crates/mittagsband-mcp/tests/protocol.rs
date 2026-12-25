//! Prüfungen am fertigen Programm mit beiden Fassungen des Protokolls.
mod common;

use common::Client;
use mittagsband_core::{
    application::{Current, Service},
    context::Context,
    store::{self, Snapshot},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const VERSIONS: [&str; 2] = ["2025-11-25", "2026-07-28"];

fn connect(directory: &Path, version: &str) -> (Client, Value) {
    let mut program = Command::new(env!("CARGO_BIN_EXE_mittagsband-mcp"));
    Client::connect(&mut program, directory, version)
}

fn backup() -> Snapshot {
    let file = include_bytes!("../../../examples/two-periods.json");
    store::decode_backup(&Context::background(), file.as_slice()).unwrap()
}

fn planning(backup: &Snapshot) -> (tempfile::TempDir, Service) {
    let directory = tempfile::tempdir().unwrap();
    let service = Service::new(directory.path(), None);
    let ctx = Context::background();
    service
        .restore_beside(&ctx, &Current::Missing, backup)
        .unwrap();
    (directory, service)
}

fn journal(directory: &Path) -> String {
    fs::read_to_string(directory.join("logs/mittagsband.log")).unwrap()
}

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn both_protocol_versions_offer_tools_and_guide() {
    let (directory, _) = planning(&backup());
    for version in VERSIONS {
        let (mut client, info) = connect(directory.path(), version);
        assert!(
            info["instructions"]
                .as_str()
                .unwrap()
                .contains("get_overview")
        );
        assert!(info["capabilities"]["tools"].is_object(), "{info}");

        let tools = client.request("tools/list", json!({}));
        let tools = tools["result"]["tools"].as_array().unwrap();
        let access = |hint: &str| {
            let tools = tools.iter().filter(|t| t["annotations"][hint] == true);
            tools
                .map(|t| t["name"].as_str().unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(tools.len(), 16);
        assert_eq!(access("readOnlyHint").len(), 12);
        assert_eq!(
            access("destructiveHint"),
            ["apply_plan", "apply_destructive_plan"]
        );
        assert!(access("openWorldHint").is_empty());
        let asks = tools
            .iter()
            .filter(|t| t["_meta"]["anthropic/requiresUserInteraction"] == true);
        let asks: Vec<_> = asks.map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(asks, ["apply_destructive_plan"]);

        let guides = client.request("resources/list", json!({}));
        let guides = guides["result"]["resources"].as_array().unwrap();
        assert_eq!(guides.len(), 8);
        for guide in guides {
            let content = client.request("resources/read", json!({"uri": guide["uri"]}));
            let (text, _) = client.call("get_guide", json!({"topic": guide["name"]}));
            assert_eq!(content["result"]["contents"][0]["text"], text);
        }

        let (text, failed) = client.call("get_overview", json!({}));
        assert!(!failed);
        assert_eq!(
            json(&text)["school_years"][1]["periods"][0]["period_id"],
            "current"
        );
        assert_eq!(client.finish(), "");
    }
    let journal = journal(directory.path());
    assert_eq!(journal.matches("Programm gestartet").count(), 2);
    assert_eq!(journal.matches("Programm beendet").count(), 2);
    assert_eq!(
        journal
            .matches(r#"Vorgang beendet vorgang="get_overview""#)
            .count(),
        2
    );
}

#[test]
fn mistakes_are_results_the_agent_can_correct() {
    let (directory, _) = planning(&backup());
    for version in VERSIONS {
        let (mut client, _) = connect(directory.path(), version);
        for (tool, arguments, code, field) in [
            (
                "get_wishes",
                json!({"period_id": "x"}),
                "not_found",
                json!("period_id"),
            ),
            (
                "get_wishes",
                json!({"period": "current"}),
                "invalid",
                Value::Null,
            ),
            (
                "find_students",
                json!({"period_id": "current", "limit": 201}),
                "invalid",
                json!("limit"),
            ),
        ] {
            let (text, failed) = client.call(tool, arguments);
            assert!(failed, "{text}");
            let error = json(&text);
            assert_eq!(error["code"], code);
            assert_eq!(error["field"], field);
            assert!(error["message"].as_str().is_some_and(|m| !m.is_empty()));
            assert_eq!(error["hint"].is_string(), code == "not_found");
        }
        // Weder Unbekanntes noch Unlesbares kostet die Verbindung.
        let answer = client.request("tools/call", json!({"name": "delete_everything"}));
        assert_eq!(answer["error"]["code"], -32602);
        client.send("kein JSON");
        assert!(!client.call("get_overview", json!({})).1);
        assert_eq!(client.finish(), "");
    }
}

#[test]
fn without_a_plan_no_file_appears() {
    for version in VERSIONS {
        let parent = tempfile::tempdir().unwrap();
        for directory in [parent.path().to_path_buf(), parent.path().join("fehlt")] {
            let (mut client, _) = connect(&directory, version);
            let (text, failed) = client.call("get_overview", json!({}));
            assert!(!failed);
            assert_eq!(json(&text)["status"], "not_initialized");
            let (text, failed) = client.call("find_students", json!({"start_year": 2026}));
            assert!(failed);
            assert_eq!(json(&text)["code"], "not_initialized");
            for (tool, arguments, code) in [
                (
                    "prepare_changes",
                    json!({"base_revision": "x", "operations": [{"op": "create_school_year", "start_year": 2026}]}),
                    "not_initialized",
                ),
                (
                    "prepare_import",
                    json!({"base_revision": "x", "data": {"schema_version": 1}}),
                    "not_initialized",
                ),
                ("prepare_restore", json!({"file": "x.json"}), "not_found"),
                (
                    "export_file",
                    json!({"kind": "backup", "file": "x.json"}),
                    "not_initialized",
                ),
                (
                    "apply_plan",
                    json!({"plan_id": "plan_x", "summary": "x"}),
                    "plan_unknown",
                ),
            ] {
                let (text, failed) = client.call(tool, arguments);
                assert!(failed);
                assert_eq!(json(&text)["code"], code, "{tool}");
            }
            assert_eq!(client.finish(), "");
        }
        assert_eq!(fs::read_dir(parent.path()).unwrap().count(), 0);
    }
}

#[test]
fn every_call_reads_the_current_plan() {
    let (directory, service) = planning(&backup());
    let ctx = Context::background();
    let (mut client, _) = connect(directory.path(), VERSIONS[0]);
    let query = json!({"start_year": 2026, "limit": 1});
    let first = json(&client.call("find_students", query.clone()).0);
    let mut following = query.clone();
    following["cursor"] = first["next_cursor"].clone();
    let second = json(&client.call("find_students", following.clone()).0);
    assert_eq!(second["items"][0]["student_id"], "student-b");

    let old = service.snapshot(&ctx).unwrap();
    let mut input = old.input.clone();
    input.students[0].last_name = "Neu".into();
    let review = service.prepare_change(&ctx, &old, input).unwrap();
    service.commit(&ctx, &review).unwrap();

    let (text, failed) = client.call("find_students", following);
    assert!(failed);
    assert_eq!(json(&text)["code"], "conflict");
    let changed = json(
        &client
            .call("find_students", json!({"start_year": 2026, "name": "neu"}))
            .0,
    );
    assert_eq!(changed["total"], 1);
    assert_ne!(changed["revision"], first["revision"]);
    client.finish();
}

/// Eine gesperrte Datenbank hält den Aufruf auf, bis der Agent ihn abbricht.
#[test]
fn a_cancelled_call_ends_and_the_connection_stays() {
    for version in VERSIONS {
        let (directory, service) = planning(&backup());
        let (mut client, _) = connect(directory.path(), version);
        let lock = rusqlite::Connection::open(service.active_path().unwrap()).unwrap();
        lock.execute_batch("PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE")
            .unwrap();
        let slow = client.start(
            "tools/call",
            json!({"name": "get_overview", "arguments": {}}),
        );
        let notice = json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": slow}});
        client.send(&notice.to_string());
        // Diese Antwort überholt den aufgehaltenen Aufruf; für ihn selbst kommt keine mehr.
        assert!(!client.call("get_guide", json!({"topic": "model"})).1);
        drop(lock);
        assert!(!client.call("get_overview", json!({})).1);
        client.finish();
        let journal = journal(directory.path());
        assert!(
            journal.contains(r#"vorgang="get_overview""#) && journal.contains(r#"code="canceled""#),
            "{journal}"
        );
    }
}

#[test]
fn the_end_of_the_connection_ends_a_running_call() {
    let (directory, service) = planning(&backup());
    let (mut client, _) = connect(directory.path(), VERSIONS[0]);
    let lock = rusqlite::Connection::open(service.active_path().unwrap()).unwrap();
    lock.execute_batch("PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE")
        .unwrap();
    client.start(
        "tools/call",
        json!({"name": "get_overview", "arguments": {}}),
    );
    // Ohne Antwort an einen Agenten, der nicht mehr zuhört, und ohne hängenden Prozess.
    client.abandon();
    drop(lock);
}

/// Ein Agent kann stdin schließen, stdout offen lassen und nichts mehr lesen.
/// `rmcp` wartet dann fünf Sekunden auf die Antworten, das Programm danach noch zwei.
#[test]
fn unread_answers_do_not_keep_the_server_alive() {
    let directory = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_mittagsband-mcp"))
        .arg("--data-dir")
        .arg(directory.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let start = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
        "protocolVersion": VERSIONS[0], "capabilities": {},
        "clientInfo": {"name": "test", "version": "1"},
    }});
    writeln!(stdin, "{start}").unwrap();
    writeln!(
        stdin,
        "{}",
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
    )
    .unwrap();
    // Zusammen mehr, als eine Pipe auf irgendeiner Plattform aufnimmt.
    for id in 1..=100 {
        let request = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": "get_guide", "arguments": {"topic": "results"}}});
        writeln!(stdin, "{request}").unwrap();
    }
    drop(stdin);
    let end = Instant::now() + Duration::from_secs(40);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() > end {
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    if status.is_none() {
        child.kill().unwrap();
        child.wait().unwrap();
    }
    assert!(status.is_some_and(|s| s.success()), "{status:?}");
}

/// Ruft ein Werkzeug auf, das gelingen muss.
fn done(client: &mut Client, tool: &str, arguments: Value) -> Value {
    let (text, failed) = client.call(tool, arguments);
    assert!(!failed, "{tool}: {text}");
    json(&text)
}

fn revision(client: &mut Client) -> Value {
    done(client, "get_overview", json!({}))["revision"].clone()
}

fn prepare(client: &mut Client, operations: Value) -> Value {
    let base = revision(client);
    let arguments = json!({"base_revision": base, "operations": operations});
    done(client, "prepare_changes", arguments)
}

/// So, wie der Plan es verlangt.
fn arguments(plan: &Value) -> Value {
    let mut arguments = json!({"plan_id": plan["plan_id"], "summary": plan["summary"]});
    if plan["requires"] == "apply_destructive_plan" {
        arguments["expected_losses"] = plan["losses"].clone();
    }
    arguments
}

fn save(client: &mut Client, plan: &Value) -> Value {
    let saved = done(client, plan["requires"].as_str().unwrap(), arguments(plan));
    assert_eq!(saved["status"], "saved");
    saved
}

/// Vom leeren Ordner bis zu den Wünschen im zweiten Schuljahr, ohne Oberfläche und CLI.
#[test]
fn two_school_years_from_nothing_to_wishes() {
    for version in VERSIONS {
        let directory = tempfile::tempdir().unwrap();
        let (mut client, _) = connect(directory.path(), version);
        let client = &mut client;
        let first = done(client, "initialize_planning", json!({}));
        assert_eq!(first["status"], "created");
        assert_eq!(
            done(client, "initialize_planning", json!({})),
            json!({"status": "already_initialized", "revision": first["revision"]})
        );

        let mut operations = vec![json!({"op": "create_school_year", "start_year": 2026})];
        for (i, grade) in [3, 4, 10].into_iter().enumerate() {
            let student = format!("new:kind-{i}");
            operations.push(json!({"op": "create_student", "ref": student,
                "first_name": format!("Kind {i}"), "last_name": "Beispiel", "gender": "female"}));
            operations.push(json!({"op": "set_student_year", "student_id": student,
                "start_year": 2026, "grade": grade, "home_group": "Koalas"}));
        }
        operations.push(
            json!({"op": "create_period", "ref": "new:herbst", "name": "Herbst",
            "start": "2026-09-01", "end": "2027-01-31", "weekdays": [2], "max_wishes": 2}),
        );
        for (course, places) in [("schach", 2), ("judo", 5)] {
            operations.push(
                json!({"op": "create_course", "ref": format!("new:{course}"), "name": course}),
            );
            operations.push(json!({"op": "set_offer", "ref": format!("new:{course}-di"),
                "course_id": format!("new:{course}"), "period_id": "new:herbst", "weekday": 2,
                "conditions": {"max_participants": places}}));
        }
        operations.push(
            json!({"op": "set_wishes", "student_id": "new:kind-0", "period_id": "new:herbst",
            "weekday": 2, "offer_ids": ["new:judo-di", "new:schach-di"]}),
        );
        let plan = prepare(client, operations.into());
        assert_eq!(plan["requires"], "apply_plan");
        let saved = save(client, &plan);
        let created = |name: &str| saved["created"][name].clone();
        let analysis = done(
            client,
            "analyze_period",
            json!({"period_id": created("new:herbst")}),
        );
        assert_eq!(analysis["feasible"], true);

        let plan = prepare(
            client,
            json!([
                {"op": "create_school_year", "start_year": 2027, "source_year": 2026,
                 "students": [{"student_id": created("new:kind-1"), "home_group": "Eulen"}]},
                {"op": "create_period", "ref": "new:p2", "name": "Herbst", "start": "2027-09-01",
                 "end": "2028-01-31", "source_period_id": created("new:herbst"),
                 "offers": [{"source_offer_id": created("new:judo-di"), "ref": "new:judo-2"},
                            {"source_offer_id": created("new:schach-di"), "selected": false}]},
                {"op": "set_wishes", "student_id": created("new:kind-0"), "period_id": "new:p2",
                 "weekday": 2, "offer_ids": ["new:judo-2"]},
            ]),
        );
        assert_eq!(plan["base_revision"], Value::Null);
        assert_eq!(plan["consequences_by_effect"]["left_out"], 2);
        assert_eq!(plan["consequences_by_effect"]["taken_over"], 3);
        let next = save(client, &plan);
        let period = &next["created"]["new:p2"];
        let wishes = done(client, "get_wishes", json!({"period_id": period}));
        assert_eq!(wishes["total"], 1);
        assert_eq!(wishes["items"][0]["wishes"][0]["course_name"], "judo");
        let students = done(
            client,
            "find_students",
            json!({"period_id": period, "home_group": "Eulen"}),
        );
        assert_eq!(
            (&students["total"], &students["items"][0]["grade"]),
            (&json!(1), &json!(5))
        );
        assert_eq!(revision(client), next["revision"]);
    }
}

#[test]
fn plans_are_saved_once_and_never_over_other_changes() {
    let (directory, service) = planning(&backup());
    let ctx = Context::background();
    let (mut client, _) = connect(directory.path(), VERSIONS[1]);
    let client = &mut client;
    let rename = |name: &str| json!([{"op": "update_course", "course_id": "chess", "name": name}]);
    let plan = prepare(client, rename("Schach 1"));
    let other = prepare(client, rename("Schach 2"));
    let saved = save(client, &plan);
    assert_eq!(saved["revision"], revision(client));
    assert_eq!(save(client, &plan), saved);
    let shown = done(client, "get_plan", json!({"plan_id": plan["plan_id"]}));
    assert_eq!(shown, saved);
    let (text, failed) = client.call("apply_plan", arguments(&other));
    assert!(failed);
    let error = json(&text);
    assert_eq!(error["code"], "conflict");
    assert_eq!(error["references"]["base_revision"][0], saved["revision"]);

    // Ein anderer Plan mit demselben Ergebnis: nichts zu speichern, und das steht auch da.
    let remove = json!([{"op": "delete_period", "period_id": "current"}]);
    let [first, second] = [(); 2].map(|()| prepare(client, remove.clone()));
    let gone = save(client, &first);
    let already = done(client, "apply_destructive_plan", arguments(&second));
    assert_eq!(already["status"], "already_stored");
    assert_eq!(already["revision"], gone["revision"]);
    assert_eq!(already["backup"], Value::Null);
    let back = done(client, "prepare_restore", json!({"file": gone["backup"]}));
    save(client, &back);

    // Ein anderes Programm speichert zwischen Vorschau und Übernahme.
    let plan = prepare(client, rename("Schach 3"));
    let old = service.snapshot(&ctx).unwrap();
    let mut input = old.input.clone();
    input.students[0].last_name = "Fremd".into();
    let review = service.prepare_change(&ctx, &old, input).unwrap();
    let stored = service.commit(&ctx, &review).unwrap();
    let (text, _) = client.call("apply_plan", arguments(&plan));
    assert_eq!(json(&text)["code"], "conflict");
    let base = json!({"base_revision": saved["revision"], "operations": rename("Schach 4")});
    let (text, _) = client.call("prepare_changes", base);
    assert_eq!(json(&text)["code"], "conflict");
    assert_eq!(service.snapshot(&ctx).unwrap(), stored);
}

#[test]
fn nothing_gets_lost_without_its_own_tool_and_a_backup() {
    let (directory, service) = planning(&backup());
    let ctx = Context::background();
    let before = service.snapshot(&ctx).unwrap();
    let (mut client, _) = connect(directory.path(), VERSIONS[0]);
    let client = &mut client;
    let exported = done(
        client,
        "export_file",
        json!({"kind": "backup", "file": "s.json"}),
    );
    let mut plans = vec![];
    for operation in [
        json!({"op": "delete_period", "period_id": "current"}),
        json!({"op": "delete_school_year", "start_year": 2026}),
        json!({"op": "set_wishes", "student_id": "student-a", "period_id": "current", "weekday": 2, "offer_ids": []}),
        json!({"op": "update_student", "student_id": "student-a", "remove_attributes": ["unbekannt"]}),
        json!({"op": "delete_offer", "offer_id": "new-tue-sport"}),
    ] {
        let base = json!({"base_revision": revision(client), "operations": [operation]});
        let (text, failed) = client.call("prepare_changes", base);
        if !failed {
            plans.push(json(&text));
        }
    }
    assert_eq!(plans.len(), 4);
    plans.push(prepare(
        client,
        json!([{"op": "update_course", "course_id": "chess", "name": "Neu"}]),
    ));
    let harmless = plans.pop().unwrap();
    for plan in &plans {
        assert_eq!(plan["requires"], "apply_destructive_plan", "{plan}");
        let given = json!({"plan_id": plan["plan_id"], "summary": plan["summary"]});
        let (text, failed) = client.call("apply_plan", given.clone());
        assert!(failed);
        assert_eq!(json(&text)["code"], "data_loss");
        let (text, failed) = client.call("apply_destructive_plan", given);
        assert!(failed, "{text}");
    }
    // Ohne Sicherung kein Datenverlust.
    let copies = directory.path().join("sicherungen");
    fs::write(&copies, "").unwrap();
    let (text, failed) = client.call("apply_destructive_plan", arguments(&plans[0]));
    assert!(failed);
    assert_eq!(json(&text)["code"], "not_saved");
    assert_eq!(service.snapshot(&ctx).unwrap(), before);
    fs::remove_file(&copies).unwrap();
    // Was nichts kostet, braucht auch keine.
    assert_eq!(harmless["requires"], "apply_plan");

    let saved = save(client, &plans[0]);
    let copy = saved["backup"].as_str().unwrap();
    assert!(Path::new(copy).starts_with(&copies));
    assert_ne!(service.snapshot(&ctx).unwrap(), before);
    // Und wieder zurück, aus beiden Dateien.
    let plan = done(client, "prepare_restore", json!({"file": copy}));
    assert_eq!(plan["requires"], "apply_destructive_plan");
    assert_eq!(plan["consequences_by_effect"]["created"], plan["total"]);
    let items = plan["items"].as_array().unwrap();
    assert!(items.iter().any(|item| item["record"] == "period"));
    save(client, &plan);
    assert!(service.snapshot(&ctx).unwrap().same_records(&before));
    let plan = done(client, "prepare_restore", json!({"file": exported["path"]}));
    assert_eq!(plan["status"], "unchanged");
    assert_eq!(plan["items"], Value::Null);
    // Auch wenn nichts übrig bleibt, erfährt der Agent den Grund.
    let wish =
        json!({"student_id": "student-a", "day_id": "new-tue", "offer_id": "fehlt", "priority": 1});
    let data = json!({"schema_version": 1, "wishes": [wish]});
    let base = json!({"base_revision": revision(client), "data": data});
    let plan = done(client, "prepare_import", base);
    assert_eq!(plan["status"], "unchanged");
    assert_eq!(plan["requires"], Value::Null);
    assert_eq!(plan["items"][0]["effect"], "rejected");
}

#[test]
fn faulty_operations_are_all_reported() {
    let (directory, _) = planning(&backup());
    let (mut client, _) = connect(directory.path(), VERSIONS[1]);
    let base = revision(&mut client);
    let mut call = |operations: Value| {
        let base = json!({"base_revision": base, "operations": operations});
        let (text, failed) = client.call("prepare_changes", base);
        assert!(failed, "{text}");
        json(&text)
    };
    let error = call(json!([
        {"op": "set_wishes", "student_id": "student-b", "period_id": "current", "weekday": 4,
         "offer_ids": ["new-thu-sport"]},
        {"op": "update_course", "course_id": "chess", "name": "Neu"},
        {"op": "delete_offer", "offer_id": "x"},
    ]));
    assert_eq!(
        (&error["code"], &error["errors_total"]),
        (&json!("invalid"), &json!(2))
    );
    let errors = error["errors"].as_array().unwrap();
    assert_eq!(errors[0]["operation_index"], 0);
    assert_eq!(errors[0]["references"]["offer_id"][0], "new-thu-sport");
    assert_eq!(errors[1]["operation_index"], 2);
    assert!(errors[1]["hint"].as_str().unwrap().contains("list_courses"));
    // Manche Agenten senden jedes freiwillige Feld als `null`.
    let error =
        call(json!([{"op": "update_course", "course_id": "chess", "name": "Neu", "leader": null}]));
    let error = &error["errors"][0];
    assert_eq!(error["field"], "leader");
    assert!(error["hint"].as_str().unwrap().contains("weglassen"));
    // Auch sehr viele Fehler passen in eine Antwort.
    let many: Vec<_> = (0..500)
        .map(|_| json!({"op": "delete_offer", "offer_id": "x"}))
        .collect();
    let error = call(many.into());
    assert_eq!(error["errors_total"], 500);
    assert!(error["errors"].as_array().unwrap().len() < 500);
    assert!(error.to_string().len() < 45_000);
}

#[test]
fn files_only_in_named_directories() {
    let (directory, _) = planning(&backup());
    let other = tempfile::tempdir().unwrap();
    let mut program = Command::new(env!("CARGO_BIN_EXE_mittagsband-mcp"));
    program.arg("--allow-dir").arg(other.path());
    let (mut client, _) = Client::connect(&mut program, directory.path(), VERSIONS[1]);
    let client = &mut client;
    let overview = done(client, "get_overview", json!({}));
    let directories = overview["exchange_directories"].as_array().unwrap();
    assert_eq!(directories.len(), 2);
    let list = other.path().join("liste.csv");
    let query = json!({"kind": "course_lists", "period_id": "previous", "file": list});
    let written = done(client, "export_file", query.clone());
    assert_eq!(written["rows"], 4);
    assert!(!written.to_string().contains("Beispielkind"));
    assert!(
        fs::read(&list)
            .unwrap()
            .starts_with("\u{feff}Wochentag;".as_bytes())
    );
    assert_eq!(
        json(&client.call("export_file", query).0)["code"],
        "file_exists"
    );
    let outside = directory.path().join("liste.csv");
    let query = json!({"kind": "course_lists", "period_id": "previous", "file": outside});
    assert_eq!(
        json(&client.call("export_file", query).0)["code"],
        "path_not_allowed"
    );
    assert!(!outside.exists());

    let data = json!({"schema_version": 1, "courses": [{"id": "neu", "name": "Neu"}]});
    fs::write(other.path().join("daten.json"), data.to_string()).unwrap();
    let base = revision(client);
    let from_file = json!({"base_revision": base, "file": other.path().join("daten.json")});
    let from_file = done(client, "prepare_import", from_file);
    let from_data = done(
        client,
        "prepare_import",
        json!({"base_revision": base, "data": data}),
    );
    assert_eq!(from_file["summary"], "Neu: 1 Kurs.");
    assert_eq!(from_file["items"], from_data["items"]);
    for wrong in [
        json!({"base_revision": base}),
        json!({"base_revision": base, "data": data, "file": "daten.json"}),
    ] {
        assert_eq!(
            json(&client.call("prepare_import", wrong).0)["code"],
            "invalid"
        );
    }
}

/// Ein Abbruch während des Speicherns lässt den Stand ganz alt oder ganz neu, und derselbe Aufruf
/// klärt, was gilt.
#[test]
fn a_cancelled_save_can_be_repeated() {
    let (directory, service) = planning(&backup());
    let (mut client, _) = connect(directory.path(), VERSIONS[0]);
    let plan = prepare(
        &mut client,
        json!([{"op": "update_course", "course_id": "chess", "name": "Neu"}]),
    );
    let before = service.snapshot(&Context::background()).unwrap();
    // Lesen geht noch, Schreiben nicht.
    let lock = rusqlite::Connection::open(service.active_path().unwrap()).unwrap();
    lock.execute_batch("BEGIN IMMEDIATE").unwrap();
    let slow = client.start(
        "tools/call",
        json!({"name": "apply_plan", "arguments": arguments(&plan)}),
    );
    std::thread::sleep(Duration::from_millis(100));
    let notice = json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": slow}});
    client.send(&notice.to_string());
    assert!(!client.call("get_guide", json!({"topic": "model"})).1);
    drop(lock);
    // Der abgebrochene Aufruf hat ganz oder gar nicht gespeichert.
    let mut renamed = before.clone();
    let course = renamed.input.courses.iter_mut().find(|c| c.id == "chess");
    course.unwrap().name = "Neu".into();
    // Bis dahin kann er die Datenbank noch sperren.
    let end = Instant::now() + Duration::from_secs(10);
    let now = loop {
        match service.snapshot(&Context::background()) {
            Ok(now) => break now,
            Err(error) => assert!(Instant::now() < end, "{error:#}"),
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(now.same_records(&before) || now.same_records(&renamed));
    let saved = save(&mut client, &plan);
    assert_eq!(saved["revision"], revision(&mut client));
    let stored = service.snapshot(&Context::background()).unwrap();
    assert!(stored.same_records(&renamed));
    client.finish();
}

#[test]
fn the_end_of_the_connection_does_not_damage_the_plan() {
    let (directory, service) = planning(&backup());
    let before = service.snapshot(&Context::background()).unwrap();
    let ctx = Context::background();
    let mut input = before.input.clone();
    input.periods.retain(|p| p.id != "current");
    let review = service.prepare_change(&ctx, &before, input).unwrap();
    let (mut client, _) = connect(directory.path(), VERSIONS[1]);
    let plan = prepare(
        &mut client,
        json!([{"op": "delete_period", "period_id": "current"}]),
    );
    client.start(
        "tools/call",
        json!({"name": "apply_destructive_plan", "arguments": arguments(&plan)}),
    );
    // Die fertige Sicherung zeigt, dass der Vorgang läuft; als Nächstes speichert er.
    let backups = || -> Vec<_> {
        let entries = fs::read_dir(directory.path().join("sicherungen"));
        let paths = entries.into_iter().flatten().map(|e| e.unwrap().path());
        paths
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
            .collect()
    };
    let end = Instant::now() + Duration::from_secs(10);
    while backups().is_empty() {
        assert!(Instant::now() < end, "Keine Sicherung");
        std::thread::sleep(Duration::from_millis(1));
    }
    client.abandon();
    // Gespeichert ist der ganze Plan oder nichts.
    let after = service.snapshot(&ctx).unwrap();
    assert!(after == before || after.same_records(review.snapshot()));
    let backups = backups();
    assert_eq!(backups.len(), 1);
    let kept = store::decode_backup(&ctx, fs::File::open(&backups[0]).unwrap()).unwrap();
    assert!(kept.same_records(&before));
}

/// Namen, Gruppen, Merkmale und Eingaben erscheinen nur in Antworten, die danach fragen.
#[test]
fn personal_data_stays_out_of_logs_and_figures() {
    const SECRETS: [&str; 7] = [
        "Xaverine",
        "Quellental",
        "Zyrill",
        "Wachtelfels",
        "Geheimgruppe",
        "geheim_merkmal",
        "Suchbegriff",
    ];
    let mut backup = backup();
    for (student, name) in backup
        .input
        .students
        .iter_mut()
        .zip([["Xaverine", "Quellental"], ["Zyrill", "Wachtelfels"]])
    {
        [student.first_name, student.last_name] = name.map(Into::into);
    }
    for year in &mut backup.input.student_years {
        year.home_group = "Geheimgruppe".into();
        let value = year.attributes["haus"].clone();
        year.attributes.insert("geheim_merkmal".into(), value);
    }
    let (directory, _) = planning(&backup);
    let (mut client, _) = connect(directory.path(), VERSIONS[1]);
    for (tool, arguments) in [
        ("get_overview", json!({})),
        ("analyze_period", json!({"period_id": "current"})),
        (
            "get_results",
            json!({"period_id": "previous", "view": "summary"}),
        ),
        ("list_courses", json!({"period_id": "current"})),
    ] {
        let (text, failed) = client.call(tool, arguments);
        assert!(!failed, "{text}");
        for secret in SECRETS {
            assert!(!text.contains(secret), "{tool} nennt {secret}");
        }
    }
    let named = [
        ("find_students", json!({"period_id": "current"})),
        ("get_wishes", json!({"period_id": "current"})),
        (
            "get_wish_options",
            json!({"period_id": "current", "student_id": "student-a"}),
        ),
        (
            "get_results",
            json!({"period_id": "previous", "view": "course_lists"}),
        ),
        (
            "get_results",
            json!({"period_id": "previous", "view": "student_lists"}),
        ),
        (
            "get_results",
            json!({"period_id": "previous", "view": "run_details"}),
        ),
    ];
    for (tool, arguments) in named {
        let (text, failed) = client.call(tool, arguments);
        assert!(!failed && text.contains("Xaverine"), "{text}");
        for secret in ["Geheimgruppe", "geheim_merkmal"] {
            assert!(!text.contains(secret), "{tool} nennt {secret}");
        }
    }
    let all = json!({"period_id": "current", "include": ["home_group", "attributes"]});
    let (text, _) = client.call("find_students", all);
    assert!(text.contains("Geheimgruppe") && text.contains("geheim_merkmal"));
    // Fehler nennen Eingaben und vorhandene Gruppen nur dem Agenten.
    for arguments in [
        json!({"period_id": "current", "home_group": "Suchbegriff"}),
        json!({"period_id": "current", "attribute": "Suchbegriff"}),
        json!({"period_id": "Suchbegriff"}),
        json!({"period_id": ["Suchbegriff"]}),
        json!({"Suchbegriff": true}),
    ] {
        assert!(client.call("find_students", arguments).1);
    }
    // Auch Pläne und Dateien hinterlassen keine Namen im Protokoll.
    let plan = prepare(
        &mut client,
        json!([
            {"op": "update_student", "student_id": "student-a", "first_name": "Suchbegriff"},
            {"op": "set_wishes", "student_id": "student-a", "period_id": "current", "weekday": 2, "offer_ids": []},
        ]),
    );
    let text = plan["summary"].to_string();
    assert!(
        SECRETS.iter().all(|secret| !text.contains(secret)),
        "{text}"
    );
    save(&mut client, &plan);
    for (tool, arguments) in [
        (
            "export_file",
            json!({"kind": "backup", "file": "Suchbegriff.txt"}),
        ),
        ("prepare_restore", json!({"file": "Suchbegriff.json"})),
        (
            "prepare_import",
            json!({"base_revision": "x", "data": {"Suchbegriff": 1}}),
        ),
        (
            "prepare_changes",
            json!({"base_revision": revision(&mut client), "operations": [
            {"op": "update_student", "student_id": "Suchbegriff"}, {"op": "Suchbegriff"}]}),
        ),
        (
            "prepare_import",
            json!({"base_revision": revision(&mut client), "data": {"schema_version": 1,
            "students": [{"id": "Suchbegriff", "first_name": "Suchbegriff"}]}}),
        ),
        (
            "apply_plan",
            json!({"plan_id": "Suchbegriff", "summary": "Suchbegriff"}),
        ),
    ] {
        assert!(client.call(tool, arguments).1, "{tool}");
    }
    let errors = client.finish();
    let journal = journal(directory.path());
    let folder = directory.path().file_name().unwrap().to_str().unwrap();
    for secret in SECRETS
        .into_iter()
        .chain(["student-a", "current", "Schach", folder])
    {
        assert!(!errors.contains(secret), "stderr nennt {secret}");
        assert!(
            !journal.contains(secret),
            "Das Betriebsprotokoll nennt {secret}"
        );
    }
    assert!(journal.contains(r#"code="not_found""#) && journal.contains(r#"code="invalid""#));
}

#[test]
fn help_and_wrong_options() {
    let run = |args: &[&str]| {
        let mut program = Command::new(env!("CARGO_BIN_EXE_mittagsband-mcp"));
        program.args(args).output().unwrap()
    };
    let help = run(&["--help"]);
    assert!(help.status.success());
    assert!(
        String::from_utf8(help.stdout)
            .unwrap()
            .contains("--data-dir")
    );
    // Auch eine falsch geschriebene Option kann Namen oder Pfade enthalten.
    for args in [&["--Geheim", "80"][..], &["/home/Geheim"], &["--data-dir"]] {
        let wrong = run(args);
        assert!(!wrong.status.success() && wrong.stdout.is_empty());
        let message = String::from_utf8(wrong.stderr).unwrap();
        assert!(message.contains("ption") || message.contains("--data-dir"));
        assert!(!message.contains("Geheim"), "{message}");
    }
}
