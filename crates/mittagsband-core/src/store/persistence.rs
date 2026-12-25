use super::Snapshot;
use crate::{
    context::Context,
    domain::{
        Allocation, AllocationHistory, AllocationRun, AllocationValue, Course, CourseAlias, Day,
        JsonValue as Value, Offer, PeriodResult, Score, parse_json_value, validate_json_depth,
    },
    model::{
        Condition, DATABASE_VERSION, Dataset, Participation, Period, Restriction, SchoolYear,
        Student, StudentStatus, StudentYear, Wish,
    },
};
use anyhow::{Context as _, Result};
use rusqlite::{Connection, Params, Row};
use std::collections::HashMap;

/// Children first, so that clearing never relies on cascades.
const CLEAR_ORDER: [&str; 23] = [
    "allocation_run_history",
    "allocation_run_stage_statuses",
    "allocation_run_proven_stages",
    "allocation_run_scores",
    "allocation_runs",
    "period_results",
    "allocations",
    "wishes",
    "restriction_grades",
    "restriction_genders",
    "restrictions",
    "offers",
    "days",
    "participations",
    "period_scores",
    "periods",
    "course_aliases",
    "courses",
    "student_year_attributes",
    "student_years",
    "student_attributes",
    "students",
    "school_years",
];

fn rows<T>(
    ctx: &Context,
    db: &Connection,
    sql: &str,
    mut read: impl FnMut(&Row) -> Result<T>,
) -> Result<Vec<T>> {
    let mut statement = db.prepare(sql)?;
    let mut rows = statement.query([])?;
    let mut result = vec![];
    while let Some(row) = rows.next()? {
        ctx.check()?;
        result.push(read(row)?);
    }
    Ok(result)
}

fn score(row: &Row, column: usize) -> Result<Score> {
    Score::new(row.get_ref(column)?.as_str()?)
}

fn json(row: &Row, column: usize) -> Result<Value> {
    parse_json_value(row.get_ref(column)?.as_str()?)
}

pub(super) fn load(ctx: &Context, db: &Connection) -> Result<Snapshot> {
    ctx.check()?;
    let version: i64 = db.query_row("SELECT MAX(version) FROM schema_migrations", [], |r| {
        r.get(0)
    })?;
    anyhow::ensure!(
        version == DATABASE_VERSION,
        "Datenbankversion wurde geändert"
    );
    // Entries without their parent would be skipped below and lost with the next save.
    anyhow::ensure!(
        !db.prepare("PRAGMA foreign_key_check")?.exists([])?,
        "Fehlende übergeordnete Zeile"
    );
    let input = Dataset {
        school_years: rows(
            ctx,
            db,
            "SELECT start_year FROM school_years ORDER BY start_year",
            |r| {
                Ok(SchoolYear {
                    start_year: r.get(0)?,
                })
            },
        )?,
        students: load_students(ctx, db)?,
        student_years: load_student_years(ctx, db)?,
        periods: load_periods(ctx, db)?,
        participations: rows(
            ctx,
            db,
            "SELECT period_id,student_id FROM participations ORDER BY period_id,student_id",
            |r| {
                Ok(Participation {
                    period_id: r.get(0)?,
                    student_id: r.get(1)?,
                })
            },
        )?,
        courses: rows(
            ctx,
            db,
            "SELECT id,name,leader FROM courses ORDER BY id",
            |r| {
                Ok(Course {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    leader: r.get(2)?,
                })
            },
        )?,
        course_aliases: rows(
            ctx,
            db,
            "SELECT alias_id,course_id FROM course_aliases ORDER BY alias_id",
            |r| {
                Ok(CourseAlias {
                    id: r.get(0)?,
                    course_id: r.get(1)?,
                })
            },
        )?,
        days: rows(
            ctx,
            db,
            "SELECT id,period_id,weekday FROM days ORDER BY period_id,weekday,id",
            |r| {
                Ok(Day {
                    id: r.get(0)?,
                    period_id: r.get(1)?,
                    weekday: r.get(2)?,
                })
            },
        )?,
        offers: rows(
            ctx,
            db,
            "SELECT id,day_id,course_id,variant FROM offers ORDER BY id",
            |r| {
                Ok(Offer {
                    id: r.get(0)?,
                    day_id: r.get(1)?,
                    course_id: r.get(2)?,
                    variant: r.get(3)?,
                })
            },
        )?,
        restrictions: load_restrictions(ctx, db)?,
        wishes: rows(
            ctx,
            db,
            "SELECT student_id,day_id,priority,offer_id FROM wishes ORDER BY student_id,day_id,priority",
            |r| {
                Ok(Wish {
                    student_id: r.get(0)?,
                    day_id: r.get(1)?,
                    priority: r.get(2)?,
                    offer_id: r.get(3)?,
                })
            },
        )?,
        ..Dataset::default()
    };
    let allocations = rows(
        ctx,
        db,
        "SELECT student_id,day_id,offer_id,priority,score FROM allocations ORDER BY student_id,day_id",
        |r| {
            Ok(Allocation {
                student_id: r.get(0)?,
                day_id: r.get(1)?,
                offer_id: r.get(2)?,
                priority: r.get(3)?,
                score: score(r, 4)?,
            })
        },
    )?;
    let period_results = rows(
        ctx,
        db,
        "SELECT student_id,period_id,score FROM period_results ORDER BY period_id,student_id",
        |r| {
            Ok(PeriodResult {
                student_id: r.get(0)?,
                period_id: r.get(1)?,
                score: score(r, 2)?,
            })
        },
    )?;
    let allocation_runs = load_runs(ctx, db)?;
    ctx.check()?;
    Ok(Snapshot {
        input,
        allocations,
        period_results,
        allocation_runs,
    })
}

