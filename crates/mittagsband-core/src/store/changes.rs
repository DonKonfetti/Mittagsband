use super::Snapshot;
use crate::{
    context::Context,
    domain::{
        Allocation, Attributes, JsonValue, PeriodResult, is_storable, null_default, to_json_value,
    },
    model::{self, Condition, Dataset, Wish},
    validation::{RejectedWish, WishRules},
};
use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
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
    pub deleted_courses: Vec<String>,
    pub deleted_course_aliases: Vec<String>,
    /// Periods whose stored run disappears together with its evidence.
    pub deleted_allocation_runs: Vec<String>,
    /// Students or their earlier means that are missing in the evidence of a run that stays. Only
    /// a backup can do that.
    #[serde(skip)]
    pub removed_history: usize,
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
    /// Stored values that remaining records exchange for others.
    pub changed_values: Vec<ChangedValue>,
}

/// How many stored records and values a change removes. Overwritten values are named in
/// [`Effects::changed_values`], but they are no loss.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Losses {
    #[serde(
        default,
        deserialize_with = "null_default",
        skip_serializing_if = "is_zero"
    )]
    pub students: usize,
    #[serde(
        default,
        deserialize_with = "null_default",
        skip_serializing_if = "is_zero"
    )]
    pub school_years: usize,
    #[serde(
        default,
        deserialize_with = "null_default",
        skip_serializing_if = "is_zero"
    )]
    pub student_years: usize,
    #[serde(
        default,
        deserialize_with = "null_default",
        skip_serializing_if = "is_zero"
    )]
    pub periods: usize,
    #[serde(
        default,
        deserialize_with = "null_default",
        skip_serializing_if = "is_zero"
    )]
    pub participations: usize,
    #[serde(
        default,
        deserialize_with = "null_default",
        skip_serializing_if = "is_zero"
    )]
    pub days: usize,
    #[serde(
        default,
        deserialize_with = "null_default",
        skip_serializing_if = "is_zero"
    )]
    pub courses: usize,
    #[serde(
        default,
        deserialize_with = "null_default",
        skip_serializing_if = "is_zero"
    )]
    pub course_aliases: usize,
    #[serde(
        default,
        deserialize_with = "null_default",
        skip_serializing_if = "is_zero"
    )]
    pub offers: usize,
    #[serde(
        default,
        deserialize_with = "null_default",
        skip_serializing_if = "is_zero"
    )]
    pub wishes: usize,
    #[serde(
        default,
        deserialize_with = "null_default",
        skip_serializing_if = "is_zero"
    )]
    pub allocations: usize,
    #[serde(
        default,
        deserialize_with = "null_default",
        skip_serializing_if = "is_zero"
    )]
    pub period_results: usize,
    #[serde(
        default,
        deserialize_with = "null_default",
        skip_serializing_if = "is_zero"
    )]
    pub allocation_runs: usize,
    #[serde(
        default,
        deserialize_with = "null_default",
        skip_serializing_if = "is_zero"
    )]
    pub values: usize,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

impl Losses {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl Effects {
    /// What disappears or changes if `next` takes the place of `old`.
    fn between(
        old: &Snapshot,
        next: &Snapshot,
        rejected_wishes: Vec<RejectedWish>,
        adjustments: Vec<String>,
    ) -> Result<Self> {
        fn ids<'a, T: Clone, K: Ord + Hash>(
            old: &'a [T],
            next: &'a [T],
            key: impl Fn(&T) -> K,
        ) -> Vec<K> {
            let gone = missing(old, next, &key);
            BTreeSet::from_iter(gone.iter().map(key))
                .into_iter()
                .collect()
        }
        let (a, b) = (&old.input, &next.input);
        let values = Values::between(a, b)?;
        let was_valid = |period: &str| {
            let mut runs = old.allocation_runs.iter();
            runs.any(|r| r.period_id == period && r.result_state == "valid")
        };
        Ok(Self {
            deleted_students: ids(&a.students, &b.students, |s| s.id.clone()),
            deleted_school_years: ids(&a.school_years, &b.school_years, |y| y.start_year),
            deleted_periods: ids(&a.periods, &b.periods, |p| p.id.clone()),
            deleted_days: ids(&a.days, &b.days, |d| d.id.clone()),
            deleted_offers: ids(&a.offers, &b.offers, |o| o.id.clone()),
            deleted_courses: ids(&a.courses, &b.courses, |c| c.id.clone()),
            deleted_course_aliases: ids(&a.course_aliases, &b.course_aliases, |a| a.id.clone()),
            deleted_allocation_runs: ids(&old.allocation_runs, &next.allocation_runs, |r| {
                r.period_id.clone()
            }),
            removed_history: removed_history(old, next),
            removed_participations: missing(&a.participations, &b.participations, |p| {
                (&p.period_id, &p.student_id)
            }),
            removed_student_years: missing(&a.student_years, &b.student_years, |y| {
                (y.start_year, &y.student_id)
            }),
            removed_wishes: missing(&a.wishes, &b.wishes, |w| {
                (&w.student_id, &w.day_id, &w.offer_id)
            }),
            removed_allocations: missing(&old.allocations, &next.allocations, |a| {
                (&a.student_id, &a.day_id)
            }),
            removed_period_results: missing(&old.period_results, &next.period_results, |r| {
                (&r.student_id, &r.period_id)
            }),
            stale_periods: (next.allocation_runs.iter())
                .filter(|r| r.result_state == "stale" && was_valid(&r.period_id))
                .map(|r| r.period_id.clone())
                .collect(),
            rejected_wishes,
            priority_adjustments: adjustments,
            removed_values: values.removed,
            changed_values: values.changed,
        })
    }

