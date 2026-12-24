use anyhow::Result;
use mittagsband_core::{
    application::{self, Service, acquire_allocation_lock, result_report},
    context::Context,
    model::{self, Condition, Dataset},
    optimization::{Backend, Model, Request, Solution, cost, objective_terms, verify_rows},
    store::{Snapshot, decode_backup},
};
use num_rational::BigRational;
use serde_json::Value;
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Command, Stdio},
};

const PERIOD: &str = "current";

fn context() -> Context {
    Context::background()
}
fn empty() -> (tempfile::TempDir, Service) {
    let dir = tempfile::tempdir().unwrap();
    let app = Service::new(dir.path(), None);
    app.init(&context()).unwrap();
    (dir, app)
}
fn setup() -> (tempfile::TempDir, Service, Snapshot) {
    let (dir, app) = empty();
    let ctx = context();
    let example = include_bytes!("../../../examples/two-periods.json");
    let data = decode_backup(&ctx, example.as_slice()).unwrap();
    app.restore(&ctx, &app.snapshot(&ctx).unwrap(), &data)
        .unwrap();
    let before = app.snapshot(&ctx).unwrap();
    (dir, app, before)
}
fn code<T>(result: Result<T>) -> String {
    application::describe(&result.err().unwrap()).code
}

/// Works until the time is up, like a real solver would.
struct Deadline;
impl Backend for Deadline {
    fn solve(&self, ctx: &Context, _: &Request) -> Result<Solution> {
        while ctx.check().is_ok() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        ctx.check()?;
        unreachable!()
    }
}
#[test]
fn a_complete_allocation_is_saved_although_the_time_is_up() {
    let (_dir, app, before) = setup();
    let saved = app
        .allocate_with_backend(&context(), &before, PERIOD, 1, &Deadline)
        .unwrap();
    assert_eq!(app.snapshot(&context()).unwrap(), saved);
    let report = result_report(&context(), &saved, PERIOD).unwrap();
    assert!(report.timed_out);
    assert_eq!(report.status, "feasible");
    assert_eq!(report.result_state, "valid");
    assert_eq!(report.allocations.len(), 4);
    // The former period keeps its results.
    assert_eq!(saved.allocation_runs.len(), 2);
    assert_eq!(saved.period_results.len(), 4);
}

struct Unexpected;
impl Backend for Unexpected {
    fn solve(&self, _: &Context, _: &Request) -> Result<Solution> {
        panic!("Solver must not run")
    }
}
#[test]
fn unsuitable_requests_are_explained_before_the_solver_starts() {
    let (_dir, app, before) = setup();
    let ctx = context();
    let mut input = before.input.clone();
    for restriction in &mut input.restrictions {
        if restriction.offer_id.starts_with("new-tue")
            && let Condition::MaxParticipants { value } = &mut restriction.condition
        {
            *value = 0;
        }
    }
    let review = app.prepare_change(&ctx, &before, input).unwrap();
    let impossible = app.commit(&ctx, &review).unwrap();
    let allocate = |expected: &Snapshot, period: &str, seconds: i64| {
        code(app.allocate_with_backend(&ctx, expected, period, seconds, &Unexpected))
    };
    assert_eq!(allocate(&impossible, PERIOD, 5), "infeasible");
    assert_eq!(allocate(&before, PERIOD, 5), "conflict");
    assert_eq!(allocate(&impossible, "missing", 5), "not_found");
    assert_eq!(allocate(&impossible, PERIOD, 0), "invalid");
    assert_eq!(code(app.analyze(&ctx, "missing", 5)), "not_found");
    assert_eq!(code(app.analyze(&ctx, PERIOD, 0)), "invalid");
    assert_eq!(app.snapshot(&ctx).unwrap(), impossible);
    let mut input = impossible.input.clone();
    input.days.retain(|d| d.period_id != PERIOD);
    input.offers.retain(|o| o.day_id.starts_with("old-"));
    let review = app.prepare_change(&ctx, &impossible, input).unwrap();
    app.commit(&ctx, &review).unwrap();
    let error = app.analyze(&ctx, PERIOD, 5).unwrap_err().to_string();
    assert!(error.contains("Veranstaltungstag"), "{error}");
}

