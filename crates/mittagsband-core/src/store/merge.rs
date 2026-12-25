//! Combine the records of an import with the stored ones.
use super::{RejectedWish, change_error, changes::adjustment};
use crate::{
    context::Context,
    domain::{Course, CourseAlias, Offer, id_valid, key},
    model::{self, Condition, Dataset, Import, Student, StudentYear, Wish},
    validation::{self, WishRules},
};
use anyhow::{Result, bail};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

fn merge<T: Clone + PartialEq>(
    old: &[T],
    incoming: &[T],
    key: impl Fn(&T) -> String,
) -> Result<Vec<T>> {
    let mut out = old.to_vec();
    let mut positions: HashMap<String, usize> =
        old.iter().enumerate().map(|(i, v)| (key(v), i)).collect();
    let mut seen = HashMap::new();
    for v in incoming {
        let k = key(v);
        if seen.get(&k).is_some_and(|previous| *previous != v) {
            return Err(change_error(
                "invalid",
                format!("widersprüchliche doppelte Datensätze {k}"),
            ));
        }
        seen.insert(k.clone(), v);
        if let Some(&i) = positions.get(&k) {
            out[i] = v.clone();
        } else {
            positions.insert(k, out.len());
            out.push(v.clone());
        }
    }
    Ok(out)
}

/// Take over the stored value where the file does not mention the field. New records stay as they are.
fn keep_omitted<T: Clone>(
    old: &[T],
    incoming: &[T],
    omitted: &BTreeSet<usize>,
    key: impl Fn(&T) -> String,
    keep: impl Fn(&mut T, &T),
) -> Vec<T> {
    let stored: HashMap<_, _> = old.iter().map(|v| (key(v), v)).collect();
    let mut out = incoming.to_vec();
    for (_, v) in (out.iter_mut().enumerate()).filter(|(i, _)| omitted.contains(i)) {
        if let Some(stored) = stored.get(&key(v)) {
            keep(v, stored);
        }
    }
    out
}

type MergedCourses = (Vec<Course>, Vec<CourseAlias>, HashMap<String, String>);
/// Courses are identified by name; other IDs of the same course become aliases.
fn merge_courses(old: &Dataset, import: &Import) -> Result<MergedCourses> {
    let input = &import.data;
    let leaders: HashMap<_, _> = (old.courses.iter())
        .map(|c| (c.id.as_str(), &c.leader))
        .collect();
    let mut aliases: HashMap<String, String> = old
        .course_aliases
        .iter()
        .map(|a| (a.id.clone(), a.course_id.clone()))
        .collect();
    let mut by_name: HashMap<String, String> = old
        .courses
        .iter()
        .map(|c| (c.name.clone(), c.id.clone()))
        .collect();
    let mut by_id: BTreeMap<String, Course> = old
        .courses
        .iter()
        .map(|c| (c.id.clone(), c.clone()))
        .collect();
    for c in &old.courses {
        aliases.insert(c.id.clone(), c.id.clone());
    }
    let mut seen = HashMap::new();
    for (i, c) in input.courses.iter().enumerate() {
        if !id_valid(&c.id) {
            bail!("ungültige Kurs-ID {:?}", c.id);
        }
        let mut c = c.clone();
        let source = c.id.clone();
        c.name = c.name.trim().into();
        if let Some(target) = aliases.get(&c.id) {
            c.id = target.clone();
        }
        if let Some(id) = by_name.get(&c.name)
            && id != &c.id
        {
            if by_id.contains_key(&c.id) {
                bail!("Kurs-ID {source} kollidiert mit dem Namen eines anderen bestehenden Kurses");
            }
            c.id = id.clone();
        }
        // Only now is it clear which stored course is meant.
        if import.omitted.leaders.contains(&i)
            && let Some(leader) = leaders.get(c.id.as_str())
        {
            c.leader = leader.to_string();
        }
        // Records with the same source ID also have the same target.
        if seen.get(&c.id).is_some_and(|p| p != &c) {
            bail!("widersprüchliche Kursdatensätze für Kurs {}", c.id);
        }
        seen.insert(c.id.clone(), c.clone());
        if let Some(previous) = by_id.get(&c.id) {
            by_name.remove(&previous.name);
        }
        by_name.insert(c.name.clone(), c.id.clone());
        aliases.insert(source, c.id.clone());
        aliases.insert(c.id.clone(), c.id.clone());
        by_id.insert(c.id.clone(), c);
    }
    // A course of the file may already be stored under another ID.
    let known = aliases.clone();
    for a in &input.course_aliases {
        let Some(course) = known.get(&a.course_id).filter(|_| id_valid(&a.id)) else {
            bail!("ungültiger Kursalias {} auf {}", a.id, a.course_id);
        };
        if aliases.get(&a.id).is_some_and(|target| target != course) {
            bail!(
                "Kursalias {} kollidiert mit einer bestehenden Kursidentität",
                a.id
            );
        }
        aliases.insert(a.id.clone(), course.clone());
    }
    let mut list = aliases
        .iter()
        .filter(|(id, target)| id != target)
        .map(|(id, target)| CourseAlias {
            id: id.clone(),
            course_id: target.clone(),
        })
        .collect::<Vec<_>>();
    list.sort_by(|a, b| a.id.cmp(&b.id));
    Ok((by_id.into_values().collect(), list, aliases))
}

