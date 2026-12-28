//! A time limit on silence, not on length.
//!
//! A device catching up on months, or taking a whole store in, over a slow relay can need
//! minutes, and one that has gone needs only to be noticed. So what is timed is how long
//! nothing moves on the stream, either way.

use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use n0_future::time::Instant;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use crate::error::{Result, SyncError};

/// When bytes last moved, on any stream that notes it here.
#[derive(Debug, Clone)]
pub(crate) struct Moved(Arc<Mutex<Instant>>);

impl Moved {
    fn note(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
    }

    fn at(&self) -> Instant {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `stream`, noting whenever bytes move on it.
    pub(crate) fn on<S>(&self, stream: S) -> Moving<S> {
        Moving { stream, moved: self.clone() }
    }
}

/// A stream that notes when bytes move on it.
pub(crate) struct Moving<S> {
    stream: S,
    moved: Moved,
}

impl<S: AsyncRead + Unpin> AsyncRead for Moving<S> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let polled = Pin::new(&mut self.stream).poll_read(cx, buf);
        if buf.filled().len() > before {
            self.moved.note();
        }
        polled
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Moving<S> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<std::io::Result<usize>> {
        let polled = Pin::new(&mut self.stream).poll_write(cx, bytes);
        if matches!(polled, Poll::Ready(Ok(written)) if written > 0) {
            self.moved.note();
        }
        polled
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

/// Runs what `work` makes, given up once nothing has moved for `quiet`.
///
/// # Errors
///
/// [`SyncError::Network`] when it is given up; otherwise what `work` returns.
pub(crate) async fn while_moving<T, F>(quiet: Duration, work: impl FnOnce(Moved) -> F) -> Result<T>
where
    F: Future<Output = Result<T>>,
{
    let moved = Moved(Arc::new(Mutex::new(Instant::now())));
    let mut work = pin!(work(moved.clone()));
    loop {
        let last = moved.at();
        let left = (last + quiet).saturating_duration_since(Instant::now());
        match n0_future::time::timeout(left, work.as_mut()).await {
            Ok(done) => return done,
            Err(_) if moved.at() > last => {}
            Err(_) => return Err(silent()),
        }
    }
}

/// What is said of a device that stopped answering.
pub(crate) fn silent() -> SyncError {
    SyncError::Network("it did not answer in time".to_owned())
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    const QUIET: Duration = Duration::from_millis(400);

    #[tokio::test]
    async fn a_slow_stream_that_keeps_moving_outlasts_the_limit() {
        let (mut slow, mut fast) = tokio::io::duplex(16);
        tokio::spawn(async move {
            for _ in 0..12 {
                tokio::time::sleep(QUIET / 5).await;
                slow.write_all(b"bytes").await.unwrap();
            }
        });
        let started = Instant::now();
        let read = while_moving(QUIET, |moved| async move {
            let mut read = Vec::new();
            moved.on(&mut fast).read_to_end(&mut read).await?;
            Ok(read)
        });
        assert_eq!(read.await.unwrap().len(), 60);
        assert!(started.elapsed() > QUIET * 2, "it took longer than the limit");
    }

    #[tokio::test]
    async fn a_stream_gone_silent_is_given_up() {
        let (mut quiet, mut waiting) = tokio::io::duplex(16);
        quiet.write_all(b"bytes").await.unwrap();
        let read = while_moving(QUIET, |moved| async move {
            let mut read = Vec::new();
            moved.on(&mut waiting).read_to_end(&mut read).await?;
            Ok(read)
        });
        assert!(matches!(read.await, Err(SyncError::Network(_))));
        drop(quiet);
    }
}
