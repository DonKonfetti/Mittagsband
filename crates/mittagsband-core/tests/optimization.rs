use anyhow::Result;
use mittagsband_core::{
    context::{Cancelled, Context, DeadlineExceeded},
    domain::*,
    model::{self, Condition, Dataset, Participation, Period, Restriction, SchoolYear, Wish},
    optimization::{self, *},
};
use num_rational::BigRational;
use std::{
    cell::Cell,
    ops::{Deref, DerefMut},
    time::Duration,
};

struct Planning {
    input: Dataset,
    results: Vec<PeriodResult>,
}
impl Deref for Planning {
    type Target = Dataset;
    fn deref(&self) -> &Dataset {
        &self.input
    }
}
impl DerefMut for Planning {
    fn deref_mut(&mut self) -> &mut Dataset {
        &mut self.input
    }
}
/// Like the application: checked data and a limited time.
fn run(ctx: &Context, d: &Planning, backend: &dyn Backend) -> Result<optimization::Result> {
    model::validate(&Context::background(), d).unwrap();
    let ctx = ctx.with_timeout(Duration::from_secs(60));
    optimization::run(&ctx, d, &d.results, "p", backend)
}
fn period(id: &str, start_year: i16, scores: &[&str]) -> Period {
    Period {
        id: id.into(),
        start_year,
        name: id.into(),
        start: format!("{start_year}-10-01"),
        end: format!("{}-01-31", start_year + 1),
        max_wishes: scores.len() as i64,
        scores: scores.iter().map(|s| Score::new(s).unwrap()).collect(),
    }
}
fn course(id: &str) -> Course {
    Course {
        id: id.into(),
        name: format!("Kurs {id}"),
        ..Default::default()
    }
}
fn capacity(offer: &str, value: usize) -> Restriction {
    Restriction {
        offer_id: offer.into(),
        condition: Condition::MaxParticipants {
            value: value as i64,
        },
    }
}
/// Also adds the school-year record of student `s`.
fn participate(d: &mut Dataset, s: usize, period: &str, start_year: i16) {
    let student_id = format!("s{s}");
    if !(d.student_years.iter()).any(|y| y.start_year == start_year && y.student_id == student_id) {
        d.student_years.push(model::StudentYear {
            start_year,
            student_id: student_id.clone(),
            grade: 4,
            home_group: String::new(),
            status: model::StudentStatus::Active,
            attributes: Default::default(),
        });
    }
    d.participations.push(Participation {
        period_id: period.into(),
        student_id,
    });
}
fn fixture(students: usize, days: usize) -> Planning {
    let mut d = Dataset {
        school_years: [2025, 2026]
            .map(|start_year| SchoolYear { start_year })
            .to_vec(),
        periods: vec![period("p", 2026, &["1", "1/2"])],
        courses: vec![course("a"), course("b")],
        ..Default::default()
    };
    for i in 0..students {
        d.students.push(model::Student {
            id: format!("s{i}"),
            first_name: "Kind".into(),
            last_name: i.to_string(),
            gender: "female".into(),
            attributes: Default::default(),
        });
        participate(&mut d, i, "p", 2026);
    }
    for i in 0..days {
        let id = format!("d{i}");
        d.days.push(Day {
            id: id.clone(),
            period_id: "p".into(),
            weekday: i as i64 + 1,
        });
        for course in ["a", "b"] {
            let offer = format!("{id}{course}");
            d.offers.push(Offer {
                id: offer.clone(),
                day_id: id.clone(),
                course_id: course.into(),
                ..Default::default()
            });
            (d.restrictions).push(capacity(&offer, if course == "a" { 1 } else { students }));
        }
    }
    Planning {
        input: d,
        results: vec![],
    }
}
fn wish(d: &mut Dataset, s: usize, day: usize, priority: i64, course: &str) {
    d.wishes.push(Wish {
        student_id: format!("s{s}"),
        day_id: format!("d{day}"),
        priority,
        offer_id: format!("d{day}{course}"),
    })
}
fn unavailable(d: &mut Dataset, s: usize, day: usize) {
    let id = format!("d{day}x");
    d.courses.push(course(&id));
    d.offers.push(Offer {
        id: id.clone(),
        day_id: format!("d{day}"),
        course_id: id.clone(),
        ..Default::default()
    });
    d.restrictions.push(capacity(&id, 0));
    wish(d, s, day, 1, "x")
}
fn former_day(d: &mut Dataset, period: &str, weekday: i64) {
    let id = format!("{period}-{weekday}");
    d.days.push(Day {
        id: id.clone(),
        period_id: period.into(),
        weekday,
    });
    d.offers.push(Offer {
        id: format!("{id}a"),
        day_id: id,
        course_id: "a".into(),
        ..Default::default()
    });
}
fn former_wish(d: &mut Dataset, s: usize, period: &str, weekday: i64) {
    d.wishes.push(Wish {
        student_id: format!("s{s}"),
        day_id: format!("{period}-{weekday}"),
        priority: 1,
        offer_id: format!("{period}-{weekday}a"),
    });
}
/// A former period of one day with a wish.
fn history(d: &mut Planning, s: usize, id: &str, score: &str) {
    if !d.periods.iter().any(|p| p.id == id) {
        // Periods must not overlap.
        let month = 8 + d.periods.len();
        let mut former = period(id, 2025, &["1"]);
        former.start = format!("2025-{month:02}-01");
        former.end = format!("2025-{month:02}-28");
        d.periods.push(former);
        former_day(d, id, 1);
    }
    participate(d, s, id, 2025);
    former_wish(d, s, id, 1);
    d.results.push(PeriodResult {
        period_id: id.into(),
        student_id: format!("s{s}"),
        score: Score::new(score).unwrap(),
    })
}
#[derive(Default)]
struct Enumerate {
    calls: Cell<usize>,
}
impl Backend for Enumerate {
    fn solve(&self, ctx: &Context, r: &Request) -> Result<Solution> {
        self.calls.set(self.calls.get() + 1);
        assert!(r.model.variables < 26);
        let mut best = None;
        for mask in 0u64..(1 << r.model.variables) {
            ctx.check()?;
            let values: Vec<_> = (0..r.model.variables)
                .map(|i| mask & (1 << i) != 0)
                .collect();
            if verify_rows(&r.model, &r.frozen, &values).is_err() {
                continue;
            }
            let c = cost(&objective_terms(&r.model.goals[r.goal]), &values);
            if best.as_ref().is_none_or(|(old, _)| c < *old) {
                best = Some((c, values))
            }
        }
        Ok(match best {
            Some((_, values)) => Solution {
                status: "Optimal".into(),
                feasible: true,
                values,
            },
            None => Solution {
                status: "Infeasible".into(),
                ..Default::default()
            },
        })
    }
}
struct Reply<F>(F);
impl<F: Fn(&Context, &Request) -> Result<Solution>> Backend for Reply<F> {
    fn solve(&self, c: &Context, r: &Request) -> Result<Solution> {
        (self.0)(c, r)
    }
}
#[test]
fn lexicographic_goals() {
    let mut cases = Vec::new();
    let mut d = fixture(2, 2);
    wish(&mut d, 0, 0, 1, "a");
    wish(&mut d, 0, 1, 1, "a");
    wish(&mut d, 1, 0, 2, "a");
    unavailable(&mut d, 1, 0);
    cases.push((d, 0, "3/2", "0"));
    let mut d = fixture(2, 1);
    wish(&mut d, 0, 0, 1, "a");
    wish(&mut d, 0, 0, 2, "b");
    wish(&mut d, 1, 0, 1, "b");
    wish(&mut d, 1, 0, 2, "a");
    cases.push((d, 0, "2", "0"));
    for score in ["1", "1/2", "0"] {
        let mut d = fixture(2, 1);
        if score != "1" {
            d.periods[0].scores[1] = Score::new(score).unwrap();
            unavailable(&mut d, 0, 0)
        }
        wish(&mut d, 0, 0, if score == "1" { 1 } else { 2 }, "a");
        wish(&mut d, 1, 0, 1, "a");
        history(&mut d, 0, "old", "0");
        history(&mut d, 1, "old", "1");
        cases.push((d, 1, score, "1/2"))
    }
    let mut d = fixture(2, 2);
    for s in 0..2 {
        for day in 0..2 {
            wish(&mut d, s, day, 1, "a");
            wish(&mut d, s, day, 2, "b")
        }
    }
    history(&mut d, 0, "old", "0");
    history(&mut d, 1, "old", "1");
    cases.push((d, 0, "3", "0"));
    let mut d = fixture(1, 1);
    d.periods[0].scores[1] = Score::new("0").unwrap();
    wish(&mut d, 0, 0, 2, "a");
    unavailable(&mut d, 0, 0);
    cases.push((d, 0, "0", "0"));
    let mut d = fixture(2, 2);
    wish(&mut d, 0, 0, 1, "a");
    wish(&mut d, 0, 1, 1, "a");
    wish(&mut d, 1, 0, 2, "b");
    history(&mut d, 0, "old", "0");
    history(&mut d, 1, "old", "1");
    cases.push((d, 0, "3", "0"));
    for (d, missing, score, fairness) in cases {
        let before = serde_json::to_value(&*d).unwrap();
        let r = run(&Context::background(), &d, &Enumerate::default()).unwrap();
        assert_eq!(r.status, "optimal");
        assert_eq!(r.proven_stages, vec![1, 2, 3]);
        assert_eq!(r.value.students_without_fulfilled_wish, missing);
        assert_eq!(r.value.total_score.0, score);
        assert_eq!(r.value.weighted_fairness, fairness);
        assert_eq!(serde_json::to_value(&*d).unwrap(), before)
    }
}
#[test]
fn school_year_attributes_constrain_assignments() {
    let mut d = fixture(2, 1);
    for (s, haus) in [1, 2].into_iter().enumerate() {
        // Only the school-year value counts, even if the permanent one would match.
        let value = |n: i32| serde_json::json!(n).into();
        d.students[s].attributes.insert("haus".into(), value(1));
        (d.student_years[s].attributes).insert("haus".into(), value(haus));
    }
    d.restrictions.push(Restriction {
        offer_id: "d0a".into(),
        condition: Condition::Attribute {
            attribute: "haus".into(),
            value: serde_json::json!(1).into(),
        },
    });
    wish(&mut d, 0, 0, 1, "a");
    wish(&mut d, 1, 0, 1, "b");
    let r = run(&Context::background(), &d, &Enumerate::default()).unwrap();
    assert!(
        r.allocations
            .iter()
            .all(|a| a.student_id != "s1" || a.offer_id == "d0b")
    );
    assert_eq!(r.value.total_score.0, "2")
}
#[test]
fn history_aggregation_and_neutral_missing_history() {
    let mut d = fixture(3, 1);
    history(&mut d, 0, "old-a", "0");
    history(&mut d, 0, "old-b", "1");
    history(&mut d, 1, "old-a", "1");
    for s in 0..3 {
        wish(&mut d, s, 0, 1, "a")
    }
    let r = run(&Context::background(), &d, &Enumerate::default()).unwrap();
    assert_eq!(r.history[0].mean.as_ref().unwrap().0, "1/2");
    assert_eq!(r.history[0].weight, "1/4");
    assert_eq!(r.history[1].weight, "-1/4");
    assert!(r.history[2].mean.is_none());
    assert_eq!(r.history[2].weight, "0");
    assert_eq!(r.value.weighted_fairness, "1/4")
}
/// Mean and weight of every student as text.
fn histories(d: &Planning) -> Vec<(Option<String>, String)> {
    let r = run(&Context::background(), d, &Enumerate::default()).unwrap();
    (r.history.into_iter())
        .map(|h| (h.mean.map(|m| m.0), h.weight))
        .collect()
}
fn known(mean: &str, weight: &str) -> (Option<String>, String) {
    (Some(mean.into()), weight.into())
}
fn neutral() -> (Option<String>, String) {
    (None, "0".into())
}
#[test]
fn a_period_without_wishes_is_no_history() {
    let mut d = fixture(3, 1);
    history(&mut d, 0, "old-a", "0");
    history(&mut d, 1, "old-a", "1/2");
    history(&mut d, 2, "old-a", "1");
    d.wishes.retain(|w| w.student_id != "s0");
    // Neither a weight of its own nor an influence on the average of the others.
    assert_eq!(
        histories(&d),
        [neutral(), known("1/2", "1/4"), known("1", "-1/4")]
    );
    // Another period with wishes counts alone.
    history(&mut d, 0, "old-b", "1");
    assert_eq!(histories(&d)[0], known("1", "-1/6"));
}
#[test]
fn nobody_has_a_history_without_any_former_wish() {
    let mut d = fixture(2, 1);
    history(&mut d, 0, "old", "0");
    history(&mut d, 1, "old", "0");
    d.wishes.clear();
    assert_eq!(histories(&d), [neutral(), neutral()]);
}
#[test]
fn only_days_with_a_wish_count_as_history() {
    let mut d = fixture(3, 1);
    // Saved means of a period of two days: one wish fulfilled, one of two, one not fulfilled.
    history(&mut d, 0, "old-a", "1/2");
    history(&mut d, 1, "old-a", "1/2");
    history(&mut d, 2, "old-a", "0");
    former_day(&mut d, "old-a", 2);
    former_wish(&mut d, 1, "old-a", 2);
    assert_eq!(
        histories(&d),
        [known("1", "-1/2"), known("1/2", "0"), known("0", "1/2")]
    );
    // Periods count equally, however many days with a wish they have.
    history(&mut d, 1, "old-b", "1");
    assert_eq!(histories(&d)[1].0.as_deref(), Some("3/4"));
}
#[test]
fn several_wishes_on_one_day_count_as_one_day() {
    let mut d = fixture(1, 1);
    history(&mut d, 0, "old", "1/2");
    let former = d.periods.iter_mut().find(|p| p.id == "old").unwrap();
    former.max_wishes = 2;
    former.scores.push(Score::new("1/2").unwrap());
    d.offers.push(Offer {
        id: "old-1b".into(),
        day_id: "old-1".into(),
        course_id: "b".into(),
        ..Default::default()
    });
    d.wishes.push(Wish {
        student_id: "s0".into(),
        day_id: "old-1".into(),
        priority: 2,
        offer_id: "old-1b".into(),
    });
    assert_eq!(histories(&d), [known("1/2", "0")]);
}
/// A school where the number of former periods and of days with a wish differs between students.
fn long_history(students: usize, periods: usize, score: i64) -> Planning {
    let mut d = fixture(students, 1);
    for s in 0..students {
        wish(&mut d, s, 0, 1, "a");
    }
    let first = 2026 - periods as i16 / 2;
    d.school_years = (first..=2026)
        .map(|start_year| SchoolYear { start_year })
        .collect();
    for n in 0..periods {
        let year = first + n as i16 / 2;
        let id = format!("old{n}");
        let mut former = period(&id, year, &["1"]);
        (former.start, former.end) = if n % 2 == 0 {
            (format!("{year}-08-01"), format!("{}-01-31", year + 1))
        } else {
            (format!("{}-02-01", year + 1), format!("{}-06-30", year + 1))
        };
        d.periods.push(former);
        for day in 1..=5 {
            former_day(&mut d, &id, day);
        }
        for s in (0..students).filter(|s| s % periods >= n) {
            participate(&mut d, s, &id, year);
            let wished = (s / periods + n) % 5 + 1;
            for day in 1..=wished {
                former_wish(&mut d, s, &id, day as i64);
            }
            // Some of the wishes with a score of 1, some with the other one, some not fulfilled.
            let points: i64 = (0..wished).map(|day| [100, score, 0][(s + day) % 3]).sum();
            d.results.push(PeriodResult {
                period_id: id.clone(),
                student_id: format!("s{s}"),
                score: Score::new(&format!("{points}/500")).unwrap(),
            });
        }
    }
    d
}
#[test]
fn long_histories_of_a_large_school_stay_within_the_solver_limits() {
    // Only the second case needs two passes for the second goal.
    for (students, periods, score, passes) in [(499, 12, 50, 3), (997, 18, 67, 4)] {
        let d = long_history(students, periods, score);
        let calls = Cell::new(0);
        let backend = Reply(|_: &Context, r: &Request| {
            validate_request(r)?;
            calls.set(calls.get() + 1);
            Ok(Solution {
                status: "Optimal".into(),
                feasible: true,
                values: r.start.clone(),
            })
        });
        let r = run(&Context::background(), &d, &backend).unwrap();
        assert_eq!(calls.get(), passes);
        assert_eq!(r.proven_stages, [1, 2, 3]);
        assert_eq!(r.stage_statuses.len(), 3);
        assert!((r.history.iter()).all(|h| h.mean.is_some()));
    }
}
#[test]
fn an_optimum_with_a_carry_that_is_too_small_is_rejected() {
    let students = 997;
    let places = 500;
    let mut d = long_history(students, 18, 67);
    d.restrictions.retain(|r| r.offer_id != "d0a");
    d.restrictions.push(capacity("d0a", places));
    // As returned: one bit of the carry missing, which costs the first pass of the second goal.
    let backend = Reply(|_: &Context, r: &Request| {
        let mut values = r.start.clone();
        if r.goal == 0 {
            // Two offers per student, followed by one variable for a fulfilled wish.
            for s in 0..students {
                let fulfilled = s < places;
                values[2 * s] = fulfilled;
                values[2 * s + 1] = !fulfilled;
                values[2 * students + s] = fulfilled;
            }
        }
        let carry = 3 * students;
        if r.goal == 1 && r.frozen.len() == 1 {
            let set = (carry..values.len()).find(|i| values[*i]).unwrap();
            values[set] = false;
        }
        Ok(Solution {
            status: "Optimal".into(),
            feasible: true,
            values,
        })
    });
    let error = run(&Context::background(), &d, &backend).unwrap_err();
    assert!(format!("{error:#}").contains("ohne andere Zuteilung"));
}
/// Four students compete for two places with weights beyond the solver limits. Most of the
/// histories differ only slightly, so that both parts of the split goal decide.
fn check_split_goals(backend: &dyn Backend, cases: u64) {
    let denominator = 1_000_000_007u64 * 998_244_353;
    let mut seed = 7u64;
    let mut random = |below: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) % below
    };
    let mut split = 0;
    for case in 0..cases {
        let mut d = fixture(4, 1);
        let place = |r: &&mut Restriction| r.offer_id == "d0a";
        d.restrictions.iter_mut().find(place).unwrap().condition =
            Condition::MaxParticipants { value: 2 };
        for s in 0..4 {
            wish(&mut d, s, 0, 1, "a");
            // Every fifth student is new and therefore neutral.
            if random(5) > 0 {
                let numerator = denominator / (2 + random(2)) + random(1000);
                history(&mut d, s, "old", &format!("{numerator}/{denominator}"));
            }
        }
        let calls = Cell::new(0);
        let counting = Reply(|ctx: &Context, r: &Request| {
            validate_request(r)?;
            calls.set(calls.get() + 1);
            backend.solve(ctx, r)
        });
        let r = run(&Context::background(), &d, &counting).unwrap();
        assert_eq!(r.status, "optimal", "case {case}");
        assert_eq!(r.value.students_without_fulfilled_wish, 2);
        let weights: Vec<BigRational> = (r.history.iter())
            .map(|h| h.weight.parse().unwrap())
            .collect();
        let pairs = (0..4).flat_map(|a| (0..a).map(move |b| (a, b)));
        let best = pairs.map(|(a, b)| &weights[a] + &weights[b]).max();
        let fairness: BigRational = r.value.weighted_fairness.parse().unwrap();
        assert_eq!(Some(fairness), best, "case {case}");
        split += u64::from(calls.get() == 4);
    }
    assert!(
        2 * split > cases,
        "only {split} of {cases} cases were split"
    );
}
#[test]
fn split_goals_find_the_exact_optimum() {
    check_split_goals(&Enumerate::default(), 40);
}
#[test]
#[ignore = "Benötigt einen ausdrücklich bereitgestellten MITTAGSBAND_HIGHS_TEST_PATH"]
fn native_highs_finds_the_exact_optimum_of_split_goals() {
    let path = std::env::var_os("MITTAGSBAND_HIGHS_TEST_PATH")
        .expect("lokalen HiGHS ausdrücklich über MITTAGSBAND_HIGHS_TEST_PATH bereitstellen");
    check_split_goals(&Highs { path: path.into() }, 40);
}
#[test]
fn a_history_beyond_the_exact_limit_names_the_student() {
    // With wishes on two of three days, 1/2^2047 becomes 3/2^2048.
    let mut d = fixture(1, 1);
    let denominator = num_bigint::BigInt::from(1) << 2047usize;
    history(&mut d, 0, "old", &format!("1/{denominator}"));
    assert!(run(&Context::background(), &d, &Enumerate::default()).is_ok());
    former_day(&mut d, "old", 2);
    former_day(&mut d, "old", 3);
    former_wish(&mut d, 0, "old", 2);
    let backend = Enumerate::default();
    let error = run(&Context::background(), &d, &backend).unwrap_err();
    assert!(format!("{error:#}").contains("Historie von Schüler s0"));
    assert_eq!(backend.calls.get(), 0);
}
#[test]
fn time_limit_keeps_complete_witness() {
    let mut d = fixture(2, 1);
    for s in 0..2 {
        wish(&mut d, s, 0, 1, "a")
    }
    for external in [false, true] {
        let b = Reply(move |_: &Context, _: &Request| {
            if external {
                Err(DeadlineExceeded.into())
            } else {
                Ok(Solution {
                    status: "Time limit reached".into(),
                    ..Default::default()
                })
            }
        });
        let r = run(&Context::background(), &d, &b).unwrap();
        assert!(r.timed_out);
        assert_eq!(r.status, "feasible");
        assert_eq!(r.allocations.len(), 2);
        assert!(r.proven_stages.is_empty())
    }
}
#[test]
fn infeasibility_and_cancellation_precede_solver() {
    let mut d = fixture(2, 1);
    d.restrictions = vec![capacity("d0a", 0), capacity("d0b", 0)];
    let b = Enumerate::default();
    assert!(run(&Context::background(), &d, &b).is_err());
    let ctx = Context::background();
    ctx.cancel();
    assert!(run(&ctx, &fixture(1, 1), &b).unwrap_err().is::<Cancelled>());
    assert_eq!(b.calls.get(), 0)
}
#[test]
fn exact_scaling_rejects_rounding() {
    let ctx = Context::background();
    let v = vec![
        BigRational::new(1.into(), 2.into()),
        BigRational::new((-1).into(), 3.into()),
        BigRational::from_integer(0.into()),
    ];
    assert_eq!(exact_integers(&ctx, &v).unwrap(), vec![3, -2, 0]);
    let v = vec![
        BigRational::from_integer(1.into()),
        BigRational::new(1.into(), 1_000_000_000_000_000i64.into()),
    ];
    assert!(exact_integers(&ctx, &v).is_err());
    assert!(
        exact_integers(&ctx.with_timeout(Duration::ZERO), &v)
            .unwrap_err()
            .is::<DeadlineExceeded>()
    )
}
#[test]
fn invalid_candidates_never_succeed() {
    let mut d = fixture(1, 1);
    wish(&mut d, 0, 0, 1, "a");
    for kind in 0..5 {
        let b = Reply(move |_: &Context, r: &Request| {
            Ok(match kind {
                0 => Solution {
                    status: "Optimal".into(),
                    ..Default::default()
                },
                1 => Solution {
                    status: "Optimal".into(),
                    feasible: true,
                    values: vec![],
                },
                2 => {
                    let mut values = r.start.clone();
                    values[0] = false;
                    Solution {
                        status: "Optimal".into(),
                        feasible: true,
                        values,
                    }
                }
                3 => Solution {
                    status: "Infeasible".into(),
                    ..Default::default()
                },
                _ => Solution {
                    status: "Optimal".into(),
                    feasible: true,
                    values: vec![false, true, false],
                },
            })
        });
        assert!(run(&Context::background(), &d, &b).is_err(), "kind {kind}")
    }
}
#[test]
fn better_unproven_incumbent_and_frozen_goals() {
    let mut d = fixture(2, 2);
    wish(&mut d, 0, 0, 1, "a");
    wish(&mut d, 0, 1, 1, "a");
    wish(&mut d, 1, 0, 2, "a");
    let enumerator = Enumerate::default();
    let b = Reply(|ctx: &Context, r: &Request| {
        let mut s = enumerator.solve(ctx, r)?;
        s.status = "Time limit reached".into();
        Ok(s)
    });
    let result = run(&Context::background(), &d, &b).unwrap();
    assert!(result.timed_out);
    assert_eq!(result.value.students_without_fulfilled_wish, 0);
    assert_eq!(result.value.total_score.0, "2");
    assert!(result.proven_stages.is_empty());
    let b = Reply(|ctx: &Context, r: &Request| {
        if r.goal == 0 {
            return enumerator.solve(ctx, r);
        }
        Ok(Solution {
            status: "Optimal".into(),
            feasible: true,
            values: vec![
                true, false, false, true, true, false, false, true, true, false,
            ],
        })
    });
    assert!(run(&Context::background(), &d, &b).is_err());
}
#[test]
fn optimization_matches_independent_assignment_oracle() {
    let patterns: Vec<Vec<(&str, i64)>> = vec![
        vec![],
        vec![("a", 1)],
        vec![("b", 1)],
        vec![("a", 2)],
        vec![("b", 2)],
        vec![("a", 1), ("b", 2)],
        vec![("b", 1), ("a", 2)],
    ];
    for a in &patterns {
        for b in &patterns {
            let mut d = fixture(2, 1);
            for (s, pattern) in [a, b].iter().enumerate() {
                for &(course, priority) in *pattern {
                    wish(&mut d, s, 0, priority, course)
                }
            }
            let mut best = (3, BigRational::from_integer((-1).into()));
            for courses in [["a", "b"], ["b", "a"], ["b", "b"]] {
                let mut missing = 0;
                let mut total = BigRational::from_integer(0.into());
                for (s, course) in courses.iter().enumerate() {
                    let pattern = [a, b][s];
                    if let Some((_, priority)) = pattern.iter().find(|(c, _)| c == course) {
                        let rank = pattern.iter().filter(|(_, p)| p < priority).count();
                        total += d.periods[0].scores[rank].rat()
                    } else {
                        missing += 1
                    }
                }
                if missing < best.0 || (missing == best.0 && total > best.1) {
                    best = (missing, total)
                }
            }
            let result = run(&Context::background(), &d, &Enumerate::default()).unwrap();
            assert_eq!(result.value.students_without_fulfilled_wish, best.0);
            assert_eq!(result.value.total_score.rat(), best.1)
        }
    }
}
#[test]
fn derived_historical_fairness_is_not_restricted_to_imported_score_precision() {
    let mut d = fixture(2, 1);
    wish(&mut d, 0, 0, 1, "a");
    wish(&mut d, 1, 0, 1, "a");
    let denominator = (num_bigint::BigInt::from(1) << 1025usize) - num_bigint::BigInt::from(1);
    history(&mut d, 0, "old", &format!("1/{denominator}"));
    history(&mut d, 1, "old", &format!("1/{}", denominator - 2));
    let result = run(&Context::background(), &d, &Enumerate::default()).unwrap();
    assert_eq!(result.status, "optimal");
    assert_eq!(result.value.students_without_fulfilled_wish, 1);
    let fairness = result
        .value
        .weighted_fairness
        .parse::<BigRational>()
        .unwrap();
    assert!(fairness > BigRational::from_integer(0.into()));
    assert!(fairness.denom().bits() > 2048);
}
#[test]
fn cancellation_during_backend_never_returns_incumbent() {
    let mut d = fixture(1, 1);
    wish(&mut d, 0, 0, 1, "a");
    let b = Reply(|ctx: &Context, r: &Request| {
        ctx.cancel();
        Ok(Solution {
            status: "Time limit reached".into(),
            feasible: true,
            values: r.start.clone(),
        })
    });
    assert!(
        run(&Context::background(), &d, &b)
            .unwrap_err()
            .is::<Cancelled>()
    )
}
#[test]
fn complete_candidates_cannot_exceed_capacity_or_break_frozen_history() {
    let mut d = fixture(2, 1);
    wish(&mut d, 0, 0, 1, "a");
    wish(&mut d, 1, 0, 1, "a");
    let b = Reply(|_: &Context, _: &Request| {
        Ok(Solution {
            status: "Optimal".into(),
            feasible: true,
            values: vec![true, false, true, false, true, true],
        })
    });
    assert!(run(&Context::background(), &d, &b).is_err());
    history(&mut d, 0, "old", "0");
    history(&mut d, 1, "old", "1");
    let enumerator = Enumerate::default();
    let b = Reply(|ctx: &Context, r: &Request| {
        if r.goal < 2 {
            enumerator.solve(ctx, r)
        } else {
            Ok(Solution {
                status: "Optimal".into(),
                feasible: true,
                values: vec![false, true, true, false, false, true],
            })
        }
    });
    assert!(run(&Context::background(), &d, &b).is_err())
}
#[test]
#[ignore = "Benötigt einen ausdrücklich bereitgestellten MITTAGSBAND_HIGHS_TEST_PATH"]
fn optional_native_highs_matches_known_three_stage_optimum() {
    let path = std::env::var_os("MITTAGSBAND_HIGHS_TEST_PATH")
        .expect("lokalen HiGHS ausdrücklich über MITTAGSBAND_HIGHS_TEST_PATH bereitstellen");
    let mut d = fixture(2, 2);
    wish(&mut d, 0, 0, 1, "a");
    wish(&mut d, 0, 1, 1, "a");
    wish(&mut d, 1, 0, 2, "a");
    history(&mut d, 0, "old", "0");
    history(&mut d, 1, "old", "1");
    let result = run(
        &Context::background().with_timeout(Duration::from_secs(10)),
        &d,
        &Highs { path: path.into() },
    )
    .unwrap();
    assert_eq!(result.status, "optimal");
    assert_eq!(result.proven_stages, vec![1, 2, 3]);
    assert_eq!(result.value.students_without_fulfilled_wish, 0);
    assert_eq!(result.value.total_score.0, "2");
    assert_eq!(result.value.weighted_fairness, "0")
}
#[test]
fn deeply_nested_attribute_conditions_remain_exact_through_optimization() {
    const MARKER: &str = "MITTAGSBAND_TEST_DEEP_OPTIMIZATION_CHILD";
    if std::env::var_os(MARKER).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "deeply_nested_attribute_conditions_remain_exact_through_optimization",
                "--nocapture",
            ])
            .env(MARKER, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    // Leave room for the surrounding dataset, student and attribute objects under
    // The 10,000-container JSON limit; this exceeds serde's former 128 limit.
    let depth = 9_990;
    let nested = |leaf: &str| format!("{}{}{}", "[".repeat(depth), leaf, "]".repeat(depth));
    let member = parse_json_value(&nested("true")).unwrap();
    let other = parse_json_value(&nested("false")).unwrap();
    let mut d = fixture(2, 1);
    d.students[0]
        .attributes
        .insert("access".into(), member.clone());
    d.students[1].attributes.insert("access".into(), other);
    d.restrictions.push(Restriction {
        offer_id: "d0a".into(),
        condition: Condition::Attribute {
            attribute: "access".into(),
            value: member,
        },
    });
    wish(&mut d, 0, 0, 1, "a");
    wish(&mut d, 1, 0, 1, "b");
    let original = serde_json::to_vec(&*d).unwrap();
    let roundtrip: Dataset = serde_json::from_slice(&original).unwrap();
    assert!(roundtrip == d.input);
    let result = run(&Context::background(), &d, &Enumerate::default()).unwrap();
    assert_eq!(result.status, "optimal");
    assert_eq!(result.value.total_score.0, "2");
    assert_eq!(result.value.students_without_fulfilled_wish, 0);
    assert_eq!(result.value.weighted_fairness, "0");
    assert!(
        result
            .allocations
            .iter()
            .any(|a| a.student_id == "s0" && a.offer_id == "d0a")
    );
    assert!(
        result
            .allocations
            .iter()
            .any(|a| a.student_id == "s1" && a.offer_id == "d0b")
    );
    assert_eq!(serde_json::to_vec(&*d).unwrap(), original);
}
