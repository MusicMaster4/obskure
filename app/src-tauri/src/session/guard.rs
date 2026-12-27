//! Handing out more than 10 different logins in 5 minutes is not something a person
//! does. The guard says when the next one would be too many; the session then locks.

/// Different logins a browser may receive in `WINDOW`.
const MAX_LOGINS: usize = 10;
const WINDOW: u64 = 5 * 60_000;

#[derive(Debug, Default)]
pub(crate) struct Guard {
    /// Each login handed out in the window, with when it last was.
    recent: Vec<(String, u64)>,
}

impl Guard {
    /// Records that the login `id` is about to be handed out. False when it would be one
    /// login too many: then it must not be.
    pub(crate) fn admit(&mut self, id: &str, now: u64) -> bool {
        self.recent
            .retain(|(_, at)| now.saturating_sub(*at) < WINDOW);
        if let Some((_, at)) = self.recent.iter_mut().find(|(known, _)| known == id) {
            *at = now;
            return true;
        }
        if self.recent.len() >= MAX_LOGINS {
            return false;
        }
        self.recent.push((id.to_owned(), now));
        true
    }

    pub(crate) fn clear(&mut self) {
        self.recent.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ten_different_logins_then_no_more() {
        let mut g = Guard::default();
        for n in 0..MAX_LOGINS {
            assert!(g.admit(&format!("item{n}"), n as u64));
        }
        assert!(!g.admit("item10", 20), "the eleventh is refused");
        assert!(
            g.admit("item3", 21),
            "one already handed out is not a new one"
        );
        for _ in 0..1000 {
            assert!(
                g.admit("item3", 22),
                "asking again for the same login is fine"
            );
        }
        assert!(!g.admit("item11", 23));
    }

    #[test]
    fn the_window_moves() {
        let mut g = Guard::default();
        for n in 0..MAX_LOGINS {
            assert!(g.admit(&format!("item{n}"), 0));
        }
        assert!(!g.admit("late", WINDOW - 1));
        assert!(
            g.admit("late", WINDOW),
            "five minutes later the first ones no longer count"
        );
        // A login used again stays in the window from its last use.
        let mut g = Guard::default();
        for n in 0..MAX_LOGINS {
            assert!(g.admit(&format!("item{n}"), 0));
        }
        assert!(g.admit("item0", WINDOW - 1));
        assert!(
            g.admit("new", WINDOW),
            "nine expired, item0 is still counted"
        );
        for n in 0..8 {
            assert!(g.admit(&format!("more{n}"), WINDOW));
        }
        assert!(!g.admit("one-too-many", WINDOW));
        g.clear();
        assert!(g.admit("one-too-many", WINDOW));
    }
}
