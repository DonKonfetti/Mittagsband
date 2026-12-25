//! The text a user reads before agreeing. It names no students, because it also appears in the
//! questions and logs of other programs.
use super::{
    Consequence, Effect, Replacement,
    consequences::{period_name, quoted},
};
use crate::{
    application::{Current, Extent, Review, reports::year_name},
    model::Period,
    store::Losses,
};

pub(super) const UNCHANGED: &str = "Nichts zu speichern: Die Planung enthält das alles schon.";

/// More names would hide the numbers.
const NAMES: usize = 3;

pub(super) fn of_change(review: &Review, losses: Losses, consequences: &[Consequence]) -> String {
    let (old, next) = (review.change.expected(), review.snapshot());
    let mut sentences = vec![];
    let mut sentence = |start: &str, parts: Vec<String>| {
        if !parts.is_empty() {
            sentences.push(format!("{start}: {}.", parts.join(", ")));
        }
    };
    let effects = review.effects();
    let period = |p: &Period| period_name(p, [&old.input, &next.input]);
    let years = |years: Vec<i16>| years.into_iter().map(year_name).collect::<Vec<_>>();
    let lost_periods = old.input.periods.iter();
    let lost_periods = lost_periods.filter(|p| effects.deleted_periods.contains(&p.id));
    let lost_courses = old.input.courses.iter();
    let lost_courses = lost_courses.filter(|c| effects.deleted_courses.contains(&c.id));
    // Losses first: some programs cut long texts.
    sentence(
        "Verloren",
        lost(
            losses,
            &years(effects.deleted_school_years.clone()),
            &lost_periods.map(period).collect::<Vec<_>>(),
            &lost_courses.map(|c| quoted(&c.name)).collect::<Vec<_>>(),
        ),
    );
    let new_years = next.input.school_years.iter();
    let new_years = new_years.filter(|y| !old.input.school_years.contains(y));
    let new_periods = next.input.periods.iter();
    let new_periods = new_periods.filter(|p| !old.input.periods.iter().any(|o| o.id == p.id));
    let new_years = years(new_years.map(|y| y.start_year).collect());
    let new_periods: Vec<_> = new_periods.map(period).collect();
    for (effect, start) in [
        (Effect::Created, "Neu"),
        (Effect::TakenOver, "Übernommen"),
        (Effect::Changed, "Geändert"),
        (Effect::LeftOut, "Ausgelassen"),
        (Effect::Rejected, "Unzulässig und nicht übernommen"),
    ] {
        let parts = RECORDS.iter().filter_map(|(record, one, many)| {
            let same = |c: &&Consequence| c.effect == effect && c.record == *record;
            let number = consequences.iter().filter(same).count();
            let names: &[String] = match (effect, *record) {
                (Effect::Created, "school_year") => &new_years,
                (Effect::Created, "period") => &new_periods,
                _ => &[],
            };
            count(number, one, many, names)
        });
        sentence(start, parts.collect());
    }
    let stale = next.input.periods.iter();
    let stale = stale.filter(|p| effects.stale_periods.contains(&p.id));
    let stale: Vec<_> = stale.map(period).collect();
    let stale = count(stale.len(), "Verteilung", "Verteilungen", &stale);
    sentence("Veraltet", stale.into_iter().collect());
    sentences.join(" ")
}

/// Rejected wishes and the like are worth knowing even if nothing changes.
pub(super) fn of_nothing(consequences: &[Consequence]) -> String {
    let rejected = |c: &&Consequence| c.effect == Effect::Rejected;
    match consequences.iter().filter(rejected).count() {
        0 => UNCHANGED.into(),
        1 => {
            "Nichts zu speichern: 1 Wunsch ist unzulässig, alles andere steht schon in der Planung."
                .into()
        }
        n => format!(
            "Nichts zu speichern: {n} Wünsche sind unzulässig, alles andere steht schon in der Planung."
        ),
    }
}

