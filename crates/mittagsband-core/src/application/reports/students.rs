//! Students of a period or a school year.
use super::{Page, PeriodIndex, Reader, find_home_group, is_false, missing, unknown};
use crate::{
    application::Error,
    domain::{Attributes, JsonValue},
    model::{self, Student, StudentStatus, StudentYear, student_sort_key},
};
use anyhow::Result;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct StudentQuery {
    /// Teilnehmer dieser Periode. Genau eines von `period_id` und `start_year` angeben.
    pub period_id: Option<String>,
    /// Alle Schüler dieses Schuljahres, auch ohne Teilnahme; 2026 steht für 2026/27.
    #[cfg_attr(feature = "schema", schemars(with = "Option<i64>"))]
    pub start_year: Option<i16>,
    /// Bestandteile von Vor- oder Nachname in beliebiger Reihenfolge, etwa „anna bau“. Groß- und Kleinschreibung zählt nicht.
    pub name: Option<String>,
    /// Klassenstufen von 1 bis 10, etwa [5, 6].
    pub grades: Option<Vec<i64>>,
    /// Name der Stammgruppe, etwa „Koalas“; leerer Text für Schüler ohne Stammgruppe. Groß- und Kleinschreibung zählt nur, wenn sich Gruppen allein darin unterscheiden.
    pub home_group: Option<String>,
    /// Status im Schuljahr.
    pub status: Option<StudentStatus>,
    /// Name eines Merkmals. Es gilt der Wert des Schuljahres, sonst der dauerhafte.
    pub attribute: Option<String>,
    /// Gesuchter Wert zu `attribute`: true, false, Zahl oder Text; ohne Angabe true. „ja“, 1 und true sind verschieden.
    #[serde(default, deserialize_with = "present")]
    #[cfg_attr(feature = "schema", schemars(with = "Option<AttributeValue>"))]
    pub attribute_value: Option<JsonValue>,
    /// true: nur Teilnehmer ohne Wunsch, mit `weekday` ohne Wunsch an diesem Tag, sonst ohne jeden Wunsch. Braucht `period_id`.
    pub without_wishes: Option<bool>,
    /// Wochentag für `without_wishes`: 1 = Montag bis 7 = Sonntag.
    #[cfg_attr(feature = "schema", schemars(range(min = 1, max = 7)))]
    pub weekday: Option<i64>,
    /// Weitere Angaben je Schüler, nur wenn die Antwort sie nennen soll. Zum Eingrenzen genügen `attribute` und `home_group`; ein unbekannter Name wird mit der Liste der vorhandenen beantwortet.
    pub include: Option<Vec<StudentField>>,
    /// Einträge je Seite, 1 bis 200; ohne Angabe 50.
    #[serde(skip_serializing)]
    #[cfg_attr(feature = "schema", schemars(range(min = 1, max = 200)))]
    pub limit: Option<usize>,
    /// `next_cursor` der vorherigen Seite bei sonst gleicher Abfrage.
    #[serde(skip_serializing)]
    pub cursor: Option<String>,
}

/// Keeps an explicit `null` apart from a missing field.
fn present<'de, D: Deserializer<'de>>(value: D) -> Result<Option<JsonValue>, D::Error> {
    JsonValue::deserialize(value).map(Some)
}