struct MergedWishes {
    wishes: Vec<Wish>,
    /// Stored wishes that cannot be used any more.
    rejected: Vec<RejectedWish>,
    adjustments: Vec<String>,
}

/// Put usable incoming wishes at their priorities. A new offer replaces the stored wish with the
/// same priority; an offer already wished for only moves. The remaining usable stored wishes keep
/// their order and fill the free priorities. Lists stay as they are if every stored wish is still
/// usable and the import adds nothing, so repeating an import never changes a list again.
fn merge_wishes(
    old: &Dataset,
    moved_offers: &HashSet<&str>,
    incoming: Vec<Wish>,
    reason: impl Fn(&Wish) -> String,
) -> MergedWishes {
    let list = |w: &Wish| (w.student_id.clone(), w.day_id.clone());
    let mut lists = BTreeMap::<_, (Vec<&Wish>, Vec<Wish>)>::new();
    for wish in &old.wishes {
        lists.entry(list(wish)).or_default().0.push(wish);
    }
    for wish in incoming {
        lists.entry(list(&wish)).or_default().1.push(wish);
    }
    let mut out = MergedWishes {
        wishes: vec![],
        rejected: vec![],
        adjustments: vec![],
    };
    for ((student, day), (mut stored, incoming)) in lists {
        let moved = |w: &Wish| moved_offers.contains(w.offer_id.as_str());
        let usable = stored.iter().all(|w| !moved(w) && reason(w).is_empty());
        if usable && incoming.iter().all(|w| stored.contains(&w)) {
            out.wishes.extend(stored.into_iter().cloned());
            continue;
        }
        stored.sort_by_key(|w| w.priority);
        let known: HashSet<_> = stored.iter().map(|w| &w.offer_id).collect();
        let named: HashSet<_> = incoming.iter().map(|w| &w.offer_id).collect();
        let taken: HashSet<_> = incoming.iter().map(|w| w.priority).collect();
        let replaced: HashSet<_> = (incoming.iter())
            .filter(|w| !known.contains(&w.offer_id))
            .map(|w| w.priority)
            .collect();
        let mut free = (1..).filter(|priority| !taken.contains(priority));
        for wish in stored {
            if named.contains(&wish.offer_id) || replaced.contains(&wish.priority) || moved(wish) {
                continue;
            }
            // The former priority does not matter, because the wish may get a better one.
            let problem = reason(&Wish {
                priority: 1,
                ..wish.clone()
            });
            if !problem.is_empty() {
                out.rejected.push(RejectedWish {
                    wish: wish.clone(),
                    reason: problem,
                });
                continue;
            }
            let Some(priority) = free.next() else { break };
            let next = Wish {
                priority,
                ..wish.clone()
            };
            // Only the last wishes of a full list can exceed the maximum here.
            if !reason(&next).is_empty() {
                let reason = reason(wish);
                if !reason.is_empty() {
                    let wish = wish.clone();
                    out.rejected.push(RejectedWish { wish, reason });
                }
                continue;
            }
            if priority != wish.priority {
                out.adjustments
                    .push(adjustment(&student, &day, wish.priority, priority));
            }
            out.wishes.push(next);
        }
        out.wishes.extend(incoming);
    }
    out
}

