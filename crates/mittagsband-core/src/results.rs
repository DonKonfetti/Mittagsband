//! Deterministic saved-result lists and exact statistics.
use crate::{domain::*, model::Student, store::Snapshot};
use anyhow::{Context as _, Result, bail};
use num_rational::BigRational;
use num_traits::Zero;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Statistics {
    pub students: usize,
    pub average_score: Option<Score>,
    pub lowest_score: Option<Score>,
    pub students_without_fulfilled_wish: usize,
    pub students_without_valid_wishes: Option<usize>,
    pub students_with_valid_wishes_but_none_fulfilled: Option<usize>,
    pub score_histogram: Vec<ScoreCount>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScoreCount {
    pub score: Score,
    pub students: usize,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Participant {
    pub student_id: String,
    pub first_name: String,
    pub last_name: String,
    pub name: String,
    pub priority: Option<i64>,
    pub score: Score,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CourseList {
    pub day_id: String,
    pub weekday: i64,
    pub offer_id: String,
    pub course_id: String,
    pub course_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub leader: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub variant: String,
    pub students: Vec<Participant>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersonalAllocation {
    #[serde(flatten)]
    pub allocation: Allocation,
    pub course_id: String,
    pub course_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub variant: String,
    pub weekday: i64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StudentList {
    pub student_id: String,
    pub first_name: String,
    pub last_name: String,
    pub name: String,
    /// In the school year of the period, as stored now.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub home_group: String,
    pub period_score: Option<Score>,
    pub fulfilled_wishes: usize,
    pub allocations: Vec<PersonalAllocation>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub period_id: String,
    pub result_state: String,
    pub status: String,
    pub timed_out: bool,
    pub proven_stages: Vec<i64>,
    pub stage_statuses: Vec<String>,
    pub value: AllocationValue,
    pub history: Vec<AllocationHistory>,
    pub allocation_run: AllocationRun,
    pub allocations: Vec<Allocation>,
    pub period_results: Vec<PeriodResult>,
    pub statistics: Statistics,
    pub course_lists: Vec<CourseList>,
    pub student_lists: Vec<StudentList>,
}
impl StudentList {
    fn new(student: &Student) -> Self {
        Self {
            student_id: student.id.clone(),
            first_name: student.first_name.clone(),
            last_name: student.last_name.clone(),
            name: student.display_name(),
            home_group: String::new(),
            period_score: None,
            fulfilled_wishes: 0,
            allocations: Vec::new(),
        }
    }
}
pub fn build(snapshot: &Snapshot, period_id: &str) -> Result<Report> {
    let d = &snapshot.input;
    let Some(period) = d.periods.iter().find(|p| p.id == period_id) else {
        bail!("unbekannte Periode {}", period_id)
    };
    let run = (snapshot.allocation_runs.iter())
        .find(|run| run.period_id == period_id)
        .with_context(|| format!("keine gespeicherten Ergebnisse für Periode {period_id}"))?;
    if run.objective_policy != OBJECTIVE_POLICY {
        bail!(
            "nicht unterstützte Zieldefinition {:?}",
            run.objective_policy
        )
    }
    let mut r = Report {
        period_id: period_id.into(),
        result_state: run.result_state.clone(),
        status: "unknown".into(),
        timed_out: false,
        proven_stages: Vec::new(),
        stage_statuses: Vec::new(),
        value: AllocationValue {
            students_without_fulfilled_wish: 0,
            total_score: Score("0".into()),
            weighted_fairness: String::new(),
        },
        history: Vec::new(),
        allocation_run: run.clone(),
        allocations: Vec::new(),
        period_results: Vec::new(),
        statistics: Statistics::default(),
        course_lists: Vec::new(),
        student_lists: Vec::new(),
    };
    let days: HashMap<_, _> = d
        .days
        .iter()
        .filter(|day| day.period_id == period_id)
        .map(|day| (&day.id, day))
        .collect();
    let offers: HashMap<_, _> = d.offers.iter().map(|o| (&o.id, o)).collect();
    let courses: HashMap<_, _> = d.courses.iter().map(|c| (&c.id, c)).collect();
    let students: HashMap<_, _> = d.students.iter().map(|s| (&s.id, s)).collect();
    let home_groups: HashMap<_, _> = (d.student_years.iter())
        .filter(|y| y.start_year == period.start_year)
        .map(|y| (&y.student_id, &y.home_group))
        .collect();
    let mut lists: BTreeMap<String, StudentList> = BTreeMap::new();
    fn list<'a>(
        lists: &'a mut BTreeMap<String, StudentList>,
        students: &HashMap<&String, &Student>,
        id: &String,
    ) -> Result<&'a mut StudentList> {
        let student = students.get(id).context("Ergebnis ohne Schüler")?;
        Ok(lists
            .entry(id.clone())
            .or_insert_with(|| StudentList::new(student)))
    }
    let mut by_offer: HashMap<String, Vec<Participant>> = HashMap::new();
    let mut total = BigRational::zero();
    for a in &snapshot.allocations {
        let Some(day) = days.get(&a.day_id) else {
            continue;
        };
        total += Score::new(&a.score.0)?.rat();
        r.allocations.push(a.clone());
        let s = list(&mut lists, &students, &a.student_id)?;
        let o = offers.get(&a.offer_id);
        let course = o.and_then(|o| courses.get(&o.course_id));
        s.allocations.push(PersonalAllocation {
            allocation: a.clone(),
            course_id: o.map(|o| o.course_id.clone()).unwrap_or_default(),
            course_name: course.map(|c| c.name.clone()).unwrap_or_default(),
            variant: o.map(|o| o.variant.clone()).unwrap_or_default(),
            weekday: day.weekday,
        });
        if a.priority.is_some() {
            s.fulfilled_wishes += 1
        }
        by_offer
            .entry(a.offer_id.clone())
            .or_default()
            .push(Participant {
                student_id: a.student_id.clone(),
                first_name: s.first_name.clone(),
                last_name: s.last_name.clone(),
                name: s.name.clone(),
                priority: a.priority,
                score: a.score.clone(),
            })
    }
    let mut sum = BigRational::zero();
    let mut lowest: Option<BigRational> = None;
    let mut histogram: BTreeMap<BigRational, usize> = BTreeMap::new();
    for result in &snapshot.period_results {
        if result.period_id != period_id {
            continue;
        }
        let value = Score::new(&result.score.0)?.rat();
        r.period_results.push(result.clone());
        let s = list(&mut lists, &students, &result.student_id)?;
        s.period_score = Some(result.score.clone());
        sum += &value;
        if lowest.as_ref().is_none_or(|v| &value < v) {
            lowest = Some(value.clone())
        }
        *histogram.entry(value).or_default() += 1
    }
    // The evidence of a stale run describes the former input, not what is left of its results.
    if run.result_state == "valid" {
        r.status = run.status.clone();
        r.timed_out = run.timed_out;
        r.proven_stages = run.proven_stages.clone();
        r.stage_statuses = run.stage_statuses.clone();
        r.history = run.history.clone();
        r.value.weighted_fairness = run.value.weighted_fairness.clone()
    }
    r.value.total_score = Score::new(&total.to_string())?;
    for (_, mut s) in lists {
        if let Some(group) = home_groups.get(&s.student_id) {
            s.home_group = group.to_string()
        }
        s.allocations.sort_by(|a, b| {
            (a.weekday, &a.allocation.day_id).cmp(&(b.weekday, &b.allocation.day_id))
        });
        if s.period_score.is_some() && s.fulfilled_wishes == 0 {
            r.statistics.students_without_fulfilled_wish += 1
        }
        r.student_lists.push(s)
    }
    r.statistics.students = r.period_results.len();
    r.value.students_without_fulfilled_wish = r.statistics.students_without_fulfilled_wish as _;
    if r.result_state == "valid" {
        let wishes: HashSet<_> = d
            .wishes
            .iter()
            .filter(|w| days.contains_key(&w.day_id))
            .map(|w| &w.student_id)
            .collect();
        let mut without = 0;
        let mut unfulfilled = 0;
        for s in &r.student_lists {
            if s.period_score.is_none() {
                continue;
            }
            if !wishes.contains(&s.student_id) {
                without += 1
            } else if s.fulfilled_wishes == 0 {
                unfulfilled += 1
            }
        }
        r.statistics.students_without_valid_wishes = Some(without);
        r.statistics.students_with_valid_wishes_but_none_fulfilled = Some(unfulfilled)
    }
    if !r.period_results.is_empty() {
        r.statistics.average_score = Some(Score::new(
            &(sum / BigRational::from_integer(r.period_results.len().into())).to_string(),
        )?);
        r.statistics.lowest_score = Some(Score::new(&lowest.unwrap().to_string())?)
    }
    for (score, count) in histogram {
        r.statistics.score_histogram.push(ScoreCount {
            score: Score::new(&score.to_string())?,
            students: count,
        })
    }
    for o in &d.offers {
        let Some(day) = days.get(&o.day_id) else {
            continue;
        };
        let course = courses.get(&o.course_id);
        let mut students = by_offer.remove(&o.id).unwrap_or_default();
        students.sort_by(|a, b| a.student_id.cmp(&b.student_id));
        r.course_lists.push(CourseList {
            day_id: day.id.clone(),
            weekday: day.weekday,
            offer_id: o.id.clone(),
            course_id: o.course_id.clone(),
            course_name: course.map(|c| c.name.clone()).unwrap_or_default(),
            leader: course.map(|c| c.leader.clone()).unwrap_or_default(),
            variant: o.variant.clone(),
            students,
        })
    }
    r.course_lists.sort_by(|a, b| {
        (a.weekday, &a.day_id, &a.course_id, &a.offer_id).cmp(&(
            b.weekday,
            &b.day_id,
            &b.course_id,
            &b.offer_id,
        ))
    });
    r.allocations
        .sort_by(|a, b| (&a.student_id, &a.day_id).cmp(&(&b.student_id, &b.day_id)));
    r.period_results
        .sort_by(|a, b| a.student_id.cmp(&b.student_id));
    Ok(r)
}
