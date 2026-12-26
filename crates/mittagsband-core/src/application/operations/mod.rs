//! Changes as a list of operations, applied one after the other and saved all or none.
//!
//! The desktop interface translates its forms into these operations; other adapters read them
//! from JSON. A missing field stays unchanged. An explicit `null` is an error, because it would
//! otherwise be ignored without notice.
//!
//! With the feature `schema`, the comments on the fields become the descriptions an agent reads.
//! They are therefore written in German. The agent sees all operations as one object, so a field
//! that means the same in several of them is described only once.
use super::{Error, Review, Service};
use crate::{
    context::Context,
    domain::{Attributes, JsonValue, Score, from_json_value},
    model::{Dataset, StudentStatus, Wish},
    store::{Losses, Snapshot},
};
use anyhow::Result;
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{MapAccess, Visitor, value::MapAccessDeserializer},
};
use std::{collections::BTreeMap, fmt, marker::PhantomData};

mod state;
#[cfg(test)]
mod tests;

/// Larger amounts belong into several changes or an import.
pub const MAX_OPERATIONS: usize = 500;

/// Provisional IDs start with this text. Only later operations of the same list may use them.
pub const PROVISIONAL: &str = "new:";

fn given<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// A structure that must be an object. serde would also read a list of its values, so that an
/// empty list would pass for "nothing changes".
struct Object<T>(T);
impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Fields<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for Fields<T> {
            type Value = T;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
                T::deserialize(MapAccessDeserializer::new(map))
            }
        }
        d.deserialize_map(Fields(PhantomData)).map(Self)
    }
}

fn object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Object::deserialize(d).map(|Object(value)| value)
}

fn objects<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Vec<T>, D::Error> {
    let list = Vec::<Object<T>>::deserialize(d)?;
    Ok(list.into_iter().map(|Object(value)| value).collect())
}

fn attributes<'de, D: Deserializer<'de>>(d: D) -> Result<Attributes, D::Error> {
    let mut value = crate::domain::deserialize_exact_value(d)?;
    let object = value.as_object_mut().map(std::mem::take);
    object.ok_or_else(|| serde::de::Error::custom("Attribute müssen ein JSON-Objekt sein"))
}

/// `source_year` proposes its students with a higher grade; `students` changes single proposals.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CreateSchoolYear {
    /// 2026 steht für 2026/27. create_period leitet es sonst aus start ab: Ab 1. Juli zählt das neue.
    #[cfg_attr(feature = "schema", schemars(with = "i64"))]
    pub start_year: i16,
    /// Früheres Schuljahr, dessen aktive Schüler mit nächster Klasse übernommen werden.
    #[serde(default, deserialize_with = "given")]
    #[cfg_attr(feature = "schema", schemars(with = "Option<i64>"))]
    pub source_year: Option<i16>,
    /// Abweichungen von der Übernahme aus source_year
    #[serde(default, deserialize_with = "objects")]
    pub students: Vec<StudentTakeover>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct StudentTakeover {
    pub student_id: String,
    /// Übernehmen?
    #[serde(default, deserialize_with = "given")]
    pub selected: Option<bool>,
    #[serde(default, deserialize_with = "given")]
    pub grade: Option<i64>,
    #[serde(default, deserialize_with = "given")]
    pub home_group: Option<String>,
    #[serde(default, deserialize_with = "given")]
    pub status: Option<StudentStatus>,
    #[serde(default, deserialize_with = "attributes")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "BTreeMap<String, serde_json::Value>")
    )]
    pub set_attributes: Attributes,
    #[serde(default)]
    pub remove_attributes: Vec<String>,
}

/// Also deletes the periods of the school year and students that nothing refers to any more.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DeleteSchoolYear {
    #[cfg_attr(feature = "schema", schemars(with = "i64"))]
    pub start_year: i16,
}

