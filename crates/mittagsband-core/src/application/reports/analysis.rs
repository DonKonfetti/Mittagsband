//! Whether everyone finds a permitted seat on every day. Numbers and grades come first; the
//! students of a bottleneck are named only on request.
use super::{PAGE_BYTES, Page, PeriodIndex, Reader, StudentName};
use crate::{
    application::{Error, analyze_snapshot},
    context::Context,
    feasibility::{Diagnostic, InfeasibleError},
    model::{Student, student_sort_key},
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Offers of a bottleneck in the summary. Usually there are only a few.
const SHOWN: usize = 10;
/// Long names must not make the summary too large either; all bottlenecks share this many bytes.
const SHOWN_BYTES: usize = PAGE_BYTES / 2;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct AnalysisQuery {
    /// Kennung der Periode aus get_overview.
    pub period_id: String,
    /// Zusätzlich die Schüler des Engpasses an diesem Wochentag nennen (1 = Montag bis 7 = Sonntag). Nur anfordern, wenn nach Namen gefragt ist.
    #[cfg_attr(feature = "schema", schemars(range(min = 1, max = 7)))]
    pub students_on_weekday: Option<i64>,
    /// Alle Angebote des Engpasses an diesem Wochentag seitenweise nennen. Nur nötig, wenn offers_total größer ist als die Liste offers. Nicht zusammen mit `students_on_weekday`.
    #[cfg_attr(feature = "schema", schemars(range(min = 1, max = 7)))]
    pub offers_on_weekday: Option<i64>,
    /// Schüler oder Angebote je Seite, 1 bis 200; ohne Angabe 50.
    #[serde(skip_serializing)]
    #[cfg_attr(feature = "schema", schemars(range(min = 1, max = 200)))]
    pub limit: Option<usize>,
    /// `next_cursor` der vorherigen Seite bei sonst gleicher Abfrage.
    #[serde(skip_serializing)]
    pub cursor: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Analysis {
    pub revision: String,
    pub period_id: String,
    pub period_name: String,
    /// Proven: everyone can get a permitted seat on every day.
    pub feasible: bool,
    pub days: Vec<DayAnalysis>,
    pub bottlenecks: Vec<Bottleneck>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bottleneck_students: Option<Page<AffectedStudent>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bottleneck_offers: Option<Page<BottleneckOffer>>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DayAnalysis {
    pub weekday: i64,
    pub participants: usize,
    /// How many of them can get a permitted seat at the same time.
    pub assignable: usize,
}

/// Students that only fit into offers which together have too few seats.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Bottleneck {
    pub weekday: i64,
    pub missing_seats: usize,
    pub affected_students: usize,
    pub available_seats: usize,
    pub affected_by_grade: BTreeMap<i64, usize>,
    /// The only offers open to these students; `offers` names just the first ones, and none if the
    /// query asks for a page of details.
    pub offers_total: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub offers: Vec<BottleneckOffer>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BottleneckOffer {
    pub offer_id: String,
    pub course_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub variant: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_participants: Option<i64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AffectedStudent {
    #[serde(flatten)]
    pub student: StudentName,
    pub grade: Option<i64>,
}

impl Reader {
    /// A proven bottleneck is an answer, not an error.
    pub fn analyze(&self, ctx: &Context, query: &AnalysisQuery) -> Result<Analysis> {
        self.start(query, query.cursor.as_deref())?;
        let period = self.period(&query.period_id)?;
        let index = PeriodIndex::new(self.input(), period);
        index.check_weekday(query.students_on_weekday)?;
        index.check_weekday(query.offers_on_weekday)?;
        let day = match (query.students_on_weekday, query.offers_on_weekday) {
            (Some(_), Some(_)) => {
                let message = "Bitte Schüler und Angebote getrennt abfragen.";
                return Err(Error::new("invalid", message)
                    .at("offers_on_weekday")
                    .into());
            }
            (None, None) if query.cursor.is_some() || query.limit.is_some() => {
                let message = "limit und cursor gelten hier nur zusammen mit students_on_weekday oder offers_on_weekday.";
                return Err(Error::new("invalid", message)
                    .at("students_on_weekday")
                    .into());
            }
            (students, offers) => students.or(offers),
        };
        let report = analyze_snapshot(ctx, &self.snapshot, &period.id);
        let report = report.or_else(|error| match error.downcast::<InfeasibleError>() {
            Ok(infeasible) => Ok(infeasible.report),
            Err(error) => Err(error),
        })?;
        let mut found = report.diagnostics.iter();
        let found = found.find(|d| index.weekdays.get(d.day_id.as_str()).copied() == day);
        let students = query.students_on_weekday;
        let students = students.map(|_| self.affected(&index, found, query));
        let offers = query.offers_on_weekday.map(|_| {
            let rows = found.map(|d| offers(&index, d)).unwrap_or_default();
            self.page(rows, query, query.cursor.as_deref(), query.limit, |o| o)
        });
        let mut room = if day.is_none() { SHOWN_BYTES } else { 0 };
        let bottlenecks = report.diagnostics.iter();
        let bottlenecks = bottlenecks.map(|d| bottleneck(&index, d, &mut room));
        let bottlenecks = bottlenecks.collect::<Result<_>>()?;
        let days = report.days.iter().map(|day| DayAnalysis {
            weekday: day.weekday,
            participants: day.students,
            assignable: day.assigned,
        });
        Ok(Analysis {
            revision: self.revision.clone(),
            period_id: period.id.clone(),
            period_name: period.name.clone(),
            feasible: report.feasible,
            days: days.collect(),
            bottlenecks,
            bottleneck_students: students.transpose()?,
            bottleneck_offers: offers.transpose()?,
        })
    }

    fn affected(
        &self,
        index: &PeriodIndex<'_>,
        diagnostic: Option<&Diagnostic>,
        query: &AnalysisQuery,
    ) -> Result<Page<AffectedStudent>> {
        let ids = diagnostic.into_iter().flat_map(|d| &d.student_ids);
        let students = ids.filter_map(|id| index.students.get(id.as_str()).copied());
        let mut students: Vec<_> = students.collect();
        students.sort_by_key(|s| student_sort_key(s));
        let entry = |student: &Student| AffectedStudent {
            student: StudentName::new(student),
            grade: index.grade(&student.id),
        };
        self.page(students, query, query.cursor.as_deref(), query.limit, entry)
    }
}

/// `room` is what remains for the names of offers.
fn bottleneck(
    index: &PeriodIndex<'_>,
    diagnostic: &Diagnostic,
    room: &mut usize,
) -> Result<Bottleneck> {
    let mut grades = BTreeMap::new();
    for grade in diagnostic
        .student_ids
        .iter()
        .filter_map(|id| index.grade(id))
    {
        *grades.entry(grade).or_default() += 1;
    }
    let all = offers(index, diagnostic);
    let offers_total = all.len();
    let mut offers = vec![];
    for offer in all.into_iter().take(SHOWN) {
        let size = serde_json::to_string(&offer)?.len();
        if size > *room {
            *room = 0;
            break;
        }
        *room -= size;
        offers.push(offer);
    }
    Ok(Bottleneck {
        weekday: index
            .weekdays
            .get(diagnostic.day_id.as_str())
            .copied()
            .unwrap_or(0),
        missing_seats: diagnostic.missing_seats,
        affected_students: diagnostic.required_seats,
        available_seats: diagnostic.available_seats,
        affected_by_grade: grades,
        offers_total,
        offers,
    })
}

/// The only offers open to the students of a bottleneck.
fn offers(index: &PeriodIndex<'_>, diagnostic: &Diagnostic) -> Vec<BottleneckOffer> {
    let offers = diagnostic.offer_ids.iter();
    let offers = offers.filter_map(|id| index.offers.get(id.as_str()));
    let offers = offers.map(|offer| BottleneckOffer {
        offer_id: offer.id.clone(),
        course_name: index.course_name(offer),
        variant: offer.variant.clone(),
        max_participants: index.conditions(&offer.id).max_participants,
    });
    offers.collect()
}
