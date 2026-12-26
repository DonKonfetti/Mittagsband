//! The data while operations are applied. Every operation leaves behind a consistent state, except
//! for wishes: whether they remain is decided after the last one.
use super::*;
use crate::{
    application::{
        PeriodDraft, SchoolYearDraft,
        drafts::{check_weekdays, period_dataset},
        new_id,
        periods::{check_period, scores_for},
    },
    domain::{Course, Day, Offer, id_valid, is_storable},
    model::{
        self, Condition, Participation, Period, Restriction, Student, StudentYear,
        normalize_home_group,
    },
    store::delete_blocks,
    validation::WishRules,
};
use std::collections::{HashMap, HashSet};

type Outcome<T> = Result<T, Problem>;

enum Problem {
    Here(OperationProblem),
    /// The operation uses a record that a failed one should have created.
    Dependent,
    /// Cancelled or out of time: no operation is to blame.
    Abort(anyhow::Error),
}
impl From<OperationProblem> for Problem {
    fn from(problem: OperationProblem) -> Self {
        Self::Here(problem)
    }
}
impl From<anyhow::Error> for Problem {
    fn from(error: anyhow::Error) -> Self {
        match error.downcast::<Error>() {
            Ok(error) if error.code != "internal" => {
                Self::Here(OperationProblem { error, hint: None })
            }
            Ok(error) => Self::Abort(error.into()),
            Err(error) => Self::Abort(error),
        }
    }
}

fn invalid(message: &str) -> OperationProblem {
    OperationProblem::new("invalid", message)
}

/// The field is the ID of a record that does not exist.
fn absent(what: &str, field: impl Into<String>, id: &str) -> OperationProblem {
    let problem = OperationProblem::new("not_found", &format!("{what} nicht gefunden.")).at(field);
    if !id.starts_with(PROVISIONAL) {
        return problem;
    }
    problem.hint("Vorläufige Kennungen gelten nur in späteren Operationen derselben Liste.")
}

/// A wish list as the last operation for this student and day set it.
#[derive(Clone, Debug)]
pub(super) struct List {
    operation: usize,
    pub offers: Vec<String>,
    /// Offers that were usable wishes until an operation left them out, or are usable at the end.
    pub replaced: HashSet<String>,
}

/// Kinds of records with provisional IDs. The same ID can exist once for each kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Student,
    Period,
    Course,
    Offer,
}

pub(super) type Lists = BTreeMap<(String, String), List>;

#[derive(Clone)]
struct State {
    input: Dataset,
    /// Kind and final ID for each provisional one.
    created: BTreeMap<String, (Kind, String)>,
    lists: Lists,
    /// Students whose records an operation removed; deleted at the end if nothing is left.
    withdrawn_students: HashSet<String>,
    /// Courses removed from a period; deleted at the end if nobody offers them.
    withdrawn_courses: HashSet<String>,
    takeovers: Vec<Takeover>,
}

pub(super) struct Applied {
    pub takeovers: Vec<Takeover>,
    pub input: Dataset,
    pub created: BTreeMap<String, String>,
    pub lists: Lists,
}

pub(super) fn apply(
    ctx: &Context,
    expected: &Snapshot,
    operations: &[Operation],
) -> Result<Applied> {
    let mut state = State {
        input: expected.input.clone(),
        created: BTreeMap::new(),
        lists: BTreeMap::new(),
        withdrawn_students: HashSet::new(),
        withdrawn_courses: HashSet::new(),
        takeovers: vec![],
    };
    let mut errors = vec![];
    let mut failed = HashMap::new();
    for (index, operation) in operations.iter().enumerate() {
        ctx.check()?;
        // A failed operation must leave no trace, so that the next one is judged correctly.
        let mut step = Step {
            ctx,
            expected,
            index,
            failed: &failed,
            state: state.clone(),
        };
        match step.apply(operation) {
            Ok(()) => state = step.state,
            Err(Problem::Abort(error)) => return Err(error),
            Err(problem) => {
                if let Problem::Here(problem) = problem {
                    errors.push(problem.located(index));
                }
                for (kind, id) in operation.references() {
                    failed.entry(id.to_owned()).or_insert(kind);
                }
            }
        }
    }
    OperationErrors::unless_empty(errors)?;
    Ok(state.finish(expected))
}

/// Every explicitly set list must survive all later operations unchanged.
pub(super) fn check_lists(lists: &Lists, review: &Review) -> Result<()> {
    let input = &review.snapshot().input;
    let rules = WishRules::new(input);
    let mut stored = HashMap::<_, Vec<_>>::new();
    for wish in &input.wishes {
        let list = (wish.student_id.as_str(), wish.day_id.as_str());
        stored.entry(list).or_default().push(wish);
    }
    let mut errors = vec![];
    for ((student, day), list) in lists {
        let mut wishes = stored
            .remove(&(student.as_str(), day.as_str()))
            .unwrap_or_default();
        wishes.sort_by_key(|w| w.priority);
        if wishes.iter().map(|w| &w.offer_id).eq(&list.offers) {
            continue;
        }
        let reasons = list.offers.iter().zip(1..).map(|(offer, priority)| {
            let reason = rules.reason(&Wish {
                student_id: student.clone(),
                day_id: day.clone(),
                priority,
                offer_id: offer.clone(),
            });
            (offer, reason)
        });
        let first = reasons.into_iter().find(|(_, reason)| !reason.is_empty());
        let reason = first.as_ref().map_or("Wünsche entfallen", |(_, r)| r);
        let hint = format!("Eine spätere Operation macht die Liste ungültig: {reason}.");
        let mut problem = unusable_wishes(&hint);
        if let Some((offer, _)) = first {
            problem = problem.about("offer_id", offer);
        }
        errors.push(problem.located(list.operation));
    }
    errors.sort_by_key(|e| e.operation_index);
    OperationErrors::unless_empty(errors)
}

fn unusable_wishes(hint: &str) -> OperationProblem {
    let problem = invalid("Wunschliste enthält unzulässige Wünsche.");
    problem.at("offer_ids").hint(hint)
}

/// One operation on its own copy of the state.
struct Step<'a> {
    ctx: &'a Context,
    expected: &'a Snapshot,
    index: usize,
    /// Provisional IDs of failed operations.
    failed: &'a HashMap<String, Kind>,
    state: State,
}

