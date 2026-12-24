//! Check saved results and run evidence against the planning data.
use super::Snapshot;
use crate::{
    context::Context,
    domain::*,
    model::{Condition, Dataset, Wish},
    validation::Eligibility,
};
use anyhow::{Context as _, Result, bail};
use num_rational::BigRational;
use num_traits::{One, Zero};
use std::collections::{HashMap, HashSet};

pub(super) fn validate(ctx: &Context, snapshot: &Snapshot) -> Result<()> {
    ctx.check()?;
    validate_runs(ctx, snapshot)?;
    validate_values(ctx, snapshot)?;
    for run in &snapshot.allocation_runs {
        ctx.check()?;
        validate_run(snapshot, run)?;
    }
    ctx.check()
}

/// Every result belongs to a run.
fn validate_runs(ctx: &Context, snapshot: &Snapshot) -> Result<()> {
    let input = &snapshot.input;
    let students: HashSet<_> = input.students.iter().map(|s| s.id.as_str()).collect();
    let days: HashMap<_, _> = day_periods(input);
    let mut runs = HashMap::new();
    for run in &snapshot.allocation_runs {
        if runs.insert(run.period_id.as_str(), run).is_some() {
            bail!("ungültige Laufmetadaten für {}", run.period_id);
        }
        // A surviving run describes the original calculation even when rows were removed.
        for history in &run.history {
            ctx.check()?;
            if !students.contains(history.student_id.as_str()) {
                bail!(
                    "Laufhistorie verweist auf unbekannten Schüler {}",
                    history.student_id
                );
            }
        }
    }
    for allocation in &snapshot.allocations {
        ctx.check()?;
        let period = days
            .get(allocation.day_id.as_str())
            .context("Zuteilung ohne Veranstaltungstag")?;
        runs.get(period).context("Zuteilung ohne Laufnachweis")?;
    }
    for result in &snapshot.period_results {
        ctx.check()?;
        runs.get(result.period_id.as_str())
            .context("Periodenmittel ohne Laufnachweis")?;
    }
    Ok(())
}

fn day_periods(input: &Dataset) -> HashMap<&str, &str> {
    (input.days.iter())
        .map(|d| (d.id.as_str(), d.period_id.as_str()))
        .collect()
}

fn unit_score(s: &Score) -> Result<BigRational> {
    let r = s.try_rat()?;
    if r < BigRational::zero() || r > BigRational::one() {
        bail!("Score muss zwischen 0 und 1 liegen");
    }
    Ok(r)
}

