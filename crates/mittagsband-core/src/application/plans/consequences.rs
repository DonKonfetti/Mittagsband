//! Every consequence of a change as a sentence with the IDs it is about. Whoever is asked for
//! consent can go through them. They name students, but only where one is affected.
use crate::{
    application::{
        Conditions, LeftOut, OperationReview, Review, Takeover,
        reports::{weekday_name, year_name},
    },
    domain::{
        Allocation, AllocationHistory, AllocationRun, Attributes, Course, Day, JsonValue, Offer,
        Score, from_json_value,
    },
    model::{Condition, Dataset, Period, Student, StudentStatus, StudentYear, Wish},
    store::{RejectedWish, RemovedValue, Snapshot},
    validation::short_id,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// In order of importance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    /// Stored data disappears.
    Lost,
    /// A wish of an import that cannot be used.
    Rejected,
    /// Proposed by an earlier year or period, but not taken over.
    LeftOut,
    /// A stored result does not fit any more.
    Stale,
    /// Something the user should know or decide.
    Notice,
    Changed,
    TakenOver,
    Created,
}

#[derive(Clone, Debug, Serialize)]
pub struct Consequence {
    pub effect: Effect,
    pub record: &'static str,
    pub text: String,
    #[serde(flatten)]
    pub ids: Ids,
    /// All conditions of a new or changed offer, also those that stay.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conditions: Option<Conditions>,
}

/// Only stored records have IDs that can be used; new ones have at most a provisional one.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Ids {
    #[serde(rename = "ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_year: Option<i16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub period_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub student_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub course_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offer_id: Option<String>,
}

/// A name inside a sentence: on one line and not endless.
pub(super) fn quoted(name: &str) -> String {
    const LONGEST: usize = 60;
    let name = crate::model::normalize_home_group(name);
    if name.chars().count() <= LONGEST {
        return format!("„{name}“");
    }
    let start: String = name.chars().take(LONGEST).collect();
    format!("„{start}…“")
}

/// A period in words. Many have the same name every year; their beginning tells them apart.
pub(super) fn period_name(period: &Period, known: [&Dataset; 2]) -> String {
    let name = quoted(&period.name);
    let mut periods = known.iter().flat_map(|input| &input.periods);
    if periods.any(|p| p.id != period.id && quoted(&p.name) == name) {
        format!("{name} (ab {})", period.start)
    } else {
        name
    }
}

/// Both texts from shortly before their first difference, because everything else looks the same.
fn excerpts(before: &str, after: &str) -> [String; 2] {
    const LEAD: usize = 15;
    const LONGEST: usize = 60;
    let same = before.chars().zip(after.chars());
    let start = same.take_while(|(a, b)| a == b).count();
    let start = start.saturating_sub(LEAD);
    [before, after].map(|text| {
        let mut rest = text.chars().skip(start);
        let part: String = rest.by_ref().take(LONGEST).collect();
        let lead = if start > 0 { "…" } else { "" };
        let tail = if rest.next().is_some() { "…" } else { "" };
        // Line breaks and unusual spaces can be the only difference.
        format!("{lead}{}{tail}", part.escape_debug())
    })
}

/// Where a change comes from. The reasons depend on it.
#[derive(Clone, Copy)]
pub(super) enum Origin<'a> {
    Operations(&'a OperationReview),
    Import,
    Backup,
}

pub(super) fn list(review: &Review, origin: Origin<'_>) -> Vec<Consequence> {
    let operations = match origin {
        Origin::Operations(operations) => Some(operations),
        Origin::Import | Origin::Backup => None,
    };
    let mut list = List {
        old: Index::new(&review.change.expected().input),
        next: Index::new(&review.snapshot().input),
        review,
        operations,
        restoring: matches!(origin, Origin::Backup),
        references: operations.map_or_else(HashMap::new, |o| {
            let created = o.created().iter();
            created
                .map(|(name, id)| (id.as_str(), name.as_str()))
                .collect()
        }),
        students: HashMap::new(),
        courses: HashMap::new(),
        offers: HashMap::new(),
        out: vec![],
    };
    list.collect_names();
    list.lost_records();
    list.lost_values();
    list.wishes();
    list.results();
    list.takeovers();
    list.notices();
    list.changed_records();
    list.new_records();
    // Stable, so the order within an effect stays.
    list.out.sort_by_key(|c| c.effect);
    list.out
}

struct Index<'a> {
    input: &'a Dataset,
    students: HashMap<&'a str, &'a Student>,
    years: HashMap<(i16, &'a str), &'a StudentYear>,
    periods: HashMap<&'a str, &'a Period>,
    days: HashMap<&'a str, &'a Day>,
    courses: HashMap<&'a str, &'a Course>,
    offers: HashMap<&'a str, &'a Offer>,
    participations: HashSet<(&'a str, &'a str)>,
    conditions: HashMap<&'a str, Conditions>,
}

impl<'a> Index<'a> {
    fn new(input: &'a Dataset) -> Self {
        let mut conditions = HashMap::<_, Conditions>::new();
        for restriction in &input.restrictions {
            let offer = conditions.entry(restriction.offer_id.as_str());
            offer.or_default().add(&restriction.condition);
        }
        let years = input.student_years.iter();
        let participations = input.participations.iter();
        Self {
            input,
            students: input.students.iter().map(|s| (s.id.as_str(), s)).collect(),
            years: years
                .map(|y| ((y.start_year, y.student_id.as_str()), y))
                .collect(),
            periods: input.periods.iter().map(|p| (p.id.as_str(), p)).collect(),
            days: input.days.iter().map(|d| (d.id.as_str(), d)).collect(),
            courses: input.courses.iter().map(|c| (c.id.as_str(), c)).collect(),
            offers: input.offers.iter().map(|o| (o.id.as_str(), o)).collect(),
            participations: participations
                .map(|p| (p.period_id.as_str(), p.student_id.as_str()))
                .collect(),
            conditions,
        }
    }

    fn period_of(&self, offer: &Offer) -> Option<&'a Period> {
        let day = self.days.get(offer.day_id.as_str())?;
        self.periods.get(day.period_id.as_str()).copied()
    }

    /// An offer together with its course.
    fn choice<'b>(&'b self, offer: &'b str) -> (&'b str, Option<&'b str>) {
        let course = self.offers.get(offer).map(|o| o.course_id.as_str());
        (offer, course)
    }

    fn course<'b>(&'b self, id: &'b str) -> &'b str {
        self.courses.get(id).map_or(id, |course| &course.name)
    }

    fn offer_label(&self, offer: &Offer) -> String {
        let course = self.course(&offer.course_id);
        let label = match offer.variant.as_str() {
            "" => course.into(),
            variant => format!("{course} ({variant})"),
        };
        crate::model::normalize_home_group(&label)
    }

    /// Everything one sees of an offer.
    fn offer_key(&self, offer: &Offer) -> (&'a str, i64, String) {
        let day = self.days.get(offer.day_id.as_str());
        let (period, weekday) = day.map_or(("", 0), |d| (d.period_id.as_str(), d.weekday));
        (period, weekday, self.offer_label(offer))
    }

    fn has_school_year(&self, year: i16) -> bool {
        self.input.school_years.iter().any(|y| y.start_year == year)
    }

    fn conditions(&self, offer: &str) -> Conditions {
        self.conditions.get(offer).cloned().unwrap_or_default()
    }

    /// Weekdays of a period in words.
    fn weekdays(&self, period: &str) -> String {
        let days = self.input.days.iter().filter(|d| d.period_id == period);
        let days: BTreeSet<_> = days.map(|d| d.weekday).collect();
        let days: Vec<_> = days.into_iter().map(weekday_name).collect();
        days.join(", ")
    }

    /// Wishes of each student for each day in order of priority.
    fn wish_lists(&self) -> BTreeMap<(&'a str, &'a str), Vec<&'a Wish>> {
        let mut lists = BTreeMap::<_, Vec<_>>::new();
        for wish in &self.input.wishes {
            let list = lists.entry((wish.day_id.as_str(), wish.student_id.as_str()));
            list.or_default().push(wish);
        }
        for list in lists.values_mut() {
            list.sort_by_key(|w| w.priority);
        }
        lists
    }
}