impl Step<'_> {
    fn apply(&mut self, operation: &Operation) -> Outcome<()> {
        match operation {
            Operation::CreateSchoolYear(o) => self.create_school_year(o),
            Operation::DeleteSchoolYear(o) => self.delete_school_year(o),
            Operation::CreatePeriod(o) => self.create_period(o),
            Operation::UpdatePeriod(o) => self.update_period(o),
            Operation::DeletePeriod(o) => self.delete_period(o),
            Operation::CreateStudent(o) => self.create_student(o),
            Operation::UpdateStudent(o) => self.update_student(o),
            Operation::SetStudentYear(o) => self.set_student_year(o),
            Operation::RemoveStudentFromYear(o) => self.remove_student_from_year(o),
            Operation::SetParticipation(o) => self.set_participation(o),
            Operation::CreateCourse(o) => self.create_course(o),
            Operation::UpdateCourse(o) => self.update_course(o),
            Operation::RemoveCourseFromPeriod(o) => self.remove_course_from_period(o),
            Operation::SetOffer(o) => self.set_offer(o),
            Operation::DeleteOffer(o) => self.delete_offer(o),
            Operation::SetWishes(o) => self.set_wishes(o),
        }
    }

    /// Final ID for a provisional one; every other ID stands for itself. A provisional ID of
    /// another kind stays as it is, so that no record is found.
    fn id(&self, kind: Kind, id: &str) -> Outcome<String> {
        match (self.state.created.get(id), self.failed.get(id)) {
            (Some((known, id)), _) if *known == kind => Ok(id.clone()),
            // Imported records can have such an ID as well. Then it was refused only as `ref`.
            (None, Some(known)) if *known == kind && !self.stored(kind, id) => {
                Err(Problem::Dependent)
            }
            _ => Ok(id.into()),
        }
    }

    fn stored(&self, kind: Kind, id: &str) -> bool {
        let input = &self.state.input;
        match kind {
            Kind::Student => input.students.iter().any(|s| s.id == id),
            Kind::Period => input.periods.iter().any(|p| p.id == id),
            Kind::Course => input.courses.iter().any(|c| c.id == id),
            Kind::Offer => input.offers.iter().any(|o| o.id == id),
        }
    }

    fn check_reference(&self, reference: &str) -> Outcome<()> {
        let name = reference.strip_prefix(PROVISIONAL);
        if name.is_none_or(|name| !id_valid(name)) {
            let message = format!("Eine vorläufige Kennung muss wie „{PROVISIONAL}name“ aussehen.");
            return Err(invalid(&message).at("ref").into());
        }
        let kinds = [Kind::Student, Kind::Period, Kind::Course, Kind::Offer];
        if self.failed.contains_key(reference)
            || self.state.created.contains_key(reference)
            || kinds.iter().any(|kind| self.stored(*kind, reference))
        {
            return Err(invalid("Diese Kennung ist schon vergeben.")
                .at("ref")
                .into());
        }
        Ok(())
    }

    fn assign(&mut self, kind: Kind, reference: &str, id: String) {
        self.state.created.insert(reference.into(), (kind, id));
    }

    /// The working state as a base for drafts; only its input matters to them.
    fn draft_base(&self) -> std::sync::Arc<Snapshot> {
        let input = self.state.input.clone();
        Snapshot {
            input,
            ..Snapshot::default()
        }
        .into()
    }

    fn period(&self, id: &str) -> Outcome<&Period> {
        let id = self.id(Kind::Period, id)?;
        let period = self.state.input.periods.iter().find(|p| p.id == id);
        Ok(period.ok_or_else(|| absent("Periode", "period_id", &id))?)
    }

    /// Position of the student.
    fn student(&self, id: &str) -> Outcome<usize> {
        let id = self.id(Kind::Student, id)?;
        let position = self.state.input.students.iter().position(|s| s.id == id);
        Ok(position.ok_or_else(|| absent("Schüler", "student_id", &id))?)
    }

    fn course(&self, id: &str) -> Outcome<usize> {
        let id = self.id(Kind::Course, id)?;
        let position = self.state.input.courses.iter().position(|c| c.id == id);
        Ok(position.ok_or_else(|| absent("Kurs", "course_id", &id))?)
    }

    fn day(&self, period: &str, weekday: i64, field: &str) -> Outcome<String> {
        let mut days = self.state.input.days.iter();
        let day = days.find(|d| d.period_id == period && d.weekday == weekday);
        Ok(day
            .ok_or_else(|| absent("Veranstaltungstag", field, ""))?
            .id
            .clone())
    }

    fn check_school_year(&self, year: i16) -> Outcome<()> {
        let mut years = self.state.input.school_years.iter();
        if years.any(|y| y.start_year == year) {
            return Ok(());
        }
        Err(absent("Schuljahr", "start_year", "").into())
    }

    fn create_school_year(&mut self, o: &CreateSchoolYear) -> Outcome<()> {
        let mut draft: SchoolYearDraft = Service::draft_school_year_from_source(
            self.ctx,
            self.draft_base(),
            o.start_year,
            o.source_year,
        )?;
        let mut seen = HashSet::new();
        for (i, change) in o.students.iter().enumerate() {
            let at = |field: &str| format!("students[{i}].{field}");
            let id = self.id(Kind::Student, &change.student_id)?;
            let row = draft.rows_mut().iter_mut().find(|r| r.student_id() == id);
            let row = row.ok_or_else(|| {
                absent("Schüler", at("student_id"), &id).hint(
                    "Übernehmen lassen sich nur nicht ausgeschiedene Schüler aus source_year.",
                )
            })?;
            if !seen.insert(id) {
                return Err(repeated(at("student_id")).into());
            }
            if let Some(grade) = change.grade {
                row.grade = check_grade(grade, at("grade"))?;
            }
            row.selected = change.selected.unwrap_or(row.selected);
            row.status = change.status.unwrap_or(row.status);
            if let Some(group) = &change.home_group {
                row.home_group = normalize_home_group(group);
            }
            let (set, remove) = (&change.set_attributes, &change.remove_attributes);
            edit_attributes(&mut row.attributes, set, remove, &format!("students[{i}]."))?;
        }
        self.note_students(o, &draft);
        self.state.input = draft.dataset();
        Ok(())
    }

    fn note_students(&mut self, o: &CreateSchoolYear, draft: &SchoolYearDraft) {
        let start_year = o.start_year;
        // Without a source there is nobody to take over.
        let Some(source_year) = o.source_year else {
            return;
        };
        let years = self.state.input.student_years.iter();
        let years: Vec<_> = years.filter(|y| y.start_year == source_year).collect();
        let sources: HashMap<_, _> = years.iter().map(|y| (y.student_id.as_str(), *y)).collect();
        let rows = draft.rows().iter().filter_map(|row| {
            Some(Takeover::Student {
                start_year,
                student_id: row.student_id().into(),
                source: Box::new((*sources.get(row.student_id())?).clone()),
                selected: row.selected,
                reason: if row.leaves() {
                    LeftOut::BeyondLastGrade
                } else if row.status == StudentStatus::Active {
                    LeftOut::Deselected
                } else {
                    LeftOut::Inactive
                },
            })
        });
        // The draft leaves them out without a word.
        let departed = years.iter().filter(|y| y.status == StudentStatus::Departed);
        let departed = departed.map(|year| Takeover::Student {
            start_year,
            student_id: year.student_id.clone(),
            source: Box::new((*year).clone()),
            selected: false,
            reason: LeftOut::Departed,
        });
        let takeovers: Vec<_> = rows.chain(departed).collect();
        self.state.takeovers.extend(takeovers);
    }

    fn delete_school_year(&mut self, o: &DeleteSchoolYear) -> Outcome<()> {
        self.check_school_year(o.start_year)?;
        self.withdraw_students();
        // Nothing of what was taken over into this year is left.
        self.state.takeovers.retain(|takeover| {
            !matches!(takeover, Takeover::Student { start_year, .. } if *start_year == o.start_year)
        });
        let input = &mut self.state.input;
        input.school_years.retain(|y| y.start_year != o.start_year);
        input.student_years.retain(|y| y.start_year != o.start_year);
        let periods = input
            .periods
            .iter()
            .filter(|p| p.start_year == o.start_year);
        let periods: Vec<_> = periods.map(|p| p.id.clone()).collect();
        remove_periods(input, &periods);
        Ok(())
    }

    fn create_period(&mut self, o: &CreatePeriod) -> Outcome<()> {
        self.check_reference(&o.reference)?;
        let start_year = o.start_year.or_else(|| model::start_year_of(&o.start));
        let start_year = start_year
            .ok_or_else(|| invalid("Bitte ein gültiges Beginndatum eingeben.").at("start"))?;
        self.check_school_year(start_year)
            .map_err(|problem| match problem {
                Problem::Here(problem) => {
                    Problem::Here(problem.hint("Zuerst create_school_year verwenden."))
                }
                problem => problem,
            })?;
        let source = o.source_period_id.as_ref();
        let source = source.map(|id| self.id(Kind::Period, id));
        let source = source.transpose()?;
        let base = self.draft_base();
        let mut draft = Service::draft_period_from(self.ctx, base, start_year, source.as_deref())?;
        if let Some(weekdays) = &o.weekdays {
            draft.set_weekdays(weekdays.clone())?;
        }
        let period = &mut draft.period;
        period.name = o.name.trim().into();
        period.start.clone_from(&o.start);
        period.end.clone_from(&o.end);
        set_scores(period, o.max_wishes, o.scores.as_ref());
        check_period(self.ctx, &self.state.input, period)?;
        self.edit_offers(&mut draft, &o.offers)?;
        let offers = self.note_offers(&draft);
        self.state.input = period_dataset(self.ctx, &draft)?;
        self.state.takeovers.extend(offers);
        self.assign(Kind::Period, &o.reference, draft.period.id.clone());
        for (i, change) in o.offers.iter().enumerate() {
            let Some(reference) = &change.reference else {
                continue;
            };
            let field = format!("offers[{i}].ref");
            self.check_reference(reference)
                .map_err(|problem| match problem {
                    Problem::Here(problem) => Problem::Here(problem.at(&field)),
                    problem => problem,
                })?;
            let source = self.id(Kind::Offer, &change.source_offer_id)?;
            let mut offers = draft.offers().iter();
            let offer = offers.find(|o| o.source_offer_id() == source && o.selected);
            let offer = offer.ok_or_else(|| {
                invalid("Ein abgewähltes Angebot bekommt keine Kennung.").at(&field)
            })?;
            self.assign(Kind::Offer, reference, offer.id().into());
        }
        Ok(())
    }

    /// Before the copy, as later operations may change the source.
    fn note_offers(&self, draft: &PeriodDraft) -> Vec<Takeover> {
        let input = &self.state.input;
        let offers: HashMap<_, _> = input.offers.iter().map(|o| (o.id.as_str(), o)).collect();
        let days: HashMap<_, _> = input.days.iter().map(|d| (d.id.as_str(), d)).collect();
        let courses: HashMap<_, _> = input.courses.iter().map(|c| (c.id.as_str(), c)).collect();
        let drafts = draft.offers().iter();
        let takeovers = drafts.filter_map(|offer| {
            let source = offers.get(offer.source_offer_id())?;
            Some(Takeover::Offer {
                period_id: draft.period.id.clone(),
                source_offer_id: source.id.clone(),
                source_weekday: days.get(source.day_id.as_str())?.weekday,
                source_course_id: source.course_id.clone(),
                source_course: courses.get(source.course_id.as_str())?.name.clone(),
                source_variant: source.variant.clone(),
                offer_id: offer.id().into(),
                selected: offer.selected,
            })
        });
        takeovers.collect()
    }

    fn edit_offers(&self, draft: &mut PeriodDraft, changes: &[OfferTakeover]) -> Outcome<()> {
        let mut seen = HashMap::new();
        for (i, change) in changes.iter().enumerate() {
            let at = |field: &str| format!("offers[{i}].{field}");
            let id = self.id(Kind::Offer, &change.source_offer_id)?;
            let mut offers = draft.offers_mut().iter_mut();
            let offer = offers.find(|o| o.source_offer_id() == id);
            let offer = offer.ok_or_else(|| absent("Kursangebot", at("source_offer_id"), &id))?;
            if seen.insert(id, i).is_some() {
                return Err(repeated(at("source_offer_id")).into());
            }
            offer.selected = change.selected.unwrap_or(offer.selected);
            offer.weekday = change.weekday.or(offer.weekday);
            if let Some(variant) = &change.variant {
                offer.variant = variant.trim().into();
            }
            let edit = ConditionEdit {
                set: &change.conditions,
                remove: &change.remove_conditions,
                remove_attributes: &change.remove_attribute_conditions,
                prefix: format!("offers[{i}]."),
            };
            edit.apply(&mut offer.conditions)?;
        }
        let open = (draft.offers().iter())
            .find(|o| o.selected && o.weekday.is_none_or(|d| !draft.weekdays().contains(&d)));
        if let Some(offer) = open {
            let message = "Jedes ausgewählte Angebot benötigt einen Veranstaltungstag; zuordnen oder abwählen.";
            let hint = format!(
                "Betroffen ist source_offer_id {:?}.",
                offer.source_offer_id()
            );
            let named = seen.get(offer.source_offer_id());
            let field = match named.filter(|i| changes[**i].weekday.is_some()) {
                Some(i) => format!("offers[{i}].weekday"),
                None => "offers".into(),
            };
            let problem = invalid(message).at(field).hint(hint);
            return Err(problem
                .about("source_offer_id", offer.source_offer_id())
                .into());
        }
        Ok(())
    }

    fn update_period(&mut self, o: &UpdatePeriod) -> Outcome<()> {
        let known = self.period(&o.period_id)?;
        let mut period = known.clone();
        if let Some(name) = &o.name {
            period.name = name.trim().into();
        }
        if let Some(start) = &o.start {
            period.start.clone_from(start);
        }
        if let Some(end) = &o.end {
            period.end.clone_from(end);
        }
        set_scores(&mut period, o.max_wishes, o.scores.as_ref());
        check_period(self.ctx, &self.state.input, &period).map_err(|error| {
            // Start and end are checked together. Only a given one can be corrected.
            let field = match (&o.start, &o.end) {
                (Some(_), None) => "start",
                (None, Some(_)) => "end",
                _ => return error,
            };
            match error.downcast::<Error>() {
                Ok(known) if matches!(known.field.as_deref(), Some("start" | "end")) => {
                    known.at(field).into()
                }
                Ok(known) => known.into(),
                Err(error) => error,
            }
        })?;
        // Data from the CLI may deviate from 1 July, as long as the start does not switch sides.
        let year = model::start_year_of(&period.start);
        if let Some(year) = year
            && year != known.start_year
            && model::start_year_of(&known.start) != Some(year)
        {
            let message = format!(
                "Mit diesem Beginn gehört die Periode zum Schuljahr {year}/{:02}. Das Schuljahr einer Periode lässt sich nicht ändern; legen Sie dafür eine neue Periode an.",
                (year + 1) % 100
            );
            return Err(invalid(&message).at("start").into());
        }
        if let Some(weekdays) = &o.weekdays {
            check_weekdays(weekdays)?;
            self.set_weekdays(&period.id, weekdays)?;
        }
        let mut periods = self.state.input.periods.iter_mut();
        if let Some(known) = periods.find(|p| p.id == period.id) {
            *known = period;
        }
        Ok(())
    }

    fn set_weekdays(&mut self, period: &str, weekdays: &[i64]) -> Outcome<()> {
        let input = &mut self.state.input;
        remove_days(input, |d| {
            d.period_id == period && !weekdays.contains(&d.weekday)
        });
        for weekday in weekdays {
            let mut days = input.days.iter();
            if !days.any(|d| d.period_id == period && d.weekday == *weekday) {
                input.days.push(Day {
                    id: new_id()?,
                    period_id: period.into(),
                    weekday: *weekday,
                });
            }
        }
        Ok(())
    }

    fn delete_period(&mut self, o: &DeletePeriod) -> Outcome<()> {
        let id = self.period(&o.period_id)?.id.clone();
        self.withdraw_students();
        remove_periods(&mut self.state.input, &[id]);
        Ok(())
    }

    fn create_student(&mut self, o: &CreateStudent) -> Outcome<()> {
        self.check_reference(&o.reference)?;
        let student = Student {
            id: new_id()?,
            first_name: required(&o.first_name, "first_name", "Bitte den Vornamen eingeben.")?,
            last_name: required(&o.last_name, "last_name", "Bitte den Nachnamen eingeben.")?,
            gender: o.gender.clone(),
            attributes: o.set_attributes.clone(),
        };
        required(&o.gender, "gender", "Bitte das Geschlecht angeben.")?;
        check_attributes(&o.set_attributes, "")?;
        self.assign(Kind::Student, &o.reference, student.id.clone());
        self.state.input.students.push(student);
        Ok(())
    }

    fn update_student(&mut self, o: &UpdateStudent) -> Outcome<()> {
        let position = self.student(&o.student_id)?;
        let student = &mut self.state.input.students[position];
        if let Some(name) = &o.first_name {
            student.first_name = required(name, "first_name", "Bitte den Vornamen eingeben.")?;
        }
        if let Some(name) = &o.last_name {
            student.last_name = required(name, "last_name", "Bitte den Nachnamen eingeben.")?;
        }
        if o.gender.as_ref().is_some_and(|g| *g != student.gender) {
            let message = format!("Geschlecht von Schüler {} ist unveränderlich", student.id);
            return Err(invalid(&message).at("gender").into());
        }
        let attributes = &mut student.attributes;
        edit_attributes(attributes, &o.set_attributes, &o.remove_attributes, "")
    }

    fn set_student_year(&mut self, o: &SetStudentYear) -> Outcome<()> {
        let position = self.student(&o.student_id)?;
        self.check_school_year(o.start_year)?;
        let input = &mut self.state.input;
        let student = &input.students[position].id;
        let mut years = input.student_years.iter();
        let known = years.position(|y| y.student_id == *student && y.start_year == o.start_year);
        let grade = o.grade.map(|grade| check_grade(grade, "grade".into()));
        let grade = grade.transpose()?;
        let position = match (known, grade) {
            (Some(position), _) => position,
            (None, Some(grade)) => {
                input.student_years.push(StudentYear {
                    start_year: o.start_year,
                    student_id: student.clone(),
                    grade,
                    home_group: String::new(),
                    status: StudentStatus::default(),
                    attributes: Attributes::new(),
                });
                input.student_years.len() - 1
            }
            (None, None) => {
                let message = "Für ein neues Schuljahr des Schülers fehlt die Klassenstufe.";
                return Err(invalid(message).at("grade").into());
            }
        };
        let year = &mut input.student_years[position];
        year.grade = grade.unwrap_or(year.grade);
        year.status = o.status.unwrap_or(year.status);
        if let Some(group) = &o.home_group {
            year.home_group = normalize_home_group(group);
        }
        let attributes = &mut year.attributes;
        edit_attributes(attributes, &o.set_attributes, &o.remove_attributes, "")
    }

    fn remove_student_from_year(&mut self, o: &RemoveStudentFromYear) -> Outcome<()> {
        let position = self.student(&o.student_id)?;
        self.check_school_year(o.start_year)?;
        self.withdraw_students();
        let input = &mut self.state.input;
        let student = input.students[position].id.clone();
        let count = input.student_years.len();
        (input.student_years).retain(|y| y.start_year != o.start_year || y.student_id != student);
        if input.student_years.len() == count {
            return Err(absent("Schuljahresdaten des Schülers", "start_year", "").into());
        }
        let periods = input
            .periods
            .iter()
            .filter(|p| p.start_year == o.start_year);
        for period in periods.map(|p| p.id.clone()).collect::<Vec<_>>() {
            end_participation(input, &period, &student);
        }
        Ok(())
    }

    fn set_participation(&mut self, o: &SetParticipation) -> Outcome<()> {
        let period = self.period(&o.period_id)?.clone();
        let student = self.id(Kind::Student, &o.student_id)?;
        let input = &mut self.state.input;
        let mut years = input.student_years.iter();
        if !years.any(|y| y.start_year == period.start_year && y.student_id == student) {
            let message = "Schüler ist in diesem Schuljahr nicht erfasst.";
            let problem = OperationProblem::new("not_found", message).at("student_id");
            return Err(problem.into());
        }
        if !o.participates {
            end_participation(input, &period.id, &student);
            return Ok(());
        }
        let participation = Participation {
            period_id: period.id,
            student_id: student,
        };
        if !input.participations.contains(&participation) {
            input.participations.push(participation);
        }
        Ok(())
    }

    fn create_course(&mut self, o: &CreateCourse) -> Outcome<()> {
        self.check_reference(&o.reference)?;
        let name = required(&o.name, "name", "Bitte einen Namen eingeben.")?;
        let leader = o.leader.as_deref().unwrap_or("").trim();
        let known = self.course_named(&name, None);
        let period = o.period_id.as_ref().map(|id| self.period(id));
        let period = period.transpose()?.map(|p| p.id.clone());
        let mut days = vec![];
        if let Some(period) = &period {
            check_weekdays(&o.weekdays)?;
            for weekday in &o.weekdays {
                days.push(self.day(period, *weekday, "weekdays")?);
            }
            if days.is_empty() {
                let message = "Bitte mindestens einen Tag wählen.";
                return Err(invalid(message).at("weekdays").into());
            }
        } else if !o.weekdays.is_empty() || o.max_participants.is_some() {
            let message = "Tage und Plätze eines neuen Kurses brauchen eine Periode.";
            return Err(invalid(message).at("period_id").into());
        }
        let conditions = o.max_participants.map(|value| {
            let condition = Condition::MaxParticipants { value };
            check_condition(&condition, "max_participants".into()).map(|()| condition)
        });
        let conditions: Vec<_> = conditions.transpose()?.into_iter().collect();
        let id = match known {
            // Known from another period: offer the same course here as well.
            Some(position)
                if period.as_ref().is_some_and(|period| {
                    let input = &self.state.input;
                    !offered(input, &input.courses[position].id, period)
                }) =>
            {
                let course = &mut self.state.input.courses[position];
                if !leader.is_empty() {
                    course.leader = leader.into();
                }
                course.id.clone()
            }
            Some(position) => {
                let id = &self.state.input.courses[position].id;
                let hint = format!("Der vorhandene Kurs hat course_id {id:?}.");
                return Err(course_exists().hint(hint).about("course_id", id).into());
            }
            None => {
                let id = new_id()?;
                self.state.input.courses.push(Course {
                    id: id.clone(),
                    name,
                    leader: leader.into(),
                });
                id
            }
        };
        for day in days {
            self.add_offer(day, &id, String::new(), conditions.clone())?;
        }
        self.assign(Kind::Course, &o.reference, id);
        Ok(())
    }

    /// Position of another course with this name. Upper and lower case do not matter.
    fn course_named(&self, name: &str, except: Option<&str>) -> Option<usize> {
        let mut courses = self.state.input.courses.iter();
        let name = name.to_lowercase();
        courses.position(|c| except != Some(&c.id) && c.name.to_lowercase() == name)
    }

    /// Returns the ID of the new offer.
    fn add_offer(
        &mut self,
        day_id: String,
        course: &str,
        variant: String,
        conditions: Vec<Condition>,
    ) -> Outcome<String> {
        let id = new_id()?;
        let input = &mut self.state.input;
        input.offers.push(Offer {
            id: id.clone(),
            day_id,
            course_id: course.into(),
            variant,
        });
        add_conditions(input, &id, conditions);
        Ok(id)
    }

    fn update_course(&mut self, o: &UpdateCourse) -> Outcome<()> {
        let id = self.id(Kind::Course, &o.course_id)?;
        let name = o.name.as_ref().map(|name| {
            let name = required(name, "name", "Bitte einen Namen eingeben.")?;
            if let Some(known) = self.course_named(&name, Some(&id)) {
                let known = &self.state.input.courses[known].id;
                return Err(Problem::Here(course_exists().about("course_id", known)));
            }
            Ok(name)
        });
        let name = name.transpose()?;
        let position = self.course(&id)?;
        let course = &mut self.state.input.courses[position];
        course.name = name.unwrap_or_else(|| course.name.clone());
        if let Some(leader) = &o.leader {
            course.leader = leader.trim().into();
        }
        Ok(())
    }

    fn remove_course_from_period(&mut self, o: &RemoveCourseFromPeriod) -> Outcome<()> {
        let position = self.course(&o.course_id)?;
        let period = self.period(&o.period_id)?.id.clone();
        let input = &mut self.state.input;
        let course = input.courses[position].id.clone();
        // Not offered any more is fine if an earlier operation of this list caused that.
        if !offered(input, &course, &period) && !offered(&self.expected.input, &course, &period) {
            let message = "Der Kurs wird in dieser Periode nicht angeboten.";
            let problem = OperationProblem::new("not_found", message).at("course_id");
            return Err(problem.into());
        }
        let days = days_of(input, &period);
        let days: HashSet<_> = days.into_iter().map(str::to_owned).collect();
        remove_offers(input, |offer| {
            offer.course_id == course && days.contains(&offer.day_id)
        });
        self.state.withdrawn_courses.insert(course);
        Ok(())
    }

    fn set_offer(&mut self, o: &SetOffer) -> Outcome<()> {
        match (&o.reference, &o.offer_id) {
            (Some(reference), None) => self.create_offer(o, reference),
            (None, Some(id)) => self.update_offer(o, id),
            _ => {
                let message =
                    "Entweder ref für ein neues oder offer_id für ein vorhandenes Angebot angeben.";
                Err(invalid(message).at("offer_id").into())
            }
        }
    }

    fn create_offer(&mut self, o: &SetOffer, reference: &str) -> Outcome<()> {
        self.check_reference(reference)?;
        let missing = |field| invalid("Dieses Feld ist für ein neues Angebot nötig.").at(field);
        let course = o.course_id.as_ref().ok_or_else(|| missing("course_id"))?;
        let period = o.period_id.as_ref().ok_or_else(|| missing("period_id"))?;
        let weekday = o.weekday.ok_or_else(|| missing("weekday"))?;
        let course = self.course(course)?;
        let course = self.state.input.courses[course].id.clone();
        let day = self.day(&self.period(period)?.id, weekday, "weekday")?;
        let edit = ConditionEdit {
            set: &o.conditions,
            remove: &o.remove_conditions,
            remove_attributes: &o.remove_attribute_conditions,
            prefix: String::new(),
        };
        let mut conditions = vec![];
        edit.apply(&mut conditions)?;
        let variant = o.variant.as_deref().unwrap_or("").trim().to_owned();
        let id = self.add_offer(day, &course, variant, conditions)?;
        self.assign(Kind::Offer, reference, id);
        Ok(())
    }

    fn update_offer(&mut self, o: &SetOffer, id: &str) -> Outcome<()> {
        let id = self.id(Kind::Offer, id)?;
        let input = &self.state.input;
        let position = input.offers.iter().position(|o| o.id == id);
        let position = position.ok_or_else(|| absent("Kursangebot", "offer_id", &id))?;
        let offer = input.offers[position].clone();
        let day = input.days.iter().find(|d| d.id == offer.day_id);
        let period = day.map_or(String::new(), |d| d.period_id.clone());
        if let Some(course) = &o.course_id
            && self.id(Kind::Course, course)? != offer.course_id
        {
            let message = "Der Kurs eines Angebots steht fest; für einen anderen Kurs ist ein neues Angebot nötig.";
            return Err(invalid(message).at("course_id").into());
        }
        if let Some(wanted) = &o.period_id
            && self.id(Kind::Period, wanted)? != period
        {
            let message = "Angebote können nur innerhalb ihrer Periode verschoben werden.";
            return Err(invalid(message).at("period_id").into());
        }
        let weekday = o
            .weekday
            .map(|weekday| self.day(&period, weekday, "weekday"));
        let day = weekday.transpose()?.unwrap_or(offer.day_id);
        let edit = ConditionEdit {
            set: &o.conditions,
            remove: &o.remove_conditions,
            remove_attributes: &o.remove_attribute_conditions,
            prefix: String::new(),
        };
        let input = &mut self.state.input;
        let conditions = input.restrictions.iter().filter(|r| r.offer_id == id);
        let mut conditions: Vec<_> = conditions.map(|r| r.condition.clone()).collect();
        let before = conditions.clone();
        edit.apply(&mut conditions)?;
        if conditions != before {
            input.restrictions.retain(|r| r.offer_id != id);
            add_conditions(input, &id, conditions);
        }
        // Wishes belong to a day and do not move with the offer; see `State::drop_wishes`.
        let offer = &mut input.offers[position];
        offer.day_id = day;
        if let Some(variant) = &o.variant {
            offer.variant = variant.trim().into();
        }
        Ok(())
    }

    fn delete_offer(&mut self, o: &DeleteOffer) -> Outcome<()> {
        let id = self.id(Kind::Offer, &o.offer_id)?;
        let input = &mut self.state.input;
        if !input.offers.iter().any(|o| o.id == id) {
            return Err(absent("Kursangebot", "offer_id", &id).into());
        }
        remove_offers(input, |offer| offer.id == id);
        Ok(())
    }

    fn set_wishes(&mut self, o: &SetWishes) -> Outcome<()> {
        let period = self.period(&o.period_id)?.id.clone();
        let position = self.student(&o.student_id)?;
        let student = self.state.input.students[position].id.clone();
        let day = self.day(&period, o.weekday, "weekday")?;
        let offers = o.offer_ids.iter().map(|id| self.id(Kind::Offer, id));
        let offers = offers.collect::<Outcome<Vec<_>>>()?;
        let input = &self.state.input;
        let rules = WishRules::new(input);
        let mut wishes = vec![];
        for (offer, priority) in offers.iter().zip(1..) {
            let wish = Wish {
                student_id: student.clone(),
                day_id: day.clone(),
                priority,
                offer_id: offer.clone(),
            };
            let mut reason = rules.reason(&wish);
            if offers[..wishes.len()].contains(offer) {
                reason = "Angebot steht mehrfach in der Liste".into();
            }
            if !reason.is_empty() {
                let named = &o.offer_ids[wishes.len()];
                let problem = unusable_wishes(&format!("{named:?}: {reason}."));
                return Err(problem.about("offer_id", named).into());
            }
            wishes.push(wish);
        }
        let here = |w: &Wish| w.student_id == student && w.day_id == day;
        let key = (student.clone(), day.clone());
        let previous = self.state.lists.get(&key);
        let mut replaced = previous.map_or(HashSet::new(), |list| list.replaced.clone());
        let current: Vec<_> = input.wishes.iter().filter(|w| here(w)).collect();
        let moved_up = closed_gaps(&rules, &self.expected.input, &current);
        let usable = match &moved_up {
            Some(wishes) => wishes.iter().collect(),
            None => current.clone(),
        };
        let usable = usable.into_iter().filter(|w| rules.reason(w).is_empty());
        let usable: HashSet<_> = usable.map(|w| &w.offer_id).collect();
        for wish in current {
            // A wish that an earlier operation made unusable is lost in any case.
            if usable.contains(&wish.offer_id) {
                replaced.insert(wish.offer_id.clone());
            } else {
                replaced.remove(&wish.offer_id);
            }
        }
        replaced.retain(|offer| !offers.contains(offer));
        let list = List {
            operation: self.index,
            offers,
            replaced,
        };
        self.state.input.wishes.retain(|w| !here(w));
        self.state.input.wishes.extend(wishes);
        self.state.lists.insert(key, list);
        Ok(())
    }

    /// Call before removing records of students or periods with runs.
    fn withdraw_students(&mut self) {
        let referenced = self.state.referenced_students(self.expected);
        self.state.withdrawn_students.extend(referenced);
    }
}

