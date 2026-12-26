//! Course and student lists as a table for a spreadsheet.
use super::{PeriodIndex, Reader, find_home_group, results::STALE, weekday_name};
use crate::{application::result_report, context::Context, model::student_sort_key};
use anyhow::Result;
use std::collections::HashMap;

const STUDENT_ID: &str = "Schülerkennung";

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

/// Without a text in front, a spreadsheet would take `0001` and `1` for the same number.
fn id_cell(id: &str) -> String {
    match id {
        "" => String::new(),
        id => format!("ID {id}"),
    }
}

/// Whether a spreadsheet could take a text for a number, a date or the like and show something
/// else, for example the same for `01` and `1` or for `1.2.` and `01.02.`.
fn is_converted(text: &str) -> bool {
    const WORDS: &str = " jan feb mär mar mrz apr mai may jun jul aug sep sept okt oct nov dez dec \
        januar februar märz april juni juli august september oktober november dezember \
        january february march june july october december e am pm a p h eur ";
    let text = text.to_lowercase();
    let mut words = (text.split(|c: char| !c.is_alphabetic())).filter(|word| !word.is_empty());
    text.contains(char::is_numeric) && words.all(|word| WORDS.contains(&format!(" {word} ")))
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
        // Offers of a day can look the same, some of them only in a spreadsheet. Only their IDs
        // differ then. Variants have their own cell in course lists.
        let mut courses = HashMap::<_, usize>::new();
        let mut labels = HashMap::<_, usize>::new();
        for list in &report.course_lists {
            let label = course(&list.course_name, &list.variant).to_lowercase();
            let course = list.course_name.to_lowercase();
            *courses.entry((list.weekday, course)).or_default() += 1;
            *labels.entry((list.weekday, label)).or_default() += 1;
        }
        // The same goes for students. Class and home group do not help: a spreadsheet can show
        // `01` and `1` as the same.
        let person = |id: &str| {
            let student = index.students.get(id)?;
            Some((&student.last_name, &student.first_name))
        };
        let mut people = HashMap::<_, usize>::new();
        for list in &report.student_lists {
            *people.entry(person(&list.student_id)).or_default() += 1;
        }
        let with_ids = people.values().any(|number| *number > 1);
        if query.by_course {
            let marked = courses
                .iter()
                .any(|((_, name), number)| *number > 1 || is_converted(name));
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
            if marked {
                table.headings.push("Angebotskennung".into());
            }
            if with_ids {
                table.headings.push(STUDENT_ID.into());
            }
            let mut lists: Vec<_> = report.course_lists.iter().collect();
            lists.sort_by_key(|l| (l.weekday, &l.course_name, &l.variant, &l.offer_id));
            for list in lists {
                let offer = [
                    weekday_name(list.weekday),
                    list.course_name.clone(),
                    list.variant.clone(),
                    list.leader.clone(),
                ];
                let row = |student: [String; 5], id: &str| {
                    let ids = [
                        marked.then(|| id_cell(&list.offer_id)),
                        with_ids.then(|| id_cell(id)),
                    ];
                    let row = offer.iter().cloned().chain(student);
                    row.chain(ids.into_iter().flatten()).collect()
                };
                let students = list.students.iter().filter(|s| wants(&s.student_id));
                let mut students: Vec<_> = students
                    .filter_map(|p| Some((*index.students.get(p.student_id.as_str())?, p)))
                    .collect();
                students.sort_by_key(|(student, _)| student_sort_key(student));
                if list.students.is_empty() && wanted.is_none() {
                    // An offer without students must not look forgotten.
                    table.rows.push(row(Default::default(), ""));
                }
                for (student, place) in students {
                    let fields = [
                        student.last_name.clone(),
                        student.first_name.clone(),
                        grade(&student.id),
                        group(&student.id).into(),
                        place.priority.map_or(String::new(), |p| p.to_string()),
                    ];
                    table.rows.push(row(fields, &student.id));
                }
            }
        } else {
            let weekdays = index.sorted_weekdays();
            let headings = ["Nachname", "Vorname", "Klasse", "Stammgruppe"];
            let headings = headings.map(String::from).into_iter();
            table.headings = headings
                .chain(weekdays.iter().map(|day| weekday_name(*day)))
                .chain(["Erfüllte Wünsche".into()])
                .chain(with_ids.then(|| STUDENT_ID.into()))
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
                    seat.map_or(String::new(), |s| {
                        let label = course(&s.course_name, &s.variant);
                        let same = labels.get(&(*day, label.to_lowercase()));
                        if same > Some(&1) || is_converted(&label) {
                            format!("{label} [Kennung {}]", s.allocation.offer_id)
                        } else {
                            label
                        }
                    })
                });
                let fields = [
                    student.last_name.clone(),
                    student.first_name.clone(),
                    grade(&student.id),
                    group(&student.id).into(),
                ];
                let fields = fields.into_iter().chain(seats);
                let fulfilled = list.fulfilled_wishes.to_string();
                let id = with_ids.then(|| id_cell(&student.id));
                table
                    .rows
                    .push(fields.chain([fulfilled]).chain(id).collect());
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
    fn what_a_spreadsheet_converts_is_known() {
        for text in [
            "01",
            "1,5",
            "1.2.",
            "01.02.",
            "1. Februar",
            "Mai 5",
            "5-Sep",
            "1/2",
            "12:30",
            "1e5",
            "50 %",
            "3 €",
            "9 AM",
            "½",
        ] {
            assert!(is_converted(text), "{text}");
        }
        for text in [
            "",
            "Schach",
            "Schach 1",
            "AG 2",
            "Mai",
            "Basketball (01)",
            "3D-Druck",
            "Junior 1",
            "Marionetten 2",
            "1. FC",
        ] {
            assert!(!is_converted(text), "{text}");
        }
    }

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
