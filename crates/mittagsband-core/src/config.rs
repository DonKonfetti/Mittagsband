//! Local settings with private creation and bounded time budgets.
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub time_budget_seconds: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub solver_path: String,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            time_budget_seconds: 60,
            solver_path: String::new(),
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
    let path = dir.as_ref().join("config.json");
    let bytes = match fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(e) => return Err(e).with_context(|| format!("Konfiguration {:?} lesen", path)),
    };
    if bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
        bail!("Konfiguration {:?} muss ein JSON-Objekt sein", path)
    }
    let fields: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(&bytes)
        .with_context(|| format!("Konfiguration {:?} dekodieren", path))?;
    for (name, value) in &fields {
        if value.is_null() {
            bail!("Konfiguration {:?}: {name} darf nicht null sein", path)
        }
    }
    let c: Config = serde_json::from_slice(&bytes)
        .with_context(|| format!("Konfiguration {:?} dekodieren", path))?;
    budget(c.time_budget_seconds).with_context(|| format!("Konfiguration {:?}", path))?;
    Ok(c)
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
    let path = dir.join("config.json");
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
    let mut b = serde_json::to_vec_pretty(&Config::default())?;
    b.push(b'\n');
    f.write_all(&b)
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
        let p = d.join("config.json");
        fs::write(&p, "{").unwrap();
        let e = load(&d).unwrap_err();
        assert!(e.to_string().contains(&format!("{p:?}")));
        assert!(e.downcast_ref::<serde_json::Error>().is_some());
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
        let custom = br#"{"time_budget_seconds":90,"solver_path":"highs"}"#;
        fs::write(d.join("config.json"), custom).unwrap();
        init(&d).unwrap();
        assert_eq!(fs::read(d.join("config.json")).unwrap(), custom);
        assert_eq!(load(&d).unwrap().solver_path, "highs");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(d.join("config.json"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
        fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn invalid_settings() {
        let d = temp();
        for content in [
            r#"{"time_budget_seconds":0}"#,
            r#"{"time_budget_seconds":-1}"#,
            r#"{"time_budget_seconds":0.5}"#,
            "{",
            r#"{"solver_path":true}"#,
            r#"{"strict_improt":true}"#,
            "null",
            r#"{"solver_path":null}"#,
            r#"{"time_budget_seconds":null}"#,
            "{} {}",
        ] {
            fs::write(d.join("config.json"), content).unwrap();
            assert!(load(&d).is_err(), "{content}");
        }
        fs::write(d.join("config.json"), "{}").unwrap();
        assert_eq!(load(&d).unwrap(), Config::default());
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