impl State {
    /// Students with data for a school year or in the evidence of a remaining run.
    fn referenced_students(&self, expected: &Snapshot) -> HashSet<String> {
        let runs = expected.allocation_runs.iter();
        let runs = runs.filter(|r| self.input.periods.iter().any(|p| p.id == r.period_id));
        let blocks = delete_blocks(&self.input.student_years, runs).into_keys();
        blocks.map(str::to_owned).collect()
    }

    /// Wishes end with the participation or when their offer moves to another day. Only the state
    /// after the last operation counts, because a later one can revoke that.
    fn drop_wishes(&mut self) {
        let input = &mut self.input;
        let periods = input.days.iter().map(|d| (&d.id, &d.period_id));
        let periods: HashMap<_, _> = periods.collect();
        let days: HashMap<_, _> = input.offers.iter().map(|o| (&o.id, &o.day_id)).collect();
        let participations = input.participations.iter();
        let participations: HashSet<_> = participations
            .map(|p| (&p.period_id, &p.student_id))
            .collect();
        input.wishes.retain(|w| {
            let period = periods.get(&w.day_id);
            days.get(&w.offer_id) == Some(&&w.day_id)
                && period.is_some_and(|period| participations.contains(&(*period, &w.student_id)))
        });
    }

    /// A stored wish the student could still have was replaced and not lost, even if it was
    /// unusable for a while when its list was set. Its priority does not matter, because it would
    /// have moved up.
    fn excuse_replaced(&mut self, expected: &Dataset) {
        if self.lists.is_empty() {
            return;
        }
        let rules = WishRules::new(&self.input);
        for wish in &expected.wishes {
            let list = (wish.student_id.clone(), wish.day_id.clone());
            if let Some(list) = self.lists.get_mut(&list)
                && rules.reason(&first(wish)).is_empty()
            {
                list.replaced.insert(wish.offer_id.clone());
            }
        }
    }

