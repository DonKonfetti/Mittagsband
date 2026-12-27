//! `stdout` gehört allein dem Protokoll. HiGHS rechnet im selben Prozess und schreibt in einzelnen
//! Fehlerpfaden trotzdem dorthin; eine fremde Zeile könnte den Agenten die Verbindung kosten.
use crate::plans::lock;
use std::{
    fs::File,
    io::{self, Read, Write},
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    sync::mpsc::{self, UnboundedReceiver},
};

/// Eingabe, die ein eigener Thread vorausliest. So kommt ihr Ende auch an, wenn `rmcp` gerade
/// nicht liest, weil es auf eine Antwort wartet, die niemand abholt.
pub struct Input {
    chunks: UnboundedReceiver<Vec<u8>>,
    /// Noch nicht weitergegeben.
    rest: Vec<u8>,
}

impl Input {
    pub fn new(
        mut source: impl Read + Send + 'static,
        ended: impl FnOnce() + Send + 'static,
    ) -> io::Result<Self> {
        let (sender, chunks) = mpsc::unbounded_channel();
        let read = move || {
            let mut buffer = [0; 8192];
            loop {
                match source.read(&mut buffer) {
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Ok(0) | Err(_) => break,
                    // Fehlt der Empfänger, endet das Programm schon.
                    Ok(length) => drop(sender.send(buffer[..length].to_vec())),
                }
            }
            ended();
        };
        std::thread::Builder::new()
            .name("eingabe".into())
            .spawn(read)?;
        let rest = vec![];
        Ok(Self { chunks, rest })
    }
}

impl AsyncRead for Input {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.rest.is_empty() {
            match self.chunks.poll_recv(context) {
                Poll::Ready(Some(chunk)) => self.rest = chunk,
                Poll::Ready(None) => return Poll::Ready(Ok(())),
                Poll::Pending => return Poll::Pending,
            }
        }
        let length = self.rest.len().min(buffer.remaining());
        buffer.put_slice(&self.rest[..length]);
        self.rest.drain(..length);
        Poll::Ready(Ok(()))
    }
}

/// Wann zuletzt jemand etwas von der Ausgabe abgeholt hat.
#[derive(Clone)]
pub struct Progress(Arc<Mutex<Instant>>);

impl Progress {
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(Instant::now())))
    }

    pub fn note(&self) {
        *lock(&self.0) = Instant::now();
    }

    /// Kehrt zurück, sobald so lange nichts mehr abgeholt wurde.
    pub async fn stalled(&self, patience: Duration) {
        loop {
            let left = patience.saturating_sub(lock(&self.0).elapsed());
            if left.is_zero() {
                return;
            }
            tokio::time::sleep(left).await;
        }
    }
}

/// So viel geht auf einmal hinaus. Größere Stücke verbärgen, dass jemand langsam liest.
const PART: usize = 4096;

/// Ausgabe, die meldet, wenn niemand mehr zuhört.
pub struct Output<W, F> {
    inner: W,
    progress: Progress,
    broken: Option<F>,
}

impl<W, F: FnOnce()> Output<W, F> {
    pub fn new(inner: W, progress: Progress, broken: F) -> Self {
        Self {
            inner,
            progress,
            broken: Some(broken),
        }
    }

    fn checked<T>(&mut self, result: Poll<io::Result<T>>) -> Poll<io::Result<T>> {
        match &result {
            Poll::Pending => {}
            Poll::Ready(Ok(_)) => self.progress.note(),
            Poll::Ready(Err(_)) => {
                if let Some(broken) = self.broken.take() {
                    broken();
                }
            }
        }
        result
    }
}

impl<W: AsyncWrite + Unpin, F: FnOnce() + Unpin> AsyncWrite for Output<W, F> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.inner).poll_write(context, &bytes[..bytes.len().min(PART)]);
        self.checked(result)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        let result = Pin::new(&mut self.inner).poll_flush(context);
        self.checked(result)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        let result = Pin::new(&mut self.inner).poll_shutdown(context);
        self.checked(result)
    }
}

/// Liefert den ursprünglichen Ausgabekanal und leitet alles, was der Prozess selbst nach `stdout`
/// schreibt, ab jetzt nach `stderr`.
pub fn take_stdout() -> io::Result<File> {
    let mut stdout = io::stdout();
    stdout.flush()?;
    #[cfg(unix)]
    let channel = std::os::fd::AsFd::as_fd(&stdout).try_clone_to_owned()?;
    #[cfg(windows)]
    let channel = std::os::windows::io::AsHandle::as_handle(&stdout).try_clone_to_owned()?;
    redirect()?;
    Ok(channel.into())
}

/// Gilt für C und C++; unter Unix schreibt auch Rust über denselben Dateideskriptor.
fn redirect() -> io::Result<()> {
    // SAFETY: Beide Deskriptoren sind feste Zahlen; `dup2` meldet ungültige als Fehler.
    if unsafe { libc::dup2(2, 1) } < 0 {
        return Err(io::Error::last_os_error());
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::{STD_OUTPUT_HANDLE, SetStdHandle};
        // Rust fragt Windows nach dem Kanal, nicht die C-Laufzeit.
        // SAFETY: Deskriptor 1 ist seit `dup2` offen und bleibt es bis zum Programmende; Windows
        // merkt sich nur den Wert.
        let changed = unsafe { SetStdHandle(STD_OUTPUT_HANDLE, libc::get_osfhandle(1) as _) };
        if changed == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}
