use super::{Error, Review, Service};
use crate::{
    context::Context,
    domain::{Attributes, Day, Offer, Score},
    model::{
        Condition, Dataset, Participation, Period, Restriction, SchoolYear, StudentStatus,
        StudentYear,
    },
    store::Snapshot,
};
use anyhow::Result;
use std::collections::HashSet;

#[derive(Clone, Debug)]
pub struct SchoolYearRow {
    student_id: String,
    name: String,
    previous_grade: i64,
    leaves: bool,
    pub selected: bool,
    pub grade: i64,
    pub home_group: String,
    pub status: StudentStatus,
    pub attributes: Attributes,
}
impl SchoolYearRow {
    pub fn student_id(&self) -> &str {
        &self.student_id
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    /// Grade in the source year.
    pub fn previous_grade(&self) -> i64 {
        self.previous_grade
    }
    /// Whether the student would be beyond grade 10 by now.
    pub fn leaves(&self) -> bool {
        self.leaves
    }
    pub fn display_status(&self) -> &str {
        if !self.selected && self.leaves {
            return "ausgeschieden";
        }
        match self.status {
            StudentStatus::Active => "aktiv",
            StudentStatus::Inactive => "inaktiv",
            StudentStatus::Departed => "ausgeschieden",
        }
    }
}
#[derive(Clone, Debug)]
pub struct SchoolYearDraft {
    expected: std::sync::Arc<Snapshot>,
    start_year: i16,
    source_year: Option<i16>,
    rows: Vec<SchoolYearRow>,
}
impl SchoolYearDraft {
    pub fn start_year(&self) -> i16 {
        self.start_year
    }
    pub fn source_year(&self) -> Option<i16> {
        self.source_year
    }
    pub fn rows(&self) -> &[SchoolYearRow] {
        &self.rows
    }
    pub fn rows_mut(&mut self) -> &mut [SchoolYearRow] {
        &mut self.rows
    }
    /// The snapshot as it would look with this school year, as a base for its first period.
    pub fn preview(&self) -> Snapshot {
        Snapshot {
            input: self.dataset(),
            ..Snapshot::clone(&self.expected)
        }
    }
    pub(super) fn dataset(&self) -> Dataset {
        let mut input = self.expected.input.clone();
        input.school_years.push(SchoolYear {
            start_year: self.start_year,
        });
        let selected = self.rows.iter().filter(|r| r.selected);
        input.student_years.extend(selected.map(|row| StudentYear {
            start_year: self.start_year,
            student_id: row.student_id.clone(),
            grade: row.grade,
            home_group: row.home_group.clone(),
            status: row.status,
            attributes: row.attributes.clone(),
        }));
        input
    }
}

#[derive(Clone, Debug)]
pub struct OfferDraft {
    source_offer_id: String,
    id: String,
    course_id: String,
    pub selected: bool,
    pub weekday: Option<i64>,
    pub variant: String,
    pub conditions: Vec<Condition>,
}
impl OfferDraft {
    pub fn source_offer_id(&self) -> &str {
        &self.source_offer_id
    }
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn course_id(&self) -> &str {
        &self.course_id
    }
}

#[derive(Clone, Debug)]
pub struct PeriodDraft {
    expected: std::sync::Arc<Snapshot>,
    source_period: Option<String>,
    pub period: Period,
    weekdays: Vec<i64>,
    offers: Vec<OfferDraft>,
}
impl PeriodDraft {
    pub fn source_period(&self) -> Option<&str> {
        self.source_period.as_deref()
    }
    pub fn weekdays(&self) -> &[i64] {
        &self.weekdays
    }
    pub fn offers(&self) -> &[OfferDraft] {
        &self.offers
    }
    pub fn offers_mut(&mut self) -> &mut [OfferDraft] {
        &mut self.offers
    }
    pub fn set_weekdays(&mut self, mut weekdays: Vec<i64>) -> Result<()> {
        check_weekdays(&weekdays)?;
        weekdays.sort();
        for offer in &mut self.offers {
            if offer.weekday.is_some_and(|d| !weekdays.contains(&d)) {
                offer.weekday = None;
            }
        }
        self.weekdays = weekdays;
        Ok(())
    }
}

impl Service {
    pub fn draft_school_year(
        &self,
        ctx: &Context,
        start_year: i16,
        copy_previous: bool,
    ) -> Result<SchoolYearDraft> {
        Self::draft_school_year_from(ctx, self.snapshot(ctx)?.into(), start_year, copy_previous)
    }
    pub fn draft_school_year_from(
        ctx: &Context,
        expected: std::sync::Arc<Snapshot>,
        start_year: i16,
        copy_previous: bool,
    ) -> Result<SchoolYearDraft> {
        let source = if copy_previous {
            start_year.checked_sub(1).filter(|previous| {
                expected
                    .input
                    .school_years
                    .iter()
                    .any(|year| year.start_year == *previous)
            })
        } else {
            None
        };
        Self::draft_school_year_from_source(ctx, expected, start_year, source)
    }