    /// Fewer wishes per day must not cost a wish that moves up because others are gone.
    fn close_gaps(&mut self, expected: &Dataset) {
        let rules = WishRules::new(&self.input);
        let mut lists = BTreeMap::<_, Vec<_>>::new();
        for wish in &self.input.wishes {
            let list = (wish.student_id.as_str(), wish.day_id.as_str());
            lists.entry(list).or_default().push(wish);
        }
        let mut changed = HashMap::new();
        for ((student, day), wishes) in lists {
            if let Some(wishes) = closed_gaps(&rules, expected, &wishes) {
                changed.insert((student.to_owned(), day.to_owned()), wishes);
            }
        }
        if changed.is_empty() {
            return;
        }
        (self.input.wishes)
            .retain(|w| !changed.contains_key(&(w.student_id.clone(), w.day_id.clone())));
        self.input.wishes.extend(changed.into_values().flatten());
    }

    /// Delete what the operations left without any purpose. Doing so only now means that their
    /// order does not matter. What was unused before stays.
    fn finish(mut self, expected: &Snapshot) -> Applied {
        self.drop_wishes();
        self.excuse_replaced(&expected.input);
        self.close_gaps(&expected.input);
        if !self.withdrawn_students.is_empty() {
            let referenced = self.referenced_students(expected);
            let gone = |id: &str| self.withdrawn_students.contains(id) && !referenced.contains(id);
            self.input.students.retain(|s| !gone(&s.id));
        }
        let offered: HashSet<_> = self.input.offers.iter().map(|o| &o.course_id).collect();
        let gone = |id: &String| self.withdrawn_courses.contains(id) && !offered.contains(id);
        self.input.courses.retain(|c| !gone(&c.id));
        // Aliases only record further import IDs of the course, among them its own.
        self.input.course_aliases.retain(|a| !gone(&a.course_id));
        let Self {
            input,
            mut created,
            lists,
            takeovers,
            ..
        } = self;
        created.retain(|_, (kind, id)| match kind {
            Kind::Student => input.students.iter().any(|s| s.id == *id),
            Kind::Period => input.periods.iter().any(|p| p.id == *id),
            Kind::Course => input.courses.iter().any(|c| c.id == *id),
            Kind::Offer => input.offers.iter().any(|o| o.id == *id),
        });
        let created = created.into_iter().map(|(name, (_, id))| (name, id));
        let created = created.collect();
        Applied {
            input,
            created,
            lists,
            takeovers,
        }
    }
}

