//! Desktop-Oberfläche: Mittagsband-Kern mit eingebettetem WebView.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod agents;
mod app;
mod backup;
mod browser;
mod demo;
#[cfg(target_os = "linux")]
mod dialog;
mod logging;
mod menu;
mod planning;
#[cfg(target_os = "linux")]
mod portal;
#[cfg(test)]
mod tests;
mod theme;
mod view;

use app::{App, Reply, Start, StudentInput, WishOption};
use mittagsband_core::{
    agents::{Action, Client, Plan},
    application::{self, Error},
    config::{self, Theme},
    domain::Score,
    model,
};
use planning::{CourseInput, OfferInput, PeriodInput, PeriodPlan};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};
use tauri::{
    Manager, RunEvent, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Window, WindowEvent,
    menu::{Menu, MenuItem},
};

const HELP: &str = "Mittagsband – Kursplanung am eigenen Rechner

  --data-dir ORDNER  Ordner mit der Planung (Vorgabe: .mittagsband im Benutzerverzeichnis)
  --beispiele N      mit 1 bis 1000 erfundenen Schülern starten; beim Schließen wird
                     alles gelöscht, die eigene Planung bleibt unberührt
  --menueintrag      Symbol und Eintrag im Anwendungsmenü anlegen (nur Linux)
  --version, -V      Version anzeigen
  --help             diese Hilfe anzeigen
";

#[derive(Debug, Default)]
struct Options {
    data_dir: String,
    examples: Option<usize>,
    menu: bool,
    version: bool,
}

/// `None` bedeutet: nur Hilfe anzeigen.
fn options(args: impl Iterator<Item = std::ffi::OsString>) -> anyhow::Result<Option<Options>> {
    let mut args = args;
    let mut options = Options::default();
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .filter(|v| !v.is_empty())
                .ok_or_else(|| anyhow::anyhow!("Wert für {} fehlt.", arg.display()))
        };
        match arg.to_str() {
            Some("help" | "--help" | "-h") => return Ok(None),
            Some("--data-dir") => {
                options.data_dir = value()?
                    .into_string()
                    .map_err(|_| anyhow::anyhow!("Der Ordnername ist nicht lesbar."))?
            }
            Some("--beispiele") => {
                options.examples = Some(
                    value()?
                        .to_str()
                        .and_then(|v| v.parse().ok())
                        .filter(|n| (1..=1000).contains(n))
                        .ok_or_else(|| {
                            anyhow::anyhow!("--beispiele erwartet eine Zahl von 1 bis 1000.")
                        })?,
                )
            }
            Some("--menueintrag") => options.menu = true,
            Some("--version" | "-V") => options.version = true,
            _ => anyhow::bail!("Unbekannte Option {}. Siehe --help.", arg.display()),
        }
    }
    anyhow::ensure!(
        options.examples.is_none() || options.data_dir.is_empty(),
        "--beispiele und --data-dir schließen sich aus."
    );
    Ok(Some(options))
}

type Shared = Arc<App>;
type Answer<T> = Result<T, Error>;

/// Kernaufrufe laufen nie im Fensterthread. `name` steht im Betriebsprotokoll.
async fn work<T: Send + 'static>(
    state: State<'_, Shared>,
    name: &'static str,
    action: impl FnOnce(&App) -> anyhow::Result<T> + Send + 'static,
) -> Answer<T> {
    let app = state.inner().clone();
    let started = Instant::now();
    let result = tauri::async_runtime::spawn_blocking(move || action(&app))
        .await
        .map_err(|_| {
            // Den Ort des Absturzes hält bereits der Panic-Hook fest.
            tracing::error!(vorgang = name, "Vorgang abgestürzt");
            Error::new("internal", "Der Vorgang wurde unerwartet beendet.")
        })?;
    logging::finished(name, started, &result);
    result.map_err(|error| {
        eprintln!("{error:#}");
        application::describe(&error)
    })
}

