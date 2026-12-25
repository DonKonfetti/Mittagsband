use super::Snapshot;
use crate::{
    context::Context,
    domain::{Allocation, Attributes, JsonValue, PeriodResult},
    model::{self, Condition, Dataset, Wish},
    validation::{RejectedWish, WishRules},
};
use anyhow::{Context as _, Result, bail};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    hash::Hash,
};

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Effects {
    /// Student identities that disappear entirely.
    pub deleted_students: Vec<String>,
    pub deleted_school_years: Vec<i16>,
    pub deleted_periods: Vec<String>,
    pub deleted_days: Vec<String>,
    pub deleted_offers: Vec<String>,
    pub removed_participations: Vec<model::Participation>,
    pub removed_student_years: Vec<model::StudentYear>,
    pub rejected_wishes: Vec<RejectedWish>,
    pub removed_wishes: Vec<Wish>,
    pub removed_allocations: Vec<Allocation>,
    pub removed_period_results: Vec<PeriodResult>,
    pub stale_periods: Vec<String>,
    pub priority_adjustments: Vec<String>,
    /// Values that remaining records lose without a replacement.
    pub removed_values: Vec<RemovedValue>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RemovedValue {
    /// `students`, `student_years`, `courses` or `offers`.
    pub collection: &'static str,
    /// ID of the student, course or offer.
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_year: Option<i16>,
    /// `attributes`, `home_group`, `leader` or `variant`.
    pub field: &'static str,
    /// For attributes an object with only the removed ones.
    pub value: JsonValue,
}
impl std::fmt::Display for RemovedValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let record = match self.collection {
            "courses" => "Kurs",
            "offers" => "Angebot",
            _ => "Schüler",
        };
        write!(f, "{record} {:?}", self.id)?;
        if let Some(year) = self.start_year {
            write!(f, ", Schuljahr {year}")?;
        }
        let (field, verb) = match self.field {
            "home_group" => ("Stammgruppe", "entfällt"),
            "leader" => ("Kursleitung", "entfällt"),
            "variant" => ("Variante", "entfällt"),
            _ => ("Attribute", "entfallen"),
        };
        write!(f, ": Gespeicherte {field} {verb}: ")?;
        // JSON leaves some control characters as they are, but a terminal would act on them.
        // Written in one piece, because stderr is not buffered.
        let mut text = String::new();
        for c in self.value.to_string().chars() {
            if c.is_control() {
                text += &format!("\\u{:04x}", u32::from(c));
            } else {
                text.push(c);
            }
        }
        f.write_str(&text)
    }
}

/// Changed values are not listed, and neither are the values of deleted records.
fn removed_values(old: &Dataset, next: &Dataset) -> Vec<RemovedValue> {
    let mut out = vec![];
    let mut add = |collection, id: &str, start_year, field, value| {
        out.push(RemovedValue {
            collection,
            id: id.into(),
            start_year,
            field,
            value,
        });
    };
    let attributes = |old: &Attributes, next: &Attributes| {
        let mut removed = old.clone();
        removed.retain(|name, _| !next.contains_key(name));
        (!removed.is_empty()).then_some(JsonValue::Object(removed))
    };
    let text =
        |old: &str, next: &str| (!old.is_empty() && next.is_empty()).then(|| JsonValue::from(old));
    let students = index(&next.students, |s| s.id.as_str());
    for old in &old.students {
        if let Some(next) = students.get(old.id.as_str())
            && let Some(value) = attributes(&old.attributes, &next.attributes)
        {
            add("students", &old.id, None, "attributes", value);
        }
    }
    let years = index(&next.student_years, |y| {
        (y.start_year, y.student_id.as_str())
    });
    for old in &old.student_years {
        let Some(next) = years.get(&(old.start_year, old.student_id.as_str())) else {
            continue;
        };
        let year = Some(old.start_year);
        if let Some(value) = attributes(&old.attributes, &next.attributes) {
            add("student_years", &old.student_id, year, "attributes", value);
        }
        if let Some(value) = text(&old.home_group, &next.home_group) {
            add("student_years", &old.student_id, year, "home_group", value);
        }
    }
    let courses = index(&next.courses, |c| c.id.as_str());
    for old in &old.courses {
        if let Some(next) = courses.get(old.id.as_str())
            && let Some(value) = text(&old.leader, &next.leader)
        {
            add("courses", &old.id, None, "leader", value);
        }
    }
    let offers = index(&next.offers, |o| o.id.as_str());
    for old in &old.offers {
        if let Some(next) = offers.get(old.id.as_str())
            && let Some(value) = text(&old.variant, &next.variant)
        {
            add("offers", &old.id, None, "variant", value);
        }
    }
    out
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StudentDeleteBlock {
    SchoolYear,
    RunHistory,
}

impl StudentDeleteBlock {
    pub fn message(self) -> &'static str {
        match self {
            Self::SchoolYear => "Schuljahresdaten verweisen auf diesen Schüler.",
            Self::RunHistory => "Ein gespeicherter Laufnachweis verweist auf diesen Schüler.",
        }
    }
}

