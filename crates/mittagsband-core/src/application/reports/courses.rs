//! Courses of a period with their offers, seats and demand.
use super::{Page, PeriodIndex, Reader, missing};
use crate::{application::Conditions, domain::Course};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CourseQuery {
    /// Kennung der Periode aus get_overview.
    pub period_id: String,
    /// Nur dieser Kurs.
    pub course_id: Option<String>,
    /// Nur Angebote an diesem Wochentag: 1 = Montag bis 7 = Sonntag.
    #[cfg_attr(feature = "schema", schemars(range(min = 1, max = 7)))]
    pub weekday: Option<i64>,
    /// true: auch Kurse aufführen, die es gibt, die hier aber nicht angeboten werden.
    pub include_not_offered: Option<bool>,
    /// Kurse je Seite, 1 bis 200; ohne Angabe 50.
    #[serde(skip_serializing)]
    #[cfg_attr(feature = "schema", schemars(range(min = 1, max = 200)))]
    pub limit: Option<usize>,
    /// `next_cursor` der vorherigen Seite bei sonst gleicher Abfrage.
    #[serde(skip_serializing)]
    pub cursor: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CourseOverview {
    pub revision: String,
    pub period_id: String,
    pub period_name: String,
    pub days: Vec<DayDemand>,
    #[serde(flatten)]
    pub page: Page<CourseEntry>,
}

/// Every participant needs a seat on every day, with or without a wish.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DayDemand {
    pub weekday: i64,
    pub participants: usize,
    pub participants_without_wishes: usize,
    pub offers: usize,
    /// Sum over all offers; missing if one of them has no limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seats: Option<i64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CourseEntry {
    pub course_id: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub leader: String,
    /// Further IDs of the same course from import files.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    pub offers: Vec<OfferEntry>,
}

#[derive(Clone, Debug, Serialize)]
pub struct OfferEntry {
    pub offer_id: String,
    pub weekday: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub variant: String,
    pub conditions: Conditions,
    /// Number of wishes with priority 1, 2 and so on.
    pub wishes_by_priority: Vec<usize>,
}

impl Reader {
    pub fn list_courses(&self, query: &CourseQuery) -> Result<CourseOverview> {
        self.start(query, query.cursor.as_deref())?;
        let input = self.input();
        let period = self.period(&query.period_id)?;
        let index = PeriodIndex::new(input, period);
        index.check_weekday(query.weekday)?;
        let wanted = |weekday: i64| query.weekday.is_none_or(|day| day == weekday);

        let priorities = usize::try_from(period.max_wishes).unwrap_or(0);
        let mut demand = HashMap::<_, Vec<usize>>::new();
        let mut wishing = HashMap::<_, HashSet<_>>::new();
        for wish in &input.wishes {
            let Some(weekday) = index.weekdays.get(wish.day_id.as_str()) else {
                continue;
            };
            let students = wishing.entry(*weekday).or_default();
            students.insert(wish.student_id.as_str());
            let counts = demand.entry(wish.offer_id.as_str());
            let counts = counts.or_insert_with(|| vec![0; priorities]);
            let position = usize::try_from(wish.priority - 1).ok();
            if let Some(count) = position.and_then(|i| counts.get_mut(i)) {
                *count += 1;
            }
        }

        let mut offers = HashMap::<_, Vec<_>>::new();
        for offer in index.offers.values().filter(|o| wanted(index.weekday(o))) {
            let entry = OfferEntry {
                offer_id: offer.id.clone(),
                weekday: index.weekday(offer),
                variant: offer.variant.clone(),
                conditions: index.conditions(&offer.id),
                wishes_by_priority: demand
                    .remove(offer.id.as_str())
                    .unwrap_or_else(|| vec![0; priorities]),
            };
            offers
                .entry(offer.course_id.as_str())
                .or_default()
                .push(entry);
        }
        let participants = index.participants().len();
        let days = index.sorted_weekdays().into_iter().filter(|d| wanted(*d));
        let days = days.map(|weekday| {
            let offers: Vec<_> = index
                .offers
                .values()
                .filter(|o| index.weekday(o) == weekday)
                .collect();
            let seats = offers
                .iter()
                .map(|o| index.conditions(&o.id).max_participants);
            DayDemand {
                weekday,
                participants,
                participants_without_wishes: participants
                    - wishing.get(&weekday).map_or(0, HashSet::len),
                offers: offers.len(),
                seats: seats.sum(),
            }
        });
        let days = days.collect();

        let all = query.include_not_offered == Some(true);
        let mut courses: Vec<&Course> = match &query.course_id {
            Some(id) => {
                let course = index.courses.get(id.as_str());
                vec![course.ok_or_else(|| missing("Kurs nicht gefunden.", "course_id"))?]
            }
            None => {
                let courses = input.courses.iter();
                courses
                    .filter(|c| all || offers.contains_key(c.id.as_str()))
                    .collect()
            }
        };
        courses.sort_by_key(|c| (c.name.to_lowercase(), &c.id));
        let entry = |course: &Course| {
            let mut offers = offers.remove(course.id.as_str()).unwrap_or_default();
            offers.sort_by(|a, b| {
                (a.weekday, &a.variant, &a.offer_id).cmp(&(b.weekday, &b.variant, &b.offer_id))
            });
            let aliases = input
                .course_aliases
                .iter()
                .filter(|a| a.course_id == course.id);
            CourseEntry {
                course_id: course.id.clone(),
                name: course.name.clone(),
                leader: course.leader.clone(),
                aliases: aliases.map(|a| a.id.clone()).collect(),
                offers,
            }
        };
        let page = self.page(courses, query, query.cursor.as_deref(), query.limit, entry)?;
        Ok(CourseOverview {
            revision: self.revision.clone(),
            period_id: period.id.clone(),
            period_name: period.name.clone(),
            days,
            page,
        })
    }
}
