//! Course and student lists as a table for a spreadsheet.
use super::{PeriodIndex, Reader, find_home_group, results::STALE, weekday_name};
use crate::{application::result_report, context::Context, model::student_sort_key};
use anyhow::Result;
use std::collections::HashMap;

pub struct ListQuery {
    pub period_id: String,
    pub home_group: Option<String>,
    /// One row for each student of an offer, otherwise one for each student.
    pub by_course: bool,
}

pub struct Table {
    pub headings: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub warning: Option<&'static str>,
}

impl Table {
    /// Semicolons and the byte order mark make Excel read it correctly with German settings.
    pub fn to_csv(&self) -> Vec<u8> {
        let mut text = String::from('\u{feff}');
        for row in std::iter::once(&self.headings).chain(&self.rows) {
            let cells: Vec<_> = row.iter().map(|cell| csv_cell(cell)).collect();
            text += &cells.join(";");
            text += "\r\n";
        }
        text.into_bytes()
    }
}

/// A text that a spreadsheet would take for a formula gets an apostrophe in front. Full-width
/// characters count as well, and leading whitespace does not protect.
fn csv_cell(text: &str) -> String {
    let formula = text.trim_start().starts_with([
        '=', '+', '-', '@', '\u{ff1d}', '\u{ff0b}', '\u{ff0d}', '\u{ff20}',
    ]) || text.starts_with(['\t', '\r', '\n']);
    let text = if formula {
        format!("'{text}")
    } else {
        text.into()
    };
    if text.contains([';', '"', '\n', '\r', ',', '\t']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text
    }
}

fn course(name: &str, variant: &str) -> String {
    match variant {
        "" => name.into(),
        variant => format!("{name} ({variant})"),
    }
}

impl Reader {
    /// Lists of the stored result. Those of a stale one are marked in every row.
    pub fn list_table(&self, ctx: &Context, query: &ListQuery) -> Result<Table> {
        let period = self.period(&query.period_id)?;
        let index = PeriodIndex::new(self.input(), period);
        let groups = index
            .years
            .iter()
            .map(|(id, y)| (*id, y.home_group.as_str()));
        let groups: HashMap<_, _> = groups.collect();
        let known = groups.values().copied().collect();
        let wanted = query.home_group.as_deref();
        let wanted = wanted.map(|g| find_home_group(&known, g)).transpose()?;
        let group = |id: &str| groups.get(id).copied().unwrap_or_default();
        let wants = |id: &str| wanted.is_none_or(|wanted| group(id) == wanted);
        let grade = |id: &str| index.grade(id).map_or(String::new(), |g| g.to_string());
        let report = result_report(ctx, &self.snapshot, &period.id)?;

        let mut table = Table {
            headings: vec![],
            rows: vec![],
            warning: (report.result_state == "stale").then_some(STALE),
        };
        if query.by_course {
            let headings = [
                "Wochentag",
                "Kurs",
                "Variante",
                "Leitung",
                "Nachname",
                "Vorname",
                "Klasse",
                "Stammgruppe",
                "Erfüllter Wunsch",
            ];
            table.headings = headings.map(Into::into).into();
            let mut lists: Vec<_> = report.course_lists.iter().collect();
            lists.sort_by_key(|l| (l.weekday, &l.course_name, &l.variant, &l.offer_id));
            for list in lists {
                let offer = [
                    weekday_name(list.weekday),
                    list.course_name.clone(),
                    list.variant.clone(),
                    list.leader.clone(),
                ];
                let students = list.students.iter().filter(|s| wants(&s.student_id));
                let mut students: Vec<_> = students
                    .filter_map(|p| Some((*index.students.get(p.student_id.as_str())?, p)))
                    .collect();
                students.sort_by_key(|(student, _)| student_sort_key(student));
                if list.students.is_empty() && wanted.is_none() {
                    // An offer without students must not look forgotten.
                    let empty = std::iter::repeat_n(String::new(), 5);
                    table
                        .rows
                        .push(offer.iter().cloned().chain(empty).collect());
                }
                for (student, place) in students {
                    let student = [
                        student.last_name.clone(),
                        student.first_name.clone(),
                        grade(&student.id),
                        group(&student.id).into(),
                        place.priority.map_or(String::new(), |p| p.to_string()),
                    ];
                    table
                        .rows
                        .push(offer.iter().cloned().chain(student).collect());
                }
            }
        } else {
            let weekdays = index.sorted_weekdays();
            let headings = ["Nachname", "Vorname", "Klasse", "Stammgruppe"];
            let headings = headings.map(String::from).into_iter();
            table.headings = headings
                .chain(weekdays.iter().map(|day| weekday_name(*day)))
                .chain(["Erfüllte Wünsche".into()])
                .collect();
            let lists = report.student_lists.iter();
            let mut lists: Vec<_> = lists
                .filter(|list| wants(&list.student_id))
                .filter_map(|l| Some((*index.students.get(l.student_id.as_str())?, l)))
                .collect();
            lists.sort_by_key(|(student, _)| student_sort_key(student));
            for (student, list) in lists {
                let seats = weekdays.iter().map(|day| {
                    let mut seats = list.allocations.iter();
                    let seat = seats.find(|seat| seat.weekday == *day);
                    seat.map_or(String::new(), |s| course(&s.course_name, &s.variant))
                });
                let fields = [
                    student.last_name.clone(),
                    student.first_name.clone(),
                    grade(&student.id),
                    group(&student.id).into(),
                ];
                let fields = fields.into_iter().chain(seats);
                let fulfilled = list.fulfilled_wishes.to_string();
                table.rows.push(fields.chain([fulfilled]).collect());
            }
        }
        if table.warning.is_some() {
            table.headings.push("Hinweis".into());
            for row in &mut table.rows {
                row.push("veraltet".into());
            }
        }
        Ok(table)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_cell_is_a_formula_or_breaks_the_table() {
        for (text, cell) in [
            ("Schach", "Schach"),
            ("", ""),
            ("Müller-Lüdenscheidt", "Müller-Lüdenscheidt"),
            ("=1+1", "'=1+1"),
            ("+49", "'+49"),
            ("-1", "'-1"),
            ("@SUM(A1)", "'@SUM(A1)"),
            ("  =1+1", "'  =1+1"),
            ("\t=1", "\"'\t=1\""),
            ("\u{ff1d}1", "'\u{ff1d}1"),
            ("a;b", "\"a;b\""),
            ("Tom \"T\"", "\"Tom \"\"T\"\"\""),
            ("=a;\"b\"\n", "\"'=a;\"\"b\"\"\n\""),
        ] {
            assert_eq!(csv_cell(text), cell, "{text:?}");
        }
    }
}