impl Snapshot {
    /// Identities referenced by records that must be preserved on student deletion.
    pub fn student_delete_blocks(&self) -> BTreeMap<&str, StudentDeleteBlock> {
        delete_blocks(&self.input.student_years, &self.allocation_runs)
    }

    /// Students that nothing but the stored run of this period refers to.
    pub fn students_only_in_run(&self, period: &str) -> Vec<String> {
        let (run, others): (Vec<_>, Vec<_>) =
            (self.allocation_runs.iter()).partition(|r| r.period_id == period);
        let here = delete_blocks(&[], run);
        let elsewhere = delete_blocks(&self.input.student_years, others);
        here.into_keys()
            .filter(|id| !elsewhere.contains_key(id))
            .map(str::to_owned)
            .collect()
    }
}

fn delete_blocks<'a>(
    years: &'a [model::StudentYear],
    runs: impl IntoIterator<Item = &'a crate::domain::AllocationRun>,
) -> BTreeMap<&'a str, StudentDeleteBlock> {
    let mut blocks = BTreeMap::new();
    for run in runs {
        for record in &run.history {
            blocks.insert(record.student_id.as_str(), StudentDeleteBlock::RunHistory);
        }
    }
    for year in years {
        blocks.insert(year.student_id.as_str(), StudentDeleteBlock::SchoolYear);
    }
    blocks
}

/// Private snapshots prevent mutation after the user has reviewed the effects.
#[derive(Clone, Debug)]
pub struct PreparedChange {
    pub(super) expected: Snapshot,
    pub(super) next: Snapshot,
    effects: Effects,
}
impl PreparedChange {
    pub fn effects(&self) -> &Effects {
        &self.effects
    }
    pub fn snapshot(&self) -> &Snapshot {
        &self.next
    }
}

