use super::*;
use mittagsband_core::{
    context::Cancelled,
    domain::{AllocationValue, Score},
    results::{Report, Statistics},
};
use serde_json::Value;
use std::{
    fs,
    io::{self, Cursor},
    time::Duration,
};

fn invoke(dir: &Path, args: &[&str]) -> (Result<()>, String, String) {
    let mut full = vec!["--data-dir".to_string(), dir.to_string_lossy().into_owned()];
    full.extend(args.iter().map(|v| v.to_string()));
    let (mut out, mut err) = (vec![], vec![]);
    let result = run_presented(
        &Context::background(),
        &full,
        &mut Cursor::new(""),
        &mut out,
        &mut err,
        false,
        None,
    );
    (
        result,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}
fn init_fixture(dir: &Path) {
    invoke(dir, &["init"]).0.unwrap();
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/planning.json");
    invoke(
        dir,
        &["import", "--input", file.to_str().unwrap(), "--strict"],
    )
    .0
    .unwrap();
}

#[test]
fn help_and_licenses_need_no_initialization() {
    for args in [
        vec![],
        vec!["help"],
        vec!["-h"],
        vec!["--help"],
        vec!["licenses"],
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("not initialized");
        let (result, out, err) = invoke(&dir, &args);
        result.unwrap();
        assert!(out.contains(if args == ["licenses"] {
            "Drittanbieter-Lizenzhinweise"
        } else {
            "Aufruf:"
        }));
        assert!(err.is_empty());
        assert!(!dir.exists());
    }
}
#[test]
fn version_is_one_plain_line_and_needs_no_initialization() {
    let expected = format!("mittagsband {}\n", env!("CARGO_PKG_VERSION"));
    for args in [
        vec!["version"],
        vec!["--version"],
        vec!["-V"],
        vec!["--no-color", "--version"],
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("not initialized");
        let (result, out, err) = invoke(&dir, &args);
        result.unwrap();
        assert_eq!(out, expected, "{args:?}");
        assert!(err.is_empty());
        assert!(!dir.exists());
    }
}
#[test]
fn invalid_commands_never_create_data() {
    for args in [
        vec!["unknown"],
        vec!["gui"],
        vec!["gui", "--help"],
        vec!["--unknown"],
        vec!["--port", "8080"],
        vec!["init", "extra"],
        vec!["init", "--force", "extra"],
        vec!["init", "--unknown"],
        vec!["init", "--version"],
        vec!["solver"],
        vec!["import", "data.json"],
        vec!["export", "--output", "-"],
        vec!["results"],
        vec!["analyze", "--period"],
        vec!["allocate", "--period", "p", "extra"],
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("not initialized");
        assert!(invoke(&dir, &args).0.is_err(), "{args:?}");
        assert!(!dir.exists(), "{args:?}");
    }
}
#[test]
fn cancellation_precedes_all_side_effects() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("absent");
    let ctx = Context::background();
    ctx.cancel();
    let args = vec![
        "--data-dir".into(),
        dir.to_string_lossy().into_owned(),
        "init".into(),
    ];
    assert!(
        run_presented(
            &ctx,
            &args,
            &mut Cursor::new(""),
            &mut vec![],
            &mut vec![],
            false,
            None
        )
        .unwrap_err()
        .is::<Cancelled>()
    );
    assert!(!dir.exists());
}
#[test]
fn consent_needs_complete_affirmative_answer() {
    for (answer, want) in [
        ("ja\n", true),
        (" YES \n", true),
        ("j\n", true),
        ("y\n", true),
        ("nein\n", false),
        ("\n", false),
        ("", false),
        ("j", false),
        ("yes", false),
        ("vielleicht\n", false),
    ] {
        let mut question = vec![];
        let confirmed = cli::confirm(
            &Context::background(),
            &Flags::default(),
            &mut Cursor::new(answer),
            &mut question,
            true,
        );
        assert_eq!(confirmed.is_ok(), want, "{answer:?}");
        assert!(String::from_utf8(question).unwrap().contains("[j/N]"));
    }
}
#[test]
fn allocation_report_is_plain_json() {
    let dir = tempfile::tempdir().unwrap();
    init_fixture(dir.path());
    let (result, out, _) = invoke(dir.path(), &["allocate", "--period", "p1", "--json"]);
    result.unwrap();
    // Nothing but the report may reach stdout.
    let report: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(report["status"], "optimal");
}
#[test]
fn init_import_export_roundtrip_and_force_reset() {
    let dir = tempfile::tempdir().unwrap();
    init_fixture(dir.path());
    let (result, out, err) = invoke(dir.path(), &["export", "--output", "-"]);
    result.unwrap();
    assert!(err.is_empty());
    let d: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(d["input"]["schema_version"], 1);
    assert!(!d["input"]["students"].as_array().unwrap().is_empty());
    assert!(!out.contains('\x1b'));
    let backup = dir.path().join("backup.json");
    invoke(dir.path(), &["export", backup.to_str().unwrap()])
        .0
        .unwrap();
    let restored = tempfile::tempdir().unwrap();
    invoke(restored.path(), &["init"]).0.unwrap();
    invoke(
        restored.path(),
        &["restore", backup.to_str().unwrap(), "--yes"],
    )
    .0
    .unwrap_err(); // Flag parsing stops at a positional filename.
    invoke(
        restored.path(),
        &["restore", "--yes", backup.to_str().unwrap()],
    )
    .0
    .unwrap();
    let (_, restored_json, _) = invoke(restored.path(), &["export", "--output", "-"]);
    assert_eq!(d, serde_json::from_str::<Value>(&restored_json).unwrap());
    invoke(dir.path(), &["init"]).0.unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&invoke(dir.path(), &["export", "--output", "-"]).1).unwrap(),
        d
    );
    invoke(dir.path(), &["init", "--force"]).0.unwrap();
    let empty: Value =
        serde_json::from_str(&invoke(dir.path(), &["export", "--output", "-"]).1).unwrap();
    assert!(empty["input"]["students"].as_array().unwrap().is_empty());
    assert!(dir.path().join("config.toml").exists());
}
#[test]
fn export_replaces_only_a_foreign_file() {
    let dir = tempfile::tempdir().unwrap();
    init_fixture(dir.path());
    let target = dir.path().join("planung.json");
    fs::write(&target, "alt").unwrap();
    let args = ["export", "--output", target.to_str().unwrap()];
    let (result, out, _) = invoke(dir.path(), &args);
    result.unwrap();
    assert!(out.starts_with("Exportiert: "));
    assert_eq!(
        fs::read_to_string(&target).unwrap(),
        invoke(dir.path(), &["export", "--output", "-"]).1
    );
    let args = [&args[..1], &["--input-only"], &args[1..]].concat();
    invoke(dir.path(), &args).0.unwrap();
    assert_eq!(
        fs::read_to_string(&target).unwrap(),
        invoke(dir.path(), &["export", "--input-only", "--output", "-"]).1
    );

    let files = || fs::read_dir(dir.path()).unwrap().count();
    let (before, database) = (files(), dir.path().join("mittagsband.sqlite"));
    let stored = fs::read(&database).unwrap();
    for flag in [&["export"][..], &["export", "--input-only"]] {
        let args = [flag, &["--output", database.to_str().unwrap()]].concat();
        invoke(dir.path(), &args).0.unwrap_err();
    }
    assert_eq!(fs::read(&database).unwrap(), stored);
    assert_eq!(files(), before);
}
#[test]
fn unknown_settings_are_named_and_ignored() {
    let dir = tempfile::tempdir().unwrap();
    init_fixture(dir.path());
    let clean = invoke(dir.path(), &["export", "--output", "-"]);
    assert_eq!(clean.2, "");
    let settings = "time_budget_secnds = 5\n\"\\u001b[31m\" = 1\n";
    fs::write(dir.path().join("config.toml"), settings).unwrap();
    let (result, out, err) = invoke(dir.path(), &["export", "--output", "-"]);
    result.unwrap();
    assert_eq!(out, clean.1);
    assert_eq!(
        err,
        concat!(
            "Warnung: Unbekannte Einstellung \"time_budget_secnds\" in config.toml wird ignoriert.\n",
            "Warnung: Unbekannte Einstellung \"\\u{1b}[31m\" in config.toml wird ignoriert.\n"
        )
    );
    fs::write(dir.path().join("config.toml"), "time_budget_seconds = 0").unwrap();
    let (result, out, _) = invoke(dir.path(), &["export", "--output", "-"]);
    assert!(result.is_err());
    assert_eq!(out, "");
}
#[test]
fn analyze_json_does_not_save() {
    let dir = tempfile::tempdir().unwrap();
    init_fixture(dir.path());
    let before = invoke(dir.path(), &["export", "--output", "-"]).1;
    let (result, out, err) = invoke(dir.path(), &["analyze", "--period", "p1", "--json"]);
    result.unwrap();
    let report: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(report["feasible"], true);
    assert!(err.is_empty());
    assert_eq!(invoke(dir.path(), &["export", "--output", "-"]).1, before);
    assert!(
        invoke(
            dir.path(),
            &["analyze", "--period", "p1", "--time-budget", "0"]
        )
        .0
        .is_err()
    );
}
#[test]
fn infeasible_analysis_still_writes_structured_json() {
    let dir = tempfile::tempdir().unwrap();
    invoke(dir.path(), &["init"]).0.unwrap();
    let mut data: Value =
        serde_json::from_slice(include_bytes!("../../../examples/planning.json")).unwrap();
    data["restrictions"][0]["condition"]["max_participants"]["value"] = serde_json::json!(0);
    let file = dir.path().join("impossible.json");
    fs::write(&file, serde_json::to_vec(&data).unwrap()).unwrap();
    invoke(
        dir.path(),
        &["import", "--input", file.to_str().unwrap(), "--strict"],
    )
    .0
    .unwrap();
    let app = Service::new(dir.path(), None);
    let data = app.snapshot(&Context::background()).unwrap();
    let period = &data.input.periods.last().unwrap().id;
    let (result, out, _) = invoke(dir.path(), &["analyze", "--period", period, "--json"]);
    assert!(
        result
            .unwrap_err()
            .is::<mittagsband_core::feasibility::InfeasibleError>()
    );
    let report: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(report["feasible"], false);
    assert!(!report["diagnostics"].as_array().unwrap().is_empty());
}
#[test]
fn import_strict_rollback_and_warnings_on_stderr() {
    let dir = tempfile::tempdir().unwrap();
    init_fixture(dir.path());
    let before = invoke(dir.path(), &["export", "--output", "-"]).1;
    let mut d: Value = serde_json::from_str::<Value>(&before).unwrap()["input"].clone();
    d["wishes"][0]["offer_id"] = Value::String("absent".into());
    let file = dir.path().join("invalid.json");
    fs::write(&file, serde_json::to_vec(&d).unwrap()).unwrap();
    assert!(
        invoke(
            dir.path(),
            &["import", "--input", file.to_str().unwrap(), "--strict"]
        )
        .0
        .is_err()
    );
    assert_eq!(invoke(dir.path(), &["export", "--output", "-"]).1, before);
    // The stored valid wish stays, so nothing needs to be confirmed.
    let (result, out, err) = invoke(dir.path(), &["import", "--input", file.to_str().unwrap()]);
    result.unwrap();
    assert!(out.starts_with("Import abgeschlossen"));
    let warning =
        r#"Warnung: Schüler "s1", Tag "d1", Wunsch 1 ("absent"): unbekanntes Kursangebot"#;
    assert!(err.contains(warning), "{err}");
    let after = invoke(dir.path(), &["export", "--output", "-"]).1;
    let wishes =
        |text: &str| serde_json::from_str::<Value>(text).unwrap()["input"]["wishes"].take();
    assert_eq!(wishes(&after), wishes(&before));
    // A condition that makes the stored wish invalid removes it, but only after confirmation.
    d["wishes"] = Value::Array(vec![]);
    d["restrictions"] =
        serde_json::json!([{"offer_id":"o1","condition":{"genders":{"value":["male"]}}}]);
    fs::write(&file, serde_json::to_vec(&d).unwrap()).unwrap();
    let import = ["import", "--input", file.to_str().unwrap()];
    assert!(invoke(dir.path(), &import).0.is_err());
    assert_eq!(invoke(dir.path(), &["export", "--output", "-"]).1, after);
    let (result, _, err) = invoke(dir.path(), &[&import[..], &["--yes"]].concat());
    result.unwrap();
    assert!(err.contains("Geschlecht"), "{err}");
    let last = invoke(dir.path(), &["export", "--output", "-"]).1;
    assert_eq!(wishes(&last), serde_json::json!([]));
}
#[test]
fn import_confirms_removed_values_but_keeps_unmentioned_ones() {
    let dir = tempfile::tempdir().unwrap();
    init_fixture(dir.path());
    let export = || {
        let text = invoke(dir.path(), &["export", "--input-only", "--output", "-"]).1;
        serde_json::from_str::<Value>(&text).unwrap()
    };
    let mut student = export()["students"][0].take();
    student["first_name"] = "Neu".into();
    let file = dir.path().join("namen.json");
    let write = |student: &Value| {
        let data = serde_json::json!({"schema_version": 1, "students": [student]});
        fs::write(&file, data.to_string()).unwrap();
    };
    let import = ["import", "--strict", "--input", file.to_str().unwrap()];
    student.as_object_mut().unwrap().remove("attributes");
    write(&student);
    let (result, _, err) = invoke(dir.path(), &import);
    result.unwrap();
    assert_eq!(err, "");
    assert_eq!(export()["students"][0]["first_name"], "Neu");
    assert_eq!(export()["students"][0]["attributes"]["haus"], 1);

    student["attributes"] = serde_json::json!({"neu": 1});
    write(&student);
    let before = export();
    let (result, out, _) = invoke(dir.path(), &[&import[..], &["--dry-run"]].concat());
    result.unwrap();
    let preview: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        preview["effects"]["removed_values"],
        serde_json::json!([{"collection": "students", "id": "s1", "field": "attributes", "value": {"haus": 1}}])
    );
    let (result, _, err) = invoke(dir.path(), &import);
    assert!(result.unwrap_err().to_string().contains("--yes"));
    let hint = r#"Hinweis: Schüler "s1": Gespeicherte Attribute entfallen: {"haus":1}"#;
    assert!(err.contains(hint), "{err}");
    assert_eq!(export(), before);
    let (result, out, _) = invoke(dir.path(), &[&import[..], &["--yes"]].concat());
    result.unwrap();
    assert_eq!(out, "Import abgeschlossen.\n");
    assert_eq!(
        export()["students"][0]["attributes"],
        serde_json::json!({"neu": 1})
    );
}
struct FailedWriter;
impl Write for FailedWriter {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::other("output unavailable"))
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
struct FailedReader;
impl io::Read for FailedReader {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::other("input unavailable"))
    }
}
impl BufRead for FailedReader {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        Err(io::Error::other("input unavailable"))
    }
    fn consume(&mut self, _: usize) {}
}
#[test]
fn stream_errors_are_not_lost() {
    let confirm = |ctx: &Context, input: &mut dyn BufRead, question: &mut dyn Write| {
        cli::confirm(ctx, &Flags::default(), input, question, true)
    };
    let ctx = Context::background();
    assert!(confirm(&ctx, &mut FailedReader, &mut vec![]).is_err());
    assert!(confirm(&ctx, &mut Cursor::new("ja\n"), &mut FailedWriter).is_err());
    for command in ["help", "licenses", "version"] {
        assert!(
            run_presented(
                &Context::background(),
                &[command.into()],
                &mut Cursor::new(""),
                &mut FailedWriter,
                &mut vec![],
                false,
                None
            )
            .is_err()
        );
    }
    let ctx = Context::background().with_timeout(Duration::ZERO);
    assert!(confirm(&ctx, &mut Cursor::new("ja\n"), &mut vec![]).is_err());
}
#[test]
fn result_text_json_and_output_failures() {
    let mean = Score::new("1/3").unwrap();
    let mut report = Report {
        period_id: "p".into(),
        result_state: "stale".into(),
        status: "feasible".into(),
        timed_out: true,
        proven_stages: vec![1],
        stage_statuses: vec!["Optimal".into(), "Time limit".into()],
        value: AllocationValue {
            total_score: Score::new("2/3").unwrap(),
            weighted_fairness: "0".into(),
            ..Default::default()
        },
        statistics: Statistics {
            students: 2,
            average_score: Some(mean.clone()),
            lowest_score: Some(mean),
            students_without_fulfilled_wish: 1,
            ..Default::default()
        },
        history: vec![],
        allocation_run: Default::default(),
        allocations: vec![],
        period_results: vec![],
        course_lists: vec![],
        student_lists: vec![],
    };
    let mut out = vec![];
    write_results(&mut out, &report, false).unwrap();
    let text = String::from_utf8(out).unwrap();
    for expected in [
        "WARNUNG: Ergebnisse sind veraltet",
        "Solverstatus feasible",
        "Zeitlimit true",
        "nachgewiesene Ziele [1]",
        "durchschnittlicher Score 1/3",
        "niedrigster Score 1/3",
        "1 Schüler ohne erfüllten Wunsch",
        "Kurslisten je Veranstaltungstag",
        "Persönliche Zuteilungen",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    let mut out = vec![];
    write_results(&mut out, &report, true).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("Unvollständige Ergebnisse"), "{text}");
    assert!(!text.contains("durchschnittlicher Score"), "{text}");
    report.statistics.students_without_valid_wishes = Some(1);
    report
        .statistics
        .students_with_valid_wishes_but_none_fulfilled = Some(2);
    let mut out = vec![];
    write_results(&mut out, &report, false).unwrap();
    assert!(
        String::from_utf8(out)
            .unwrap()
            .contains("2 Schüler mit gültigen Wünschen")
    );
    assert!(write_results(&mut FailedWriter, &report, false).is_err());
    assert!(write_json(&mut FailedWriter, &report).is_err());
}
#[test]
fn flag_boolean_defaults_and_boundaries() {
    assert!(
        !parse(&["--strict=false".into()], &[], &["strict"])
            .unwrap()
            .boolean("strict", true)
            .unwrap()
    );
    assert!(parse(&["--json=invalid".into()], &[], &["json"]).is_err());
    assert!(parse(&["--period".into()], &["period"], &[]).is_err());
    assert_eq!(
        parse(&["--".into(), "-file".into()], &[], &[])
            .unwrap()
            .rest,
        ["-file"]
    );
}

