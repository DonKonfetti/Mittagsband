use mittagsband_core::{
    context::{Cancelled, Context, DeadlineExceeded},
    optimization::*,
};
use std::{
    fs,
    path::PathBuf,
    sync::OnceLock,
    time::{Duration, Instant},
};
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
fn parses_complete_solution_and_rejects_invalid_columns() {
    let base =
        "Model status\nOptimal\n# Primal solution values\nFeasible\n# Columns 2\nx1 1\nx2 0\n";
    for text in [base.to_string(), base.replace('\n', "\r\n")] {
        assert_eq!(
            parse_solution(text.as_bytes(), 2).unwrap().values,
            vec![true, false]
        )
    }
    for input in [
        base.replace("x1 1", "x1 0.5"),
        base.replace("x1 1", "x1 NaN"),
        base.replace("x1 1", "x1 inf"),
        base.replace("x1 1", "x1 2"),
        base.replace("x2 0", "x1 0"),
        base.replace("x2 0", "x3 0"),
        base.replace("x2 0\n", ""),
        base.replace("Model status\nOptimal\n", ""),
        format!("{base}# Columns 2\nx1 1\nx2 0\n"),
    ] {
        assert!(parse_solution(input.as_bytes(), 2).is_err(), "{input}")
    }
    let limited = parse_solution(
        b"Model status\nTime limit reached\n# Primal solution values\nNone\n",
        2,
    )
    .unwrap();
    assert!(!limited.feasible);
    assert!(parse_solution(base.as_bytes(), 2_000_001).is_err())
}
#[test]
fn model_and_warm_start_include_frozen_goals() {
    let mut r = request();
    r.frozen.push(Row {
        terms: vec![Term {
            variable: 0,
            coefficient: -1,
        }],
        operator: "=".into(),
        bound: -1,
    });
    let dir = tempfile::tempdir().unwrap();
    let lp = dir.path().join("model.lp");
    let warm = dir.path().join("start.sol");
    write_lp(&lp, &r).unwrap();
    write_start(&warm, &r).unwrap();
    let text = fs::read_to_string(lp).unwrap();
    assert!(text.contains(" r1: -1 x1 = -1"));
    assert!(text.contains("Binary\n x1"));
    let data = fs::read(&warm).unwrap();
    assert_eq!(parse_solution(&data, 1).unwrap().values, vec![true]);
    assert!(
        String::from_utf8(data)
            .unwrap()
            .contains("# Rows 2\nr0 1\nr1 -1")
    );
    r.start[0] = false;
    assert!(write_start(&warm, &r).is_err())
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
        assert!(
            Highs {
                path: "never-executed".into()
            }
            .solve(&Context::background(), &r)
            .is_err(),
            "kind {kind}"
        );
        let embedded = EmbeddedHighs.solve(&Context::background(), &r);
        assert!(embedded.is_err(), "kind {kind}")
    }
    let ctx = Context::background();
    ctx.cancel();
    assert!(
        Highs {
            path: PathBuf::new()
        }
        .solve(&ctx, &request())
        .unwrap_err()
        .is::<Cancelled>()
    );
    let error = EmbeddedHighs.solve(&ctx, &request()).unwrap_err();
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
fn embedded_solver_improves_the_start_and_respects_all_rows() {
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
    let s = EmbeddedHighs.solve(&Context::background(), &r).unwrap();
    assert_eq!((s.status.as_str(), s.feasible), ("Optimal", true));
    assert_eq!(s.values, vec![true, false, true]);
    assert_eq!(embedded_version(), "1.16.1");
}
#[test]
fn embedded_solver_keeps_its_best_solution_at_the_time_limit() {
    let r = hard_request(0.5);
    let started = Instant::now();
    let s = EmbeddedHighs.solve(&Context::background(), &r).unwrap();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(
        (s.status.as_str(), s.feasible),
        ("Time limit reached", true)
    );
    verify_rows(&r.model, &r.frozen, &s.values).unwrap();
    assert!(cost(&objective_terms(&r.model.goals[0]), &s.values) < 0);
}
#[test]
fn embedded_solver_stops_if_the_budget_ends_while_loading() {
    // Many rows with one term each: Passing them takes longer than the budget.
    let mut r = request();
    r.model.rows = vec![r.model.rows[0].clone(); 1_000_000];
    let ctx = Context::background().with_timeout(Duration::from_millis(20));
    let error = EmbeddedHighs.solve(&ctx, &r).unwrap_err();
    assert!(error.is::<DeadlineExceeded>());
}
#[test]
fn embedded_solver_can_be_cancelled() {
    let ctx = Context::background();
    let worker = std::thread::spawn({
        let ctx = ctx.clone();
        move || EmbeddedHighs.solve(&ctx, &hard_request(60.0))
    });
    std::thread::sleep(Duration::from_millis(500));
    assert!(!worker.is_finished());
    let started = Instant::now();
    ctx.cancel();
    assert!(worker.join().unwrap().unwrap_err().is::<Cancelled>());
    assert!(started.elapsed() < Duration::from_secs(5))
}
fn synthetic(mode: &str) -> PathBuf {
    static DIR: OnceLock<tempfile::TempDir> = OnceLock::new();
    let dir=DIR.get_or_init(||{let dir=tempfile::tempdir().unwrap();let source=dir.path().join("solver.rs");fs::write(&source,r###"use std::{env,fs,thread,time::Duration};fn main(){let exe=env::current_exe().unwrap();let mode=exe.file_stem().unwrap().to_str().unwrap();let args:Vec<_>=env::args().collect();if args.get(1).is_some_and(|a|a=="child"){thread::sleep(Duration::from_secs(30));return}assert_eq!(args[1],"model.lp");assert!(fs::read_to_string("options.txt").unwrap().contains("mip_rel_gap = 0"));assert!(fs::read_to_string("start.sol").unwrap().contains("# Columns 1"));match mode{"descendant"=>{std::process::Command::new(&exe).arg("child").spawn().unwrap();fs::write("result.sol",b"Model status\nOptimal\n# Primal solution values\nFeasible\n# Columns 1\nx1 1\n").unwrap();},"sleep"=>{fs::write(exe.with_extension("pid"),std::process::id().to_string()).unwrap();thread::sleep(Duration::from_secs(30));},"crash"=>{print!("{}", "o".repeat(1<<20));eprint!("{}tail-marker", "x".repeat(1<<20));std::process::exit(7)},"invalid"=>{fs::write("result.sol",b"Model status\nOptimal\n# Primal solution values\nFeasible\n# Columns 1\nx1 0.5\n").unwrap();},_=>{fs::write("result.sol",b"Model status\nOptimal\n# Primal solution values\nFeasible\n# Columns 1\nx1 1\n").unwrap();}}}"###).unwrap();let exe=dir.path().join(format!("solver{}",std::env::consts::EXE_SUFFIX));let output=std::process::Command::new(std::env::var_os("RUSTC").unwrap_or_else(||"rustc".into())).arg("--edition=2024").arg(&source).arg("-o").arg(&exe).output().unwrap();assert!(output.status.success(),"{}",String::from_utf8_lossy(&output.stderr));for name in ["sleep","crash","invalid","valid","descendant"]{fs::copy(&exe,dir.path().join(format!("{name}{}",std::env::consts::EXE_SUFFIX))).unwrap();}dir});
    dir.path()
        .join(format!("{mode}{}", std::env::consts::EXE_SUFFIX))
}
#[test]
fn process_deadline_failure_invalid_output_and_success() {
    for mode in ["sleep", "crash", "invalid", "valid", "descendant"] {
        let path = synthetic(mode);
        let budget = if mode == "sleep" {
            Duration::from_millis(200)
        } else {
            Duration::from_secs(5)
        };
        let ctx = Context::background().with_timeout(budget);
        let started = Instant::now();
        let result = Highs { path }.solve(&ctx, &request());
        match mode {
            "sleep" => {
                assert!(result.unwrap_err().is::<DeadlineExceeded>());
                assert!(started.elapsed() < Duration::from_secs(2))
            }
            "crash" => {
                let e = result.unwrap_err().to_string();
                assert!(e.contains("tail-marker"));
                assert!(e.len() < 66000)
            }
            "invalid" => assert!(result.is_err()),
            _ => assert_eq!(result.unwrap().values, vec![true]),
        }
    }
}
#[test]
fn explicit_cancel_joins_solver() {
    let path = synthetic("sleep");
    let ctx = Context::background();
    let c = ctx.clone();
    let worker = std::thread::spawn(move || Highs { path }.solve(&c, &request()));
    std::thread::sleep(Duration::from_millis(100));
    ctx.cancel();
    assert!(worker.join().unwrap().unwrap_err().is::<Cancelled>())
}
#[test]
#[ignore = "Benötigt einen ausdrücklich bereitgestellten MITTAGSBAND_HIGHS_TEST_PATH"]
fn optional_native_solver_accepts_known_optimum() {
    let path = std::env::var_os("MITTAGSBAND_HIGHS_TEST_PATH")
        .expect("lokalen HiGHS ausdrücklich über MITTAGSBAND_HIGHS_TEST_PATH bereitstellen");
    let s = Highs { path: path.into() }
        .solve(
            &Context::background().with_timeout(Duration::from_secs(10)),
            &request(),
        )
        .unwrap();
    assert_eq!(s.status, "Optimal");
    assert_eq!(s.values, vec![true])
}
#[test]
fn exited_solver_descendant_cannot_hold_log_pipes_open() {
    let started = Instant::now();
    let result = Highs {
        path: synthetic("descendant"),
    }
    .solve(
        &Context::background().with_timeout(Duration::from_secs(3)),
        &request(),
    )
    .unwrap();
    assert_eq!(result.values, vec![true]);
    assert!(started.elapsed() < Duration::from_secs(2))
}
#[cfg(windows)]
#[test]
fn windows_console_interrupt_is_owned_by_application() {
    use std::{
        os::windows::process::CommandExt,
        sync::atomic::{AtomicBool, Ordering},
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, WAIT_TIMEOUT},
        System::{Console::*, Threading::*},
    };
    const MARKER: &str = "MITTAGSBAND_RUST_SOLVER_CONSOLE_TEST";
    if std::env::var_os(MARKER).is_none() {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "windows_console_interrupt_is_owned_by_application",
                "--nocapture",
            ])
            .env(MARKER, "1")
            .creation_flags(CREATE_NEW_CONSOLE)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                let output = child.wait_with_output().unwrap();
                assert!(
                    status.success(),
                    "{}{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
                return;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("isolierter Windows-Konsolentest überschreitet Zeitbudget")
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    static INTERRUPTED: AtomicBool = AtomicBool::new(false);
    unsafe extern "system" fn handler(event: u32) -> i32 {
        if event == CTRL_BREAK_EVENT {
            INTERRUPTED.store(true, Ordering::SeqCst);
            1
        } else {
            0
        }
    }
    assert_ne!(unsafe { SetConsoleCtrlHandler(Some(handler), 1) }, 0);
    let path = synthetic("sleep");
    let ready = path.with_extension("pid");
    let ctx = Context::background();
    let cancellation = ctx.clone();
    let (sender, receiver) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let _ = sender.send(Highs { path }.solve(&cancellation, &request()));
    });
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let deadline = Instant::now() + Duration::from_secs(5);
        let pid = loop {
            if let Ok(text) = fs::read_to_string(&ready) {
                break text.parse::<u32>().unwrap();
            }
            assert!(
                Instant::now() < deadline,
                "synthetischer Solver startet nicht"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
        assert!(!process.is_null());
        assert_ne!(unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, 0) }, 0);
        let deadline = Instant::now() + Duration::from_secs(3);
        while !INTERRUPTED.load(Ordering::SeqCst) {
            assert!(
                Instant::now() < deadline,
                "Anwendung empfängt kein Konsolensignal"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let status = unsafe { WaitForSingleObject(process, 300) };
        unsafe {
            CloseHandle(process);
        };
        assert_eq!(
            status, WAIT_TIMEOUT,
            "Konsolensignal beendet Solver vor Context-Abbruch"
        );
        ctx.cancel();
        receiver.recv_timeout(Duration::from_secs(3)).unwrap()
    }));
    ctx.cancel();
    worker.join().unwrap();
    unsafe {
        SetConsoleCtrlHandler(Some(handler), 0);
    };
    match outcome {
        Ok(result) => assert!(result.unwrap_err().is::<Cancelled>()),
        Err(panic) => std::panic::resume_unwind(panic),
    }
}
