//! Period fields, eligibility and wish rules independent of persistence.
use crate::{
    context::Context,
    domain::*,
    model::{Condition, Dataset, Period, Student, StudentYear, Wish, attribute},
};
use anyhow::Result;
use jiff::civil::Date;
use num_traits::{One, Signed};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PeriodField {
    Name,
    Start,
    End,
    WishLimit,
    Scores,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PeriodIssue {
    NameRequired,
    InvalidStart,
    InvalidEnd,
    EndBeforeStart,
    InvalidWishLimit,
    ScoreCount { expected: i64, actual: usize },
    InvalidScore { priority: usize },
    FirstScore,
    ScoreOrder { priority: usize },
}

impl PeriodIssue {
    pub fn field(&self) -> PeriodField {
        match self {
            Self::NameRequired => PeriodField::Name,
            Self::InvalidStart => PeriodField::Start,
            Self::InvalidEnd | Self::EndBeforeStart => PeriodField::End,
            Self::InvalidWishLimit => PeriodField::WishLimit,
            Self::ScoreCount { .. }
            | Self::InvalidScore { .. }
            | Self::FirstScore
            | Self::ScoreOrder { .. } => PeriodField::Scores,
        }
    }
}

impl std::fmt::Display for PeriodIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NameRequired => write!(f, "Bitte einen Namen eingeben."),
            Self::InvalidStart => write!(f, "Bitte ein gültiges Beginndatum eingeben."),
            Self::InvalidEnd => write!(f, "Bitte ein gültiges Enddatum eingeben."),
            Self::EndBeforeStart => write!(f, "Das Ende muss am oder nach dem Beginn liegen."),
            Self::InvalidWishLimit => write!(f, "Bitte eine ganze Zahl ab 1 eingeben."),
            Self::ScoreCount { expected, actual } => write!(
                f,
                "Für maximal {expected} Wünsche sind {expected} Punktewerte erforderlich. Eingetragen: {actual}."
            ),
            Self::InvalidScore { priority } => write!(
                f,
                "Punktewert {priority} ist ungültig. Bitte eine Zahl oder einen Bruch eingeben."
            ),
            Self::FirstScore => write!(f, "Der erste Punktewert muss 1 sein."),
            Self::ScoreOrder { priority } => write!(
                f,
                "Punktewert {priority} muss zwischen 0 und dem vorherigen Wert liegen."
            ),
        }
    }
}

/// Validate the fields of a period independently of IDs, persistence and references.
pub fn period_issues(ctx: &Context, period: &Period) -> Result<Vec<PeriodIssue>> {
    fn date(value: &str) -> Option<Date> {
        (value.len() == 10 && value.is_ascii())
            .then(|| value.parse::<Date>().ok())
            .flatten()
            .filter(|date| date.to_string() == value)
    }

    ctx.check()?;
    let mut issues = Vec::new();
    if period.name.trim().is_empty() {
        issues.push(PeriodIssue::NameRequired);
    }
    let start = date(&period.start);
    let end = date(&period.end);
    if start.is_none() {
        issues.push(PeriodIssue::InvalidStart);
    }
    if end.is_none() {
        issues.push(PeriodIssue::InvalidEnd);
    }
    if matches!((start, end), (Some(start), Some(end)) if end < start) {
        issues.push(PeriodIssue::EndBeforeStart);
    }

    if period.max_wishes < 1 {
        issues.push(PeriodIssue::InvalidWishLimit);
    } else if period.scores.len() as i64 != period.max_wishes {
        issues.push(PeriodIssue::ScoreCount {
            expected: period.max_wishes,
            actual: period.scores.len(),
        });
    }

    let mut previous = num_rational::BigRational::one();
    for (index, score) in period.scores.iter().enumerate() {
        ctx.check()?;
        let priority = index + 1;
        let issue = match score.try_rat() {
            Err(_) => PeriodIssue::InvalidScore { priority },
            Ok(score) if index == 0 && score != previous => PeriodIssue::FirstScore,
            Ok(score) if score.is_negative() || score > previous => {
                PeriodIssue::ScoreOrder { priority }
            }
            Ok(score) => {
                previous = score;
                continue;
            }
        };
        issues.push(issue);
        break;
    }
    Ok(issues)
}