/// Look up records by key; the first of several equal keys wins, as with `find`.
fn index<'a, T, K: Eq + Hash>(records: &'a [T], key: impl Fn(&'a T) -> K) -> HashMap<K, &'a T> {
    let mut result = HashMap::with_capacity(records.len());
    for record in records {
        result.entry(key(record)).or_insert(record);
    }
    result
}

/// Records of `old` whose key no longer occurs in `next`.
fn missing<'a, T: Clone, K: Eq + Hash>(
    old: &'a [T],
    next: &'a [T],
    key: impl Fn(&'a T) -> K,
) -> Vec<T> {
    let kept: HashSet<_> = next.iter().map(&key).collect();
    old.iter()
        .filter(|record| !kept.contains(&key(record)))
        .cloned()
        .collect()
}

/// `rejected_wishes` and `adjustments` result from merging an import.
pub(super) fn prepare(
    ctx: &Context,
    old: &Snapshot,
    mut input: Dataset,
    mut rejected_wishes: Vec<RejectedWish>,
    mut adjustments: Vec<String>,
) -> Result<PreparedChange> {
    ctx.check()?;
    let previous = &old.input;
    let students = index(&input.students, |s| s.id.as_str());
    for student in &previous.students {
        ctx.check()?;
        if students
            .get(student.id.as_str())
            .is_some_and(|next| next.gender != student.gender)
        {
            bail!("Geschlecht von Schüler {} ist unveränderlich", student.id)
        }
    }
    // Student identities must not disappear as an implicit cascade. A student can only go
    // together with the last referring records if the proposal removes those explicitly, so
    // this check runs before any cascade.
    let blocks = delete_blocks(
        &input.student_years,
        old.allocation_runs
            .iter()
            .filter(|r| input.periods.iter().any(|p| p.id == r.period_id)),
    );
    for student in &previous.students {
        if !students.contains_key(student.id.as_str())
            && let Some(block) = blocks.get(student.id.as_str())
        {
            bail!("Schüler „{}“: {}", student.display_name(), block.message());
        }
    }
    let removed_years: BTreeSet<_> = previous
        .school_years
        .iter()
        .map(|y| y.start_year)
        .filter(|y| !input.school_years.iter().any(|n| n.start_year == *y))
        .collect();
    input
        .student_years
        .retain(|y| !removed_years.contains(&y.start_year));
    input
        .periods
        .retain(|p| !removed_years.contains(&p.start_year));
    let removed_periods: BTreeSet<_> = previous
        .periods
        .iter()
        .filter(|p| !input.periods.iter().any(|n| n.id == p.id))
        .map(|p| p.id.clone())
        .collect();
    input
        .participations
        .retain(|p| !removed_periods.contains(&p.period_id));
    input
        .days
        .retain(|d| !removed_periods.contains(&d.period_id));
    for day in &input.days {
        ctx.check()?;
        if previous
            .days
            .iter()
            .any(|d| d.id == day.id && d.period_id != day.period_id)
        {
            bail!("Veranstaltungstag {} hat eine feste Periode", day.id)
        }
    }
    let removed_days: BTreeSet<_> = previous
        .days
        .iter()
        .filter(|d| !input.days.iter().any(|n| n.id == d.id))
        .map(|d| d.id.clone())
        .collect();
    // Otherwise the wishes for the former course would silently count for the new one.
    let previous_offers = index(&previous.offers, |o| o.id.as_str());
    for offer in &input.offers {
        ctx.check()?;
        if previous_offers
            .get(offer.id.as_str())
            .is_some_and(|before| before.course_id != offer.course_id)
        {
            bail!(
                "Angebot {} hat einen festen Kurs; für einen anderen Kurs ist ein neues Angebot nötig",
                offer.id
            )
        }
    }
    // Offers on a removed day must be explicitly reassigned or removed.
    if input.offers.iter().any(|o| {
        removed_days.contains(&o.day_id)
            && !previous
                .days
                .iter()
                .any(|d| d.id == o.day_id && removed_periods.contains(&d.period_id))
    }) {
        bail!("Angebote des entfernten Tages müssen neu zugeordnet oder entfernt werden")
    }
    input.offers.retain(|o| !removed_days.contains(&o.day_id));
    let removed_offers: BTreeSet<_> = previous
        .offers
        .iter()
        .filter(|o| !input.offers.iter().any(|n| n.id == o.id))
        .map(|o| o.id.clone())
        .collect();
    // Offers with a new day; the wishes on their former day are discarded.
    let moved_offers: HashSet<_> = previous
        .offers
        .iter()
        .filter(|o| {
            input
                .offers
                .iter()
                .any(|n| n.id == o.id && n.day_id != o.day_id)
        })
        .map(|o| o.id.clone())
        .collect();
    for id in &moved_offers {
        let before = previous
            .offers
            .iter()
            .find(|o| o.id == *id)
            .context("Angebot fehlt")?;
        let after = input
            .offers
            .iter()
            .find(|o| o.id == *id)
            .context("Angebot fehlt")?;
        let old_period = previous
            .days
            .iter()
            .find(|d| d.id == before.day_id)
            .context("Veranstaltungstag fehlt")?;
        let new_period = input
            .days
            .iter()
            .find(|d| d.id == after.day_id)
            .context("Veranstaltungstag fehlt")?;
        if old_period.period_id != new_period.period_id {
            bail!("Angebote können nur innerhalb ihrer Periode verschoben werden")
        }
    }
    input
        .restrictions
        .retain(|r| !removed_offers.contains(&r.offer_id));
    let participants: HashSet<_> = input
        .participations
        .iter()
        .map(|p| (p.period_id.clone(), p.student_id.clone()))
        .collect();
    let day_periods: HashMap<_, _> = previous
        .days
        .iter()
        .map(|d| (d.id.as_str(), d.period_id.as_str()))
        .collect();
    let new_days: HashMap<_, _> = input
        .offers
        .iter()
        .filter(|o| moved_offers.contains(&o.id))
        .map(|o| (o.id.as_str(), o.day_id.as_str()))
        .collect();
    let previous_wishes: HashSet<_> = previous
        .wishes
        .iter()
        .map(|w| {
            (
                w.student_id.as_str(),
                w.day_id.as_str(),
                w.offer_id.as_str(),
            )
        })
        .collect();
    input.wishes.retain(|w| {
        let keep = !removed_days.contains(&w.day_id)
            && !removed_offers.contains(&w.offer_id)
            && new_days
                .get(w.offer_id.as_str())
                .is_none_or(|day| *day == w.day_id)
            && day_periods
                .get(w.day_id.as_str())
                .is_none_or(|p| participants.contains(&(p.to_string(), w.student_id.clone())));
        // Cascades must also report newly proposed wishes, which are absent from removed_wishes.
        if !keep
            && !previous_wishes.contains(&(
                w.student_id.as_str(),
                w.day_id.as_str(),
                w.offer_id.as_str(),
            ))
        {
            rejected_wishes.push(RejectedWish {
                wish: w.clone(),
                reason: "Angebot, Tag oder Teilnahme wird mit derselben Änderung entfernt oder verschoben"
                    .into(),
            });
        }
        keep
    });
    let mut next = old.clone();
    let mean_resets: HashSet<_> = previous
        .days
        .iter()
        .filter(|d| removed_days.contains(&d.id))
        .map(|d| d.period_id.as_str())
        .chain(
            previous
                .offers
                .iter()
                .filter(|o| removed_offers.contains(&o.id) || moved_offers.contains(&o.id))
                .filter_map(|o| day_periods.get(o.day_id.as_str()).copied()),
        )
        .collect();
    next.allocations.retain(|a| {
        !removed_days.contains(&a.day_id)
            && !removed_offers.contains(&a.offer_id)
            && !moved_offers.contains(&a.offer_id)
            && day_periods
                .get(a.day_id.as_str())
                .is_some_and(|p| participants.contains(&(p.to_string(), a.student_id.clone())))
    });
    next.period_results.retain(|r| {
        !mean_resets.contains(r.period_id.as_str())
            && participants.contains(&(r.period_id.clone(), r.student_id.clone()))
    });
    next.allocation_runs
        .retain(|r| !removed_periods.contains(&r.period_id));
    let wishes = std::mem::take(&mut input.wishes);
    model::validate(ctx, &input)?;
    let mut kept = vec![];
    let rules = WishRules::new(&input);
    let mut seen_priorities = HashSet::new();
    let mut seen_offers = HashSet::new();
    for wish in wishes {
        if wish.priority < 1
            || !seen_priorities.insert((
                wish.student_id.clone(),
                wish.day_id.clone(),
                wish.priority,
            ))
            || !seen_offers.insert((
                wish.student_id.clone(),
                wish.day_id.clone(),
                wish.offer_id.clone(),
            ))
        {
            bail!("Wunschpriorität oder Angebotsauswahl ist ungültig oder mehrfach");
        }
        ctx.check()?;
        let reason = rules.reason(&wish);
        if reason.is_empty() {
            kept.push(wish);
        } else {
            rejected_wishes.push(RejectedWish { wish, reason });
        }
    }
    let mut old_lists = HashMap::<_, Vec<_>>::new();
    for wish in &previous.wishes {
        old_lists
            .entry((wish.student_id.as_str(), wish.day_id.as_str()))
            .or_default()
            .push(wish);
    }
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for wish in kept {
        groups
            .entry((wish.student_id.clone(), wish.day_id.clone()))
            .or_default()
            .push(wish);
    }
    for ((student, day), mut wishes) in groups {
        ctx.check()?;
        wishes.sort_by_key(|w| w.priority);
        let unchanged = old_lists
            .get(&(student.as_str(), day.as_str()))
            .is_some_and(|old| old.iter().copied().eq(&wishes));
        if !unchanged {
            for (i, wish) in wishes.iter_mut().enumerate() {
                let priority = (i + 1) as i64;
                if wish.priority != priority {
                    adjustments.push(adjustment(&student, &day, wish.priority, priority));
                    wish.priority = priority;
                }
            }
        }
        input.wishes.extend(wishes);
    }
    next.input = input;
    let mut changed = BTreeSet::new();
    for period in &previous.periods {
        ctx.check()?;
        if signature(previous, &period.id)? != signature(&next.input, &period.id)? {
            changed.insert(period.id.clone());
        }
    }
    invalidate(ctx, old, &mut next, &changed)?;
    next.validate(ctx)?;
    let effects = Effects {
        deleted_students: missing(&previous.students, &next.input.students, |s| &s.id)
            .into_iter()
            .map(|s| s.id)
            .collect(),
        removed_participations: missing(
            &previous.participations,
            &next.input.participations,
            |p| (&p.period_id, &p.student_id),
        ),
        removed_student_years: missing(&previous.student_years, &next.input.student_years, |y| {
            (y.start_year, &y.student_id)
        }),
        rejected_wishes,
        deleted_school_years: removed_years.into_iter().collect(),
        deleted_periods: removed_periods.into_iter().collect(),
        deleted_days: removed_days.into_iter().collect(),
        deleted_offers: removed_offers.into_iter().collect(),
        removed_wishes: missing(&previous.wishes, &next.input.wishes, |w| {
            (&w.student_id, &w.day_id, &w.offer_id)
        }),
        removed_allocations: missing(&old.allocations, &next.allocations, |a| {
            (&a.student_id, &a.day_id)
        }),
        removed_period_results: missing(&old.period_results, &next.period_results, |r| {
            (&r.student_id, &r.period_id)
        }),
        stale_periods: next
            .allocation_runs
            .iter()
            .filter(|r| {
                r.result_state == "stale"
                    && old
                        .allocation_runs
                        .iter()
                        .any(|o| o.period_id == r.period_id && o.result_state == "valid")
            })
            .map(|r| r.period_id.clone())
            .collect(),
        priority_adjustments: adjustments,
        removed_values: removed_values(previous, &next.input),
    };
    Ok(PreparedChange {
        expected: old.clone(),
        next,
        effects,
    })
}

/// Everything a calculation of this period depends on, as comparable text.
fn signature(input: &Dataset, id: &str) -> Result<String> {
    let Some(period) = input.periods.iter().find(|p| p.id == id) else {
        return Ok(String::new());
    };
    let days: HashSet<_> = input
        .days
        .iter()
        .filter(|d| d.period_id == id)
        .map(|d| d.id.as_str())
        .collect();
    let offers: HashSet<_> = input
        .offers
        .iter()
        .filter(|o| days.contains(o.day_id.as_str()))
        .map(|o| o.id.as_str())
        .collect();
    let mut parts = vec![serde_json::to_string(&(
        period.start_year,
        &period.start,
        &period.end,
        period.max_wishes,
        &period.scores,
    ))?];
    let restrictions: Vec<_> = (input.restrictions.iter())
        .filter(|r| offers.contains(r.offer_id.as_str()))
        .collect();
    // Only what a condition of this period names can change its result.
    let uses_grade = (restrictions.iter()).any(|r| matches!(r.condition, Condition::Grades { .. }));
    let used_attributes: HashSet<_> = (restrictions.iter())
        .filter_map(|r| match &r.condition {
            Condition::Attribute { attribute, .. } => Some(attribute.as_str()),
            _ => None,
        })
        .collect();
    let students = index(&input.students, |s| s.id.as_str());
    let years = index(&input.student_years, |y| {
        (y.start_year, y.student_id.as_str())
    });
    for participant in input.participations.iter().filter(|p| p.period_id == id) {
        let student = students
            .get(participant.student_id.as_str())
            .context("Schüler fehlt")?;
        let year = years
            .get(&(period.start_year, student.id.as_str()))
            .context("Schuljahresdaten fehlen")?;
        let mut attributes = student.attributes.clone();
        attributes.extend(year.attributes.clone());
        attributes.retain(|name, _| used_attributes.contains(name.as_str()));
        parts.push(serde_json::to_string(&(
            "student",
            &student.id,
            &student.gender,
            uses_grade.then_some(year.grade),
            attributes,
        ))?);
    }
    for day in input.days.iter().filter(|d| days.contains(d.id.as_str())) {
        parts.push(serde_json::to_string(&("day", &day.id, day.weekday))?);
    }
    for offer in input
        .offers
        .iter()
        .filter(|o| offers.contains(o.id.as_str()))
    {
        parts.push(serde_json::to_string(&(
            "offer",
            &offer.id,
            &offer.day_id,
            &offer.course_id,
        ))?);
    }
    for restriction in restrictions {
        parts.push(serde_json::to_string(&("restriction", restriction))?);
    }
    for wish in input
        .wishes
        .iter()
        .filter(|w| days.contains(w.day_id.as_str()))
    {
        parts.push(serde_json::to_string(&("wish", wish))?);
    }
    parts.sort();
    Ok(parts.join("\n"))
}

/// Students whose result of this period counts as history: those with a wish on one of its days.
pub(super) fn students_with_wish<'a>(input: &'a Dataset, period: &str) -> HashSet<&'a str> {
    let days: HashSet<_> = (input.days.iter())
        .filter(|d| d.period_id == period)
        .map(|d| d.id.as_str())
        .collect();
    (input.wishes.iter())
        .filter(|w| days.contains(w.day_id.as_str()))
        .map(|w| w.student_id.as_str())
        .collect()
}