struct List<'a> {
    old: Index<'a>,
    next: Index<'a>,
    review: &'a Review,
    operations: Option<&'a OperationReview>,
    /// A backup replaces everything.
    restoring: bool,
    /// Provisional ID by final ID.
    references: HashMap<&'a str, &'a str>,
    /// Who or what has a name, and which offers of a day look the same.
    students: HashMap<String, HashSet<&'a str>>,
    courses: HashMap<String, HashSet<&'a str>>,
    offers: HashMap<(&'a str, i64, String), HashSet<&'a str>>,
    out: Vec<Consequence>,
}

impl<'a> List<'a> {
    fn collect_names(&mut self) {
        for index in [&self.old, &self.next] {
            for student in &index.input.students {
                let same = self.students.entry(student.display_name());
                same.or_default().insert(&student.id);
            }
            for course in &index.input.courses {
                let same = self.courses.entry(quoted(&course.name));
                same.or_default().insert(&course.id);
            }
            for offer in &index.input.offers {
                let key = index.offer_key(offer);
                self.offers.entry(key).or_default().insert(&offer.id);
            }
        }
    }

    /// What tells a record apart from another one with the same name.
    fn mark(&self, id: &str) -> String {
        let id = self.references.get(id).copied().unwrap_or(id);
        format!(" [Kennung {}]", short_id(id))
    }

    fn add(&mut self, effect: Effect, record: &'static str, text: String, ids: Ids) {
        self.out.push(Consequence {
            effect,
            record,
            text,
            ids,
            conditions: None,
        });
    }

    fn reference(&self, id: &str) -> Option<String> {
        self.references.get(id).map(|name| (*name).into())
    }

    /// ID of a stored record, or nothing for a new one.
    fn period_id(&self, id: &str) -> Option<String> {
        self.old.periods.contains_key(id).then(|| id.into())
    }

    fn student(&self, id: &str) -> String {
        let student = self.next.students.get(id).or(self.old.students.get(id));
        let mut name = student.map_or_else(|| short_id(id), |s| s.display_name());
        if self.students.get(&name).is_some_and(|same| same.len() > 1) {
            name += &self.mark(id);
        }
        name
    }

    fn student_id(&self, id: &str) -> Option<String> {
        self.old.students.contains_key(id).then(|| id.into())
    }

    fn period(&self, id: &str) -> String {
        let period = self.next.periods.get(id).or(self.old.periods.get(id));
        period.map_or_else(|| quoted(id), |p| self.period_name(p))
    }

    fn period_in(&self, index: &Index<'_>, id: &str) -> String {
        let period = index.periods.get(id);
        period.map_or_else(|| quoted(id), |p| self.period_name(p))
    }

    /// The same words always mean the same period, before and after the change.
    fn period_name(&self, period: &Period) -> String {
        let known = [self.old.input, self.next.input];
        let name = period_name(period, known);
        let mut others = known.iter().flat_map(|input| &input.periods);
        if others.any(|p| p.id != period.id && period_name(p, known) == name) {
            name + &self.mark(&period.id)
        } else {
            name
        }
    }

    /// The day goes, but another one takes its place: a new one, or in a backup also one from
    /// another period or weekday.
    fn is_replaced_day(&self, before: &str, after: &str) -> bool {
        let days = (self.old.days.get(before), self.next.days.get(after));
        matches!(days, (Some(b), Some(a)) if before != after
            && !self.next.days.contains_key(before)
            && (&b.period_id, b.weekday) == (&a.period_id, a.weekday))
    }

    fn course(&self, id: &str) -> String {
        let index = if self.next.courses.contains_key(id) {
            &self.next
        } else {
            &self.old
        };
        self.course_in(index, id)
    }

    /// For offers, which are named after their course.
    fn course_mark(&self, name: &str, id: &str) -> String {
        let same = self.courses.get(&quoted(name));
        if same.is_some_and(|same| same.iter().any(|other| *other != id)) {
            let id = self.references.get(id).copied().unwrap_or(id);
            format!(" [Kurskennung {}]", short_id(id))
        } else {
            String::new()
        }
    }

    /// The same words always mean the same course, before and after the change.
    fn course_in(&self, index: &Index<'_>, id: &str) -> String {
        let name = quoted(index.course(id));
        if self.courses.get(&name).is_some_and(|same| same.len() > 1) {
            name + &self.mark(id)
        } else {
            name
        }
    }

    /// As it is called after the change, or before if it disappears.
    fn offer(&self, id: &str) -> String {
        let index = if self.next.offers.contains_key(id) {
            &self.next
        } else {
            &self.old
        };
        self.offer_in(index, id)
    }

    /// Names can change together with what refers to them, so each side has its own.
    fn offer_in(&self, index: &Index<'_>, id: &str) -> String {
        let (label, mark) = self.offer_parts(index, id);
        label + &mark
    }

    /// Course names can contain commas and brackets.
    fn quoted_offer(&self, index: &Index<'_>, id: &str) -> String {
        let (label, mark) = self.offer_parts(index, id);
        format!("„{label}“{mark}")
    }

    fn offer_parts(&self, index: &Index<'_>, id: &str) -> (String, String) {
        let Some(offer) = index.offers.get(id) else {
            return (short_id(id), String::new());
        };
        let key = index.offer_key(offer);
        // Nothing forbids two offers that look the same.
        let alike = self.offers.get(&key).is_some_and(|same| same.len() > 1);
        let mark = if alike { self.mark(id) } else { String::new() };
        // The same words can mean another course before or after the change.
        let mut course = self.course_mark(index.course(&offer.course_id), &offer.course_id);
        // So can a course with a variant and another one that has both in its name.
        let sides = [&self.old, &self.next].map(|i| i.offers.get(id).map(|o| (i, *o)));
        if let [Some((i, before)), Some((k, after))] = sides
            && course.is_empty()
            && before.course_id != after.course_id
            && i.offer_label(before) == k.offer_label(after)
        {
            course = format!(" [Kurskennung {}]", short_id(&offer.course_id));
        }
        (key.2, mark + &course)
    }

    /// Period, weekday and student of a wish list, as the beginning of a sentence.
    /// `index` is the side the wishes belong to.
    fn place(&self, index: &Index<'_>, day: &str, student: &str) -> (String, Ids) {
        let Some(known) = index.days.get(day) else {
            // Only an import can name one that does not exist.
            let text = format!(
                "Unbekannter Tag „{}“, {}",
                short_id(day),
                self.student(student)
            );
            let ids = Ids {
                student_id: self.student_id(student),
                ..Ids::default()
            };
            return (text, ids);
        };
        let (period, weekday) = (known.period_id.clone(), known.weekday);
        let text = format!(
            "{}, {}, {}",
            self.period_in(index, &period),
            weekday_name(weekday),
            self.student(student)
        );
        let ids = Ids {
            period_id: self.period_id(&period),
            student_id: self.student_id(student),
            reference: None,
            ..Ids::default()
        };
        (text, ids)
    }

