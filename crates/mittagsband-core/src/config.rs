//! Local settings with private creation and bounded time budgets.
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};
use toml_edit::{Document, DocumentMut, Item, Value};

/// Name of the settings file in the data directory. Users may edit it by hand.
pub const FILE: &str = "config.toml";
const TIME_BUDGET: &str = "time_budget_seconds";
const THEME: &str = "theme";
/// Some editors put it at the beginning of the file.
const BOM: char = '\u{feff}';
/// Contents of a new file. The values are those of [`Config::default`].
const TEMPLATE: &str = "\
# Einstellungen von Mittagsband

# Rechenzeit einer Verteilung in Sekunden
time_budget_seconds = 60

# Darstellung der Oberfläche: \"system\", \"light\" (hell) oder \"dark\" (dunkel)
theme = \"system\"
";

/// Appearance of the desktop interface. The other programs ignore it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    /// Follow the operating system.
    #[default]
    System,
    Light,
    Dark,
}
impl Theme {
    const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Config {
    pub time_budget_seconds: i64,
    /// Ignored keys: misspelled or from another version of the program.
    #[serde(skip)]
    pub unknown: Vec<String>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            time_budget_seconds: 60,
            unknown: vec![],
        }
    }
}
pub fn directory(override_dir: &str) -> Result<PathBuf> {
    if !override_dir.is_empty() {
        let p = Path::new(override_dir);
        let absolute = if p.is_absolute() {
            p.to_path_buf()
        } else {
            std::env::current_dir()
                .context("Datenverzeichnis auflösen")?
                .join(p)
        };
        let mut cleaned = PathBuf::new();
        for component in absolute.components() {
            match component {
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir => {
                    cleaned.pop();
                }
                other => cleaned.push(other.as_os_str()),
            }
        }
        return Ok(cleaned);
    }
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .filter(|s| !s.is_empty())
        .context("Benutzerverzeichnis ermitteln")?;
    Ok(PathBuf::from(home).join(".mittagsband"))
}
pub fn budget(seconds: i64) -> Result<Duration> {
    let maximum = i64::MAX / 1_000_000_000;
    if seconds <= 0 || seconds > maximum {
        bail!("time_budget_seconds muss positiv sein und darf höchstens {maximum} betragen")
    }
    Ok(Duration::from_secs(seconds as u64))
}
pub fn load(dir: impl AsRef<Path>) -> Result<Config> {
    let path = dir.as_ref().join(FILE);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(e) => return Err(e).with_context(|| format!("Konfiguration {:?} lesen", path)),
    };
    parse(&text).with_context(|| format!("Konfiguration {:?}", path))
}
fn parse(text: &str) -> Result<Config> {
    let document = Document::parse(text).context("Kein gültiges TOML")?;
    let mut config = Config::default();
    for (key, item) in document.iter() {
        if key == TIME_BUDGET {
            let seconds = item.as_integer();
            config.time_budget_seconds =
                seconds.with_context(|| format!("{TIME_BUDGET} muss eine ganze Zahl sein"))?;
        } else if key != THEME {
            config.unknown.push(key.into());
        }
    }
    budget(config.time_budget_seconds)?;
    Ok(config)
}
/// Other mistakes in the file do not matter here: they must not keep the window from opening.
pub fn theme(dir: impl AsRef<Path>) -> Theme {
    let text = fs::read_to_string(dir.as_ref().join(FILE)).unwrap_or_default();
    let Ok(document) = Document::parse(text) else {
        return Theme::default();
    };
    let name = document.get(THEME).and_then(|item| item.as_str());
    let known = Theme::ALL.into_iter().find(|t| Some(t.name()) == name);
    known.unwrap_or_default()
}
/// Creates the file if necessary. Comments and all other settings stay as they are; a file that
/// is not valid TOML is not changed.
pub fn save_theme(dir: impl AsRef<Path>, theme: Theme) -> Result<()> {
    init(&dir)?;
    let path = dir.as_ref().join(FILE);
    let failed = || format!("Konfiguration {path:?} ändern");
    // The file may be a link; replacing it would cut the connection.
    let target = path.canonicalize().with_context(failed)?;
    // Someone may be editing the file: start again if it changes in the meantime.
    for _ in 0..5 {
        let old = fs::read_to_string(&target).with_context(failed)?;
        let new = with_theme(&old, theme).with_context(failed)?;
        if replace(&target, &old, &new).with_context(failed)? {
            return Ok(());
        }
    }
    bail!("Konfiguration {path:?} wird gerade von einem anderen Programm geändert")
}
fn with_theme(text: &str, theme: Theme) -> Result<String> {
    let mut document: DocumentMut = text.parse().context("Kein gültiges TOML")?;
    let mut value = Value::from(theme.name());
    match document.get(THEME) {
        None => {}
        Some(Item::Value(old)) if !old.is_inline_table() && !old.is_array() => {
            *value.decor_mut() = old.decor().clone();
        }
        Some(_) => bail!("{THEME} ist eine Tabelle oder Liste statt eines Textes"),
    }
    document[THEME] = value.into();
    let mut new = document.to_string();
    // `toml_edit` writes neither of them back.
    if text.contains("\r\n") {
        new = new.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    if text.starts_with(BOM) {
        new.insert(0, BOM);
    }
    Ok(new)
}
/// Readers see either the old or the new contents. `false`: The file no longer contains `old`.
fn replace(path: &Path, old: &str, text: &str) -> Result<bool> {
    let parent = path.parent().context("Verzeichnis fehlt")?;
    let mut file = tempfile::NamedTempFile::with_prefix_in(".config-", parent)?;
    file.write_all(text.as_bytes())?;
    #[cfg(unix)]
    file.as_file()
        .set_permissions(fs::metadata(path)?.permissions())?;
    crate::application::files::sync(file.as_file())?;
    if fs::read(path)? != old.as_bytes() {
        return Ok(false);
    }
    file.persist(path)?;
    Ok(true)
}
pub fn init(dir: impl AsRef<Path>) -> Result<()> {
    let dir = dir.as_ref();
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(dir)
        .with_context(|| format!("Datenverzeichnis {:?} anlegen", dir))?;
    let path = dir.join(FILE);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut f = match options.open(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(()),
        Err(e) => return Err(e).with_context(|| format!("Konfiguration {:?} anlegen", path)),
    };
    f.write_all(TEMPLATE.as_bytes())
        .with_context(|| format!("Konfiguration {:?} schreiben", path))?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn temp() -> PathBuf {
        static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let p = std::env::temp_dir().join(format!(
            "mittagsband-config-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }
    #[test]
    fn directory_override() {
        assert_eq!(
            directory("relative/data with spaces").unwrap(),
            std::env::current_dir()
                .unwrap()
                .join("relative/data with spaces")
        );
        assert_eq!(
            directory("relative/../data").unwrap(),
            std::env::current_dir().unwrap().join("data")
        );
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap();
        assert_eq!(
            directory("").unwrap(),
            PathBuf::from(home).join(".mittagsband")
        );
    }
    #[test]
    fn errors_preserve_path_and_cause() {
        let d = temp().join("nested\\directory");
        fs::create_dir_all(&d).unwrap();
        let p = d.join(FILE);
        fs::write(&p, "[").unwrap();
        let e = load(&d).unwrap_err();
        assert!(e.to_string().contains(&format!("{p:?}")));
        assert!(e.downcast_ref::<toml_edit::TomlError>().is_some());
        fs::remove_dir_all(d.parent().unwrap()).unwrap();
    }
    #[test]
    fn budgets() {
        assert_eq!(budget(60).unwrap(), Duration::from_secs(60));
        assert!(budget(i64::MAX / 1_000_000_000).is_ok());
        for n in [0, -1, i64::MAX / 1_000_000_000 + 1] {
            assert!(budget(n).is_err())
        }
    }
    #[test]
    fn config_load_and_preservation() {
        let d = temp();
        assert_eq!(load(&d).unwrap(), Config::default());
        init(&d).unwrap();
        assert_eq!(load(&d).unwrap(), Config::default());
        let custom = b"# Mein Wert\ntime_budget_seconds = 90 # Sekunden\n";
        fs::write(d.join(FILE), custom).unwrap();
        init(&d).unwrap();
        assert_eq!(fs::read(d.join(FILE)).unwrap(), custom);
        assert_eq!(load(&d).unwrap().time_budget_seconds, 90);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(d.join(FILE)).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn invalid_settings() {
        let d = temp();
        for content in [
            "time_budget_seconds = 0",
            "time_budget_seconds = -1",
            "time_budget_seconds = 0.5",
            "time_budget_seconds = \"60\"",
            "time_budget_seconds = 9223372036854775807",
            "time_budget_seconds = 9223372036854775808",
            "time_budget_seconds = 60\ntime_budget_seconds = 90",
            "[time_budget_seconds]",
            "time_budget_seconds =",
            "[",
            "{\"time_budget_seconds\": 60}",
        ] {
            fs::write(d.join(FILE), content).unwrap();
            assert!(load(&d).is_err(), "{content}");
        }
        fs::write(d.join(FILE), b"# gr\xfcn").unwrap();
        assert!(load(&d).is_err());
        fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn defaults_apply_to_missing_settings() {
        for content in [
            "",
            "# time_budget_seconds = 5",
            "\u{feff}time_budget_seconds = 60\r\n",
        ] {
            assert_eq!(parse(content).unwrap(), Config::default(), "{content}");
        }
        assert_eq!(parse(TEMPLATE).unwrap(), Config::default());
    }
    #[test]
    fn unknown_settings_are_ignored_and_named() {
        let text = "farbe = 1\ntheme = 7\ntime_budget_seconds = 90\ntime_budget_secnds = 5\n[neu]\nx = 1\n";
        let config = parse(text).unwrap();
        assert_eq!(config.time_budget_seconds, 90);
        assert_eq!(config.unknown, ["farbe", "time_budget_secnds", "neu"]);
        assert!(!serde_json::to_string(&config).unwrap().contains("farbe"));
    }
    #[test]
    fn an_unusable_theme_follows_the_system() {
        let d = temp();
        assert_eq!(theme(&d), Theme::System);
        for (content, expected) in [
            ("theme = \"dark\"", Theme::Dark),
            ("time_budget_seconds = 0\ntheme = \"light\"", Theme::Light),
            ("theme = \"system\"", Theme::System),
            ("theme = \"Dark\"", Theme::System),
            ("theme = 1", Theme::System),
            ("[theme]\ndark = true", Theme::System),
            ("theme = \"dark\"\n[", Theme::System),
        ] {
            fs::write(d.join(FILE), content).unwrap();
            assert_eq!(theme(&d), expected, "{content}");
        }
        fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn saving_the_theme_keeps_everything_else() {
        let d = temp().join("neu");
        save_theme(&d, Theme::Dark).unwrap();
        assert_eq!(theme(&d), Theme::Dark);
        let expected = TEMPLATE.replace("theme = \"system\"", "theme = \"dark\"");
        assert_eq!(fs::read_to_string(d.join(FILE)).unwrap(), expected);
        assert_eq!(load(&d).unwrap(), Config::default());
        for (before, after) in [
            (
                "# Kopf\ntheme   =  \"dark\" # abends\nfremd = [1,  2]\n[neu]\nx = 1 # y\n",
                "# Kopf\ntheme   =  \"light\" # abends\nfremd = [1,  2]\n[neu]\nx = 1 # y\n",
            ),
            (
                "time_budget_seconds = 0 # falsch\n[neu]\nx = 1\n",
                "time_budget_seconds = 0 # falsch\ntheme = \"light\"\n[neu]\nx = 1\n",
            ),
            ("", "theme = \"light\"\n"),
            (
                "\u{feff}# Kopf\r\ntheme = \"dark\"\r\n[neu]\r\nx = 1\r\n",
                "\u{feff}# Kopf\r\ntheme = \"light\"\r\n[neu]\r\nx = 1\r\n",
            ),
        ] {
            fs::write(d.join(FILE), before).unwrap();
            save_theme(&d, Theme::Light).unwrap();
            assert_eq!(fs::read_to_string(d.join(FILE)).unwrap(), after);
        }
        // Not even a single file is left over.
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1);
        fs::remove_dir_all(d.parent().unwrap()).unwrap();
    }
    #[test]
    fn saving_the_theme_leaves_an_unreadable_file_alone() {
        let d = temp();
        for content in [
            "theme = \"dark\"\n[",
            "# Notiz\n[theme]\nx = 1\n",
            "theme = { dark = true }\n",
            "theme = [\"dark\"]\n",
            "theme.x = 1\n",
        ] {
            fs::write(d.join(FILE), content).unwrap();
            assert!(save_theme(&d, Theme::Light).is_err(), "{content}");
            assert_eq!(fs::read_to_string(d.join(FILE)).unwrap(), content);
        }
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1);
        fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn a_file_changed_in_the_meantime_is_not_replaced() {
        let d = temp();
        let path = d.join(FILE);
        fs::write(&path, "time_budget_seconds = 90\n").unwrap();
        assert!(!replace(&path, "time_budget_seconds = 60\n", "theme = \"dark\"\n").unwrap());
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text, "time_budget_seconds = 90\n");
        assert!(replace(&path, &text, "theme = \"dark\"\n").unwrap());
        assert_eq!(theme(&d), Theme::Dark);
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1);
        fs::remove_dir_all(d).unwrap();
    }
    #[cfg(unix)]
    #[test]
    fn saving_the_theme_keeps_links_and_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let d = temp();
        let target = d.join("anderswo.toml");
        fs::write(&target, "").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink(&target, d.join(FILE)).unwrap();
        save_theme(&d, Theme::Dark).unwrap();
        assert!(fs::symlink_metadata(d.join(FILE)).unwrap().is_symlink());
        assert_eq!(fs::read_to_string(&target).unwrap(), "theme = \"dark\"\n");
        let mode = fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
        fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn init_rejects_file() {
        let d = temp();
        let file = d.join("file");
        fs::write(&file, "keep").unwrap();
        assert!(init(&file).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "keep");
        fs::remove_dir_all(d).unwrap();
    }
}
