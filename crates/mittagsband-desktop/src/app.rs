//! Adapter zwischen Oberfläche und Anwendungskern. Alle Regeln prüft der Kern.
use crate::{demo, logging, view};
use anyhow::Result;
use mittagsband_core::{
    application::{self, Current, Error, LocalBackend, Review, Service},
    context::Context,
    domain::JsonValue,
    model::{
        Condition, Dataset, Participation, Student, StudentStatus, StudentYear, Wish,
        normalize_home_group,
    },
    optimization::Backend,
    solver::{self, Provider},
    store::Snapshot,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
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
    /// Änderungen laufen nacheinander; Lesen wartet nicht auf sie.
    pub writing: Mutex<()>,
    job: Mutex<Option<Context>>,
    /// Ausdrücklich angegebener Solver; hat Vorrang vor Einstellungen und Installation.
    solver: Option<PathBuf>,
    /// Lädt HiGHS in den Datenordner. Tests ersetzen das, damit sie nie ins Netz gehen.
    pub installer: Installer,
    /// Geprüfte Sicherung bis zur Entscheidung des Benutzers.
    pub pending: Mutex<Option<crate::backup::Pending>>,
}

/// Datenordner, Abbruch, ausdrückliche Zustimmung.
pub type Installer = Box<dyn Fn(&Path, &Context, bool) -> Result<PathBuf> + Send + Sync>;

#[derive(Debug, Serialize)]
pub struct Start {
    pub examples: bool,
    pub solver: Solver,
    pub file: String,
    /// Fehlt beim ersten Start und wenn die Planung nicht lesbar ist.
    pub view: Option<view::View>,
    pub error: Option<Error>,
    /// Die Planung ist beschädigt; eine Sicherung kann an ihre Stelle treten.
    pub damaged: bool,
}

#[derive(Debug, Serialize)]
pub struct Solver {
    pub state: SolverState,
    /// Grund, warum nicht verteilt werden kann.
    pub note: Option<String>,
    /// Fehlt, wenn eine Installation nicht helfen würde.
    pub offer: Option<Download>,
}

