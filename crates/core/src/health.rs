//! The health report: weak, reused, old and insecure logins.

use crate::clock::DAY;
use crate::items::Entry;
use serde::Serialize;
use std::collections::HashMap;

const OLD_AFTER: u64 = 365 * DAY;
const WEAK_BELOW: u8 = 3;

/// The `Health` of `app/src/lib/api.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Health {
    /// 0 to 100. 100 for an empty vault.
    pub score: u8,
    pub weak: Vec<String>,
    /// Groups of item ids sharing a password.
    pub reused: Vec<Vec<String>>,
    /// Password older than a year.
    pub old: Vec<String>,
    /// Saved with an http address.
    pub insecure: Vec<String>,
}

/// Groups of live items with the same password, each group in item order.
pub(crate) fn reused_groups(items: &[Entry]) -> Vec<Vec<String>> {
    let mut by_print: HashMap<[u8; 32], Vec<String>> = HashMap::new();
    let mut order = Vec::new();
    for e in items.iter().filter(|e| e.live()) {
        if let Some(print) = e.fingerprint {
            let ids = by_print.entry(print).or_default();
            if ids.is_empty() {
                order.push(print);
            }
            ids.push(e.id.clone());
        }
    }
    order
        .into_iter()
        .filter_map(|p| by_print.remove(&p))
        .filter(|ids| ids.len() > 1)
        .collect()
}

/// Each live item with a password weighs one. A weak or reused password costs
/// all of it, an http address half, an old password a quarter, capped at one.
pub(crate) fn report(items: &[Entry], now: u64) -> Health {
    let reused = reused_groups(items);
    let reused_ids: Vec<&String> = reused.iter().flatten().collect();
    let (mut weak, mut old, mut insecure) = (Vec::new(), Vec::new(), Vec::new());
    let mut counted = 0u32;
    let mut penalty = 0.0f64;
    for e in items.iter().filter(|e| e.live() && e.password.is_some()) {
        counted += 1;
        let mut cost = 0.0;
        if e.strength.is_some_and(|s| s < WEAK_BELOW) {
            weak.push(e.id.clone());
            cost += 1.0;
        }
        if reused_ids.contains(&&e.id) {
            cost += 1.0;
        }
        if e.addresses().any(|a| a.is_http()) {
            insecure.push(e.id.clone());
            cost += 0.5;
        }
        if e.password_updated_at.is_some_and(|t| t + OLD_AFTER < now) {
            old.push(e.id.clone());
            cost += 0.25;
        }
        penalty += f64::min(cost, 1.0);
    }
    let score = if counted == 0 {
        100.0
    } else {
        100.0 * (1.0 - penalty / f64::from(counted))
    };
    Health {
        score: score.round().clamp(0.0, 100.0) as u8,
        weak,
        reused,
        old,
        insecure,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::ItemKind;
    use crate::sealed::Session;

    fn entry(s: &Session, id: &str, password: Option<&str>, url: &str, at: u64) -> Entry {
        let mut e = Entry::new(id.into(), ItemKind::Login, at);
        e.urls = vec![url.into()];
        e.set_password(s, password, at).unwrap();
        e
    }

    #[test]
    fn empty_is_perfect() {
        assert_eq!(report(&[], 0).score, 100);
        let s = Session::new().unwrap();
        assert_eq!(report(&[entry(&s, "n", None, "x.com", 0)], 0).score, 100);
    }

    #[test]
    fn finds_each_problem() {
        let s = Session::new().unwrap();
        let now = 2 * OLD_AFTER;
        let strong = "glacier umbrella turnip cobalt meadow";
        let mut deleted = entry(&s, "gone", Some("password"), "https://a.com", now);
        deleted.deleted_at = Some(now);
        let items = vec![
            entry(
                &s,
                "good",
                Some("vivid otter quartz lantern ripple"),
                "https://good.com",
                now,
            ),
            entry(&s, "weak", Some("password"), "https://weak.com", now),
            entry(&s, "r1", Some(strong), "https://r1.com", now),
            entry(&s, "r2", Some(strong), "https://r2.com", now),
            entry(
                &s,
                "http",
                Some("maple orbit velvet canyon thistle"),
                "http://plain.com",
                now,
            ),
            entry(
                &s,
                "old",
                Some("harbor fennel mosaic ember quill"),
                "https://old.com",
                now - OLD_AFTER - 1,
            ),
            deleted,
        ];
        let h = report(&items, now);
        assert_eq!(h.weak, vec!["weak"]);
        assert_eq!(h.reused, vec![vec!["r1".to_string(), "r2".to_string()]]);
        assert_eq!(h.insecure, vec!["http"]);
        assert_eq!(h.old, vec!["old"]);
        // Six counted: penalties 0 + 1 + 1 + 1 + 0.5 + 0.25 = 3.75.
        assert_eq!(h.score, 38);
        let json = serde_json::to_value(&h).unwrap();
        assert_eq!(json.as_object().unwrap().len(), 5);
    }
}
