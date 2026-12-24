use mittagsband_cli::{run_presented, terminal};
use mittagsband_core::context::Context;
use std::{
    io::{self, BufRead, IsTerminal, Read, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

struct Input<R> {
    inner: R,
    reading: Arc<AtomicBool>,
    ctx: Context,
}
impl<R> Input<R> {
    fn begin_read(&self) -> io::Result<()> {
        self.reading.store(true, Ordering::SeqCst);
        if self.ctx.is_cancelled() {
            self.reading.store(false, Ordering::SeqCst);
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Vorgang abgebrochen",
            ));
        }
        Ok(())
    }
}
impl<R: Read> Read for Input<R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.begin_read()?;
        let result = self.inner.read(b);
        self.reading.store(false, Ordering::SeqCst);
        result
    }
}
impl<R: BufRead> BufRead for Input<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        self.begin_read()?;
        let result = self.inner.fill_buf();
        self.reading.store(false, Ordering::SeqCst);
        result
    }
    fn consume(&mut self, n: usize) {
        self.inner.consume(n);
    }
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let ctx = Context::background();
    let reading = Arc::new(AtomicBool::new(false));
    let (signal_ctx, signal_reading) = (ctx.clone(), reading.clone());
    if let Err(err) = ctrlc::set_handler(move || {
        signal_ctx.cancel();
        if signal_reading.load(Ordering::SeqCst) {
            std::process::exit(130);
        }
    }) {
        eprintln!("Fehler: Signalbehandlung einrichten: {err}");
        std::process::exit(1);
    }
    let options = terminal::options(
        &args,
        io::stdout().is_terminal() && io::stderr().is_terminal(),
        &std::env::var("TERM").unwrap_or_default(),
        &std::env::var("NO_COLOR").unwrap_or_default(),
        terminal::terminal_columns(),
    );
    let presentation = terminal::Presentation::native(io::stdout(), io::stderr(), options);
    let (mut out, mut diagnostics) = (presentation.output(), presentation.diagnostics());
    let stdin = io::stdin();
    let interactive = stdin.is_terminal();
    let mut input = Input {
        inner: stdin.lock(),
        reading,
        ctx: ctx.clone(),
    };
    let result = run_presented(
        &ctx,
        &args,
        &mut input,
        &mut out,
        &mut diagnostics,
        interactive,
        Some(&presentation),
    )
    .and_then(|_| presentation.check());
    let code = match result {
        Ok(()) => 0,
        Err(err) => {
            let _ = writeln!(diagnostics, "Fehler: {err:#}");
            if err.is::<mittagsband_core::context::Cancelled>() || ctx.is_cancelled() {
                130
            } else {
                1
            }
        }
    };
    drop(out);
    drop(diagnostics);
    drop(presentation);
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;
    struct NeverRead;
    impl Read for NeverRead {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            panic!("cancelled input must not block")
        }
    }
    impl BufRead for NeverRead {
        fn fill_buf(&mut self) -> io::Result<&[u8]> {
            panic!("cancelled input must not block")
        }
        fn consume(&mut self, _: usize) {}
    }
    #[test]
    fn cancellation_between_prompt_precheck_and_read_does_not_block() {
        let ctx = Context::background();
        ctx.check().unwrap();
        ctx.cancel();
        let reading = Arc::new(AtomicBool::new(false));
        let mut input = Input {
            inner: NeverRead,
            reading: reading.clone(),
            ctx,
        };
        assert_eq!(
            input.read(&mut [0]).unwrap_err().kind(),
            io::ErrorKind::Interrupted
        );
        assert_eq!(
            input.fill_buf().unwrap_err().kind(),
            io::ErrorKind::Interrupted
        );
        assert!(!reading.load(Ordering::SeqCst));
    }
}