/// Was ein Download nach Zustimmung holt und wohin.
#[derive(Debug, Serialize)]
pub struct Download {
    pub version: &'static str,
    /// Projektseite zum Nachlesen, nicht die Adresse des Archivs.
    pub page: &'static str,
    pub directory: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SolverState {
    Ready,
    Missing,
    Damaged,
    /// Einfaches Testverfahren, nur für Beispieldaten.
    Test,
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
    pub fn own(directory: &Path, solver: Option<PathBuf>) -> Self {
        Self::new(Service::new(directory, None), Source::Own, None, solver)
    }

    /// Erfundene Daten in einem Ordner, den der Aufrufer wieder löscht.
    pub fn examples(
        directory: &Path,
        students: usize,
        solver: Option<PathBuf>,
        pause: Duration,
    ) -> Result<Self> {
        let ctx = Context::background();
        let service = Service::new(directory, None);
        service.init(&ctx)?;
        let snapshot = demo::fill(&ctx, &service, students)?;
        Ok(Self::new(
            service,
            Source::Examples { pause },
            Some(Arc::new(snapshot)),
            solver,
        ))
    }

    fn new(
        service: Service,
        source: Source,
        snapshot: Option<Arc<Snapshot>>,
        solver: Option<PathBuf>,
    ) -> Self {
        Self {
            service,
            source,
            snapshot: Mutex::new(snapshot),
            writing: Mutex::new(()),
            job: Mutex::new(None),
            solver,
            installer: Box::new(|directory, ctx, consent| {
                Provider::new(directory.into()).install(ctx, consent)
            }),
            pending: Mutex::new(None),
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
            solver: self.solver_state(),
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

    /// Leere Planung anlegen, nachdem der Benutzer zugestimmt hat.
    pub fn create(&self) -> Result<view::View> {
        logging::allow();
        {
            let _writing = lock(&self.writing);
            self.service.init(&Context::background())?;
        }
        self.reload()
    }

    pub fn solver_state(&self) -> Solver {
        let started = Instant::now();
        let state = match (self.backend(), &self.solver, &self.source) {
            (Err(error), ..) => {
                let offer = self.download_offer();
                let cause = error;
                let error = application::describe(&cause);
                // Vor der Installation ist das der normale Zustand.
                if error.code != "solver_missing" {
                    logging::failure("solver_check", started, &cause);
                }
                let (state, note) = match error.code.as_str() {
                    "solver_missing" => (SolverState::Missing, error.message),
                    "solver_damaged" => (SolverState::Damaged, error.message),
                    _ => (
                        SolverState::Missing,
                        "Die Einstellungen zu HiGHS sind ungültig.".into(),
                    ),
                };
                return Solver {
                    state,
                    note: Some(note),
                    offer,
                };
            }
            (Ok(_), None, Source::Examples { .. }) => SolverState::Test,
            (Ok(_), ..) => SolverState::Ready,
        };
        Solver {
            state,
            note: None,
            offer: None,
        }
    }

    /// Ein ausdrücklich angegebenes Programm hat Vorrang; dann hilft kein Download.
    fn download_offer(&self) -> Option<Download> {
        let config = self.service.configuration().ok()?;
        let own = matches!(self.source, Source::Own) && self.solver.is_none();
        let provider = Provider::new(self.service.directory.clone());
        let offered =
            own && config.solver_path.is_empty() && solver::manifest(&provider.platform).is_ok();
        offered.then(|| Download {
            version: solver::VERSION,
            page: crate::browser::HIGHS_PAGE,
            directory: provider.directory().display().to_string(),
        })
    }

    /// HiGHS herunterladen. Ohne Zustimmung lehnt der Kern vor jedem Netzzugriff ab.
    pub fn install_solver(&self, consent: bool) -> Result<Solver> {
        // Seit der Rückfrage kann sich etwas geändert haben, etwa durch die CLI.
        let current = self.solver_state();
        if current.offer.is_none() {
            return Ok(current);
        }
        self.exclusively(|ctx| (self.installer)(&self.service.directory, ctx, consent))?;
        Ok(self.solver_state())
    }

    fn backend(&self) -> Result<Box<dyn Backend>> {
        let path = match (&self.solver, &self.source) {
            (Some(path), _) if path.is_file() => path.clone(),
            (Some(path), _) => {
                let message = format!("Die Datei {} wurde nicht gefunden.", path.display());
                return Err(Error::new("solver_missing", &message).into());
            }
            (None, Source::Examples { pause }) => {
                return Ok(Box::new(demo::TestSolver { pause: *pause }));
            }
            (None, Source::Own) => {
                let config = self.service.configuration()?;
                application::solver_status(&self.service.directory, &config)?.ok_or_else(|| {
                    Error::new(
                        "solver_missing",
                        "Ohne dieses Programm kann Mittagsband nicht verteilen.",
                    )
                })?
            }
        };
        Ok(Box::new(LocalBackend {
            directory: self.service.directory.clone(),
            path,
        }))
    }

    fn budget(&self) -> Result<i64> {
        Ok(match self.source {
            Source::Own => self.service.configuration()?.time_budget_seconds,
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

    pub fn save_student(&self, input: StudentInput, confirmed: bool) -> Result<Reply> {
        self.change(Ask::unless(confirmed, Ask::OnLoss), |ctx, old| {
            let mut data = old.input.clone();
            let start_year = data
                .periods
                .iter()
                .find(|p| p.id == input.period)
                .ok_or_else(|| Error::new("not_found", "Periode nicht gefunden."))?
                .start_year;
            let id = match &input.id {
                Some(id) => id.clone(),
                None => application::new_id()?,
            };
            let known = data.students.iter().position(|s| s.id == id);
            if input.id.is_some() && known.is_none() {
                return Err(Error::new("not_found", "Schüler nicht gefunden.").into());
            }
            let index = known.unwrap_or_else(|| {
                data.students.push(Student {
                    id: id.clone(),
                    first_name: String::new(),
                    last_name: String::new(),
                    gender: String::new(),
                    attributes: BTreeMap::new(),
                });
                data.students.len() - 1
            });
            let student = &mut data.students[index];
            student.first_name = input.first.trim().into();
            student.last_name = input.last.trim().into();
            student.gender.clone_from(&input.gender);
            let position = data
                .student_years
                .iter()
                .position(|y| y.student_id == id && y.start_year == start_year)
                .unwrap_or_else(|| {
                    data.student_years.push(StudentYear {
                        start_year,
                        student_id: id.clone(),
                        grade: input.grade,
                        home_group: String::new(),
                        status: input.status,
                        attributes: BTreeMap::new(),
                    });
                    data.student_years.len() - 1
                });
            let participation = Participation {
                period_id: input.period.clone(),
                student_id: id,
            };
            let present = data.participations.contains(&participation);
            let year = &mut data.student_years[position];
            // Auch eine Eingabe, die sich nur im Leerraum unterscheidet, galt der Stammgruppe.
            let regrouped = year.home_group != input.group;
            year.grade = input.grade;
            year.status = input.status;
            // Ein verlangtes Nein nachzutragen, ließe Verteilungen veralten. Wer nur die
            // Stammgruppe wechselt, rechnet damit nicht.
            let only_regrouped = regrouped
                && present == input.participates
                && old.input.students.contains(&data.students[index])
                && old.input.student_years.contains(year)
                && (input.marks.as_ref())
                    .is_some_and(|marks| has_marks(old, start_year, &year.student_id, marks));
            year.home_group = normalize_home_group(&input.group);
            if let Some(marks) = &input.marks
                && !only_regrouped
            {
                set_marks(old, &data.students[index].attributes, year, marks);
            }
            if input.participates && !present {
                data.participations.push(participation);
            } else if !input.participates && present {
                data.participations.retain(|p| *p != participation);
            }
            self.service.prepare_change(ctx, old, data)
        })
    }

    pub fn set_participation(
        &self,
        period: &str,
        student: &str,
        included: bool,
        confirmed: bool,
    ) -> Result<Reply> {
        self.change(Ask::unless(confirmed, Ask::OnLoss), |ctx, old| {
            self.service
                .prepare_participation(ctx, old, period, student, included)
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
        self.change(Ask::Never, |ctx, old| {
            let day = day_id(&old.input, period, weekday)?;
            let wishes = offers
                .into_iter()
                .zip(1..)
                .map(|(offer_id, priority)| Wish {
                    student_id: student.into(),
                    day_id: day.clone(),
                    priority,
                    offer_id,
                })
                .collect();
            self.service.prepare_wishes(ctx, old, student, &day, wishes)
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
    fn exclusively<T>(&self, work: impl FnOnce(&Context) -> Result<T>) -> Result<T> {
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
        let (backend, budget) = (self.backend()?, self.budget()?);
        // Die Oberfläche bleibt lesbar: Während der Berechnung ist kein Stand gesperrt.
        let expected = self.current()?;
        // Bereits entfernte Schüler verschwinden mit dem alten Laufnachweis; die Ansicht nennt sie.
        let leftover = expected.students_only_in_run(period);
        let result = self
            .service
            .allocate_deleting(ctx, &expected, period, budget, &*backend, &leftover);
        let next = self.outcome(result, |s| s.allocation_runs != expected.allocation_runs)?;
        Ok(self.replace(next))
    }

    pub fn cancel(&self) {
        if let Some(ctx) = &*lock(&self.job) {
            ctx.cancel();
        }
    }

    /// Beim Beenden: abbrechen und dem Solverprozess Zeit zum Aufräumen geben. Eine angefangene
    /// Sicherung darf länger dauern, etwa auf einem langsamen USB-Stick.
    pub fn shut_down(&self) {
        self.cancel();
        let wait = |seconds, busy: &dyn Fn() -> bool| {
            let end = Instant::now() + Duration::from_secs(seconds);
            while busy() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        wait(3, &|| self.is_busy());
        wait(30, &|| self.is_writing());
    }

    /// Ob eine Verteilung oder Installation läuft; erst dann lässt sie sich abbrechen.
    pub fn is_busy(&self) -> bool {
        lock(&self.job).is_some()
    }
    fn is_writing(&self) -> bool {
        matches!(self.writing.try_lock(), Err(TryLockError::WouldBlock))
    }

    pub fn change(
        &self,
        ask: Ask,
        prepare: impl FnOnce(&Context, &Arc<Snapshot>) -> Result<Review>,
    ) -> Result<Reply> {
        let ctx = Context::background().with_timeout(Duration::from_secs(20));
        let _writing = lock(&self.writing);
        let snapshot = self.current()?;
        let review = prepare(&ctx, &snapshot)?;
        let effects = review.effects();
        let losses = Losses {
            wishes: effects.removed_wishes.len(),
            offers: effects.deleted_offers.len(),
            allocations: effects.removed_allocations.len(),
            students: effects.deleted_students.len(),
            courses: (snapshot.input.courses.len())
                .saturating_sub(review.snapshot().input.courses.len()),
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
        let result = self.service.commit(&ctx, &review);
        let next = self.outcome(result, |s| s.input == review.snapshot().input)?;
        Ok(Reply::Saved(Box::new(self.replace(next))))
    }

    /// Der Kern speichert zuerst und liest danach neu. Scheitert nur das Lesen, darf eine
    /// gespeicherte Änderung nicht als fehlgeschlagen gelten; sonst entstehen Dubletten.
    pub fn outcome(
        &self,
        result: Result<Snapshot>,
        applied: impl FnOnce(&Snapshot) -> bool,
    ) -> Result<Snapshot> {
        let error = match result {
            Ok(snapshot) => return Ok(snapshot),
            Err(error) => error,
        };
        let code = application::describe(&error).code;
        if !matches!(code.as_str(), "internal" | "time_limit") {
            return Err(error);
        }
        let started = Instant::now();
        let ctx = Context::background().with_timeout(Duration::from_secs(20));
        match self.service.snapshot(&ctx) {
            Ok(snapshot) if applied(&snapshot) => {
                // Für den Benutzer ist alles gut gegangen, der Fehler ist trotzdem auffällig.
                logging::failure("reread_after_commit", started, &error);
                Ok(snapshot)
            }
            Ok(_) => Err(error),
            Err(unreadable) => {
                logging::failure("reread_after_failure", started, &unreadable);
                Err(error.context(Error::new(
                "unclear",
                "Ob die letzte Änderung gespeichert wurde, ist unklar. Bitte prüfen Sie den angezeigten Stand.",
            )))
            }
        }
    }
}

/// Hat der Schüler in diesem Schuljahr schon genau diese Merkmale?
fn has_marks(old: &Snapshot, start_year: i16, student: &str, marks: &[String]) -> bool {
    let view = view::build(old);
    let year = view.years.get(&start_year).and_then(|y| y.get(student));
    year.is_some_and(|y| {
        y.marks.iter().collect::<BTreeSet<_>>() == marks.iter().collect::<BTreeSet<_>>()
    })
}

/// Ja/Nein-Merkmale setzen. Dauerhafte Merkmale bleiben unberührt; Abweichungen gelten für
/// dieses Schuljahr. Andere Werte wie Zahlen oder Texte werden nie ersetzt.
fn set_marks(
    old: &Snapshot,
    permanent: &BTreeMap<String, JsonValue>,
    year: &mut StudentYear,
    wanted: &[String],
) {
    // Für den Kern ist ein fehlender Wert kein Nein. Verlangt ein Kurs Nein, muss es dastehen.
    let needs_no = |mark: &String| {
        old.input.restrictions.iter().any(|r| {
            matches!(&r.condition, Condition::Attribute { attribute, value }
                if attribute == mark && value.as_bool() == Some(false))
        })
    };
    let mut marks = view::build(old).marks;
    marks.extend(wanted.iter().cloned());
    for mark in marks {
        let resolve = |year: &StudentYear| {
            let value = year.attributes.get(&mark).or_else(|| permanent.get(&mark));
            value.map(|v| v.as_bool())
        };
        let current = resolve(year);
        if current == Some(None) {
            continue;
        }
        if wanted.contains(&mark) {
            if current != Some(Some(true)) {
                year.attributes.insert(mark, JsonValue::Bool(true));
            }
            continue;
        }
        if current == Some(Some(true)) {
            year.attributes.remove(&mark);
        }
        let left = resolve(year);
        if left == Some(Some(true)) || left.is_none() && needs_no(&mark) {
            year.attributes.insert(mark, JsonValue::Bool(false));
        }
    }
}

pub fn day_id(data: &Dataset, period: &str, weekday: i64) -> Result<String> {
    let mut days = data.days.iter();
    Ok(days
        .find(|d| d.period_id == period && d.weekday == weekday)
        .ok_or_else(|| Error::new("not_found", "Veranstaltungstag nicht gefunden."))?
        .id
        .clone())
}
