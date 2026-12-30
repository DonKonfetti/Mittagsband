//! Helle oder dunkle Darstellung des Linux-Desktops, erfragt beim Portal. Tauri bräuchte dafür
//! `libdbus` als weitere Systembibliothek; GIO ist mit GTK ohnehin geladen.
use gtk::{
    gio,
    glib::{Variant, VariantTy, prelude::*},
};
use std::{cell::Cell, rc::Rc};

const NAME: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.portal.Settings";
const GROUP: &str = "org.freedesktop.appearance";
const KEY: &str = "color-scheme";
/// So lange wartet der Start höchstens; `watch` fragt danach noch einmal ohne Eile.
const PATIENCE_MS: i32 = 500;

/// Vor dem Öffnen des Fensters. Ohne Portal oder rechtzeitige Antwort gilt Hell.
pub fn is_dark() -> bool {
    let ask = || {
        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
        bus.call_sync(
            Some(NAME),
            PATH,
            INTERFACE,
            "Read",
            Some(&(GROUP, KEY).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            PATIENCE_MS,
            gio::Cancellable::NONE,
        )
    };
    ask().is_ok_and(|answer| prefers_dark(&answer.child_value(0)))
}

/// Meldet den aktuellen Wert und jede Änderung. Im Fensterthread aufrufen.
pub fn watch(changed: impl Fn(bool) + Clone + 'static) {
    gio::bus_get(gio::BusType::Session, gio::Cancellable::NONE, move |bus| {
        let Ok(bus) = bus else { return };
        let signal = changed.clone();
        // Was das Signal meldet, ist neuer als eine Antwort, die noch aussteht.
        let signalled = Rc::new(Cell::new(false));
        let first = signalled.clone();
        let subscription = bus.subscribe_to_signal(
            Some(NAME),
            Some(INTERFACE),
            Some("SettingChanged"),
            Some(PATH),
            Some(GROUP),
            gio::DBusSignalFlags::NONE,
            move |change| {
                let values = change.parameters;
                if values.n_children() == 3 && values.child_value(1).str() == Some(KEY) {
                    signalled.set(true);
                    signal(prefers_dark(&values.child_value(2)));
                }
            },
        );
        // Gilt bis zum Programmende.
        std::mem::forget(subscription);
        bus.call(
            Some(NAME),
            PATH,
            INTERFACE,
            "Read",
            Some(&(GROUP, KEY).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            -1,
            gio::Cancellable::NONE,
            move |answer| {
                if let Ok(answer) = answer
                    && !first.get()
                {
                    changed(prefers_dark(&answer.child_value(0)));
                }
            },
        );
    });
}

/// 1 heißt dunkel, 2 hell und 0 ohne Vorliebe. `Read` verpackt den Wert doppelt, das Signal einfach.
fn prefers_dark(value: &Variant) -> bool {
    let mut value = value.clone();
    while value.is_type(VariantTy::VARIANT)
        && let Some(inner) = value.as_variant()
    {
        value = inner;
    }
    value.get::<u32>() == Some(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, process::Command};

    #[test]
    fn only_the_explicit_preference_is_dark() {
        for (value, dark) in [(0u32, false), (1, true), (2, false), (7, false)] {
            let once = value.to_variant().to_variant();
            assert_eq!(prefers_dark(&once), dark, "{value}");
            assert_eq!(prefers_dark(&once.to_variant()), dark, "{value}");
        }
        assert!(!prefers_dark(&"1".to_variant()));
    }

    #[test]
    fn portal_values_do_not_log_glib_criticals() {
        // GLib-CRITICAL nur im eigenen Testprozess als fatal behandeln.
        let test = "portal::tests::only_the_explicit_preference_is_dark";
        let output = Command::new(env::current_exe().unwrap())
            .args(["--exact", test])
            .env("G_DEBUG", "fatal-criticals")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains(test),
            "Portaltest fehlgeschlagen ({})\n{stdout}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
