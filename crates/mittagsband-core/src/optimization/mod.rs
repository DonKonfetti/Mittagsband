//! Three exact, lexicographically ordered allocation objectives.
use crate::{
    context::Context,
    domain::*,
    feasibility,
    model::{Dataset, Wish},
    validation,
};
use anyhow::{Context as _, Result as AnyResult, bail};
use num_bigint::BigInt;
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{One, Signed, ToPrimitive, Zero};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
mod embedded;
mod highs;
pub use embedded::{EmbeddedHighs, embedded_version};
pub use highs::*;
#[derive(Clone, Debug, Default)]
pub struct Term {
    pub variable: usize,
    pub coefficient: i64,
}
#[derive(Clone, Debug, Default)]
pub struct Row {
    pub terms: Vec<Term>,
    pub operator: String,
    pub bound: i64,
}
#[derive(Clone, Debug, Default)]
pub struct Model {
    pub variables: usize,
    pub rows: Vec<Row>,
    pub goals: [Vec<i64>; 3],
}
#[derive(Clone, Debug)]
pub struct Request {
    pub model: Model,
    pub goal: usize,
    pub frozen: Vec<Row>,
    pub start: Vec<bool>,
    pub seconds: f64,
}
#[derive(Clone, Debug, Default)]
pub struct Solution {
    pub status: String,
    pub feasible: bool,
    pub values: Vec<bool>,
}
pub trait Backend {
    fn solve(&self, ctx: &Context, request: &Request) -> AnyResult<Solution>;
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Result {
    pub period_id: String,
    pub status: String,
    pub timed_out: bool,
    pub proven_stages: Vec<i64>,
    pub stage_statuses: Vec<String>,
    pub value: AllocationValue,
    pub history: Vec<AllocationHistory>,
    pub allocations: Vec<Allocation>,
    pub period_results: Vec<PeriodResult>,
}
#[derive(Clone)]
struct Assignment {
    index: usize,
    student: usize,
    day: usize,
    offer: usize,
    priority: i64,
    score: Score,
}
#[derive(Default)]
struct Encoded {
    model: Model,
    assignments: Vec<Assignment>,
    covered: Vec<usize>,
    split: Option<Split>,
}
/// The second goal in two parts, if its coefficients exceed the limits of the solver. Costs are
/// written as `base * high - low` with `0 <= low < base`. The carry is the number of whole bases
/// in the sum of the low parts, held by binary variables after all others. Minimizing the high
/// parts minus the carry and then the rest is exactly the original goal.
struct Split {
    base: i64,
    /// First carry variable; the values of the following ones double.
    carry: usize,
    /// Second part: `base * carry - low`, never positive.
    rest: Vec<i64>,
}
impl Encoded {
    /// Models to solve one after another for a goal.
    fn passes(&self, stage: usize) -> Vec<Model> {
        let mut passes = vec![self.model.clone()];
        if let (1, Some(split)) = (stage, &self.split) {
            let mut model = self.model.clone();
            model.goals[1] = split.rest.clone();
            passes.push(model);
        }
        passes
    }
    /// The solver may leave the carry too small while it does not matter for the goal.
    fn set_carry(&self, values: &mut [bool]) {
        let Some(split) = &self.split else {
            return;
        };
        values[split.carry..].fill(false);
        let carry = -cost(&objective_terms(&split.rest), values) / split.base;
        for (bit, value) in values[split.carry..].iter_mut().enumerate() {
            *value = carry >> bit & 1 == 1;
        }
    }
    fn split_goal(&mut self, costs: &[BigInt]) -> AnyResult<()> {
        let bits = costs.iter().map(BigInt::bits).max().unwrap_or_default();
        let base = BigInt::one() << bits.div_ceil(2);
        let high: Vec<_> = costs.iter().map(|c| c.div_ceil(&base)).collect();
        let low = high.iter().zip(costs).map(|(high, c)| high * &base - c);
        let mut rest: Vec<_> = low.map(|low| -low).collect();
        let largest_carry = -rest.iter().sum::<BigInt>() / &base;
        let mut high = high;
        for bit in 0..largest_carry.bits() {
            high.push(-(BigInt::one() << bit));
            rest.push(&base << bit);
        }
        self.model.goals[1] = solver_integers(&high)?;
        let rest = solver_integers(&rest)?;
        self.model.rows.push(Row {
            terms: objective_terms(&rest),
            operator: "<=".into(),
            bound: 0,
        });
        self.split = Some(Split {
            base: base.to_i64().context("Solver-Zahlengrenze")?,
            carry: self.model.variables,
            rest,
        });
        self.model.variables = self.model.goals[1].len();
        for goal in &mut self.model.goals {
            goal.resize(self.model.variables, 0);
        }
        Ok(())
    }
}
fn rat(n: i64) -> BigRational {
    BigRational::from_integer(n.into())
}
fn score(r: BigRational) -> AnyResult<Score> {
    Score::new(&r.to_string())
}
pub fn objective_terms(coefficients: &[i64]) -> Vec<Term> {
    coefficients
        .iter()
        .enumerate()
        .filter(|(_, c)| **c != 0)
        .map(|(variable, &coefficient)| Term {
            variable,
            coefficient,
        })
        .collect()
}
pub fn cost(terms: &[Term], values: &[bool]) -> i64 {
    terms
        .iter()
        .filter(|t| values[t.variable])
        .map(|t| t.coefficient)
        .sum()
}
pub fn verify_rows(m: &Model, frozen: &[Row], values: &[bool]) -> AnyResult<()> {
    if values.len() != m.variables {
        bail!("Solver liefert falsche Anzahl von Spalten")
    }
    for row in m.rows.iter().chain(frozen) {
        if row.terms.iter().any(|t| t.variable >= values.len()) {
            bail!("ungültiger Solverterm")
        }
        let n = cost(&row.terms, values);
        if (row.operator == "=" && n != row.bound) || (row.operator == "<=" && n > row.bound) {
            bail!(
                "Solverkandidat verletzt eine harte Einschränkung oder ein festgehaltenes Optimierungsziel"
            )
        }
    }
    Ok(())
}
pub fn exact_integers(ctx: &Context, values: &[BigRational]) -> AnyResult<Vec<i64>> {
    solver_integers(&reduced_integers(ctx, values)?)
}
/// Smallest integers in the same proportions.
fn reduced_integers(ctx: &Context, values: &[BigRational]) -> AnyResult<Vec<BigInt>> {
    let mut lcm = BigInt::one();
    for v in values {
        ctx.check()?;
        lcm = lcm.lcm(v.denom());
        if lcm.bits() > 8192 {
            bail!(
                "exakte Score-Konfiguration überschreitet die Solver-Zahlengrenzen; keine Rundung vorgenommen"
            )
        }
    }
    let numbers: Vec<_> = values
        .iter()
        .map(|v| v.numer() * (&lcm / v.denom()))
        .collect();
    let mut gcd = BigInt::zero();
    for n in &numbers {
        ctx.check()?;
        gcd = gcd.gcd(&n.abs())
    }
    if gcd.is_zero() {
        gcd = BigInt::one()
    }
    ctx.check()?;
    Ok(numbers.into_iter().map(|n| n / &gcd).collect())
}
fn within_solver_limits(numbers: &[BigInt]) -> bool {
    let limit = BigInt::from(1_000_000_000_000_000i64);
    numbers.iter().all(|n| n.abs() < limit)
        && numbers.iter().map(Signed::abs).sum::<BigInt>() <= BigInt::from((1u64 << 53) - 1)
}
fn solver_integers(numbers: &[BigInt]) -> AnyResult<Vec<i64>> {
    if !within_solver_limits(numbers) {
        bail!("exakte Koeffizienten überschreiten die HiGHS-Grenzen; keine Rundung vorgenommen")
    }
    Ok(numbers.iter().filter_map(ToPrimitive::to_i64).collect())
}
fn encode(
    ctx: &Context,
    wishes: &[Wish],
    p: &feasibility::Problem,
    weights: &[BigRational],
) -> AnyResult<Encoded> {
    let mut m = Encoded::default();
    let priorities: HashMap<_, _> = wishes
        .iter()
        .map(|w| {
            (
                (w.student_id.clone(), w.day_id.clone(), w.offer_id.clone()),
                w.priority,
            )
        })
        .collect();
    let mut coefficients: [Vec<BigRational>; 3] = Default::default();
    let mut wishes = vec![Vec::new(); p.student_ids.len()];
    for (di, day) in p.days.iter().enumerate() {
        let mut by_offer = vec![Vec::new(); day.offers.len()];
        for (si, id) in p.student_ids.iter().enumerate() {
            ctx.check()?;
            let mut terms = Vec::new();
            for &oi in &day.choices[si] {
                let priority = *priorities
                    .get(&(id.clone(), day.id.clone(), day.offers[oi].id.clone()))
                    .unwrap_or(&0);
                let s = if priority > 0 {
                    p.period.scores[priority as usize - 1].clone()
                } else {
                    Score("0".into())
                };
                let i = m.model.variables;
                m.model.variables += 1;
                coefficients[0].push(rat(0));
                coefficients[1].push(rat(0));
                coefficients[2].push(rat(1) - s.rat());
                m.assignments.push(Assignment {
                    index: i,
                    student: si,
                    day: di,
                    offer: oi,
                    priority,
                    score: s,
                });
                let t = Term {
                    variable: i,
                    coefficient: 1,
                };
                terms.push(t.clone());
                by_offer[oi].push(t);
                if priority > 0 {
                    wishes[si].push(i)
                }
            }
            m.model.rows.push(Row {
                terms,
                operator: "=".into(),
                bound: 1,
            })
        }
        for (oi, terms) in by_offer.into_iter().enumerate() {
            if terms.len() > day.offers[oi].capacity {
                m.model.rows.push(Row {
                    terms,
                    operator: "<=".into(),
                    bound: day.offers[oi].capacity as i64,
                })
            }
        }
    }
    for (si, vars) in wishes.iter().enumerate() {
        let y = m.model.variables;
        m.model.variables += 1;
        m.covered.push(y);
        coefficients[0].push(rat(-1));
        coefficients[1].push(-weights[si].clone());
        coefficients[2].push(rat(0));
        let mut terms = vec![Term {
            variable: y,
            coefficient: 1,
        }];
        for &x in vars {
            terms.push(Term {
                variable: x,
                coefficient: -1,
            });
            m.model.rows.push(Row {
                terms: vec![
                    Term {
                        variable: x,
                        coefficient: 1,
                    },
                    Term {
                        variable: y,
                        coefficient: -1,
                    },
                ],
                operator: "<=".into(),
                bound: 0,
            })
        }
        m.model.rows.push(Row {
            terms,
            operator: "<=".into(),
            bound: 0,
        })
    }
    let mut oversized = None;
    for (stage, c) in coefficients.iter().enumerate() {
        let context = || format!("Optimierungsziel {}", stage + 1);
        let numbers = reduced_integers(ctx, c).with_context(context)?;
        if stage == 1 && !within_solver_limits(&numbers) {
            oversized = Some(numbers);
        } else {
            m.model.goals[stage] = solver_integers(&numbers).with_context(context)?;
        }
    }
    // Adds variables, so all other goals must be complete.
    if let Some(numbers) = oversized {
        m.split_goal(&numbers).context("Optimierungsziel 2")?;
    }
    Ok(m)
}
/// History of each participant and the resulting weights. A former period counts with the mean
/// over the days the student had a wish for, and not at all if there were none.
fn history_weights(
    ctx: &Context,
    d: &Dataset,
    results: &[PeriodResult],
    p: &feasibility::Problem,
) -> AnyResult<(Vec<AllocationHistory>, Vec<BigRational>)> {
    let ends: HashMap<_, _> = d.periods.iter().map(|p| (&p.id, &p.end)).collect();
    let period_of: HashMap<_, _> = (d.days.iter())
        .map(|day| (day.id.as_str(), day.period_id.as_str()))
        .collect();
    let mut day_counts: HashMap<&str, i64> = HashMap::new();
    for day in &d.days {
        *day_counts.entry(&day.period_id).or_default() += 1;
    }
    let wished_days: HashSet<_> = (d.wishes.iter())
        .map(|w| (w.student_id.as_str(), w.day_id.as_str()))
        .collect();
    let mut wished_counts: HashMap<(&str, &str), i64> = HashMap::new();
    for (student, day) in wished_days {
        if let Some(period) = period_of.get(day) {
            *wished_counts.entry((student, period)).or_default() += 1;
        }
    }
    let mut sums: HashMap<&str, BigRational> = HashMap::new();
    let mut counts: HashMap<&str, i64> = HashMap::new();
    for r in results {
        ctx.check()?;
        let end = ends
            .get(&r.period_id)
            .with_context(|| format!("Ergebnis ohne Periode {}", r.period_id))?;
        if **end >= p.period.start {
            continue;
        }
        let period = r.period_id.as_str();
        let Some(wished) = wished_counts.get(&(r.student_id.as_str(), period)) else {
            continue;
        };
        // The saved mean covers all days of the period; those without a wish contributed 0.
        let days = day_counts.get(period).copied().unwrap_or_default();
        let s = r.score.try_rat()? * rat(days) / rat(*wished);
        *sums.entry(&r.student_id).or_insert_with(|| rat(0)) += s;
        *counts.entry(&r.student_id).or_default() += 1
    }
    let means: Vec<_> = p
        .student_ids
        .iter()
        .map(|id| {
            counts
                .get(id.as_str())
                .map(|n| &sums[id.as_str()] / rat(*n))
        })
        .collect();
    let known = means.iter().flatten().count();
    let mean = if known > 0 {
        means.iter().flatten().cloned().sum::<BigRational>() / rat(known as i64)
    } else {
        rat(0)
    };
    let mut history = Vec::new();
    let mut weights = Vec::new();
    for (id, m) in p.student_ids.iter().zip(means) {
        let w = m.as_ref().map(|v| &mean - v).unwrap_or_else(|| rat(0));
        history.push(AllocationHistory {
            student_id: id.clone(),
            mean: (m.map(score).transpose())
                .with_context(|| format!("Historie von Schüler {id}"))?,
            weight: w.to_string(),
        });
        weights.push(w)
    }
    ctx.check()?;
    Ok((history, weights))
}
fn evaluate(
    p: &feasibility::Problem,
    m: &Encoded,
    values: &[bool],
    weights: &[BigRational],
) -> AnyResult<(AllocationValue, Vec<Allocation>, Vec<PeriodResult>)> {
    if values.len() != m.model.variables {
        bail!("Solver liefert falsche Anzahl von Variablen")
    }
    let mut allocations = Vec::new();
    let mut sums = vec![rat(0); p.student_ids.len()];
    let mut covered = vec![false; p.student_ids.len()];
    let mut assigned = HashSet::new();
    let mut uses: HashMap<&str, usize> = HashMap::new();
    for v in &m.assignments {
        if !values[v.index] {
            continue;
        }
        let day = &p.days[v.day];
        let id = &p.student_ids[v.student];
        let o = &day.offers[v.offer];
        if !assigned.insert((id, &day.id)) {
            bail!("mehrere Zuteilungen für {}/{}", id, day.id)
        }
        let n = uses.entry(&o.id).or_default();
        *n += 1;
        if *n > o.capacity {
            bail!("Teilnehmergrenze für {} verletzt", o.id)
        }
        sums[v.student] += v.score.rat();
        let priority = if v.priority > 0 {
            covered[v.student] = true;
            Some(v.priority as _)
        } else {
            None
        };
        allocations.push(Allocation {
            student_id: id.clone(),
            day_id: day.id.clone(),
            offer_id: o.id.clone(),
            priority,
            score: v.score.clone(),
        })
    }
    if assigned.len() != p.student_ids.len() * p.days.len() {
        bail!("Solverzuteilung ist unvollständig")
    }
    let mut missing = 0;
    let mut total = rat(0);
    let mut fairness = rat(0);
    let mut results = Vec::new();
    for (i, id) in p.student_ids.iter().enumerate() {
        if values[m.covered[i]] != covered[i] {
            bail!("Wunscherfüllungsindikator für {} ist falsch", id)
        }
        if !covered[i] {
            missing += 1
        } else {
            fairness += &weights[i]
        }
        total += &sums[i];
        results.push(PeriodResult {
            student_id: id.clone(),
            period_id: p.period.id.clone(),
            score: score(&sums[i] / rat(p.days.len() as i64))?,
        })
    }
    Ok((
        AllocationValue {
            students_without_fulfilled_wish: missing,
            total_score: score(total)?,
            weighted_fairness: fairness.to_string(),
        },
        allocations,
        results,
    ))
}
fn better(a: &AllocationValue, b: &AllocationValue) -> AnyResult<bool> {
    if a.students_without_fulfilled_wish != b.students_without_fulfilled_wish {
        return Ok(a.students_without_fulfilled_wish < b.students_without_fulfilled_wish);
    }
    // Derived historical weights can exceed the imported-score precision bound.
    let x: BigRational = a
        .weighted_fairness
        .parse()
        .context("ungültiger historischer Zielwert")?;
    let y: BigRational = b
        .weighted_fairness
        .parse()
        .context("ungültiger historischer Zielwert")?;
    if x != y {
        return Ok(x > y);
    }
    Ok(a.total_score.rat() > b.total_score.rat())
}

/// Exact three-stage optimizer. The input must have been validated and the context must have a
/// time limit. `saved` contains the valid results of all periods; `d` still holds the wishes they
/// are based on, because changing those makes a result stale.
pub fn run(
    ctx: &Context,
    d: &Dataset,
    saved: &[PeriodResult],
    period_id: &str,
    backend: &dyn Backend,
) -> AnyResult<Result> {
    let p = feasibility::build(ctx, d, period_id)?;
    let report = feasibility::check(ctx, &p)?;
    let (history, weights) = history_weights(ctx, d, saved, &p)?;
    let days = validation::period_wish_days(d, period_id);
    let wishes = validation::normalize_wishes(ctx, &d.wishes, &days)?;
    let mut initial = Encoded {
        covered: (0..p.student_ids.len())
            .map(|i| {
                report
                    .days
                    .iter()
                    .map(|day| day.assignments.len())
                    .sum::<usize>()
                    + i
            })
            .collect(),
        ..Default::default()
    };
    for (di, day) in report.days.iter().enumerate() {
        for a in &day.assignments {
            let si = p
                .student_ids
                .iter()
                .position(|x| x == &a.student_id)
                .unwrap();
            let oi = p.days[di]
                .offers
                .iter()
                .position(|x| x.id == a.offer_id)
                .unwrap();
            let priority = wishes
                .iter()
                .find(|w| {
                    w.student_id == a.student_id && w.day_id == a.day_id && w.offer_id == a.offer_id
                })
                .map(|w| w.priority)
                .unwrap_or(0);
            initial.assignments.push(Assignment {
                index: initial.assignments.len(),
                student: si,
                day: di,
                offer: oi,
                priority,
                score: if priority > 0 {
                    p.period.scores[priority as usize - 1].clone()
                } else {
                    Score("0".into())
                },
            })
        }
    }
    initial.model.variables = initial.assignments.len() + p.student_ids.len();
    let mut values = vec![false; initial.model.variables];
    for a in &initial.assignments {
        values[a.index] = true;
        if a.priority > 0 {
            values[initial.covered[a.student]] = true
        }
    }
    let (value, allocations, period_results) = evaluate(&p, &initial, &values, &weights)?;
    let mut result = Result {
        period_id: period_id.into(),
        status: "feasible".into(),
        timed_out: false,
        proven_stages: Vec::new(),
        stage_statuses: Vec::new(),
        value,
        history,
        allocations,
        period_results,
    };
    let m = match encode(ctx, &wishes, &p, &weights) {
        Ok(m) => m,
        Err(e) if e.is::<crate::context::DeadlineExceeded>() => {
            result.timed_out = true;
            return Ok(result);
        }
        Err(e) => return Err(e),
    };
    values = vec![false; m.model.variables];
    let witness: HashSet<_> = result
        .allocations
        .iter()
        .map(|a| (&a.student_id, &a.day_id, &a.offer_id))
        .collect();
    for a in &m.assignments {
        if witness.contains(&(
            &p.student_ids[a.student],
            &p.days[a.day].id,
            &p.days[a.day].offers[a.offer].id,
        )) {
            values[a.index] = true;
            if a.priority > 0 {
                values[m.covered[a.student]] = true
            }
        }
    }
    m.set_carry(&mut values);
    let mut frozen = Vec::new();
    'stages: for stage in 0..3 {
        let mut stage_status = "constant objective".to_string();
        for model in m.passes(stage) {
            if ctx.is_cancelled() {
                ctx.check()?
            }
            let terms = objective_terms(&model.goals[stage]);
            if terms.is_empty() {
                continue;
            }
            let remaining = ctx.remaining().map(|d| d.as_secs_f64()).unwrap_or(0.0);
            let seconds = remaining - (0.2f64).min(remaining * 0.05);
            if ctx.is_expired() || seconds <= 0.0 {
                result.timed_out = true;
                break 'stages;
            }
            let mut solution = match backend.solve(
                ctx,
                &Request {
                    model: model.clone(),
                    goal: stage,
                    frozen: frozen.clone(),
                    start: values.clone(),
                    seconds,
                },
            ) {
                Ok(s) => s,
                Err(e) if e.is::<crate::context::DeadlineExceeded>() => {
                    result.timed_out = true;
                    result.stage_statuses.push("external deadline".into());
                    break 'stages;
                }
                Err(e) => return Err(e).with_context(|| format!("Optimierungsziel {}", stage + 1)),
            };
            if ctx.is_cancelled() {
                ctx.check()?
            }
            let optimal = solution.status == "Optimal";
            let limited = matches!(
                solution.status.as_str(),
                "Time limit reached" | "Time limit"
            );
            if !optimal && !limited {
                bail!(
                    "unerwarteter Solverstatus für Ziel {}: {}",
                    stage + 1,
                    solution.status
                )
            }
            if optimal && !solution.feasible {
                bail!("Solver meldet Optimalität ohne vollständige Lösung")
            }
            if solution.feasible {
                verify_rows(&model, &frozen, &solution.values)?;
                let claimed_cost = cost(&terms, &solution.values);
                m.set_carry(&mut solution.values);
                let (candidate, allocations, results) =
                    evaluate(&p, &m, &solution.values, &weights)?;
                let new_cost = cost(&terms, &solution.values);
                let old_cost = cost(&terms, &values);
                if optimal && new_cost < claimed_cost {
                    bail!("gemeldetes Solveroptimum lässt sich ohne andere Zuteilung verbessern")
                }
                if optimal && new_cost > old_cost {
                    bail!("gemeldetes Solveroptimum widerspricht einer bekannten besseren Lösung")
                }
                if better(&candidate, &result.value)? {
                    result.value = candidate;
                    result.allocations = allocations;
                    result.period_results = results;
                    values = solution.values
                } else if optimal && new_cost < old_cost {
                    bail!("Solverziel und exakte fachliche Bewertung widersprechen sich")
                }
            }
            if limited {
                result.stage_statuses.push(solution.status);
                result.timed_out = true;
                break 'stages;
            }
            stage_status = solution.status;
            frozen.push(Row {
                bound: cost(&terms, &values),
                terms,
                operator: "=".into(),
            })
        }
        result.proven_stages.push(stage as i64 + 1);
        result.stage_statuses.push(stage_status);
    }
    if result.proven_stages.len() == 3 {
        result.status = "optimal".into()
    }
    if ctx.is_cancelled() {
        ctx.check()?
    }
    Ok(result)
}
