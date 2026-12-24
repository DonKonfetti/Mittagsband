//! Optional terminal decoration and joined activity workers. Data output stays plain.
use mittagsband_core::context::Context;
use std::{
    io::{self, Write},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub color: bool,
    pub progress: bool,
    pub columns: usize,
}
pub fn options(
    args: &[String],
    terminals: bool,
    term: &str,
    no_color: &str,
    columns: usize,
) -> Options {
    if !terminals || term == "dumb" {
        return Options::default();
    }
    let Ok(global) = super::parse(args, &["data-dir", "db"], &["no-color", "no-progress"]) else {
        return Options::default();
    };
    let color = no_color.is_empty() && !global.boolean("no-color", false).unwrap_or(true);
    let mut progress = !global.boolean("no-progress", false).unwrap_or(true);
    let commands = &global.rest;
    if commands.is_empty() {
        progress = false;
    }
    if commands
        .first()
        .is_some_and(|s| matches!(s.as_str(), "export" | "licenses"))
        || commands.first().is_some_and(|s| s == "solver")
            && commands.get(1).is_some_and(|s| s == "status")
        || commands.iter().any(|s| {
            s == "--dry-run"
                || s == "-dry-run"
                || s.starts_with("--dry-run=")
                || s.starts_with("-dry-run=")
                || s == "--json"
                || s == "-json"
                || s.starts_with("--json=")
                || s.starts_with("-json=")
        })
    {
        return Options::default();
    }
    Options {
        color,
        progress: progress && columns >= 10,
        columns,
    }
}
struct State {
    out: Box<dyn Write + Send>,
    diagnostics: Box<dyn Write + Send>,
    options: Options,
    visible: bool,
    finished: bool,
    error: Option<String>,
    native: bool,
    ansi_ready: bool,
    #[cfg(windows)]
    console: Option<ConsoleGuard>,
}
#[derive(Clone)]
pub struct Presentation {
    state: Arc<Mutex<State>>,
}
#[derive(Clone)]
pub struct Writer {
    state: Arc<Mutex<State>>,
    diagnostic: bool,
}
pub struct Activity {
    stop: Option<mpsc::Sender<()>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl State {
    fn clear(&mut self) -> io::Result<()> {
        if self.visible {
            self.visible = false;
            self.diagnostics.write_all(b"\r\x1b[2K")?;
            self.diagnostics.flush()?;
        }
        Ok(())
    }
    fn remember(&mut self, result: &io::Result<()>) {
        if let Err(e) = result {
            self.error.get_or_insert_with(|| e.to_string());
        }
    }
}
impl Presentation {
    pub fn new(
        out: impl Write + Send + 'static,
        diagnostics: impl Write + Send + 'static,
        options: Options,
    ) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                out: Box::new(out),
                diagnostics: Box::new(diagnostics),
                options,
                visible: false,
                finished: false,
                error: None,
                native: false,
                ansi_ready: true,
                #[cfg(windows)]
                console: None,
            })),
        }
    }
    pub fn native(
        out: impl Write + Send + 'static,
        diagnostics: impl Write + Send + 'static,
        options: Options,
    ) -> Self {
        let result = Self::new(out, diagnostics, options);
        {
            let mut state = result.state.lock().expect("presentation lock");
            state.native = true;
            state.ansi_ready = !cfg!(windows);
        }
        result
    }
    /// Called after a download prompt, so interrupting the prompt needs no console cleanup.
    pub fn enable_native_ansi(&self) {
        let mut state = self.state.lock().expect("presentation lock");
        if !state.native || state.ansi_ready || (!state.options.color && !state.options.progress) {
            return;
        }
        #[cfg(windows)]
        {
            match ConsoleGuard::enable() {
                Some(guard) => {
                    state.console = Some(guard);
                    state.ansi_ready = true;
                }
                None => state.options = Options::default(),
            }
        }
        #[cfg(not(windows))]
        {
            state.ansi_ready = true;
        }
    }
    pub fn output(&self) -> Writer {
        Writer {
            state: self.state.clone(),
            diagnostic: false,
        }
    }
    pub fn diagnostics(&self) -> Writer {
        Writer {
            state: self.state.clone(),
            diagnostic: true,
        }
    }
    pub fn check(&self) -> anyhow::Result<()> {
        let state = self
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("Terminalsperre beschädigt"))?;
        if let Some(e) = &state.error {
            anyhow::bail!("Terminalausgabe: {e}");
        }
        Ok(())
    }
    pub fn start(&self, ctx: &Context, label: &str) -> Activity {
        self.enable_native_ansi();
        let mut state = self.state.lock().expect("presentation lock");
        if !state.options.progress {
            return Activity {
                stop: None,
                worker: None,
            };
        }
        state.finished = false;
        drop(state);
        let (ctx, label, state) = (ctx.clone(), label.to_owned(), self.state.clone());
        let (tx, rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            if rx.recv_timeout(Duration::from_millis(600)).is_ok() {
                return;
            }
            let mut frame = 0;
            loop {
                let mut p = state.lock().expect("presentation lock");
                if p.finished || p.error.is_some() || ctx.check().is_err() {
                    let clear = p.clear();
                    p.remember(&clear);
                    break;
                }
                let label: String = label
                    .chars()
                    .take(p.options.columns.saturating_sub(5))
                    .collect();
                let text = format!(
                    "\r\x1b[2K{} {label} …",
                    "|/-\\".chars().nth(frame % 4).unwrap()
                );
                let text = if p.options.color {
                    format!("\x1b[1;36m{text}\x1b[0m")
                } else {
                    text
                };
                p.visible = true;
                let result = p
                    .diagnostics
                    .write_all(text.as_bytes())
                    .and_then(|_| p.diagnostics.flush());
                p.remember(&result);
                drop(p);
                if rx.recv_timeout(Duration::from_millis(100)).is_ok() {
                    let mut p = state.lock().expect("presentation lock");
                    let result = p.clear();
                    p.remember(&result);
                    break;
                }
                frame += 1;
            }
        });
        Activity {
            stop: Some(tx),
            worker: Some(worker),
        }
    }
}
impl Drop for Activity {
    fn drop(&mut self) {
        if let Some(tx) = self.stop.take() {
            let _ = tx.send(());
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
impl Write for Writer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut p = self
            .state
            .lock()
            .map_err(|_| io::Error::other("Terminalsperre beschädigt"))?;
        let result = (|| {
            p.clear()?;
            p.finished = true;
            let text = if p.options.color && p.ansi_ready {
                decorate(&String::from_utf8_lossy(bytes)).into_bytes()
            } else {
                bytes.to_vec()
            };
            if self.diagnostic {
                p.diagnostics.write_all(&text)
            } else {
                p.out.write_all(&text)
            }
        })();
        p.remember(&result);
        result.map(|_| bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        let mut p = self
            .state
            .lock()
            .map_err(|_| io::Error::other("Terminalsperre beschädigt"))?;
        let result = if self.diagnostic {
            p.diagnostics.flush()
        } else {
            p.out.flush()
        };
        p.remember(&result);
        result
    }
}

#[cfg(windows)]
struct ConsoleGuard {
    modes: Vec<(u32, u32)>,
}
#[cfg(windows)]
impl ConsoleGuard {
    fn enable() -> Option<Self> {
        use windows_sys::Win32::System::Console::*;
        let mut guard = Self { modes: vec![] };
        for stream in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            let mut mode = 0;
            // SAFETY: borrowed standard handle; GetConsoleMode initializes mode on success.
            let handle = unsafe { GetStdHandle(stream) };
            if unsafe { GetConsoleMode(handle, &mut mode) } == 0 {
                return None;
            }
            if unsafe { SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) } == 0 {
                return None;
            }
            guard.modes.push((stream, mode));
        }
        Some(guard)
    }
}
#[cfg(windows)]
impl Drop for ConsoleGuard {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Console::*;
        for (stream, mode) in self.modes.iter().rev() {
            // SAFETY: restore modes on the same borrowed standard handles, never close them.
            unsafe {
                SetConsoleMode(GetStdHandle(*stream), *mode);
            }
        }
    }
}
fn decorate(text: &str) -> String {
    let mut result = String::new();
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches('\n');
        let trimmed = body.trim();
        let style = if trimmed.to_lowercase().starts_with("warnung:") {
            Some("\x1b[1;33m")
        } else if trimmed.starts_with("Fehler:") {
            Some("\x1b[1;31m")
        } else if trimmed == "Mittagsband – lokale Kursplanung" || trimmed.ends_with(':') {
            Some("\x1b[1;36m")
        } else {
            None
        };
        if let Some(style) = style {
            result.push_str(style);
            result.push_str(body);
            result.push_str("\x1b[0m");
        } else {
            let mut number = false;
            for c in body.chars() {
                let numeric = c.is_ascii_digit() || number && matches!(c, '.' | '/' | '-');
                if numeric && !number {
                    result.push_str("\x1b[1m");
                }
                if !numeric && number {
                    result.push_str("\x1b[0m");
                }
                result.push(c);
                number = numeric;
            }
            if number {
                result.push_str("\x1b[0m");
            }
        }
        if line.ends_with('\n') {
            result.push('\n');
        }
    }
    result
}

