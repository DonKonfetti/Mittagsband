//! Öffnet die Projektseite im Standardbrowser. Die Adresse steht fest im Programm; die Oberfläche
//! kann keine andere vorgeben.
use anyhow::{Context as _, Result};
use tauri::WebviewWindow;

pub const PROJECT_PAGE: &str = env!("CARGO_PKG_REPOSITORY");

/// GTK verlangt den Fensterthread.
#[cfg(all(unix, not(target_os = "macos")))]
pub async fn open_project_page<R: tauri::Runtime>(window: &WebviewWindow<R>) -> Result<()> {
    let (sender, mut receiver) = tauri::async_runtime::channel(1);
    window.run_on_main_thread(move || {
        let failed = sender.clone();
        let launched = launch(move |result| {
            let _ = sender.try_send(result);
        });
        if let Err(error) = launched {
            let _ = failed.try_send(Err(error));
        }
    })?;
    let result = receiver.recv().await;
    result.context("Der Fensterthread antwortet nicht.")?
}

/// Startet gezielt den Browser. Die allgemeinen Aufrufe von GTK und GIO fragen ohne Browser
/// womöglich die Seite selbst nach ihrem Inhaltstyp und melden unter Wayland trotzdem Erfolg.
/// Asynchron, damit ein träger D-Bus das Fenster nicht blockiert und sein Fehler ankommt.
#[cfg(all(unix, not(target_os = "macos")))]
fn launch(done: impl FnOnce(Result<()>) + 'static) -> Result<()> {
    use gtk::{gdk, gio, prelude::*};
    let browser =
        gio::AppInfo::default_for_uri_scheme("https").context("Kein Browser eingerichtet.")?;
    // Der Kontext erlaubt dem Browser, sich in den Vordergrund zu holen.
    let context = gdk::Display::default()
        .and_then(|display| display.app_launch_context())
        .context("Kein Bildschirm.")?;
    // Mit den Bibliotheken aus dem AppImage startet ein Browser des Systems womöglich nicht.
    if let Some(bundle) = std::env::var_os("APPDIR").filter(|path| !path.is_empty()) {
        for (name, value) in std::env::vars_os() {
            let (bundled, own): (Vec<_>, Vec<_>) =
                std::env::split_paths(&value).partition(|path| path.starts_with(&bundle));
            if bundled.is_empty() {
                continue;
            }
            match std::env::join_paths(own) {
                Ok(own) if !own.is_empty() => context.setenv(name, own),
                _ => context.unsetenv(name),
            }
        }
    }
    browser.launch_uris_async(
        &[PROJECT_PAGE],
        Some(&context),
        gio::Cancellable::NONE,
        |result| done(result.map_err(Into::into)),
    );
    Ok(())
}

#[cfg(any(windows, target_os = "macos"))]
pub async fn open_project_page<R: tauri::Runtime>(_window: &WebviewWindow<R>) -> Result<()> {
    tauri::async_runtime::spawn_blocking(launch).await?
}

#[cfg(target_os = "macos")]
fn launch() -> Result<()> {
    let status = std::process::Command::new("/usr/bin/open")
        .arg(PROJECT_PAGE)
        .status()
        .context("„open“ ist nicht gestartet.")?;
    anyhow::ensure!(status.success(), "open: {status}");
    Ok(())
}

/// Der Rückgabewert des Explorers sagt nichts aus; erkennbar ist nur, ob er startet.
#[cfg(windows)]
fn launch() -> Result<()> {
    let windows =
        std::env::var_os("SystemRoot").context("Der Windows-Ordner ist nicht bekannt.")?;
    std::process::Command::new(std::path::Path::new(&windows).join("explorer.exe"))
        .arg(PROJECT_PAGE)
        .status()?;
    Ok(())
}