    fn wish_list(&self, index: &Index<'_>, wishes: &[&Wish]) -> String {
        let wishes = wishes.iter();
        let wishes = wishes.map(|w| {
            let offer = self.quoted_offer(index, &w.offer_id);
            format!("{}. {offer}", w.priority)
        });
        wishes.collect::<Vec<_>>().join(", ")
    }

    fn lost_records(&mut self) {
        let effects = self.review.effects();
        let old = self.review.change.expected();
        for year in &effects.deleted_school_years {
            let students = effects.removed_student_years.iter();
            let students = students.filter(|y| y.start_year == *year).count();
            let periods = old.input.periods.iter().filter(|p| p.start_year == *year);
            let periods = periods.filter(|p| effects.deleted_periods.contains(&p.id));
            let periods = periods.count();
            let text = format!(
                "Schuljahr {} entfällt; es entfallen auch Schülerangaben: {students}, Perioden: {periods}",
                year_name(*year)
            );
            let start_year = Some(*year);
            let ids = Ids {
                start_year,
                ..Ids::default()
            };
            self.add(Effect::Lost, "school_year", text, ids);
        }
        for id in &effects.deleted_periods {
            let days = old.input.days.iter().filter(|d| d.period_id == *id);
            let days: HashSet<_> = days.map(|d| d.id.as_str()).collect();
            let here = |day: &str| days.contains(day);
            // A backup can contain some of it in another period.
            let gone_days = effects.deleted_days.iter();
            let gone_days = gone_days.filter(|day| here(day)).count();
            let offers = old.input.offers.iter().filter(|o| here(&o.day_id));
            let offers = offers.filter(|o| effects.deleted_offers.contains(&o.id));
            let participants = effects.removed_participations.iter();
            let wishes = effects.removed_wishes.iter();
            let allocations = effects.removed_allocations.iter();
            let means = effects.removed_period_results.iter();
            let runs = effects.deleted_allocation_runs.iter();
            let text = format!(
                "Periode {} entfällt; es entfallen auch Teilnehmer: {}, Veranstaltungstage: {}, Angebote: {}, Wünsche: {}, Zuteilungen: {}, Periodenmittel: {}, Laufnachweise: {}",
                self.period(id),
                participants.filter(|p| p.period_id == *id).count(),
                gone_days,
                offers.count(),
                wishes.filter(|w| here(&w.day_id)).count(),
                allocations.filter(|a| here(&a.day_id)).count(),
                means.filter(|r| r.period_id == *id).count(),
                runs.filter(|period| *period == id).count(),
            );
            let period_id = Some(id.clone());
            let ids = Ids {
                period_id,
                ..Ids::default()
            };
            self.add(Effect::Lost, "period", text, ids);
        }
        for id in &effects.deleted_days {
            let Some(day) = self.old.days.get(id.as_str()).copied() else {
                continue;
            };
            if self.next.periods.contains_key(day.period_id.as_str()) {
                let mut next = self.next.input.days.iter();
                let what = if next.any(|d| self.is_replaced_day(id, &d.id)) {
                    "bleibt Veranstaltungstag, der bisherige Eintrag wird aber ersetzt"
                } else {
                    "ist kein Veranstaltungstag mehr"
                };
                let text = format!(
                    "{}: {} {what}",
                    self.period(&day.period_id),
                    weekday_name(day.weekday)
                );
                let period_id = Some(day.period_id.clone());
                let ids = Ids {
                    period_id,
                    ..Ids::default()
                };
                self.add(Effect::Lost, "day", text, ids);
            }
        }
        for id in &effects.deleted_offers {
            let Some(offer) = self.old.offers.get(id.as_str()).copied() else {
                continue;
            };
            let period = self.old.period_of(offer);
            if let Some(period) = period.filter(|p| self.next.periods.contains_key(p.id.as_str())) {
                let weekday = self.old.days[offer.day_id.as_str()].weekday;
                let text = format!(
                    "{}, {}: Angebot {} entfällt",
                    self.period_name(period),
                    weekday_name(weekday),
                    self.offer_in(&self.old, id)
                );
                let ids = Ids {
                    period_id: Some(period.id.clone()),
                    offer_id: Some(id.clone()),
                    course_id: Some(offer.course_id.clone()),
                    ..Ids::default()
                };
                self.add(Effect::Lost, "offer", text, ids);
            }
        }
        for id in &effects.deleted_courses {
            let text = format!("Kurs {} entfällt ganz", self.course(id));
            let course_id = Some(id.clone());
            let ids = Ids {
                course_id,
                ..Ids::default()
            };
            self.add(Effect::Lost, "course", text, ids);
        }
        for alias in &old.input.course_aliases {
            if effects.deleted_course_aliases.contains(&alias.id) {
                let course = self.course(&alias.course_id);
                let text = format!(
                    "Kurs {course}: Die weitere Kennung {} entfällt",
                    short_id(&alias.id)
                );
                let course_id = Some(alias.course_id.clone());
                let ids = Ids {
                    course_id,
                    ..Ids::default()
                };
                self.add(Effect::Lost, "course_alias", text, ids);
            }
        }
        self.lost_students();
    }

    fn lost_students(&mut self) {
        let effects = self.review.effects();
        let gone: HashSet<_> = effects.deleted_students.iter().collect();
        for id in &effects.deleted_students {
            let reason = if self.restoring {
                "weil der Schüler in der Sicherung fehlt"
            } else {
                "weil kein Schuljahr und keine Verteilung den Schüler mehr nennt"
            };
            let text = format!(
                "{} wird mit allen Angaben gelöscht, {reason}",
                self.student(id)
            );
            let student_id = Some(id.clone());
            let ids = Ids {
                student_id,
                ..Ids::default()
            };
            self.add(Effect::Lost, "student", text, ids);
        }
        for year in &effects.removed_student_years {
            if self.next.has_school_year(year.start_year) && !gone.contains(&year.student_id) {
                let text = format!(
                    "{}: Die Angaben zum Schuljahr {} entfallen",
                    self.student(&year.student_id),
                    year_name(year.start_year)
                );
                let ids = Ids {
                    start_year: Some(year.start_year),
                    student_id: Some(year.student_id.clone()),
                    ..Ids::default()
                };
                self.add(Effect::Lost, "student_year", text, ids);
            }
        }
        for p in &effects.removed_participations {
            if !self.next.periods.contains_key(p.period_id.as_str()) {
                continue;
            }
            // A backup can contain them in another period.
            let own = effects.removed_wishes.iter().filter(|wish| {
                let day = self.old.days.get(wish.day_id.as_str());
                wish.student_id == p.student_id && day.is_some_and(|d| d.period_id == p.period_id)
            });
            let count = own.count();
            let text = format!(
                "{}: {} nimmt nicht mehr teil (entfallende Wünsche: {count})",
                self.period(&p.period_id),
                self.student(&p.student_id)
            );
            let ids = Ids {
                period_id: Some(p.period_id.clone()),
                student_id: Some(p.student_id.clone()),
                ..Ids::default()
            };
            self.add(Effect::Lost, "participation", text, ids);
        }
    }