#[test]
fn malformed_imports_are_invalid_and_keep_their_cause() {
    let (_dir, app, before) = setup();
    for text in [
        "",
        "{",
        "null",
        "[]",
        r#"{"schema_version":1} {}"#,
        r#"{"schema_version":999}"#,
        r#"{"schema_version":1,"unknown":1}"#,
    ] {
        let error = app
            .prepare_import(&context(), &before, text.as_bytes(), false)
            .unwrap_err();
        assert_eq!(application::describe(&error).code, "invalid", "{text}");
        assert!(error.chain().count() > 1, "{text}");
    }
}

#[test]
fn a_cancelled_import_is_not_reported_as_invalid() {
    let (_dir, app) = empty();
    let before = app.snapshot(&context()).unwrap();
    let students = (0..20_000)
        .map(|i| model::Student {
            id: format!("synthetic-{i}"),
            first_name: "Synthetisch".into(),
            last_name: i.to_string(),
            gender: "female".into(),
            attributes: Default::default(),
        })
        .collect();
    let input = Dataset {
        students,
        ..Dataset::default()
    };
    let text = mittagsband_core::domain::canonical_json(&input).unwrap();
    /// Cancels as soon as the file has been read completely.
    struct Cancelling<'a>(&'a [u8], &'a Context);
    impl std::io::Read for Cancelling<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let count = self.0.read(buffer)?;
            if count == 0 {
                self.1.cancel();
            }
            Ok(count)
        }
    }
    let ctx = context();
    let source = Cancelling(text.as_bytes(), &ctx);
    assert_eq!(
        code(app.prepare_import(&ctx, &before, source, true)),
        "canceled"
    );
    assert_eq!(app.snapshot(&context()).unwrap(), before);
    app.prepare_import(&context(), &before, text.as_bytes(), true)
        .unwrap();
}

#[test]
fn reset_rejects_a_running_allocation() {
    let (_dir, app, before) = setup();
    let guard = acquire_allocation_lock(&app.db_path).unwrap();
    assert_eq!(code(app.reinitialize(&context())), "conflict");
    assert_eq!(code(acquire_allocation_lock(&app.db_path)), "conflict");
    assert_eq!(app.snapshot(&context()).unwrap(), before);
    drop(guard);
    app.reinitialize(&context()).unwrap();
    assert!(app.snapshot(&context()).unwrap().input.periods.is_empty());
}

#[test]
fn allocation_process_lock_child() {
    let Some(path) = std::env::var_os("MITTAGSBAND_RUST_LOCK_CHILD_DATABASE") else {
        return;
    };
    let _lock = acquire_allocation_lock(Path::new(&path)).unwrap();
    println!("locked");
    std::io::stdout().flush().unwrap();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).unwrap();
}
#[test]
fn allocation_lock_releases_when_owning_process_is_killed() {
    let (_dir, app, before) = setup();
    struct Child(std::process::Child);
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut child = Child(
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "allocation_process_lock_child", "--nocapture"])
            .env("MITTAGSBAND_RUST_LOCK_CHILD_DATABASE", &app.db_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let output = BufReader::new(child.0.stdout.take().unwrap());
    let locked = output
        .lines()
        .take(5)
        .any(|line| line.unwrap().trim() == "locked");
    assert!(locked, "child did not signal lock acquisition");
    let allocate = app.allocate_with_backend(&context(), &before, PERIOD, 1, &Unexpected);
    assert_eq!(code(allocate), "conflict");
    assert_eq!(code(app.reinitialize(&context())), "conflict");
    assert_eq!(app.snapshot(&context()).unwrap(), before);
    child.0.kill().unwrap();
    assert!(!child.0.wait().unwrap().success());
    drop(acquire_allocation_lock(&app.db_path).unwrap());
}

