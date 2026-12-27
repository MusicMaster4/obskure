//! Waits after repeated wrong passwords and codes: five free tries, then 5, 15, 60 and 300
//! seconds. Only a completed unlock clears the count.

use crate::clock::SECOND;
use crate::error::{Error, Result};

const FREE: u32 = 5;
const WAITS: [u64; 4] = [5 * SECOND, 15 * SECOND, 60 * SECOND, 300 * SECOND];

/// Counts wrong passwords and codes. An attempt is counted as failed when it starts and
/// given back when it says nothing against the one trying, so parallel attempts cannot
/// slip past the wait.
#[derive(Debug, Default)]
pub(crate) struct Throttle {
    failures: u32,
    retry_at: Option<u64>,
}

/// What `begin` changed, so `void` can put it back.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ticket {
    before: Option<u64>,
    set: Option<u64>,
}

impl Throttle {
    pub(crate) fn retry_at(&self, now: u64) -> Option<u64> {
        self.retry_at.filter(|&t| t > now)
    }

    /// Refuses while waiting, otherwise records a failure in advance.
    pub(crate) fn begin(&mut self, now: u64) -> Result<Ticket> {
        if let Some(retry_at) = self.retry_at(now) {
            return Err(Error::Throttled { retry_at });
        }
        let before = self.retry_at;
        self.failures = self.failures.saturating_add(1);
        if self.failures > FREE {
            let index = usize::try_from(self.failures - FREE - 1)
                .unwrap_or(usize::MAX)
                .min(WAITS.len() - 1);
            self.retry_at = Some(now + WAITS[index]);
        }
        Ok(Ticket {
            before,
            set: self.retry_at,
        })
    }

    /// The vault opened: start again from zero.
    pub(crate) fn succeed(&mut self) {
        *self = Throttle::default();
    }

    /// The attempt was right, or ended for a reason that says nothing about it (a
    /// missing file). Gives the advance failure back, and the wait it started.
    pub(crate) fn void(&mut self, ticket: Ticket) {
        self.failures = self.failures.saturating_sub(1);
        if self.retry_at == ticket.set {
            self.retry_at = ticket.before;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_free_then_growing_waits() {
        let mut t = Throttle::default();
        let mut now = 1_000_000;
        for _ in 0..5 {
            t.begin(now).unwrap();
            assert_eq!(t.retry_at(now), None);
        }
        for wait in [5, 15, 60, 300, 300, 300] {
            t.begin(now).unwrap();
            let until = now + wait * SECOND;
            assert_eq!(t.retry_at(now), Some(until));
            assert_eq!(
                t.begin(until - 1).unwrap_err(),
                Error::Throttled { retry_at: until }
            );
            now = until;
        }
        t.succeed();
        assert_eq!(t.retry_at(now), None);
        t.begin(now).unwrap();
        assert_eq!(t.retry_at(now), None);
    }

    #[test]
    fn void_gives_back_the_attempt() {
        let mut t = Throttle::default();
        for _ in 0..5 {
            t.begin(0).unwrap();
        }
        let ticket = t.begin(0).unwrap();
        assert!(t.retry_at(0).is_some());
        t.void(ticket);
        assert_eq!(t.retry_at(0), None);
        assert_eq!(t.failures, 5);
    }

    #[test]
    fn a_right_answer_never_lengthens_the_wait() {
        let mut t = Throttle::default();
        for _ in 0..6 {
            t.begin(0).unwrap();
        }
        let waiting = t.retry_at(0).unwrap();
        // After the wait, a right password must not leave the next, longer wait behind.
        let ticket = t.begin(waiting).unwrap();
        assert!(t.retry_at(waiting).is_some());
        t.void(ticket);
        assert_eq!(t.retry_at(waiting), None);
        assert_eq!(t.failures, 6);
        // The next wrong one waits 15 seconds, as the count says.
        t.begin(waiting).unwrap();
        assert_eq!(t.retry_at(waiting), Some(waiting + 15 * SECOND));
    }
}
