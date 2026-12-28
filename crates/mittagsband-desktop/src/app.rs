//! Adapter zwischen Oberfläche und Anwendungskern. Alle Regeln prüft der Kern.
use crate::{
    demo, logging,
    planning::{form_error, provisional_id},
    view,
};
use anyhow::Result;
use mittagsband_core::{
    application::{self, AttributeChanges, Current, Error, Operation, Service},
    config::{self, Theme},
    context::Context,
    domain::Attributes,
    model::{Dataset, Student, StudentStatus, StudentYear},
    optimization::{Backend, Highs},
    store::Snapshot,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError},
    time::{Duration, Instant},
};

/// Zeitbudget einer Verteilung mit Beispieldaten in Sekunden.
const EXAMPLE_BUDGET: i64 = 60;

/// Herkunft der Daten. Die Testberechnung ist nur für Beispieldaten erlaubt.
enum Source {
    Own,
    Examples {
        /// Künstliche Dauer der Testberechnung, damit Abbrechen erprobt werden kann.
        pause: Duration,
    },
}

pub struct App {
    pub service: Service,
    source: Source,
    /// Fehlt, solange keine Planung geöffnet ist.
    snapshot: Mutex<Option<Arc<Snapshot>>>,
    /// Stand eines anderen Programms, bis die Oberfläche ihn zeigt.
    found: Mutex<Option<Found>>,
    /// Änderungen laufen nacheinander; Lesen wartet nicht auf sie.
    pub writing: Mutex<()>,
    job: Mutex<Option<Context>>,
    /// Geprüfte Sicherung bis zur Entscheidung des Benutzers.
    pub pending: Mutex<Option<crate::backup::Pending>>,
    /// Gezeigte Einrichtung eines Agenten bis zur Entscheidung des Benutzers.
    pub agent_plan: Mutex<Option<mittagsband_core::agents::Plan>>,
}

struct Found {
    id: String,
    /// Stand, mit dem verglichen wurde.
    shown: Option<Arc<Snapshot>>,
    stored: Arc<Snapshot>,
}

/// Von einem anderen Programm geänderter Stand; gilt erst nach [`App::adopt_stored`].
#[derive(Debug, Serialize)]
pub struct Change {
    pub id: String,
    pub file: String,
    pub view: view::View,
}

#[derive(Debug, Serialize)]
pub struct Start {
    pub examples: bool,
    /// Gewählte Darstellung.
    pub theme: Theme,
    pub file: String,
    /// Fehlt beim ersten Start und wenn die Planung nicht lesbar ist.
    pub view: Option<view::View>,
    pub error: Option<Error>,
    /// Die Planung ist beschädigt; eine Sicherung kann an ihre Stelle treten.
    pub damaged: bool,
}

#[derive(Debug, Deserialize)]
pub struct StudentInput {
    pub id: Option<String>,
    pub first: String,
    pub last: String,
    pub gender: String,
    pub grade: i64,
    /// Stammgruppe; leer, wenn der Schüler keine hat.
    pub group: String,
    pub status: StudentStatus,
    /// Fehlt beim Wiederaufnehmen: vorhandene Merkmale bleiben, wie sie sind.
    pub marks: Option<Vec<String>>,
    pub period: String,
    pub participates: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Saved(Box<view::View>),
    /// Nichts gespeichert: Diese Daten gingen verloren.
    Confirm(Losses),
}

#[derive(Debug, Serialize)]
pub struct Losses {
    pub wishes: usize,
    pub offers: usize,
    pub allocations: usize,
    /// Schüler, die ganz gelöscht würden.
    pub students: usize,
    /// Kurse, die ganz gelöscht würden, samt Leitung.
    pub courses: usize,
    /// Periodenmittel, die spätere Verteilungen ausgleichen.
    pub means: usize,
    /// Perioden, deren Verteilung danach als veraltet gilt.
    pub stale: Vec<String>,
}

/// Wann vor dem Speichern nachgefragt wird.
#[derive(Clone, Copy, PartialEq)]
pub enum Ask {
    Never,
    OnLoss,
    Always,
}

impl Ask {
    pub fn unless(confirmed: bool, ask: Self) -> Self {
        if confirmed { Self::Never } else { ask }
    }
}

