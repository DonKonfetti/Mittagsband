//! Schuljahre, Perioden, Kurse und Angebote pflegen. Alle Regeln prüft der Kern.
use crate::app::{App, Ask, Reply, day_id};
use anyhow::Result;
use mittagsband_core::{
    application::{self, Error, Service},
    context::Context,
    domain::{Course, Day, JsonValue, Offer, Score},
    model::{self, Condition, Dataset, Period, Restriction, StudentStatus},
    store::Snapshot,
    validation::PeriodField,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, sync::Arc};

#[derive(Clone, Debug, Deserialize)]
pub struct PeriodInput {
    pub id: Option<String>,
    pub name: String,
    pub start: String,
    pub end: String,
    pub days: Vec<i64>,
    pub wishes: i64,
    /// Periode, deren Kurse eine neue Periode übernimmt.
    pub source: Option<String>,
    /// Bestätigte Übernahme, falls dabei ein neues Schuljahr entsteht.
    #[serde(default)]
    pub students: Vec<Takeover>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Takeover {
    pub id: String,
    pub grade: i64,
}

/// Was beim Anlegen einer Periode geschieht.
#[derive(Debug, Serialize)]
pub struct PeriodPlan {
    pub year: i16,
    /// Nur bei einem neuen Schuljahr mit einem früheren: das Schuljahr, aus dem Schüler kommen.
    pub source: Option<i16>,
    pub rows: Vec<TakeoverRow>,
}

#[derive(Debug, Serialize)]
pub struct TakeoverRow {
    pub id: String,
    pub previous: i64,
    pub grade: i64,
    pub selected: bool,
    pub leaves: bool,
    pub status: StudentStatus,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CourseInput {
    pub id: Option<String>,
    pub name: String,
    pub lead: String,
    pub period: String,
    /// Nur für neue Kurse: Tage und Plätze der ersten Angebote.
    #[serde(default)]
    pub days: Vec<i64>,
    pub cap: Option<i64>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct OfferInput {
    pub id: Option<String>,
    pub course: String,
    pub period: String,
    pub day: i64,
    pub cap: Option<i64>,
    pub grades: Vec<i64>,
    pub genders: Vec<String>,
    pub marks: Vec<String>,
}

/// Fehler, den die Oberfläche direkt am genannten Feld zeigt.
fn field_error(field: &str, message: &str) -> anyhow::Error {
    let mut error = Error::new("invalid", message);
    error.field = Some(field.into());
    error.into()
}

fn missing(what: &str) -> anyhow::Error {
    Error::new("not_found", &format!("{what} nicht gefunden.")).into()
}

impl App {
    /// Eingaben prüfen und zeigen, was entstehen würde. Speichert nichts.
    pub fn plan_period(&self, input: &PeriodInput) -> Result<PeriodPlan> {
        let ctx = Context::background();
        let old = self.current()?;
        let year = model::start_year_of(&input.start)
            .ok_or_else(|| field_error("start", "Bitte ein gültiges Beginndatum eingeben."))?;
        check_period(&ctx, &old.input, &period(input, String::new(), year, &[]))?;
        let source = source_year(&old.input, year);
        let mut rows = vec![];
        if let Some(source) = source {
            let draft =
                Service::draft_school_year_from_source(&ctx, old.clone(), year, Some(source))?;
            for row in draft.rows() {
                let record = old.input.student_years.iter();
                let previous = record
                    .clone()
                    .find(|y| y.start_year == source && y.student_id == row.student_id())
                    .map_or(row.grade, |y| y.grade);
                // Zwischen den Schuljahren können Jahre fehlen; die Schüler sind dann weiter.
                let grade = previous + i64::from(year - source);
                rows.push(TakeoverRow {
                    id: row.student_id().into(),
                    previous,
                    grade: grade.min(10),
                    leaves: grade > 10,
                    selected: grade <= 10 && row.status == StudentStatus::Active,
                    status: row.status,
                });
            }
        }
        Ok(PeriodPlan { year, source, rows })
    }

    pub fn save_period(&self, input: &PeriodInput, confirmed: bool) -> Result<Reply> {
        let ask = Ask::unless(confirmed, Ask::OnLoss);
        match &input.id {
            Some(id) => self.change(ask, |ctx, old| {
                let data = edit_period(ctx, &old.input, id, input)?;
                self.service.prepare_change(ctx, old, data)
            }),
            None => self.change(ask, |ctx, old| self.new_period(ctx, old, input)),
        }
    }

    fn new_period(
        &self,
        ctx: &Context,
        old: &Arc<Snapshot>,
        input: &PeriodInput,
    ) -> Result<application::Review> {
        let start_year = model::start_year_of(&input.start)
            .ok_or_else(|| field_error("start", "Bitte ein gültiges Beginndatum eingeben."))?;
        let known = has_year(&old.input, start_year);
        let year = if known {
            None
        } else {
            let source = source_year(&old.input, start_year);
            let mut draft =
                Service::draft_school_year_from_source(ctx, old.clone(), start_year, source)?;
            for row in draft.rows_mut() {
                let chosen = input.students.iter().find(|s| s.id == row.student_id());
                row.selected = chosen.is_some();
                row.grade = chosen.map_or(row.grade, |s| s.grade);
            }
            Some(draft)
        };
        let base = match &year {
            Some(year) => Arc::new(year.preview()),
            None => old.clone(),
        };
        let mut draft = Service::draft_period_from(ctx, base, start_year, input.source.as_deref())?;
        draft.set_weekdays(input.days.clone())?;
        for offer in draft.offers_mut() {
            offer.selected = offer.weekday.is_some();
        }
        let id = draft.period.id.clone();
        draft.period = period(input, id, start_year, &draft.period.scores);
        check_period(ctx, &old.input, &draft.period)?;
        match &year {
            Some(year) => self
                .service
                .prepare_school_year_with_period(ctx, year, &draft),
            None => self.service.prepare_period(ctx, &draft),
        }
    }

    pub fn delete_period(&self, id: &str, confirmed: bool) -> Result<Reply> {
        self.change(Ask::unless(confirmed, Ask::Always), |ctx, old| {
            let mut data = old.input.clone();
            data.periods.retain(|p| p.id != id);
            if data.periods.len() == old.input.periods.len() {
                return Err(missing("Periode"));
            }
            forget_students(old, &mut data);
            self.service.prepare_change(ctx, old, data)
        })
    }

    /// Schuljahr samt Schülern löschen, die in keinem anderen Schuljahr vorkommen.
    pub fn delete_school_year(&self, year: i16, confirmed: bool) -> Result<Reply> {
        self.change(Ask::unless(confirmed, Ask::Always), |ctx, old| {
            if !has_year(&old.input, year) {
                return Err(missing("Schuljahr"));
            }
            let mut data = old.input.clone();
            data.school_years.retain(|y| y.start_year != year);
            data.student_years.retain(|y| y.start_year != year);
            data.periods.retain(|p| p.start_year != year);
            forget_students(old, &mut data);
            self.service.prepare_change(ctx, old, data)
        })
    }

    pub fn save_course(&self, input: &CourseInput, confirmed: bool) -> Result<Reply> {
        self.change(Ask::unless(confirmed, Ask::OnLoss), |ctx, old| {
            let data = edit_course(old, input)?;
            self.service.prepare_change(ctx, old, data)
        })
    }

    /// Kurs aus einer Periode entfernen. Ein nirgends mehr angebotener Kurs verschwindet ganz.
    pub fn remove_course(&self, period: &str, course: &str, confirmed: bool) -> Result<Reply> {
        self.change(Ask::unless(confirmed, Ask::Always), |ctx, old| {
            let mut data = old.input.clone();
            let in_period = |offer: &Offer| {
                let day = old.input.days.iter().find(|d| d.id == offer.day_id);
                day.is_some_and(|d| d.period_id == period)
            };
            data.offers
                .retain(|o| o.course_id != course || !in_period(o));
            remove_restrictions(&mut data);
            if !data.offers.iter().any(|o| o.course_id == course) {
                data.courses.retain(|c| c.id != course);
                // Aliase halten nur weitere Import-IDs dieses Kurses fest, der Import auch die eigene.
                data.course_aliases.retain(|a| a.course_id != course);
            }
            self.service.prepare_change(ctx, old, data)
        })
    }

    pub fn save_offer(&self, input: &OfferInput, confirmed: bool) -> Result<Reply> {
        self.change(Ask::unless(confirmed, Ask::OnLoss), |ctx, old| {
            let data = edit_offer(old, input)?;
            self.service.prepare_change(ctx, old, data)
        })
    }

    pub fn delete_offer(&self, id: &str, confirmed: bool) -> Result<Reply> {
        self.change(Ask::unless(confirmed, Ask::Always), |ctx, old| {
            let mut data = old.input.clone();
            data.offers.retain(|o| o.id != id);
            remove_restrictions(&mut data);
            self.service.prepare_change(ctx, old, data)
        })
    }

    /// Schüler aus einem Schuljahr entfernen. Andere Schuljahre bleiben erhalten; verweist
    /// danach nichts mehr auf den Schüler, wird er ganz gelöscht.
    pub fn remove_student(&self, id: &str, year: i16, confirmed: bool) -> Result<Reply> {
        self.change(Ask::unless(confirmed, Ask::Always), |ctx, old| {
            let mut data = old.input.clone();
            data.student_years
                .retain(|y| y.start_year != year || y.student_id != id);
            let periods = old.input.periods.iter().filter(|p| p.start_year == year);
            let periods: Vec<_> = periods.map(|p| p.id.as_str()).collect();
            data.participations
                .retain(|p| p.student_id != id || !periods.contains(&p.period_id.as_str()));
            forget_students(old, &mut data);
            self.service.prepare_change(ctx, old, data)
        })
    }
}

/// Schüler ganz löschen, deren letzte Schuljahresdaten oder letzter Laufnachweis mit dieser
/// Änderung entfallen. Wer schon vorher nirgends vorkam, bleibt unberührt.
fn forget_students(old: &Snapshot, data: &mut Dataset) {
    let before = old.student_delete_blocks();
    let mut runs = old.allocation_runs.clone();
    runs.retain(|r| data.periods.iter().any(|p| p.id == r.period_id));
    let rest = Snapshot {
        input: data.clone(),
        allocation_runs: runs,
        ..Default::default()
    };
    let blocks = rest.student_delete_blocks();
    data.students
        .retain(|s| blocks.contains_key(s.id.as_str()) || !before.contains_key(s.id.as_str()));
}

fn has_year(data: &Dataset, year: i16) -> bool {
    data.school_years.iter().any(|y| y.start_year == year)
}

/// Jüngstes früheres Schuljahr, falls `year` noch nicht existiert.
fn source_year(data: &Dataset, year: i16) -> Option<i16> {
    if has_year(data, year) {
        return None;
    }
    let years = data.school_years.iter().map(|y| y.start_year);
    years.filter(|y| *y < year).max()
}

fn period(input: &PeriodInput, id: String, start_year: i16, scores: &[Score]) -> Period {
    Period {
        id,
        start_year,
        name: input.name.trim().into(),
        start: input.start.clone(),
        end: input.end.clone(),
        max_wishes: input.wishes,
        scores: scores_for(input.wishes, scores),
    }
}

/// Punktewerte an die Zahl der Wünsche anpassen: Jeder weitere Wunsch zählt halb so viel.
/// Vorhandene Werte bleiben erhalten, auch wenn es mehr sind, als das Formular anbietet.
fn scores_for(wishes: i64, known: &[Score]) -> Vec<Score> {
    let wishes = usize::try_from(wishes).unwrap_or(0);
    let wishes = wishes.min(known.len().max(20));
    let two = Score("2".into()).rat();
    let mut scores: Vec<_> = known.iter().take(wishes).cloned().collect();
    while scores.len() < wishes {
        let next = match scores.last().map(Score::try_rat) {
            Some(Ok(last)) => Score::from_rat(&(last / two.clone())),
            _ => Score("1".into()),
        };
        scores.push(next);
    }
    scores
}

fn check_period(ctx: &Context, data: &Dataset, period: &Period) -> Result<()> {
    if let Some((field, message)) = model::period_field_issues(ctx, period)?.first() {
        let field = match field {
            PeriodField::Name => "name",
            PeriodField::Start => "start",
            PeriodField::End => "end",
            PeriodField::WishLimit | PeriodField::Scores => "wishes",
        };
        return Err(field_error(field, message));
    }
    let mut others = data.periods.iter().filter(|p| p.id != period.id);
    if let Some(other) = others.find(|p| p.start <= period.end && period.start <= p.end) {
        let message = format!(
            "Überschneidet sich mit „{}“ ({} bis {}).",
            other.name, other.start, other.end
        );
        return Err(field_error("start", &message));
    }
    Ok(())
}

fn edit_period(ctx: &Context, old: &Dataset, id: &str, input: &PeriodInput) -> Result<Dataset> {
    let mut data = old.clone();
    let known = data.periods.iter_mut().find(|p| p.id == id);
    let known = known.ok_or_else(|| missing("Periode"))?;
    let next = period(input, id.into(), known.start_year, &known.scores);
    check_period(ctx, old, &next)?;
    // Das Schuljahr einer Periode steht fest. Bestand aus der CLI darf vom 1. Juli abweichen,
    // solange der Beginn nicht auf die andere Seite wechselt.
    let year = model::start_year_of(&next.start);
    if let Some(year) = year
        && year != known.start_year
        && model::start_year_of(&known.start) != Some(year)
    {
        let message = format!(
            "Mit diesem Beginn gehört die Periode zum Schuljahr {year}/{:02}. Das Schuljahr einer Periode lässt sich nicht ändern; legen Sie dafür eine neue Periode an.",
            (year + 1) % 100
        );
        return Err(field_error("start", &message));
    }
    *known = next;
    let removed: Vec<_> = old
        .days
        .iter()
        .filter(|d| d.period_id == id && !input.days.contains(&d.weekday))
        .map(|d| d.id.as_str())
        .collect();
    data.days.retain(|d| !removed.contains(&d.id.as_str()));
    data.offers
        .retain(|o| !removed.contains(&o.day_id.as_str()));
    remove_restrictions(&mut data);
    for weekday in &input.days {
        if day_id(old, id, *weekday).is_err() {
            data.days.push(Day {
                id: application::new_id()?,
                period_id: id.into(),
                weekday: *weekday,
            });
        }
    }
    Ok(data)
}

fn edit_course(old: &Snapshot, input: &CourseInput) -> Result<Dataset> {
    let mut data = old.input.clone();
    let name = input.name.trim();
    if name.is_empty() {
        return Err(field_error("name", "Bitte einen Namen eingeben."));
    }
    let same = data
        .courses
        .iter()
        .find(|c| input.id.as_ref() != Some(&c.id) && c.name.to_lowercase() == name.to_lowercase())
        .map(|c| c.id.clone());
    if let Some(id) = &input.id {
        if same.is_some() {
            return Err(field_error("name", "Diesen Kurs gibt es schon."));
        }
        let course = data.courses.iter_mut().find(|c| c.id == *id);
        let course = course.ok_or_else(|| missing("Kurs"))?;
        course.name = name.into();
        course.leader = input.lead.trim().into();
        return Ok(data);
    }
    let days: Vec<_> = input
        .days
        .iter()
        .map(|day| day_id(&old.input, &input.period, *day))
        .collect::<Result<_>>()?;
    if days.is_empty() {
        return Err(field_error("days", "Bitte mindestens einen Tag wählen."));
    }
    let course_id = match same {
        // Aus einer anderen Periode bekannt: denselben Kurs hier ebenfalls anbieten.
        Some(id) => {
            let offered = data.offers.iter().filter(|o| o.course_id == id);
            let here = |day: &String| {
                let day = data.days.iter().find(|d| d.id == *day);
                day.is_some_and(|d| d.period_id == input.period)
            };
            if offered.map(|o| &o.day_id).any(here) {
                return Err(field_error("name", "Diesen Kurs gibt es schon."));
            }
            let course = data.courses.iter_mut().find(|c| c.id == id);
            if let Some(course) = course
                && !input.lead.trim().is_empty()
            {
                course.leader = input.lead.trim().into();
            }
            id
        }
        None => {
            let id = application::new_id()?;
            data.courses.push(Course {
                id: id.clone(),
                name: name.into(),
                leader: input.lead.trim().into(),
            });
            id
        }
    };
    for day in days {
        let id = application::new_id()?;
        if let Some(value) = input.cap {
            data.restrictions.push(Restriction {
                offer_id: id.clone(),
                condition: Condition::MaxParticipants { value },
            });
        }
        data.offers.push(Offer {
            id,
            day_id: day,
            course_id: course_id.clone(),
            variant: String::new(),
        });
    }
    Ok(data)
}

fn edit_offer(old: &Snapshot, input: &OfferInput) -> Result<Dataset> {
    let mut data = old.input.clone();
    let id = match &input.id {
        Some(id) if data.offers.iter().any(|o| o.id == *id) => id.clone(),
        Some(_) => return Err(missing("Kursangebot")),
        None => {
            let id = application::new_id()?;
            data.offers.push(Offer {
                id: id.clone(),
                day_id: day_id(&old.input, &input.period, input.day)?,
                course_id: input.course.clone(),
                variant: String::new(),
            });
            id
        }
    };
    let before: Vec<_> = data
        .restrictions
        .iter()
        .filter(|r| r.offer_id == id)
        .map(|r| r.condition.clone())
        .collect();
    let mut next = vec![];
    next.extend(input.cap.map(|value| Condition::MaxParticipants { value }));
    if !input.grades.is_empty() {
        let mut value = input.grades.clone();
        value.sort_unstable();
        next.push(Condition::Grades { value });
    }
    if !input.genders.is_empty() {
        let value = input.genders.clone();
        next.push(Condition::Genders { value });
    }
    next.extend(input.marks.iter().map(|mark| Condition::Attribute {
        attribute: mark.clone(),
        value: JsonValue::Bool(true),
    }));
    // Bedingungen, die das Formular nicht kennt, bleiben unverändert.
    let other = |c: &&Condition| matches!(c, Condition::Attribute { value, .. } if value.as_bool() != Some(true));
    next.extend(before.iter().filter(other).cloned());
    // Die gespeicherte Reihenfolge behalten, sonst veralten Ergebnisse ohne inhaltliche Änderung.
    for condition in &mut next {
        if let Some(known) = before.iter().find(|c| same_condition(c, condition)) {
            condition.clone_from(known);
        }
    }
    let same = before.len() == next.len() && next.iter().all(|c| before.contains(c));
    if !same {
        data.restrictions.retain(|r| r.offer_id != id);
        data.restrictions
            .extend(next.into_iter().map(|condition| Restriction {
                offer_id: id.clone(),
                condition,
            }));
    }
    Ok(data)
}

/// Klassen und Geschlechter sind Mengen; ihre Reihenfolge hat keine Bedeutung.
fn same_condition(a: &Condition, b: &Condition) -> bool {
    fn set<T: Ord>(values: &[T]) -> BTreeSet<&T> {
        values.iter().collect()
    }
    match (a, b) {
        (Condition::Grades { value: a }, Condition::Grades { value: b }) => set(a) == set(b),
        (Condition::Genders { value: a }, Condition::Genders { value: b }) => set(a) == set(b),
        _ => a == b,
    }
}

/// Bedingungen entfernter Angebote gehören nicht mehr zum Bestand.
fn remove_restrictions(data: &mut Dataset) {
    let offers: std::collections::HashSet<_> = data.offers.iter().map(|o| o.id.as_str()).collect();
    data.restrictions
        .retain(|r| offers.contains(r.offer_id.as_str()));
}