/// Without `start_year`, the first day decides about the school year, which must exist.
/// `source_period_id` proposes days, offers, wish limit and scores of another period.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CreatePeriod {
    /// Neue vorläufige Kennung wie "new:schach" für spätere Operationen
    #[serde(rename = "ref")]
    pub reference: String,
    pub name: String,
    /// Erster Tag, JJJJ-MM-TT
    pub start: String,
    /// Letzter Tag
    pub end: String,
    #[serde(default, deserialize_with = "given")]
    #[cfg_attr(feature = "schema", schemars(with = "Option<i64>"))]
    pub start_year: Option<i16>,
    /// Periode, deren Tage, Angebote, Wunschzahl und Punkte übernommen werden.
    #[serde(default, deserialize_with = "given")]
    pub source_period_id: Option<String>,
    /// Wie weekday; bei update_period die vollständige neue Liste.
    #[serde(default, deserialize_with = "given")]
    pub weekdays: Option<Vec<i64>>,
    /// Höchstzahl der Wünsche je Tag, ohne Angabe 2.
    #[serde(default, deserialize_with = "given")]
    pub max_wishes: Option<i64>,
    /// Punkte je Priorität, zuerst "1", nie steigend: ["1", "1/2"]
    #[serde(default, deserialize_with = "given")]
    #[cfg_attr(feature = "schema", schemars(with = "Option<Vec<String>>"))]
    pub scores: Option<Vec<Score>>,
    /// Abweichungen von der Übernahme aus source_period_id
    #[serde(default, deserialize_with = "objects")]
    pub offers: Vec<OfferTakeover>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct OfferTakeover {
    /// Angebot der Quellperiode
    pub source_offer_id: String,
    /// Vorläufige Kennung des übernommenen Angebots
    #[serde(default, rename = "ref", deserialize_with = "given")]
    pub reference: Option<String>,
    /// Übernehmen?
    #[serde(default, deserialize_with = "given")]
    pub selected: Option<bool>,
    #[serde(default, deserialize_with = "given")]
    pub weekday: Option<i64>,
    #[serde(default, deserialize_with = "given")]
    pub variant: Option<String>,
    #[serde(default, deserialize_with = "object")]
    pub conditions: Conditions,
    #[serde(default)]
    pub remove_conditions: Vec<ConditionKind>,
    #[serde(default)]
    pub remove_attribute_conditions: Vec<String>,
}

/// The school year of a period never changes. Offers on a removed weekday disappear.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct UpdatePeriod {
    pub period_id: String,
    #[serde(default, deserialize_with = "given")]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "given")]
    pub start: Option<String>,
    #[serde(default, deserialize_with = "given")]
    pub end: Option<String>,
    #[serde(default, deserialize_with = "given")]
    pub weekdays: Option<Vec<i64>>,
    #[serde(default, deserialize_with = "given")]
    pub max_wishes: Option<i64>,
    #[serde(default, deserialize_with = "given")]
    #[cfg_attr(feature = "schema", schemars(with = "Option<Vec<String>>"))]
    pub scores: Option<Vec<Score>>,
}

/// Also deletes students that nothing refers to any more.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DeletePeriod {
    pub period_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CreateStudent {
    #[serde(rename = "ref")]
    pub reference: String,
    pub first_name: String,
    pub last_name: String,
    /// Wie bei vorhandenen Schülern, etwa "female"; später unveränderlich.
    pub gender: String,
    /// Name und Wert (true, false, Zahl, Text). Bei create_student und update_student dauerhaft, sonst für das Schuljahr.
    #[serde(default, deserialize_with = "attributes")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "BTreeMap<String, serde_json::Value>")
    )]
    pub set_attributes: Attributes,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct UpdateStudent {
    pub student_id: String,
    #[serde(default, deserialize_with = "given")]
    pub first_name: Option<String>,
    #[serde(default, deserialize_with = "given")]
    pub last_name: Option<String>,
    #[serde(default, deserialize_with = "given")]
    pub gender: Option<String>,
    #[serde(default, deserialize_with = "attributes")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "BTreeMap<String, serde_json::Value>")
    )]
    pub set_attributes: Attributes,
    /// Namen zu entfernender Merkmale
    #[serde(default)]
    pub remove_attributes: Vec<String>,
}

/// Creates or changes the record of a student in a school year. A new one needs a grade.
/// It does not change any participation.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SetStudentYear {
    pub student_id: String,
    #[cfg_attr(feature = "schema", schemars(with = "i64"))]
    pub start_year: i16,
    /// Klassenstufe 1 bis 10; Pflicht, wenn der Schüler im Schuljahr neu ist.
    #[serde(default, deserialize_with = "given")]
    pub grade: Option<i64>,
    /// Stammgruppe; "" entfernt sie.
    #[serde(default, deserialize_with = "given")]
    pub home_group: Option<String>,
    #[serde(default, deserialize_with = "given")]
    pub status: Option<StudentStatus>,
    #[serde(default, deserialize_with = "attributes")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "BTreeMap<String, serde_json::Value>")
    )]
    pub set_attributes: Attributes,
    #[serde(default)]
    pub remove_attributes: Vec<String>,
}

