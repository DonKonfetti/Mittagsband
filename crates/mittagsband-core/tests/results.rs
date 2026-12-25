use mittagsband_core::{
    domain::*,
    model::{Student, Wish},
    results::*,
    store::Snapshot,
};
use serde_json::json;
/// Reports also describe partial results, so this is less than the store accepts.
fn data() -> Snapshot {
    let student = |id: &str, last: &str| json!({"id":id,"first_name":"Kind","last_name":last,"gender":"female"});
    let mut data: Snapshot = serde_json::from_value(json!({"input":{"schema_version":(mittagsband_core::model::SCHEMA_VERSION),"periods":[{"id":"p","start_year":2026,"name":"P","start":"2026-10-01","end":"2027-01-31","max_wishes":3,"scores":["1","1/2","0"]}],"students":[student("b","B"),student("a","A"),student("c","C")],"days":[{"id":"thu","period_id":"p","weekday":4},{"id":"tue","period_id":"p","weekday":2}],"courses":[{"id":"course","name":"Kurs","leader":"Leitung"}],"offers":[{"id":"thu-offer","day_id":"thu","course_id":"course","variant":"Spät"},{"id":"tue-offer","day_id":"tue","course_id":"course"},{"id":"empty","day_id":"tue","course_id":"course"}],"wishes":[{"student_id":"a","day_id":"tue","offer_id":"tue-offer","priority":3},{"student_id":"b","day_id":"tue","offer_id":"tue-offer","priority":1}]},"allocations":[{"student_id":"a","day_id":"thu","offer_id":"thu-offer","score":"0"},{"student_id":"b","day_id":"tue","offer_id":"tue-offer","priority":1,"score":"1"},{"student_id":"a","day_id":"tue","offer_id":"tue-offer","priority":3,"score":"0"},{"student_id":"c","day_id":"tue","offer_id":"tue-offer","score":"0"}],"period_results":[{"period_id":"p","student_id":"b","score":"2/3"},{"period_id":"p","student_id":"a","score":"1/3"},{"period_id":"p","student_id":"c","score":"0"}]})).unwrap();
    data.allocation_runs.push(run("valid"));
    data
}
fn run(state: &str) -> AllocationRun {
    AllocationRun {
        objective_policy: OBJECTIVE_POLICY.into(),
        period_id: "p".into(),
        result_state: state.into(),
        max_wishes: 3,
        scores: vec![
            Score::new("1").unwrap(),
            Score::new("1/2").unwrap(),
            Score::new("0").unwrap(),
        ],
        status: "feasible".into(),
        timed_out: true,
        proven_stages: vec![1],
        stage_statuses: vec!["Optimal".into(), "Time limit".into()],
        value: AllocationValue {
            total_score: Score::new("1").unwrap(),
            weighted_fairness: "-1/3".into(),
            ..Default::default()
        },
        ..Default::default()
    }
}
#[test]
fn exact_statistics_deterministic_lists_and_zero_score_fulfillment() {
    let d = data();
    let before = serde_json::to_value(&d).unwrap();
    let r = build(&d, "p").unwrap();
    let s = &r.statistics;
    assert_eq!(s.average_score.as_ref().unwrap().0, "1/3");
    assert_eq!(s.lowest_score.as_ref().unwrap().0, "0");
    assert_eq!(s.students_without_fulfilled_wish, 1);
    assert_eq!(s.students, 3);
    assert_eq!(
        s.score_histogram
            .iter()
            .map(|x| x.score.0.as_str())
            .collect::<Vec<_>>(),
        vec!["0", "1/3", "2/3"]
    );
    let a = &r.student_lists[0];
    assert_eq!(a.student_id, "a");
    assert_eq!(a.allocations[0].allocation.day_id, "tue");
    assert_eq!((a.first_name.as_str(), a.last_name.as_str()), ("Kind", "A"));
    assert_eq!(a.name, "Kind A");
    assert_eq!(a.fulfilled_wishes, 1);
    assert_eq!(a.period_score.as_ref().unwrap().0, "1/3");
    assert_eq!(r.course_lists.len(), 3);
    assert_eq!(r.course_lists[0].offer_id, "empty");
    assert!(r.course_lists[0].students.is_empty());
    assert_eq!(r.course_lists[1].students[0].student_id, "a");
    assert_eq!(r.course_lists[2].leader, "Leitung");
    assert_eq!(r.value.total_score.0, "1");
    assert_eq!(serde_json::to_value(d).unwrap(), before)
}
#[test]
fn personal_lists_name_the_home_group_of_the_periods_school_year() {
    let mut d = data();
    let years = json!([
        {"start_year":2025,"student_id":"a","grade":3,"home_group":"Koalas","status":"active"},
        {"start_year":2026,"student_id":"a","grade":4,"home_group":"Eulen","status":"active"},
        {"start_year":2025,"student_id":"b","grade":3,"home_group":"Koalas","status":"active"},
        {"start_year":2026,"student_id":"b","grade":4,"status":"active"}
    ]);
    d.input.student_years = serde_json::from_value(years).unwrap();
    // "c" is no longer in the school year; its stale result remains listed.
    d.allocation_runs[0].result_state = "stale".into();
    let report = serde_json::to_value(build(&d, "p").unwrap()).unwrap();
    let lists = report["student_lists"].as_array().unwrap();
    let groups: Vec<_> = lists.iter().map(|s| s.get("home_group")).collect();
    assert_eq!(groups, [Some(&json!("Eulen")), None, None]);
}
#[test]
fn empty_cohort_and_stale_results() {
    let mut d = data();
    d.allocations.clear();
    d.period_results.clear();
    let proof = &mut d.allocation_runs[0];
    proof.status = "optimal".into();
    proof.proven_stages = vec![1, 2, 3];
    proof.value.total_score = Score::new("0").unwrap();
    let r = build(&d, "p").unwrap();
    assert!(r.statistics.average_score.is_none());
    assert!(r.statistics.lowest_score.is_none());
    assert_eq!(r.statistics.students_without_valid_wishes, Some(0));
    assert_eq!(
        r.statistics.students_with_valid_wishes_but_none_fulfilled,
        Some(0)
    );
    assert!(r.student_lists.is_empty());
    assert!(serde_json::to_value(&r).unwrap()["statistics"]["average_score"].is_null());
    let mut d = data();
    d.allocation_runs = vec![run("stale")];
    let r = build(&d, "p").unwrap();
    assert_eq!(r.result_state, "stale");
    assert!(r.statistics.students_without_valid_wishes.is_none());
    assert!(
        r.statistics
            .students_with_valid_wishes_but_none_fulfilled
            .is_none()
    )
}
#[test]
fn missing_and_invalid_results() {
    for kind in 0..5 {
        let mut d = data();
        let period = if kind == 0 { "missing" } else { "p" };
        match kind {
            1 => d.allocation_runs.clear(),
            2 => d.allocations[0].score = Score("bad".into()),
            3 => d.period_results[0].score = Score("bad".into()),
            4 => d.input.students.clear(),
            _ => (),
        }
        assert!(build(&d, period).is_err())
    }
}
#[test]
fn solver_evidence_proves_only_valid_results() {
    let mut d = data();
    let r = build(&d, "p").unwrap();
    assert_eq!((r.status.as_str(), r.timed_out), ("feasible", true));
    assert_eq!(r.proven_stages, [1]);
    assert_eq!(r.stage_statuses, ["Optimal", "Time limit"]);
    assert_eq!(r.value.weighted_fairness, "-1/3");

    let mut former = run("stale");
    former.status = "optimal".into();
    former.timed_out = false;
    former.proven_stages = vec![1, 2, 3];
    former.stage_statuses = vec!["Optimal".into(); 3];
    former.history = vec![AllocationHistory {
        student_id: "a".into(),
        mean: None,
        weight: "0".into(),
    }];
    d.allocation_runs = vec![former.clone()];
    d.input.periods[0].scores = vec![Score::new("1").unwrap(), Score::new("1/4").unwrap()];
    d.input.periods[0].max_wishes = 2;
    let r = build(&d, "p").unwrap();
    assert_eq!(r.result_state, "stale");
    assert_eq!(r.status, "unknown");
    assert!(r.proven_stages.is_empty());
    assert!(r.stage_statuses.is_empty());
    assert!(r.history.is_empty());
    assert!(r.value.weighted_fairness.is_empty());
    assert_eq!(r.value.total_score.0, "1");
    // The original calculation stays documented.
    assert_eq!(r.allocation_run, former);
    assert_eq!(r.allocation_run.scores[1].0, "1/2")
}
fn wish_data() -> Snapshot {
    let mut d = data();
    d.input.students.clear();
    d.allocations.clear();
    d.period_results.clear();
    d.input.wishes.clear();
    for id in ["a", "b", "c", "d", "e"] {
        d.input.students.push(Student {
            id: id.into(),
            first_name: "Kind".into(),
            last_name: id.into(),
            gender: "male".into(),
            attributes: Default::default(),
        });
        let mut a = Allocation {
            student_id: id.into(),
            day_id: "tue".into(),
            offer_id: "tue-offer".into(),
            score: Score::new("0").unwrap(),
            ..Default::default()
        };
        if id == "c" {
            a.priority = Some(1);
            a.score = Score::new("1").unwrap()
        }
        if id == "d" {
            a.priority = Some(2)
        }
        d.allocations.push(a);
        d.period_results.push(PeriodResult {
            student_id: id.into(),
            period_id: "p".into(),
            score: Score::new(if id == "c" { "1/2" } else { "0" }).unwrap(),
        });
        if id != "a" {
            d.input.wishes.push(Wish {
                student_id: id.into(),
                day_id: if id == "e" { "thu" } else { "tue" }.into(),
                offer_id: "tue-offer".into(),
                priority: 1,
            })
        }
    }
    d.input.wishes.push(Wish {
        student_id: "a".into(),
        day_id: "old-day".into(),
        offer_id: "old-a".into(),
        priority: 1,
    });
    d
}
#[test]
fn wish_split_is_period_specific_and_unavailable_when_stale() {
    let mut d = wish_data();
    let r = build(&d, "p").unwrap();
    assert_eq!(r.statistics.students_without_valid_wishes, Some(1));
    assert_eq!(
        r.statistics.students_with_valid_wishes_but_none_fulfilled,
        Some(2)
    );
    assert_eq!(r.statistics.students_without_fulfilled_wish, 3);
    assert_eq!(r.statistics.students, 5);
    assert_eq!(r.value.total_score.0, "1");
    assert_eq!(r.statistics.average_score.unwrap().0, "1/10");
    assert_eq!(r.student_lists[3].fulfilled_wishes, 1);
    assert_eq!(r.student_lists[3].period_score.as_ref().unwrap().0, "0");
    d.input.wishes.clear();
    d.allocation_runs = vec![run("stale")];
    let r = build(&d, "p").unwrap();
    assert_eq!(r.statistics.students_without_fulfilled_wish, 3);
    let json = serde_json::to_value(r).unwrap();
    assert!(json["statistics"]["students_without_valid_wishes"].is_null());
    assert!(json["statistics"]["students_with_valid_wishes_but_none_fulfilled"].is_null())
}
