//! Saved results in several views. Only the lists and the run details name students.
use super::{Page, PeriodIndex, Reader, StudentName, find_home_group, missing};
use crate::{
    application::{Error, PeriodName, report_coverage, result_report},
    context::Context,
    domain::{AllocationHistory, Score},
    model::{Period, Student, student_sort_key},
    results::{CourseList, Report, ScoreCount, StudentList},
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ResultQuery {
    /// Kennung der Periode aus get_overview.
    pub period_id: String,
    /// summary: Kennzahlen ohne Namen. course_lists: wer welchen Kurs besucht. student_lists: Kurse und Punkte je Schüler. run_details: Nachweis der Berechnung samt Ausgleichsgewicht je Schüler. replacement: was replace_allocation ersetzt und löscht.
    pub view: ResultView,
    /// Nur dieser Wochentag, für course_lists und student_lists: 1 = Montag bis 7 = Sonntag.
    #[cfg_attr(feature = "schema", schemars(range(min = 1, max = 7)))]
    pub weekday: Option<i64>,
    /// Nur dieses Angebot, für course_lists.
    pub offer_id: Option<String>,
    /// Nur dieser Schüler, für course_lists, student_lists und run_details.
    pub student_id: Option<String>,
    /// Nur diese Stammgruppe, für course_lists und student_lists; leerer Text für Schüler ohne Stammgruppe.
    pub home_group: Option<String>,
    /// true: nur Schüler, denen kein einziger Wunsch erfüllt wurde, für student_lists.
    pub only_without_fulfilled_wish: Option<bool>,
    /// true: die Stammgruppe jedes Schülers nennen, für course_lists und student_lists.
    pub include_home_group: Option<bool>,
    /// Einträge je Seite, 1 bis 200; ohne Angabe 50. Gezählt werden Schüler, in summary Angebote. Ein Angebot ohne Schüler zählt in course_lists wie ein Eintrag.
    #[serde(skip_serializing)]
    #[cfg_attr(feature = "schema", schemars(range(min = 1, max = 200)))]
    pub limit: Option<usize>,
    /// `next_cursor` der vorherigen Seite bei sonst gleicher Abfrage.
    #[serde(skip_serializing)]
    pub cursor: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ResultView {
    #[default]
    Summary,
    CourseLists,
    StudentLists,
    RunDetails,
    Replacement,
}

#[derive(Clone, Debug, Serialize)]
pub struct Results {
    pub revision: String,
    pub period_id: String,
    pub period_name: String,
    /// `valid` or `stale`.
    pub result_state: String,
    /// `optimal`, `feasible` or, for a stale result, `unknown`.
    pub status: String,
    pub timed_out: bool,
    /// Whether every participant has a seat on every day; a stale result can have gaps.
    pub complete: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<&'static str>,
    #[serde(flatten)]
    pub content: ResultContent,
}

#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum ResultContent {
    Summary(Box<Summary>),
    CourseLists(Page<CourseMembers>),
    StudentLists(Page<StudentResult>),
    RunDetails(Box<RunDetails>),
    Replacement(ReplacementPreview),
}

/// Incomplete results have no meaningful figures; only the offers remain.
#[derive(Clone, Debug, Serialize)]
pub struct Summary {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statistics: Option<ResultStatistics>,
    #[serde(flatten)]
    pub offers: Page<OfferUse>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ResultStatistics {
    pub students: usize,
    pub students_without_fulfilled_wish: usize,
    /// Both are missing if the result is stale, because the former wishes are not stored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub students_without_wishes: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub students_with_wishes_but_none_fulfilled: Option<usize>,
    /// Number of seats by fulfilled priority.
    pub fulfilled_by_priority: BTreeMap<i64, usize>,
    pub seats_without_wish: usize,
    pub total_score: Score,
    pub average_period_score: Option<Score>,
    pub lowest_period_score: Option<Score>,
    pub period_scores: Vec<ScoreCount>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct OfferUse {
    pub offer_id: String,
    pub weekday: i64,
    pub course_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub variant: String,
    pub allocated: usize,
    /// Only for a valid result, whose limits still apply.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_participants: Option<i64>,
    /// Today's limit of a stale result. The former one is not stored and can have been different.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_max_participants: Option<i64>,
}

/// Students of an offer. A page can end within an offer; `allocated` always counts all.
#[derive(Clone, Debug, Serialize)]
pub struct CourseMembers {
    #[serde(flatten)]
    pub offer: OfferUse,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub leader: String,
    pub students: Vec<Member>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Member {
    #[serde(flatten)]
    pub student: StudentName,
    pub grade: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub home_group: Option<String>,
    /// Fulfilled wish, or `null`.
    pub priority: Option<i64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct StudentResult {
    #[serde(flatten)]
    pub student: StudentName,
    pub grade: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub home_group: Option<String>,
    /// Mean of all days, exact.
    pub period_score: Option<Score>,
    /// On all days of the period, even if the query names one.
    pub fulfilled_wishes: usize,
    pub allocations: Vec<Seat>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Seat {
    pub weekday: i64,
    pub offer_id: String,
    pub course_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub variant: String,
    pub priority: Option<i64>,
    pub score: Score,
}

#[derive(Clone, Debug, Serialize)]
pub struct RunDetails {
    pub objective_policy: String,
    /// Used by the calculation; the period can have other values by now.
    pub max_wishes: i64,
    pub scores: Vec<Score>,
    pub proven_stages: Vec<i64>,
    pub stage_statuses: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub weighted_fairness: String,
    /// Empty for a stale result, whose evidence belongs to the former data.
    #[serde(flatten)]
    pub history: Page<HistoryEntry>,
}

/// What a new allocation would replace.
#[derive(Clone, Debug, Serialize)]
pub struct ReplacementPreview {
    pub allocations: usize,
    /// Students that only this result still refers to; they are deleted with it.
    pub deleted_students: usize,
    /// Valid results of later periods; they can become stale.
    pub later_results: Vec<PeriodName>,
    /// The deleted students.
    #[serde(flatten)]
    pub students: Page<StudentName>,
}

#[derive(Clone, Debug, Serialize)]
pub struct HistoryEntry {
    #[serde(flatten)]
    pub student: StudentName,
    /// Of earlier periods, counting only days with a wish. Missing without a history.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mean: Option<Score>,
    /// A positive weight means precedence because of earlier disadvantages.
    pub weight: String,
}

pub(super) const STALE: &str = "Dieses Ergebnis ist veraltet: Seit der Verteilung hat sich etwas Wesentliches geändert. Nicht als aktuelle Liste ausgeben.";

impl Reader {
    pub fn results(&self, ctx: &Context, query: &ResultQuery) -> Result<Results> {
        self.start(query, query.cursor.as_deref())?;
        let period = self.period(&query.period_id)?;
        let index = PeriodIndex::new(self.input(), period);
        check_filters(query)?;
        index.check_weekday(query.weekday)?;
        if let Some(id) = &query.student_id {
            // A former participant can still appear in a stale result.
            self.student(id)?;
        }
        if let Some(id) = &query.offer_id
            && !index.offers.contains_key(id.as_str())
        {
            return Err(missing(
                "Angebot in dieser Periode nicht gefunden.",
                "offer_id",
            ));
        }
        let report = result_report(ctx, &self.snapshot, &period.id)?;
        let (_, _, partial) = report_coverage(&self.snapshot, &report);
        let content = match query.view {
            ResultView::Summary => {
                ResultContent::Summary(Box::new(self.summary(&index, &report, partial, query)?))
            }
            ResultView::CourseLists => {
                ResultContent::CourseLists(self.course_members(&index, &report, query)?)
            }
            ResultView::StudentLists => {
                ResultContent::StudentLists(self.student_results(&index, &report, query)?)
            }
            ResultView::RunDetails => {
                ResultContent::RunDetails(Box::new(self.run_details(&index, &report, query)?))
            }
            ResultView::Replacement => ResultContent::Replacement(self.replacement(period, query)?),
        };
        Ok(Results {
            revision: self.revision.clone(),
            period_id: period.id.clone(),
            period_name: period.name.clone(),
            warning: (report.result_state == "stale").then_some(STALE),
            result_state: report.result_state,
            status: report.status,
            timed_out: report.timed_out,
            complete: !partial,
            content,
        })
    }

    fn summary(
        &self,
        index: &PeriodIndex<'_>,
        report: &Report,
        partial: bool,
        query: &ResultQuery,
    ) -> Result<Summary> {
        let mut fulfilled = BTreeMap::new();
        let mut without = 0;
        for allocation in &report.allocations {
            match allocation.priority {
                Some(priority) => *fulfilled.entry(priority).or_default() += 1,
                None => without += 1,
            }
        }
        let known = &report.statistics;
        let statistics = ResultStatistics {
            students: known.students,
            students_without_fulfilled_wish: known.students_without_fulfilled_wish,
            students_without_wishes: known.students_without_valid_wishes,
            students_with_wishes_but_none_fulfilled: known
                .students_with_valid_wishes_but_none_fulfilled,
            fulfilled_by_priority: fulfilled,
            seats_without_wish: without,
            total_score: report.value.total_score.clone(),
            average_period_score: known.average_score.clone(),
            lowest_period_score: known.lowest_score.clone(),
            period_scores: known.score_histogram.clone(),
        };
        let entry = |list: &CourseList| offer_use(index, report, list);
        let rows = report.course_lists.iter().collect();
        let offers = self.page(rows, query, query.cursor.as_deref(), query.limit, entry)?;
        Ok(Summary {
            statistics: (!partial).then_some(statistics),
            offers,
        })
    }

    fn course_members(
        &self,
        index: &PeriodIndex<'_>,
        report: &Report,
        query: &ResultQuery,
    ) -> Result<Page<CourseMembers>> {
        let filter = Filter::new(index, query)?;
        let lists = report.course_lists.iter();
        let lists = lists.filter(|list| {
            query.weekday.is_none_or(|day| day == list.weekday)
                && query
                    .offer_id
                    .as_deref()
                    .is_none_or(|id| id == list.offer_id)
        });
        let mut rows = vec![];
        for list in lists {
            let students = list.students.iter().filter(|s| filter.wants(&s.student_id));
            let mut students: Vec<_> = students
                .filter_map(|p| Some((*index.students.get(p.student_id.as_str())?, p)))
                .collect();
            students.sort_by_key(|(student, _)| student_sort_key(student));
            if list.students.is_empty() && filter.everyone() {
                rows.push((list, None));
            }
            rows.extend(students.into_iter().map(|student| (list, Some(student))));
        }
        let mut current = None;
        let (cursor, limit) = (query.cursor.as_deref(), query.limit);
        let page = self.page(rows, query, cursor, limit, |(list, row)| {
            // Each page names an offer once, with its first student.
            let offer = list.offer_id.as_str();
            let course = (current.replace(offer) != Some(offer)).then(|| CourseMembers {
                offer: offer_use(index, report, list),
                leader: list.leader.clone(),
                students: vec![],
            });
            let member = row.map(|(student, place)| Member {
                student: StudentName::new(student),
                grade: index.grade(&student.id),
                home_group: filter.home_group(&student.id),
                priority: place.priority,
            });
            (course, member)
        })?;
        let mut courses: Vec<CourseMembers> = vec![];
        for (course, member) in page.items {
            courses.extend(course);
            if let Some(course) = courses.last_mut() {
                course.students.extend(member);
            }
        }
        Ok(Page {
            total: page.total,
            next_cursor: page.next_cursor,
            items: courses,
        })
    }

    fn student_results(
        &self,
        index: &PeriodIndex<'_>,
        report: &Report,
        query: &ResultQuery,
    ) -> Result<Page<StudentResult>> {
        let filter = Filter::new(index, query)?;
        let lists = report.student_lists.iter().filter(|list| {
            filter.wants(&list.student_id)
                && (query.only_without_fulfilled_wish != Some(true)
                    || list.period_score.is_some() && list.fulfilled_wishes == 0)
        });
        let mut rows: Vec<_> = lists
            .filter_map(|list| Some((*index.students.get(list.student_id.as_str())?, list)))
            .collect();
        rows.sort_by_key(|(student, _)| student_sort_key(student));
        let entry = |(student, list): (&Student, &StudentList)| {
            let seats = list.allocations.iter();
            let seats = seats.filter(|a| query.weekday.is_none_or(|day| day == a.weekday));
            let seats = seats.map(|a| Seat {
                weekday: a.weekday,
                offer_id: a.allocation.offer_id.clone(),
                course_name: a.course_name.clone(),
                variant: a.variant.clone(),
                priority: a.allocation.priority,
                score: a.allocation.score.clone(),
            });
            StudentResult {
                student: StudentName::new(student),
                grade: index.grade(&student.id),
                home_group: filter.home_group(&student.id),
                period_score: list.period_score.clone(),
                fulfilled_wishes: list.fulfilled_wishes,
                allocations: seats.collect(),
            }
        };
        self.page(rows, query, query.cursor.as_deref(), query.limit, entry)
    }

    fn run_details(
        &self,
        index: &PeriodIndex<'_>,
        report: &Report,
        query: &ResultQuery,
    ) -> Result<RunDetails> {
        let history = report.history.iter();
        let history = history.filter(|h| {
            query
                .student_id
                .as_ref()
                .is_none_or(|id| *id == h.student_id)
        });
        let mut rows: Vec<_> = history
            .filter_map(|h| Some((*index.students.get(h.student_id.as_str())?, h)))
            .collect();
        rows.sort_by_key(|(student, _)| student_sort_key(student));
        let entry = |(student, history): (&Student, &AllocationHistory)| HistoryEntry {
            student: StudentName::new(student),
            mean: history.mean.clone(),
            weight: history.weight.clone(),
        };
        let history = self.page(rows, query, query.cursor.as_deref(), query.limit, entry)?;
        let run = &report.allocation_run;
        Ok(RunDetails {
            objective_policy: run.objective_policy.clone(),
            max_wishes: run.max_wishes,
            scores: run.scores.clone(),
            proven_stages: report.proven_stages.clone(),
            stage_statuses: report.stage_statuses.clone(),
            weighted_fairness: report.value.weighted_fairness.clone(),
            history,
        })
    }
}

impl Reader {
    fn replacement(&self, period: &Period, query: &ResultQuery) -> Result<ReplacementPreview> {
        let students = &self.input().students;
        let deleted = self.snapshot.students_only_in_run(&period.id);
        let deleted: HashSet<_> = deleted.iter().map(String::as_str).collect();
        let deleted = students.iter().filter(|s| deleted.contains(s.id.as_str()));
        let mut deleted: Vec<_> = deleted.collect();
        deleted.sort_by_key(|s| student_sort_key(s));
        let cursor = query.cursor.as_deref();
        Ok(ReplacementPreview {
            allocations: self.snapshot.allocations_in(&period.id),
            deleted_students: deleted.len(),
            later_results: self.snapshot.later_results(period),
            students: self.page(deleted, query, cursor, query.limit, StudentName::new)?,
        })
    }
}

/// A filter that has no effect in this view would pass for an answer to another question.
fn check_filters(query: &ResultQuery) -> Result<()> {
    use ResultView::*;
    let fields: [(&str, bool, &[ResultView]); 6] = [
        (
            "weekday",
            query.weekday.is_some(),
            &[CourseLists, StudentLists],
        ),
        ("offer_id", query.offer_id.is_some(), &[CourseLists]),
        (
            "student_id",
            query.student_id.is_some(),
            &[CourseLists, StudentLists, RunDetails],
        ),
        (
            "home_group",
            query.home_group.is_some(),
            &[CourseLists, StudentLists],
        ),
        (
            "only_without_fulfilled_wish",
            query.only_without_fulfilled_wish == Some(true),
            &[StudentLists],
        ),
        (
            "include_home_group",
            query.include_home_group == Some(true),
            &[CourseLists, StudentLists],
        ),
    ];
    for (field, given, views) in fields {
        if given && !views.contains(&query.view) {
            let message = format!("{field} gilt nicht für diese Ansicht.");
            return Err(Error::new("invalid", &message).at(field).into());
        }
    }
    Ok(())
}

fn offer_use(index: &PeriodIndex<'_>, report: &Report, list: &CourseList) -> OfferUse {
    let limit = index.conditions(&list.offer_id).max_participants;
    let stale = report.result_state == "stale";
    OfferUse {
        offer_id: list.offer_id.clone(),
        weekday: list.weekday,
        course_name: list.course_name.clone(),
        variant: list.variant.clone(),
        allocated: list.students.len(),
        max_participants: limit.filter(|_| !stale),
        current_max_participants: limit.filter(|_| stale),
    }
}

/// Which students a list shows, and whether it names their home group.
struct Filter<'a> {
    student: Option<&'a str>,
    group: Option<&'a str>,
    groups: HashMap<&'a str, &'a str>,
    shown: bool,
}

impl<'a> Filter<'a> {
    fn new(index: &PeriodIndex<'a>, query: &'a ResultQuery) -> Result<Self> {
        let groups = index
            .years
            .iter()
            .map(|(id, y)| (*id, y.home_group.as_str()));
        let groups: HashMap<_, _> = groups.collect();
        let known = groups.values().copied().collect();
        let group = query.home_group.as_deref();
        let group = group.map(|g| find_home_group(&known, g)).transpose()?;
        Ok(Self {
            student: query.student_id.as_deref(),
            group,
            groups,
            shown: query.include_home_group == Some(true),
        })
    }

    fn everyone(&self) -> bool {
        self.student.is_none() && self.group.is_none()
    }

    fn wants(&self, student: &str) -> bool {
        let group = || self.groups.get(student).map_or("", |g| *g);
        self.student.is_none_or(|id| id == student)
            && self.group.is_none_or(|wanted| group() == wanted)
    }

    fn home_group(&self, student: &str) -> Option<String> {
        let group = || self.groups.get(student).map_or("", |g| *g).to_owned();
        self.shown.then(group)
    }
}