/// Why this condition excludes the student; capacity is not a matter of eligibility.
pub(crate) fn unmet_condition(
    student: &Student,
    year: &StudentYear,
    condition: &Condition,
) -> Option<String> {
    match condition {
        Condition::Grades { value } if !value.contains(&year.grade) => Some(format!(
            "Klassenstufe {} nicht zugelassen; erlaubt: {}",
            year.grade,
            canonical(value)
        )),
        Condition::Genders { value } if !value.contains(&student.gender) => Some(format!(
            // Der Grund kann an Dritte gehen; das gespeicherte Geschlecht nennt er deshalb nicht.
            "Geschlecht nicht zugelassen; erlaubt: {}",
            canonical(value)
        )),
        Condition::Attribute {
            attribute: name,
            value,
        } => match attribute(student, year, name) {
            None => Some(format!("benötigtes Schülerattribut {name:?} fehlt")),
            Some(actual) if !equal(actual, value) => Some(format!(
                "Schülerattribut {name:?} erfüllt die Teilnahmebedingung nicht; erwartet: {}",
                canonical(value)
            )),
            Some(_) => None,
        },
        _ => None,
    }
}

/// Looks up which students may take part in which offers.
pub(crate) struct Eligibility<'a> {
    students: HashMap<&'a str, &'a Student>,
    /// The school-year record of every participant by period.
    participants: HashMap<(&'a str, &'a str), &'a StudentYear>,
    periods: HashMap<&'a str, &'a str>,
    conditions: HashMap<&'a str, Vec<&'a Condition>>,
}
impl<'a> Eligibility<'a> {
    pub fn new(d: &'a Dataset) -> Self {
        let start_years: HashMap<_, _> = (d.periods.iter())
            .map(|p| (p.id.as_str(), p.start_year))
            .collect();
        let years: HashMap<_, _> = (d.student_years.iter())
            .map(|y| ((y.start_year, y.student_id.as_str()), y))
            .collect();
        let participants = d.participations.iter().filter_map(|p| {
            let (period, student) = (p.period_id.as_str(), p.student_id.as_str());
            let year = years.get(&(*start_years.get(period)?, student))?;
            Some(((period, student), *year))
        });
        let mut conditions = HashMap::<_, Vec<_>>::new();
        for r in &d.restrictions {
            let offer = conditions.entry(r.offer_id.as_str()).or_default();
            offer.push(&r.condition);
        }
        Self {
            students: d.students.iter().map(|s| (s.id.as_str(), s)).collect(),
            participants: participants.collect(),
            periods: (d.days.iter())
                .map(|day| (day.id.as_str(), day.period_id.as_str()))
                .collect(),
            conditions,
        }
    }
    pub fn eligible(&self, student_id: &str, offer: &Offer) -> bool {
        self.reason(student_id, offer).is_empty()
    }
    /// Why the student may not take part; empty if they may.
    pub fn reason(&self, student_id: &str, offer: &Offer) -> String {
        let Some(student) = self.students.get(student_id) else {
            return "unbekannter Schüler".into();
        };
        let period = self.periods.get(offer.day_id.as_str()).unwrap_or(&"");
        let Some(year) = self.participants.get(&(*period, student_id)) else {
            return format!("keine Schülerteilnahme an Periode {}", quoted_id(period));
        };
        let conditions = self.conditions.get(offer.id.as_str());
        (conditions.into_iter().flatten())
            .find_map(|condition| unmet_condition(student, year, condition))
            .unwrap_or_default()
    }
}

const ID_PART: usize = 30;