fn first(wish: &Wish) -> Wish {
    Wish {
        priority: 1,
        ..wish.clone()
    }
}

/// The wishes of one list without unusable ones and gaps, if a wish exceeds the limit only
/// because of them. The stored list itself stays as it is.
fn closed_gaps(rules: &WishRules, expected: &Dataset, list: &[&Wish]) -> Option<Vec<Wish>> {
    let eligible = |wish: &&&Wish| rules.reason(&first(wish)).is_empty();
    let beyond = |wish: &&Wish| !rules.reason(wish).is_empty() && eligible(&wish);
    if !list.iter().any(beyond) {
        return None;
    }
    let mut kept: Vec<_> = list.iter().filter(eligible).collect();
    let here = |w: &&Wish| w.student_id == list[0].student_id && w.day_id == list[0].day_id;
    let gone = |w: &Wish| !kept.iter().any(|k| k.offer_id == w.offer_id);
    if kept.len() == list.len() && !expected.wishes.iter().filter(here).any(gone) {
        return None;
    }
    kept.sort_by_key(|w| w.priority);
    let wishes = kept.into_iter().zip(1..).map(|(wish, priority)| Wish {
        priority,
        ..(**wish).clone()
    });
    Some(wishes.collect())
}

fn course_exists() -> OperationProblem {
    invalid("Diesen Kurs gibt es schon.").at("name")
}

