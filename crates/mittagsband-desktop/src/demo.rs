//! Synthetische Daten und eine Testberechnung, damit der Versuch ohne HiGHS läuft.
use anyhow::{Result, ensure};
use mittagsband_core::{
    application::Service,
    context::Context,
    domain::{Course, Day, JsonValue, Offer, Score},
    model::{
        Condition, Dataset, Participation, Period, Restriction, SchoolYear, Student, StudentStatus,
        StudentYear, Wish,
    },
    optimization::{Backend, Request, Solution, cost, objective_terms},
    store::Snapshot,
};
use std::{
    collections::{BTreeMap, HashMap},
    time::{Duration, Instant},
};

const TEAM: &str = "Basketball-Team";
const FEMALE: [&str; 12] = [
    "Anna", "Clara", "Emma", "Frieda", "Hanna", "Ida", "Johanna", "Lea", "Marie", "Nele", "Aylin",
    "Elif",
];
const MALE: [&str; 12] = [
    "Ben", "Elias", "Emil", "Felix", "Finn", "Jonas", "Karl", "Leon", "Lukas", "Max", "Noah", "Can",
];
const LAST: [&str; 24] = [
    "Albrecht", "Bauer", "Celik", "Dietrich", "Engel", "Fischer", "Graf", "Hoffmann", "Ivanov",
    "Jansen", "Keller", "Lehmann", "Maurer", "Neumann", "Otto", "Peters", "Richter", "Schulz",
    "Tran", "Ulrich", "Vogel", "Wagner", "Yilmaz", "Ziegler",
];
/// Zwei Stammgruppen für je drei Klassenstufen; Klasse 10 gehört zu den ältesten.
const GROUPS: [[&str; 2]; 3] = [
    ["Koalas", "Waschbären"],
    ["Eulen", "Füchse"],
    ["Adler", "Luchse"],
];
/// Name, Leitung, Plätze je Tag (Mo, Mi, Fr; 0 = kein Angebot), Klassen, Merkmal nötig.
type CourseRow = (
    &'static str,
    &'static str,
    [i64; 3],
    Option<(i64, i64)>,
    bool,
);
const COURSES: [CourseRow; 9] = [
    (
        "Basketball",
        "Herr Brandt",
        [14, 0, 14],
        Some((5, 10)),
        false,
    ),
    ("Chor", "Frau Winter", [30, 30, 0], None, false),
    ("Fußball", "Herr Aydin", [16, 16, 16], None, false),
    ("Garten", "Frau Busch", [0, 15, 15], None, false),
    ("Lesezeit", "Frau Kern", [20, 20, 20], Some((1, 4)), false),
    ("Robotik", "Herr Sander", [10, 10, 0], Some((5, 10)), false),
    ("Team-Training", "Herr Brandt", [0, 0, 12], None, true),
    ("Theater", "Frau Linde", [15, 15, 15], None, false),
    ("Töpfern", "Frau Roth", [0, 12, 12], Some((1, 6)), false),
];
const WEEKDAYS: [i64; 3] = [1, 3, 5];

struct Random(u64);
impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0 * 48271 % 2_147_483_647;
        (self.0 % n as u64) as usize
    }
}

/// Zwei Schuljahre, drei Perioden; die beiden älteren sind bereits verteilt.
pub fn fill(ctx: &Context, service: &Service, students: usize) -> Result<Snapshot> {
    ensure!(
        (1..=1000).contains(&students),
        "Bitte 1 bis 1000 Schüler angeben."
    );
    let empty = service.snapshot(ctx)?;
    let review = service.prepare_change(ctx, &empty, dataset(students)?)?;
    let mut snapshot = service.commit(ctx, &review)?;
    let solver = TestSolver {
        pause: Duration::ZERO,
    };
    for period in ["p1", "p2"] {
        snapshot = service.allocate_with_backend(ctx, &snapshot, period, 60, &solver)?;
    }
    Ok(snapshot)
}

