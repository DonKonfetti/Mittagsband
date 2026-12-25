//! Stored wishes and the offers a student may wish for.
use super::{Page, PeriodIndex, Reader, StudentName, missing};
use crate::validation::Eligibility;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct WishQuery {
    /// Kennung der Periode aus get_overview.
    pub period_id: String,
    /// Nur Wünsche dieses Schülers.
    pub student_id: Option<String>,
    /// Nur Wünsche an diesem Wochentag: 1 = Montag bis 7 = Sonntag.
    #[cfg_attr(feature = "schema", schemars(range(min = 1, max = 7)))]
    pub weekday: Option<i64>,
    /// Nur Wünsche für dieses Angebot aus list_courses.
    pub offer_id: Option<String>,
    /// Wunschlisten je Seite, 1 bis 200; ohne Angabe 50.
    #[serde(skip_serializing)]
    #[cfg_attr(feature = "schema", schemars(range(min = 1, max = 200)))]
    pub limit: Option<usize>,
    /// `next_cursor` der vorherigen Seite bei sonst gleicher Abfrage.
    #[serde(skip_serializing)]
    pub cursor: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct WishLists {
    pub revision: String,
    pub period_id: String,
    pub max_wishes: i64,
    #[serde(flatten)]
    pub page: Page<WishList>,
}

/// Wishes of one student for one day, highest first.
#[derive(Clone, Debug, Serialize)]
pub struct WishList {
    #[serde(flatten)]
    pub student: StudentName,
    pub weekday: i64,
    pub wishes: Vec<WishEntry>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WishEntry {
    pub priority: i64,
    pub offer_id: String,
    pub course_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub variant: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct WishOptionQuery {
    /// Kennung des Schülers aus find_students.
    pub student_id: String,
    /// Kennung der Periode aus get_overview. Der Schüler muss an ihr teilnehmen.
    pub period_id: String,
    /// Nur dieser Wochentag: 1 = Montag bis 7 = Sonntag; ohne Angabe alle Tage der Periode.
    #[cfg_attr(feature = "schema", schemars(range(min = 1, max = 7)))]
    pub weekday: Option<i64>,
    /// Angebote je Seite, 1 bis 200; ohne Angabe 50. Ein Tag ohne Angebote zählt wie eines.
    #[serde(skip_serializing)]
    #[cfg_attr(feature = "schema", schemars(range(min = 1, max = 200)))]
    pub limit: Option<usize>,
    /// `next_cursor` der vorherigen Seite bei sonst gleicher Abfrage.
    #[serde(skip_serializing)]
    pub cursor: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct WishOptionList {
    pub revision: String,
    pub period_id: String,
    #[serde(flatten)]
    pub student: StudentName,
    pub grade: Option<i64>,
    pub max_wishes: i64,
    #[serde(flatten)]
    pub page: Page<DayOptions>,
}

/// Offers of a day. A page can end within a day; the next one repeats the wishes.
#[derive(Clone, Debug, Serialize)]
pub struct DayOptions {
    pub weekday: i64,
    pub wishes: Vec<WishEntry>,
    pub offers: Vec<OfferOption>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct OfferOption {
    pub offer_id: String,
    pub course_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub variant: String,
    pub eligible: bool,
    /// Why the student may not take part.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// Limits the allocation, not the wishes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_participants: Option<i64>,
}

impl Reader {
    pub fn wishes(&self, query: &WishQuery) -> Result<WishLists> {
        self.start(query, query.cursor.as_deref())?;
        let period = self.period(&query.period_id)?;
        let index = PeriodIndex::new(self.input(), period);
        index.check_weekday(query.weekday)?;
        if let Some(id) = &query.student_id {
            self.participant(&index, id)?;
        }
        if let Some(id) = &query.offer_id
            && !index.offers.contains_key(id.as_str())
        {
            return Err(missing(
                "Angebot in dieser Periode nicht gefunden.",
                "offer_id",
            ));
        }
        let lists = self.wish_lists(&index, |student, weekday, offer| {
            query.student_id.as_deref().is_none_or(|id| id == student)
                && query.weekday.is_none_or(|day| day == weekday)
                && query.offer_id.as_deref().is_none_or(|id| id == offer)
        });
        let mut rows: Vec<_> = lists
            .into_iter()
            .filter_map(|((student, weekday), wishes)| {
                Some((*index.students.get(student)?, weekday, wishes))
            })
            .collect();
        rows.sort_by_key(|(student, weekday, _)| {
            (crate::model::student_sort_key(student), *weekday)
        });
        let entry = |(student, weekday, wishes)| WishList {
            student: StudentName::new(student),
            weekday,
            wishes,
        };
        let page = self.page(rows, query, query.cursor.as_deref(), query.limit, entry)?;
        Ok(WishLists {
            revision: self.revision.clone(),
            period_id: period.id.clone(),
            max_wishes: period.max_wishes,
            page,
        })
    }

    pub fn wish_options(&self, query: &WishOptionQuery) -> Result<WishOptionList> {
        self.start(query, query.cursor.as_deref())?;
        let input = self.input();
        let period = self.period(&query.period_id)?;
        let index = PeriodIndex::new(input, period);
        index.check_weekday(query.weekday)?;
        let student = self.participant(&index, &query.student_id)?;
        let wishes = self.wish_lists(&index, |id, _, _| id == student.id);
        let eligibility = Eligibility::new(input);
        let mut rows = vec![];
        for weekday in index.sorted_weekdays() {
            if query.weekday.is_some_and(|wanted| wanted != weekday) {
                continue;
            }
            let offers = index
                .offers
                .values()
                .filter(|o| index.weekday(o) == weekday);
            let offers = offers.map(|offer| {
                let reason = eligibility.reason(&student.id, offer);
                OfferOption {
                    offer_id: offer.id.clone(),
                    course_name: index.course_name(offer),
                    variant: offer.variant.clone(),
                    eligible: reason.is_empty(),
                    reason,
                    max_participants: index.conditions(&offer.id).max_participants,
                }
            });
            let mut offers: Vec<_> = offers.collect();
            // What the student may choose comes first.
            offers.sort_by(|a, b| {
                let key = |o: &OfferOption| (!o.eligible, o.course_name.to_lowercase());
                (key(a), &a.variant, &a.offer_id).cmp(&(key(b), &b.variant, &b.offer_id))
            });
            if offers.is_empty() {
                rows.push((weekday, None));
            }
            rows.extend(offers.into_iter().map(|offer| (weekday, Some(offer))));
        }
        let mut current = None;
        let entry = |(weekday, offer): (i64, Option<OfferOption>)| {
            let day = (current.replace(weekday) != Some(weekday)).then(|| DayOptions {
                weekday,
                wishes: wishes
                    .get(&(student.id.as_str(), weekday))
                    .cloned()
                    .unwrap_or_default(),
                offers: vec![],
            });
            (day, offer)
        };
        let page = self.page(rows, query, query.cursor.as_deref(), query.limit, entry)?;
        let mut days: Vec<DayOptions> = vec![];
        for (day, offer) in page.items {
            days.extend(day);
            if let Some(day) = days.last_mut() {
                day.offers.extend(offer);
            }
        }
        Ok(WishOptionList {
            revision: self.revision.clone(),
            period_id: period.id.clone(),
            student: StudentName::new(student),
            grade: index.grade(&student.id),
            max_wishes: period.max_wishes,
            page: Page {
                total: page.total,
                next_cursor: page.next_cursor,
                items: days,
            },
        })
    }

    pub(super) fn participant(
        &self,
        index: &PeriodIndex<'_>,
        id: &str,
    ) -> Result<&crate::model::Student> {
        let student = self.student(id)?;
        let mut records = self.input().participations.iter();
        if records.any(|p| p.student_id == id && p.period_id == index.period.id) {
            Ok(student)
        } else {
            let message = "Der Schüler nimmt an dieser Periode nicht teil.";
            Err(missing(message, "student_id"))
        }
    }

    /// Matching wishes by student and weekday.
    fn wish_lists<'a>(
        &'a self,
        index: &PeriodIndex<'a>,
        wanted: impl Fn(&str, i64, &str) -> bool,
    ) -> BTreeMap<(&'a str, i64), Vec<WishEntry>> {
        let mut lists = BTreeMap::<_, Vec<_>>::new();
        for wish in &self.input().wishes {
            let Some(offer) = index.offers.get(wish.offer_id.as_str()) else {
                continue;
            };
            let weekday = index.weekday(offer);
            if wanted(&wish.student_id, weekday, &wish.offer_id) {
                let list = lists
                    .entry((wish.student_id.as_str(), weekday))
                    .or_default();
                list.push(WishEntry {
                    priority: wish.priority,
                    offer_id: wish.offer_id.clone(),
                    course_name: index.course_name(offer),
                    variant: offer.variant.clone(),
                });
            }
        }
        for list in lists.values_mut() {
            list.sort_by_key(|wish| wish.priority);
        }
        lists
    }
}