#[tauri::command]
async fn load(state: State<'_, Shared>, closing: State<'_, Closing>) -> Answer<Start> {
    closing.page_loaded();
    work(state, "load", |app| Ok(app.start())).await
}
#[tauri::command]
async fn create(state: State<'_, Shared>) -> Answer<()> {
    work(state, "create", App::create).await
}
#[tauri::command]
async fn reload(state: State<'_, Shared>) -> Answer<view::View> {
    work(state, "reload", App::reload).await
}
#[tauri::command]
async fn check_stored(state: State<'_, Shared>) -> Answer<Option<app::Change>> {
    work(state, "check_stored", App::check_stored).await
}
#[tauri::command]
async fn adopt_stored(state: State<'_, Shared>, id: String) -> Answer<()> {
    work(state, "adopt_stored", move |app| app.adopt_stored(&id)).await
}
#[tauri::command]
async fn save_student(
    state: State<'_, Shared>,
    student: StudentInput,
    confirmed: bool,
) -> Answer<Reply> {
    work(state, "save_student", move |app| {
        app.save_student(student, confirmed)
    })
    .await
}
/// Schuljahr zu einem Beginndatum, damit das Formular die Regel nicht selbst kennen muss.
#[tauri::command]
fn school_year(start: &str) -> Option<i16> {
    model::start_year_of(start)
}
/// Punkte je Wunsch, wie sie beim Speichern entstehen. `known` sind die bisherigen.
#[tauri::command]
fn wish_points(wishes: i64, known: Vec<Score>, second: Score) -> Vec<Score> {
    application::scores_with_second(wishes, &known, &second)
}
#[tauri::command]
async fn plan_period(state: State<'_, Shared>, period: PeriodInput) -> Answer<PeriodPlan> {
    work(state, "plan_period", move |app| app.plan_period(&period)).await
}
#[tauri::command]
async fn save_period(
    state: State<'_, Shared>,
    period: PeriodInput,
    confirmed: bool,
) -> Answer<Reply> {
    work(state, "save_period", move |app| {
        app.save_period(&period, confirmed)
    })
    .await
}
#[tauri::command]
async fn delete_period(state: State<'_, Shared>, period: String, confirmed: bool) -> Answer<Reply> {
    work(state, "delete_period", move |app| {
        app.delete_period(&period, confirmed)
    })
    .await
}
#[tauri::command]
async fn delete_school_year(state: State<'_, Shared>, year: i16, confirmed: bool) -> Answer<Reply> {
    work(state, "delete_school_year", move |app| {
        app.delete_school_year(year, confirmed)
    })
    .await
}
#[tauri::command]
async fn save_course(
    state: State<'_, Shared>,
    course: CourseInput,
    confirmed: bool,
) -> Answer<Reply> {
    work(state, "save_course", move |app| {
        app.save_course(&course, confirmed)
    })
    .await
}
#[tauri::command]
async fn remove_course(
    state: State<'_, Shared>,
    period: String,
    course: String,
    confirmed: bool,
) -> Answer<Reply> {
    work(state, "remove_course", move |app| {
        app.remove_course(&period, &course, confirmed)
    })
    .await
}
#[tauri::command]
async fn save_offer(state: State<'_, Shared>, offer: OfferInput, confirmed: bool) -> Answer<Reply> {
    work(state, "save_offer", move |app| {
        app.save_offer(&offer, confirmed)
    })
    .await
}
#[tauri::command]
async fn delete_offer(state: State<'_, Shared>, offer: String, confirmed: bool) -> Answer<Reply> {
    work(state, "delete_offer", move |app| {
        app.delete_offer(&offer, confirmed)
    })
    .await
}
#[tauri::command]
async fn remove_student(
    state: State<'_, Shared>,
    student: String,
    year: i16,
    confirmed: bool,
) -> Answer<Reply> {
    work(state, "remove_student", move |app| {
        app.remove_student(&student, year, confirmed)
    })
    .await
}
#[tauri::command]
async fn set_participation(
    state: State<'_, Shared>,
    period: String,
    student: String,
    included: bool,
    confirmed: bool,
) -> Answer<Reply> {
    work(state, "set_participation", move |app| {
        app.set_participation(&period, &student, included, confirmed)
    })
    .await
}
#[tauri::command]
async fn set_wishes(
    state: State<'_, Shared>,
    period: String,
    student: String,
    weekday: i64,
    offers: Vec<String>,
) -> Answer<Reply> {
    work(state, "set_wishes", move |app| {
        app.set_wishes(&period, &student, weekday, offers)
    })
    .await
}
#[tauri::command]
async fn wish_options(
    state: State<'_, Shared>,
    period: String,
    student: String,
) -> Answer<BTreeMap<i64, Vec<WishOption>>> {
    work(state, "wish_options", move |app| {
        app.wish_options(&period, &student)
    })
    .await
}
#[tauri::command]
async fn allocate(state: State<'_, Shared>, period: String) -> Answer<view::View> {
    work(state, "allocate", move |app| app.allocate(&period)).await
}
#[tauri::command]
fn cancel(state: State<'_, Shared>) {
    state.cancel();
    tracing::info!("Abbruch verlangt");
}