fn load_students(ctx: &Context, db: &Connection) -> Result<Vec<Student>> {
    let mut students = rows(
        ctx,
        db,
        "SELECT id,first_name,last_name,gender FROM students ORDER BY id",
        |r| {
            Ok(Student {
                id: r.get(0)?,
                first_name: r.get(1)?,
                last_name: r.get(2)?,
                gender: r.get(3)?,
                attributes: Default::default(),
            })
        },
    )?;
    let positions: HashMap<_, _> = students
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id.clone(), i))
        .collect();
    rows(
        ctx,
        db,
        "SELECT student_id,name,value_json FROM student_attributes",
        |r| {
            let position = *positions
                .get(r.get_ref(0)?.as_str()?)
                .context("Fehlende übergeordnete Zeile")?;
            students[position].attributes.insert(r.get(1)?, json(r, 2)?);
            Ok(())
        },
    )?;
    Ok(students)
}

fn load_student_years(ctx: &Context, db: &Connection) -> Result<Vec<StudentYear>> {
    let mut years = rows(
        ctx,
        db,
        "SELECT start_year,student_id,grade,home_group,status FROM student_years ORDER BY start_year,student_id",
        |r| {
            Ok(StudentYear {
                start_year: r.get(0)?,
                student_id: r.get(1)?,
                grade: r.get(2)?,
                home_group: r.get(3)?,
                status: StudentStatus::from_database_code(r.get(4)?)?,
                attributes: Default::default(),
            })
        },
    )?;
    let positions: HashMap<_, _> = years
        .iter()
        .enumerate()
        .map(|(i, y)| ((y.start_year, y.student_id.clone()), i))
        .collect();
    rows(
        ctx,
        db,
        "SELECT start_year,student_id,name,value_json FROM student_year_attributes",
        |r| {
            let position = *positions
                .get(&(r.get(0)?, r.get(1)?))
                .context("Fehlende übergeordnete Zeile")?;
            years[position].attributes.insert(r.get(2)?, json(r, 3)?);
            Ok(())
        },
    )?;
    Ok(years)
}

fn load_periods(ctx: &Context, db: &Connection) -> Result<Vec<Period>> {
    let mut periods = rows(
        ctx,
        db,
        "SELECT id,start_year,name,start_date,end_date,max_wishes FROM periods ORDER BY start_date,id",
        |r| {
            Ok(Period {
                id: r.get(0)?,
                start_year: r.get(1)?,
                name: r.get(2)?,
                start: r.get(3)?,
                end: r.get(4)?,
                max_wishes: r.get(5)?,
                scores: vec![],
            })
        },
    )?;
    rows(
        ctx,
        db,
        "SELECT period_id,score FROM period_scores ORDER BY period_id,position",
        |r| {
            let id = r.get_ref(0)?.as_str()?;
            let period = periods
                .iter_mut()
                .find(|p| p.id == id)
                .context("Fehlende übergeordnete Zeile")?;
            period.scores.push(score(r, 1)?);
            Ok(())
        },
    )?;
    Ok(periods)
}