/// Also ends the participation in the periods of the school year. A student that nothing refers
/// to after the last operation is deleted.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RemoveStudentFromYear {
    pub student_id: String,
    #[cfg_attr(feature = "schema", schemars(with = "i64"))]
    pub start_year: i16,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SetParticipation {
    pub student_id: String,
    pub period_id: String,
    pub participates: bool,
}

/// With `period_id` and `weekdays`, the course is offered there at once. If the course already
/// exists in other periods, it is the same course, and `ref` stands for it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CreateCourse {
    #[serde(rename = "ref")]
    pub reference: String,
    pub name: String,
    /// Kursleitung; "" entfernt sie.
    #[serde(default, deserialize_with = "given")]
    pub leader: Option<String>,
    #[serde(default, deserialize_with = "given")]
    pub period_id: Option<String>,
    #[serde(default)]
    pub weekdays: Vec<i64>,
    /// Plätze je Angebot
    #[serde(default, deserialize_with = "given")]
    pub max_participants: Option<i64>,
}

/// Applies to all periods with this course.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct UpdateCourse {
    pub course_id: String,
    #[serde(default, deserialize_with = "given")]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "given")]
    pub leader: Option<String>,
}

/// The course must be offered there. Without any offer after the last operation, it is deleted.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RemoveCourseFromPeriod {
    pub course_id: String,
    pub period_id: String,
}

/// Creates an offer with `ref` or changes the one with `offer_id`. A new one needs course,
/// period and weekday. An existing one keeps its course and period.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SetOffer {
    #[serde(default, rename = "ref", deserialize_with = "given")]
    pub reference: Option<String>,
    /// Vorhandenes Angebot; für ein neues stattdessen ref, course_id, period_id und weekday.
    #[serde(default, deserialize_with = "given")]
    pub offer_id: Option<String>,
    #[serde(default, deserialize_with = "given")]
    pub course_id: Option<String>,
    #[serde(default, deserialize_with = "given")]
    pub period_id: Option<String>,
    /// 1 = Montag bis 7 = Sonntag
    #[serde(default, deserialize_with = "given")]
    pub weekday: Option<i64>,
    /// Unterscheidet Angebote desselben Kurses am selben Tag.
    #[serde(default, deserialize_with = "given")]
    pub variant: Option<String>,
    /// Nur genannte Bedingungen ändern sich, die übrigen bleiben.
    #[serde(default, deserialize_with = "object")]
    pub conditions: Conditions,
    #[serde(default)]
    pub remove_conditions: Vec<ConditionKind>,
    /// Merkmale, deren Bedingung entfällt
    #[serde(default)]
    pub remove_attribute_conditions: Vec<String>,
}

/// Short form of the conditions of an offer. In an operation, only the named ones change.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Conditions {
    /// Plätze; ohne Bedingung unbegrenzt
    #[serde(
        default,
        deserialize_with = "given",
        skip_serializing_if = "Option::is_none"
    )]
    pub max_participants: Option<i64>,
    /// Erlaubte Klassenstufen
    #[serde(
        default,
        deserialize_with = "given",
        skip_serializing_if = "Option::is_none"
    )]
    pub grades: Option<Vec<i64>>,
    /// Erlaubte Geschlechter
    #[serde(
        default,
        deserialize_with = "given",
        skip_serializing_if = "Option::is_none"
    )]
    pub genders: Option<Vec<String>>,
    /// Verlangte Merkmale mit Wert
    #[serde(
        default,
        deserialize_with = "attributes",
        skip_serializing_if = "Attributes::is_empty"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "BTreeMap<String, serde_json::Value>")
    )]
    pub attributes: Attributes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ConditionKind {
    MaxParticipants,
    Grades,
    Genders,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DeleteOffer {
    pub offer_id: String,
}

/// Replaces the whole list of a student for one day; the order is the priority.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SetWishes {
    pub student_id: String,
    pub period_id: String,
    pub weekday: i64,
    /// Vollständige neue Wunschliste, höchster Wunsch zuerst; [] leert sie.
    pub offer_ids: Vec<String>,
}