/// Laufende Sicherungen. Solange bleibt das Fenster offen: Ihr Ergebnis gehört auf den Bildschirm.
/// Umgekehrt beginnt keine mehr, sobald das Fenster schließt.
#[derive(Clone, Default)]
struct Backups(Arc<Mutex<Activity>>);

#[derive(Default)]
struct Activity {
    running: usize,
    since: Option<Instant>,
    closed: bool,
}

impl Activity {
    /// Ein ausgefallenes Netzlaufwerk darf das Fenster nicht für immer festhalten. Auch dann geht
    /// keine Planung verloren: Unfertiges ersetzt nie eine vorhandene Datei.
    const PATIENCE: Duration = Duration::from_secs(60);

    fn busy(&self) -> bool {
        let recent = self.since.is_some_and(|s| s.elapsed() < Self::PATIENCE);
        self.running > 0 && recent
    }
}

impl Backups {
    fn activity(&self) -> std::sync::MutexGuard<'_, Activity> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin(&self) -> Option<Running> {
        let mut activity = self.activity();
        if activity.closed {
            return None;
        }
        activity.running += 1;
        activity.since = Some(Instant::now());
        Some(Running(self.clone()))
    }

    /// Ob das Fenster jetzt schließen darf.
    fn close(&self) -> bool {
        let mut activity = self.activity();
        activity.closed = !activity.busy();
        activity.closed
    }

    fn busy(&self) -> bool {
        self.activity().busy()
    }
}

struct Running(Backups);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.activity().running -= 1;
    }
}

/// Dateidialog des Betriebssystems. Mit der Auswahl beginnt die Sicherung, ohne Lücke für das
/// Schließen des Fensters. macOS verlangt, dass er im Fensterthread entsteht.
async fn choose<R: tauri::Runtime, F>(
    window: &WebviewWindow<R>,
    open: impl FnOnce(rfd::AsyncFileDialog) -> F + Send + 'static,
) -> Answer<Option<(PathBuf, Running)>>
where
    F: Future<Output = Option<rfd::FileHandle>> + Send + 'static,
{
    let (sender, mut receiver) = tauri::async_runtime::channel(1);
    let parent = window.clone();
    let backups = window.state::<Backups>().inner().clone();
    let opened = window.run_on_main_thread(move || {
        let dialog = rfd::AsyncFileDialog::new()
            .set_parent(&parent)
            .add_filter("Mittagsband-Sicherung", &["json"]);
        let chosen = open(dialog);
        tauri::async_runtime::spawn(async move {
            let chosen = chosen.await;
            let chosen = chosen.and_then(|file| Some((file, backups.begin()?)));
            let _ = sender.send(chosen).await;
        });
    });
    if let Err(error) = opened {
        eprintln!("Dateidialog: {error}");
        tracing::error!("Dateidialog nicht geöffnet");
        return Err(Error::new(
            "internal",
            "Der Dateidialog ließ sich nicht öffnen.",
        ));
    }
    let chosen = receiver.recv().await.flatten();
    #[cfg(target_os = "linux")]
    if dialog::take_failure() && chosen.is_none() {
        tracing::warn!("Dateidialog fehlt");
        return Err(Error::new(
            "dialog_unavailable",
            "Der Dateidialog ließ sich nicht öffnen. Auf diesem Rechner fehlt vermutlich das Programm „zenity“ oder das Desktop-Portal.",
        ));
    }
    Ok(chosen.map(|(file, running)| (file.path().to_path_buf(), running)))
}

