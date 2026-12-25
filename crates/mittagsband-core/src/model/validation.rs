use std::collections::{HashMap, HashSet};

use anyhow::{Context as _, Result, bail};

use super::*;
use crate::{
    context::Context,
    domain::id_valid,
    validation::{period_issues, unmet_condition},
};

fn unique<'a, T>(
    ctx: &Context,
    values: &'a [T],
    id: impl Fn(&'a T) -> &'a str,
    kind: &str,
) -> Result<HashMap<&'a str, &'a T>> {
    let mut result = HashMap::new();
    for value in values {
        ctx.check()?;
        let key = id(value);
        if !id_valid(key) || result.insert(key, value).is_some() {
            bail!("{kind} {key:?}: ungültige oder mehrfache ID")
        }
    }
    Ok(result)
}

/// Validate a complete planning input, including wish eligibility.
pub fn validate(ctx: &Context, d: &Dataset) -> Result<()> {
    ctx.check()?;
    if d.schema_version != SCHEMA_VERSION {
        bail!(
            "Nicht unterstützte schema_version {}: erwartet {SCHEMA_VERSION}",
            d.schema_version
        )
    }
    let mut years = HashSet::new();
    for year in &d.school_years {
        ctx.check()?;
        // Both calendar years must be expressible as four-digit ISO dates.
        if !valid_start_year(year.start_year) || !years.insert(year.start_year) {
            bail!(
                "Schuljahr {}: ungültiges oder mehrfaches Startjahr",
                year.start_year
            )
        }
    }
    let students = unique(ctx, &d.students, |v| &v.id, "Schüler")?;
    for student in &d.students {
        ctx.check()?;
        if student.first_name.trim().is_empty()
            || student.last_name.trim().is_empty()
            || student.gender.trim().is_empty()
        {
            bail!(
                "Schüler {}: Vorname, Nachname und Geschlecht sind erforderlich",
                student.id
            )
        }
    }
    let mut student_years = HashMap::new();
    for year in &d.student_years {
        ctx.check()?;
        if !students.contains_key(year.student_id.as_str())
            || !years.contains(&year.start_year)
            || !valid_grade(year.grade)
            || student_years
                .insert((year.start_year, year.student_id.as_str()), year)
                .is_some()
        {
            bail!(
                "Schüler im Schuljahr {} / {}: Referenz, Klassenstufe oder Eindeutigkeit ungültig",
                year.start_year,
                year.student_id
            )
        }
        if year.home_group.trim() != year.home_group {
            // Lists are grouped by this name, and nobody would see the difference.
            bail!(
                "Schüler im Schuljahr {} / {}: Stammgruppe hat Leerraum am Rand",
                year.start_year,
                year.student_id
            )
        }
    }
    let periods = unique(ctx, &d.periods, |v| &v.id, "Periode")?;
    for period in &d.periods {
        ctx.check()?;
        if !years.contains(&period.start_year) {
            bail!("Periode {}: unbekanntes Schuljahr", period.id)
        }
        if let Some((_, issue)) = period_field_issues(ctx, period)?.first() {
            bail!("Periode {}: {issue}", period.id)
        }
    }
    let mut ordered: Vec<_> = d.periods.iter().collect();
    ordered.sort_by_key(|period| &period.start);
    for pair in ordered.windows(2) {
        ctx.check()?;
        if pair[0].end >= pair[1].start {
            bail!("Perioden {} und {} überlappen sich", pair[0].id, pair[1].id)
        }
    }
    let mut participations = HashSet::new();
    for participant in &d.participations {
        ctx.check()?;
        let period = periods
            .get(participant.period_id.as_str())
            .context("Teilnahme: unbekannte Periode")?;
        if !student_years.contains_key(&(period.start_year, participant.student_id.as_str()))
            || !participations.insert((
                participant.period_id.as_str(),
                participant.student_id.as_str(),
            ))
        {
            bail!(
                "Teilnahme {} / {}: Schüler im Schuljahr fehlt oder Teilnahme mehrfach",
                participant.period_id,
                participant.student_id
            )
        }
    }
    let courses = unique(ctx, &d.courses, |v| &v.id, "Kurs")?;
    let mut course_names = HashSet::new();
    for course in &d.courses {
        ctx.check()?;
        let name = course.name.as_str();
        if name.trim() != name {
            // Courses are found by their name, and nobody would see the difference.
            bail!("Kurs {}: Name hat Leerraum am Rand", course.id)
        }
        if name.is_empty() || !course_names.insert(name) {
            bail!("Kurs {}: Name fehlt oder ist mehrfach vergeben", course.id)
        }
    }
    unique(ctx, &d.course_aliases, |v| &v.id, "Kursalias")?;
    for alias in &d.course_aliases {
        ctx.check()?;
        if !courses.contains_key(alias.course_id.as_str())
            || courses.contains_key(alias.id.as_str())
        {
            bail!(
                "Kursalias {}: ungültige Kursreferenz oder kollidierende ID",
                alias.id
            )
        }
    }
    let days = unique(ctx, &d.days, |v| &v.id, "Veranstaltungstag")?;
    let mut weekdays = HashSet::new();
    for day in &d.days {
        ctx.check()?;
        if !periods.contains_key(day.period_id.as_str())
            || !(1..=7).contains(&day.weekday)
            || !weekdays.insert((day.period_id.as_str(), day.weekday))
        {
            bail!(
                "Veranstaltungstag {}: Periode, Wochentag oder Eindeutigkeit ungültig",
                day.id
            )
        }
    }
    let offers = unique(ctx, &d.offers, |v| &v.id, "Kursangebot")?;
    for offer in &d.offers {
        ctx.check()?;
        if !days.contains_key(offer.day_id.as_str())
            || !courses.contains_key(offer.course_id.as_str())
        {
            bail!(
                "Kursangebot {}: ungültiger Kurs oder Veranstaltungstag",
                offer.id
            )
        }
    }
    let mut conditions = HashSet::new();
    for restriction in &d.restrictions {
        ctx.check()?;
        if !offers.contains_key(restriction.offer_id.as_str()) {
            bail!("Teilnahmebedingung: unbekanntes Angebot")
        }
        if let Some(issue) = condition_issue(&restriction.condition) {
            bail!("Angebot {}: {issue}", restriction.offer_id);
        }
        let (kind, name) = match &restriction.condition {
            Condition::MaxParticipants { .. } => ("max_participants", ""),
            Condition::Grades { .. } => ("grades", ""),
            Condition::Genders { .. } => ("genders", ""),
            Condition::Attribute { attribute, .. } => ("attribute", attribute.as_str()),
        };
        if !conditions.insert((restriction.offer_id.as_str(), kind, name)) {
            bail!(
                "Angebot {}: mehrfache Teilnahmebedingung",
                restriction.offer_id
            )
        }
    }
    let mut offer_conditions = HashMap::<_, Vec<_>>::new();
    for r in &d.restrictions {
        offer_conditions
            .entry(r.offer_id.as_str())
            .or_default()
            .push(&r.condition);
    }
    let mut priorities = HashSet::new();
    let mut chosen = HashSet::new();
    for wish in &d.wishes {
        ctx.check()?;
        let day = days
            .get(wish.day_id.as_str())
            .context("Wunsch: unbekannter Veranstaltungstag")?;
        let offer = offers
            .get(wish.offer_id.as_str())
            .context("Wunsch: unbekanntes Angebot")?;
        let period = periods
            .get(day.period_id.as_str())
            .context("Wunsch: unbekannte Periode")?;
        if offer.day_id != day.id
            || !participations.contains(&(period.id.as_str(), wish.student_id.as_str()))
            || !(1..=period.max_wishes).contains(&wish.priority)
            || !priorities.insert((
                wish.student_id.as_str(),
                wish.day_id.as_str(),
                wish.priority,
            ))
            || !chosen.insert((
                wish.student_id.as_str(),
                wish.day_id.as_str(),
                wish.offer_id.as_str(),
            ))
        {
            bail!(
                "Wunsch {} / {}: Teilnahme, Angebot oder Priorität ungültig",
                wish.student_id,
                wish.day_id
            )
        }
        let student = students
            .get(wish.student_id.as_str())
            .context("Wunsch: unbekannter Schüler")?;
        let year = student_years
            .get(&(period.start_year, wish.student_id.as_str()))
            .context("Wunsch: Schuljahresdaten fehlen")?;
        for condition in offer_conditions
            .get(offer.id.as_str())
            .into_iter()
            .flatten()
        {
            ctx.check()?;
            if let Some(reason) = unmet_condition(student, year, condition) {
                bail!(
                    "Wunsch {} / {}: Teilnahmebedingung für {} nicht erfüllt: {reason}",
                    wish.student_id,
                    wish.day_id,
                    wish.offer_id
                )
            }
        }
    }
    ctx.check()
}