macro_rules! operations {
    ($($kind:ident = $name:literal),* $(,)?) => {
        #[derive(Clone, Debug, PartialEq)]
        pub enum Operation { $($kind($kind)),* }

        impl Operation {
            pub const NAMES: &[&str] = &[$($name),*];

            pub fn name(&self) -> &'static str {
                match self { $(Self::$kind(_) => $name),* }
            }

            fn decode(name: &str, fields: &JsonValue) -> Option<Result<Self>> {
                match name {
                    $($name => Some(from_json_value(fields).map(Self::$kind)),)*
                    _ => None,
                }
            }
        }

        #[cfg(feature = "schema")]
        impl Operation {
            /// Name and fields of every operation.
            pub fn schemas(
                generator: &mut schemars::SchemaGenerator,
            ) -> Vec<(&'static str, schemars::Schema)> {
                vec![$(($name, <$kind as schemars::JsonSchema>::json_schema(generator))),*]
            }
        }

        $(impl From<$kind> for Operation {
            fn from(operation: $kind) -> Self { Self::$kind(operation) }
        })*
    };
}
operations! {
    CreateSchoolYear = "create_school_year",
    DeleteSchoolYear = "delete_school_year",
    CreatePeriod = "create_period",
    UpdatePeriod = "update_period",
    DeletePeriod = "delete_period",
    CreateStudent = "create_student",
    UpdateStudent = "update_student",
    SetStudentYear = "set_student_year",
    RemoveStudentFromYear = "remove_student_from_year",
    SetParticipation = "set_participation",
    CreateCourse = "create_course",
    UpdateCourse = "update_course",
    RemoveCourseFromPeriod = "remove_course_from_period",
    SetOffer = "set_offer",
    DeleteOffer = "delete_offer",
    SetWishes = "set_wishes",
}

impl Operation {
    /// Read an object whose field `op` names the operation.
    fn from_json(value: &JsonValue) -> Result<Self, OperationProblem> {
        let mut fields = value.as_object().cloned().ok_or_else(|| {
            OperationProblem::new("invalid", "Jede Operation muss ein JSON-Objekt sein.")
        })?;
        let name = fields.remove("op");
        let name = name.as_ref().and_then(JsonValue::as_str).unwrap_or("");
        let fields = JsonValue::Object(fields);
        match Self::decode(name, &fields) {
            Some(Ok(operation)) => Ok(operation),
            Some(Err(_)) => {
                let message =
                    "Felder der Operation fehlen, sind unbekannt oder haben den falschen Typ.";
                let mut problem = OperationProblem::new("invalid", message);
                let read = |fields: &JsonValue| match Self::decode(name, fields) {
                    Some(Err(cause)) => Some(cause_text(&cause)),
                    _ => None,
                };
                let (field, cause) = unreadable_field(&fields, &read);
                problem.error.field = Some(field).filter(|field| !field.is_empty());
                Err(problem.hint(cause))
            }
            None => Err(OperationProblem {
                hint: Some(format!("Möglich sind: {}.", Self::NAMES.join(", "))),
                error: Error::new("invalid", "Unbekannte Operation.").at("op"),
            }),
        }
    }

    /// The provisional IDs this operation assigns.
    fn references(&self) -> Vec<(state::Kind, &str)> {
        fn offer(reference: &Option<String>) -> Option<(state::Kind, &str)> {
            Some((state::Kind::Offer, reference.as_deref()?))
        }
        match self {
            Self::CreatePeriod(o) => {
                let offers = o.offers.iter().filter_map(|o| offer(&o.reference));
                let period = (state::Kind::Period, o.reference.as_str());
                [period].into_iter().chain(offers).collect()
            }
            Self::CreateStudent(o) => vec![(state::Kind::Student, &o.reference)],
            Self::CreateCourse(o) => vec![(state::Kind::Course, &o.reference)],
            Self::SetOffer(o) => offer(&o.reference).into_iter().collect(),
            _ => vec![],
        }
    }
}

/// How serde reports a missing field; its name follows.
const MISSING: &str = "missing field `";

/// Without the position in the text, which the caller does not know.
fn cause_text(cause: &anyhow::Error) -> String {
    let text = cause.to_string();
    let text = text.split(" at line ").next().unwrap_or("");
    if text.starts_with("invalid type: null") {
        // Some programs send every optional field.
        return "null ist hier nicht möglich. Felder ohne Wert weglassen.".into();
    }
    text.into()
}

