//! Copying secrets: written from Rust, cleared after `clipboardSeconds` only if the
//! clipboard still holds our value, and cleared on lock. With 0 seconds it is left alone.

mod win;

#[cfg(test)]
pub use win::tests::private_station;
pub use win::WinBoard;

use obskure_core::Clock;
use serde::Serialize;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};

/// The system clipboard. A trait so the timing can be tested without it.
pub trait Board: Send + Sync {
    /// Replaces the clipboard. `private` adds the exclusion formats. Returns the
    /// sequence number that identifies this exact content.
    fn write(&self, text: &str, private: bool) -> io::Result<u32>;
    fn sequence(&self) -> u32;
    /// Empties the clipboard if it is still at `sequence`. True if it did.
    fn clear_if(&self, sequence: u32) -> io::Result<bool>;
}

/// The `clipboard` event of `app/src/lib/api.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Copied {
    pub clears_at: u64,
    pub seconds: u32,
}

struct Held {
    sequence: u32,
    clears_at: u64,
}

pub type OnChange = Box<dyn Fn(Option<Copied>) + Send + Sync>;

pub struct Clipboard {
    board: Box<dyn Board>,
    clock: Arc<dyn Clock>,
    held: Mutex<Option<Held>>,
    on_change: OnChange,
}

impl Clipboard {
    pub fn new(board: Box<dyn Board>, clock: Arc<dyn Clock>, on_change: OnChange) -> Self {
        Clipboard {
            board,
            clock,
            held: Mutex::new(None),
            on_change,
        }
    }

    fn held(&self) -> MutexGuard<'_, Option<Held>> {
        self.held.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Copies a secret and starts its timer. With 0 seconds it stays until something
    /// replaces it, lock and quit included.
    pub fn copy_secret(&self, text: &str, seconds: u32) -> io::Result<Option<Copied>> {
        let mut held = self.held();
        let sequence = self.board.write(text, true)?;
        if seconds == 0 {
            self.release(held);
            return Ok(None);
        }
        let copied = Copied {
            clears_at: self.clock.now_ms() + u64::from(seconds) * 1000,
            seconds,
        };
        *held = Some(Held {
            sequence,
            clears_at: copied.clears_at,
        });
        drop(held);
        (self.on_change)(Some(copied));
        Ok(Some(copied))
    }

    /// Leaves what we copied where it is: no timer, no clearing on lock.
    pub fn keep(&self) {
        self.release(self.held());
    }

    fn release(&self, mut held: MutexGuard<'_, Option<Held>>) {
        let had = held.take().is_some();
        drop(held);
        if had {
            (self.on_change)(None);
        }
    }

    /// Copies something that is not a secret, such as a folder path. No timer.
    pub fn copy_plain(&self, text: &str) -> io::Result<()> {
        let held = self.held();
        self.board.write(text, false)?;
        self.release(held);
        Ok(())
    }

    /// Called every second: clears a value whose time is up, and forgets one that
    /// something else has already replaced.
    pub fn tick(&self) {
        let now = self.clock.now_ms();
        let mut held = self.held();
        let Some(h) = held.as_ref() else {
            return;
        };
        let replaced = self.board.sequence() != h.sequence;
        if !replaced && now < h.clears_at {
            return;
        }
        let sequence = h.sequence;
        if !replaced && self.board.clear_if(sequence).is_err() {
            // Busy clipboard: try again next tick.
            return;
        }
        *held = None;
        drop(held);
        (self.on_change)(None);
    }

