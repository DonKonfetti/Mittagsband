use mittagsband_core::{
    context::{Cancelled, Context, DeadlineExceeded},
    optimization::*,
};
use std::time::{Duration, Instant};
fn request() -> Request {
    Request {
        model: Model {
            variables: 1,
            rows: vec![Row {
                terms: vec![Term {
                    variable: 0,
                    coefficient: 1,
                }],
                operator: "=".into(),
                bound: 1,
            }],
            goals: [vec![-1], vec![0], vec![0]],
        },
        goal: 0,
        start: vec![true],
        frozen: vec![],
        seconds: 1.0,
    }
}
#[test]
fn unsafe_requests_never_execute() {
    for kind in 0..10 {
        let mut r = request();
        match kind {
            0 => r.goal = 3,
            1 => r.model.rows[0].terms[0].variable = 2,
            2 => r.seconds = f64::NAN,
            3 => r.seconds = f64::INFINITY,
            4 => r.model.goals[0][0] = 1_000_000_000_000_000,
            5 => r.model.rows[0].bound = i64::MAX,
            6 => r.model.rows[0].operator = ">=".into(),
            7 => r.model.goals[0].clear(),
            // Satisfied by the start, so only the repeated variable is wrong.
            8 => {
                let term = Term {
                    variable: 0,
                    coefficient: 0,
                };
                r.model.rows[0].terms.push(term)
            }
            _ => r.start[0] = false,
        }
        let result = Highs.solve(&Context::background(), &r);
        assert!(result.is_err(), "kind {kind}")
    }
    let ctx = Context::background();
    ctx.cancel();
    let error = Highs.solve(&ctx, &request()).unwrap_err();
    assert!(error.is::<Cancelled>())
}
/// Rows with random coefficients, each limited to half their sum: hard to solve optimally.
fn hard_request(seconds: f64) -> Request {
    let variables = 200;
    let mut seed = 1u64;
    let mut coefficient = || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as i64 % 900 + 100
    };
    let rows = (0..30)
        .map(|_| {
            let terms: Vec<_> = (0..variables)
                .map(|variable| Term {
                    variable,
                    coefficient: coefficient(),
                })
                .collect();
            Row {
                bound: terms.iter().map(|t| t.coefficient).sum::<i64>() / 2,
                terms,
                operator: "<=".into(),
            }
        })
        .collect();
    let profit = (0..variables).map(|_| -coefficient()).collect();
    Request {
        model: Model {
            variables,
            rows,
            goals: [profit, vec![0; variables], vec![0; variables]],
        },
        goal: 0,
        start: vec![false; variables],
        frozen: vec![],
        seconds,
    }
}
#[test]
fn solver_improves_the_start_and_respects_all_rows() {
    let row = |variables: &[usize], operator: &str, bound| Row {
        terms: (variables.iter())
            .map(|&variable| Term {
                variable,
                coefficient: 1,
            })
            .collect(),
        operator: operator.into(),
        bound,
    };
    // Exactly two of three; the frozen row excludes the cheapest pair.
    let r = Request {
        model: Model {
            variables: 3,
            rows: vec![row(&[0, 1, 2], "=", 2)],
            goals: [vec![0; 3], vec![-999_999_999_999_999, -5, -4], vec![0; 3]],
        },
        goal: 1,
        start: vec![false, true, true],
        frozen: vec![row(&[0, 1], "<=", 1)],
        seconds: 10.0,
    };
    let s = Highs.solve(&Context::background(), &r).unwrap();
    assert_eq!((s.status.as_str(), s.feasible), ("Optimal", true));
    assert_eq!(s.values, vec![true, false, true]);
}
#[test]
fn solver_keeps_its_best_solution_at_the_time_limit() {
    let r = hard_request(0.5);
    let started = Instant::now();
    let s = Highs.solve(&Context::background(), &r).unwrap();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(
        (s.status.as_str(), s.feasible),
        ("Time limit reached", true)
    );
    verify_rows(&r.model, &r.frozen, &s.values).unwrap();
    assert!(cost(&objective_terms(&r.model.goals[0]), &s.values) < 0);
}
#[test]
fn solver_stops_if_the_budget_ends_while_loading() {
    // Many rows with one term each: Passing them takes longer than the budget.
    let mut r = request();
    r.model.rows = vec![r.model.rows[0].clone(); 1_000_000];
    let ctx = Context::background().with_timeout(Duration::from_millis(20));
    let error = Highs.solve(&ctx, &r).unwrap_err();
    assert!(error.is::<DeadlineExceeded>());
}
#[test]
fn solver_can_be_cancelled() {
    let ctx = Context::background();
    let worker = std::thread::spawn({
        let ctx = ctx.clone();
        move || Highs.solve(&ctx, &hard_request(60.0))
    });
    std::thread::sleep(Duration::from_millis(500));
    assert!(!worker.is_finished());
    let started = Instant::now();
    ctx.cancel();
    assert!(worker.join().unwrap().unwrap_err().is::<Cancelled>());
    assert!(started.elapsed() < Duration::from_secs(5))
}
