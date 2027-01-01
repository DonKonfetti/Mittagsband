//! Öffnet die Projektseite im Standardbrowser und den Datenordner im Dateimanager. Beide Ziele
//! stehen im Programm fest; die Oberfläche kann keine anderen vorgeben.
use anyhow::{Context as _, Result, ensure};
use std::{ffi::OsString, path::Path};
use tauri::WebviewWindow;

pub const PROJECT_PAGE: &str = env!("CARGO_PKG_REPOSITORY");

pub async fn open_project_page<R: tauri::Runtime>(window: &WebviewWindow<R>) -> Result<()> {
    open(window, PROJECT_PAGE.into(), Opener::Browser).await
}

pub async fn open_folder<R: tauri::Runtime>(
    window: &WebviewWindow<R>,
    folder: &Path,
) -> Result<()> {
    // Eine Datei an dieser Stelle würde das System womöglich ausführen.
    ensure!(folder.is_dir(), "Den Ordner gibt es nicht.");
    open(window, folder.into(), Opener::Files).await
}

#[derive(Clone, Copy)]
enum Opener {
    Browser,
    Files,
}

/// GTK verlangt den Fensterthread.
#[cfg(all(unix, not(target_os = "macos")))]
async fn open<R: tauri::Runtime>(
    window: &WebviewWindow<R>,
    target: OsString,
    opener: Opener,
) -> Result<()> {
    let (sender, mut receiver) = tauri::async_runtime::channel(1);
    window.run_on_main_thread(move || {
        let failed = sender.clone();
        let launched = launch(&target, opener, move |result| {
            let _ = sender.try_send(result);
        });
        if let Err(error) = launched {
            let _ = failed.try_send(Err(error));
        }
    })?;
    let result = receiver.recv().await;
    result.context("Der Fensterthread antwortet nicht.")?
}

/// Startet gezielt den Browser oder den Dateimanager. Die allgemeinen Aufrufe von GTK und GIO
/// fragen ohne Browser womöglich die Seite selbst nach ihrem Inhaltstyp und melden unter Wayland
/// trotzdem Erfolg. Asynchron, damit ein träger D-Bus das Fenster nicht blockiert und sein Fehler
/// ankommt.
#[cfg(all(unix, not(target_os = "macos")))]
fn launch(
    target: &std::ffi::OsStr,
    opener: Opener,
    done: impl FnOnce(Result<()>) + 'static,
) -> Result<()> {
    use gtk::{gdk, gio, prelude::*};
    let (program, uri) = match opener {
        Opener::Browser => (
            gio::AppInfo::default_for_uri_scheme("https").context("Kein Browser eingerichtet.")?,
            target.to_string_lossy().into_owned(),
        ),
        Opener::Files => (
            gio::AppInfo::default_for_type("inode/directory", false)
                .context("Kein Dateimanager eingerichtet.")?,
            gio::File::for_path(target).uri().into(),
        ),
    };
    // Der Kontext erlaubt dem Programm, sich in den Vordergrund zu holen.
    let context = gdk::Display::default()
        .and_then(|display| display.app_launch_context())
        .context("Kein Bildschirm.")?;
    program.launch_uris_async(&[&uri], Some(&context), gio::Cancellable::NONE, |result| {
        done(result.map_err(Into::into))
    });
    Ok(())
}

#[cfg(any(windows, target_os = "macos"))]
async fn open<R: tauri::Runtime>(
    _window: &WebviewWindow<R>,
    target: OsString,
    _opener: Opener,
) -> Result<()> {
    tauri::async_runtime::spawn_blocking(move || launch(&target)).await?
}

#[cfg(target_os = "macos")]
fn launch(target: &std::ffi::OsStr) -> Result<()> {
    let status = std::process::Command::new("/usr/bin/open")
        .arg(target)
        .status()
        .context("„open“ ist nicht gestartet.")?;
    ensure!(status.success(), "open: {status}");
    Ok(())
}

/// Der Rückgabewert des Explorers sagt nichts aus; erkennbar ist nur, ob er startet.
#[cfg(windows)]
fn launch(target: &std::ffi::OsStr) -> Result<()> {
    use std::os::windows::process::CommandExt;
    let windows =
        std::env::var_os("SystemRoot").context("Der Windows-Ordner ist nicht bekannt.")?;
    // Ohne Anführungszeichen trennt der Explorer Pfade am Komma. Enthalten kann ein Pfad keine.
    let mut quoted = OsString::from("\"");
    quoted.push(target);
    quoted.push("\"");
    std::process::Command::new(Path::new(&windows).join("explorer.exe"))
        .raw_arg(quoted)
        .status()?;
    Ok(())
}