/// Merge the mentioned records into the stored ones. Also returns the wishes that cannot be used
/// and notices about changed priorities of stored wishes.
pub(super) fn merge_input(
    ctx: &Context,
    old: &Dataset,
    import: &Import,
) -> Result<(Dataset, Vec<RejectedWish>, Vec<String>)> {
    let Import {
        data: input,
        omitted,
    } = import;
    ctx.check()?;
    let mut next = old.clone();
    next.school_years = merge(&old.school_years, &input.school_years, |y| {
        y.start_year.to_string()
    })?;
    let id = |s: &Student| s.id.clone();
    let students = keep_omitted(
        &old.students,
        &input.students,
        &omitted.student_attributes,
        id,
        |s, stored| s.attributes = stored.attributes.clone(),
    );
    next.students = merge(&old.students, &students, id)?;
    let id = |y: &StudentYear| key(&[&y.start_year.to_string(), &y.student_id]);
    let years = keep_omitted(
        &old.student_years,
        &input.student_years,
        &omitted.year_attributes,
        id,
        |y, stored| y.attributes = stored.attributes.clone(),
    );
    let years = keep_omitted(
        &old.student_years,
        &years,
        &omitted.home_groups,
        id,
        |y, s| y.home_group = s.home_group.clone(),
    );
    next.student_years = merge(&old.student_years, &years, id)?;
    next.periods = merge(&old.periods, &input.periods, |p| p.id.clone())?;
    next.participations = merge(&old.participations, &input.participations, |p| {
        key(&[&p.period_id, &p.student_id])
    })?;
    next.days = merge(&old.days, &input.days, |d| d.id.clone())?;
    let (courses, aliases, ids) = merge_courses(old, import)?;
    next.courses = courses;
    next.course_aliases = aliases;
    let id = |o: &Offer| o.id.clone();
    let mut offers = keep_omitted(
        &old.offers,
        &input.offers,
        &omitted.variants,
        id,
        |o, stored| o.variant = stored.variant.clone(),
    );
    for offer in &mut offers {
        if let Some(id) = ids.get(&offer.course_id) {
            offer.course_id = id.clone();
        }
    }
    next.offers = merge(&old.offers, &offers, id)?;
    next.restrictions = merge(&old.restrictions, &input.restrictions, |r| {
        let (kind, attribute) = match &r.condition {
            Condition::MaxParticipants { .. } => ("max_participants", ""),
            Condition::Grades { .. } => ("grades", ""),
            Condition::Genders { .. } => ("genders", ""),
            Condition::Attribute { attribute, .. } => ("attribute", attribute.as_str()),
        };
        key(&[&r.offer_id, kind, attribute])
    })?;
    // Conditions and participants may change with the same import.
    next.wishes.clear();
    model::validate(ctx, &next)?;
    let days: HashMap<_, _> = next.offers.iter().map(|o| (&o.id, &o.day_id)).collect();
    let moved: HashSet<_> = (old.offers.iter())
        .filter(|o| days.get(&o.id).is_some_and(|day| **day != o.day_id))
        .map(|o| o.id.as_str())
        .collect();
    let (wishes, mut rejected) = validation::clean_wishes(ctx, &next, &input.wishes)?;
    let rules = WishRules::new(&next);
    let merged = merge_wishes(old, &moved, wishes, |w| rules.reason(w));
    next.wishes = merged.wishes;
    rejected.extend(merged.rejected);
    ctx.check()?;
    Ok((next, rejected, merged.adjustments))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplicate_conflicts_do_not_replace_the_original() {
        let old = vec![Course {
            id: "a".into(),
            name: "A".into(),
            leader: String::new(),
        }];
        let input = vec![
            Course {
                id: "a".into(),
                name: "B".into(),
                leader: String::new(),
            },
            Course {
                id: "a".into(),
                name: "C".into(),
                leader: String::new(),
            },
        ];
        assert!(merge(&old, &input, |c| c.id.clone()).is_err());
        assert_eq!(old[0].name, "A");
    }
    #[test]
    fn course_aliases_keep_source_identity_and_reject_collisions() {
        let old = Dataset {
            courses: vec![
                Course {
                    id: "a".into(),
                    name: "A".into(),
                    leader: String::new(),
                },
                Course {
                    id: "b".into(),
                    name: "B".into(),
                    leader: String::new(),
                },
            ],
            ..Dataset::default()
        };
        let input = Dataset {
            courses: vec![Course {
                id: "alias".into(),
                name: "A".into(),
                leader: String::new(),
            }],
            ..Dataset::default()
        };
        let (courses, aliases, _) = merge_courses(&old, &input.into()).unwrap();
        assert_eq!(courses.len(), 2);
        assert!(
            aliases
                .iter()
                .any(|a| a.id == "alias" && a.course_id == "a")
        );
        let conflict = Dataset {
            courses: vec![Course {
                id: "a".into(),
                name: "B".into(),
                leader: String::new(),
            }],
            ..Dataset::default()
        };
        assert!(merge_courses(&old, &conflict.into()).is_err());
    }
}