/// Path and cause of the first value that cannot be read. serde does not name the path; it
/// follows from which part alone causes an error.
fn unreadable_field(
    value: &JsonValue,
    read: &dyn Fn(&JsonValue) -> Option<String>,
) -> (String, String) {
    let join = |name: &str, (rest, cause): (String, String)| match rest.as_str() {
        "" => (name.into(), cause),
        rest if rest.starts_with('[') => (format!("{name}{rest}"), cause),
        rest => (format!("{name}.{rest}"), cause),
    };
    // Deeper parts only matter where an object is possible at all.
    let object = |value| read(value).is_none_or(|cause| cause.starts_with(MISSING));
    match value {
        JsonValue::Object(fields) if object(&JsonValue::Object(BTreeMap::new())) => {
            for (name, value) in fields {
                let only = |value: &JsonValue| {
                    read(&JsonValue::Object([(name.clone(), value.clone())].into()))
                };
                let blank = match value {
                    JsonValue::Array(_) => JsonValue::Array(vec![]),
                    JsonValue::Object(_) => JsonValue::Object(BTreeMap::new()),
                    value => value.clone(),
                };
                // Alone, a field can lack its neighbours. That is not its own mistake.
                let blank = only(&blank).filter(|cause| cause.starts_with(MISSING));
                let read =
                    |value: &JsonValue| only(value).filter(|cause| Some(cause) != blank.as_ref());
                if read(value).is_some() {
                    return join(name, unreadable_field(value, &read));
                }
            }
        }
        JsonValue::Array(values) if read(&JsonValue::Array(vec![])).is_none() => {
            let only = |value: &JsonValue| read(&JsonValue::Array(vec![value.clone()]));
            let position = values.iter().position(|value| only(value).is_some());
            if let Some(i) = position {
                return join(&format!("[{i}]"), unreadable_field(&values[i], &only));
            }
        }
        _ => {}
    }
    let cause = read(value).unwrap_or_default();
    let missing = cause.strip_prefix(MISSING);
    let field = missing.and_then(|text| text.split('`').next());
    (field.unwrap_or("").into(), cause)
}

/// Read a JSON list of operations. Every unreadable one is reported with its position.
pub fn decode_operations(value: &JsonValue) -> Result<Vec<Operation>> {
    let list = value.as_array().ok_or_else(|| {
        Error::new("invalid", "Eine Liste von Operationen wird erwartet.").at("operations")
    })?;
    check_count(list.len())?;
    let (mut operations, mut errors) = (vec![], vec![]);
    for (operation_index, value) in list.iter().enumerate() {
        match Operation::from_json(value) {
            Ok(operation) => operations.push(operation),
            Err(problem) => errors.push(problem.located(operation_index)),
        }
    }
    OperationErrors::unless_empty(errors)?;
    Ok(operations)
}

fn check_count(count: usize) -> Result<()> {
    let message = match count {
        0 => "Mindestens eine Operation ist erforderlich.".into(),
        count if count > MAX_OPERATIONS => {
            format!("Höchstens {MAX_OPERATIONS} Operationen sind zugleich möglich.")
        }
        _ => return Ok(()),
    };
    Err(Error::new("invalid", &message).at("operations").into())
}

/// Why an operation cannot be applied, before its position is known.
#[derive(Debug)]
struct OperationProblem {
    error: Error,
    hint: Option<String>,
}

impl OperationProblem {
    fn new(code: &'static str, message: &str) -> Self {
        let error = Error::new(code, message);
        Self { error, hint: None }
    }

    fn at(mut self, field: impl Into<String>) -> Self {
        self.error = self.error.at(field);
        self
    }

    fn about(mut self, field: &str, id: impl Into<String>) -> Self {
        self.error = self.error.about(field, id);
        self
    }

    fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    fn located(self, operation_index: usize) -> OperationError {
        let Self { error, hint } = self;
        OperationError {
            operation_index,
            error,
            hint,
        }
    }
}
impl fmt::Display for OperationProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.error.fmt(f)
    }
}
impl std::error::Error for OperationProblem {}