#[test]
fn school_year_and_period_plans_keep_fixed_ids_and_use_own_cohort() {
    let dir = tempfile::tempdir().unwrap();
    init_fixture(dir.path());
    let before = invoke(dir.path(), &["export", "--output", "-"]).1;
    let (result, preview, _) = invoke(
        dir.path(),
        &[
            "school-year",
            "create",
            "--year",
            "2027",
            "--copy-previous",
            "--dry-run",
        ],
    );
    result.unwrap();
    let value: Value = serde_json::from_str(&preview).unwrap();
    assert_eq!(value["preview"]["rows"][0]["grade"], 4);
    assert_eq!(invoke(dir.path(), &["export", "--output", "-"]).1, before);
    let path = dir.path().join("plan.json");
    fs::write(&path, preview).unwrap();
    let (result, out, _) = invoke(
        dir.path(),
        &[
            "apply",
            "--input",
            path.to_str().unwrap(),
            "--yes",
            "--json",
        ],
    );
    result.unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap()["created_school_years"],
        serde_json::json!([2027])
    );
    let offers = dir.path().join("offers.json");
    fs::write(&offers, r#"[{"source_offer_id":"o1","weekday":4}]"#).unwrap();
    let (result, preview, _) = invoke(
        dir.path(),
        &[
            "period",
            "create",
            "--year",
            "2027",
            "--name",
            "Herbst",
            "--start",
            "2027-09-01",
            "--end",
            "2027-12-31",
            "--source",
            "p1",
            "--days",
            "4",
            "--offers",
            offers.to_str().unwrap(),
            "--dry-run",
        ],
    );
    result.unwrap();
    let preview_value: Value = serde_json::from_str(&preview).unwrap();
    let id = preview_value["preview"]["period"]["id"].as_str().unwrap();
    let offer_id = preview_value["preview"]["offers"][0]["id"]
        .as_str()
        .unwrap();
    fs::write(&path, &preview).unwrap();
    let (result, out, _) = invoke(
        dir.path(),
        &[
            "apply",
            "--input",
            path.to_str().unwrap(),
            "--yes",
            "--json",
        ],
    );
    result.unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap()["created_periods"],
        serde_json::json!([id])
    );
    let snapshot = Service::new(dir.path(), None)
        .snapshot(&Context::background())
        .unwrap();
    assert!(snapshot.input.offers.iter().any(|o| o.id == offer_id));
    assert_eq!(
        snapshot
            .input
            .participations
            .iter()
            .filter(|p| p.period_id == id)
            .count(),
        1
    );
    assert_eq!(snapshot.input.wishes.len(), 1);
    assert!(snapshot.allocation_runs.is_empty());
}