    /// Prepare a school year with an explicitly chosen earlier source from the current snapshot.
    /// Every year in between counts as one grade.
    pub fn draft_school_year_from_source(
        ctx: &Context,
        expected: std::sync::Arc<Snapshot>,
        start_year: i16,
        source_year: Option<i16>,
    ) -> Result<SchoolYearDraft> {
        ctx.check()?;
        if !crate::model::valid_start_year(start_year) {
            return Err(Error::new(
                "invalid",
                "Ein vierstelliges Startjahr zwischen 1000 und 9998 eingeben.",
            )
            .at("start_year")
            .into());
        }
        if expected
            .input
            .school_years
            .iter()
            .any(|y| y.start_year == start_year)
        {
            return Err(Error::new("invalid", "Dieses Schuljahr existiert bereits.")
                .at("start_year")
                .into());
        }
        if source_year.is_some_and(|source| {
            !expected
                .input
                .school_years
                .iter()
                .any(|year| year.start_year == source)
        }) {
            return Err(
                Error::new("not_found", "Schuljahr für die Übernahme nicht gefunden.")
                    .at("source_year")
                    .into(),
            );
        }
        if source_year.is_some_and(|source| source >= start_year) {
            let message = "Schüler lassen sich nur aus einem früheren Schuljahr übernehmen.";
            return Err(Error::new("invalid", message).at("source_year").into());
        }
        let mut rows = vec![];
        if let Some(source) = source_year {
            for year in expected
                .input
                .student_years
                .iter()
                .filter(|y| y.start_year == source && y.status != StudentStatus::Departed)
            {
                ctx.check()?;
                let student = expected
                    .input
                    .students
                    .iter()
                    .find(|s| s.id == year.student_id)
                    .ok_or_else(|| Error::new("invalid", "Schülerreferenz fehlt."))?;
                let grade = year.grade + i64::from(start_year - source);
                let leaves = grade > 10;
                rows.push(SchoolYearRow {
                    student_id: student.id.clone(),
                    name: student.display_name(),
                    previous_grade: year.grade,
                    leaves,
                    selected: year.status == StudentStatus::Active && !leaves,
                    grade: grade.min(10),
                    home_group: year.home_group.clone(),
                    status: year.status,
                    attributes: year.attributes.clone(),
                });
            }
            rows.sort_by(|a, b| {
                let key = |id: &str| {
                    expected
                        .input
                        .students
                        .iter()
                        .find(|s| s.id == id)
                        .map(crate::model::student_sort_key)
                };
                key(&a.student_id).cmp(&key(&b.student_id))
            });
        }
        Ok(SchoolYearDraft {
            expected,
            start_year,
            source_year,
            rows,
        })
    }
    pub fn prepare_school_year(&self, ctx: &Context, draft: &SchoolYearDraft) -> Result<Review> {
        self.prepare_change(ctx, &draft.expected, draft.dataset())
    }
    /// Create a school year and its first period in one atomic change. The period must have
    /// been drafted from [`SchoolYearDraft::preview`] of the same, unmodified draft.
    pub fn prepare_school_year_with_period(
        &self,
        ctx: &Context,
        year: &SchoolYearDraft,
        period: &PeriodDraft,
    ) -> Result<Review> {
        if *period.expected != year.preview() {
            return Err(
                Error::new("invalid", "Periode und Schuljahr passen nicht zusammen.").into(),
            );
        }
        self.prepare_change(ctx, &year.expected, period_dataset(ctx, period)?)
    }
    pub fn draft_period(
        &self,
        ctx: &Context,
        start_year: i16,
        source_period: Option<&str>,
    ) -> Result<PeriodDraft> {
        Self::draft_period_from(ctx, self.snapshot(ctx)?.into(), start_year, source_period)
    }
    pub fn draft_period_from(
        ctx: &Context,
        expected: std::sync::Arc<Snapshot>,
        start_year: i16,
        source_period: Option<&str>,
    ) -> Result<PeriodDraft> {
        if !expected
            .input
            .school_years
            .iter()
            .any(|y| y.start_year == start_year)
        {
            return Err(Error::new("not_found", "Schuljahr nicht gefunden.")
                .at("start_year")
                .into());
        }
        let source = source_period
            .map(|id| {
                expected
                    .input
                    .periods
                    .iter()
                    .find(|p| p.id == id)
                    .ok_or_else(|| {
                        Error::new("not_found", "Quellperiode nicht gefunden.")
                            .at("source_period_id")
                    })
            })
            .transpose()?;
        let mut used = used_ids(&expected);
        let period = Period {
            id: fresh_id(ctx, &mut used)?,
            start_year,
            name: String::new(),
            start: String::new(),
            end: String::new(),
            max_wishes: source.map_or(2, |p| p.max_wishes),
            scores: source.map_or_else(
                || vec![Score("1".into()), Score("1/2".into())],
                |p| p.scores.clone(),
            ),
        };
        let mut weekdays = vec![];
        let mut offers = vec![];
        if let Some(source) = source {
            for day in expected
                .input
                .days
                .iter()
                .filter(|d| d.period_id == source.id)
            {
                ctx.check()?;
                weekdays.push(day.weekday);
                for offer in expected.input.offers.iter().filter(|o| o.day_id == day.id) {
                    ctx.check()?;
                    offers.push(OfferDraft {
                        source_offer_id: offer.id.clone(),
                        id: fresh_id(ctx, &mut used)?,
                        course_id: offer.course_id.clone(),
                        selected: true,
                        weekday: Some(day.weekday),
                        variant: offer.variant.clone(),
                        conditions: expected
                            .input
                            .restrictions
                            .iter()
                            .filter(|r| r.offer_id == offer.id)
                            .map(|r| r.condition.clone())
                            .collect(),
                    });
                }
            }
        }
        weekdays.sort();
        offers.sort_by(|a, b| {
            (&a.weekday, &a.source_offer_id).cmp(&(&b.weekday, &b.source_offer_id))
        });
        Ok(PeriodDraft {
            expected,
            source_period: source_period.map(str::to_owned),
            period,
            weekdays,
            offers,
        })
    }
    pub fn prepare_period(&self, ctx: &Context, draft: &PeriodDraft) -> Result<Review> {
        self.prepare_change(ctx, &draft.expected, period_dataset(ctx, draft)?)
    }
}

pub(super) fn period_dataset(ctx: &Context, draft: &PeriodDraft) -> Result<Dataset> {
    check_weekdays(&draft.weekdays)?;
    if draft
        .expected
        .input
        .periods
        .iter()
        .any(|p| p.id == draft.period.id)
    {
        return Err(Error::new("invalid", "Periodenkennung ist bereits vergeben.").into());
    }
    let mut input = draft.expected.input.clone();
    input.periods.push(draft.period.clone());
    let mut used = used_ids(&draft.expected);
    used.insert(draft.period.id.clone());
    for offer in &draft.offers {
        used.insert(offer.id.clone());
    }
    let mut day_ids = std::collections::HashMap::new();
    for weekday in &draft.weekdays {
        let id = fresh_id(ctx, &mut used)?;
        input.days.push(Day {
            id: id.clone(),
            period_id: draft.period.id.clone(),
            weekday: *weekday,
        });
        day_ids.insert(*weekday, id);
    }
    for offer in draft.offers.iter().filter(|o| o.selected) {
        ctx.check()?;
        let day_id=offer.weekday.and_then(|day|day_ids.get(&day)).ok_or_else(||Error::new("invalid","Jedes ausgewählte Angebot benötigt einen Veranstaltungstag; zuordnen oder abwählen.").at("offers"))?;
        input.offers.push(Offer {
            id: offer.id.clone(),
            day_id: day_id.clone(),
            course_id: offer.course_id.clone(),
            variant: offer.variant.clone(),
        });
        input.restrictions.extend(
            offer
                .conditions
                .iter()
                .cloned()
                .map(|condition| Restriction {
                    offer_id: offer.id.clone(),
                    condition,
                }),
        );
    }
    for year in input
        .student_years
        .iter()
        .filter(|y| y.start_year == draft.period.start_year && y.status == StudentStatus::Active)
    {
        ctx.check()?;
        input.participations.push(Participation {
            period_id: draft.period.id.clone(),
            student_id: year.student_id.clone(),
        });
    }
    Ok(input)
}

pub(super) fn check_weekdays(weekdays: &[i64]) -> Result<()> {
    let mut seen = HashSet::new();
    if weekdays
        .iter()
        .any(|d| !(1..=7).contains(d) || !seen.insert(*d))
    {
        return Err(Error::new(
            "invalid",
            "Veranstaltungstage müssen unterschiedliche Wochentage von 1 bis 7 sein.",
        )
        .at("weekdays")
        .into());
    }
    Ok(())
}
fn used_ids(snapshot: &Snapshot) -> HashSet<String> {
    snapshot
        .input
        .periods
        .iter()
        .map(|p| p.id.clone())
        .chain(snapshot.input.days.iter().map(|d| d.id.clone()))
        .chain(snapshot.input.offers.iter().map(|o| o.id.clone()))
        .collect()
}
fn fresh_id(ctx: &Context, used: &mut HashSet<String>) -> Result<String> {
    for _ in 0..16 {
        ctx.check()?;
        let id = super::new_id()?;
        if used.insert(id.clone()) {
            return Ok(id);
        }
    }
    Err(Error::new("internal", "Keine eindeutige Kennung erzeugt.").into())
}