/// Ohne Auswahl geschieht nichts. Die Oberfläche kann selbst keine Pfade vorgeben.
#[tauri::command]
async fn save_backup<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, Shared>,
    stamp: String,
) -> Answer<Option<String>> {
    let name = backup::file_name(&stamp).map_err(|error| application::describe(&error))?;
    let chosen = choose(&window, move |dialog| {
        dialog
            .set_title("Sicherung speichern")
            .set_file_name(name)
            .save_file()
    });
    match chosen.await? {
        Some((path, _running)) => work(state, "save_backup", move |app| app.save_backup(&path))
            .await
            .map(Some),
        None => Ok(None),
    }
}
#[tauri::command]
async fn choose_backup<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, Shared>,
) -> Answer<Option<backup::Preview>> {
    let chosen = choose(&window, |dialog| {
        dialog.set_title("Sicherung auswählen").pick_file()
    });
    match chosen.await? {
        Some((path, _running)) => work(state, "choose_backup", move |app| app.read_backup(&path))
            .await
            .map(Some),
        None => Ok(None),
    }
}
#[tauri::command]
async fn restore_backup(
    state: State<'_, Shared>,
    backups: State<'_, Backups>,
    id: String,
    stamp: String,
) -> Answer<backup::Restored> {
    let Some(_running) = backups.begin() else {
        return Err(Error::new("canceled", "Das Programm wird gerade beendet."));
    };
    work(state, "restore_backup", move |app| {
        app.restore_backup(&id, &stamp)
    })
    .await
}
#[tauri::command]
async fn copies(state: State<'_, Shared>) -> Answer<Vec<backup::Kept>> {
    work(state, "copies", App::copies).await
}
#[tauri::command]
async fn read_copy(state: State<'_, Shared>, name: String) -> Answer<backup::Preview> {
    work(state, "read_copy", move |app| app.read_copy(&name)).await
}
#[tauri::command]
async fn delete_copy(state: State<'_, Shared>, name: String) -> Answer<Vec<backup::Kept>> {
    work(state, "delete_copy", move |app| app.delete_copy(&name)).await
}
#[tauri::command]
fn discard_backup(state: State<'_, Shared>, id: String) {
    state.discard_backup(&id);
}

#[tauri::command]
async fn agents(state: State<'_, Shared>) -> Answer<agents::Agents> {
    work(state, "agents", App::agents).await
}
#[tauri::command]
async fn plan_agent(state: State<'_, Shared>, client: Client, action: Action) -> Answer<Plan> {
    work(state, "plan_agent", move |app| {
        app.plan_agent(client, action)
    })
    .await
}
#[tauri::command]
async fn apply_agent(state: State<'_, Shared>) -> Answer<agents::Agents> {
    work(state, "apply_agent", App::apply_agent).await
}

/// Lizenztexte aller enthaltenen Rust-Pakete und der Standardbibliothek. Sie stecken im Programm und gehen so mit jeder Auslieferung mit.
#[tauri::command]
async fn licenses() -> &'static str {
    include_str!("../../../licenses/rust-THIRD_PARTY_NOTICES.txt")
}

#[derive(serde::Serialize)]
struct About {
    version: &'static str,
    page: &'static str,
}

#[tauri::command]
fn about() -> About {
    About {
        version: env!("CARGO_PKG_VERSION"),
        page: browser::PROJECT_PAGE,
    }
}

/// Bewusst ohne Adresse als Parameter: Die Oberfläche kann nur diese eine Seite öffnen.
#[tauri::command]
async fn open_project_page<R: tauri::Runtime>(window: WebviewWindow<R>) -> Answer<()> {
    let started = Instant::now();
    let result = browser::open_project_page(&window).await;
    logging::finished("open_project_page", started, &result);
    result.map_err(|error| {
        eprintln!("Browser: {error:#}");
        let page = browser::PROJECT_PAGE;
        Error::new(
            "browser_unavailable",
            &format!(
                "Der Browser ließ sich nicht öffnen. Die Adresse der Projektseite lautet: {page}"
            ),
        )
    })
}

/// Ordner mit Planung, Kopien und Protokoll im Dateimanager zeigen. Auch hier gibt die Oberfläche
/// keinen Pfad vor.
#[tauri::command]
async fn open_data_folder<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, Shared>,
) -> Answer<()> {
    let started = Instant::now();
    let folder = state.service.directory.clone();
    let result = browser::open_folder(&window, &folder).await;
    logging::finished("open_data_folder", started, &result);
    result.map_err(|error| {
        eprintln!("Dateimanager: {error:#}");
        let message = format!(
            "Der Ordner ließ sich nicht öffnen. Er liegt hier: {}",
            folder.display()
        );
        Error::new("folder_unavailable", &message)
    })
}