fn dataset(students: usize) -> Result<Dataset> {
    let mut random = Random(11);
    let mut data = Dataset {
        school_years: [2025, 2026]
            .map(|start_year| SchoolYear { start_year })
            .into(),
        ..Default::default()
    };
    for i in 0..students {
        let female = random.below(2) == 0;
        let first = if female { FEMALE } else { MALE }[random.below(12)];
        // Ab dem zweiten Durchlauf Doppelnamen, damit große Listen eindeutige Namen haben.
        let last = match i / 24 {
            0..=1 => LAST[i % 24].to_owned(),
            n => format!("{}-{}", LAST[i % 24], LAST[(i + n) % 24]),
        };
        let id = format!("s{i:04}");
        let grade = 1 + (i % 10) as i64;
        let team = grade > 4 && random.below(4) == 0;
        for start_year in [2025, 2026] {
            let grade = grade - i64::from(start_year == 2025);
            if grade == 0 {
                continue;
            }
            let mut attributes = BTreeMap::new();
            if team {
                attributes.insert(TEAM.into(), JsonValue::Bool(true));
            }
            data.student_years.push(StudentYear {
                start_year,
                student_id: id.clone(),
                grade,
                home_group: GROUPS[(grade as usize - 1).min(8) / 3][i / 10 % 2].into(),
                status: StudentStatus::Active,
                attributes,
            });
        }
        data.students.push(Student {
            id,
            first_name: first.into(),
            last_name: last,
            gender: if female { "female" } else { "male" }.into(),
            attributes: BTreeMap::new(),
        });
    }
    for (i, (name, leader, ..)) in COURSES.iter().enumerate() {
        data.courses.push(Course {
            id: format!("c{i}"),
            name: (*name).into(),
            leader: (*leader).into(),
        });
    }
    let scale = students.div_ceil(60) as i64;
    let periods = [
        ("p1", "Frühjahr", "2026-02-02", "2026-07-10", 2025, 100),
        ("p2", "Herbst", "2026-09-01", "2027-01-29", 2026, 100),
        ("p3", "Frühjahr", "2027-02-01", "2027-07-09", 2026, 80),
    ];
    for (id, name, start, end, start_year, share) in periods {
        data.periods.push(Period {
            id: id.into(),
            start_year,
            name: name.into(),
            start: start.into(),
            end: end.into(),
            max_wishes: 2,
            scores: vec![Score::new("1")?, Score::new("1/2")?],
        });
        for (slot, weekday) in WEEKDAYS.into_iter().enumerate() {
            let day_id = format!("{id}-d{weekday}");
            data.days.push(Day {
                id: day_id.clone(),
                period_id: id.into(),
                weekday,
            });
            for (i, (_, _, seats, grades, team)) in COURSES.iter().enumerate() {
                if seats[slot] == 0 {
                    continue;
                }
                let offer_id = format!("{day_id}-c{i}");
                data.offers.push(Offer {
                    id: offer_id.clone(),
                    day_id: day_id.clone(),
                    course_id: format!("c{i}"),
                    variant: String::new(),
                });
                let mut conditions = vec![Condition::MaxParticipants {
                    value: seats[slot] * scale,
                }];
                if let Some((from, to)) = grades {
                    conditions.push(Condition::Grades {
                        value: (*from..=*to).collect(),
                    });
                }
                if *team {
                    conditions.push(Condition::Attribute {
                        attribute: TEAM.into(),
                        value: JsonValue::Bool(true),
                    });
                }
                data.restrictions
                    .extend(conditions.into_iter().map(|condition| Restriction {
                        offer_id: offer_id.clone(),
                        condition,
                    }));
            }
        }
        let active: Vec<_> = data
            .student_years
            .iter()
            .filter(|y| y.start_year == start_year)
            .map(|y| {
                (
                    y.student_id.clone(),
                    y.grade,
                    y.attributes.contains_key(TEAM),
                )
            })
            .collect();
        for (student_id, grade, in_team) in active {
            data.participations.push(Participation {
                period_id: id.into(),
                student_id: student_id.clone(),
            });
            if random.below(100) >= share {
                continue;
            }
            for (slot, weekday) in WEEKDAYS.into_iter().enumerate() {
                let mut open: Vec<_> = (0..COURSES.len())
                    .filter(|&i| {
                        let (_, _, seats, grades, team) = COURSES[i];
                        seats[slot] > 0
                            && grades.is_none_or(|(a, b)| (a..=b).contains(&grade))
                            && (!team || in_team)
                    })
                    .collect();
                for priority in 1..=1 + i64::from(random.below(5) > 0) {
                    let i = open.remove(random.below(open.len()));
                    data.wishes.push(Wish {
                        student_id: student_id.clone(),
                        day_id: format!("{id}-d{weekday}"),
                        priority,
                        offer_id: format!("{id}-d{weekday}-c{i}"),
                    });
                }
            }
        }
    }
    Ok(data)
}

/// Kein Ersatz für HiGHS: liefert eine zulässige, gute Verteilung ohne Optimalitätsnachweis
/// und meldet deshalb immer „Time limit reached“.
pub struct TestSolver {
    pub pause: Duration,
}

impl Backend for TestSolver {
    fn solve(&self, ctx: &Context, request: &Request) -> Result<Solution> {
        let end = Instant::now() + self.pause;
        while Instant::now() < end {
            ctx.check()?;
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(Solution {
            status: "Time limit reached".into(),
            feasible: true,
            values: Network::new(request).best(ctx)?,
        })
    }
}

/// Zuordnungsproblem hinter dem Modell: Gruppen (Schüler je Tag) belegen Kursplätze.
struct Network<'a> {
    request: &'a Request,
    groups: Vec<Vec<usize>>,
    /// Variable → Kurs und Kurs → Plätze.
    seat: HashMap<usize, usize>,
    capacity: Vec<usize>,
    /// Wunschvariable → Variable „mindestens ein Wunsch erfüllt“.
    covers: HashMap<usize, usize>,
}