    /// Clears our value now, if it is still there. On lock and on quit.
    pub fn clear_now(&self) {
        let mut held = self.held();
        let Some(h) = held.take() else {
            return;
        };
        if self.board.clear_if(h.sequence).is_err() {
            // Keep it so the timer tries again.
            *held = Some(h);
            return;
        }
        drop(held);
        (self.on_change)(None);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod fake {
    use super::*;

    /// A clipboard in memory, for tests.
    #[derive(Default)]
    pub struct FakeBoard {
        pub state: Mutex<(u32, Option<(String, bool)>)>,
    }

    impl FakeBoard {
        pub fn text(&self) -> Option<(String, bool)> {
            self.state.lock().unwrap().1.clone()
        }

        /// Another program writes.
        pub fn overwrite(&self, text: &str) {
            let mut s = self.state.lock().unwrap();
            s.0 += 1;
            s.1 = Some((text.to_owned(), false));
        }
    }

    impl Board for Arc<FakeBoard> {
        fn write(&self, text: &str, private: bool) -> io::Result<u32> {
            let mut s = self.state.lock().unwrap();
            s.0 += 1;
            s.1 = Some((text.to_owned(), private));
            Ok(s.0)
        }

        fn sequence(&self) -> u32 {
            self.state.lock().unwrap().0
        }

        fn clear_if(&self, sequence: u32) -> io::Result<bool> {
            let mut s = self.state.lock().unwrap();
            if s.0 != sequence {
                return Ok(false);
            }
            s.0 += 1;
            s.1 = None;
            Ok(true)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::FakeBoard;
    use super::*;
    use obskure_core::ManualClock;

    type Events = Arc<Mutex<Vec<Option<Copied>>>>;

    fn setup() -> (Arc<FakeBoard>, Arc<ManualClock>, Events, Clipboard) {
        let board = Arc::new(FakeBoard::default());
        let clock = Arc::new(ManualClock::new(1_000_000));
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let clipboard = Clipboard::new(
            Box::new(board.clone()),
            clock.clone(),
            Box::new(move |e| sink.lock().unwrap().push(e)),
        );
        (board, clock, events, clipboard)
    }

    #[test]
    fn clears_after_its_time() {
        let (board, clock, events, clipboard) = setup();
        let copied = clipboard.copy_secret("pw", 30).unwrap().unwrap();
        assert_eq!(
            copied,
            Copied {
                clears_at: 1_030_000,
                seconds: 30
            }
        );
        assert_eq!(board.text(), Some(("pw".into(), true)));
        clock.advance(29_999);
        clipboard.tick();
        assert!(board.text().is_some());
        clock.advance(1);
        clipboard.tick();
        assert_eq!(board.text(), None);
        assert_eq!(*events.lock().unwrap(), vec![Some(copied), None]);
        clipboard.tick();
        assert_eq!(events.lock().unwrap().len(), 2, "nothing more to say");
    }

    #[test]
    fn never_clears_what_someone_else_copied() {
        let (board, clock, events, clipboard) = setup();
        clipboard.copy_secret("pw", 10).unwrap();
        board.overwrite("theirs");
        clipboard.tick();
        assert_eq!(
            events.lock().unwrap().last(),
            Some(&None),
            "our value is gone"
        );
        clock.advance(20_000);
        clipboard.tick();
        clipboard.clear_now();
        assert_eq!(board.text(), Some(("theirs".into(), false)));
    }

    #[test]
    fn zero_seconds_leaves_it_there() {
        let (board, clock, events, clipboard) = setup();
        assert_eq!(clipboard.copy_secret("pw", 0).unwrap(), None);
        clock.advance(3_600_000);
        clipboard.tick();
        clipboard.clear_now();
        assert_eq!(board.text(), Some(("pw".into(), true)), "still private");
        assert!(events.lock().unwrap().is_empty(), "no countdown to show");

        // A copy that was already counting down.
        clipboard.copy_secret("one", 10).unwrap();
        clipboard.keep();
        assert_eq!(events.lock().unwrap().last(), Some(&None));
        clock.advance(20_000);
        clipboard.tick();
        clipboard.clear_now();
        assert_eq!(board.text().unwrap().0, "one");

        // One replaced by a copy that stays.
        clipboard.copy_secret("two", 10).unwrap();
        clipboard.copy_secret("three", 0).unwrap();
        assert_eq!(events.lock().unwrap().last(), Some(&None));
        clock.advance(20_000);
        clipboard.tick();
        assert_eq!(board.text().unwrap().0, "three");
    }

    #[test]
    fn clear_now_and_plain_copies() {
        let (board, _clock, events, clipboard) = setup();
        clipboard.copy_secret("pw", 60).unwrap();
        clipboard.clear_now();
        assert_eq!(board.text(), None);
        assert_eq!(events.lock().unwrap().last(), Some(&None));

        clipboard
            .copy_plain(r"C:\Program Files\Obskure\extension")
            .unwrap();
        assert!(!board.text().unwrap().1, "a path is not private");
        let before = events.lock().unwrap().len();
        clipboard.clear_now();
        assert!(board.text().is_some(), "plain copies are left alone");
        assert_eq!(events.lock().unwrap().len(), before);
    }
}