fn load_restrictions(ctx: &Context, db: &Connection) -> Result<Vec<Restriction>> {
    let mut grades =
        db.prepare("SELECT grade FROM restriction_grades WHERE offer_id=? ORDER BY position")?;
    let mut genders =
        db.prepare("SELECT gender FROM restriction_genders WHERE offer_id=? ORDER BY position")?;
    rows(
        ctx,
        db,
        "SELECT offer_id,type,attribute,max_participants,value_json FROM restrictions ORDER BY offer_id,type,attribute",
        |r| {
            let offer_id: String = r.get(0)?;
            let condition = match r.get_ref(1)?.as_str()? {
                "max_participants" => Condition::MaxParticipants { value: r.get(3)? },
                "attribute" => Condition::Attribute {
                    attribute: r.get(2)?,
                    value: json(r, 4)?,
                },
                "grades" => Condition::Grades {
                    value: grades
                        .query_map([&offer_id], |r| r.get(0))?
                        .collect::<rusqlite::Result<_>>()?,
                },
                "genders" => Condition::Genders {
                    value: genders
                        .query_map([&offer_id], |r| r.get(0))?
                        .collect::<rusqlite::Result<_>>()?,
                },
                _ => anyhow::bail!("Unbekannter gespeicherter Bedingungstyp"),
            };
            Ok(Restriction {
                offer_id,
                condition,
            })
        },
    )
}

/// Read the entries of a list belonging to one run, in their order.
fn run_list<T>(
    db: &Connection,
    table: &str,
    column: &str,
    period: &str,
    read: impl Fn(&Row) -> Result<T>,
) -> Result<Vec<T>> {
    let mut statement = db.prepare(&format!(
        "SELECT {column} FROM allocation_run_{table} WHERE period_id=? ORDER BY position"
    ))?;
    let mut rows = statement.query([period])?;
    let mut result = vec![];
    while let Some(row) = rows.next()? {
        result.push(read(row)?);
    }
    Ok(result)
}

fn load_runs(ctx: &Context, db: &Connection) -> Result<Vec<AllocationRun>> {
    rows(
        ctx,
        db,
        "SELECT period_id,objective_policy,result_state,max_wishes,status,timed_out,students_without_fulfilled_wish,total_score,weighted_fairness FROM allocation_runs ORDER BY period_id",
        |r| {
            let period_id: String = r.get(0)?;
            let scores = run_list(db, "scores", "score", &period_id, |r| score(r, 0))?;
            let proven_stages =
                run_list(db, "proven_stages", "stage", &period_id, |r| Ok(r.get(0)?))?;
            let stage_statuses =
                run_list(
                    db,
                    "stage_statuses",
                    "status",
                    &period_id,
                    |r| Ok(r.get(0)?),
                )?;
            let columns = "student_id,mean,weight";
            let history = run_list(db, "history", columns, &period_id, |r| {
                let mean: Option<String> = r.get(1)?;
                Ok(AllocationHistory {
                    student_id: r.get(0)?,
                    mean: mean.map(|m| Score::new(&m)).transpose()?,
                    weight: r.get(2)?,
                })
            })?;
            Ok(AllocationRun {
                period_id,
                objective_policy: r.get(1)?,
                result_state: r.get(2)?,
                max_wishes: r.get(3)?,
                status: r.get(4)?,
                timed_out: r.get(5)?,
                value: AllocationValue {
                    students_without_fulfilled_wish: r.get(6)?,
                    total_score: score(r, 7)?,
                    weighted_fairness: r.get(8)?,
                },
                scores,
                proven_stages,
                stage_statuses,
                history,
            })
        },
    )
}

/// Insert all records with one compiled statement.
fn write<T, P: Params>(
    ctx: &Context,
    db: &Connection,
    table: &str,
    columns: &str,
    records: impl IntoIterator<Item = T>,
    values: impl Fn(T) -> Result<P>,
) -> Result<()> {
    let placeholders = vec!["?"; columns.split(',').count()].join(",");
    let mut statement = db.prepare(&format!(
        "INSERT INTO {table}({columns}) VALUES({placeholders})"
    ))?;
    for record in records {
        ctx.check()?;
        statement
            .execute(values(record)?)
            .with_context(|| format!("write {table}"))?;
    }
    Ok(())
}

