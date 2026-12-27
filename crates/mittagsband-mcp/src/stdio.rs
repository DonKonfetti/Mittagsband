//! `stdout` gehört allein dem Protokoll. HiGHS rechnet im selben Prozess und schreibt in einzelnen
//! Fehlerpfaden trotzdem dorthin; eine fremde Zeile könnte den Agenten die Verbindung kosten.
use std::{
    fs::File,
    io::{self, Read, Write},
    pin::Pin,
    task::{Context, Poll},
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

/// Ausgabe, die meldet, wenn niemand mehr zuhört.
pub struct Output<W, F> {
    inner: W,
    broken: Option<F>,
}

impl<W, F: FnOnce()> Output<W, F> {
    pub fn new(inner: W, broken: F) -> Self {
        let broken = Some(broken);
        Self { inner, broken }
    }

    fn checked<T>(&mut self, result: Poll<io::Result<T>>) -> Poll<io::Result<T>> {
        if matches!(result, Poll::Ready(Err(_)))
            && let Some(broken) = self.broken.take()
        {
            broken();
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
        let result = Pin::new(&mut self.inner).poll_write(context, bytes);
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