    fn lost_values(&mut self) {
        let mut records = BTreeMap::<_, Vec<_>>::new();
        for value in &self.review.effects().removed_values {
            let key = (value.collection, value.id.as_str(), value.start_year);
            records.entry(key).or_default().push(lost_value(value));
        }
        for ((collection, id, start_year), values) in records {
            let (name, record, ids) = self.owner(collection, id, start_year);
            let text = format!("{name}: {}", values.join("; "));
            self.add(Effect::Lost, record, text, ids);
        }
    }

    /// Beginning of a sentence about a stored record.
    fn owner(
        &self,
        collection: &str,
        id: &str,
        start_year: Option<i16>,
    ) -> (String, &'static str, Ids) {
        let mut ids = Ids {
            start_year,
            ..Ids::default()
        };
        let own = Some(id.to_owned());
        match collection {
            "courses" => {
                ids.course_id = own;
                (format!("Kurs {}", self.course(id)), "course", ids)
            }
            "offers" => {
                ids.offer_id = own;
                let offer = self.next.offers.get(id);
                let day = offer.and_then(|o| self.next.days.get(o.day_id.as_str()));
                let (period, weekday) =
                    day.map_or(("", 0), |day| (day.period_id.as_str(), day.weekday));
                ids.period_id = self.period_id(period);
                let text = format!(
                    "{}, {}: {}",
                    self.period(period),
                    weekday_name(weekday),
                    self.offer(id)
                );
                (text, "offer", ids)
            }
            _ => {
                ids.student_id = own;
                let name = self.student(id);
                match start_year {
                    Some(year) => (
                        format!("{name}, Schuljahr {}", year_name(year)),
                        "student_year",
                        ids,
                    ),
                    None => (name, "student", ids),
                }
            }
        }
    }

