//! The `AppState` of `app/src/lib/api.ts`.

use super::{Session, Stage};
use obskure_core::{Channel, Provider};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Onboarding,
    Locked,
    Code,
    Unlocked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppState {
    pub phase: Phase,
    pub version: String,
    pub channel: Channel,
    pub sealed_by: Provider,
    pub lock_at: Option<u64>,
    pub lock_seconds: u32,
    pub trusted_until: Option<u64>,
    pub phone_linked: bool,
    pub phone_lock_pending: bool,
    pub retry_at: Option<u64>,
    pub needs_recovery: bool,
    /// Changes are not reaching the disk. Clears itself when a save works.
    pub save_failed: bool,
    /// The app locked itself because a browser asked for many logins in a short time.
    pub locked_by_guard: bool,
}

/// How far the auto-lock time may drift before the UI hears about it.
const LOCK_AT_SLACK_MS: u64 = 2_000;

impl AppState {
    /// A change the UI should hear about. The auto-lock time moves with every input, so
    /// small moves are left for the next real change.
    pub fn differs(&self, newer: &AppState) -> bool {
        let lock_at_moved = match (self.lock_at, newer.lock_at) {
            (Some(a), Some(b)) => a.abs_diff(b) > LOCK_AT_SLACK_MS,
            (a, b) => a != b,
        };
        lock_at_moved
            || self.trusted_until != newer.trusted_until
            || self.phone_linked != newer.phone_linked
            || self.phone_lock_pending != newer.phone_lock_pending
            || self.phase != newer.phase
            || self.sealed_by != newer.sealed_by
            || self.lock_seconds != newer.lock_seconds
            || self.retry_at != newer.retry_at
            || self.needs_recovery != newer.needs_recovery
            || self.save_failed != newer.save_failed
            || self.locked_by_guard != newer.locked_by_guard
    }
}

pub fn channel_of(version: &str) -> Channel {
    if version.contains("-testing.") {
        Channel::Testing
    } else {
        Channel::Stable
    }
}

impl Session {
    /// The current state. Never waits for slow work.
    pub fn state(&self) -> AppState {
        let now = self.env.now();
        let g = self.inner();
        let phase = g.stage.phase();
        let lock_ms = u64::from(g.lock_minutes) * 60_000;
        let trusted_until = g.trusted_until.filter(|_| phase == Phase::Unlocked);
        let lock_at = trusted_until.or_else(|| {
            matches!(g.stage, Stage::Unlocked(_))
                .then(|| now + lock_ms.saturating_sub((self.idle)()))
        });
        let (phone_linked, phone_lock_pending) = self.phone.status();
        let state = AppState {
            phone_linked,
            phone_lock_pending,
            phase,
            version: self.version.clone(),
            channel: channel_of(&self.version),
            sealed_by: g.info.sealed_by,
            lock_at,
            trusted_until,
            lock_seconds: if trusted_until.is_some() {
                (super::trust::TERM / 1000) as u32
            } else {
                g.lock_minutes * 60
            },
            retry_at: None,
            needs_recovery: g.info.needs_recovery,
            save_failed: g.save_failed,
            locked_by_guard: g.locked_by_guard,
        };
        drop(g);
        AppState {
            retry_at: self.env.retry_at(),
            ..state
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> AppState {
        AppState {
            phase: Phase::Unlocked,
            version: "1.2.0-testing.3".into(),
            channel: channel_of("1.2.0-testing.3"),
            sealed_by: Provider::Tpm,
            lock_at: Some(10_000),
            lock_seconds: 600,
            trusted_until: None,
            phone_linked: false,
            phone_lock_pending: false,
            retry_at: None,
            needs_recovery: false,
            save_failed: false,
            locked_by_guard: false,
        }
    }

    #[test]
    fn shape_matches_api() {
        assert_eq!(
            serde_json::to_value(state()).unwrap(),
            serde_json::json!({
                "phase": "unlocked", "version": "1.2.0-testing.3", "channel": "testing",
                "sealedBy": "tpm", "lockAt": 10_000, "lockSeconds": 600, "trustedUntil": null, "phoneLinked": false, "phoneLockPending": false, "retryAt": null,
                "needsRecovery": false, "saveFailed": false, "lockedByGuard": false
            })
        );
        assert_eq!(channel_of("1.2.0"), Channel::Stable);
    }

    #[test]
    fn small_lock_moves_are_not_news() {
        let a = state();
        let mut b = a.clone();
        b.lock_at = Some(11_500);
        assert!(!a.differs(&b));
        b.lock_at = Some(12_001);
        assert!(a.differs(&b));
        b.lock_at = None;
        assert!(a.differs(&b));
        let mut c = a.clone();
        c.retry_at = Some(5);
        assert!(a.differs(&c));
        let mut d = a.clone();
        d.save_failed = true;
        assert!(a.differs(&d));
        let mut e = a.clone();
        e.locked_by_guard = true;
        assert!(a.differs(&e));
    }
}
