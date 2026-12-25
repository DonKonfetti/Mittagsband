//! Marks are attributes with yes/no values. Attributes with other values are never touched here.
use crate::{
    domain::{Attributes, JsonValue},
    model::{self, Condition, Dataset, Student, StudentYear},
};
use std::collections::BTreeSet;

/// Names of all attributes that have a yes/no value for a student or in a condition.
pub fn known_marks(input: &Dataset) -> BTreeSet<String> {
    let conditions = (input.restrictions.iter()).filter_map(|r| match &r.condition {
        Condition::Attribute { attribute, value } => Some((attribute, value)),
        _ => None,
    });
    let students = input.students.iter().flat_map(|s| &s.attributes);
    let years = input.student_years.iter().flat_map(|y| &y.attributes);
    (conditions.chain(students).chain(years))
        .filter(|(_, value)| value.is_boolean())
        .map(|(name, _)| name.clone())
        .collect()
}

/// Whether the student has this mark in this school year.
pub fn has_mark(student: &Student, year: &StudentYear, name: &str) -> bool {
    model::attribute(student, year, name).and_then(JsonValue::as_bool) == Some(true)
}

/// Changes to the attributes of one record.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AttributeChanges {
    pub set: Attributes,
    pub remove: Vec<String>,
}

/// What to change in a school year so that the student has exactly the wanted marks there.
/// Permanent values stay as they are; the school year overrides them.
pub fn mark_changes(
    input: &Dataset,
    permanent: &Attributes,
    year: &Attributes,
    wanted: &[String],
) -> AttributeChanges {
    // A missing value is not a no. If an offer requires a no, it has to be stored.
    let needs_no = |mark: &String| {
        input.restrictions.iter().any(|r| {
            matches!(&r.condition, Condition::Attribute { attribute, value }
                if attribute == mark && value.as_bool() == Some(false))
        })
    };
    let mut changes = AttributeChanges::default();
    let mut marks = known_marks(input);
    marks.extend(wanted.iter().cloned());
    for mark in marks {
        let current = year.get(&mark).or_else(|| permanent.get(&mark));
        if current.is_some_and(|value| !value.is_boolean()) {
            continue;
        }
        let yes = current.and_then(JsonValue::as_bool) == Some(true);
        if wanted.contains(&mark) {
            if !yes {
                changes.set.insert(mark, JsonValue::Bool(true));
            }
            continue;
        }
        // Without its own yes, the school year falls back to the permanent value.
        let left = if yes { permanent.get(&mark) } else { current };
        let no = match left {
            Some(value) => value.as_bool() == Some(true),
            None => needs_no(&mark),
        };
        if no {
            changes.set.insert(mark, JsonValue::Bool(false));
        } else if yes {
            changes.remove.push(mark);
        }
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{json_value, model::Restriction};

    fn attributes(value: JsonValue) -> Attributes {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn only_the_necessary_values_change() {
        // An offer requires a no for "nein"; "zahl" is no mark, because its value is no yes or no.
        let condition = |attribute: &str, value| Restriction {
            offer_id: "o1".into(),
            condition: Condition::Attribute {
                attribute: attribute.into(),
                value: JsonValue::Bool(value),
            },
        };
        let data = Dataset {
            restrictions: vec![condition("nein", false), condition("ja", true)],
            ..Dataset::default()
        };
        assert_eq!(
            known_marks(&data).into_iter().collect::<Vec<_>>(),
            ["ja", "nein"]
        );
        for (permanent, year, wanted, set, remove) in [
            // Nothing stored: only a required no has to be written down.
            (
                json_value!({}),
                json_value!({}),
                vec![],
                json_value!({"nein": false}),
                vec![],
            ),
            (
                json_value!({}),
                json_value!({"nein": false}),
                vec!["ja"],
                json_value!({"ja": true}),
                vec![],
            ),
            // The own yes of the year is dropped, a permanent one is overridden.
            (
                json_value!({}),
                json_value!({"ja": true, "nein": false}),
                vec![],
                json_value!({}),
                vec!["ja"],
            ),
            (
                json_value!({"ja": true, "nein": false}),
                json_value!({}),
                vec![],
                json_value!({"ja": false}),
                vec![],
            ),
            (
                json_value!({"ja": true, "nein": false}),
                json_value!({"ja": true}),
                vec![],
                json_value!({"ja": false}),
                vec![],
            ),
            // Other values are none of our business, even if the name is wanted.
            (
                json_value!({"ja": 1}),
                json_value!({"nein": "x"}),
                vec!["ja", "nein"],
                json_value!({}),
                vec![],
            ),
            // Unknown names become new marks.
            (
                json_value!({}),
                json_value!({"nein": true}),
                vec!["neu", "nein"],
                json_value!({"neu": true}),
                vec![],
            ),
        ] {
            let wanted: Vec<_> = wanted.into_iter().map(str::to_owned).collect();
            let (permanent, year) = (attributes(permanent), attributes(year));
            let changes = mark_changes(&data, &permanent, &year, &wanted);
            assert_eq!(
                changes.set,
                attributes(set),
                "{permanent:?} {year:?} {wanted:?}"
            );
            assert_eq!(changes.remove, remove, "{permanent:?} {year:?} {wanted:?}");
        }
    }
}