    fn wishes(&mut self) {
        let effects = self.review.effects();
        let key = |w: &'a Wish| {
            (
                w.student_id.as_str(),
                w.day_id.as_str(),
                w.offer_id.as_str(),
            )
        };
        let removed: HashSet<_> = effects.removed_wishes.iter().map(key).collect();
        // Why a stored wish is not possible any more. That an equal one was submitted and
        // rejected explains nothing.
        let explains = |r: &&'a RejectedWish| r.stored && removed.contains(&key(&r.wish));
        let rejected = effects.rejected_wishes.iter();
        let reasons: HashMap<_, _> = (rejected.filter(explains))
            .map(|r| (key(&r.wish), r.reason.as_str()))
            .collect();
        let mut lost = HashSet::new();
        for wish in &effects.removed_wishes {
            if self.operations.is_some_and(|o| o.is_replaced(wish)) {
                continue;
            }
            lost.insert(key(wish));
            let day = self.old.days.get(wish.day_id.as_str());
            let period = day.map_or("", |d| d.period_id.as_str());
            let participation = (period, wish.student_id.as_str());
            // Otherwise the period or the participation is named with the number of wishes.
            if !self.next.participations.contains(&participation) {
                continue;
            }
            let known = reasons.get(&key(wish)).copied();
            let reason = self.reason(wish, known);
            let (place, mut ids) = self.place(&self.old, &wish.day_id, &wish.student_id);
            ids.offer_id = Some(wish.offer_id.clone());
            let text = format!(
                "{place}: Wunsch {} {} entfällt, {reason}",
                wish.priority,
                self.offer_in(&self.old, &wish.offer_id)
            );
            self.add(Effect::Lost, "wish", text, ids);
        }
        for rejected in &effects.rejected_wishes {
            let wish = &rejected.wish;
            if explains(&rejected) {
                continue;
            }
            let (place, mut ids) = self.place(&self.next, &wish.day_id, &wish.student_id);
            let known = self.old.offers.contains_key(wish.offer_id.as_str());
            ids.offer_id = known.then(|| wish.offer_id.clone());
            let text = format!(
                "{place}: Wunsch {} {} wird nicht übernommen, {}",
                wish.priority,
                self.offer(&wish.offer_id),
                rejected.reason
            );
            self.add(Effect::Rejected, "wish", text, ids);
        }
        let (old, next) = (self.old.wish_lists(), self.next.wish_lists());
        for ((day, student), list) in &next {
            let before = old.get(&(*day, *student)).map_or(&[][..], Vec::as_slice);
            let kept: Vec<_> = before.iter().filter(|w| !lost.contains(&key(w))).collect();
            // In a backup the same offer can belong to another course.
            let same_offers = (kept.iter().map(|w| self.old.choice(&w.offer_id)))
                .eq(list.iter().map(|w| self.next.choice(&w.offer_id)));
            let same_priorities =
                (kept.iter().map(|w| w.priority)).eq(list.iter().map(|w| w.priority));
            // The others move up when a wish is lost. Only a backup can contain it differently.
            let moved_up = !self.restoring && before.len() > list.len();
            let day_of = |index: &Index<'a>| {
                let day = index.days.get(day);
                day.map(|d| (d.period_id.as_str(), d.weekday))
            };
            let same_day = before.is_empty() || day_of(&self.old) == day_of(&self.next);
            if same_offers && same_day && (same_priorities || moved_up) {
                continue;
            }
            let (place, ids) = self.place(&self.next, day, student);
            let wishes = self.wish_list(&self.next, list);
            if before.is_empty() {
                let text = format!("{place}: {wishes}");
                self.add(Effect::Created, "wish_list", text, ids);
            } else {
                let before = self.wish_list(&self.old, before);
                let (was, _) = self.place(&self.old, day, student);
                let was = if was == place {
                    String::new()
                } else {
                    format!("{was}: ")
                };
                let text = format!("{place}: {wishes}; bisher {was}{before}");
                self.add(Effect::Changed, "wish_list", text, ids);
            }
        }
    }

    fn reason(&self, wish: &Wish, known: Option<&str>) -> String {
        match self.next.offers.get(wish.offer_id.as_str()) {
            None => "weil das Angebot entfällt".into(),
            Some(offer) if self.is_replaced_day(&wish.day_id, &offer.day_id) => {
                "weil der Eintrag des Tages ersetzt wird".into()
            }
            Some(offer) if offer.day_id != wish.day_id => {
                "weil das Angebot jetzt an einem anderen Tag stattfindet".into()
            }
            Some(_) => match known {
                Some(reason) => reason.into(),
                None if self.restoring => "weil er in der Sicherung fehlt".into(),
                None if self.operations.is_some() => "weil die Wunschliste geleert wird".into(),
                None => "weil andere Wünsche an seine Stelle treten".into(),
            },
        }
    }

    fn results(&mut self) {
        let effects = self.review.effects();
        let mut lost = BTreeMap::<&str, (usize, usize, usize)>::new();
        for allocation in &effects.removed_allocations {
            if let Some(day) = self.old.days.get(allocation.day_id.as_str()) {
                lost.entry(day.period_id.as_str()).or_default().0 += 1;
            }
        }
        for result in &effects.removed_period_results {
            lost.entry(result.period_id.as_str()).or_default().1 += 1;
        }
        for period in &effects.deleted_allocation_runs {
            lost.entry(period).or_default().2 += 1;
        }
        for (period, (allocations, means, runs)) in lost {
            if self.next.periods.contains_key(period) {
                let text = format!(
                    "{}: Teile der Verteilung entfallen (Zuteilungen: {allocations}, Periodenmittel: {means}, Laufnachweise: {runs})",
                    self.period(period)
                );
                let period_id = Some(period.into());
                let ids = Ids {
                    period_id,
                    ..Ids::default()
                };
                self.add(Effect::Lost, "result", text, ids);
            }
        }
        for period in &effects.stale_periods {
            let text = format!(
                "{}: Die Verteilung veraltet und muss neu berechnet werden",
                self.period(period)
            );
            let period_id = Some(period.clone());
            let ids = Ids {
                period_id,
                ..Ids::default()
            };
            self.add(Effect::Stale, "result", text, ids);
        }
        if self.restoring {
            self.replaced_results();
        }
    }

    /// Only a backup brings other results with it.
    fn replaced_results(&mut self) {
        let (old, next) = (self.review.change.expected(), self.review.snapshot());
        for period in &self.next.input.periods {
            let id = period.id.as_str();
            let [was, now] = [
                Results::of(old, &self.old, id),
                Results::of(next, &self.next, id),
            ];
            if was == now {
                continue;
            }
            let name = self.period_name(period);
            let ids = Ids {
                period_id: self.period_id(id),
                ..Ids::default()
            };
            // That a result disappears is already among the losses.
            if let Some(run) = now.run {
                let facts = evidence(run);
                let (effect, text) = if let Some(before) = was.run {
                    let changes = evidence(before).into_iter().zip(facts);
                    let changes = changes.filter(|(was, now)| was != now);
                    let changes =
                        changes.map(|((field, was), (_, now))| format!("; {field} {was} → {now}"));
                    let start = "Die Verteilung der Sicherung ersetzt die jetzige";
                    (
                        Effect::Changed,
                        format!("{name}: {start}{}", changes.collect::<String>()),
                    )
                } else {
                    let facts = facts.map(|(field, value)| format!("; {field} {value}"));
                    let start = "Die Verteilung kommt aus der Sicherung";
                    (
                        Effect::Created,
                        format!("{name}: {start}{}", facts.concat()),
                    )
                };
                self.add(effect, "result", text, ids.clone());
            }
            let students: BTreeSet<_> = was.students.keys().chain(now.students.keys()).collect();
            for student in students {
                let results = [&was, &now].map(|r| r.students.get(*student));
                self.replaced_result(&name, student, results, now.run.is_some(), ids.clone());
            }
        }
    }

    /// Seats, mean and history of one student in a period.
    fn replaced_result(
        &mut self,
        period: &str,
        student: &str,
        [was, now]: [Option<&Personal<'_>>; 2],
        run_stays: bool,
        ids: Ids,
    ) {
        let mut parts = vec![];
        let mut lost = false;
        // Only for what differs. That the words do as well is not certain enough to rely on.
        let mut compare = |field: &str, was: Option<String>, now: Option<String>, counts: bool| {
            parts.push(match (was, now) {
                (Some(was), Some(now)) => format!("{field} {was} → {now}"),
                (Some(was), None) => {
                    lost |= counts;
                    format!("{field} {was} entfällt")
                }
                (None, Some(now)) => format!("{field} {now}"),
                (None, None) => return,
            });
        };
        let sides = [was, now];
        let days = sides.iter().flatten().flat_map(|r| &r.seats);
        let days: BTreeSet<_> = days.map(|(day, seat)| (seat.weekday, *day)).collect();
        let mut seen = HashSet::new();
        for (_, day) in days {
            let [was, now] = sides.map(|r| r.and_then(|r| r.seats.get(day)));
            if was == now || !seen.insert(day) {
                continue;
            }
            let seat = |index: &Index<'_>, seat: &Seat<'_>| {
                let allocation = seat.allocation;
                let wish = match allocation.priority {
                    Some(priority) => format!("Wunsch {priority}"),
                    None => "kein Wunsch".into(),
                };
                let offer = self.quoted_offer(index, &allocation.offer_id);
                (
                    weekday_name(seat.weekday),
                    format!("{offer} ({wish}, Punkte {})", allocation.score),
                )
            };
            let was = was.map(|s| seat(&self.old, s));
            let now = now.map(|s| seat(&self.next, s));
            match (was, now) {
                (Some((before, was)), Some((after, now))) if before != after => {
                    let [was, now] = [format!("{before} {was}"), format!("{after} {now}")];
                    compare("Platz", Some(was), Some(now), true);
                }
                (was, now) => {
                    let weekday = was.as_ref().or(now.as_ref()).map(|(day, _)| day.clone());
                    let [was, now] = [was, now].map(|side| side.map(|(_, seat)| seat));
                    compare(&weekday.unwrap_or_default(), was, now, true);
                }
            }
        }
        let [before, after] = sides.map(|r| Some(r?.mean?.to_string()));
        if before != after {
            compare("Periodenmittel", before, after, true);
        }
        let [before, after] = sides.map(|r| {
            let history = r?.history?;
            let mean = history.mean.as_ref();
            let mean = mean.map_or_else(|| "keine".into(), ToString::to_string);
            Some(format!("{mean} mit Gewicht {}", history.weight))
        });
        if before != after {
            compare("Historie", before, after, run_stays);
        }
        let [before, after] = sides.map(|r| r.and_then(|r| r.history?.mean.as_ref()));
        lost |= run_stays && before.is_some() && after.is_none();
        if parts.is_empty() {
            return;
        }
        let effect = match was {
            _ if lost => Effect::Lost,
            None => Effect::Created,
            Some(_) => Effect::Changed,
        };
        let text = format!("{period}, {}: {}", self.student(student), parts.join("; "));
        let ids = Ids {
            student_id: self.student_id(student),
            ..ids
        };
        self.add(effect, "allocation", text, ids);
    }

    /// Only what was not taken over; the rest appears among the new records.
    fn takeovers(&mut self) {
        let takeovers = self.operations.map_or(&[][..], |o| o.takeovers());
        for takeover in takeovers {
            match takeover {
                Takeover::Student {
                    start_year,
                    student_id,
                    source,
                    selected,
                    reason,
                } => {
                    let key = (*start_year, student_id.as_str());
                    if self.next.years.contains_key(&key) || !self.next.has_school_year(*start_year)
                    {
                        continue;
                    }
                    let reason = match reason {
                        // Taken over at first, but a later operation of the plan revokes it.
                        _ if *selected => "im selben Plan wieder entfernt",
                        LeftOut::Departed => "ausgeschieden",
                        LeftOut::BeyondLastGrade => "wäre über Klasse 10 hinaus",
                        LeftOut::Inactive => "inaktiv",
                        LeftOut::Deselected => "abgewählt",
                    };
                    let text = format!(
                        "{} (bisher Klasse {}) kommt nicht in das Schuljahr {}: {reason}",
                        self.student(student_id),
                        source.grade,
                        year_name(*start_year)
                    );
                    let ids = Ids {
                        start_year: Some(*start_year),
                        student_id: self.student_id(student_id),
                        ..Ids::default()
                    };
                    self.add(Effect::LeftOut, "student", text, ids);
                }
                Takeover::Offer {
                    period_id,
                    source_offer_id,
                    source_weekday,
                    source_course_id,
                    source_course,
                    source_variant,
                    offer_id,
                    selected,
                } => {
                    let taken = *selected && self.next.offers.contains_key(offer_id.as_str());
                    if taken || !self.next.periods.contains_key(period_id.as_str()) {
                        continue;
                    }
                    let variant = match source_variant.as_str() {
                        "" => String::new(),
                        variant => format!(" ({variant})"),
                    };
                    let same = takeovers.iter().filter(|other| {
                        matches!(other, Takeover::Offer {
                            period_id: period, source_weekday: weekday, source_course: course,
                            source_variant: variant, ..
                        } if (period, weekday, course, variant)
                            == (period_id, source_weekday, source_course, source_variant))
                    });
                    let mut mark = if same.count() > 1 {
                        self.mark(source_offer_id)
                    } else {
                        String::new()
                    };
                    mark += &self.course_mark(source_course, source_course_id);
                    let text = format!(
                        "{}: Angebot „{source_course}“{variant}{mark} vom {} wird nicht übernommen",
                        self.period(period_id),
                        weekday_name(*source_weekday)
                    );
                    let known = self.old.offers.contains_key(source_offer_id.as_str());
                    let ids = Ids {
                        reference: self.reference(period_id),
                        offer_id: known.then(|| source_offer_id.clone()),
                        ..Ids::default()
                    };
                    self.add(Effect::LeftOut, "offer", text, ids);
                }
            }
        }
    }

    fn notices(&mut self) {
        for notice in self.review.notices() {
            let text = format!(
                "{}, {}: {}",
                self.period(&notice.period_id),
                self.student(&notice.student_id),
                notice.message
            );
            let ids = Ids {
                period_id: Some(notice.period_id.clone()),
                student_id: self.student_id(&notice.student_id),
                ..Ids::default()
            };
            self.add(Effect::Notice, "participation", text, ids);
        }
    }

    fn changed_records(&mut self) {
        let old = self.old.input;
        for before in &old.students {
            if let Some(after) = self.next.students.get(before.id.as_str()) {
                let mut changes = Changes::default();
                changes.text("Vorname", &before.first_name, &after.first_name);
                changes.text("Nachname", &before.last_name, &after.last_name);
                changes.value("Geschlecht", &before.gender, &after.gender);
                changes.attributes(&before.attributes, &after.attributes);
                self.changed("students", &before.id, None, changes, None);
            }
        }
        for before in &old.student_years {
            let key = (before.start_year, before.student_id.as_str());
            if let Some(after) = self.next.years.get(&key) {
                let mut changes = Changes::default();
                changes.value("Klasse", &before.grade, &after.grade);
                changes.value("Status", status(before.status), status(after.status));
                changes.text("Stammgruppe", &before.home_group, &after.home_group);
                changes.attributes(&before.attributes, &after.attributes);
                let year = Some(before.start_year);
                self.changed("student_years", &before.student_id, year, changes, None);
            }
        }
        for before in &old.periods {
            if let Some(after) = self.next.periods.get(before.id.as_str()) {
                let mut changes = Changes::default();
                changes.text("Name", &before.name, &after.name);
                let years = [before, after].map(|p| year_name(p.start_year));
                changes.value("Schuljahr", &years[0], &years[1]);
                changes.value("Beginn", &before.start, &after.start);
                changes.value("Ende", &before.end, &after.end);
                changes.value("Wünsche je Tag", &before.max_wishes, &after.max_wishes);
                changes.value("Punkte", &scores(before), &scores(after));
                if !changes.0.is_empty() {
                    let text = format!(
                        "Periode {}: {}",
                        self.period_name(before),
                        changes.0.join("; ")
                    );
                    let period_id = Some(before.id.clone());
                    let ids = Ids {
                        period_id,
                        ..Ids::default()
                    };
                    self.add(Effect::Changed, "period", text, ids);
                }
            }
        }
        // Only a backup can contain the same day differently.
        for before in &old.days {
            if let Some(after) = self.next.days.get(before.id.as_str())
                && before != *after
            {
                let text = format!(
                    "Veranstaltungstag {}, {} → {}, {}",
                    self.period_in(&self.old, &before.period_id),
                    weekday_name(before.weekday),
                    self.period_in(&self.next, &after.period_id),
                    weekday_name(after.weekday)
                );
                let ids = Ids {
                    period_id: self.period_id(&after.period_id),
                    ..Ids::default()
                };
                self.add(Effect::Changed, "day", text, ids);
            }
        }
        for before in &old.courses {
            if let Some(after) = self.next.courses.get(before.id.as_str()) {
                let mut changes = Changes::default();
                changes.text("Name", &before.name, &after.name);
                changes.text("Leitung", &before.leader, &after.leader);
                self.changed("courses", &before.id, None, changes, None);
            }
        }
        for before in &old.offers {
            if let Some(after) = self.next.offers.get(before.id.as_str()) {
                let mut changes = Changes::default();
                let days = [
                    self.old.days.get(before.day_id.as_str()),
                    self.next.days.get(after.day_id.as_str()),
                ];
                let [was, now] = days.map(|day| day.map(|d| d.period_id.as_str()));
                if was != now {
                    // Only a backup can do that.
                    let was = self.period_in(&self.old, was.unwrap_or_default());
                    let now = self.period_in(&self.next, now.unwrap_or_default());
                    changes.0.push(format!("Periode {was} → {now}"));
                }
                let [was, now] =
                    days.map(|day| day.map_or(String::new(), |d| weekday_name(d.weekday)));
                changes.value("Tag", &was, &now);
                if before.course_id != after.course_id {
                    let was = self.course_in(&self.old, &before.course_id);
                    let now = self.course_in(&self.next, &after.course_id);
                    changes.value("Kurs", &was, &now);
                }
                changes.text("Variante", &before.variant, &after.variant);
                let conditions = [&self.old, &self.next].map(|i| i.conditions(&before.id));
                let [was, now] = &conditions;
                if was != now {
                    let was = serde_json::to_string(was).unwrap_or_default();
                    changes.0.push(format!("Bedingungen bisher {was}"));
                }
                let now = now.clone();
                self.changed("offers", &before.id, None, changes, Some(now));
            }
        }
    }

    fn changed(
        &mut self,
        collection: &str,
        id: &str,
        start_year: Option<i16>,
        changes: Changes,
        conditions: Option<Conditions>,
    ) {
        if changes.0.is_empty() {
            return;
        }
        let (name, record, ids) = self.owner(collection, id, start_year);
        self.out.push(Consequence {
            effect: Effect::Changed,
            record,
            text: format!("{name}: {}", changes.0.join("; ")),
            ids,
            conditions,
        });
    }

    fn new_records(&mut self) {
        let next = self.next.input;
        for year in &next.school_years {
            if !self.old.has_school_year(year.start_year) {
                let text = format!("Schuljahr {}", year_name(year.start_year));
                let start_year = Some(year.start_year);
                let ids = Ids {
                    start_year,
                    ..Ids::default()
                };
                self.add(Effect::Created, "school_year", text, ids);
            }
        }
        for period in &next.periods {
            if !self.old.periods.contains_key(period.id.as_str()) {
                let participants = next.participations.iter();
                let participants = participants.filter(|p| p.period_id == period.id).count();
                let text = format!(
                    "Periode {} im Schuljahr {}, {} bis {} (Tage: {}; Wünsche je Tag: {}; Punkte: {}; Teilnehmer: {participants})",
                    self.period_name(period),
                    year_name(period.start_year),
                    period.start,
                    period.end,
                    self.next.weekdays(&period.id),
                    period.max_wishes,
                    scores(period)
                );
                let ids = Ids {
                    reference: self.reference(&period.id),
                    start_year: Some(period.start_year),
                    ..Ids::default()
                };
                self.add(Effect::Created, "period", text, ids);
                self.unusual_participants(period, participants);
            }
        }
        for day in &next.days {
            let mut old = self.old.input.days.iter();
            if !self.old.days.contains_key(day.id.as_str())
                && !old.any(|d| self.is_replaced_day(&d.id, &day.id))
                && let Some(period_id) = self.period_id(&day.period_id)
            {
                let weekday = weekday_name(day.weekday);
                let text = format!(
                    "{}: {weekday} ist Veranstaltungstag",
                    self.period(&period_id)
                );
                let period_id = Some(period_id);
                let ids = Ids {
                    period_id,
                    ..Ids::default()
                };
                self.add(Effect::Created, "day", text, ids);
            }
        }
        self.new_students();
        self.new_courses();
    }

    /// A new period normally has the active students. Its text only tells their number.
    fn unusual_participants(&mut self, period: &Period, participants: usize) {
        if participants == 0 {
            let years = self.next.input.student_years.iter();
            let active = years
                .filter(|y| y.start_year == period.start_year && y.status == StudentStatus::Active);
            let active = active.count();
            if active > 0 {
                let text = format!(
                    "{}: Niemand nimmt teil, auch keiner der aktiven Schüler des Schuljahres ({active})",
                    self.period_name(period)
                );
                let ids = Ids {
                    reference: self.reference(&period.id),
                    ..Ids::default()
                };
                self.add(Effect::Notice, "participation", text, ids);
            }
            return;
        }
        for year in &self.next.input.student_years {
            if year.start_year != period.start_year {
                continue;
            }
            let key = (period.id.as_str(), year.student_id.as_str());
            let text = match (year.status, self.next.participations.contains(&key)) {
                (StudentStatus::Active, false) => "nimmt nicht teil".into(),
                (StudentStatus::Active, true) | (_, false) => continue,
                (other, true) => format!("nimmt teil, Status {}", status(other)),
            };
            let name = self.student(&year.student_id);
            let text = format!("{}: {name} {text}", self.period_name(period));
            let ids = Ids {
                reference: self.reference(&period.id),
                student_id: self.student_id(&year.student_id),
                ..Ids::default()
            };
            self.add(Effect::Notice, "participation", text, ids);
        }
    }

    fn new_students(&mut self) {
        let next = self.next.input;
        let mut years = HashMap::<_, Vec<_>>::new();
        for year in &next.student_years {
            years.entry(&year.student_id).or_default().push(year);
        }
        for student in &next.students {
            if self.old.students.contains_key(student.id.as_str()) {
                continue;
            }
            let years = years.get(&student.id).into_iter().flatten();
            let years = years.map(|y| format!("; {}: {}", year_name(y.start_year), details(y)));
            let name = self.student(&student.id);
            let mut text = format!("{name}, Geschlecht {}", student.gender);
            for (name, value) in &student.attributes {
                text += &format!(", Merkmal {name} {}", shown(value));
            }
            text.extend(years);
            let ids = Ids {
                reference: self.reference(&student.id),
                ..Ids::default()
            };
            self.add(Effect::Created, "student", text, ids);
        }
        let takeovers = self.operations.map_or(&[][..], |o| o.takeovers()).iter();
        let taken: HashMap<_, _> = takeovers
            .filter_map(|takeover| match takeover {
                Takeover::Student {
                    start_year,
                    student_id,
                    source,
                    selected: true,
                    ..
                } => Some(((*start_year, student_id.as_str()), &**source)),
                _ => None,
            })
            .collect();
        for year in &next.student_years {
            let key = (year.start_year, year.student_id.as_str());
            if self.old.years.contains_key(&key) {
                continue;
            }
            let Some(student_id) = self.student_id(&year.student_id) else {
                continue;
            };
            let name = self.student(&student_id);
            let school_year = year_name(year.start_year);
            let ids = Ids {
                start_year: Some(year.start_year),
                student_id: Some(student_id),
                ..Ids::default()
            };
            if let Some(source) = taken.get(&key) {
                let mut text = format!(
                    "{name} in das Schuljahr {school_year}: Klasse {} → {}, {}",
                    source.grade,
                    year.grade,
                    status(year.status)
                );
                // The rest is taken over as it is. If this plan has changed the source as well,
                // nobody could look it up.
                let stored = self.old.years.get(&(source.start_year, key.1));
                if stored.is_none_or(|stored| **stored != **source) {
                    text += &format!("; damit gilt: {}", details(year));
                }
                for difference in differences(source, year) {
                    text += &format!("; {difference}");
                }
                self.add(Effect::TakenOver, "student", text, ids);
            } else {
                let text = format!("{name} im Schuljahr {school_year}: {}", details(year));
                self.add(Effect::Created, "student_year", text, ids);
            }
        }
        for p in &next.participations {
            let key = (p.period_id.as_str(), p.student_id.as_str());
            // Those of a new period are counted there.
            if let Some(period_id) = self.period_id(&p.period_id)
                && !self.old.participations.contains(&key)
            {
                let text = format!(
                    "{}: {} nimmt teil",
                    self.period(&period_id),
                    self.student(&p.student_id)
                );
                let ids = Ids {
                    period_id: Some(period_id),
                    student_id: self.student_id(&p.student_id),
                    ..Ids::default()
                };
                self.add(Effect::Created, "participation", text, ids);
            }
        }
    }

    fn new_courses(&mut self) {
        let next = self.next.input;
        for course in &next.courses {
            if !self.old.courses.contains_key(course.id.as_str()) {
                let leader = match course.leader.as_str() {
                    "" => String::new(),
                    leader => format!(", Leitung {leader}"),
                };
                let text = format!("Kurs {}{leader}", self.course(&course.id));
                let ids = Ids {
                    reference: self.reference(&course.id),
                    ..Ids::default()
                };
                self.add(Effect::Created, "course", text, ids);
            }
        }
        let known = &self.old.input.course_aliases;
        for alias in &next.course_aliases {
            if let Some(before) = known.iter().find(|a| a.id == alias.id) {
                if before.course_id != alias.course_id {
                    let sides = [(&self.old, before), (&self.next, alias)];
                    let courses = sides.map(|(i, a)| self.course_in(i, &a.course_id));
                    let text = format!(
                        "Weitere Kennung {}: Kurs {} → {}",
                        short_id(&alias.id),
                        courses[0],
                        courses[1]
                    );
                    self.add(Effect::Changed, "course_alias", text, Ids::default());
                }
            } else {
                let course = self.course(&alias.course_id);
                let text = format!(
                    "Kurs {course} ist auch unter der Kennung {} bekannt",
                    short_id(&alias.id)
                );
                self.add(Effect::Created, "course_alias", text, Ids::default());
            }
        }
        let takeovers = self.operations.map_or(&[][..], |o| o.takeovers()).iter();
        let taken: HashSet<_> = takeovers
            .filter_map(|takeover| match takeover {
                Takeover::Offer { offer_id, .. } => Some(offer_id.as_str()),
                Takeover::Student { .. } => None,
            })
            .collect();
        for offer in &next.offers {
            if self.old.offers.contains_key(offer.id.as_str()) {
                continue;
            }
            let day = self.next.days.get(offer.day_id.as_str());
            let (period, weekday) = day.map_or(("", 0), |d| (d.period_id.as_str(), d.weekday));
            let text = format!(
                "{}, {}: {}",
                self.period(period),
                weekday_name(weekday),
                self.offer_in(&self.next, &offer.id)
            );
            let known = self.old.courses.contains_key(offer.course_id.as_str());
            self.out.push(Consequence {
                effect: if taken.contains(offer.id.as_str()) {
                    Effect::TakenOver
                } else {
                    Effect::Created
                },
                record: "offer",
                text,
                ids: Ids {
                    reference: self.reference(&offer.id),
                    period_id: self.period_id(period),
                    course_id: known.then(|| offer.course_id.clone()),
                    ..Ids::default()
                },
                conditions: Some(self.next.conditions(&offer.id)),
            });
        }
    }
}