pub fn valid_start_year(year: i16) -> bool {
    (1000..=9998).contains(&year)
}

/// School year a period belongs to by its first day: from 1 July the new school year counts.
pub fn start_year_of(date: &str) -> Option<i16> {
    let date: jiff::civil::Date = date.parse().ok()?;
    let year = date.year() - i16::from(date.month() < 7);
    valid_start_year(year).then_some(year)
}

/// Shared field validation for a period form and the complete dataset.
pub fn period_field_issues(
    ctx: &Context,
    period: &Period,
) -> Result<Vec<(crate::validation::PeriodField, String)>> {
    use crate::validation::PeriodField;
    let mut issues = period_issues(ctx, period)?
        .into_iter()
        .map(|issue| (issue.field(), issue.to_string()))
        .collect::<Vec<_>>();
    let lower = format!("{}-01-01", period.start_year);
    let upper = format!("{}-12-31", i32::from(period.start_year) + 1);
    for (field, date) in [
        (PeriodField::Start, &period.start),
        (PeriodField::End, &period.end),
    ] {
        if !issues.iter().any(|(f, _)| *f == field) && (date < &lower || date > &upper) {
            issues.push((
                field,
                format!("Zeitraum muss zwischen {lower} und {upper} liegen."),
            ));
        }
    }
    Ok(issues)
}

pub fn condition_issue(condition: &Condition) -> Option<&'static str> {
    match condition {
        Condition::MaxParticipants { value } if !(0..=1_000_000_000).contains(value) => {
            Some("Teilnehmergrenze zwischen 0 und 1000000000 eingeben.")
        }
        Condition::Grades { value }
            if value.is_empty() || value.iter().any(|v| !valid_grade(*v)) =>
        {
            Some("Klassenstufen von 1 bis 10 eingeben.")
        }
        Condition::Genders { value }
            if value.is_empty() || value.iter().any(|v| v.trim().is_empty()) =>
        {
            Some("Nichtleere Geschlechtswerte eingeben.")
        }
        Condition::Attribute { attribute, .. } if !id_valid(attribute) => {
            Some("Einen gültigen Attributnamen eingeben.")
        }
        _ => None,
    }
}

pub fn valid_grade(grade: i64) -> bool {
    (1..=10).contains(&grade)
}