pub fn terminal_columns() -> usize {
    #[cfg(unix)]
    {
        let mut size = std::mem::MaybeUninit::<libc::winsize>::uninit();
        // SAFETY: ioctl receives writable storage of the documented winsize layout.
        if unsafe { libc::ioctl(libc::STDERR_FILENO, libc::TIOCGWINSZ, size.as_mut_ptr()) } == 0 {
            return unsafe { size.assume_init() }.ws_col as usize;
        }
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::*;
        let mut info = std::mem::MaybeUninit::<CONSOLE_SCREEN_BUFFER_INFO>::uninit();
        // SAFETY: standard error handle is borrowed; successful call initializes info.
        if unsafe { GetConsoleScreenBufferInfo(GetStdHandle(STD_ERROR_HANDLE), info.as_mut_ptr()) }
            != 0
        {
            let info = unsafe { info.assume_init() };
            return (info.srWindow.Right - info.srWindow.Left + 1) as usize;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn data_paths_are_plain_even_with_tty() {
        for args in [
            vec!["export", "--output", "-"],
            vec!["licenses"],
            vec!["solver", "status"],
            vec!["results", "--json=false"],
            vec!["analyze", "-json"],
            vec!["import", "--dry-run=true"],
            vec!["period", "create", "-dry-run"],
        ] {
            assert_eq!(
                options(
                    &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                    true,
                    "xterm",
                    "",
                    80
                ),
                Options::default()
            );
        }
    }
    #[test]
    fn terminals_and_env_gate_options() {
        let args = vec!["analyze".into()];
        assert!(!options(&args, false, "xterm", "", 80).color);
        assert!(!options(&args, true, "dumb", "", 80).progress);
        let o = options(&args, true, "xterm", "1", 80);
        assert!(!o.color && o.progress);
        assert!(!options(&args, true, "xterm", "", 5).progress);
    }
    #[test]
    fn decoration_does_not_erase_text() {
        let plain = "WARNUNG: Test\nFehler: Fehler\nKurslisten:\nScore 1/3\n";
        let decorated = decorate(plain);
        assert!(decorated.contains("\x1b[1;33m"));
        assert!(decorated.contains("\x1b[1m1/3\x1b[0m"));
    }
    #[test]
    fn worker_joins_and_output_errors_are_preserved() {
        struct Failed;
        impl Write for Failed {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::other("kaputt"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let p = Presentation::new(
            Failed,
            io::sink(),
            Options {
                progress: true,
                columns: 80,
                ..Default::default()
            },
        );
        let activity = p.start(&Context::background(), "Test");
        assert!(p.output().write_all(b"text").is_err());
        drop(activity);
        assert!(p.check().is_err());
    }
}