/// Tries every combination, so that its answers are certainly optimal.
#[derive(Default)]
struct Enumerate {
    calls: Cell<usize>,
}
impl Backend for Enumerate {
    fn solve(&self, ctx: &Context, r: &Request) -> Result<Solution> {
        self.calls.set(self.calls.get() + 1);
        assert!(r.model.variables < 26);
        let goal = objective_terms(&r.model.goals[r.goal]);
        let mut best = None;
        for mask in 0u64..(1 << r.model.variables) {
            ctx.check()?;
            let values = bits(&r.model, mask);
            if verify_rows(&r.model, &r.frozen, &values).is_ok() {
                let value = cost(&goal, &values);
                if best.as_ref().is_none_or(|(old, _)| value < *old) {
                    best = Some((value, values));
                }
            }
        }
        let (_, values) = best.expect("feasible model");
        Ok(Solution {
            status: "Optimal".into(),
            feasible: true,
            values,
        })
    }
}
fn bits(model: &Model, mask: u64) -> Vec<bool> {
    (0..model.variables).map(|i| mask & (1 << i) != 0).collect()
}

type Ratio = BigRational;
fn ratio(value: &Value) -> Ratio {
    value.as_str().unwrap().parse().unwrap()
}
fn zero() -> Ratio {
    BigRational::from_integer(0.into())
}
/// Missing wishes, weighted coverage and total score of one allocation.
type Goals = (usize, Ratio, Ratio);

/// Best values over all raw assignments of a case file. Deliberately uses neither the types nor
/// the rules of the application. None if there is no complete assignment.
fn independent_optimum(input: &Value, results: &Value, period_id: &str) -> Option<Goals> {
    let list = |name: &str| input[name].as_array().cloned().unwrap_or_default();
    let text = |value: &Value, name: &str| value[name].as_str().unwrap().to_owned();
    let periods = list("periods");
    let period = periods.iter().find(|p| p["id"] == period_id).unwrap();
    let participants: Vec<String> = list("participations")
        .iter()
        .filter(|p| p["period_id"] == period_id)
        .map(|p| text(p, "student_id"))
        .collect();
    let days: Vec<String> = list("days")
        .iter()
        .filter(|d| d["period_id"] == period_id)
        .map(|d| text(d, "id"))
        .collect();
    assert!(participants.len() <= 3 && days.len() <= 2 && !days.is_empty());
    let (students, years, restrictions) = (
        list("students"),
        list("student_years"),
        list("restrictions"),
    );
    let conditions = |offer: &str, kind: &str| -> Vec<Value> {
        restrictions
            .iter()
            .filter(|r| r["offer_id"] == offer && !r["condition"][kind].is_null())
            .map(|r| r["condition"][kind].clone())
            .collect()
    };
    let eligible = |student: &str, offer: &str| {
        let person = students.iter().find(|s| s["id"] == student).unwrap();
        let year = years
            .iter()
            .find(|y| y["student_id"] == student && y["start_year"] == period["start_year"])
            .unwrap();
        let allowed = |kind: &str, actual: &Value| {
            conditions(offer, kind)
                .iter()
                .all(|c| c["value"].as_array().unwrap().contains(actual))
        };
        allowed("grades", &year["grade"])
            && allowed("genders", &person["gender"])
            && conditions(offer, "attribute").iter().all(|c| {
                let name = c["attribute"].as_str().unwrap();
                let own = year["attributes"].get(name);
                own.or_else(|| person["attributes"].get(name)) == Some(&c["value"])
            })
    };
    let wishes = list("wishes");
    let mut means: HashMap<&str, Ratio> = HashMap::new();
    let mean = |values: Vec<Ratio>| {
        let count = BigRational::from_integer(values.len().into());
        (!values.is_empty()).then(|| values.into_iter().sum::<Ratio>() / count)
    };
    for student in &participants {
        // Per former period the scores of the days with a wish, taken from the allocations.
        let valid = |p: &&Value| {
            let mut runs = results["allocation_runs"].as_array().into_iter().flatten();
            runs.any(|r| r["period_id"] == p["id"] && r["result_state"] == "valid")
        };
        let former = (periods.iter())
            .filter(|p| p["end"].as_str() < period["start"].as_str())
            .filter(valid);
        let past = former.filter_map(|p| {
            let days = list("days")
                .into_iter()
                .filter(|d| d["period_id"] == p["id"]);
            let own = |entry: &&Value, day: &Value| {
                entry["student_id"] == **student && entry["day_id"] == day["id"]
            };
            let wished = days.filter(|d| wishes.iter().any(|w| own(&w, d)));
            let score = |d: Value| {
                let all = results["allocations"].as_array().unwrap();
                ratio(&all.iter().find(|a| own(a, &d)).unwrap()["score"])
            };
            mean(wished.map(score).collect())
        });
        if let Some(history) = mean(past.collect()) {
            means.insert(student, history);
        }
    }
    let average = if means.is_empty() {
        zero()
    } else {
        means.values().cloned().sum::<Ratio>() / BigRational::from_integer(means.len().into())
    };
    let offers = list("offers");
    let mut slots = vec![];
    for student in &participants {
        for day in &days {
            let choices: Vec<String> = offers
                .iter()
                .filter(|o| o["day_id"] == **day)
                .map(|o| text(o, "id"))
                .filter(|o| eligible(student, o))
                .collect();
            // Usable wishes move up; the case files contain neither repeated nor equal ranks.
            let mut ranked: Vec<_> = wishes
                .iter()
                .filter(|w| w["student_id"] == **student && w["day_id"] == **day)
                .filter(|w| choices.iter().any(|o| w["offer_id"] == **o))
                .map(|w| (w["priority"].as_u64().unwrap(), text(w, "offer_id")))
                .collect();
            ranked.sort();
            let score = |offer: &String| {
                let rank = ranked.iter().position(|(_, o)| o == offer);
                rank.map(|i| ratio(&period["scores"][i]))
            };
            slots.push((
                student.as_str(),
                choices
                    .iter()
                    .map(|o| (o.clone(), score(o)))
                    .collect::<Vec<_>>(),
            ));
        }
    }
    let combinations: usize = slots.iter().map(|(_, choices)| choices.len()).product();
    let mut best: Option<Goals> = None;
    for mut number in 0..combinations {
        let mut uses: HashMap<&str, u64> = HashMap::new();
        let mut covered = HashSet::new();
        let mut total = zero();
        for (student, choices) in &slots {
            let (offer, score) = &choices[number % choices.len()];
            number /= choices.len();
            *uses.entry(offer).or_default() += 1;
            if let Some(score) = score {
                covered.insert(*student);
                total += score;
            }
        }
        let fits = uses.iter().all(|(offer, count)| {
            let limits = conditions(offer, "max_participants");
            limits
                .iter()
                .all(|c| *count <= c["value"].as_u64().unwrap())
        });
        if !fits {
            continue;
        }
        let weight = |s: &&str| means.get(*s).map_or_else(zero, |mean| &average - mean);
        let fairness: Ratio = covered.iter().map(weight).sum();
        let missing = participants.len() - covered.len();
        let better = best.as_ref().is_none_or(|(m, f, t)| {
            missing < *m || (missing == *m && (fairness > *f || (fairness == *f && total > *t)))
        });
        if better {
            best = Some((missing, fairness, total));
        }
    }
    best
}