fn repeated(field: String) -> OperationProblem {
    invalid("Dieser Eintrag kommt mehrfach vor.").at(field)
}

fn required(text: &str, field: &str, message: &str) -> Outcome<String> {
    match text.trim() {
        "" => Err(invalid(message).at(field).into()),
        text => Ok(text.into()),
    }
}

fn check_grade(grade: i64, field: String) -> Outcome<i64> {
    if model::valid_grade(grade) {
        return Ok(grade);
    }
    Err(invalid("Klassenstufen von 1 bis 10 eingeben.")
        .at(field)
        .into())
}

/// Without new scores, the known ones are fitted to the number of wishes.
fn set_scores(period: &mut Period, max_wishes: Option<i64>, scores: Option<&Vec<Score>>) {
    period.max_wishes = max_wishes.unwrap_or(period.max_wishes);
    period.scores = match scores {
        Some(scores) => scores.clone(),
        None => scores_for(period.max_wishes, &period.scores),
    };
}

fn edit_attributes(
    attributes: &mut Attributes,
    set: &Attributes,
    remove: &[String],
    prefix: &str,
) -> Outcome<()> {
    for name in remove {
        let field = format!("{prefix}remove_attributes");
        if set.contains_key(name) {
            let message = format!("Merkmal {name:?} soll zugleich gesetzt und entfernt werden.");
            return Err(invalid(&message).at(field).into());
        }
        if attributes.remove(name).is_none() {
            return Err(absent(&format!("Merkmal {name:?}"), field, "").into());
        }
    }
    check_attributes(set, prefix)?;
    attributes.extend(set.clone());
    Ok(())
}