#[derive(Clone, Debug, Serialize)]
pub struct OperationError {
    /// Position in the list, starting at 0.
    pub operation_index: usize,
    #[serde(flatten)]
    pub error: Error,
    /// How to correct it. Like the message, it can contain names and IDs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// All operations that cannot be applied, at least one. Operations that only fail because they
/// use a record of another failed one are left out.
#[derive(Clone, Debug, Serialize)]
#[serde(transparent)]
pub struct OperationErrors(Vec<OperationError>);

impl OperationErrors {
    fn unless_empty(errors: Vec<OperationError>) -> Result<()> {
        if errors.is_empty() {
            return Ok(());
        }
        Err(Self(errors).into())
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    /// Never true; there is always at least one.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn first(&self) -> &OperationError {
        &self.0[0]
    }
    pub fn iter(&self) -> impl Iterator<Item = &OperationError> {
        self.0.iter()
    }
}
impl fmt::Display for OperationErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (
            i,
            OperationError {
                operation_index,
                error,
                hint,
            },
        ) in self.0.iter().enumerate()
        {
            let line = if i == 0 { "" } else { "\n" };
            write!(f, "{line}operations[{operation_index}]")?;
            if let Some(field) = &error.field {
                write!(f, ".{field}")?;
            }
            write!(f, ": {error}")?;
            if let Some(hint) = hint {
                write!(f, " {hint}")?;
            }
        }
        Ok(())
    }
}
impl std::error::Error for OperationErrors {}

/// Checked result of a list of operations. Nothing is saved until [`Service::commit`].
#[derive(Clone, Debug)]
pub struct OperationReview {
    review: Review,
    created: BTreeMap<String, String>,
    lists: state::Lists,
    takeovers: Vec<Takeover>,
}

/// What an operation proposed from an earlier school year or period, taken over or not.
#[derive(Clone, Debug, PartialEq)]
pub enum Takeover {
    Student {
        start_year: i16,
        student_id: String,
        /// The source year at that moment; a later operation may change it.
        source: Box<crate::model::StudentYear>,
        selected: bool,
        reason: LeftOut,
    },
    Offer {
        period_id: String,
        source_offer_id: String,
        /// Weekday, course and variant of the source at that moment.
        source_weekday: i64,
        source_course_id: String,
        source_course: String,
        source_variant: String,
        /// Of the new offer, if it was taken over.
        offer_id: String,
        selected: bool,
    },
}

/// Why a student is not proposed for the next school year.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeftOut {
    Departed,
    BeyondLastGrade,
    Inactive,
    Deselected,
}

impl OperationReview {
    pub fn takeovers(&self) -> &[Takeover] {
        &self.takeovers
    }
    /// Whether the wish makes room for others because its list was set anew.
    pub(super) fn is_replaced(&self, wish: &Wish) -> bool {
        let list = (self.lists).get(&(wish.student_id.clone(), wish.day_id.clone()));
        list.is_some_and(|l| !l.offers.is_empty() && l.replaced.contains(&wish.offer_id))
    }
    pub fn review(&self) -> &Review {
        &self.review
    }
    pub fn into_review(self) -> Review {
        self.review
    }
    /// Final IDs of the provisional ones. Names an existing course if the name was known already.
    pub fn created(&self) -> &BTreeMap<String, String> {
        &self.created
    }
    /// Wishes that an explicitly set list replaces are no loss, unless that list is empty.
    pub fn losses(&self) -> Losses {
        let mut losses = self.review.effects().losses();
        let removed = self.review.effects().removed_wishes.iter();
        losses.wishes -= removed.filter(|wish| self.is_replaced(wish)).count();
        losses
    }
}

impl Service {
    /// Apply the operations one after the other to `expected` and check the outcome as a whole.
    /// Every operation has to be valid on the state its predecessors leave behind.
    pub fn prepare_operations(
        &self,
        ctx: &Context,
        expected: &Snapshot,
        operations: &[Operation],
    ) -> Result<OperationReview> {
        review_operations(ctx, expected, operations, |input| {
            self.prepare_change(ctx, expected, input)
        })
    }
}

/// `prepare` turns the outcome of all operations into a review.
pub(super) fn review_operations(
    ctx: &Context,
    expected: &Snapshot,
    operations: &[Operation],
    prepare: impl FnOnce(Dataset) -> Result<Review>,
) -> Result<OperationReview> {
    check_count(operations.len())?;
    let outcome = state::apply(ctx, expected, operations)?;
    let review = prepare(outcome.input)?;
    state::check_lists(&outcome.lists, &review)?;
    Ok(OperationReview {
        review,
        created: outcome.created,
        lists: outcome.lists,
        takeovers: outcome.takeovers,
    })
}