impl<'a> Network<'a> {
    fn new(request: &'a Request) -> Self {
        let rows = &request.model.rows;
        let groups: Vec<Vec<usize>> = rows
            .iter()
            .filter(|r| r.operator == "=")
            .map(|r| r.terms.iter().map(|t| t.variable).collect())
            .collect();
        let assignment: std::collections::HashSet<_> = groups.iter().flatten().copied().collect();
        let (mut seat, mut capacity, mut covers) = (HashMap::new(), vec![], HashMap::new());
        for row in rows.iter().filter(|r| r.operator == "<=") {
            if row.terms.iter().all(|t| assignment.contains(&t.variable)) {
                seat.extend(row.terms.iter().map(|t| (t.variable, capacity.len())));
                capacity.push(row.bound.max(0) as usize);
            } else if let [x, y] = &row.terms[..]
                && (x.coefficient, y.coefficient) == (1, -1)
            {
                covers.insert(x.variable, y.variable);
            }
        }
        for variable in groups.iter().flatten() {
            seat.entry(*variable).or_insert_with(|| {
                capacity.push(usize::MAX);
                capacity.len() - 1
            });
        }
        Self {
            request,
            groups,
            seat,
            capacity,
            covers,
        }
    }

    /// Mehrere Runden; Schüler ohne erfüllten Wunsch erhalten in der nächsten Vorrang.
    fn best(&self, ctx: &Context) -> Result<Vec<bool>> {
        let goals = &self.request.model.goals;
        let rate =
            |values: &[bool]| [0, 1, 2].map(|goal| cost(&objective_terms(&goals[goal]), values));
        let mut costs = goals[2].clone();
        let mut best = self.request.start.clone();
        for _ in 0..6 {
            let values = self.assign(ctx, &costs)?;
            if rate(&values) < rate(&best) {
                best.clone_from(&values);
            }
            let mut open = false;
            for (wish, covered) in &self.covers {
                if !values[*covered] {
                    costs[*wish] -= 4;
                    open = true;
                }
            }
            if !open {
                break;
            }
        }
        Ok(best)
    }

    /// Kürzeste Verbesserungswege: jede Gruppe einfügen und andere bei Bedarf umsetzen.
    fn assign(&self, ctx: &Context, costs: &[i64]) -> Result<Vec<bool>> {
        let mut members: Vec<Vec<usize>> = vec![vec![]; self.capacity.len()];
        let mut chosen: Vec<Option<usize>> = vec![None; self.groups.len()];
        for group in 0..self.groups.len() {
            ctx.check()?;
            // Kurs → (Kosten, umgesetzte Gruppe, neue Variable)
            let mut reach: HashMap<usize, (i64, usize, usize)> = self.groups[group]
                .iter()
                .map(|v| (self.seat[v], (costs[*v], group, *v)))
                .collect();
            loop {
                let mut better = vec![];
                for (from, (distance, ..)) in &reach {
                    for &other in &members[*from] {
                        let current = costs[chosen[other].expect("Gruppe ist zugeteilt")];
                        for v in &self.groups[other] {
                            let total = distance + costs[*v] - current;
                            if reach
                                .get(&self.seat[v])
                                .is_none_or(|(old, ..)| total < *old)
                            {
                                better.push((self.seat[v], (total, other, *v)));
                            }
                        }
                    }
                }
                if better.is_empty() {
                    break;
                }
                for (seat, entry) in better {
                    let old = reach.entry(seat).or_insert(entry);
                    if entry.0 < old.0 {
                        *old = entry;
                    }
                }
            }
            let mut target = *reach
                .iter()
                .filter(|(seat, _)| members[**seat].len() < self.capacity[**seat])
                .min_by_key(|(seat, (distance, ..))| (*distance, **seat))
                .ok_or_else(|| anyhow::anyhow!("Testberechnung findet keinen freien Platz"))?
                .0;
            loop {
                let (_, moved, variable) = reach[&target];
                let previous = chosen[moved].replace(variable).map(|v| self.seat[&v]);
                members[target].push(moved);
                let Some(source) = previous else { break };
                members[source].retain(|g| *g != moved);
                target = source;
            }
        }
        let mut values = vec![false; self.request.model.variables];
        for variable in chosen.into_iter().flatten() {
            values[variable] = true;
            if let Some(covered) = self.covers.get(&variable) {
                values[*covered] = true;
            }
        }
        Ok(values)
    }
}
