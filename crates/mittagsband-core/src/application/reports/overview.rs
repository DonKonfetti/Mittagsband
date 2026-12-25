//! Entry point: what there is and what is still missing. Names no students.
use super::{PeriodIndex, Reader};
use crate::{
    application::Service,
    config::Config,
    context::Context,
    domain::Score,
    model::{Period, StudentStatus},
};
use anyhow::Result;
use serde::Serialize;
use std::collections::HashSet;

#[derive(Clone, Debug, Serialize)]
pub struct Overview {
    /// `ready` or `not_initialized`.
    pub status: &'static str,
    pub data_directory: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    /// Missing if `config.json` cannot be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<Config>,
    pub students: usize,
    pub courses: usize,
    pub school_years: Vec<SchoolYearOverview>,
    pub open_steps: Vec<OpenStep>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SchoolYearOverview {
    pub start_year: i16,
    pub name: String,
    pub students: StatusCounts,
    pub periods: Vec<PeriodOverview>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct StatusCounts {
    pub active: usize,
    pub inactive: usize,
    pub departed: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct PeriodOverview {
    pub period_id: String,
    pub name: String,
    pub start: String,
    pub end: String,
    pub weekdays: Vec<i64>,
    pub max_wishes: i64,
    pub scores: Vec<Score>,
    pub participants: usize,
    pub participants_without_wishes: usize,
    pub courses: usize,
    pub offers: usize,
    pub result: ResultOverview,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ResultOverview {
    /// `none`, `valid` or `stale`.
    pub state: String,
    /// Of a valid result: `optimal` or `feasible`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

/// Something that is missing before the plan is complete.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct OpenStep {
    pub code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_year: Option<i16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub period_id: Option<String>,
    pub message: String,
}

impl OpenStep {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            start_year: None,
            period_id: None,
            message: message.into(),
        }
    }
    fn year(code: &'static str, start_year: i16, message: String) -> Self {
        let start_year = Some(start_year);
        Self {
            start_year,
            ..Self::new(code, message)
        }
    }
    fn period(code: &'static str, period: &Period, message: String) -> Self {
        let period_id = Some(period.id.clone());
        Self {
            period_id,
            ..Self::new(code, message)
        }
    }
}

/// Startjahr 2026 heißt „2026/27“.
fn year_name(start_year: i16) -> String {
    format!("{start_year}/{:02}", (start_year + 1) % 100)
}

const WEEKDAYS: [&str; 7] = [
    "Montag",
    "Dienstag",
    "Mittwoch",
    "Donnerstag",
    "Freitag",
    "Samstag",
    "Sonntag",
];

impl Service {
    /// Also answers without a plan, because that is what the reader has to learn first.
    pub fn overview(&self, ctx: &Context) -> Result<Overview> {
        ctx.check()?;
        let mut overview = Overview {
            status: "not_initialized",
            data_directory: self.directory.display().to_string(),
            revision: None,
            settings: self.configuration().ok(),
            students: 0,
            courses: 0,
            school_years: vec![],
            open_steps: vec![],
        };
        if overview.settings.is_none() {
            let message = "Die Einstellungen in config.json sind nicht lesbar. Verteilungen sind erst nach der Korrektur möglich.";
            let step = OpenStep::new("settings_unreadable", message);
            overview.open_steps.push(step);
        }
        if self.stored()?.is_some() {
            self.reader(ctx)?.describe(&mut overview);
        } else {
            let message = "In diesem Datenordner gibt es noch keine Planung.";
            let step = OpenStep::new("not_initialized", message);
            overview.open_steps.push(step);
        }
        Ok(overview)
    }
}

impl Reader {
    fn describe(&self, overview: &mut Overview) {
        let input = self.input();
        overview.status = "ready";
        overview.revision = Some(self.revision.clone());
        overview.students = input.students.len();
        overview.courses = input.courses.len();
        let steps = &mut overview.open_steps;
        if input.school_years.is_empty() {
            steps.push(OpenStep::new(
                "no_school_year",
                "Es gibt noch kein Schuljahr.",
            ));
        }
        let mut years: Vec<_> = input.school_years.iter().map(|y| y.start_year).collect();
        years.sort_unstable();
        for start_year in years {
            let name = year_name(start_year);
            let mut students = StatusCounts::default();
            for year in input
                .student_years
                .iter()
                .filter(|y| y.start_year == start_year)
            {
                *match year.status {
                    StudentStatus::Active => &mut students.active,
                    StudentStatus::Inactive => &mut students.inactive,
                    StudentStatus::Departed => &mut students.departed,
                } += 1;
            }
            if students == StatusCounts::default() {
                let message = format!("Im Schuljahr {name} ist noch kein Schüler erfasst.");
                steps.push(OpenStep::year("no_students", start_year, message));
            }
            let periods = input.periods.iter().filter(|p| p.start_year == start_year);
            let mut periods: Vec<_> = periods.collect();
            periods.sort_by_key(|p| &p.start);
            if periods.is_empty() {
                let message = format!("Im Schuljahr {name} gibt es noch keine Periode.");
                steps.push(OpenStep::year("no_period", start_year, message));
            }
            let periods = periods.into_iter().map(|p| self.describe_period(p, steps));
            overview.school_years.push(SchoolYearOverview {
                start_year,
                name,
                students,
                periods: periods.collect(),
            });
        }
    }

    fn describe_period(&self, period: &Period, steps: &mut Vec<OpenStep>) -> PeriodOverview {
        let index = PeriodIndex::new(self.input(), period);
        let participants = index.participants();
        let wishes = self.input().wishes.iter();
        let wishes = wishes.filter(|w| index.weekdays.contains_key(w.day_id.as_str()));
        let wishing: HashSet<_> = wishes.map(|w| w.student_id.as_str()).collect();
        let without = participants
            .iter()
            .filter(|s| !wishing.contains(s.id.as_str()));
        let courses: HashSet<_> = index.offers.values().map(|o| &o.course_id).collect();
        let run = (self.snapshot.allocation_runs.iter()).find(|run| run.period_id == period.id);
        let valid = run.is_some_and(|run| run.result_state == "valid");
        let overview = PeriodOverview {
            period_id: period.id.clone(),
            name: period.name.clone(),
            start: period.start.clone(),
            end: period.end.clone(),
            weekdays: index.sorted_weekdays(),
            max_wishes: period.max_wishes,
            scores: period.scores.clone(),
            participants: participants.len(),
            participants_without_wishes: without.count(),
            courses: courses.len(),
            offers: index.offers.len(),
            result: ResultOverview {
                state: run.map_or("none", |run| &run.result_state).into(),
                status: run.filter(|_| valid).map(|run| run.status.clone()),
            },
        };
        if !valid {
            self.period_steps(&index, &overview, steps);
        }
        overview
    }

    fn period_steps(
        &self,
        index: &PeriodIndex<'_>,
        overview: &PeriodOverview,
        steps: &mut Vec<OpenStep>,
    ) {
        let name = &overview.name;
        let mut add = |code, message| steps.push(OpenStep::period(code, index.period, message));
        if overview.weekdays.is_empty() {
            let message = format!("Die Periode „{name}“ hat noch keinen Veranstaltungstag.");
            add("no_weekdays", message);
        }
        if overview.participants == 0 {
            add(
                "no_participants",
                format!("Die Periode „{name}“ hat noch keine Teilnehmer."),
            );
        }
        let offered: HashSet<_> = index.offers.values().map(|o| index.weekday(o)).collect();
        let empty = overview.weekdays.iter().filter(|d| !offered.contains(d));
        let empty: Vec<_> = empty
            .filter_map(|d| WEEKDAYS.get(usize::try_from(d - 1).ok()?).copied())
            .collect();
        if !empty.is_empty() {
            let days = empty.join(", ");
            let message = format!("Die Periode „{name}“ hat Tage ohne Kursangebot: {days}.");
            add("no_offers", message);
        }
        if overview.participants_without_wishes > 0 {
            let message = format!(
                "In der Periode „{name}“ haben {} von {} Teilnehmern keinen Wunsch. Wünsche sind freiwillig.",
                overview.participants_without_wishes, overview.participants
            );
            add("wishes_missing", message);
        }
        if overview.result.state == "stale" {
            let message = format!(
                "Die Verteilung der Periode „{name}“ ist veraltet: Seitdem hat sich etwas Wesentliches geändert. Sie muss neu berechnet werden."
            );
            add("result_stale", message);
        } else {
            add(
                "not_allocated",
                format!("Die Periode „{name}“ ist noch nicht verteilt."),
            );
        }
    }
}