/// Stored result of a period.
#[derive(PartialEq)]
struct Results<'a> {
    run: Option<&'a AllocationRun>,
    students: BTreeMap<&'a str, Personal<'a>>,
}

/// With weekday and course, because in a backup the same IDs can belong to others.
#[derive(Clone, Copy, PartialEq)]
struct Seat<'a> {
    weekday: i64,
    course: Option<&'a str>,
    allocation: &'a Allocation,
}

#[derive(Default, PartialEq)]
struct Personal<'a> {
    /// By ID of the day.
    seats: BTreeMap<&'a str, Seat<'a>>,
    mean: Option<&'a Score>,
    history: Option<&'a AllocationHistory>,
}

impl<'a> Results<'a> {
    fn of(snapshot: &'a Snapshot, index: &Index<'a>, period: &str) -> Self {
        let mut students = BTreeMap::<&str, Personal<'_>>::new();
        for seat in &snapshot.allocations {
            let day = index.days.get(seat.day_id.as_str());
            if let Some(day) = day.filter(|d| d.period_id == period) {
                let own = students.entry(&seat.student_id).or_default();
                let offer = index.offers.get(seat.offer_id.as_str());
                let course = offer.map(|o| o.course_id.as_str());
                let seat = Seat {
                    weekday: day.weekday,
                    course,
                    allocation: seat,
                };
                own.seats.insert(&day.id, seat);
            }
        }
        let means = snapshot.period_results.iter();
        for result in means.filter(|r| r.period_id == period) {
            students.entry(&result.student_id).or_default().mean = Some(&result.score);
        }
        let mut runs = snapshot.allocation_runs.iter();
        let run = runs.find(|r| r.period_id == period);
        for history in run.into_iter().flat_map(|run| &run.history) {
            students.entry(&history.student_id).or_default().history = Some(history);
        }
        Self { run, students }
    }
}

