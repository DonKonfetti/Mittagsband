//! Darstellung des Fensters. Titelleiste und Seite folgen derselben Vorgabe. Die Seite erfährt sie vom
//! Programm: Im privaten Modus, den Windows hier verwendet, meldet WebView2 immer ein helles System.
use crate::app::lock;
use mittagsband_core::config::Theme;
use serde::Serialize;
use std::sync::Mutex;
use tauri::{Runtime, WebviewWindow, window::Color};

/// Gewählte Darstellung; kann von der gespeicherten abweichen, wenn das Speichern scheitert.
pub struct Chosen(Mutex<Look>);

#[derive(Clone, Copy)]
struct Look {
    theme: Theme,
    /// Ob das System dunkel ist, falls Tauri es nicht selbst weiß: unter Linux, siehe `portal.rs`.
    system: Option<bool>,
}

/// Antwort an die Seite.
#[derive(Debug, Serialize)]
pub struct Shown {
    theme: Theme,
    /// Was das Fenster gerade zeigt, bei „System“ also die Einstellung des Rechners.
    dark: bool,
}

impl Look {
    /// `None`: Tauri folgt dem System.
    fn native(self) -> Option<tauri::Theme> {
        let dark = match self.theme {
            Theme::System => self.system?,
            Theme::Light => false,
            Theme::Dark => true,
        };
        Some(if dark {
            tauri::Theme::Dark
        } else {
            tauri::Theme::Light
        })
    }
}

impl Chosen {
    pub fn new(theme: Theme) -> Self {
        let system = None;
        Self(Mutex::new(Look { theme, system }))
    }

    /// Vorgabe für ein neues Fenster.
    pub fn native(&self) -> Option<tauri::Theme> {
        lock(&self.0).native()
    }

    pub fn shown<R: Runtime>(&self, window: &WebviewWindow<R>) -> Shown {
        let look = *lock(&self.0);
        let native = look.native().map_or_else(|| window.theme(), Ok);
        Shown {
            theme: look.theme,
            dark: native.is_ok_and(|theme| theme == tauri::Theme::Dark),
        }
    }

    pub fn choose<R: Runtime>(&self, window: &WebviewWindow<R>, theme: Theme) {
        lock(&self.0).theme = theme;
        self.apply(window);
    }

    #[cfg(target_os = "linux")]
    pub fn know_system(&self, dark: bool) {
        lock(&self.0).system = Some(dark);
    }

    pub fn apply<R: Runtime>(&self, window: &WebviewWindow<R>) {
        if window.set_theme(self.native()).is_err() {
            tracing::warn!("Darstellung nicht gewechselt");
        }
        // Nicht jedes System meldet einen Wechsel, den das Programm selbst auslöst.
        self.show(window);
    }

    /// Fläche und Seite an das Fenster anpassen. Eine feste Wahl kennt die Seite schon; nur „System“
    /// muss sie erfahren. Vor dem Laden gibt es `systemTheme` nicht, dann fragt sie selbst nach.
    pub fn show<R: Runtime>(&self, window: &WebviewWindow<R>) {
        let Shown { theme, dark } = self.shown(window);
        paint(window, dark);
        if theme == Theme::System {
            let _ = window.eval(format!("window.systemTheme?.({dark})"));
        }
    }
}

/// Fläche hinter der Seite, bis diese gezeichnet ist: wie `--bg` in `style.css`. Ohne sie blitzt
/// ein dunkles Fenster beim Start weiß auf.
fn paint<R: Runtime>(window: &WebviewWindow<R>, dark: bool) {
    let color = if dark {
        Color(0x16, 0x1c, 0x27, 0xff)
    } else {
        Color(0xff, 0xff, 0xff, 0xff)
    };
    let _ = window.set_background_color(Some(color));
}