fn check_attributes(set: &Attributes, prefix: &str) -> Outcome<()> {
    match set.iter().find(|(_, value)| !is_storable(value)) {
        Some((name, _)) => {
            let message = format!("Merkmal {name:?} ist zu tief verschachtelt.");
            Err(invalid(&message)
                .at(format!("{prefix}set_attributes"))
                .into())
        }
        None => Ok(()),
    }
}

fn check_condition(condition: &Condition, field: String) -> Outcome<()> {
    if let Condition::Attribute { attribute, value } = condition
        && !is_storable(value)
    {
        let message = format!("Merkmal {attribute:?} ist zu tief verschachtelt.");
        return Err(invalid(&message).at(field).into());
    }
    match model::condition_issue(condition) {
        Some(issue) => Err(invalid(issue).at(field).into()),
        None => Ok(()),
    }
}

struct ConditionEdit<'a> {
    set: &'a Conditions,
    remove: &'a [ConditionKind],
    remove_attributes: &'a [String],
    /// Path of the operation field that contains these.
    prefix: String,
}

impl ConditionEdit<'_> {
    /// Conditions that keep their meaning stay exactly as they are, so that results remain valid.
    fn apply(&self, conditions: &mut Vec<Condition>) -> Outcome<()> {
        let kinds = self.remove.iter().map(|kind| {
            let name = match kind {
                ConditionKind::MaxParticipants => "max_participants",
                ConditionKind::Grades => "grades",
                ConditionKind::Genders => "genders",
            };
            ("remove_conditions", (name, ""))
        });
        let attributes = self.remove_attributes.iter();
        let attributes = attributes.map(|a| ("remove_attribute_conditions", ("attribute", &**a)));
        let mut removed = vec![];
        for (field, slot) in kinds.chain(attributes) {
            let position = conditions.iter().position(|c| c.slot() == slot);
            let position = position
                .ok_or_else(|| absent("Bedingung", format!("{}{field}", self.prefix), ""))?;
            conditions.remove(position);
            removed.push((field, slot));
        }
        for (field, condition) in self.set.list() {
            check_condition(&condition, format!("{}{field}", self.prefix))?;
            if let Some((field, _)) = removed.iter().find(|(_, slot)| *slot == condition.slot()) {
                let message = "Eine Bedingung soll zugleich gesetzt und entfernt werden.";
                return Err(invalid(message)
                    .at(format!("{}{field}", self.prefix))
                    .into());
            }
            match conditions.iter_mut().find(|c| c.slot() == condition.slot()) {
                Some(known) if known.same(&condition) => {}
                Some(known) => *known = condition,
                None => conditions.push(condition),
            }
        }
        Ok(())
    }
}

