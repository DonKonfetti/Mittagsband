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
        assert_eq!(tools.len(), 8);
        for tool in tools {
            let hints = &tool["annotations"];
            assert_eq!(hints["readOnlyHint"], true);
            assert_eq!(hints["destructiveHint"], false);
            assert_eq!(hints["openWorldHint"], false);
        }

        let guides = client.request("resources/list", json!({}));
        let guides = guides["result"]["resources"].as_array().unwrap();
        assert_eq!(guides.len(), 6);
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