/// Everything a run proves, except for single students.
fn evidence(run: &AllocationRun) -> [(&'static str, String); 11] {
    fn list<T: ToString>(values: &[T]) -> String {
        let values: Vec<_> = values.iter().map(ToString::to_string).collect();
        if values.is_empty() {
            "keine".into()
        } else {
            values.join(", ")
        }
    }
    let word =
        |known: &str, word: &str, other: &str| if known == word { other } else { known }.to_owned();
    let state = word(&run.result_state, "valid", "gültig");
    let status = word(&run.status, "optimal", "nachweislich bestmöglich");
    let value = &run.value;
    [
        ("Zustand", word(&state, "stale", "veraltet")),
        ("Ergebnis", word(&status, "feasible", "zulässig")),
        (
            "Zeitlimit",
            if run.timed_out {
                "erreicht"
            } else {
                "eingehalten"
            }
            .into(),
        ),
        (
            "Schüler ohne erfüllten Wunsch",
            value.students_without_fulfilled_wish.to_string(),
        ),
        ("Gesamtpunktzahl", value.total_score.to_string()),
        (
            "gewichtete Wunschabdeckung",
            list(&[&value.weighted_fairness]),
        ),
        ("Wünsche je Tag", run.max_wishes.to_string()),
        ("Punkte", list(&run.scores)),
        ("bewiesene Stufen", list(&run.proven_stages)),
        ("Status der Stufen", list(&run.stage_statuses)),
        ("Zielregel", run.objective_policy.clone()),
    ]
}

fn scores(period: &Period) -> String {
    let scores: Vec<_> = period.scores.iter().map(ToString::to_string).collect();
    scores.join(", ")
}

fn status(status: StudentStatus) -> &'static str {
    match status {
        StudentStatus::Active => "aktiv",
        StudentStatus::Inactive => "inaktiv",
        StudentStatus::Departed => "ausgeschieden",
    }
}

