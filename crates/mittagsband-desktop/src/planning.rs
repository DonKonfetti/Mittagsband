//! Schuljahre, Perioden, Kurse und Angebote pflegen. Alle Regeln stehen im Kern; hier werden
//! die Formulare in seine Operationen übersetzt.
use crate::app::{App, Ask, Reply};
use anyhow::Result;
use mittagsband_core::{
    application::{self, ConditionKind, Conditions, Error, Operation, Service},
    context::Context,
    domain::{JsonValue, Offer, Score},
    model::{self, Condition, Dataset, Period, StudentStatus},
    store::Snapshot,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Debug, Deserialize)]
pub struct PeriodInput {
    pub id: Option<String>,
    pub name: String,
    pub start: String,
    pub end: String,
    pub days: Vec<i64>,
    pub wishes: i64,
    /// Punkte für den zweiten Wunsch; ohne Bedeutung, wenn es nur einen gibt.
    pub second: Score,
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

impl App {
    /// Eingaben prüfen und zeigen, was entstehen würde. Speichert nichts.
    pub fn plan_period(&self, input: &PeriodInput) -> Result<PeriodPlan> {
        let ctx = Context::background();
        let old = self.current()?;
        let year = start_year(input)?;
        let period = Period {
            id: String::new(),
            start_year: year,
            name: input.name.trim().into(),
            start: input.start.clone(),
            end: input.end.clone(),
            max_wishes: input.wishes,
            scores: scores(&old.input, input),
        };
        application::check_period(&ctx, &old.input, &period).map_err(form_error)?;
        let draft = school_year(&ctx, &old, year)?;
        let source = draft.as_ref().and_then(|d| d.source_year());
        let rows = draft.iter().flat_map(|d| d.rows()).map(|row| TakeoverRow {
            id: row.student_id().into(),
            previous: row.previous_grade(),
            grade: row.grade,
            leaves: row.leaves(),
            selected: row.selected,
            status: row.status,
        });
        Ok(PeriodPlan {
            year,
            source,
            rows: rows.collect(),
        })
    }

    pub fn save_period(&self, input: &PeriodInput, confirmed: bool) -> Result<Reply> {
        self.operate(
            Ask::unless(confirmed, Ask::OnLoss),
            |ctx, old| match &input.id {
                Some(id) => Ok(vec![update_period(&old.input, id, input).into()]),
                None => new_period(ctx, old, input),
            },
        )
    }

    pub fn delete_period(&self, id: &str, confirmed: bool) -> Result<Reply> {
        self.operate(Ask::unless(confirmed, Ask::Always), |_, _| {
            let period_id = id.into();
            Ok(vec![application::DeletePeriod { period_id }.into()])
        })
    }

    /// Schuljahr samt Schülern löschen, die in keinem anderen Schuljahr vorkommen.
    pub fn delete_school_year(&self, year: i16, confirmed: bool) -> Result<Reply> {
        self.operate(Ask::unless(confirmed, Ask::Always), |_, _| {
            let start_year = year;
            Ok(vec![application::DeleteSchoolYear { start_year }.into()])
        })
    }

    pub fn save_course(&self, input: &CourseInput, confirmed: bool) -> Result<Reply> {
        self.operate(Ask::unless(confirmed, Ask::OnLoss), |_, _| {
            let (name, leader) = (input.name.clone(), Some(input.lead.clone()));
            Ok(vec![match &input.id {
                Some(id) => application::UpdateCourse {
                    course_id: id.clone(),
                    name: Some(name),
                    leader,
                }
                .into(),
                None => application::CreateCourse {
                    reference: provisional_id()?,
                    name,
                    leader,
                    period_id: Some(input.period.clone()),
                    weekdays: input.days.clone(),
                    max_participants: input.cap,
                }
                .into(),
            }])
        })
    }

    /// Kurs aus einer Periode entfernen. Ein nirgends mehr angebotener Kurs verschwindet ganz.
    pub fn remove_course(&self, period: &str, course: &str, confirmed: bool) -> Result<Reply> {
        self.operate(Ask::unless(confirmed, Ask::Always), |_, _| {
            let (course_id, period_id) = (course.into(), period.into());
            let operation = application::RemoveCourseFromPeriod {
                course_id,
                period_id,
            };
            Ok(vec![operation.into()])
        })
    }

