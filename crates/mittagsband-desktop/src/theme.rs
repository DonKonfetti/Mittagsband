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

    /// Fläche eines neuen Fensters. Das WebView braucht unter Windows einige hundert Millisekunden,
    /// so lange wäre es weiß. `None`: Erst das fertige Fenster weiß, ob das System dunkel ist.
    pub fn start_color(&self) -> Option<Color> {
        let dark = match self.native() {
            Some(theme) => theme == tauri::Theme::Dark,
            None => system_is_dark()?,
        };
        Some(surface(dark))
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
        let _ = window.set_background_color(Some(surface(dark)));
        if theme == Theme::System {
            let _ = window.eval(format!("window.systemTheme?.({dark})"));
        }
    }
}

/// Fläche hinter der Seite, bis diese gezeichnet ist: wie `--bg` in `style.css`. Ohne sie blitzt
/// ein dunkles Fenster beim Start weiß auf.
fn surface(dark: bool) -> Color {
    if dark {
        Color(0x16, 0x1c, 0x27, 0xff)
    } else {
        Color(0xff, 0xff, 0xff, 0xff)
    }
}

/// Einstellung des Systems, bevor es ein Fenster gibt. Tauri liest denselben Wert, verrät ihn aber
/// erst am Fenster.
#[cfg(windows)]
fn system_is_dark() -> Option<bool> {
    use windows_sys::{
        Win32::{Foundation::ERROR_SUCCESS, System::Registry::*},
        core::w,
    };
    let mut light = 0u32;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut light).cast(),
            &mut size,
        )
    };
    (status == ERROR_SUCCESS).then_some(light == 0)
}
#[cfg(not(windows))]
fn system_is_dark() -> Option<bool> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_window_starts_in_the_chosen_color() {
        let color = |theme, system| Chosen(Mutex::new(Look { theme, system })).start_color();
        let (dark, light) = (Some(surface(true)), Some(surface(false)));
        for system in [None, Some(false), Some(true)] {
            assert_eq!(color(Theme::Dark, system), dark);
            assert_eq!(color(Theme::Light, system), light);
        }
        assert_eq!(color(Theme::System, Some(true)), dark);
        assert_eq!(color(Theme::System, Some(false)), light);
        assert_eq!(color(Theme::System, None), system_is_dark().map(surface));
    }

    #[test]
    fn the_surface_matches_the_page() {
        let css = include_str!("../ui/style.css");
        let page = |start: &str| {
            let rule = css.split_once(start).unwrap().1;
            let color = rule.split_once("--bg:").unwrap().1;
            color.split_once(';').unwrap().0.to_owned()
        };
        let Color(r, g, b, _) = surface(true);
        assert_eq!(
            page(":root[data-theme=dark]{"),
            format!("#{r:02x}{g:02x}{b:02x}")
        );
        assert_eq!(page(":root{"), "#fff");
        assert_eq!(surface(false), Color(0xff, 0xff, 0xff, 0xff));
    }
}