pub(super) fn save(ctx: &Context, db: &Connection, snapshot: &Snapshot) -> Result<()> {
    let input = &snapshot.input;
    // Nothing may be stored that a complete backup could not represent later.
    validate_json_depth(serde_json::to_string(input)?.as_bytes())?;
    for table in CLEAR_ORDER {
        ctx.check()?;
        db.execute(&format!("DELETE FROM {table}"), [])?;
    }
    write(
        ctx,
        db,
        "school_years",
        "start_year",
        &input.school_years,
        |y| Ok((y.start_year,)),
    )?;
    save_students(ctx, db, input)?;
    save_planning(ctx, db, input)?;
    let periods = day_periods(input);
    let period = |day: &str| {
        periods
            .get(day)
            .copied()
            .context("Unbekannter Veranstaltungstag")
    };
    write(
        ctx,
        db,
        "wishes",
        "student_id,day_id,priority,offer_id,period_id",
        &input.wishes,
        |w| {
            Ok((
                &w.student_id,
                &w.day_id,
                w.priority,
                &w.offer_id,
                period(&w.day_id)?,
            ))
        },
    )?;
    write(
        ctx,
        db,
        "allocations",
        "student_id,day_id,offer_id,priority,score,period_id",
        &snapshot.allocations,
        |a| {
            Ok((
                &a.student_id,
                &a.day_id,
                &a.offer_id,
                a.priority,
                &a.score.0,
                period(&a.day_id)?,
            ))
        },
    )?;
    write(
        ctx,
        db,
        "period_results",
        "student_id,period_id,score",
        &snapshot.period_results,
        |r| Ok((&r.student_id, &r.period_id, &r.score.0)),
    )?;
    save_runs(ctx, db, &snapshot.allocation_runs)?;
    ctx.check()
}

fn day_periods(input: &Dataset) -> HashMap<&str, &str> {
    input
        .days
        .iter()
        .map(|d| (d.id.as_str(), d.period_id.as_str()))
        .collect()
}

fn save_students(ctx: &Context, db: &Connection, input: &Dataset) -> Result<()> {
    write(
        ctx,
        db,
        "students",
        "id,first_name,last_name,gender",
        &input.students,
        |s| Ok((&s.id, &s.first_name, &s.last_name, &s.gender)),
    )?;
    write(
        ctx,
        db,
        "student_attributes",
        "student_id,name,value_json",
        input
            .students
            .iter()
            .flat_map(|s| s.attributes.iter().map(move |a| (s, a))),
        |(s, (name, value))| Ok((&s.id, name, value.to_json_string()?)),
    )?;
    write(
        ctx,
        db,
        "student_years",
        "start_year,student_id,grade,home_group,status",
        &input.student_years,
        |y| {
            Ok((
                y.start_year,
                &y.student_id,
                y.grade,
                &y.home_group,
                y.status.database_code(),
            ))
        },
    )?;
    write(
        ctx,
        db,
        "student_year_attributes",
        "start_year,student_id,name,value_json",
        input
            .student_years
            .iter()
            .flat_map(|y| y.attributes.iter().map(move |a| (y, a))),
        |(y, (name, value))| Ok((y.start_year, &y.student_id, name, value.to_json_string()?)),
    )
}

fn save_planning(ctx: &Context, db: &Connection, input: &Dataset) -> Result<()> {
    write(
        ctx,
        db,
        "periods",
        "id,start_year,name,start_date,end_date,max_wishes",
        &input.periods,
        |p| Ok((&p.id, p.start_year, &p.name, &p.start, &p.end, p.max_wishes)),
    )?;
    write(
        ctx,
        db,
        "period_scores",
        "period_id,position,score",
        input
            .periods
            .iter()
            .flat_map(|p| (0i64..).zip(&p.scores).map(move |s| (p, s))),
        |(p, (position, score))| Ok((&p.id, position, &score.0)),
    )?;
    let years: HashMap<_, _> = input
        .periods
        .iter()
        .map(|p| (p.id.as_str(), p.start_year))
        .collect();
    write(
        ctx,
        db,
        "participations",
        "period_id,student_id,start_year",
        &input.participations,
        |p| {
            let year = years
                .get(p.period_id.as_str())
                .context("Teilnahme ohne Periode")?;
            Ok((&p.period_id, &p.student_id, year))
        },
    )?;
    write(ctx, db, "courses", "id,name,leader", &input.courses, |c| {
        Ok((&c.id, &c.name, &c.leader))
    })?;
    write(
        ctx,
        db,
        "course_aliases",
        "alias_id,course_id",
        &input.course_aliases,
        |a| Ok((&a.id, &a.course_id)),
    )?;
    write(ctx, db, "days", "id,period_id,weekday", &input.days, |d| {
        Ok((&d.id, &d.period_id, d.weekday))
    })?;
    write(
        ctx,
        db,
        "offers",
        "id,day_id,course_id,variant",
        &input.offers,
        |o| Ok((&o.id, &o.day_id, &o.course_id, &o.variant)),
    )?;
    save_restrictions(ctx, db, input)
}

