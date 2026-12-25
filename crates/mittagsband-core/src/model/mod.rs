//! School-year model and its strict input format.
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use crate::domain::{Attributes, Course, CourseAlias, Day, Offer, Score, deserialize_attributes};

mod validation;
pub use validation::{
    condition_issue, period_field_issues, start_year_of, valid_grade, valid_start_year, validate,
};

#[cfg(test)]
mod tests;

/// Format of planning data and backups.
pub const SCHEMA_VERSION: i64 = 1;
/// Schema version of the database.
pub const DATABASE_VERSION: i64 = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum StudentStatus {
    #[default]
    Active,
    Inactive,
    Departed,
}

impl StudentStatus {
    pub const fn database_code(self) -> i64 {
        match self {
            Self::Active => 1,
            Self::Inactive => 2,
            Self::Departed => 3,
        }
    }

    pub fn from_database_code(code: i64) -> Result<Self> {
        match code {
            1 => Ok(Self::Active),
            2 => Ok(Self::Inactive),
            3 => Ok(Self::Departed),
            _ => bail!("Unbekannter Schülerstatus-Code: {code}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Student {
    pub id: String,
    pub first_name: String,
    pub last_name: String,
    pub gender: String,
    #[serde(default, deserialize_with = "deserialize_attributes")]
    pub attributes: Attributes,
}

impl Student {
    pub fn display_name(&self) -> String {
        format!("{} {}", self.first_name, self.last_name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchoolYear {
    pub start_year: i16,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StudentYear {
    pub start_year: i16,
    pub student_id: String,
    pub grade: i64,
    /// Mixed-grade class such as "Koalas"; empty if there is none. For display only: neither
    /// eligibility nor the allocation depends on it. Always written, like [`Course::leader`].
    #[serde(default, deserialize_with = "deserialize_home_group")]
    pub home_group: String,
    pub status: StudentStatus,
    #[serde(default, deserialize_with = "deserialize_attributes")]
    pub attributes: Attributes,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Period {
    pub id: String,
    pub start_year: i16,
    pub name: String,
    pub start: String,
    pub end: String,
    pub max_wishes: i64,
    pub scores: Vec<Score>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Participation {
    pub period_id: String,
    pub student_id: String,
}

/// Lists are grouped by this name, so whitespace that nobody sees must not split a group:
/// none around it and single spaces within, which also keeps it on one line. Control
/// characters count as whitespace.
pub fn normalize_home_group(name: &str) -> String {
    name.split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
fn deserialize_home_group<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    crate::domain::null_default::<D, String>(d).map(|name| normalize_home_group(&name))
}

/// The student source is unambiguous: school-year value, then permanent value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Condition {
    MaxParticipants {
        value: i64,
    },
    Grades {
        value: Vec<i64>,
    },
    Genders {
        value: Vec<String>,
    },
    Attribute {
        attribute: String,
        #[serde(deserialize_with = "crate::domain::deserialize_exact_value")]
        value: crate::domain::JsonValue,
    },
}

impl Condition {
    /// An offer has at most one condition of each kind, and one for each attribute.
    pub fn slot(&self) -> (&'static str, &str) {
        match self {
            Self::MaxParticipants { .. } => ("max_participants", ""),
            Self::Grades { .. } => ("grades", ""),
            Self::Genders { .. } => ("genders", ""),
            Self::Attribute { attribute, .. } => ("attribute", attribute),
        }
    }

    /// Whether both mean the same: grades and genders are sets, so their order does not matter.
    pub fn same(&self, other: &Self) -> bool {
        fn set<T: Ord>(values: &[T]) -> BTreeSet<&T> {
            values.iter().collect()
        }
        match (self, other) {
            (Self::Grades { value: a }, Self::Grades { value: b }) => set(a) == set(b),
            (Self::Genders { value: a }, Self::Genders { value: b }) => set(a) == set(b),
            _ => self == other,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Restriction {
    pub offer_id: String,
    pub condition: Condition,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wish {
    pub student_id: String,
    pub day_id: String,
    pub priority: i64,
    pub offer_id: String,
}

/// Complete input for a planning run, separate from persisted run results.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dataset {
    pub schema_version: i64,
    #[serde(default)]
    pub school_years: Vec<SchoolYear>,
    #[serde(default)]
    pub students: Vec<Student>,
    #[serde(default)]
    pub student_years: Vec<StudentYear>,
    #[serde(default)]
    pub periods: Vec<Period>,
    #[serde(default)]
    pub participations: Vec<Participation>,
    #[serde(default)]
    pub courses: Vec<Course>,
    #[serde(default)]
    pub course_aliases: Vec<CourseAlias>,
    #[serde(default)]
    pub days: Vec<Day>,
    #[serde(default)]
    pub offers: Vec<Offer>,
    #[serde(default)]
    pub restrictions: Vec<Restriction>,
    #[serde(default)]
    pub wishes: Vec<Wish>,
}

impl Default for Dataset {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            school_years: vec![],
            students: vec![],
            student_years: vec![],
            periods: vec![],
            participations: vec![],
            courses: vec![],
            course_aliases: vec![],
            days: vec![],
            offers: vec![],
            restrictions: vec![],
            wishes: vec![],
        }
    }
}

/// Positions of the records in an import file that do not mention an optional field.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Omitted {
    pub student_attributes: BTreeSet<usize>,
    pub year_attributes: BTreeSet<usize>,
    pub home_groups: BTreeSet<usize>,
    pub leaders: BTreeSet<usize>,
    pub variants: BTreeSet<usize>,
}

/// Records of an import file. In `data` a missing field is empty; merging still distinguishes
/// it from an explicitly empty one. Read-only, because `omitted` refers to positions in `data`.
#[derive(Clone, Debug, PartialEq)]
pub struct Import {
    pub(crate) data: Dataset,
    pub(crate) omitted: Omitted,
}
impl Import {
    /// The file as a complete state, in which missing fields are empty.
    pub fn into_dataset(self) -> Dataset {
        self.data
    }
}

/// Every field counts as mentioned.
impl From<Dataset> for Import {
    fn from(data: Dataset) -> Self {
        Self {
            data,
            omitted: Omitted::default(),
        }
    }
}

/// Explicit false/null values override permanent values; absence falls back.
pub fn attribute<'a>(
    student: &'a Student,
    year: &'a StudentYear,
    name: &str,
) -> Option<&'a crate::domain::JsonValue> {
    year.attributes
        .get(name)
        .or_else(|| student.attributes.get(name))
}

/// Stable alphabetical ordering; IDs distinguish equal names.
pub fn student_sort_key(student: &Student) -> (&str, &str, &str) {
    (&student.last_name, &student.first_name, &student.id)
}

/// Test helper: decode and validate a complete planning input.
#[cfg(test)]
pub(crate) fn decode(ctx: &crate::context::Context, input: impl std::io::Read) -> Result<Dataset> {
    let data = decode_import(ctx, input)?.data;
    validate(ctx, &data)?;
    Ok(data)
}

/// Decode strict records; cross-references are checked after merging in the store.
pub fn decode_import(ctx: &crate::context::Context, input: impl std::io::Read) -> Result<Import> {
    use anyhow::Context as _;
    use std::io::Read as _;
    ctx.check()?;
    let mut bytes = Vec::new();
    input
        .take((crate::domain::MAX_JSON_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .context("JSON-Import lesen")?;
    if bytes.len() > crate::domain::MAX_JSON_BYTES {
        bail!("JSON-Import überschreitet die maximale Größe von 32 MiB")
    }
    let text = std::str::from_utf8(&bytes).context("JSON-Import: UTF-8 erwartet")?;
    let value = crate::domain::parse_json_value(text).context("JSON-Import")?;
    let version = value
        .as_object()
        .and_then(|v| v.get("schema_version"))
        .and_then(crate::domain::JsonValue::as_i64);
    if version != Some(SCHEMA_VERSION) {
        bail!("JSON-Import: schema_version {SCHEMA_VERSION} erforderlich")
    }
    // Serde would also read a list of values in field order, which cannot name its fields.
    for (list, records) in value.as_object().into_iter().flatten() {
        let mut records = records.as_array().into_iter().flatten();
        if let Some(i) = records.position(|r| r.as_object().is_none()) {
            bail!("JSON-Import: {list}, Eintrag {}: Objekt erwartet", i + 1)
        }
    }
    let data: Dataset = crate::domain::from_json_value(&value).context("JSON-Import")?;
    let without = |list: &str, field: &str| {
        let records = value[list].as_array().into_iter().flatten().enumerate();
        records
            .filter(|(_, r)| r.as_object().is_some_and(|r| !r.contains_key(field)))
            .map(|(i, _)| i)
            .collect()
    };
    let omitted = Omitted {
        student_attributes: without("students", "attributes"),
        year_attributes: without("student_years", "attributes"),
        home_groups: without("student_years", "home_group"),
        leaders: without("courses", "leader"),
        variants: without("offers", "variant"),
    };
    ctx.check()?;
    Ok(Import { data, omitted })
}

/// Validate before writing any bytes; exact numeric attribute values are retained.
pub fn encode(
    ctx: &crate::context::Context,
    mut output: impl std::io::Write,
    data: &Dataset,
) -> Result<()> {
    use anyhow::Context as _;
    validate(ctx, data)?;
    let mut text = crate::domain::canonical_json(data)?;
    text.push('\n');
    if text.len() > crate::domain::MAX_JSON_BYTES {
        bail!("JSON-Export überschreitet die maximale Größe von 32 MiB")
    }
    ctx.check()?;
    output
        .write_all(text.as_bytes())
        .context("JSON-Export schreiben")
}