/// An ID from outside. It can contain anything, and only a part of it may differ.
pub(crate) fn short_id(id: &str) -> String {
    let length = id.chars().count();
    if length <= 2 * ID_PART {
        return id.escape_debug().to_string();
    }
    let part = |skip: usize| -> String { id.chars().skip(skip).take(ID_PART).collect() };
    let (start, end) = (part(0), part(length - ID_PART));
    // FNV-1a, because the difference can be in the part that is not shown.
    let check = id.bytes().fold(0x811c_9dc5_u32, |check, byte| {
        (check ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    format!(
        "{}…{} ({length} Zeichen, Prüfwert {check:08x})",
        start.escape_debug(),
        end.escape_debug()
    )
}

fn quoted_id(id: &str) -> String {
    if id.chars().count() <= 2 * ID_PART {
        format!("{id:?}")
    } else {
        format!("\"{}\"", short_id(id))
    }
}

/// A wish that is not used, and why.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RejectedWish {
    #[serde(flatten)]
    pub wish: Wish,
    pub reason: String,
    /// A stored wish that is not possible any more, not one that was submitted. The same wish
    /// can be both.
    #[serde(skip)]
    pub stored: bool,
}
impl std::fmt::Display for RejectedWish {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let w = &self.wish;
        write!(
            f,
            "Schüler {}, Tag {}, Wunsch {} ({}): {}",
            quoted_id(&w.student_id),
            quoted_id(&w.day_id),
            w.priority,
            quoted_id(&w.offer_id),
            self.reason
        )
    }
}

/// Checks single wishes against validated base data.
pub(crate) struct WishRules<'a> {
    offers: HashMap<&'a str, &'a Offer>,
    limits: HashMap<&'a str, i64>,
    eligibility: Eligibility<'a>,
}
impl<'a> WishRules<'a> {
    pub fn new(d: &'a Dataset) -> Self {
        let max: HashMap<_, _> = d.periods.iter().map(|p| (&p.id, p.max_wishes)).collect();
        Self {
            offers: d.offers.iter().map(|o| (o.id.as_str(), o)).collect(),
            limits: (d.days.iter())
                .map(|day| (day.id.as_str(), max[&day.period_id]))
                .collect(),
            eligibility: Eligibility::new(d),
        }
    }
    /// Why this wish cannot be used; empty if it can.
    pub fn reason(&self, w: &Wish) -> String {
        let Some(max) = self.limits.get(w.day_id.as_str()) else {
            return "unbekannter Veranstaltungstag".into();
        };
        let Some(offer) = self.offers.get(w.offer_id.as_str()) else {
            return "unbekanntes Kursangebot".into();
        };
        if offer.day_id != w.day_id {
            return format!(
                "Angebot findet an Tag {} statt, nicht am angegebenen Veranstaltungstag",
                quoted_id(&offer.day_id)
            );
        }
        if w.priority < 1 || w.priority > *max {
            return format!("unzulässige Priorität; erlaubt: 1 bis {max}");
        }
        self.eligibility.reason(&w.student_id, offer)
    }
}