fn save_restrictions(ctx: &Context, db: &Connection, input: &Dataset) -> Result<()> {
    write(
        ctx,
        db,
        "restrictions",
        "offer_id,type,attribute,max_participants,value_json",
        &input.restrictions,
        |r| {
            let (kind, attribute, capacity, value) = match &r.condition {
                Condition::MaxParticipants { value } => ("max_participants", "", Some(value), None),
                Condition::Grades { .. } => ("grades", "", None, None),
                Condition::Genders { .. } => ("genders", "", None, None),
                Condition::Attribute { attribute, value } => (
                    "attribute",
                    attribute.as_str(),
                    None,
                    Some(value.to_json_string()?),
                ),
            };
            Ok((&r.offer_id, kind, attribute, capacity, value))
        },
    )?;
    let grades = input
        .restrictions
        .iter()
        .filter_map(|r| match &r.condition {
            Condition::Grades { value } => Some((&r.offer_id, value)),
            _ => None,
        });
    write(
        ctx,
        db,
        "restriction_grades",
        "offer_id,position,grade",
        positions(grades),
        Ok,
    )?;
    let genders = input
        .restrictions
        .iter()
        .filter_map(|r| match &r.condition {
            Condition::Genders { value } => Some((&r.offer_id, value)),
            _ => None,
        });
    write(
        ctx,
        db,
        "restriction_genders",
        "offer_id,position,gender",
        positions(genders),
        Ok,
    )
}

/// The entries of several lists with their owner and position.
fn positions<'a, T>(
    lists: impl Iterator<Item = (&'a String, &'a Vec<T>)>,
) -> impl Iterator<Item = (&'a String, i64, &'a T)>
where
    T: 'a,
{
    lists.flat_map(|(owner, list)| (0..).zip(list).map(move |(i, value)| (owner, i, value)))
}

fn save_runs(ctx: &Context, db: &Connection, runs: &[AllocationRun]) -> Result<()> {
    write(
        ctx,
        db,
        "allocation_runs",
        "period_id,objective_policy,result_state,max_wishes,status,timed_out,students_without_fulfilled_wish,total_score,weighted_fairness",
        runs,
        |r| {
            Ok((
                &r.period_id,
                &r.objective_policy,
                &r.result_state,
                r.max_wishes,
                &r.status,
                r.timed_out,
                r.value.students_without_fulfilled_wish,
                &r.value.total_score.0,
                &r.value.weighted_fairness,
            ))
        },
    )?;
    write(
        ctx,
        db,
        "allocation_run_scores",
        "period_id,position,score",
        positions(runs.iter().map(|r| (&r.period_id, &r.scores))),
        |(period, position, score)| Ok((period, position, &score.0)),
    )?;
    write(
        ctx,
        db,
        "allocation_run_proven_stages",
        "period_id,position,stage",
        positions(runs.iter().map(|r| (&r.period_id, &r.proven_stages))),
        Ok,
    )?;
    write(
        ctx,
        db,
        "allocation_run_stage_statuses",
        "period_id,position,status",
        positions(runs.iter().map(|r| (&r.period_id, &r.stage_statuses))),
        Ok,
    )?;
    write(
        ctx,
        db,
        "allocation_run_history",
        "period_id,position,student_id,mean,weight",
        positions(runs.iter().map(|r| (&r.period_id, &r.history))),
        |(period, position, h)| {
            let mean = h.mean.as_ref().map(|m| &m.0);
            Ok((period, position, &h.student_id, mean, &h.weight))
        },
    )
}