#[test]
fn all_evaluation_cases_match_the_independent_optimum() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/evaluation");
    let read = |name: &str| std::fs::read(directory.join(name)).unwrap();
    let cases: Vec<Value> = serde_json::from_slice(&read("cases.json")).unwrap();
    assert_eq!(cases.len(), 9);
    for case in cases {
        let id = case["id"].as_str().unwrap();
        let period = case["period_id"].as_str().unwrap();
        let expected = &case["expected"];
        let (_dir, app) = empty();
        let ctx = context();
        let bytes = read(&format!("{id}.json"));
        let raw: Value = serde_json::from_slice(&bytes).unwrap();
        let blank = app.snapshot(&ctx).unwrap();
        let mut rejected = 0;
        // Cases with former results are backups, the others planning inputs.
        let optimum = if raw["input"].is_object() {
            let backup = decode_backup(&ctx, bytes.as_slice()).unwrap();
            app.restore(&ctx, &blank, &backup).unwrap();
            independent_optimum(&raw["input"], &raw, period)
        } else {
            let review = app
                .prepare_import(&ctx, &blank, bytes.as_slice(), false)
                .unwrap();
            rejected = review.effects().rejected_wishes.len();
            let strict = app.prepare_import(&ctx, &blank, bytes.as_slice(), true);
            assert_eq!(strict.is_err(), rejected > 0, "{id}");
            app.commit(&ctx, &review).unwrap();
            independent_optimum(&raw, &Value::Null, period)
        };
        assert_eq!(
            rejected as u64,
            expected["warnings"].as_u64().unwrap(),
            "{id}"
        );
        let before = app.snapshot(&ctx).unwrap();
        let backend = Enumerate::default();
        let result = app.allocate_with_backend(&ctx, &before, period, 60, &backend);
        if expected["infeasible"] == true {
            assert!(optimum.is_none(), "{id}");
            let error = result.unwrap_err();
            let infeasible = error
                .downcast_ref::<mittagsband_core::feasibility::InfeasibleError>()
                .unwrap();
            assert_eq!(backend.calls.get(), 0);
            assert_eq!(infeasible.diagnostics.len(), 1);
            assert_eq!(
                infeasible.diagnostics[0].missing_seats as u64,
                expected["missing_seats"].as_u64().unwrap()
            );
            assert_eq!(app.snapshot(&ctx).unwrap(), before);
            continue;
        }
        let report = result_report(&ctx, &result.unwrap(), period).unwrap();
        let value = &report.value;
        let (missing, fairness, total) = optimum.unwrap();
        assert_eq!(
            value.students_without_fulfilled_wish, missing as i64,
            "{id}"
        );
        assert_eq!(value.weighted_fairness, fairness.to_string(), "{id}");
        assert_eq!(value.total_score.0, total.to_string(), "{id}");
        assert_eq!(report.status, "optimal");
        assert_eq!(
            missing as u64,
            expected["unfulfilled"].as_u64().unwrap(),
            "{id}"
        );
        assert_eq!(expected["score"], value.total_score.0, "{id}");
        assert_eq!(expected["fairness"], value.weighted_fairness, "{id}");
        let history = report.history;
        assert_eq!(
            history.len(),
            expected["history"].as_object().unwrap().len()
        );
        for h in &history {
            let want = &expected["history"][&h.student_id];
            assert_eq!(want["weight"], h.weight, "{id}");
            assert_eq!(h.mean.as_ref().map(|m| m.0.as_str()), want["mean"].as_str());
        }
        let statistics = &report.statistics;
        let average = &statistics.average_score.as_ref().unwrap().0;
        assert_eq!(expected["average"], *average, "{id}");
        let lowest = &statistics.lowest_score.as_ref().unwrap().0;
        assert_eq!(expected["lowest"], *lowest, "{id}");
        assert_eq!(
            expected["without_valid_wishes"],
            statistics.students_without_valid_wishes.unwrap(),
            "{id}"
        );
        assert_eq!(
            expected["with_valid_wishes_none_fulfilled"],
            statistics
                .students_with_valid_wishes_but_none_fulfilled
                .unwrap(),
            "{id}"
        );
        if expected["student_scores"].is_object() {
            for s in &report.student_lists {
                let score = &s.period_score.as_ref().unwrap().0;
                assert_eq!(expected["student_scores"][&s.student_id], *score, "{id}");
            }
        }
    }
}

