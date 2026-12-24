//! Die Projektseite von HiGHS im normalen Browser öffnen; das eigene Fenster lädt nie Seiten.

use anyhow::Result;

/// Fest hinterlegt: Die Oberfläche kann keine andere Adresse öffnen.
pub const HIGHS_PAGE: &str = "https://github.com/ERGO-Code/HiGHS";

pub fn open_highs_page() -> Result<()> {
    platform::open(HIGHS_PAGE)
}

#[cfg(windows)]
mod platform {
    use anyhow::{Result, ensure};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    };

    /// Ohne Hilfsprogramm, das auch neben der EXE liegen könnte, und mit auswertbarem Ergebnis.
    pub fn open(url: &str) -> Result<()> {
        let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
        let (verb, url) = (wide("open"), wide(url));
        // SAFETY: Beide Zeichenketten enden mit null und bleiben bis nach dem Aufruf gültig.
        // Eine erfolgreiche COM-Initialisierung wird im selben Thread wieder beendet.
        let code = unsafe {
            let com = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
            let code = ShellExecuteW(
                null_mut(),
                verb.as_ptr(),
                url.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            );
            if com >= 0 {
                CoUninitialize();
            }
            code as isize
        };
        ensure!(code > 32, "Browser starten: Windows-Fehler {code}");
        Ok(())
    }
}

#[cfg(unix)]
mod platform {
    use anyhow::{Context as _, Result, ensure};
    use std::{
        process::{Command, Stdio},
        thread,
        time::{Duration, Instant},
    };

    /// Mancher Aufruf endet erst mit dem Browser. Was bis dahin nicht scheitert, gilt als geöffnet.
    const PATIENCE: Duration = Duration::from_secs(2);

    pub fn open(url: &str) -> Result<()> {
        run(command().arg(url))
    }

    pub fn run(command: &mut Command) -> Result<()> {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("Browser starten")?;
        let end = Instant::now() + PATIENCE;
        while Instant::now() < end {
            if let Some(status) = child.try_wait()? {
                ensure!(status.success(), "Browser starten: {status}");
                return Ok(());
            }
            thread::sleep(Duration::from_millis(20));
        }
        thread::spawn(move || child.wait());
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn command() -> Command {
        Command::new("/usr/bin/open")
    }

    #[cfg(not(target_os = "macos"))]
    fn command() -> Command {
        let mut command = Command::new("xdg-open");
        // Im AppImage verweisen Suchpfade auf mitgelieferte Bibliotheken; der Browser braucht seine eigenen.
        if let Some(bundle) = std::env::var_os("APPDIR").filter(|b| !b.is_empty()) {
            for (name, value) in std::env::vars_os() {
                match outside(&value, bundle.as_ref()) {
                    Some(rest) if rest.is_empty() => command.env_remove(name),
                    Some(rest) => command.env(name, rest),
                    None => continue,
                };
            }
        }
        command
    }

    /// Suchpfad ohne die Einträge aus `bundle`; `None`, wenn keiner darin liegt.
    #[cfg(not(target_os = "macos"))]
    pub fn outside(
        value: &std::ffi::OsStr,
        bundle: &std::path::Path,
    ) -> Option<std::ffi::OsString> {
        let all: Vec<_> = std::env::split_paths(value).collect();
        let rest: Vec<_> = all.iter().filter(|p| !p.starts_with(bundle)).collect();
        (rest.len() < all.len()).then(|| std::env::join_paths(rest).unwrap_or_default())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::platform::{outside, run};
    use std::{
        process::Command,
        time::{Duration, Instant},
    };

    #[test]
    fn failures_are_noticed_and_long_running_browsers_are_not_awaited() {
        assert!(run(&mut Command::new("/gibt/es/nicht")).is_err());
        assert!(run(&mut Command::new("false")).is_err());
        assert!(run(&mut Command::new("true")).is_ok());
        let start = Instant::now();
        assert!(run(Command::new("sleep").arg("4")).is_ok());
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn bundled_search_paths_are_not_passed_on() {
        let strip = |v: &str| outside(v.as_ref(), "/tmp/.mount_x".as_ref());
        assert_eq!(strip("/usr/lib:/opt"), None);
        assert_eq!(strip("/tmp/.mount_x/lib").unwrap(), "");
        assert_eq!(strip("/tmp/.mount_x/lib:/usr/lib").unwrap(), "/usr/lib");
    }
}
