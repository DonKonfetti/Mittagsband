//! Öffnet die Projektseite im Standardbrowser. Die Adresse steht fest im Programm; die Oberfläche
//! kann keine andere vorgeben.
use anyhow::{Context as _, Result};
use tauri::WebviewWindow;

pub const PROJECT_PAGE: &str = env!("CARGO_PKG_REPOSITORY");

/// GTK verlangt den Fensterthread; der asynchrone Aufruf blockiert ihn nicht und kennt auch das
/// Ergebnis des Desktop-Portals. `gtk::show_uri_on_window` meldet unter Wayland mit Fenster immer
/// Erfolg, auch ohne Browser.
#[cfg(all(unix, not(target_os = "macos")))]
pub async fn open_project_page<R: tauri::Runtime>(window: &WebviewWindow<R>) -> Result<()> {
    use gtk::{gdk, gio};
    let (sender, mut receiver) = tauri::async_runtime::channel(1);
    window.run_on_main_thread(move || {
        // Der Kontext erlaubt dem Browser, sich in den Vordergrund zu holen.
        let context = gdk::Display::default().and_then(|display| display.app_launch_context());
        gio::AppInfo::launch_default_for_uri_async(
            PROJECT_PAGE,
            context.as_ref(),
            gio::Cancellable::NONE,
            move |result| {
                let _ = sender.try_send(result);
            },
        );
    })?;
    let result = receiver.recv().await;
    Ok(result.context("Der Fensterthread antwortet nicht.")??)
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