impl Conditions {
    fn list(&self) -> Vec<(&'static str, Condition)> {
        let mut list = vec![];
        if let Some(value) = self.max_participants {
            let condition = Condition::MaxParticipants { value };
            list.push(("conditions.max_participants", condition));
        }
        if let Some(mut value) = self.grades.clone() {
            value.sort_unstable();
            list.push(("conditions.grades", Condition::Grades { value }));
        }
        if let Some(value) = self.genders.clone() {
            list.push(("conditions.genders", Condition::Genders { value }));
        }
        for (name, value) in &self.attributes {
            let (attribute, value) = (name.clone(), value.clone());
            let condition = Condition::Attribute { attribute, value };
            list.push(("conditions.attributes", condition));
        }
        list
    }
}

fn add_conditions(input: &mut Dataset, offer: &str, conditions: Vec<Condition>) {
    let conditions = conditions.into_iter().map(|condition| Restriction {
        offer_id: offer.into(),
        condition,
    });
    input.restrictions.extend(conditions);
}

fn days_of<'a>(input: &'a Dataset, period: &str) -> HashSet<&'a str> {
    let days = input.days.iter().filter(|d| d.period_id == period);
    days.map(|d| d.id.as_str()).collect()
}

fn offered(input: &Dataset, course: &str, period: &str) -> bool {
    let days = days_of(input, period);
    (input.offers.iter()).any(|o| o.course_id == course && days.contains(o.day_id.as_str()))
}

fn remove_periods(input: &mut Dataset, ids: &[String]) {
    input.periods.retain(|p| !ids.contains(&p.id));
    (input.participations).retain(|p| !ids.contains(&p.period_id));
    remove_days(input, |d| ids.contains(&d.period_id));
}

fn remove_days(input: &mut Dataset, gone: impl Fn(&Day) -> bool) {
    let days = input.days.iter().filter(|d| gone(d));
    let days: HashSet<_> = days.map(|d| d.id.clone()).collect();
    input.days.retain(|d| !days.contains(&d.id));
    remove_offers(input, |o| days.contains(&o.day_id));
}

/// The conditions and wishes of an offer never outlive it.
fn remove_offers(input: &mut Dataset, gone: impl Fn(&Offer) -> bool) {
    let offers = input.offers.iter().filter(|o| gone(o));
    let offers: HashSet<_> = offers.map(|o| o.id.clone()).collect();
    input.offers.retain(|o| !offers.contains(&o.id));
    (input.restrictions).retain(|r| !offers.contains(&r.offer_id));
    input.wishes.retain(|w| !offers.contains(&w.offer_id));
}

/// The wishes stay until [`State::drop_wishes`].
fn end_participation(input: &mut Dataset, period: &str, student: &str) {
    (input.participations).retain(|p| p.period_id != period || p.student_id != student);
}
