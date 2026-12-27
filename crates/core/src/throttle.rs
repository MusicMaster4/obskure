//! Waits after repeated wrong passwords: five free tries, then 5, 15, 60 and 300 seconds.

use crate::clock::SECOND;
use crate::error::{Error, Result};

const FREE: u32 = 5;
const WAITS: [u64; 4] = [5 * SECOND, 15 * SECOND, 60 * SECOND, 300 * SECOND];

/// Counts wrong passwords. An attempt is counted as failed when it starts and
/// forgiven when it succeeds, so parallel attempts cannot slip past the wait.
#[derive(Debug, Default)]
pub(crate) struct Throttle {
    failures: u32,
    retry_at: Option<u64>,
}

impl Throttle {
    pub(crate) fn retry_at(&self, now: u64) -> Option<u64> {
        self.retry_at.filter(|&t| t > now)
    }

    /// Refuses while waiting, otherwise records a failure in advance.
    pub(crate) fn begin(&mut self, now: u64) -> Result<()> {
        if let Some(retry_at) = self.retry_at(now) {
            return Err(Error::Throttled { retry_at });
        }
        self.failures = self.failures.saturating_add(1);
        if self.failures > FREE {
            let index = usize::try_from(self.failures - FREE - 1)
                .unwrap_or(usize::MAX)
                .min(WAITS.len() - 1);
            self.retry_at = Some(now + WAITS[index]);
        }
        Ok(())
    }

    pub(crate) fn succeed(&mut self) {
        *self = Throttle::default();
    }

    /// The attempt ended for a reason that says nothing about the password,
    /// such as a missing file. Gives the advance failure back.
    pub(crate) fn void(&mut self) {
        self.failures = self.failures.saturating_sub(1);
        if self.failures <= FREE {
            self.retry_at = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fail(t: &mut Throttle, now: u64) -> Result<()> {
        t.begin(now)
    }

    #[test]
    fn five_free_then_growing_waits() {
        let mut t = Throttle::default();
        let mut now = 1_000_000;
        for _ in 0..5 {
            fail(&mut t, now).unwrap();
            assert_eq!(t.retry_at(now), None);
        }
        for wait in [5, 15, 60, 300, 300, 300] {
            fail(&mut t, now).unwrap();
            let until = now + wait * SECOND;
            assert_eq!(t.retry_at(now), Some(until));
            assert_eq!(
                t.begin(until - 1),
                Err(Error::Throttled { retry_at: until })
            );
            now = until;
        }
        t.succeed();
        assert_eq!(t.retry_at(now), None);
        fail(&mut t, now).unwrap();
        assert_eq!(t.retry_at(now), None);
    }

    #[test]
    fn void_gives_back_the_attempt() {
        let mut t = Throttle::default();
        for _ in 0..5 {
            t.begin(0).unwrap();
        }
        t.begin(0).unwrap();
        assert!(t.retry_at(0).is_some());
        t.void();
        assert_eq!(t.retry_at(0), None);
        assert_eq!(t.failures, 5);
    }
}