/// Nur die mitgelieferte Oberfläche; Windows spricht sie über eine eigene Adresse an.
fn is_own_page(url: &tauri::Url) -> bool {
    let own = if cfg!(windows) {
        ("http", Some("tauri.localhost"))
    } else {
        ("tauri", Some("localhost"))
    };
    (url.scheme(), url.host_str()) == own && url.port().is_none()
}

/// Stand beim Schließen: Das Fenster wartet auf ausstehende Speichervorgänge der Oberfläche.
#[derive(Default)]
struct Closing(Mutex<Page>);

#[derive(Default)]
struct Page {
    /// Vorher gibt es `closing()` noch nicht; eine Frage bliebe unbeantwortet.
    loaded: bool,
    /// Seit wann eine Antwort aussteht.
    asked: Option<Instant>,
    /// Die Oberfläche hat die Frage bemerkt und speichert noch.
    heard: bool,
}

impl Closing {
    /// Rührt sich die Oberfläche nicht, schließt ein weiterer Klick nach dieser Zeit trotzdem.
    const PATIENCE: Duration = Duration::from_secs(3);
    /// Speichert sie noch, gilt diese Zeit: Schon eine gesperrte Datei hält einen Vorgang
    /// sekundenlang auf, und dahinter können weitere warten.
    const SAVING: Duration = Duration::from_secs(60);

    fn page(&self) -> std::sync::MutexGuard<'_, Page> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `load` ist der erste Aufruf der Oberfläche, sobald ihr Skript ganz ausgeführt ist.
    fn page_loaded(&self) {
        self.page().loaded = true;
    }

    fn is_loaded(&self) -> bool {
        self.page().loaded
    }

    /// Ob das Fenster auf die Oberfläche warten muss. `ask` fragt sie und meldet, ob das gelang.
    /// Eine noch nicht geladene Oberfläche hat nichts zu speichern.
    fn wait(&self, ask: impl FnOnce() -> bool) -> bool {
        let mut page = self.page();
        if !page.loaded {
            return false;
        }
        match page.asked {
            Some(since) if page.heard => since.elapsed() < Self::SAVING,
            Some(since) => since.elapsed() < Self::PATIENCE,
            None => {
                page.heard = false;
                page.asked = Some(Instant::now());
                ask()
            }
        }
    }

    fn heard(&self) {
        self.page().heard = true;
    }

    fn answered(&self) {
        self.page().asked = None;
    }
}

fn on_window_event<R: tauri::Runtime>(window: &Window<R>, event: &WindowEvent) {
    let api = match event {
        WindowEvent::CloseRequested { api, .. } => api,
        // Zurück im Fenster: Vielleicht hat inzwischen ein anderes Programm die Planung geändert.
        WindowEvent::Focused(true) if window.state::<Closing>().is_loaded() => {
            if let Some(webview) = window.get_webview_window(window.label()) {
                let _ = webview.eval("refresh()");
            }
            return;
        }
        WindowEvent::ThemeChanged(_) => {
            if let Some(webview) = window.get_webview_window(window.label()) {
                window.state::<theme::Chosen>().show(&webview);
            }
            return;
        }
        _ => return,
    };
    let backups = window.state::<Backups>();
    if backups.busy() {
        if let Some(webview) = window.get_webview_window(window.label()) {
            let _ = webview.eval("stillBusy()");
        }
        return api.prevent_close();
    }
    let wait = window.state::<Closing>().wait(|| {
        window
            .get_webview_window(window.label())
            .is_some_and(|w| w.eval("closing()").is_ok())
    });
    if wait || !backups.close() {
        api.prevent_close();
    } else {
        tracing::warn!("Fenster ohne Antwort der Oberfläche geschlossen");
    }
}

/// Erstes Lebenszeichen der Oberfläche auf `closing()`; die Antwort folgt, sobald alles gespeichert ist.
#[tauri::command]
fn closing_heard(closing: State<'_, Closing>) {
    closing.heard();
}

