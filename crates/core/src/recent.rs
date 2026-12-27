//! Recent passwords: every password Obskure generated and handed out, kept for
//! 30 days so a signup that fails to save never loses one.

use crate::clock::DAY;
use crate::sealed::Sealed;
use serde::Serialize;

pub(crate) const KEEP: usize = 50;
pub(crate) const KEEP_FOR: u64 = 30 * DAY;
pub(crate) const MAX_HOST: usize = 255;

/// One recent password in memory, sealed under the session key.
#[derive(Clone)]
pub(crate) struct Recent {
    pub id: String,
    /// The page's host without `www.`, or "" when made in the app.
    pub host: String,
    pub password: Sealed,
    pub fingerprint: [u8; 32],
    pub created_at: u64,
}

impl Recent {
    pub(crate) fn fresh(&self, now: u64) -> bool {
        self.created_at.saturating_add(KEEP_FOR) > now
    }

    pub(crate) fn entry(&self) -> GeneratedEntry {
        GeneratedEntry {
            id: self.id.clone(),
            host: self.host.clone(),
            created_at: self.created_at,
        }
    }
}

/// The `GeneratedEntry` of `app/src/lib/api.ts`. Holds no secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedEntry {
    pub id: String,
    pub host: String,
    pub created_at: u64,
}

/// Puts `entry` first. The same password for the same host moves up instead of
/// appearing twice. Keeps the newest 50.
pub(crate) fn add(list: &mut Vec<Recent>, entry: Recent) {
    list.retain(|r| !(r.fingerprint == entry.fingerprint && r.host == entry.host));
    list.insert(0, entry);
    list.truncate(KEEP);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sealed::{Field, Session};

    fn recent(s: &Session, id: &str, host: &str, password: &str, at: u64) -> Recent {
        Recent {
            id: id.into(),
            host: host.into(),
            password: s.seal(Field::Generated, id, password.as_bytes()).unwrap(),
            fingerprint: s.fingerprint(password.as_bytes()),
            created_at: at,
        }
    }

    #[test]
    fn newest_first_without_repeats_and_capped() {
        let s = Session::new().unwrap();
        let mut list = Vec::new();
        for n in 0..60u64 {
            add(
                &mut list,
                recent(&s, &format!("{n}"), "a.com", &format!("pw{n}"), n),
            );
        }
        assert_eq!(list.len(), KEEP);
        assert_eq!(list[0].id, "59");
        assert_eq!(list[KEEP - 1].id, "10");
        add(&mut list, recent(&s, "again", "a.com", "pw30", 99));
        assert_eq!(list.len(), KEEP);
        assert_eq!(list[0].id, "again");
        assert_eq!(
            list.iter()
                .filter(|r| r.host == "a.com" && r.created_at == 30)
                .count(),
            0
        );
        add(&mut list, recent(&s, "other", "b.com", "pw31", 100));
        assert_eq!(
            list.len(),
            KEEP,
            "another host keeps its own entry, the oldest goes"
        );
        assert!(list.iter().any(|r| r.created_at == 31));
        assert!(recent(&s, "x", "", "p", 0).fresh(KEEP_FOR - 1));
        assert!(!recent(&s, "x", "", "p", 0).fresh(KEEP_FOR));
    }
}