/// Valid results are complete and follow exactly from the current input.
fn validate_values(ctx: &Context, snapshot: &Snapshot) -> Result<()> {
    let input = &snapshot.input;
    let days = day_periods(input);
    let offers: HashMap<_, _> = input.offers.iter().map(|o| (&o.id, o)).collect();
    let participants: HashSet<_> = input
        .participations
        .iter()
        .map(|p| (p.period_id.as_str(), p.student_id.as_str()))
        .collect();
    let scores: HashMap<_, _> = (input.periods.iter())
        .map(|p| (p.id.as_str(), &p.scores))
        .collect();
    let wishes: HashMap<_, &Wish> = input
        .wishes
        .iter()
        .map(|w| ((&w.student_id, &w.day_id, &w.offer_id), w))
        .collect();
    let eligibility = Eligibility::new(input);
    let valid: HashSet<_> = (snapshot.allocation_runs.iter())
        .filter(|run| run.result_state == "valid")
        .map(|run| run.period_id.as_str())
        .collect();
    let mut allocations = HashMap::new();
    let mut usage = HashMap::<_, i64>::new();
    for a in &snapshot.allocations {
        ctx.check()?;
        let period = *days
            .get(a.day_id.as_str())
            .context("Zuteilung ohne Veranstaltungstag")?;
        let offer = offers
            .get(&a.offer_id)
            .context("Zuteilung: unbekanntes Angebot")?;
        let score = unit_score(&a.score)?;
        if offer.day_id != a.day_id
            || !participants.contains(&(period, &a.student_id))
            || a.priority.is_some_and(|p| p < 1)
        {
            bail!(
                "Zuteilung für {}/{}: ungültige Referenz oder ungültiger Score",
                a.student_id,
                a.day_id
            );
        }
        if allocations
            .insert((a.student_id.as_str(), a.day_id.as_str()), a)
            .is_some()
        {
            bail!("doppelte Zuteilung {}/{}", a.student_id, a.day_id);
        }
        if !valid.contains(period) {
            continue;
        }
        if !eligibility.eligible(&a.student_id, offer) {
            bail!("unzulässige aktive Zuteilung {}/{}", a.student_id, a.day_id);
        }
        let priority = wishes
            .get(&(&a.student_id, &a.day_id, &a.offer_id))
            .map(|w| w.priority);
        let expected = match priority {
            Some(priority) => scores
                .get(period)
                .and_then(|scores| scores.get((priority - 1) as usize))
                .context("Wunschpriorität außerhalb der Score-Konfiguration")?
                .try_rat()?,
            None => BigRational::zero(),
        };
        if priority != a.priority || score != expected {
            bail!(
                "Zuteilung {}/{}: Wunschpriorität oder Score widerspricht den Eingaben",
                a.student_id,
                a.day_id
            );
        }
        *usage.entry(&a.offer_id).or_default() += 1;
    }
    let mut results = HashMap::new();
    for r in &snapshot.period_results {
        ctx.check()?;
        let key = (r.period_id.as_str(), r.student_id.as_str());
        let score = unit_score(&r.score)?;
        if !participants.contains(&key) {
            bail!(
                "Periodenergebnis für {}/{} ungültig",
                r.student_id,
                r.period_id
            );
        }
        if results.insert(key, score).is_some() {
            bail!(
                "doppeltes Periodenergebnis {}/{}",
                r.period_id,
                r.student_id
            );
        }
    }
    for r in &input.restrictions {
        if let Condition::MaxParticipants { value } = r.condition
            && usage.get(&r.offer_id).copied().unwrap_or(0) > value
        {
            bail!("Teilnehmergrenze für Angebot {} überschritten", r.offer_id);
        }
    }
    for period in valid {
        let selected: Vec<_> = input
            .days
            .iter()
            .filter(|d| d.period_id == period)
            .collect();
        if selected.is_empty() {
            bail!("gültige Ergebnisse benötigen Veranstaltungstage");
        }
        for (_, student) in participants.iter().filter(|(p, _)| *p == period) {
            ctx.check()?;
            let mut sum = BigRational::zero();
            for day in &selected {
                let a = allocations
                    .get(&(*student, day.id.as_str()))
                    .context("Gültige Verteilung ist unvollständig")?;
                sum += a.score.try_rat()?;
            }
            let mean = sum / BigRational::from_integer(selected.len().into());
            if results.get(&(period, *student)) != Some(&mean) {
                bail!(
                    "Periodenergebnis {period}/{student} fehlt oder hat einen falschen Mittelwert"
                );
            }
        }
    }
    Ok(())
}

fn validate_run(snapshot: &Snapshot, run: &AllocationRun) -> Result<()> {
    let input = &snapshot.input;
    let period = input
        .periods
        .iter()
        .find(|p| p.id == run.period_id)
        .context("Lauf ohne Periode")?;
    if run.objective_policy != OBJECTIVE_POLICY
        || !matches!(run.result_state.as_str(), "valid" | "stale")
        || run.max_wishes < 1
        || run.scores.len() as i64 != run.max_wishes
    {
        bail!("ungültige Laufmetadaten für {}", run.period_id);
    }
    let mut last = BigRational::one();
    for (i, s) in run.scores.iter().enumerate() {
        let r = unit_score(s)?;
        if r > last || (i == 0 && r != last) {
            bail!(
                "ungültige gespeicherte Score-Konfiguration für {}",
                run.period_id
            );
        }
        last = r;
    }
    validate_proofs(run)?;
    let total = run.value.total_score.try_rat()?;
    let fairness = parse_number(&run.value.weighted_fairness)?;
    if total < BigRational::zero() || run.value.students_without_fulfilled_wish < 0 {
        bail!("ungültige gespeicherte Zielwerte für {}", run.period_id);
    }
    let mut weights = HashMap::new();
    for h in &run.history {
        let weight = parse_number(&h.weight)?;
        if let Some(mean) = &h.mean {
            unit_score(mean)?;
        }
        let neutral = h.mean.is_some() || weight.is_zero();
        if !neutral || weights.insert(h.student_id.as_str(), weight).is_some() {
            bail!("ungültige Laufhistorie für {}", run.period_id);
        }
    }
    if run.result_state == "stale" {
        return Ok(());
    }
    if run.max_wishes != period.max_wishes || run.scores != period.scores {
        bail!(
            "Laufkonfiguration für {} widerspricht der Periode",
            run.period_id
        );
    }
    let students: HashSet<_> = input
        .participations
        .iter()
        .filter(|p| p.period_id == run.period_id)
        .map(|p| p.student_id.as_str())
        .collect();
    if weights.len() != students.len() || students.iter().any(|id| !weights.contains_key(id)) {
        bail!("unvollständige Laufhistorie für {}", run.period_id);
    }
    let days = day_periods(input);
    let mut sum = BigRational::zero();
    let mut covered = HashSet::new();
    for a in &snapshot.allocations {
        if days.get(a.day_id.as_str()) != Some(&run.period_id.as_str()) {
            continue;
        }
        sum += a.score.try_rat()?;
        if a.priority.is_some() {
            covered.insert(a.student_id.as_str());
        }
    }
    let weighted: BigRational = covered.iter().filter_map(|id| weights.get(id)).sum();
    let unfulfilled = (students.len() - covered.len()) as i64;
    if sum != total
        || weighted != fairness
        || unfulfilled != run.value.students_without_fulfilled_wish
    {
        bail!(
            "gespeicherte Zielwerte für {} widersprechen der Verteilung",
            run.period_id
        );
    }
    Ok(())
}

