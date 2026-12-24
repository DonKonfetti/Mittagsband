//! Eintrag im Anwendungsmenü unter Linux. GNOME zeigt unter Wayland nur damit das Programmsymbol.
use anyhow::{Context as _, Result, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

/// So meldet sich das Fenster beim Desktop; der Eintrag muss genauso heißen.
const NAME: &str = "mittagsband-desktop";

/// Nur auf ausdrücklichen Wunsch, denn der Eintrag liegt außerhalb des Datenordners.
pub fn install() -> Result<String> {
    ensure!(
        cfg!(target_os = "linux"),
        "Den Menüeintrag gibt es nur unter Linux."
    );
    let absolute = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let data = absolute("XDG_DATA_HOME")
        .or_else(|| absolute("HOME").map(|home| home.join(".local/share")))
        .context("Das Benutzerverzeichnis ist nicht bekannt.")?;
    // Ein AppImage läuft aus einem wechselnden Ordner; dauerhaft ist nur seine eigene Datei.
    let program = absolute("APPIMAGE").map_or_else(env::current_exe, Ok)?;
    let [entry, icon] = write(&data, &program)?;
    Ok(format!(
        "Mittagsband steht jetzt im Anwendungsmenü.\n\n  {}\n  {}\n\nZum Entfernen diese beiden Dateien löschen. Nach dem Verschieben des Programms erneut aufrufen.",
        entry.display(),
        icon.display()
    ))
}

fn write(data: &Path, program: &Path) -> Result<[PathBuf; 2]> {
    let entry = data.join("applications").join(format!("{NAME}.desktop"));
    let icons = data.join("icons/hicolor/256x256/apps");
    let icon = icons.join(format!("{NAME}.png"));
    let [command, picture] = [program, &icon].map(|path| {
        path.to_str()
            .filter(|p| !p.contains(['"', '`', '$', '\\']) && !p.contains(char::is_control))
            .with_context(|| format!("Der Pfad {} enthält Sonderzeichen.", path.display()))
    });
    let text = format!(
        "[Desktop Entry]\nType=Application\nName=Mittagsband\nComment=Schüler auf Kurse verteilen\nExec=\"{}\"\nIcon={}\nStartupWMClass={NAME}\nCategories=Education;\nTerminal=false\n",
        command?.replace('%', "%%"),
        picture?
    );
    fs::create_dir_all(&icons)?;
    fs::write(&icon, include_bytes!("../icons/icon.png"))?;
    fs::create_dir_all(data.join("applications"))?;
    fs::write(&entry, text)?;
    Ok([entry, icon])
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn menu_entry_names_the_program_and_its_icon() {
        let data = tempfile::tempdir().unwrap();
        let [entry, icon] = write(data.path(), "/opt/100% Schule/mittagsband".as_ref()).unwrap();
        assert!(entry.ends_with("applications/mittagsband-desktop.desktop"));
        assert!(fs::read(&icon).unwrap().starts_with(b"\x89PNG"));
        let text = fs::read_to_string(entry).unwrap();
        assert!(text.contains("\nExec=\"/opt/100%% Schule/mittagsband\"\n"));
        assert!(text.contains(&format!("\nIcon={}\n", icon.display())));
    }

    #[test]
    fn paths_that_would_break_the_entry_are_rejected() {
        let data = tempfile::tempdir().unwrap();
        for bad in ["/opt/a\"b", "/opt/$HOME", "/opt/a\nExec=b"] {
            assert!(write(data.path(), bad.as_ref()).is_err(), "{bad}");
        }
        assert!(fs::read_dir(data.path()).unwrap().next().is_none());
    }
}