/// Separate usable wishes from invalid, repeated and contradictory ones.
pub(crate) fn clean_wishes(
    ctx: &Context,
    d: &Dataset,
    input: &[Wish],
) -> Result<(Vec<Wish>, Vec<RejectedWish>)> {
    ctx.check()?;
    let rules = WishRules::new(d);
    let mut rejected = vec![];
    let mut reject = |wish: Wish, reason: String| {
        rejected.push(RejectedWish {
            wish,
            reason,
            stored: false,
        });
    };
    let mut best = BTreeMap::<String, Wish>::new();
    for w in input {
        ctx.check()?;
        let reason = rules.reason(w);
        if !reason.is_empty() {
            reject(w.clone(), reason);
            continue;
        }
        let k = key(&[&w.student_id, &w.day_id, &w.offer_id]);
        if let Some(old) = best.get_mut(&k) {
            let removed = if w.priority < old.priority {
                std::mem::replace(old, w.clone())
            } else {
                w.clone()
            };
            reject(
                removed,
                "mehrfach genanntes Angebot; geprüft wird nur der Eintrag mit der höchsten Priorität".into(),
            );
        } else {
            best.insert(k, w.clone());
        }
    }
    let mut groups = BTreeMap::<String, Vec<Wish>>::new();
    for w in best.into_values() {
        groups
            .entry(key(&[&w.student_id, &w.day_id, &w.priority.to_string()]))
            .or_default()
            .push(w);
    }
    let mut out = vec![];
    for mut ws in groups.into_values() {
        if ws.len() > 1 {
            ws.sort_by(|a, b| a.offer_id.cmp(&b.offer_id));
            for w in ws {
                reject(
                    w,
                    "verschiedene Angebote mit derselben Priorität; alle entfernt".into(),
                );
            }
        } else {
            out.extend(ws)
        }
    }
    out.sort_by(|a, b| {
        (&a.student_id, &a.day_id, a.priority).cmp(&(&b.student_id, &b.day_id, b.priority))
    });
    ctx.check()?;
    Ok((out, rejected))
}
/// Close gaps in the priorities on the given days.
pub(crate) fn normalize_wishes(
    ctx: &Context,
    input: &[Wish],
    days: &HashSet<String>,
) -> Result<Vec<Wish>> {
    ctx.check()?;
    let mut out = input.to_vec();
    out.sort_by(|a, b| {
        (&a.student_id, &a.day_id, a.priority).cmp(&(&b.student_id, &b.day_id, b.priority))
    });
    let mut previous = None;
    let mut rank = 0;
    for w in &mut out {
        ctx.check()?;
        let current = (w.student_id.clone(), w.day_id.clone());
        if previous.as_ref() != Some(&current) {
            rank = 0;
            previous = Some(current)
        }
        rank += 1;
        if days.contains(&w.day_id) {
            w.priority = rank;
        }
    }
    ctx.check()?;
    Ok(out)
}
pub(crate) fn period_wish_days(d: &Dataset, period: &str) -> HashSet<String> {
    d.days
        .iter()
        .filter(|day| day.period_id == period)
        .map(|day| day.id.clone())
        .collect()
}
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{json_value as json, model};
    /// Unlike the example files, with an unavailable offer and several conditions at once.
    pub(crate) fn sample() -> Dataset {
        let data: Dataset = crate::domain::from_json_value(&json!({"schema_version":(model::SCHEMA_VERSION),"school_years":[{"start_year":2026}],"periods":[{"id":"p","start_year":2026,"name":"Testperiode","start":"2026-10-01","end":"2027-01-31","max_wishes":3,"scores":["1","1/2","0"]}],"students":[{"id":"s","first_name":"Beispielkind","last_name":"A","gender":"female","attributes":{"member":true}},{"id":"b","first_name":"Beispielkind","last_name":"B","gender":"male"}],"student_years":[{"start_year":2026,"student_id":"s","grade":4,"status":"active","attributes":{"member":false}},{"start_year":2026,"student_id":"b","grade":2,"status":"active"}],"participations":[{"period_id":"p","student_id":"s"},{"period_id":"p","student_id":"b"}],"courses":[{"id":"c","name":"Beispielkurs"}],"days":[{"id":"tue","period_id":"p","weekday":2},{"id":"thu","period_id":"p","weekday":4}],"offers":[{"id":"open","day_id":"tue","course_id":"c"},{"id":"restricted","day_id":"tue","course_id":"c"},{"id":"other-day","day_id":"thu","course_id":"c"}],"restrictions":[{"offer_id":"open","condition":{"max_participants":{"value":0}}},{"offer_id":"restricted","condition":{"grades":{"value":[4,5]}}},{"offer_id":"restricted","condition":{"genders":{"value":["female"]}}},{"offer_id":"restricted","condition":{"attribute":{"attribute":"member","value":false}}}]})).unwrap();
        model::validate(&Context::background(), &data).unwrap();
        data
    }
    fn member(value: JsonValue) -> Condition {
        Condition::Attribute {
            attribute: "member".into(),
            value,
        }
    }
    fn clean(d: &Dataset, input: &[Wish]) -> (Vec<Wish>, Vec<RejectedWish>) {
        clean_wishes(&Context::background(), d, input).unwrap()
    }
    fn w(p: i64, o: &str) -> Wish {
        Wish {
            student_id: "s".into(),
            day_id: "tue".into(),
            priority: p,
            offer_id: o.into(),
        }
    }
    #[test]
    fn period_fields_report_date_order_and_score_count_separately() {
        let data = sample();
        let mut period = data.periods[0].clone();
        period.start = "2026-03-01".into();
        period.end = "2026-02-28".into();
        period.scores = vec![Score::new("1").unwrap()];
        period.max_wishes = 3;
        assert_eq!(
            period_issues(&Context::background(), &period).unwrap(),
            [
                PeriodIssue::EndBeforeStart,
                PeriodIssue::ScoreCount {
                    expected: 3,
                    actual: 1
                },
            ]
        );
    }

    #[test]
    fn scores_start_at_one_and_never_rise_or_become_negative() {
        let mut period = sample().periods.remove(0);
        let mut issues = |scores: [&str; 3]| {
            period.scores = scores.map(|s| Score::new(s).unwrap()).to_vec();
            period_issues(&Context::background(), &period).unwrap()
        };
        for scores in [["1", "1", "1"], ["1", "1/2", "0"], ["1", "0", "0"]] {
            assert_eq!(issues(scores), []);
        }
        for first in ["0", "1/2", "2", "-1"] {
            assert_eq!(issues([first, "0", "0"]), [PeriodIssue::FirstScore]);
        }
        for (scores, priority) in [
            (["1", "3/2", "0"], 2),
            (["1", "1/2", "3/4"], 3),
            (["1", "1/2", "-1/4"], 3),
        ] {
            assert_eq!(issues(scores), [PeriodIssue::ScoreOrder { priority }]);
        }
    }

    #[test]
    fn period_dates_need_fixed_four_digit_years() {
        let ctx = Context::background();
        for (start, end) in [
            ("+10000-01-01", "+10000-12-31"),
            ("-0001-01-01", "0000-12-31"),
            ("2026-1-01", "2026-12-31"),
            ("2026-01-1", "2026-12-31"),
        ] {
            let mut period = sample().periods.remove(0);
            period.start = start.into();
            period.end = end.into();
            assert!(!period_issues(&ctx, &period).unwrap().is_empty(), "{start}");
        }
        for year in ["0000", "0001", "9999"] {
            let mut period = sample().periods.remove(0);
            period.start = format!("{year}-01-01");
            period.end = format!("{year}-12-31");
            assert!(period_issues(&ctx, &period).unwrap().is_empty(), "{year}");
        }
    }
    #[test]
    fn eligibility_precedence() {
        let eligible = |d: &Dataset, student: &str, offer: usize| {
            Eligibility::new(d).eligible(student, &d.offers[offer])
        };
        let mut d = sample();
        assert!(eligible(&d, "s", 1));
        assert!(eligible(&d, "s", 0));
        assert!(!eligible(&d, "b", 1));
        d.student_years[0].attributes.clear();
        assert!(!eligible(&d, "s", 1));
        d.restrictions[3].condition = member(json!(true));
        assert!(eligible(&d, "s", 1));
        d.students[0].attributes.clear();
        assert!(!eligible(&d, "s", 1));
        // Neither the missing value nor another type counts as the expected value.
        d.restrictions[3].condition = member(json!(false));
        assert!(!eligible(&d, "s", 1));
        d.students[0]
            .attributes
            .insert("member".into(), json!("false"));
        assert!(!eligible(&d, "s", 1));
        d.students[0]
            .attributes
            .insert("member".into(), json!(false));
        assert!(eligible(&d, "s", 1));
        // Every condition is required.
        d.student_years[0].grade = 3;
        assert!(!eligible(&d, "s", 1));
    }
    #[test]
    fn the_record_of_another_school_year_has_no_influence() {
        let mut d = sample();
        d.school_years.push(model::SchoolYear { start_year: 2027 });
        let mut year = d.student_years[0].clone();
        year.start_year = 2027;
        year.grade = 9;
        year.attributes.insert("member".into(), json!(true));
        d.student_years.push(year);
        let mut period = d.periods[0].clone();
        period.id = "next".into();
        period.start_year = 2027;
        d.periods.push(period);
        d.participations.push(model::Participation {
            period_id: "next".into(),
            student_id: "s".into(),
        });
        assert!(Eligibility::new(&d).eligible("s", &d.offers[1]));
        d.days[0].period_id = "next".into();
        let reason = Eligibility::new(&d).reason("s", &d.offers[1]);
        assert!(reason.contains("Klassenstufe 9"), "{reason}");
    }
    #[test]
    fn deterministic_conflict_warnings() {
        let d = sample();
        let input = vec![w(1, "restricted"), w(1, "open")];
        let (_, want) = clean(&d, &input);
        assert_eq!(want.len(), 2);
        for _ in 0..25 {
            assert_eq!(clean(&d, &input).1, want);
        }
    }
    #[test]
    fn attribute_numeric_spelling_is_not_coerced() {
        let mut d = sample();
        d.restrictions[3].condition = member(parse_json_value("5e0").unwrap());
        for (spelling, want) in [("5e+0", false), ("5e0", true)] {
            let value = parse_json_value(spelling).unwrap();
            d.student_years[0].attributes.insert("member".into(), value);
            assert_eq!(Eligibility::new(&d).eligible("s", &d.offers[1]), want);
        }
    }
    #[test]
    fn unusable_repeated_and_contradictory_wishes_are_sorted_out() {
        let d = sample();
        let cases = [
            (vec![], vec![], 0),
            (vec![w(1, "open")], vec![w(1, "open")], 0),
            (vec![w(3, "open")], vec![w(3, "open")], 0),
            (vec![w(1, "missing"), w(2, "open")], vec![w(2, "open")], 1),
            (vec![w(1, "other-day")], vec![], 1),
            (vec![w(4, "open")], vec![], 1),
            (vec![w(0, "open")], vec![], 1),
            (vec![w(-1, "open")], vec![], 1),
            (vec![w(3, "open"), w(2, "open")], vec![w(2, "open")], 1),
            (vec![w(2, "open"), w(2, "open")], vec![w(2, "open")], 1),
            (vec![w(1, "open"), w(1, "restricted")], vec![], 2),
        ];
        for (input, want, count) in cases {
            let (out, rejected) = clean(&d, &input);
            assert_eq!(out, want);
            assert_eq!(rejected.len(), count);
        }
    }
    #[test]
    fn normalization() {
        let input = vec![
            Wish {
                student_id: "b".into(),
                day_id: "tue".into(),
                priority: 5,
                offer_id: "b5".into(),
            },
            Wish {
                student_id: "a".into(),
                day_id: "thu".into(),
                priority: 3,
                offer_id: "th3".into(),
            },
            Wish {
                student_id: "a".into(),
                day_id: "tue".into(),
                priority: 4,
                offer_id: "a4".into(),
            },
            Wish {
                student_id: "b".into(),
                day_id: "tue".into(),
                priority: 2,
                offer_id: "b2".into(),
            },
            Wish {
                student_id: "a".into(),
                day_id: "tue".into(),
                priority: 2,
                offer_id: "a2".into(),
            },
        ];
        let before = input.clone();
        let days = HashSet::from(["tue".into()]);
        let out = normalize_wishes(&Context::background(), &input, &days).unwrap();
        assert_eq!(input, before);
        let want = HashMap::from([("b5", 2), ("th3", 3), ("a4", 2), ("b2", 1), ("a2", 1)]);
        for w in &out {
            assert_eq!(w.priority, want[w.offer_id.as_str()])
        }
        assert_eq!(
            normalize_wishes(&Context::background(), &out, &days).unwrap(),
            out
        );
        let c = Context::background();
        c.cancel();
        assert!(normalize_wishes(&c, &[], &days).is_err());
        assert!(clean_wishes(&c, &sample(), &[]).is_err());
    }
    #[test]
    fn detailed_wish_reasons() {
        type Change = Box<dyn Fn(&mut Dataset, &mut Wish)>;
        let cases: Vec<(&str, Change)> = vec![
            (
                "unbekannter Schüler",
                Box::new(|_, w| w.student_id = "missing".into()),
            ),
            (
                "unbekannter Veranstaltungstag",
                Box::new(|_, w| w.day_id = "missing".into()),
            ),
            (
                "unbekanntes Kursangebot",
                Box::new(|_, w| w.offer_id = "missing".into()),
            ),
            (
                "Tag \"thu\"",
                Box::new(|_, w| w.offer_id = "other-day".into()),
            ),
            ("erlaubt: 1 bis 3", Box::new(|_, w| w.priority = 4)),
            (
                "keine Schülerteilnahme an Periode \"p\"",
                Box::new(|d, _| {
                    d.participations.remove(0);
                }),
            ),
            (
                "Klassenstufe 3 nicht zugelassen; erlaubt: [4,5]",
                Box::new(|d, _| d.student_years[0].grade = 3),
            ),
            (
                "Geschlecht nicht zugelassen; erlaubt: [\"female\"]",
                Box::new(|d, _| d.students[0].gender = "male".into()),
            ),
            (
                "Schülerattribut \"member\" fehlt",
                Box::new(|d, _| {
                    d.student_years[0].attributes.clear();
                    d.students[0].attributes.clear();
                }),
            ),
            (
                "Teilnahmebedingung nicht; erwartet: false",
                Box::new(|d, _| {
                    let attributes = &mut d.student_years[0].attributes;
                    attributes.insert("member".into(), json!(true));
                }),
            ),
        ];
        for (message, change) in cases {
            let mut d = sample();
            let mut wish = w(1, "restricted");
            change(&mut d, &mut wish);
            let (out, rejected) = clean(&d, std::slice::from_ref(&wish));
            assert!(out.is_empty());
            assert_eq!(rejected.len(), 1);
            assert_eq!(rejected[0].wish, wish);
            let text = rejected[0].to_string();
            assert!(text.contains(message), "{message}: {text}");
        }
    }
    #[test]
    fn configured_maxima_and_numeric_order() {
        for max in [1, 2, 4, 12] {
            let mut d = sample();
            d.periods[0].max_wishes = max;
            let (out, rejected) = clean(&d, &[w(max, "open"), w(max + 1, "restricted")]);
            assert_eq!(out, vec![w(max, "open")]);
            assert_eq!(rejected.len(), 1);
        }
        let mut d = sample();
        d.periods[0].max_wishes = 12;
        let (out, rejected) = clean(&d, &[w(10, "open"), w(2, "restricted")]);
        assert!(rejected.is_empty());
        assert_eq!(out, [w(2, "restricted"), w(10, "open")]);
    }
}