/// Everything stored for a student in a new school year.
fn details(year: &StudentYear) -> String {
    let mut text = format!("Klasse {}, {}", year.grade, status(year.status));
    if !year.home_group.is_empty() {
        text += &format!(", Stammgruppe {}", quoted(&year.home_group));
    }
    for (name, value) in &year.attributes {
        text += &format!(", Merkmal {name} {}", shown(value));
    }
    text
}

/// Home group and attributes that are not those of the source year.
fn differences(source: &StudentYear, year: &StudentYear) -> Vec<String> {
    let mut changes = Changes::default();
    changes.text("Stammgruppe", &source.home_group, &year.home_group);
    changes.attributes(&source.attributes, &year.attributes);
    if year.home_group.is_empty() && !source.home_group.is_empty() {
        let group = quoted(&source.home_group);
        changes.0.push(format!("ohne Stammgruppe, bisher {group}"));
    }
    for name in source.attributes.keys() {
        if !year.attributes.contains_key(name) {
            changes.0.push(format!("ohne Merkmal {name}"));
        }
    }
    changes.0
}

/// New and different values of a record that remains. Removed ones are losses.
#[derive(Default)]
struct Changes(Vec<String>);

impl Changes {
    fn text(&mut self, field: &str, before: &str, after: &str) {
        match (before, after) {
            _ if before == after => {}
            (_, "") => {}
            ("", after) => self.0.push(format!("{field} neu {}", quoted(after))),
            _ => {
                let mut texts = [before, after].map(quoted);
                if texts[0] == texts[1] {
                    texts = excerpts(before, after).map(|text| format!("„{text}“"));
                }
                self.0.push(format!("{field} {} → {}", texts[0], texts[1]));
            }
        }
    }

    fn value<T: PartialEq + std::fmt::Display + ?Sized>(
        &mut self,
        field: &str,
        before: &T,
        after: &T,
    ) {
        if before != after {
            self.0.push(format!("{field} {before} → {after}"));
        }
    }

    fn attributes(&mut self, before: &Attributes, after: &Attributes) {
        for (name, value) in after {
            match before.get(name) {
                Some(known) if known == value => {}
                Some(known) => {
                    let mut texts = [known, value].map(shown);
                    if texts[0] == texts[1] {
                        texts = excerpts(&known.to_string(), &value.to_string());
                    }
                    let change = format!("Merkmal {name} {} → {}", texts[0], texts[1]);
                    self.0.push(change);
                }
                None => self.0.push(format!("Merkmal {name} neu {}", shown(value))),
            }
        }
    }
}

/// Nested values from import files can be long.
fn shown(value: &JsonValue) -> String {
    const LONGEST: usize = 80;
    let text = value.to_string();
    if text.chars().count() <= LONGEST {
        return text;
    }
    let start: String = text.chars().take(LONGEST).collect();
    format!("{start}…")
}

fn lost_value(value: &RemovedValue) -> String {
    if value.field == "conditions" {
        let mut short = Conditions::default();
        let conditions: Vec<Condition> = from_json_value(&value.value).unwrap_or_default();
        conditions.iter().for_each(|c| short.add(c));
        let short = serde_json::to_string(&short).unwrap_or_default();
        return format!("Bedingungen {short} entfallen");
    }
    let text = shown(&value.value);
    match value.field {
        "home_group" => format!("Stammgruppe {text} entfällt"),
        "leader" => format!("Leitung {text} entfällt"),
        "variant" => format!("Variante {text} entfällt"),
        _ => {
            // Each name has to be visible, however long another value is.
            let values = value.value.as_object().into_iter().flatten();
            let values: Vec<_> = values
                .map(|(name, value)| format!("Merkmal {name} {} entfällt", shown(value)))
                .collect();
            values.join("; ")
        }
    }
}