    pub fn losses(&self) -> Losses {
        Losses {
            students: self.deleted_students.len(),
            school_years: self.deleted_school_years.len(),
            student_years: self.removed_student_years.len(),
            periods: self.deleted_periods.len(),
            participations: self.removed_participations.len(),
            days: self.deleted_days.len(),
            courses: self.deleted_courses.len(),
            course_aliases: self.deleted_course_aliases.len(),
            offers: self.deleted_offers.len(),
            wishes: self.removed_wishes.len(),
            allocations: self.removed_allocations.len(),
            period_results: self.removed_period_results.len(),
            allocation_runs: self.deleted_allocation_runs.len(),
            values: self
                .removed_values
                .iter()
                .map(RemovedValue::count)
                .sum::<usize>()
                + self.removed_history,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RemovedValue {
    /// `students`, `student_years`, `courses` or `offers`.
    pub collection: &'static str,
    /// ID of the student, course or offer.
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_year: Option<i16>,
    /// `attributes`, `home_group`, `leader`, `variant` or `conditions`.
    pub field: &'static str,
    /// For attributes an object and for conditions a list, both with only the removed ones.
    pub value: JsonValue,
}

/// A stored value that a change overwrites. New values where nothing was stored are not listed.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ChangedValue {
    /// Name of the list in the file format; conditions belong to `offers`.
    pub collection: &'static str,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_year: Option<i16>,
    /// Only for wishes, together with the student as `id`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub day_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offer_id: Option<String>,
    /// Name in the file format, or `conditions`.
    pub field: &'static str,
    /// For attributes and conditions only those that change.
    pub before: JsonValue,
    pub after: JsonValue,
}
fn removed_history(old: &Snapshot, next: &Snapshot) -> usize {
    let after = index(&next.allocation_runs, |r| &r.period_id);
    let runs = old.allocation_runs.iter();
    let runs = runs.filter_map(|run| Some((run, after.get(&run.period_id)?)));
    runs.map(|(before, after)| {
        let kept = index(&after.history, |h| &h.student_id);
        let gone = before
            .history
            .iter()
            .filter(|h| match kept.get(&h.student_id) {
                Some(after) => h.mean.is_some() && after.mean.is_none(),
                None => true,
            });
        gone.count()
    })
    .sum()
}

impl RemovedValue {
    /// Attributes and conditions are listed together, but each of them is a value of its own.
    fn count(&self) -> usize {
        match (self.field, &self.value) {
            ("attributes", JsonValue::Object(values)) => values.len(),
            ("conditions", JsonValue::Array(values)) => values.len(),
            _ => 1,
        }
    }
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
            "conditions" => ("Bedingungen", "entfallen"),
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

/// Compares the values of all records that exist before and after the change.
#[derive(Default)]
struct Values {
    removed: Vec<RemovedValue>,
    changed: Vec<ChangedValue>,
}

/// The record a value belongs to.
#[derive(Clone)]
struct Owner {
    collection: &'static str,
    id: String,
    start_year: Option<i16>,
}

impl Values {
    fn between(old: &Dataset, next: &Dataset) -> Result<Self> {
        let mut out = Self::default();
        let owner = |collection, id: &str| Owner {
            collection,
            id: id.into(),
            start_year: None,
        };
        let fields = ["first_name", "last_name", "attributes"];
        out.records(
            &old.students,
            &next.students,
            |s| &s.id,
            &fields,
            |s| owner("students", &s.id),
        )?;
        out.records(
            &old.student_years,
            &next.student_years,
            |y| (y.start_year, &y.student_id),
            &["grade", "status", "attributes", "home_group"],
            |y| Owner {
                start_year: Some(y.start_year),
                ..owner("student_years", &y.student_id)
            },
        )?;
        let fields = ["start_year", "name", "start", "end", "max_wishes", "scores"];
        out.records(
            &old.periods,
            &next.periods,
            |p| &p.id,
            &fields,
            |p| owner("periods", &p.id),
        )?;
        let fields = ["name", "leader"];
        out.records(
            &old.courses,
            &next.courses,
            |c| &c.id,
            &fields,
            |c| owner("courses", &c.id),
        )?;
        out.records(
            &old.course_aliases,
            &next.course_aliases,
            |a| &a.id,
            &["course_id"],
            |a| owner("course_aliases", &a.id),
        )?;
        out.records(
            &old.days,
            &next.days,
            |d| &d.id,
            &["weekday"],
            |d| owner("days", &d.id),
        )?;
        let fields = ["day_id", "variant"];
        out.records(
            &old.offers,
            &next.offers,
            |o| &o.id,
            &fields,
            |o| owner("offers", &o.id),
        )?;
        out.conditions(old, next, |id| owner("offers", id))?;
        out.priorities(old, next);
        Ok(out)
    }

    fn records<'a, T: PartialEq + Serialize, K: Eq + Hash>(
        &mut self,
        old: &'a [T],
        next: &'a [T],
        key: impl Fn(&'a T) -> K,
        fields: &[&'static str],
        owner: impl Fn(&T) -> Owner,
    ) -> Result<()> {
        let next = index(next, &key);
        for before in old {
            let Some(after) = next.get(&key(before)).filter(|after| **after != before) else {
                continue;
            };
            let owner = owner(before);
            let (before, after) = (to_json_value(before)?, to_json_value(after)?);
            for field in fields {
                let (before, after) = (before[*field].clone(), after[*field].clone());
                match (before.as_object(), after.as_object()) {
                    (Some(before), Some(after)) => {
                        self.attributes(&owner, field, before.clone(), after.clone());
                    }
                    _ => self.value(&owner, field, before, after),
                }
            }
        }
        Ok(())
    }

    fn value(&mut self, owner: &Owner, field: &'static str, before: JsonValue, after: JsonValue) {
        if before == after || before == "" {
            return;
        }
        if after == "" {
            return self.remove(owner, field, before);
        }
        self.change(owner, field, before, after);
    }

    fn attributes(
        &mut self,
        owner: &Owner,
        field: &'static str,
        mut before: Attributes,
        mut after: Attributes,
    ) {
        let mut removed = before.clone();
        removed.retain(|name, _| !after.contains_key(name));
        before.retain(|name, value| after.get(name).is_some_and(|after| after != value));
        after.retain(|name, _| before.contains_key(name));
        if !removed.is_empty() {
            self.remove(owner, field, JsonValue::Object(removed));
        }
        if !before.is_empty() {
            let (before, after) = (JsonValue::Object(before), JsonValue::Object(after));
            self.change(owner, field, before, after);
        }
    }

    fn conditions(
        &mut self,
        old: &Dataset,
        next: &Dataset,
        owner: impl Fn(&str) -> Owner,
    ) -> Result<()> {
        let after = index(&next.restrictions, |r| (&r.offer_id, r.condition.slot()));
        let kept: HashSet<_> = next.offers.iter().map(|o| &o.id).collect();
        let mut offers = BTreeMap::<_, [Vec<&Condition>; 3]>::new();
        for restriction in old
            .restrictions
            .iter()
            .filter(|r| kept.contains(&r.offer_id))
        {
            let condition = &restriction.condition;
            let after = after.get(&(&restriction.offer_id, condition.slot()));
            if after.is_some_and(|after| condition.same(&after.condition)) {
                continue;
            }
            let id = restriction.offer_id.as_str();
            let [removed, before, now] = offers.entry(id).or_default();
            match after {
                None => removed.push(condition),
                Some(after) => {
                    before.push(condition);
                    now.push(&after.condition);
                }
            }
        }
        for (id, [removed, before, after]) in offers {
            if !removed.is_empty() {
                self.remove(&owner(id), "conditions", to_json_value(&removed)?);
            }
            if !before.is_empty() {
                let (before, after) = (to_json_value(&before)?, to_json_value(&after)?);
                self.change(&owner(id), "conditions", before, after);
            }
        }
        Ok(())
    }

    fn priorities(&mut self, old: &Dataset, next: &Dataset) {
        let next = index(&next.wishes, |w| (&w.student_id, &w.day_id, &w.offer_id));
        for wish in &old.wishes {
            let after = next.get(&(&wish.student_id, &wish.day_id, &wish.offer_id));
            if let Some(after) = after.filter(|after| after.priority != wish.priority) {
                self.changed.push(ChangedValue {
                    collection: "wishes",
                    id: wish.student_id.clone(),
                    start_year: None,
                    day_id: Some(wish.day_id.clone()),
                    offer_id: Some(wish.offer_id.clone()),
                    field: "priority",
                    before: wish.priority.into(),
                    after: after.priority.into(),
                });
            }
        }
    }

    fn remove(&mut self, owner: &Owner, field: &'static str, value: JsonValue) {
        let Owner {
            collection,
            id,
            start_year,
        } = owner.clone();
        self.removed.push(RemovedValue {
            collection,
            id,
            start_year,
            field,
            value,
        });
    }

    fn change(&mut self, owner: &Owner, field: &'static str, before: JsonValue, after: JsonValue) {
        let Owner {
            collection,
            id,
            start_year,
        } = owner.clone();
        self.changed.push(ChangedValue {
            collection,
            id,
            start_year,
            day_id: None,
            offer_id: None,
            field,
            before,
            after,
        });
    }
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

/// Students that the given records refer to.
pub(crate) fn delete_blocks<'a>(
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
    /// What a backup changes that replaces the whole plan. Only to show it: a backup may contain
    /// what a change must not alter, and is restored in a different way.
    pub(crate) fn replacement(old: &Snapshot, next: &Snapshot) -> Result<Self> {
        Ok(Self {
            effects: Effects::between(old, next, vec![], vec![])?,
            expected: old.clone(),
            next: next.clone(),
        })
    }
    pub fn effects(&self) -> &Effects {
        &self.effects
    }
    pub fn snapshot(&self) -> &Snapshot {
        &self.next
    }
    /// The stored state the change starts from.
    pub fn expected(&self) -> &Snapshot {
        &self.expected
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

/// Files may be nested deeper than the database allows.
pub(crate) fn check_depth(input: &Dataset) -> Result<()> {
    let students = (input.students.iter()).map(|s| (&s.id, &s.attributes));
    let years = (input.student_years.iter()).map(|y| (&y.student_id, &y.attributes));
    for (id, attributes) in students.chain(years) {
        if let Some((name, _)) = attributes.iter().find(|(_, value)| !is_storable(value)) {
            bail!("Schüler {id}: Attribut {name:?} ist zu tief verschachtelt");
        }
    }
    for restriction in &input.restrictions {
        if let Condition::Attribute { attribute, value } = &restriction.condition
            && !is_storable(value)
        {
            let offer = &restriction.offer_id;
            bail!("Angebot {offer}: Attribut {attribute:?} ist zu tief verschachtelt");
        }
    }
    Ok(())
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
    // The order of grades and genders has no meaning and must not make results stale.
    let conditions = index(&previous.restrictions, |r| {
        (&r.offer_id, r.condition.slot())
    });
    for restriction in &mut input.restrictions {
        let known = conditions.get(&(&restriction.offer_id, restriction.condition.slot()));
        if let Some(known) = known.filter(|known| known.condition.same(&restriction.condition)) {
            restriction.condition = known.condition.clone();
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
        // Otherwise wishes and results would silently move to another weekday.
        if (previous.days.iter()).any(|d| d.id == day.id && d.weekday != day.weekday) {
            bail!(
                "Veranstaltungstag {} hat einen festen Wochentag; für einen anderen ist ein neuer Tag nötig",
                day.id
            )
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
                stored: false,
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
    check_depth(&input)?;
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
            let key = (
                wish.student_id.as_str(),
                wish.day_id.as_str(),
                wish.offer_id.as_str(),
            );
            rejected_wishes.push(RejectedWish {
                stored: previous_wishes.contains(&key),
                wish,
                reason,
            });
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
    let effects = Effects::between(old, &next, rejected_wishes, adjustments)?;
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
