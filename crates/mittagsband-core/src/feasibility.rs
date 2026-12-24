//! Complete assignability proofs independent of wishes and external solvers.
use crate::{
    context::Context,
    domain::id_valid,
    model::{Condition, Dataset, Period},
    validation,
};
use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
const MAX_ELIGIBILITY_EDGES: usize = 1_000_000;
#[derive(Clone, Debug)]
pub struct Problem {
    pub period: Period,
    pub student_ids: Vec<String>,
    pub days: Vec<Day>,
}
#[derive(Clone, Debug, Default)]
pub struct Offer {
    pub id: String,
    pub capacity: usize,
}
#[derive(Clone, Debug, Default)]
pub struct Day {
    pub id: String,
    pub weekday: i64,
    pub offers: Vec<Offer>,
    pub choices: Vec<Vec<usize>>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Assignment {
    pub student_id: String,
    pub day_id: String,
    pub offer_id: String,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub day_id: String,
    pub student_ids: Vec<String>,
    pub offer_ids: Vec<String>,
    pub required_seats: usize,
    pub available_seats: usize,
    pub missing_seats: usize,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DayResult {
    pub day_id: String,
    pub weekday: i64,
    pub students: usize,
    #[serde(rename = "assignable")]
    pub assigned: usize,
    #[serde(rename = "feasible_assignment", skip_serializing_if = "Vec::is_empty")]
    pub assignments: Vec<Assignment>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub period_id: String,
    pub feasible: bool,
    pub days: Vec<DayResult>,
    pub diagnostics: Vec<Diagnostic>,
}
#[derive(Clone, Debug)]
pub struct InfeasibleError {
    pub diagnostics: Vec<Diagnostic>,
    pub report: Report,
}
impl std::fmt::Display for InfeasibleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "vollständige Zuteilung unmöglich")?;
        for d in &self.diagnostics {
            write!(
                f,
                "; Tag {:?}: {} fehlende Plätze für {} Schüler (",
                d.day_id, d.missing_seats, d.required_seats
            )?;
            write!(
                f,
                "Schüler: {}; zulässige Angebote: {})",
                d.student_ids.join(", "),
                d.offer_ids.join(", ")
            )?;
        }
        Ok(())
    }
}
impl std::error::Error for InfeasibleError {}
/// Who may take which offer. The input must have been validated.
pub fn build(ctx: &Context, d: &Dataset, period_id: &str) -> Result<Problem> {
    ctx.check()?;
    let period = d
        .periods
        .iter()
        .find(|p| p.id == period_id)
        .with_context(|| format!("unbekannte Periode {period_id:?}"))?
        .clone();
    let mut student_ids: Vec<_> = d
        .participations
        .iter()
        .filter(|p| p.period_id == period_id)
        .map(|p| p.student_id.clone())
        .collect();
    student_ids.sort();
    let capacities: HashMap<_, _> = d
        .restrictions
        .iter()
        .filter_map(|r| match r.condition {
            Condition::MaxParticipants { value } => Some((&r.offer_id, value as usize)),
            _ => None,
        })
        .collect();
    let eligibility = validation::Eligibility::new(d);
    let mut days = vec![];
    let mut edges = 0;
    for day in &d.days {
        ctx.check()?;
        if day.period_id != period_id {
            continue;
        }
        let mut offers: Vec<_> = d.offers.iter().filter(|o| o.day_id == day.id).collect();
        offers.sort_by(|a, b| a.id.cmp(&b.id));
        let count = student_ids.len();
        let mut prepared = Day {
            id: day.id.clone(),
            weekday: day.weekday,
            offers: offers
                .iter()
                .map(|o| Offer {
                    id: o.id.clone(),
                    capacity: capacities.get(&o.id).copied().unwrap_or(count).min(count),
                })
                .collect(),
            choices: vec![vec![]; count],
        };
        for (choices, student) in prepared.choices.iter_mut().zip(&student_ids) {
            for (j, o) in offers.iter().enumerate() {
                ctx.check()?;
                if eligibility.eligible(student, o) {
                    edges += 1;
                    if edges > MAX_ELIGIBILITY_EDGES {
                        bail!(
                            "Machbarkeit nicht geklärt: mehr als {MAX_ELIGIBILITY_EDGES} zulässige Zuordnungen"
                        )
                    }
                    choices.push(j);
                }
            }
        }
        days.push(prepared);
    }
    if days.is_empty() {
        bail!("Periode {period_id:?} hat keine Veranstaltungstage")
    }
    days.sort_by_key(|d| d.weekday);
    ctx.check()?;
    Ok(Problem {
        period,
        student_ids,
        days,
    })
}
fn validate_problem(ctx: &Context, p: &Problem) -> Result<()> {
    if !id_valid(&p.period.id) || p.days.is_empty() {
        bail!("Analyseproblem hat ungültige Periode oder Veranstaltungstage")
    }
    let mut students = HashSet::new();
    for id in &p.student_ids {
        if !id_valid(id) || !students.insert(id) {
            bail!("Analyseproblem: ungültige oder doppelte Schüler-ID {id:?}")
        }
    }
    let mut days = HashSet::new();
    let mut edges = 0;
    for day in &p.days {
        ctx.check().context("Machbarkeit nicht geklärt")?;
        if !id_valid(&day.id) || !days.insert(&day.id) || day.choices.len() != p.student_ids.len() {
            bail!(
                "Analyseproblem: ungültiger Tag {:?} oder unvollständige Berechtigungen",
                day.id
            )
        }
        let mut offers = HashSet::new();
        for o in &day.offers {
            if !id_valid(&o.id) || !offers.insert(&o.id) || o.capacity > p.student_ids.len() {
                bail!(
                    "Analyseproblem: ungültiges Angebot {:?} oder Teilnehmergrenze",
                    o.id
                )
            }
        }
        for choices in &day.choices {
            ctx.check().context("Machbarkeit nicht geklärt")?;
            edges += choices.len();
            if edges > MAX_ELIGIBILITY_EDGES {
                bail!(
                    "Machbarkeit nicht geklärt: Analyseproblem überschreitet die maximale Anzahl zulässiger Zuordnungen"
                )
            }
            if choices.iter().any(|j| *j >= day.offers.len()) {
                bail!(
                    "Analyseproblem: ungültige Angebotsreferenz an Tag {:?}",
                    day.id
                )
            }
        }
    }
    ctx.check()
}
pub fn check(ctx: &Context, p: &Problem) -> Result<Report> {
    validate_problem(ctx, p)?;
    let mut report = Report {
        period_id: p.period.id.clone(),
        ..Default::default()
    };
    for day in &p.days {
        let (result, diagnostic) = check_day(ctx, p, day).context("Machbarkeit nicht geklärt")?;
        report.days.push(result);
        if let Some(d) = diagnostic {
            report.diagnostics.push(d)
        }
    }
    ctx.check().context("Machbarkeit nicht geklärt")?;
    if !report.diagnostics.is_empty() {
        return Err(InfeasibleError {
            diagnostics: report.diagnostics.clone(),
            report,
        }
        .into());
    }
    report.feasible = true;
    Ok(report)
}
#[derive(Clone, Copy)]
struct Edge {
    to: usize,
    reverse: usize,
    capacity: usize,
}
struct Network {
    edges: Vec<Vec<Edge>>,
    level: Vec<i64>,
    next: Vec<usize>,
}
impl Network {
    fn new(size: usize) -> Self {
        Self {
            edges: vec![vec![]; size],
            level: vec![-1; size],
            next: vec![0; size],
        }
    }
    fn add(&mut self, from: usize, to: usize, capacity: usize) {
        let reverse = self.edges[to].len();
        let back = self.edges[from].len();
        self.edges[from].push(Edge {
            to,
            reverse,
            capacity,
        });
        self.edges[to].push(Edge {
            to: from,
            reverse: back,
            capacity: 0,
        });
    }
    fn levels(&mut self, ctx: &Context, source: usize, sink: usize) -> Result<bool> {
        self.level.fill(-1);
        self.next.fill(0);
        self.level[source] = 0;
        let mut queue = vec![source];
        let mut head = 0;
        while head < queue.len() {
            ctx.check()?;
            let v = queue[head];
            head += 1;
            for e in &self.edges[v] {
                if e.capacity > 0 && self.level[e.to] < 0 {
                    self.level[e.to] = self.level[v] + 1;
                    queue.push(e.to)
                }
            }
        }
        Ok(self.level[sink] >= 0)
    }
    fn send(
        &mut self,
        ctx: &Context,
        source: usize,
        sink: usize,
        available: usize,
    ) -> Result<usize> {
        // Alternating residual paths can contain thousands of students. Keep the
        // DFS state on the heap rather than consuming the thread's fixed stack.
        let mut nodes = vec![source];
        let mut amounts = vec![available];
        let mut path = Vec::<(usize, usize)>::new();
        while let Some(&v) = nodes.last() {
            ctx.check()?;
            if v == sink {
                let amount = *amounts.last().expect("path amount");
                for &(from, i) in &path {
                    let e = self.edges[from][i];
                    self.edges[from][i].capacity -= amount;
                    self.edges[e.to][e.reverse].capacity += amount;
                }
                return Ok(amount);
            }
            while self.next[v] < self.edges[v].len() {
                let e = self.edges[v][self.next[v]];
                if e.capacity > 0 && self.level[e.to] == self.level[v] + 1 {
                    break;
                }
                self.next[v] += 1;
            }
            if self.next[v] < self.edges[v].len() {
                let i = self.next[v];
                let e = self.edges[v][i];
                let amount = amounts.last().copied().unwrap().min(e.capacity);
                path.push((v, i));
                nodes.push(e.to);
                amounts.push(amount);
            } else {
                nodes.pop();
                amounts.pop();
                if let Some((parent, _)) = path.pop() {
                    self.next[parent] += 1;
                }
            }
        }
        Ok(0)
    }
    fn max_flow(
        &mut self,
        ctx: &Context,
        source: usize,
        sink: usize,
        limit: usize,
    ) -> Result<usize> {
        let mut flow = 0;
        while flow < limit && self.levels(ctx, source, sink)? {
            while flow < limit {
                let n = self.send(ctx, source, sink, limit - flow)?;
                if n == 0 {
                    break;
                }
                flow += n;
            }
        }
        ctx.check()?;
        Ok(flow)
    }
}
fn check_day(ctx: &Context, p: &Problem, day: &Day) -> Result<(DayResult, Option<Diagnostic>)> {
    let count = p.student_ids.len();
    let start = count + 1;
    let sink = count + day.offers.len() + 1;
    let mut n = Network::new(sink + 1);
    for (i, choices) in day.choices.iter().enumerate() {
        ctx.check()?;
        n.add(0, i + 1, 1);
        for j in choices {
            n.add(i + 1, start + j, count + 1)
        }
    }
    for (j, o) in day.offers.iter().enumerate() {
        n.add(start + j, sink, o.capacity)
    }
    let flow = n.max_flow(ctx, 0, sink, count)?;
    let mut result = DayResult {
        day_id: day.id.clone(),
        weekday: day.weekday,
        students: count,
        assigned: flow,
        assignments: vec![],
    };
    if flow == count {
        for (i, id) in p.student_ids.iter().enumerate() {
            for e in &n.edges[i + 1] {
                if e.to >= start && e.to < sink && n.edges[e.to][e.reverse].capacity > 0 {
                    result.assignments.push(Assignment {
                        student_id: id.clone(),
                        day_id: day.id.clone(),
                        offer_id: day.offers[e.to - start].id.clone(),
                    });
                }
            }
        }
        return Ok((result, None));
    }
    let mut d = Diagnostic {
        day_id: day.id.clone(),
        ..Default::default()
    };
    for (i, id) in p.student_ids.iter().enumerate() {
        if n.level[i + 1] >= 0 {
            d.student_ids.push(id.clone());
        }
    }
    for (j, o) in day.offers.iter().enumerate() {
        if n.level[start + j] >= 0 {
            d.offer_ids.push(o.id.clone());
            d.available_seats += o.capacity
        }
    }
    d.required_seats = d.student_ids.len();
    d.missing_seats = d.required_seats - d.available_seats;
    Ok((result, Some(d)))
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::validation::tests::sample;
    fn period() -> Period {
        sample().periods.remove(0)
    }
    fn brute(day: &Day, student: usize, used: &mut [usize]) -> bool {
        if student == day.choices.len() {
            return true;
        }
        for j in &day.choices[student] {
            if used[*j] < day.offers[*j].capacity {
                used[*j] += 1;
                let found = brute(day, student + 1, used);
                used[*j] -= 1;
                if found {
                    return true;
                }
            }
        }
        false
    }
    fn witness(p: &Problem, r: &DayResult) {
        assert_eq!(r.assignments.len(), p.student_ids.len());
        let day = &p.days[0];
        let mut seen = HashSet::new();
        let mut used = vec![0; day.offers.len()];
        for a in &r.assignments {
            let i = p
                .student_ids
                .iter()
                .position(|s| s == &a.student_id)
                .unwrap();
            let j = day.offers.iter().position(|o| o.id == a.offer_id).unwrap();
            assert!(seen.insert(&a.student_id));
            assert!(day.choices[i].contains(&j));
            assert_eq!(a.day_id, r.day_id);
            used[j] += 1;
            assert!(used[j] <= day.offers[j].capacity)
        }
    }
    #[test]
    fn exhaustive_oracle() {
        let ctx = Context::background();
        for mask in 0..64 {
            for a in 0..=3 {
                for b in 0..=3 {
                    let day = Day {
                        id: "d".into(),
                        weekday: 2,
                        offers: vec![
                            Offer {
                                id: "a".into(),
                                capacity: a,
                            },
                            Offer {
                                id: "b".into(),
                                capacity: b,
                            },
                        ],
                        choices: (0..3)
                            .map(|i| (0..2).filter(|j| mask & (1 << (i * 2 + j)) != 0).collect())
                            .collect(),
                    };
                    let want = brute(&day, 0, &mut [0, 0]);
                    let p = Problem {
                        period: period(),
                        student_ids: vec!["s0".into(), "s1".into(), "s2".into()],
                        days: vec![day.clone()],
                    };
                    let result = check(&ctx, &p);
                    assert_eq!(result.is_ok(), want, "mask={mask} capacities={a}/{b}");
                    if let Ok(r) = result {
                        assert!(r.feasible);
                        witness(&p, &r.days[0]);
                    } else {
                        let err = result.unwrap_err();
                        let err = err.downcast_ref::<InfeasibleError>().unwrap();
                        let d = &err.diagnostics[0];
                        assert!(d.missing_seats > 0);
                        assert_eq!(d.missing_seats, d.required_seats - d.available_seats);
                        assert_eq!(d.missing_seats + err.report.days[0].assigned, 3);
                        let mut allowed = HashSet::new();
                        for id in &d.student_ids {
                            let i = p.student_ids.iter().position(|s| s == id).unwrap();
                            allowed.extend(day.choices[i].iter().copied());
                        }
                        assert_eq!(
                            allowed
                                .iter()
                                .map(|j| day.offers[*j].capacity)
                                .sum::<usize>(),
                            d.available_seats
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn build_preserves_inputs_and_ignores_wishes() {
        let mut d = sample();
        d.wishes.push(crate::model::Wish {
            student_id: "s".into(),
            day_id: "tue".into(),
            priority: 1,
            offer_id: "open".into(),
        });
        let before = d.clone();
        let p = build(&Context::background(), &d, "p").unwrap();
        assert_eq!(d, before);
        assert_eq!(p.student_ids, vec!["b", "s"]);
        assert_eq!(p.days[0].offers[0].capacity, 0);
        let r = check(&Context::background(), &p).unwrap_err();
        assert!(r.downcast_ref::<InfeasibleError>().is_some());
    }
    #[test]
    fn independent_days_and_bottleneck() {
        let p = Problem {
            period: period(),
            student_ids: vec!["s0".into(), "s1".into(), "s2".into()],
            days: vec![
                Day {
                    id: "tue".into(),
                    weekday: 2,
                    offers: vec![
                        Offer {
                            id: "ug".into(),
                            capacity: 1,
                        },
                        Offer {
                            id: "og".into(),
                            capacity: 2,
                        },
                    ],
                    choices: vec![vec![0], vec![0], vec![1]],
                },
                Day {
                    id: "thu".into(),
                    weekday: 4,
                    offers: vec![Offer {
                        id: "all".into(),
                        capacity: 3,
                    }],
                    choices: vec![vec![0]; 3],
                },
            ],
        };
        let e = check(&Context::background(), &p).unwrap_err();
        let e = e.downcast_ref::<InfeasibleError>().unwrap();
        assert_eq!(e.report.days[1].assigned, 3);
        assert_eq!(e.diagnostics.len(), 1);
        assert_eq!(e.diagnostics[0].student_ids, vec!["s0", "s1"]);
    }
    #[test]
    fn invalid_and_cancelled_are_unknown() {
        let mut p = build(&Context::background(), &sample(), "p").unwrap();
        let c = Context::background();
        c.cancel();
        let e = check(&c, &p).unwrap_err();
        assert!(e.downcast_ref::<InfeasibleError>().is_none());
        p.days[0].choices[0] = vec![99];
        assert!(
            check(&Context::background(), &p)
                .unwrap_err()
                .downcast_ref::<InfeasibleError>()
                .is_none()
        );
        p.days[0].choices[0] = vec![0; MAX_ELIGIBILITY_EDGES + 1];
        assert!(
            check(&Context::background(), &p)
                .unwrap_err()
                .downcast_ref::<InfeasibleError>()
                .is_none()
        );
    }
    #[test]
    fn five_hundred_students() {
        let p = Problem {
            period: period(),
            student_ids: (0..500).map(|i| i.to_string()).collect(),
            days: vec![Day {
                id: "d".into(),
                offers: (0..34)
                    .map(|j| Offer {
                        id: j.to_string(),
                        capacity: 15,
                    })
                    .collect(),
                choices: vec![(0..34).collect(); 500],
                ..Default::default()
            }],
        };
        let r = check(&Context::background(), &p).unwrap();
        witness(&p, &r.days[0]);
    }
    #[test]
    fn invalid_build_and_missing_offers() {
        let c = Context::background();
        assert!(build(&c, &sample(), "missing").is_err());
        let mut d = sample();
        d.offers.clear();
        d.restrictions.clear();
        let p = build(&c, &d, "p").unwrap();
        let e = check(&c, &p).unwrap_err();
        let e = e.downcast_ref::<InfeasibleError>().unwrap();
        assert_eq!(e.diagnostics[0].missing_seats, 2);
        assert!(e.diagnostics[0].offer_ids.is_empty());
        d.days.clear();
        assert!(build(&c, &d, "p").is_err());
        let c = Context::background().with_timeout(std::time::Duration::ZERO);
        let e = check(&c, &p).unwrap_err();
        assert!(e.downcast_ref::<InfeasibleError>().is_none());
    }
    #[test]
    fn invalid_prepared_problem_matrix() {
        type Change = Box<dyn Fn(&mut Problem)>;
        let cases: Vec<Change> = vec![
            Box::new(|p| p.period.id.clear()),
            Box::new(|p| p.days.clear()),
            Box::new(|p| p.student_ids[0] = "bad\0id".into()),
            Box::new(|p| p.student_ids[1] = p.student_ids[0].clone()),
            Box::new(|p| p.days[0].id.clear()),
            Box::new(|p| p.days[1].id = p.days[0].id.clone()),
            Box::new(|p| {
                p.days[0].choices.pop();
            }),
            Box::new(|p| p.days[0].offers[0].id = " ".into()),
            Box::new(|p| p.days[0].offers[1].id = p.days[0].offers[0].id.clone()),
            Box::new(|p| p.days[0].offers[0].capacity = p.student_ids.len() + 1),
            Box::new(|p| p.days[0].choices[0] = vec![usize::MAX]),
            Box::new(|p| p.days[0].choices[0] = vec![0; MAX_ELIGIBILITY_EDGES + 1]),
        ];
        for change in cases {
            let mut p = build(&Context::background(), &sample(), "p").unwrap();
            change(&mut p);
            let e = check(&Context::background(), &p).unwrap_err();
            assert!(!e.is::<InfeasibleError>());
        }
    }
    #[test]
    fn long_alternating_path_uses_heap_stack() {
        let count = 20_000;
        let mut choices: Vec<Vec<usize>> = (0..count - 1).map(|i| vec![i, i + 1]).collect();
        choices.push(vec![0]);
        let p = Problem {
            period: period(),
            student_ids: (0..count).map(|i| format!("s{i}")).collect(),
            days: vec![Day {
                id: "d".into(),
                offers: (0..count)
                    .map(|j| Offer {
                        id: format!("o{j}"),
                        capacity: 1,
                    })
                    .collect(),
                choices,
                ..Default::default()
            }],
        };
        let r = check(&Context::background(), &p).unwrap();
        assert_eq!(r.days[0].assigned, count);
        assert_eq!(r.days[0].assignments.len(), count);
    }
    #[test]
    fn empty_cohort() {
        let mut d = sample();
        d.students.clear();
        d.participations.clear();
        let p = build(&Context::background(), &d, "p").unwrap();
        assert!(check(&Context::background(), &p).unwrap().feasible);
    }
}