fn validate_proofs(run: &AllocationRun) -> Result<()> {
    let proofs = &run.proven_stages;
    let stages = &run.stage_statuses;
    if !matches!(run.status.as_str(), "optimal" | "feasible")
        || proofs.len() > 3
        || stages.len() < proofs.len()
        || stages.len() > 3
        || (run.status == "optimal") != (proofs.len() == 3)
        || (run.status == "optimal" && run.timed_out)
    {
        bail!("ungültiger Solverstatus für {}", run.period_id);
    }
    let proven = |status: &str| matches!(status, "Optimal" | "constant objective");
    for ((stage, proof), status) in (1..).zip(proofs).zip(stages) {
        if *proof != stage || !proven(status) {
            bail!("ungültiger Optimalitätsnachweis für {}", run.period_id);
        }
    }
    let limited = |status: &str| {
        matches!(
            status,
            "Time limit reached" | "Time limit" | "external deadline"
        )
    };
    if stages.iter().any(|s| !proven(s) && !limited(s)) {
        bail!("ungültiger Zielstatus für {}", run.period_id);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json_value as json;
    fn run() -> AllocationRun {
        AllocationRun {
            period_id: "p".into(),
            objective_policy: OBJECTIVE_POLICY.into(),
            result_state: "valid".into(),
            max_wishes: 2,
            scores: vec![Score::new("1").unwrap(), Score::new("1/2").unwrap()],
            status: "optimal".into(),
            proven_stages: vec![1, 2, 3],
            stage_statuses: vec!["Optimal".into(); 3],
            value: AllocationValue {
                students_without_fulfilled_wish: 0,
                total_score: Score::new("3/2").unwrap(),
                weighted_fairness: "0".into(),
            },
            history: vec![AllocationHistory {
                student_id: "s".into(),
                mean: None,
                weight: "0".into(),
            }],
            ..AllocationRun::default()
        }
    }
    fn fixture() -> Snapshot {
        let mut snapshot: Snapshot = from_json_value(&json!({"input":{
        "schema_version":(crate::model::SCHEMA_VERSION),"school_years":[{"start_year":2025}],"periods":[{"id":"p","start_year":2025,"name":"P","start":"2026-01-01","end":"2026-06-30","max_wishes":2,"scores":["1","1/2"]}],"students":[{"id":"s","first_name":"S","last_name":"S","gender":"male"}],"student_years":[{"start_year":2025,"student_id":"s","grade":5,"status":"active"}],"participations":[{"period_id":"p","student_id":"s"}],"courses":[{"id":"c","name":"C"}],"days":[{"id":"tue","period_id":"p","weekday":2},{"id":"thu","period_id":"p","weekday":4}],"offers":[{"id":"open","day_id":"tue","course_id":"c"},{"id":"other","day_id":"thu","course_id":"c"}],"restrictions":[{"offer_id":"open","condition":{"max_participants":{"value":1}}}],"wishes":[{"student_id":"s","day_id":"tue","offer_id":"open","priority":1},{"student_id":"s","day_id":"thu","offer_id":"other","priority":2}]},"allocations":[{"student_id":"s","day_id":"tue","offer_id":"open","priority":1,"score":"1"},{"student_id":"s","day_id":"thu","offer_id":"other","priority":2,"score":"1/2"}],"period_results":[{"student_id":"s","period_id":"p","score":"3/4"}]
        })).unwrap();
        snapshot.allocation_runs.push(run());
        crate::model::validate(&Context::background(), &snapshot.input).unwrap();
        snapshot
    }
    fn stale(d: &mut Snapshot) {
        for r in &mut d.allocation_runs {
            r.result_state = "stale".into();
        }
    }
    #[test]
    fn results_reject_invalid_references_scores_and_incomplete_snapshots() {
        for case in 0..21 {
            let mut d = fixture();
            let expected = match case {
                0 => true,
                1 => {
                    d.allocations[0].offer_id = "missing".into();
                    false
                }
                2 => {
                    d.allocations[0].offer_id = "other".into();
                    false
                }
                3 => {
                    d.input.participations.clear();
                    false
                }
                4 => {
                    d.allocations[0].priority = Some(2);
                    false
                }
                5 => {
                    d.allocations[0].priority = None;
                    false
                }
                6 => {
                    d.allocations[0].score = Score::new("1/2").unwrap();
                    false
                }
                7 => {
                    d.input.restrictions[0].condition = Condition::MaxParticipants { value: 0 };
                    false
                }
                8 => {
                    d.allocations.pop();
                    false
                }
                9 => {
                    d.period_results.clear();
                    false
                }
                10 => {
                    d.period_results[0].score = Score::new("1/2").unwrap();
                    false
                }
                11 => {
                    d.period_results[0].score = Score::new("2").unwrap();
                    false
                }
                12 => {
                    stale(&mut d);
                    d.input.restrictions[0].condition = Condition::MaxParticipants { value: 0 };
                    true
                }
                13 => {
                    stale(&mut d);
                    d.allocations[0].offer_id = "other".into();
                    false
                }
                14 => {
                    stale(&mut d);
                    d.allocations[0].score = Score::new("-1").unwrap();
                    false
                }
                15 => {
                    stale(&mut d);
                    d.allocations[0].score = Score::new("2").unwrap();
                    false
                }
                16 => {
                    stale(&mut d);
                    d.allocations[0].priority = Some(0);
                    false
                }
                17 => {
                    stale(&mut d);
                    d.input.periods[0].max_wishes = 1;
                    d.input.periods[0].scores.truncate(1);
                    d.input.wishes.truncate(1);
                    true
                }
                18 => {
                    d.input.wishes.truncate(1);
                    d.allocations[1].priority = None;
                    d.allocations[1].score = Score::new("0").unwrap();
                    d.period_results[0].score = Score::new("1/2").unwrap();
                    true
                }
                19 => {
                    d.input.periods[0].scores[1] = Score::new("0").unwrap();
                    d.allocations[1].score = Score::new("0").unwrap();
                    d.period_results[0].score = Score::new("1/2").unwrap();
                    true
                }
                _ => {
                    d.allocations.push(d.allocations[0].clone());
                    false
                }
            };
            let ctx = Context::background();
            let result = validate_runs(&ctx, &d).and_then(|()| validate_values(&ctx, &d));
            assert_eq!(result.is_ok(), expected, "case {case}: {result:?}");
        }
    }
    #[test]
    fn run_evidence_checks_proofs_history_configuration_and_values() {
        for case in 0..17 {
            let mut d = fixture();
            let r = &mut d.allocation_runs[0];
            let expected = match case {
                0 => true,
                1 => {
                    r.objective_policy = "other".into();
                    false
                }
                2 => {
                    r.period_id = "missing".into();
                    false
                }
                3 => {
                    r.scores[0] = Score::new("1/2").unwrap();
                    false
                }
                4 => {
                    r.scores[1] = Score::new("2").unwrap();
                    false
                }
                5 => {
                    r.proven_stages = vec![1, 3];
                    false
                }
                6 => {
                    r.timed_out = true;
                    false
                }
                7 => {
                    r.stage_statuses = vec!["invented".into(); 3];
                    false
                }
                8 => {
                    r.history = vec![];
                    false
                }
                9 => {
                    r.history[0].weight = "1".into();
                    false
                }
                10 => {
                    r.history[0].mean = Some(Score::new("2").unwrap());
                    false
                }
                11 => {
                    r.value.total_score = Score::new("0").unwrap();
                    false
                }
                12 => {
                    r.value.students_without_fulfilled_wish = 1;
                    false
                }
                13 => {
                    r.value.weighted_fairness = "1".into();
                    false
                }
                14 => {
                    r.result_state = "stale".into();
                    r.max_wishes = 1;
                    r.scores.truncate(1);
                    r.history = vec![];
                    r.value.students_without_fulfilled_wish = 99;
                    stale(&mut d);
                    true
                }
                15 => {
                    let duplicate = r.history[0].clone();
                    r.history.push(duplicate);
                    false
                }
                _ => {
                    d.allocation_runs.push(run());
                    false
                }
            };
            let result = validate(&Context::background(), &d);
            assert_eq!(result.is_ok(), expected, "case {case}: {result:?}");
        }
    }
}
