//! Compact answers to single questions about the plan, for readers that cannot take in all data
//! at once, such as agents. Long lists come in pages. Student names, home groups and attributes
//! appear only where the question needs them.
//!
//! With the feature `schema`, the comments on the fields of the queries become the descriptions
//! an agent reads. They are therefore written in German.
use super::{Error, Service, backup::explain_reading, revision};
use crate::{
    context::Context,
    domain::{self, Offer},
    model::{Condition, Dataset, Period, Student, StudentYear, student_sort_key},
    store::Snapshot,
};
use anyhow::Result;
use serde::Serialize;
use std::collections::HashMap;

mod analysis;
mod courses;
mod overview;
mod results;
mod students;
#[cfg(test)]
mod tests;
mod wishes;
pub use analysis::*;
pub use courses::*;
pub use overview::*;
pub use results::*;
pub use students::*;
pub use wishes::*;

/// Entries of a page if the query does not say otherwise.
pub const PAGE: usize = 50;
pub const MAX_PAGE: usize = 200;
/// A page also ends once its entries take up this many bytes as JSON. Claude Code shows a model
/// only the beginning of answers above roughly 50,000 characters.
const PAGE_BYTES: usize = 40_000;

/// One consistent state of the plan to answer questions from.
pub struct Reader {
    snapshot: Snapshot,
    revision: String,
}

impl Service {
    /// Read the current state. Each question should start with a new one.
    pub fn reader(&self, ctx: &Context) -> Result<Reader> {
        let snapshot = self.snapshot(ctx).map_err(explain_reading)?;
        let revision = revision(&snapshot)?;
        Ok(Reader { snapshot, revision })
    }
}

impl Reader {
    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    fn input(&self) -> &Dataset {
        &self.snapshot.input
    }

    fn period(&self, id: &str) -> Result<&Period> {
        let period = self.input().periods.iter().find(|p| p.id == id);
        period.ok_or_else(|| missing("Periode nicht gefunden.", "period_id"))
    }

    fn student(&self, id: &str) -> Result<&Student> {
        let student = self.input().students.iter().find(|s| s.id == id);
        student.ok_or_else(|| missing("Schüler nicht gefunden.", "student_id"))
    }

    /// Cut one page out of `rows` and turn it into entries. The cursor is bound to the query and to
    /// the data, because otherwise a page could skip or repeat entries without notice.
    fn page<T, U: Serialize>(
        &self,
        rows: Vec<T>,
        query: &impl Serialize,
        cursor: Option<&str>,
        limit: Option<usize>,
        entry: impl FnMut(T) -> U,
    ) -> Result<Page<U>> {
        let limit = limit.unwrap_or(PAGE);
        if !(1..=MAX_PAGE).contains(&limit) {
            let message = format!("Möglich sind 1 bis {MAX_PAGE} Einträge je Seite.");
            return Err(Error::new("invalid", &message).at("limit").into());
        }
        let origin = fingerprint(&(&self.revision, query))?;
        let start = match cursor {
            None => 0,
            Some(cursor) => {
                let (start, bound) = cursor
                    .split_once('-')
                    .and_then(|(start, bound)| Some((start.parse::<usize>().ok()?, bound)))
                    .ok_or_else(|| {
                        Error::new("invalid", "Der Cursor ist unbekannt.").at("cursor")
                    })?;
                if bound != origin {
                    let message = "Der Cursor gehört zu einer anderen Abfrage, oder die Planung wurde inzwischen geändert. Bitte ohne Cursor neu beginnen.";
                    return Err(Error::new("conflict", message).at("cursor").into());
                }
                start
            }
        };
        let total = rows.len();
        let mut items = vec![];
        let mut size = 0;
        for item in rows.into_iter().skip(start).take(limit).map(entry) {
            size += serde_json::to_string(&item)?.len();
            // Even an entry that is too large by itself has to appear on some page.
            if size > PAGE_BYTES && !items.is_empty() {
                break;
            }
            items.push(item);
        }
        let end = start.saturating_add(items.len());
        Ok(Page {
            total,
            next_cursor: (end < total).then(|| format!("{end}-{origin}")),
            items,
        })
    }
}

fn fingerprint(value: &impl Serialize) -> Result<String> {
    use sha2::{Digest, Sha256};
    let digest = format!("{:x}", Sha256::digest(domain::canonical_json(value)?));
    Ok(digest[..12].into())
}

fn missing(message: &str, field: &str) -> anyhow::Error {
    Error::new("not_found", message).at(field).into()
}

