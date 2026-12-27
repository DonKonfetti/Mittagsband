//! Öffnet die Projektseite im Standardbrowser. Die Adresse steht fest im Programm; die Oberfläche
//! kann keine andere vorgeben.
use anyhow::{Context as _, Result};
use tauri::WebviewWindow;

pub const PROJECT_PAGE: &str = env!("CARGO_PKG_REPOSITORY");

/// GTK verlangt den Fensterthread. Mit übergebenem Fenster meldete es unter Wayland immer Erfolg,
/// auch ohne Browser; deshalb `None`.
#[cfg(all(unix, not(target_os = "macos")))]
pub async fn open_project_page<R: tauri::Runtime>(window: &WebviewWindow<R>) -> Result<()> {
    let (sender, mut receiver) = tauri::async_runtime::channel(1);
    window.run_on_main_thread(move || {
        let shown = gtk::show_uri_on_window(None::<&gtk::Window>, PROJECT_PAGE, 0);
        let _ = sender.try_send(shown);
    })?;
    let shown = receiver.recv().await;
    Ok(shown.context("Der Fensterthread antwortet nicht.")??)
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