/// Antwort der Oberfläche auf `closing()`: alles gespeichert oder doch offen bleiben. Bei offenem
/// Dateidialog darf das Fenster schließen, während einer Sicherung nicht.
#[tauri::command]
fn close<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    backups: State<'_, Backups>,
    closing: State<'_, Closing>,
    ready: bool,
) {
    closing.answered();
    if ready
        && backups.close()
        && let Err(error) = window.destroy()
    {
        eprintln!("Fenster schließen: {error}");
        tracing::error!("Fenster nicht geschlossen");
    }
}

/// Gewählte und sichtbare Darstellung. Vor der Antwort zeigt die Seite nichts.
#[tauri::command]
async fn shown_theme<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    chosen: State<'_, theme::Chosen>,
) -> Answer<theme::Shown> {
    Ok(chosen.shown(&window))
}

/// Darstellung sofort wechseln und merken. Sie gilt auch, wenn das Merken scheitert.
#[tauri::command]
async fn set_theme<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, Shared>,
    chosen: State<'_, theme::Chosen>,
    theme: Theme,
) -> Answer<()> {
    chosen.choose(&window, theme);
    work(state, "set_theme", move |app| app.save_theme(theme)).await
}

/// Fehler im JavaScript für das Betriebsprotokoll, ohne ihren Text.
#[tauri::command]
fn report_error(kind: &str, positions: Vec<(u32, u32)>) {
    logging::page_error(kind, &positions);
}

const QUIT: &str = "quit";

/// Das übliche Menü von macOS. Sein „Beenden“ würde das Programm sofort beenden, auch während einer
/// Sicherung oder vor dem Speichern der letzten Wünsche. Das eigene schließt stattdessen das
/// Fenster, mit denselben Rückfragen. Im Dock und beim Abmelden bleibt nur `App::shut_down`.
fn macos_menu<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> tauri::Result<Menu<R>> {
    let menu = Menu::default(app)?;
    let items = menu.items()?;
    if let Some(program) = items.first().and_then(|item| item.as_submenu())
        && let Some(quit) = program.items()?.last()
    {
        program.remove(quit)?;
        let text = "Mittagsband beenden";
        program.append(&MenuItem::with_id(app, QUIT, text, true, Some("Cmd+Q"))?)?;
    }
    Ok(menu)
}

/// Nicht in `configure`: Das Menü darf unter macOS nur im Hauptthread entstehen, Tests laufen woanders.
fn with_menu<R: tauri::Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    if !cfg!(target_os = "macos") {
        return builder;
    }
    builder.menu(macos_menu).on_menu_event(|app, event| {
        if event.id() == QUIT
            && let Some(window) = app.get_webview_window("main")
            && let Err(error) = window.close()
        {
            eprintln!("Fenster schließen: {error}");
        }
    })
}

fn configure<R: tauri::Runtime>(builder: tauri::Builder<R>, app: Shared) -> tauri::Builder<R> {
    let builder = builder
        .manage(theme::Chosen::new(app.theme()))
        .manage(app)
        .manage(Closing::default())
        .manage(Backups::default())
        .on_window_event(on_window_event);
    builder.invoke_handler(tauri::generate_handler![
        load,
        close,
        closing_heard,
        create,
        reload,
        check_stored,
        adopt_stored,
        save_student,
        remove_student,
        school_year,
        wish_points,
        plan_period,
        save_period,
        delete_period,
        delete_school_year,
        save_course,
        remove_course,
        save_offer,
        delete_offer,
        set_participation,
        set_wishes,
        wish_options,
        allocate,
        cancel,
        licenses,
        about,
        open_project_page,
        save_backup,
        choose_backup,
        restore_backup,
        discard_backup,
        copies,
        read_copy,
        delete_copy,
        open_data_folder,
        agents,
        plan_agent,
        apply_agent,
        shown_theme,
        set_theme,
        report_error
    ])
}

/// Fehlende Voraussetzungen verständlich melden, statt ohne Fenster zu enden.
fn check_display() -> anyhow::Result<()> {
    #[cfg(target_os = "linux")]
    if ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .all(|name| std::env::var_os(name).is_none_or(|v| v.is_empty()))
    {
        anyhow::bail!("Keine grafische Sitzung gefunden. Die Oberfläche kann nicht starten.")
    }
    #[cfg(windows)]
    if tauri::webview_version().is_err() {
        anyhow::bail!(
            "Auf diesem Rechner fehlt die Microsoft-Edge-WebView2-Laufzeit.\n\nBitte wenden Sie sich an die Person, die Ihre Rechner betreut."
        )
    }
    Ok(())
}

