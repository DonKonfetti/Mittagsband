//! `stdout` gehört allein dem Protokoll. HiGHS rechnet im selben Prozess und schreibt in einzelnen
//! Fehlerpfaden trotzdem dorthin; eine fremde Zeile könnte den Agenten die Verbindung kosten.
use std::{
    fs::File,
    io::{self, Write},
    pin::Pin,
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, ReadBuf};

/// Eingabe, die ihr Ende sofort meldet.
pub struct Input<R, F> {
    inner: R,
    ended: Option<F>,
}

impl<R, F: FnOnce()> Input<R, F> {
    pub fn new(inner: R, ended: F) -> Self {
        let ended = Some(ended);
        Self { inner, ended }
    }
}

impl<R: AsyncRead + Unpin, F: FnOnce() + Unpin> AsyncRead for Input<R, F> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buffer.remaining();
        let result = Pin::new(&mut self.inner).poll_read(context, buffer);
        let ended = match &result {
            Poll::Pending => false,
            Poll::Ready(Ok(())) => before > 0 && buffer.remaining() == before,
            Poll::Ready(Err(_)) => true,
        };
        if ended && let Some(ended) = self.ended.take() {
            ended();
        }
        result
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