#[test]
fn stale_plan_and_unsupported_plan_versions_never_write() {
    let dir = tempfile::tempdir().unwrap();
    init_fixture(dir.path());
    let (_, preview, _) = invoke(
        dir.path(),
        &["school-year", "create", "--year", "2027", "--dry-run"],
    );
    let path = dir.path().join("plan.json");
    fs::write(&path, &preview).unwrap();
    let patch = dir.path().join("patch.json");
    fs::write(&patch,r#"{"schema_version":1,"student_years":[{"start_year":2026,"student_id":"s1","grade":4,"status":"active","attributes":{"basketball":true}}]}"#).unwrap();
    invoke(
        dir.path(),
        &["import", "--input", patch.to_str().unwrap(), "--yes"],
    )
    .0
    .unwrap();
    let before = invoke(dir.path(), &["export", "--output", "-"]).1;
    assert!(
        invoke(
            dir.path(),
            &["apply", "--input", path.to_str().unwrap(), "--yes"]
        )
        .0
        .is_err()
    );
    assert_eq!(invoke(dir.path(), &["export", "--output", "-"]).1, before);
    let mut invalid: Value = serde_json::from_str(&preview).unwrap();
    invalid["plan"]["plan_version"] = serde_json::json!(2);
    fs::write(&path, serde_json::to_vec(&invalid).unwrap()).unwrap();
    assert!(
        invoke(
            dir.path(),
            &["apply", "--input", path.to_str().unwrap(), "--yes"]
        )
        .0
        .is_err()
    );
    assert_eq!(invoke(dir.path(), &["export", "--output", "-"]).1, before);
}

#[test]
fn participant_removal_requires_complete_confirmation_on_stderr() {
    let dir = tempfile::tempdir().unwrap();
    init_fixture(dir.path());
    let before = invoke(dir.path(), &["export", "--output", "-"]).1;
    let args = ["participant", "remove", "--period", "p1", "--student", "s1"];
    let (result, out, err) = invoke(dir.path(), &args);
    assert!(result.is_err());
    assert!(out.is_empty());
    assert!(err.contains("Folgen:"));
    assert_eq!(invoke(dir.path(), &["export", "--output", "-"]).1, before);
    for (answer, accepted) in [("j", false), ("nein\n", false), ("ja\n", true)] {
        let mut full = vec!["--data-dir".into(), dir.path().to_str().unwrap().into()];
        full.extend(args.iter().map(|s| s.to_string()));
        let mut out = vec![];
        let mut err = vec![];
        let result = run_presented(
            &Context::background(),
            &full,
            &mut Cursor::new(answer),
            &mut out,
            &mut err,
            true,
            None,
        );
        assert_eq!(result.is_ok(), accepted);
        assert!(String::from_utf8(err).unwrap().contains("[j/N]"));
        assert!(!String::from_utf8(out).unwrap().contains("[j/N]"));
        if !accepted {
            assert_eq!(invoke(dir.path(), &["export", "--output", "-"]).1, before);
        }
    }
    let snapshot = Service::new(dir.path(), None)
        .snapshot(&Context::background())
        .unwrap();
    assert!(snapshot.input.participations.is_empty());
    assert!(snapshot.input.wishes.is_empty());
    assert_eq!(snapshot.input.students.len(), 1);
}

#[test]
fn school_year_row_patches_preserve_exact_attributes_and_reject_unknown_fields() {
    let dir = tempfile::tempdir().unwrap();
    init_fixture(dir.path());
    let path = dir.path().join("rows.json");
    fs::write(&path,r#"[{"student_id":"s1","grade":3,"status":"inactive","attributes":{"exact":1.000e+2,"big":9007199254740993}}]"#).unwrap();
    invoke(
        dir.path(),
        &[
            "school-year",
            "create",
            "--year",
            "2027",
            "--copy-previous",
            "--rows",
            path.to_str().unwrap(),
            "--yes",
        ],
    )
    .0
    .unwrap();
    let snapshot = Service::new(dir.path(), None)
        .snapshot(&Context::background())
        .unwrap();
    let year = snapshot
        .input
        .student_years
        .iter()
        .find(|y| y.start_year == 2027)
        .unwrap();
    assert_eq!(year.grade, 3);
    assert_eq!(year.home_group, "Koalas");
    assert_eq!(
        year.status,
        mittagsband_core::model::StudentStatus::Inactive
    );
    assert_eq!(year.attributes["exact"].to_string(), "1.000e+2");
    assert_eq!(year.attributes["big"].to_string(), "9007199254740993");
    fs::write(&path, r#"[{"student_id":"s1","typo":true}]"#).unwrap();
    assert!(
        invoke(
            dir.path(),
            &[
                "school-year",
                "create",
                "--year",
                "2028",
                "--copy-previous",
                "--rows",
                path.to_str().unwrap(),
                "--yes"
            ]
        )
        .0
        .is_err()
    );
}

#[test]
fn school_year_row_patches_change_or_clear_the_home_group() {
    let dir = tempfile::tempdir().unwrap();
    init_fixture(dir.path());
    let path = dir.path().join("rows.json");
    let preview = |value: &str| {
        let rows = format!(r#"[{{"student_id":"s1","home_group":{value}}}]"#);
        fs::write(&path, rows).unwrap();
        let rows = path.to_str().unwrap();
        let args = ["school-year", "create", "--year", "2027", "--copy-previous"];
        let (result, out, _) = invoke(
            dir.path(),
            &[&args[..], &["--rows", rows, "--dry-run"]].concat(),
        );
        result.map(|()| {
            let plan: Value = serde_json::from_str(&out).unwrap();
            plan["preview"]["rows"][0]["home_group"].clone()
        })
    };
    assert_eq!(preview(r#"" Rote  Eulen ""#).unwrap(), "Rote Eulen");
    assert_eq!(preview(r#""""#).unwrap(), "");
    assert_eq!(preview("null").unwrap(), "");
    assert!(preview("7").is_err());
}

#[test]
fn existing_files_need_explicit_force_to_initialize() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("mittagsband.sqlite");
    for content in ["", "other content"] {
        fs::write(&database, content).unwrap();
        assert!(invoke(dir.path(), &["init"]).0.is_err());
        assert_eq!(fs::read(&database).unwrap(), content.as_bytes());
    }
    fs::write(&database, []).unwrap();
    invoke(dir.path(), &["init", "--force"]).0.unwrap();
    let snapshot = Service::new(dir.path(), None).snapshot(&Context::background());
    assert!(snapshot.unwrap().input.students.is_empty());
}

#[test]
fn other_json_versions_are_rejected_without_changing_the_database() {
    let dir = tempfile::tempdir().unwrap();
    init_fixture(dir.path());
    let before = invoke(dir.path(), &["export", "--output", "-"]).1;
    let file = dir.path().join("other.json");
    for text in [r#"{"schema_version":2,"students":[]}"#, "{}"] {
        fs::write(&file, text).unwrap();
        let args = ["import", "--input", file.to_str().unwrap(), "--yes"];
        assert!(invoke(dir.path(), &args).0.is_err());
        assert_eq!(invoke(dir.path(), &["export", "--output", "-"]).1, before);
    }
}

struct CliFallback;
impl mittagsband_core::optimization::Backend for CliFallback {
    fn solve(
        &self,
        _: &Context,
        _: &mittagsband_core::optimization::Request,
    ) -> Result<mittagsband_core::optimization::Solution> {
        Ok(mittagsband_core::optimization::Solution {
            status: "Time limit reached".into(),
            ..Default::default()
        })
    }
}
#[test]
fn partial_result_reports_have_names_missing_values_and_no_groups() {
    let dir = tempfile::tempdir().unwrap();
    init_fixture(dir.path());
    let app = Service::new(dir.path(), None);
    let ctx = Context::background();
    let snapshot = app.snapshot(&ctx).unwrap();
    let snapshot = app
        .allocate_with_backend(&ctx, &snapshot, "p1", 5, &CliFallback)
        .unwrap();
    let mut proposal = snapshot.input.clone();
    proposal.offers.clear();
    let path = dir.path().join("replacement.json");
    fs::write(
        &path,
        mittagsband_core::domain::canonical_json(&proposal).unwrap(),
    )
    .unwrap();
    let revision = mittagsband_core::application::revision(&snapshot).unwrap();
    invoke(
        dir.path(),
        &[
            "replace-input",
            "--input",
            path.to_str().unwrap(),
            "--revision",
            &revision,
            "--yes",
        ],
    )
    .0
    .unwrap();
    let (result, out, err) = invoke(dir.path(), &["results", "--period", "p1", "--json"]);
    result.unwrap();
    assert!(err.is_empty());
    let report: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["partial"], true);
    assert!(report["value"]["total_score"].is_null());
    assert!(report["value"]["weighted_fairness"].is_null());
    assert!(report["value"]["students_without_fulfilled_wish"].is_null());
    assert!(report["statistics"]["students_without_fulfilled_wish"].is_null());
    let (result, text, _) = invoke(dir.path(), &["results", "--period", "p1"]);
    result.unwrap();
    assert!(text.contains("Zielwerte und vollständige Wunschkennzahlen sind nicht verfügbar"));
    assert!(!text.contains("0 Schüler ohne erfüllten Wunsch"));
    assert_eq!(report["result_state"], "stale");
    assert_eq!(report["student_lists"][0]["first_name"], "Mira");
    assert!(report["student_lists"][0]["period_score"].is_null());
    assert!(report["student_lists"][0]["fulfilled_wishes"].is_null());
    assert!(report["student_lists"][0].get("group").is_none());
    assert_eq!(report["student_lists"][0]["home_group"], "Koalas");
    assert_eq!(report["statistics"]["missing_period_scores"], 1);
    assert!(report["statistics"]["average_score"].is_null());
    assert_eq!(report["allocation_run"]["result_state"], "stale");
}

#[test]
fn replacement_announces_deleted_students() {
    let dir = tempfile::tempdir().unwrap();
    init_fixture(dir.path());
    let ctx = Context::background();
    let service = mittagsband_core::application::Service::new(dir.path(), None);
    let snapshot = service.snapshot(&ctx).unwrap();
    let count = snapshot.input.students.len();
    let empty = mittagsband_core::model::Dataset::default();
    let path = dir.path().join("empty.json");
    fs::write(
        &path,
        mittagsband_core::domain::canonical_json(&empty).unwrap(),
    )
    .unwrap();
    let revision = mittagsband_core::application::revision(&snapshot).unwrap();
    let args = [
        "replace-input",
        "--input",
        path.to_str().unwrap(),
        "--revision",
        &revision,
    ];
    let (result, _, err) = invoke(dir.path(), &args);
    assert!(result.is_err());
    assert!(
        err.contains(&format!("Folgen: {count} Schüler, 1 Schuljahre")),
        "{err}"
    );
}

#[test]
fn replacement_announces_removed_courses_and_conditions() {
    type Change<'a> = &'a dyn Fn(&mut Value);
    let dir = tempfile::tempdir().unwrap();
    init_fixture(dir.path());
    let export = || invoke(dir.path(), &["export", "--input-only", "--output", "-"]).1;
    let path = dir.path().join("ersatz.json");
    let replace = |change: Change, confirmed: bool| {
        let mut data: Value = serde_json::from_str(&export()).unwrap();
        change(&mut data);
        fs::write(&path, data.to_string()).unwrap();
        let service = mittagsband_core::application::Service::new(dir.path(), None);
        let snapshot = service.snapshot(&Context::background()).unwrap();
        let revision = mittagsband_core::application::revision(&snapshot).unwrap();
        let mut args = vec!["replace-input", "--input", path.to_str().unwrap()];
        args.extend(["--revision", &revision]);
        args.extend(confirmed.then_some("--yes"));
        let (result, _, err) = invoke(dir.path(), &args);
        (result, err)
    };
    // A course that nobody offers is a loss as well.
    let add = |data: &mut Value| {
        let courses = data["courses"].as_array_mut().unwrap();
        courses.push(serde_json::json!({"id": "c9", "name": "Schach"}));
    };
    let (result, err) = replace(&add, true);
    result.unwrap();
    assert!(!err.contains("Folgen:"), "{err}");
    let before = export();
    let courses = |data: &mut Value| {
        data["courses"]
            .as_array_mut()
            .unwrap()
            .retain(|c| c["id"] != "c9");
    };
    let conditions = |data: &mut Value| data["restrictions"] = serde_json::json!([]);
    let changes: [(Change, &str); 2] = [
        (&courses, " 1 Kurse,"),
        (&conditions, "Gespeicherte Bedingungen entfallen"),
    ];
    for (change, text) in changes {
        let (result, err) = replace(change, false);
        assert!(result.is_err());
        assert!(err.contains("Folgen:") && err.contains(text), "{err}");
        assert_eq!(export(), before);
    }
}

#[test]
fn restoring_waits_for_a_running_allocation() {
    let dir = tempfile::tempdir().unwrap();
    init_fixture(dir.path());
    let backup = dir.path().join("backup.json");
    let backup = backup.to_str().unwrap();
    invoke(dir.path(), &["export", backup]).0.unwrap();
    let database = dir.path().join("mittagsband.sqlite");
    let lock = application::acquire_allocation_lock(&database).unwrap();
    let error = invoke(dir.path(), &["restore", "--yes", backup]).0;
    assert_eq!(application::describe(&error.unwrap_err()).code, "conflict");
    drop(lock);
    invoke(dir.path(), &["restore", "--yes", backup]).0.unwrap();
}