pub(super) fn of_restore(seen: &Current, sizes: &Replacement, destructive: bool) -> String {
    let after = extent(&sizes.after);
    match (seen, &sizes.before) {
        (Current::Unreadable(_), _) => format!(
            "Die Planungsdatei ist beschädigt und wird nicht mehr verwendet; sie bleibt liegen. Sicherung einspielen: {after}."
        ),
        (_, Some(before)) if destructive => format!(
            "Die ganze Planung wird durch eine Sicherung ersetzt. Bisher: {}. Danach: {after}.",
            extent(before)
        ),
        _ => format!("Sicherung in eine leere Planung einspielen: {after}."),
    }
}

/// Names of [`Consequence::record`] in German.
const RECORDS: [(&str, &str, &str); 12] = [
    ("school_year", "Schuljahr", "Schuljahre"),
    ("period", "Periode", "Perioden"),
    ("day", "Veranstaltungstag", "Veranstaltungstage"),
    ("student", "Schüler", "Schüler"),
    (
        "student_year",
        "Schuljahresangabe eines Schülers",
        "Schuljahresangaben von Schülern",
    ),
    ("participation", "Teilnahme", "Teilnahmen"),
    ("course", "Kurs", "Kurse"),
    (
        "course_alias",
        "weitere Kurskennung",
        "weitere Kurskennungen",
    ),
    ("offer", "Angebot", "Angebote"),
    ("wish_list", "Wunschliste", "Wunschlisten"),
    ("wish", "Wunsch", "Wünsche"),
    ("result", "Verteilung", "Verteilungen"),
];

fn count(number: usize, one: &str, many: &str, names: &[String]) -> Option<String> {
    let label = match number {
        0 => return None,
        1 => one,
        _ => many,
    };
    let more = if names.len() > NAMES { ", …" } else { "" };
    let names = names[..names.len().min(NAMES)].join(", ");
    Some(if names.is_empty() {
        format!("{number} {label}")
    } else {
        format!("{number} {label} ({names}{more})")
    })
}

fn lost(losses: Losses, years: &[String], periods: &[String], courses: &[String]) -> Vec<String> {
    let none = &[][..];
    let parts = [
        (losses.school_years, "Schuljahr", "Schuljahre", years),
        (losses.periods, "Periode", "Perioden", periods),
        (losses.students, "Schüler", "Schüler", none),
        (
            losses.student_years,
            "Schuljahresangabe eines Schülers",
            "Schuljahresangaben von Schülern",
            none,
        ),
        (losses.participations, "Teilnahme", "Teilnahmen", none),
        (losses.days, "Veranstaltungstag", "Veranstaltungstage", none),
        (losses.courses, "Kurs", "Kurse", courses),
        (
            losses.course_aliases,
            "weitere Kurskennung",
            "weitere Kurskennungen",
            none,
        ),
        (losses.offers, "Angebot", "Angebote", none),
        (losses.wishes, "Wunsch", "Wünsche", none),
        (losses.allocations, "Zuteilung", "Zuteilungen", none),
        (
            losses.period_results,
            "Periodenmittel",
            "Periodenmittel",
            none,
        ),
        (
            losses.allocation_runs,
            "Laufnachweis",
            "Laufnachweise",
            none,
        ),
        (losses.values, "Angabe", "Angaben", none),
    ];
    let parts = parts.into_iter();
    parts
        .filter_map(|(number, one, many, names)| count(number, one, many, names))
        .collect()
}

fn extent(extent: &Extent) -> String {
    let years: Vec<_> = extent.school_years.iter().copied().map(year_name).collect();
    let parts = [
        count(years.len(), "Schuljahr", "Schuljahre", &years),
        count(extent.periods, "Periode", "Perioden", &[]),
        count(extent.students, "Schüler", "Schüler", &[]),
        count(extent.courses, "Kurs", "Kurse", &[]),
        count(extent.wishes, "Wunsch", "Wünsche", &[]),
        count(extent.allocated_periods, "Verteilung", "Verteilungen", &[]),
    ];
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    if parts.is_empty() {
        "keine Daten".into()
    } else {
        parts.join(", ")
    }
}