pub(super) fn invalidate(
    ctx: &Context,
    old: &Snapshot,
    next: &mut Snapshot,
    changed: &BTreeSet<String>,
) -> Result<()> {
    let mut dirty = changed.clone();
    loop {
        let count = dirty.len();
        for period in &old.input.periods {
            ctx.check()?;
            if !dirty.contains(&period.id) {
                continue;
            }
            let mut affected = HashSet::new();
            for snapshot in [old, &*next] {
                let wished = students_with_wish(&snapshot.input, &period.id);
                // Stale results are no history, so no valid later run depends on them.
                affected.extend(
                    (snapshot.valid_results())
                        .filter(|r| r.period_id == period.id)
                        .map(|r| r.student_id.as_str())
                        .filter(|id| wished.contains(id)),
                );
            }
            for later in &next.input.periods {
                ctx.check()?;
                let earlier = period.end < later.start
                    || next
                        .input
                        .periods
                        .iter()
                        .any(|p| p.id == period.id && p.end < later.start);
                if period.id != later.id
                    && earlier
                    && next.input.participations.iter().any(|p| {
                        p.period_id == later.id && affected.contains(p.student_id.as_str())
                    })
                {
                    dirty.insert(later.id.clone());
                }
            }
        }
        if count == dirty.len() {
            break;
        }
    }
    for run in &mut next.allocation_runs {
        if dirty.contains(&run.period_id) {
            run.result_state = "stale".into();
        }
    }
    ctx.check()
}

pub(super) fn adjustment(student: &str, day: &str, before: i64, after: i64) -> String {
    format!("Schüler {student}, Tag {day}: Wunschpriorität {before} wird {after}")
}
