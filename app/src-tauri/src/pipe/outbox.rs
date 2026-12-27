//! Each connection's frames leave through a writer thread of its own, so code holding a
//! connection's lock never waits for the other end to read. A client that falls this
//! far behind is dropped.

use obskure_bridge::frame::write_frame;
use obskure_bridge::pipe::{PipeCloser, PipeWriter};
use std::io;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::Instant;

/// Frames waiting for a client that is not reading. A browser reads at once.
const QUEUE: usize = 32;

enum Out {
    Frame(Vec<u8>),
    /// Close once everything queued before it is written.
    Close,
}

pub struct Outbox {
    tx: SyncSender<Out>,
    closer: PipeCloser,
    /// Disconnects when the writer thread ends.
    done: Receiver<()>,
}

impl Outbox {
    pub fn start(mut writer: PipeWriter, closer: PipeCloser) -> io::Result<Outbox> {
        let (tx, rx) = mpsc::sync_channel(QUEUE);
        let (finished, done) = mpsc::channel::<()>();
        let closing = closer.clone();
        thread::Builder::new()
            .name("obskure-pipe-write".into())
            .spawn(move || {
                for out in rx {
                    match out {
                        Out::Frame(frame) if write_frame(&mut writer, &frame).is_ok() => {}
                        _ => break,
                    }
                }
                closing.close();
                drop(finished);
            })?;
        Ok(Outbox { tx, closer, done })
    }

    /// Queues a frame. False when the client is too far behind or already gone.
    pub fn send(&self, frame: Vec<u8>) -> bool {
        self.tx.try_send(Out::Frame(frame)).is_ok()
    }

    /// Closes after the frames already queued, or at once when the queue is full.
    pub fn close(&self) {
        if self.tx.try_send(Out::Close).is_err() {
            self.closer.close();
        }
    }

    /// Waits until the writer has finished, at most until `deadline`. True if it has.
    pub fn wait(&self, deadline: Instant) -> bool {
        let left = deadline.saturating_duration_since(Instant::now());
        matches!(
            self.done.recv_timeout(left),
            Err(RecvTimeoutError::Disconnected)
        )
    }
}