/// What an attribute can be compared with. Nested values are only possible in import files and
/// cannot be searched for.
#[cfg(feature = "schema")]
#[derive(schemars::JsonSchema)]
#[serde(untagged)]
#[expect(dead_code, reason = "only describes the accepted JSON")]
enum AttributeValue {
    Bool(bool),
    Number(f64),
    Text(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum StudentField {
    Gender,
    HomeGroup,
    Attributes,
}

#[derive(Clone, Debug, Serialize)]
pub struct StudentList {
    pub revision: String,
    pub start_year: i16,
    #[serde(flatten)]
    pub page: Page<StudentEntry>,
}

#[derive(Clone, Debug, Serialize)]
pub struct StudentEntry {
    pub student_id: String,
    pub first_name: String,
    pub last_name: String,
    pub grade: i64,
    pub status: StudentStatus,
    /// Another student of the school year has the same name.
    #[serde(skip_serializing_if = "is_false")]
    pub same_name_exists: bool,
    /// Periods of the school year the student takes part in; only without `period_id`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub period_ids: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gender: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub home_group: Option<String>,
    /// Permanent attributes; those of the school year take precedence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attributes: Option<Attributes>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub year_attributes: Option<Attributes>,
}

type Record<'a> = (&'a Student, &'a StudentYear);

impl Reader {
    pub fn find_students(&self, query: &StudentQuery) -> Result<StudentList> {
        self.start(query, query.cursor.as_deref())?;
        let input = self.input();
        let period = query.period_id.as_deref().map(|id| self.period(id));
        let period = period.transpose()?;
        let start_year = match (period, query.start_year) {
            (Some(period), None) => period.start_year,
            (None, Some(year)) if input.school_years.iter().any(|y| y.start_year == year) => year,
            (None, Some(_)) => return Err(missing("Schuljahr nicht gefunden.", "start_year")),
            _ => {
                let message = "Bitte genau eines von period_id und start_year angeben.";
                return Err(Error::new("invalid", message).at("period_id").into());
            }
        };
        let students: HashMap<_, _> = input.students.iter().map(|s| (s.id.as_str(), s)).collect();
        let years = (input.student_years.iter()).filter(|y| y.start_year == start_year);
        let mut records: Vec<Record<'_>> = years
            .filter_map(|y| Some((*students.get(y.student_id.as_str())?, y)))
            .collect();
        records.sort_by_key(|(student, _)| student_sort_key(student));
        let mut names = HashMap::<_, usize>::new();
        for (student, _) in &records {
            *names.entry(full_name(student)).or_default() += 1;
        }

        self.keep_matching(query, &mut records)?;
        let index = period.map(|period| PeriodIndex::new(input, period));
        if let Some(index) = &index {
            let participants = index.participants();
            let participants: HashSet<_> = participants.iter().map(|s| s.id.as_str()).collect();
            records.retain(|(student, _)| participants.contains(student.id.as_str()));
        }
        self.keep_without_wishes(query, index.as_ref(), &mut records)?;

        let mut periods = HashMap::<_, Vec<_>>::new();
        if index.is_none() {
            let own = input.periods.iter().filter(|p| p.start_year == start_year);
            let own: HashSet<_> = own.map(|p| p.id.as_str()).collect();
            for p in &input.participations {
                if own.contains(p.period_id.as_str()) {
                    let list = periods.entry(p.student_id.as_str()).or_default();
                    list.push(p.period_id.clone());
                }
            }
        }
        let shown = |field| query.include.iter().flatten().any(|f| *f == field);
        let entry = |(student, year): Record<'_>| StudentEntry {
            student_id: student.id.clone(),
            first_name: student.first_name.clone(),
            last_name: student.last_name.clone(),
            grade: year.grade,
            status: year.status,
            same_name_exists: names[&full_name(student)] > 1,
            period_ids: (index.is_none())
                .then(|| periods.remove(student.id.as_str()).unwrap_or_default()),
            gender: shown(StudentField::Gender).then(|| student.gender.clone()),
            home_group: shown(StudentField::HomeGroup).then(|| year.home_group.clone()),
            attributes: shown(StudentField::Attributes).then(|| student.attributes.clone()),
            year_attributes: shown(StudentField::Attributes).then(|| year.attributes.clone()),
        };
        let page = self.page(records, query, query.cursor.as_deref(), query.limit, entry)?;
        Ok(StudentList {
            revision: self.revision.clone(),
            start_year,
            page,
        })
    }

    fn keep_matching(&self, query: &StudentQuery, records: &mut Vec<Record<'_>>) -> Result<()> {
        // Each name is looked up among all students, so that a combination without a match stays an
        // empty list and does not pass for a mistake.
        let groups = records.iter().map(|(_, y)| y.home_group.as_str()).collect();
        let group = query.home_group.as_deref();
        let group = group.map(|name| find_home_group(&groups, name));
        let group = group.transpose()?;
        if let Some(name) = &query.attribute {
            let wanted = match &query.attribute_value {
                None => JsonValue::Bool(true),
                Some(
                    value @ (JsonValue::Bool(_) | JsonValue::Number(_) | JsonValue::String(_)),
                ) => value.clone(),
                Some(_) => {
                    let message = "Suchen lässt sich nur nach true, false, einer Zahl oder einem Text. Ohne attribute_value gilt true.";
                    return Err(Error::new("invalid", message).at("attribute_value").into());
                }
            };
            let own = |(student, year): &Record<'_>| {
                student.attributes.contains_key(name) || year.attributes.contains_key(name)
            };
            if !records.iter().any(own) {
                let names = records.iter();
                let names = names.flat_map(|(s, y)| s.attributes.keys().chain(y.attributes.keys()));
                let names = names.map(String::as_str).collect();
                return Err(unknown("Merkmal", "attribute", &names));
            }
            records.retain(|(student, year)| {
                model::attribute(student, year, name)
                    .is_some_and(|value| crate::domain::equal(value, &wanted))
            });
        } else if query.attribute_value.as_ref().is_some_and(|v| !v.is_null()) {
            // Without a name `null` is harmless: some agents send every optional field that way.
            let message = "attribute_value braucht den Namen des Merkmals in attribute.";
            return Err(Error::new("invalid", message).at("attribute").into());
        }
        if let Some(group) = group {
            records.retain(|(_, year)| year.home_group == group);
        }
        if let Some(name) = &query.name {
            let words = name.split([' ', ',']).filter(|w| !w.is_empty());
            let words: Vec<_> = words.map(str::to_lowercase).collect();
            records.retain(|(student, _)| {
                let full = full_name(student);
                words.iter().all(|word| full.contains(word))
            });
        }
        if let Some(grades) = &query.grades {
            records.retain(|(_, year)| grades.contains(&year.grade));
        }
        if let Some(status) = query.status {
            records.retain(|(_, year)| year.status == status);
        }
        Ok(())
    }

    fn keep_without_wishes(
        &self,
        query: &StudentQuery,
        index: Option<&PeriodIndex<'_>>,
        records: &mut Vec<Record<'_>>,
    ) -> Result<()> {
        if query.without_wishes != Some(true) {
            if query.weekday.is_some() {
                let message = "weekday gilt hier nur zusammen mit without_wishes.";
                return Err(Error::new("invalid", message).at("weekday").into());
            }
            return Ok(());
        }
        let Some(index) = index else {
            let message = "without_wishes braucht eine Periode in period_id.";
            return Err(Error::new("invalid", message).at("period_id").into());
        };
        index.check_weekday(query.weekday)?;
        let wishes = self.input().wishes.iter().filter(|w| {
            let weekday = index.weekdays.get(w.day_id.as_str());
            weekday.is_some_and(|day| query.weekday.is_none_or(|wanted| wanted == *day))
        });
        let wishing: HashSet<_> = wishes.map(|w| w.student_id.as_str()).collect();
        records.retain(|(student, _)| !wishing.contains(student.id.as_str()));
        Ok(())
    }
}

fn full_name(student: &Student) -> String {
    student.display_name().to_lowercase()
}