#[test]
fn wishes_added_to_a_former_period_make_it_stale_instead_of_changing_its_history() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/evaluation");
    let bytes = std::fs::read(directory.join("09-tage-ohne-wunsch.json")).unwrap();
    let (_dir, app) = empty();
    let ctx = context();
    let backup = decode_backup(&ctx, bytes.as_slice()).unwrap();
    app.restore(&ctx, &app.snapshot(&ctx).unwrap(), &backup)
        .unwrap();
    let mut input = app.snapshot(&ctx).unwrap().input;
    let mut wish = (input.wishes.iter())
        .find(|w| w.day_id == "previous-mon")
        .unwrap()
        .clone();
    wish.student_id = "anna".into();
    input.wishes = vec![wish];
    let bytes = serde_json::to_vec(&input).unwrap();
    let before = app.snapshot(&ctx).unwrap();
    let change = app
        .prepare_import(&ctx, &before, bytes.as_slice(), true)
        .unwrap();
    assert_eq!(change.effects().stale_periods, ["previous"]);
    app.commit(&ctx, &change).unwrap();
    let changed = app.snapshot(&ctx).unwrap();
    let after = app
        .allocate_with_backend(&ctx, &changed, "current", 60, &Enumerate::default())
        .unwrap();
    let report = result_report(&ctx, &after, "current").unwrap();
    assert_eq!(report.history.len(), 3);
    assert!((report.history.iter()).all(|h| h.mean.is_none() && h.weight == "0"));
}