/// Part of a long list. `total` counts all entries that match the query.
#[derive(Clone, Debug, Serialize)]
pub struct Page<T> {
    pub total: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
    pub items: Vec<T>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StudentName {
    pub student_id: String,
    pub first_name: String,
    pub last_name: String,
}

impl StudentName {
    fn new(student: &Student) -> Self {
        Self {
            student_id: student.id.clone(),
            first_name: student.first_name.clone(),
            last_name: student.last_name.clone(),
        }
    }
}

/// Finds the records of one period without searching the lists again and again.
struct PeriodIndex<'a> {
    input: &'a Dataset,
    period: &'a Period,
    /// Weekday by day ID.
    weekdays: HashMap<&'a str, i64>,
    students: HashMap<&'a str, &'a Student>,
    years: HashMap<&'a str, &'a StudentYear>,
    courses: HashMap<&'a str, &'a domain::Course>,
    offers: HashMap<&'a str, &'a Offer>,
    conditions: HashMap<&'a str, super::Conditions>,
}

impl<'a> PeriodIndex<'a> {
    fn new(input: &'a Dataset, period: &'a Period) -> Self {
        let days = input.days.iter().filter(|d| d.period_id == period.id);
        let weekdays: HashMap<_, _> = days.map(|d| (d.id.as_str(), d.weekday)).collect();
        let years = (input.student_years.iter()).filter(|y| y.start_year == period.start_year);
        let offers = input.offers.iter();
        let offers = offers.filter(|o| weekdays.contains_key(o.day_id.as_str()));
        let offers: HashMap<_, _> = offers.map(|o| (o.id.as_str(), o)).collect();
        let mut conditions = HashMap::<_, super::Conditions>::new();
        for restriction in &input.restrictions {
            let id = restriction.offer_id.as_str();
            if offers.contains_key(id) {
                let offer = conditions.entry(id).or_default();
                offer.add(&restriction.condition);
            }
        }
        Self {
            input,
            period,
            years: years.map(|y| (y.student_id.as_str(), y)).collect(),
            students: input.students.iter().map(|s| (s.id.as_str(), s)).collect(),
            courses: input.courses.iter().map(|c| (c.id.as_str(), c)).collect(),
            weekdays,
            offers,
            conditions,
        }
    }

    /// In alphabetical order.
    fn participants(&self) -> Vec<&'a Student> {
        let records = self.input.participations.iter();
        let records = records.filter(|p| p.period_id == self.period.id);
        let mut students: Vec<_> = records
            .filter_map(|p| self.students.get(p.student_id.as_str()).copied())
            .collect();
        students.sort_by_key(|s| student_sort_key(s));
        students
    }

    fn sorted_weekdays(&self) -> Vec<i64> {
        let mut weekdays: Vec<_> = self.weekdays.values().copied().collect();
        weekdays.sort_unstable();
        weekdays
    }

    /// Reject a weekday on which nothing takes place.
    fn check_weekday(&self, weekday: Option<i64>) -> Result<()> {
        match weekday {
            Some(day) if !self.weekdays.values().any(|d| *d == day) => Err(missing(
                "An diesem Wochentag findet in der Periode nichts statt.",
                "weekday",
            )),
            _ => Ok(()),
        }
    }

    fn weekday(&self, offer: &Offer) -> i64 {
        self.weekdays
            .get(offer.day_id.as_str())
            .copied()
            .unwrap_or(0)
    }

    fn conditions(&self, offer: &str) -> super::Conditions {
        self.conditions.get(offer).cloned().unwrap_or_default()
    }

    fn course_name(&self, offer: &Offer) -> String {
        let course = self.courses.get(offer.course_id.as_str());
        course.map(|c| c.name.clone()).unwrap_or_default()
    }

    fn grade(&self, student: &str) -> Option<i64> {
        self.years.get(student).map(|y| y.grade)
    }
}

impl super::Conditions {
    /// Take over a stored condition; the opposite of applying the short form.
    fn add(&mut self, condition: &Condition) {
        match condition {
            Condition::MaxParticipants { value } => self.max_participants = Some(*value),
            Condition::Grades { value } => self.grades = Some(value.clone()),
            Condition::Genders { value } => self.genders = Some(value.clone()),
            Condition::Attribute { attribute, value } => {
                self.attributes.insert(attribute.clone(), value.clone());
            }
        }
    }
}

fn is_false(value: &bool) -> bool {
    !value
}
