//! Local settings with private creation and bounded time budgets.
use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};
use toml_edit::Document;

/// Name of the settings file in the data directory. Users edit it by hand.
pub const FILE: &str = "config.toml";
const TIME_BUDGET: &str = "time_budget_seconds";
/// Contents of a new file. The values are those of [`Config::default`].
const TEMPLATE: &str = "\
# Einstellungen von Mittagsband

# Rechenzeit einer Verteilung in Sekunden
time_budget_seconds = 60
";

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
        } else {
            config.unknown.push(key.into());
        }
    }
    budget(config.time_budget_seconds)?;
    Ok(config)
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
        let text =
            "theme = \"dark\"\ntime_budget_seconds = 90\ntime_budget_secnds = 5\n[neu]\nx = 1\n";
        let config = parse(text).unwrap();
        assert_eq!(config.time_budget_seconds, 90);
        assert_eq!(config.unknown, ["theme", "time_budget_secnds", "neu"]);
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
