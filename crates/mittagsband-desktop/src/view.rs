//! Ansicht des gespeicherten Standes für die Oberfläche. Enthält keine Fachregeln.
use mittagsband_core::{
    model::{self, Condition, StudentStatus},
    store::Snapshot,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Debug, Default, Serialize)]
pub struct View {
    pub students: BTreeMap<String, Student>,
    pub years: BTreeMap<i16, BTreeMap<String, Year>>,
    pub marks: BTreeSet<String>,
    pub courses: BTreeMap<String, Course>,
    pub periods: Vec<Period>,
}
#[derive(Debug, Serialize)]
pub struct Student {
    pub first: String,
    pub last: String,
    pub gender: String,
}
#[derive(Debug, Serialize)]
pub struct Year {
    pub grade: i64,
    /// Stammgruppe; leer, wenn keine eingetragen ist.
    pub group: String,
    pub status: StudentStatus,
    pub marks: Vec<String>,
    /// Merkmale, die hier einen anderen Wert als Ja/Nein haben und unberührt bleiben.
    pub other: Vec<String>,
}
#[derive(Debug, Serialize)]
pub struct Course {
    pub name: String,
    pub lead: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct Period {
    pub id: String,
    pub name: String,
    pub start: String,
    pub end: String,
    pub year: i16,
    pub max: i64,
    pub days: Vec<i64>,
    pub part: Vec<String>,
    pub offers: Vec<Offer>,
    /// Schüler → Wochentag → Angebote in Wunschreihenfolge.
    pub wishes: BTreeMap<String, BTreeMap<i64, Vec<String>>>,
    pub result: Option<Outcome>,
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct Offer {
    pub id: String,
    pub course: String,
    /// Unterscheidet mehrere Angebote eines Kurses am selben Tag.
    pub variant: String,
    pub day: i64,
    pub cap: Option<i64>,
    pub grades: Vec<i64>,
    pub genders: Vec<String>,
    /// Merkmale, die ein Schüler haben muss.
    pub marks: Vec<String>,
    /// Lesbare Bedingungen, die sich hier nur ansehen lassen.
    pub other: Vec<String>,
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct Outcome {
    /// Schüler → Wochentag → (Angebot, erfüllte Wunschpriorität).
    pub assign: BTreeMap<String, BTreeMap<i64, (String, Option<i64>)>>,
    pub stale: bool,
    pub optimal: bool,
    pub timed_out: bool,
    /// Bereits entfernte Schüler, die ein neuer Lauf ganz löscht.
    pub leftover: usize,
}

pub fn build(snapshot: &Snapshot) -> View {
    let input = &snapshot.input;
    let mut view = View::default();
    let students: HashMap<_, _> = input.students.iter().map(|s| (s.id.as_str(), s)).collect();
    let mut marks = BTreeSet::new();
    for restriction in &input.restrictions {
        // Nur Ja/Nein-Werte sind Merkmale; andere Attribute bleiben unberührt.
        if let Condition::Attribute { attribute, value } = &restriction.condition
            && value.is_boolean()
        {
            marks.insert(attribute.clone());
        }
    }
    let years = input.student_years.iter().map(|y| &y.attributes);
    for attributes in input.students.iter().map(|s| &s.attributes).chain(years) {
        marks.extend(
            attributes
                .iter()
                .filter(|(_, value)| value.is_boolean())
                .map(|(name, _)| name.clone()),
        );
    }
    for student in &input.students {
        view.students.insert(
            student.id.clone(),
            Student {
                first: student.first_name.clone(),
                last: student.last_name.clone(),
                gender: student.gender.clone(),
            },
        );
    }
    for year in &input.school_years {
        view.years.insert(year.start_year, BTreeMap::new());
    }
    for year in &input.student_years {
        let Some(student) = students.get(year.student_id.as_str()) else {
            continue;
        };
        let on = |name: &&String| {
            model::attribute(student, year, name).and_then(|v| v.as_bool()) == Some(true)
        };
        let other =
            |name: &&String| model::attribute(student, year, name).is_some_and(|v| !v.is_boolean());
        view.years.entry(year.start_year).or_default().insert(
            year.student_id.clone(),
            Year {
                grade: year.grade,
                group: year.home_group.clone(),
                status: year.status,
                marks: marks.iter().filter(on).cloned().collect(),
                other: marks.iter().filter(other).cloned().collect(),
            },
        );
    }
    for course in &input.courses {
        view.courses.insert(
            course.id.clone(),
            Course {
                name: course.name.clone(),
                lead: course.leader.clone(),
            },
        );
    }
    view.periods = input.periods.iter().map(|p| period(snapshot, p)).collect();
    view.marks = marks;
    view
}

fn period(snapshot: &Snapshot, period: &model::Period) -> Period {
    let input = &snapshot.input;
    let days: HashMap<_, _> = input
        .days
        .iter()
        .filter(|d| d.period_id == period.id)
        .map(|d| (d.id.as_str(), d.weekday))
        .collect();
    let mut weekdays: Vec<_> = days.values().copied().collect();
    weekdays.sort_unstable();
    let offers = input
        .offers
        .iter()
        .filter_map(|o| Some((o, *days.get(o.day_id.as_str())?)))
        .map(|(o, day)| {
            let mut offer = Offer {
                id: o.id.clone(),
                course: o.course_id.clone(),
                variant: o.variant.clone(),
                day,
                ..Default::default()
            };
            for r in input.restrictions.iter().filter(|r| r.offer_id == o.id) {
                match &r.condition {
                    Condition::MaxParticipants { value } => offer.cap = Some(*value),
                    Condition::Grades { value } => offer.grades.clone_from(value),
                    Condition::Genders { value } => offer.genders.clone_from(value),
                    Condition::Attribute { attribute, value } => {
                        match (value.as_bool(), value.as_str()) {
                            (Some(true), _) => offer.marks.push(attribute.clone()),
                            (Some(false), _) => offer.other.push(format!("ohne {attribute}")),
                            (None, Some(text)) => offer.other.push(format!("{attribute}: {text}")),
                            (None, None) => offer.other.push(format!("{attribute}: {value}")),
                        }
                    }
                }
            }
            offer
        })
        .collect();
    let mut sorted: Vec<_> = input
        .wishes
        .iter()
        .filter_map(|w| Some((w, *days.get(w.day_id.as_str())?)))
        .collect();
    sorted.sort_by_key(|(w, _)| w.priority);
    let mut wishes: BTreeMap<String, BTreeMap<i64, Vec<String>>> = BTreeMap::new();
    for (wish, day) in sorted {
        wishes
            .entry(wish.student_id.clone())
            .or_default()
            .entry(day)
            .or_default()
            .push(wish.offer_id.clone());
    }
    let result = snapshot
        .allocation_runs
        .iter()
        .find(|run| run.period_id == period.id)
        .map(|run| {
            let mut outcome = Outcome {
                stale: run.result_state != "valid",
                optimal: run.status == "optimal",
                timed_out: run.timed_out,
                leftover: snapshot.students_only_in_run(&period.id).len(),
                ..Default::default()
            };
            for a in &snapshot.allocations {
                if let Some(day) = days.get(a.day_id.as_str()) {
                    outcome
                        .assign
                        .entry(a.student_id.clone())
                        .or_default()
                        .insert(*day, (a.offer_id.clone(), a.priority));
                }
            }
            outcome
        });
    Period {
        id: period.id.clone(),
        name: period.name.clone(),
        start: period.start.clone(),
        end: period.end.clone(),
        year: period.start_year,
        max: period.max_wishes,
        days: weekdays,
        part: input
            .participations
            .iter()
            .filter(|p| p.period_id == period.id)
            .map(|p| p.student_id.clone())
            .collect(),
        offers,
        wishes,
        result,
    }
}
