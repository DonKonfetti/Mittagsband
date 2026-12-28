//! Darstellung des Fensters. Titelleiste und Seite folgen derselben Vorgabe. Die Seite erfährt sie vom
//! Programm: Im privaten Modus, den Windows hier verwendet, meldet WebView2 immer ein helles System.
use crate::app::lock;
use mittagsband_core::config::Theme;
use std::sync::Mutex;
use tauri::{Runtime, WebviewWindow, window::Color};

/// Gewählte Darstellung; kann von der gespeicherten abweichen, wenn das Speichern scheitert.
pub struct Chosen(Mutex<Theme>);

impl Chosen {
    pub fn new(theme: Theme) -> Self {
        Self(Mutex::new(theme))
    }

    pub fn apply<R: Runtime>(&self, window: &WebviewWindow<R>, theme: Theme) {
        *lock(&self.0) = theme;
        set(window, theme);
        // Nicht jedes System meldet einen Wechsel, den das Programm selbst auslöst.
        show(window, is_dark(window));
    }

    /// Das System hat gewechselt. Unter Linux überschreibt das auch eine fest gewählte Darstellung.
    pub fn changed<R: Runtime>(&self, window: &WebviewWindow<R>, shown: tauri::Theme) {
        let chosen = *lock(&self.0);
        if native(chosen).is_some_and(|wanted| wanted != shown) {
            set(window, chosen);
        } else {
            show(window, shown == tauri::Theme::Dark);
        }
    }
}

fn set<R: Runtime>(window: &WebviewWindow<R>, theme: Theme) {
    if window.set_theme(native(theme)).is_err() {
        tracing::warn!("Darstellung nicht gewechselt");
    }
}

/// Vor dem Laden gibt es `showTheme` noch nicht; die Seite fragt dann selbst nach.
fn show<R: Runtime>(window: &WebviewWindow<R>, dark: bool) {
    paint(window, dark);
    let _ = window.eval(format!("window.showTheme?.({dark})"));
}

/// Was das Fenster gerade zeigt, bei „System“ also die Einstellung des Rechners.
pub fn is_dark<R: Runtime>(window: &WebviewWindow<R>) -> bool {
    window
        .theme()
        .is_ok_and(|theme| theme == tauri::Theme::Dark)
}

/// `None`: Vorgabe des Systems.
pub fn native(theme: Theme) -> Option<tauri::Theme> {
    match theme {
        Theme::System => None,
        Theme::Light => Some(tauri::Theme::Light),
        Theme::Dark => Some(tauri::Theme::Dark),
    }
}

/// Fläche hinter der Seite, bis diese gezeichnet ist: wie `--bg` in `style.css`. Ohne sie blitzt
/// ein dunkles Fenster beim Start weiß auf.
pub fn paint<R: Runtime>(window: &WebviewWindow<R>, dark: bool) {
    let color = if dark {
        Color(0x16, 0x1c, 0x27, 0xff)
    } else {
        Color(0xff, 0xff, 0xff, 0xff)
    };
    let _ = window.set_background_color(Some(color));
}