    pub fn save_offer(&self, input: &OfferInput, confirmed: bool) -> Result<Reply> {
        self.operate(Ask::unless(confirmed, Ask::OnLoss), |_, old| {
            Ok(vec![set_offer(&old.input, input)?.into()])
        })
    }

    pub fn delete_offer(&self, id: &str, confirmed: bool) -> Result<Reply> {
        self.operate(Ask::unless(confirmed, Ask::Always), |_, _| {
            let offer_id = id.into();
            Ok(vec![application::DeleteOffer { offer_id }.into()])
        })
    }

    /// Schüler aus einem Schuljahr entfernen. Andere Schuljahre bleiben erhalten; verweist
    /// danach nichts mehr auf den Schüler, wird er ganz gelöscht.
    pub fn remove_student(&self, id: &str, year: i16, confirmed: bool) -> Result<Reply> {
        self.operate(Ask::unless(confirmed, Ask::Always), |_, _| {
            let (student_id, start_year) = (id.into(), year);
            let operation = application::RemoveStudentFromYear {
                student_id,
                start_year,
            };
            Ok(vec![operation.into()])
        })
    }
}

/// Kennungen aus einem Import dürfen beliebig lauten, daher keine festen Namen.
pub fn provisional_id() -> Result<String> {
    Ok(format!(
        "{}{}",
        application::PROVISIONAL,
        application::new_id()?
    ))
}

/// Der Kern nennt Felder seiner Operationen, die Oberfläche zeigt Fehler an denen ihres Formulars.
pub fn form_error(error: anyhow::Error) -> anyhow::Error {
    let mut known = match error.downcast::<application::OperationErrors>() {
        Ok(errors) => errors.first().error.clone(),
        Err(error) => match error.downcast::<Error>() {
            Ok(known) => known,
            Err(error) => return error,
        },
    };
    known.field = known.field.and_then(|field| {
        let field = match field.as_str() {
            "name" | "start" | "end" => return Some(field),
            "max_wishes" => "wishes",
            "scores" => "second",
            "weekdays" => "days",
            _ => return None,
        };
        Some(field.into())
    });
    known.into()
}

/// Punkte je Wunsch. Was die bearbeitete Periode oder die Quelle schon festlegt, bleibt erhalten,
/// solange der zweite Wunsch gleich viel zählt.
fn scores(old: &Dataset, input: &PeriodInput) -> Vec<Score> {
    let known = input.id.as_ref().or(input.source.as_ref());
    let known = old.periods.iter().find(|p| Some(&p.id) == known);
    let known = known.map_or(&[][..], |p| &p.scores);
    application::scores_with_second(input.wishes, known, &input.second)
}

fn start_year(input: &PeriodInput) -> Result<i16> {
    model::start_year_of(&input.start).ok_or_else(|| {
        let error = Error::new("invalid", "Bitte ein gültiges Beginndatum eingeben.");
        error.at("start").into()
    })
}

/// Entwurf des Schuljahres mit den Schülern des jüngsten früheren, falls es noch nicht existiert.
fn school_year(
    ctx: &Context,
    old: &Arc<Snapshot>,
    year: i16,
) -> Result<Option<application::SchoolYearDraft>> {
    if old.input.school_years.iter().any(|y| y.start_year == year) {
        return Ok(None);
    }
    let source = application::previous_school_year(&old.input, year);
    Service::draft_school_year_from_source(ctx, old.clone(), year, source).map(Some)
}

fn new_period(ctx: &Context, old: &Arc<Snapshot>, input: &PeriodInput) -> Result<Vec<Operation>> {
    let year = start_year(input)?;
    let mut operations = vec![];
    if let Some(draft) = school_year(ctx, old, year)? {
        let students = draft.rows().iter().map(|row| {
            let chosen = input.students.iter().find(|s| s.id == row.student_id());
            application::StudentTakeover {
                student_id: row.student_id().into(),
                selected: Some(chosen.is_some()),
                grade: chosen.map(|s| s.grade),
                ..Default::default()
            }
        });
        let operation = application::CreateSchoolYear {
            start_year: year,
            source_year: draft.source_year(),
            students: students.collect(),
        };
        operations.push(operation.into());
    }
    let weekday = |offer: &Offer| {
        let mut days = old.input.days.iter();
        let day =
            days.find(|d| d.id == offer.day_id && Some(&d.period_id) == input.source.as_ref());
        day.map(|d| d.weekday)
    };
    // Angebote an nicht gewählten Tagen entfallen; das Formular nennt vorher ihre Zahl.
    let offers = old.input.offers.iter();
    let offers = offers.filter(|o| weekday(o).is_some_and(|day| !input.days.contains(&day)));
    let offers = offers.map(|offer| application::OfferTakeover {
        source_offer_id: offer.id.clone(),
        selected: Some(false),
        ..Default::default()
    });
    let operation = application::CreatePeriod {
        reference: provisional_id()?,
        name: input.name.clone(),
        start: input.start.clone(),
        end: input.end.clone(),
        start_year: Some(year),
        source_period_id: input.source.clone(),
        weekdays: Some(input.days.clone()),
        max_wishes: Some(input.wishes),
        scores: Some(scores(&old.input, input)),
        offers: offers.collect(),
    };
    operations.push(operation.into());
    Ok(operations)
}

fn update_period(old: &Dataset, id: &str, input: &PeriodInput) -> application::UpdatePeriod {
    application::UpdatePeriod {
        period_id: id.into(),
        name: Some(input.name.clone()),
        start: Some(input.start.clone()),
        end: Some(input.end.clone()),
        weekdays: Some(input.days.clone()),
        max_wishes: Some(input.wishes),
        scores: Some(scores(old, input)),
    }
}

/// Das Formular nennt immer alle Bedingungen, die es kennt. Fehlt eine davon, entfällt sie;
/// alle übrigen bleiben unverändert.
fn set_offer(old: &Dataset, input: &OfferInput) -> Result<application::SetOffer> {
    let conditions = Conditions {
        max_participants: input.cap,
        grades: (!input.grades.is_empty()).then(|| input.grades.clone()),
        genders: (!input.genders.is_empty()).then(|| input.genders.clone()),
        attributes: (input.marks.iter())
            .map(|mark| (mark.clone(), JsonValue::Bool(true)))
            .collect(),
    };
    let Some(id) = &input.id else {
        return Ok(application::SetOffer {
            reference: Some(provisional_id()?),
            course_id: Some(input.course.clone()),
            period_id: Some(input.period.clone()),
            weekday: Some(input.day),
            conditions,
            ..Default::default()
        });
    };
    let (mut remove_conditions, mut remove_attribute_conditions) = (vec![], vec![]);
    for restriction in old.restrictions.iter().filter(|r| r.offer_id == *id) {
        match &restriction.condition {
            Condition::MaxParticipants { .. } if conditions.max_participants.is_none() => {
                remove_conditions.push(ConditionKind::MaxParticipants);
            }
            Condition::Grades { .. } if conditions.grades.is_none() => {
                remove_conditions.push(ConditionKind::Grades);
            }
            Condition::Genders { .. } if conditions.genders.is_none() => {
                remove_conditions.push(ConditionKind::Genders);
            }
            Condition::Attribute { attribute, value } => {
                let (known, wanted) = (
                    value.as_bool() == Some(true),
                    input.marks.contains(attribute),
                );
                if known && !wanted {
                    remove_attribute_conditions.push(attribute.clone());
                } else if !known && wanted {
                    // Das Formular darf eine Bedingung, die es nur anzeigt, nicht ersetzen.
                    let message = format!("Angebot {id}: mehrfache Teilnahmebedingung");
                    return Err(Error::new("invalid", &message).into());
                }
            }
            _ => {}
        }
    }
    Ok(application::SetOffer {
        offer_id: Some(id.clone()),
        conditions,
        remove_conditions,
        remove_attribute_conditions,
        ..Default::default()
    })
}