fn start() -> anyhow::Result<()> {
    let Some(options) = options(std::env::args_os().skip(1))? else {
        print!("{HELP}");
        return Ok(());
    };
    if options.version {
        println!("mittagsband-desktop {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if options.menu {
        println!("{}", menu::install()?);
        return Ok(());
    }
    let display = check_display();
    let own = if options.examples.is_none() {
        let directory = match config::directory(&options.data_dir) {
            Ok(directory) => directory,
            // Ohne Fenster hilft der Hinweis auf den Ordner nicht weiter.
            Err(error) => return display.and(Err(error)),
        };
        let app = App::own(&directory);
        logging::start(&app.service.directory, &app.service.db_path, false);
        Some(app)
    } else {
        None
    };
    display?;
    #[cfg(target_os = "linux")]
    dialog::watch();
    let mut temporary = None;
    let app = Arc::new(match (own, options.examples) {
        (Some(app), _) => app,
        (None, students) => {
            let directory = tempfile::Builder::new()
                .prefix("mittagsband-beispiele-")
                .tempdir()?;
            let database = directory.path().join("mittagsband.sqlite");
            logging::start(directory.path(), &database, true);
            let app = App::examples(
                directory.path(),
                students.unwrap_or_default(),
                Duration::from_secs(3),
            )?;
            temporary = Some(directory);
            app
        }
    });
    let webview_data = temporary.as_ref().map(|d| d.path().join("webview"));
    let mut shutdown = Some(app.clone());
    configure(with_menu(tauri::Builder::default()), app)
        .setup(move |tauri| {
            let chosen = tauri.state::<theme::Chosen>();
            #[cfg(target_os = "linux")]
            chosen.know_system(portal::is_dark());
            // WebView2 darf eingegebene Namen weder merken noch vorschlagen. WebKit tut das
            // nicht und lässt sich im privaten Modus nicht automatisiert prüfen.
            let mut window =
                WebviewWindowBuilder::new(tauri, "main", WebviewUrl::App("index.html".into()))
                    .title("Mittagsband")
                    .inner_size(1180.0, 780.0)
                    .min_inner_size(800.0, 600.0)
                    .theme(chosen.native())
                    .general_autofill_enabled(false)
                    .on_navigation(is_own_page)
                    .incognito(cfg!(windows));
            if let Some(color) = chosen.start_color() {
                window = window.background_color(color);
            }
            if let Some(directory) = webview_data {
                window = window.data_directory(directory);
            }
            let window = window.build()?;
            chosen.show(&window);
            #[cfg(target_os = "linux")]
            {
                let app = tauri.handle().clone();
                portal::watch(move |dark| {
                    let chosen = app.state::<theme::Chosen>();
                    chosen.know_system(dark);
                    if let Some(window) = app.get_webview_window("main") {
                        chosen.apply(&window);
                    }
                });
            }
            Ok(())
        })
        .build(tauri::generate_context!())?
        .run(move |handle, event| match event {
            RunEvent::ExitRequested { .. } => {
                for window in handle.webview_windows().values() {
                    let _ = window.hide();
                }
                if let Some(app) = shutdown.take() {
                    app.shut_down();
                }
            }
            // `run` kehrt nicht auf jeder Plattform zurück, daher hier aufräumen.
            RunEvent::Exit => {
                // „Beenden“ im Menü von macOS führt ohne `ExitRequested` hierher.
                if let Some(app) = shutdown.take() {
                    app.shut_down();
                }
                tracing::info!("Programm beendet");
                logging::flush();
                if let Some(Err(error)) = temporary.take().map(|d| d.close()) {
                    eprintln!("Temporärer Ordner bleibt zurück: {error}");
                }
            }
            _ => {}
        });
    Ok(())
}

fn main() -> std::process::ExitCode {
    let started = Instant::now();
    let Err(error) = start() else {
        return std::process::ExitCode::SUCCESS;
    };
    logging::failure("start", started, &error);
    tracing::info!("Programm beendet");
    logging::flush();
    eprintln!("{error:#}");
    #[cfg(windows)]
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Mittagsband kann nicht starten")
        .set_description(error.to_string())
        .show();
    std::process::ExitCode::FAILURE
}