#[derive(Debug, Serialize)]
pub struct WishOption {
    pub offer: String,
    pub eligible: bool,
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl App {
    /// Dauerhafte Planung. Legt noch nichts an und liest noch nichts.
    pub fn own(directory: &Path) -> Self {
        Self::new(Service::new(directory, None), Source::Own, None)
    }

    /// Erfundene Daten in einem Ordner, den der Aufrufer wieder löscht.
    pub fn examples(directory: &Path, students: usize, pause: Duration) -> Result<Self> {
        let ctx = Context::background();
        let service = Service::new(directory, None);
        service.init(&ctx)?;
        let snapshot = demo::fill(&ctx, &service, students)?;
        Ok(Self::new(
            service,
            Source::Examples { pause },
            Some(Arc::new(snapshot)),
        ))
    }

    fn new(service: Service, source: Source, snapshot: Option<Arc<Snapshot>>) -> Self {
        Self {
            service,
            source,
            snapshot: Mutex::new(snapshot),
            found: Mutex::new(None),
            writing: Mutex::new(()),
            job: Mutex::new(None),
            pending: Mutex::new(None),
            agent_plan: Mutex::new(None),
        }
    }

    /// Gespeicherte Planung öffnen. Eine fehlende Datei wird nicht angelegt.
    pub fn start(&self) -> Start {
        let mut damaged = false;
        let started = Instant::now();
        let (view, error) = match self.open() {
            Ok(view) => (view, None),
            Err(error) => {
                eprintln!("{error:#}");
                logging::failure("open", started, &error);
                self.clear();
                // Genauer hinsehen: Nur bei einer Beschädigung hilft eine Sicherung.
                let ctx = Context::background().with_timeout(Duration::from_secs(60));
                let error = match self.service.inspect(&ctx) {
                    Err(reason) => {
                        logging::failure("inspect", started, &reason);
                        reason
                    }
                    Ok(current) => {
                        damaged = matches!(current, Current::Unreadable(_));
                        error
                    }
                };
                (None, Some(application::describe(&error)))
            }
        };
        let file = self.service.active_path();
        Start {
            examples: self.is_example(),
            theme: self.theme(),
            file: file
                .unwrap_or_else(|_| self.service.db_path.clone())
                .display()
                .to_string(),
            view,
            error,
            damaged,
        }
    }

    fn open(&self) -> Result<Option<view::View>> {
        if !self.service.has_database()? {
            self.clear();
            return Ok(None);
        }
        self.reload().map(Some)
    }

    /// Leere Planung anlegen, nachdem der Benutzer zugestimmt hat. Danach lädt die Oberfläche
    /// neu; ein Fehler dabei heißt nicht, dass nichts angelegt ist.
    pub fn create(&self) -> Result<()> {
        logging::allow();
        let _writing = lock(&self.writing);
        self.service.init(&Context::background())?;
        Ok(())
    }

    pub fn theme(&self) -> Theme {
        config::theme(&self.service.directory)
    }

    /// Eigene Einstellung ohne Planung: Vor dem ersten Anlegen entsteht dabei nur `config.toml`.
    pub fn save_theme(&self, theme: Theme) -> Result<()> {
        config::save_theme(&self.service.directory, theme).map_err(|cause| {
            let file = self.service.directory.join(config::FILE);
            let message = format!(
                "Die Darstellung gilt nur, bis Sie Mittagsband schließen. Sie ließ sich nicht speichern in {}.",
                file.display()
            );
            cause.context(Error::new("settings_not_saved", &message))
        })
    }

    fn backend(&self) -> Box<dyn Backend> {
        match self.source {
            Source::Own => Box::new(Highs),
            Source::Examples { pause } => Box::new(demo::TestSolver { pause }),
        }
    }

    fn budget(&self) -> Result<i64> {
        Ok(match self.source {
            Source::Own => {
                let config = self.service.configuration().map_err(|cause| {
                    let file = self.service.directory.join(config::FILE);
                    let message = format!("Die Einstellungen in {} sind ungültig.", file.display());
                    cause.context(Error::new("invalid", &message))
                })?;
                config.time_budget_seconds
            }
            Source::Examples { .. } => EXAMPLE_BUDGET,
        })
    }

    pub fn current(&self) -> Result<Arc<Snapshot>> {
        lock(&self.snapshot)
            .clone()
            .ok_or_else(|| Error::new("not_initialized", "Es ist keine Planung geöffnet.").into())
    }

    pub fn is_example(&self) -> bool {
        matches!(self.source, Source::Examples { .. })
    }

    pub fn replace(&self, next: Snapshot) -> view::View {
        let view = view::build(&next);
        *lock(&self.snapshot) = Some(Arc::new(next));
        view
    }

    /// Was nicht mehr lesbar ist, darf nicht als jetziger Stand gelten.
    pub fn clear(&self) {
        *lock(&self.snapshot) = None;
    }

    #[cfg(test)]
    pub fn view(&self) -> view::View {
        view::build(&self.current().unwrap())
    }

    #[cfg(test)]
    pub fn snapshot_input(&self) -> mittagsband_core::model::Dataset {
        self.current().unwrap().input.clone()
    }

    /// Den gespeicherten Stand neu lesen, etwa nach einem Konflikt.
    pub fn reload(&self) -> Result<view::View> {
        let _writing = lock(&self.writing);
        Ok(self.replace(self.service.snapshot(&Context::background())?))
    }

    /// Nachsehen, ob ein anderes Programm die Planung geändert hat. Der gezeigte Stand gilt weiter:
    /// Öffnet der Benutzer inzwischen ein Formular, beruht es auf ihm, und sein Speichern muss
    /// weiterhin als Konflikt auffallen.
    pub fn check_stored(&self) -> Result<Option<Change>> {
        lock(&self.found).take();
        let ctx = Context::background().with_timeout(Duration::from_secs(5));
        let shown = lock(&self.snapshot).clone();
        let Some(stored) = self.service.changed_since(&ctx, shown.as_deref())? else {
            return Ok(None);
        };
        let change = Change {
            id: application::new_id()?,
            file: self.service.active_path()?.display().to_string(),
            view: view::build(&stored),
        };
        *lock(&self.found) = Some(Found {
            id: change.id.clone(),
            shown,
            stored: Arc::new(stored),
        });
        Ok(Some(change))
    }

    /// Die Oberfläche zeigt den gefundenen Stand; ab jetzt beruhen Änderungen auf ihm.
    pub fn adopt_stored(&self, id: &str) -> Result<()> {
        let _writing = lock(&self.writing);
        let found = lock(&self.found).take_if(|found| found.id == id);
        let mut snapshot = lock(&self.snapshot);
        let current = |found: &Found| match (&found.shown, &*snapshot) {
            (Some(shown), Some(current)) => Arc::ptr_eq(shown, current),
            (shown, current) => shown.is_none() && current.is_none(),
        };
        let found = found.filter(current).ok_or_else(|| {
            Error::new(
                "conflict",
                "Der Stand hat sich inzwischen noch einmal geändert.",
            )
        })?;
        logging::allow();
        *snapshot = Some(found.stored);
        Ok(())
    }

    pub fn save_student(&self, input: StudentInput, confirmed: bool) -> Result<Reply> {
        self.operate(Ask::unless(confirmed, Ask::OnLoss), |_, old| {
            student_operations(&old.input, &input)
        })
    }

    pub fn set_participation(
        &self,
        period: &str,
        student: &str,
        included: bool,
        confirmed: bool,
    ) -> Result<Reply> {
        self.operate(Ask::unless(confirmed, Ask::OnLoss), |_, _| {
            let operation = application::SetParticipation {
                student_id: student.into(),
                period_id: period.into(),
                participates: included,
            };
            Ok(vec![operation.into()])
        })
    }

    pub fn set_wishes(
        &self,
        period: &str,
        student: &str,
        weekday: i64,
        offers: Vec<String>,
    ) -> Result<Reply> {
        // Der Benutzer ändert den Wunsch selbst, daher keine Rückfrage zum alten Wunsch.
        self.operate(Ask::Never, |_, _| {
            let operation = application::SetWishes {
                student_id: student.into(),
                period_id: period.into(),
                weekday,
                offer_ids: offers,
            };
            Ok(vec![operation.into()])
        })
    }

    pub fn wish_options(
        &self,
        period: &str,
        student: &str,
    ) -> Result<BTreeMap<i64, Vec<WishOption>>> {
        let ctx = Context::background();
        let snapshot = self.current()?;
        let options = |day: &mittagsband_core::domain::Day| {
            let choices = self
                .service
                .wish_choices(&ctx, &snapshot, student, &day.id)?
                .choices;
            let options = choices.into_iter().map(|c| WishOption {
                offer: c.offer_id,
                eligible: c.eligible,
            });
            Ok((day.weekday, options.collect()))
        };
        // Der Kern prüft je Tag den ganzen Bestand, daher die Tage gleichzeitig abfragen.
        std::thread::scope(|scope| {
            let days = snapshot.input.days.iter();
            let running: Vec<_> = days
                .filter(|d| d.period_id == period)
                .map(|day| scope.spawn(|| options(day)))
                .collect();
            running
                .into_iter()
                .map(|day| day.join().map_err(|_| anyhow::anyhow!("Abfrage beendet"))?)
                .collect()
        })
    }

    pub fn allocate(&self, period: &str) -> Result<view::View> {
        self.exclusively(|ctx| self.calculate(ctx, period))
    }

    /// Langer Vorgang, den `cancel` abbricht. Es läuft immer nur einer.
    pub fn exclusively<T>(&self, work: impl FnOnce(&Context) -> Result<T>) -> Result<T> {
        let ctx = Context::background();
        {
            let mut job = lock(&self.job);
            if job.is_some() {
                return Err(Error::new("busy", "Es läuft bereits ein anderer Vorgang.").into());
            }
            *job = Some(ctx.clone());
        }
        let result = work(&ctx);
        *lock(&self.job) = None;
        result
    }

    fn calculate(&self, ctx: &Context, period: &str) -> Result<view::View> {
        let (backend, budget) = (self.backend(), self.budget()?);
        // Die Oberfläche bleibt lesbar: Während der Berechnung ist kein Stand gesperrt.
        let expected = self.current()?;
        // Bereits entfernte Schüler verschwinden mit dem alten Laufnachweis; die Ansicht nennt sie.
        let leftover = expected.students_only_in_run(period);
        let next = self
            .service
            .allocate_deleting(ctx, &expected, period, budget, &*backend, &leftover)?;
        Ok(self.replace(next))
    }

    pub fn cancel(&self) {
        if let Some(ctx) = &*lock(&self.job) {
            ctx.cancel();
        }
    }

    /// Beim Beenden: abbrechen und dem Solver Zeit zum Aufhören geben. Eine angefangene
    /// Sicherung darf länger dauern, etwa auf einem langsamen USB-Stick, und ein KI-Agent bekommt
    /// 30 Sekunden, um seinen bisherigen Eintrag wiederherzustellen.
    pub fn shut_down(&self) {
        let wait = |seconds, busy: &dyn Fn() -> bool| {
            let end = Instant::now() + Duration::from_secs(seconds);
            while busy() && Instant::now() < end {
                // Immer wieder: Der Vorgang hat sich vielleicht gerade erst angemeldet.
                self.cancel();
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        wait(3, &|| self.is_busy());
        wait(40, &|| self.is_writing());
    }

    /// Ob eine Verteilung läuft; erst dann lässt sie sich abbrechen.
    pub fn is_busy(&self) -> bool {
        lock(&self.job).is_some()
    }
    fn is_writing(&self) -> bool {
        matches!(self.writing.try_lock(), Err(TryLockError::WouldBlock))
    }

    /// Operationen des Kerns zum jetzigen Stand prüfen und nach Bedarf erst nachfragen.
    pub fn operate(
        &self,
        ask: Ask,
        operations: impl FnOnce(&Context, &Arc<Snapshot>) -> Result<Vec<Operation>>,
    ) -> Result<Reply> {
        let ctx = Context::background().with_timeout(Duration::from_secs(20));
        let _writing = lock(&self.writing);
        let snapshot = self.current()?;
        let review = operations(&ctx, &snapshot)
            .and_then(|list| self.service.prepare_operations(&ctx, &snapshot, &list))
            .map_err(form_error)?
            .into_review();
        let effects = review.effects();
        let losses = Losses {
            wishes: effects.removed_wishes.len(),
            offers: effects.deleted_offers.len(),
            allocations: effects.removed_allocations.len(),
            students: effects.deleted_students.len(),
            courses: effects.deleted_courses.len(),
            means: effects.removed_period_results.len(),
            stale: effects.stale_periods.clone(),
        };
        let lossy = losses.wishes
            + losses.offers
            + losses.allocations
            + losses.students
            + losses.courses
            + losses.means
            > 0;
        if ask == Ask::Always || ask == Ask::OnLoss && lossy {
            return Ok(Reply::Confirm(losses));
        }
        let next = self.service.commit(&ctx, &review)?;
        Ok(Reply::Saved(Box::new(self.replace(next))))
    }
}

/// Das Formular nennt immer alle Angaben eines Schülers in einem Schuljahr und seine Teilnahme an
/// einer Periode.
fn student_operations(old: &Dataset, input: &StudentInput) -> Result<Vec<Operation>> {
    let period = old.periods.iter().find(|p| p.id == input.period);
    let start_year = period
        .ok_or_else(|| Error::new("not_found", "Periode nicht gefunden."))?
        .start_year;
    let student = old
        .students
        .iter()
        .find(|s| Some(&s.id) == input.id.as_ref());
    let year = student.and_then(|s| {
        let mut years = old.student_years.iter();
        years.find(|y| y.student_id == s.id && y.start_year == start_year)
    });
    let changes = match (&input.marks, student.zip(year)) {
        (None, _) => AttributeChanges::default(),
        (Some(marks), Some((student, year)))
            if only_regrouped(old, input, marks, student, year) =>
        {
            AttributeChanges::default()
        }
        (Some(marks), _) => {
            let none = Attributes::new();
            let permanent = student.map_or(&none, |s| &s.attributes);
            application::mark_changes(old, permanent, year.map_or(&none, |y| &y.attributes), marks)
        }
    };
    let (first_name, last_name) = (input.first.clone(), input.last.clone());
    let gender = input.gender.clone();
    let reference = provisional_id()?;
    let (id, student): (_, Operation) = match &input.id {
        Some(id) => (
            id.clone(),
            application::UpdateStudent {
                student_id: id.clone(),
                first_name: Some(first_name),
                last_name: Some(last_name),
                gender: Some(gender),
                ..Default::default()
            }
            .into(),
        ),
        None => (
            reference.clone(),
            application::CreateStudent {
                reference,
                first_name,
                last_name,
                gender,
                ..Default::default()
            }
            .into(),
        ),
    };
    let year = application::SetStudentYear {
        student_id: id.clone(),
        start_year,
        grade: Some(input.grade),
        home_group: Some(input.group.clone()),
        status: Some(input.status),
        set_attributes: changes.set,
        remove_attributes: changes.remove,
    };
    let participation = application::SetParticipation {
        student_id: id,
        period_id: input.period.clone(),
        participates: input.participates,
    };
    Ok(vec![student, year.into(), participation.into()])
}

/// Ein verlangtes Nein nachzutragen, ließe Verteilungen veralten. Wer nur die Stammgruppe
/// wechselt, rechnet damit nicht.
fn only_regrouped(
    old: &Dataset,
    input: &StudentInput,
    marks: &[String],
    student: &Student,
    year: &StudentYear,
) -> bool {
    let present = (old.participations.iter())
        .any(|p| p.period_id == input.period && p.student_id == student.id);
    let known = application::known_marks(old);
    let known = known
        .iter()
        .filter(|m| application::has_mark(student, year, m));
    // Auch eine Eingabe, die sich nur im Leerraum unterscheidet, galt der Stammgruppe.
    year.home_group != input.group
        && present == input.participates
        && student.first_name == input.first.trim()
        && student.last_name == input.last.trim()
        && student.gender == input.gender
        && (year.grade, year.status) == (input.grade, input.status)
        && known.collect::<BTreeSet<_>>() == marks.iter().collect::<BTreeSet<_>>()
}
