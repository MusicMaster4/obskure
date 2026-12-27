//! Argon2id parameters and the bounds a vault file must respect.

/// Argon2id cost. `m_kib` is memory in KiB, `t` passes, `p` lanes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KdfParams {
    pub m_kib: u32,
    pub t: u32,
    pub p: u32,
}

impl KdfParams {
    /// What every new vault and every key rotation uses: 256 MiB, 3 passes, 4 lanes.
    pub const DEFAULT: KdfParams = KdfParams {
        m_kib: 256 * 1024,
        t: 3,
        p: 4,
    };
    /// Weakest parameters accepted from a file, so a tampered header cannot downgrade the KDF.
    pub const MIN: KdfParams = KdfParams {
        m_kib: 64 * 1024,
        t: 2,
        p: 1,
    };
    /// Strongest parameters accepted from a file, so a header cannot make unlocking hang.
    pub const MAX: KdfParams = KdfParams {
        m_kib: 1024 * 1024,
        t: 16,
        p: 16,
    };

    /// Within `MIN..=MAX` on every axis. Release builds accept nothing else.
    pub fn within_bounds(&self) -> bool {
        (Self::MIN.m_kib..=Self::MAX.m_kib).contains(&self.m_kib)
            && (Self::MIN.t..=Self::MAX.t).contains(&self.t)
            && (Self::MIN.p..=Self::MAX.p).contains(&self.p)
    }
}

/// Tiny parameters so tests run fast. Only exists in test builds, and the
/// `test-support` feature refuses to compile without debug assertions, so
/// release code can neither create nor accept them.
#[cfg(any(test, feature = "test-support"))]
pub(crate) const TEST_PARAMS: KdfParams = KdfParams {
    m_kib: 64,
    t: 1,
    p: 1,
};

pub(crate) fn acceptable(params: &KdfParams) -> bool {
    params.within_bounds() || is_test(params)
}

/// Parameters for re-deriving after a password change, a new recovery key or a restore.
/// Always the current default, which also upgrades vaults made with older settings.
pub(crate) fn for_rotation(current: &KdfParams) -> KdfParams {
    if is_test(current) {
        *current
    } else {
        KdfParams::DEFAULT
    }
}

#[cfg(any(test, feature = "test-support"))]
fn is_test(params: &KdfParams) -> bool {
    *params == TEST_PARAMS
}

#[cfg(not(any(test, feature = "test-support")))]
fn is_test(_params: &KdfParams) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_matches_architecture() {
        assert_eq!(
            KdfParams::DEFAULT,
            KdfParams {
                m_kib: 262_144,
                t: 3,
                p: 4
            }
        );
        assert!(KdfParams::DEFAULT.within_bounds());
        assert_eq!(for_rotation(&KdfParams::MIN), KdfParams::DEFAULT);
    }

    #[test]
    fn bounds_are_inclusive_and_strict() {
        assert!(KdfParams::MIN.within_bounds());
        assert!(KdfParams::MAX.within_bounds());
        let below = [
            KdfParams {
                m_kib: 64 * 1024 - 1,
                ..KdfParams::MIN
            },
            KdfParams {
                t: 1,
                ..KdfParams::MIN
            },
            KdfParams {
                p: 0,
                ..KdfParams::MIN
            },
        ];
        let above = [
            KdfParams {
                m_kib: 1024 * 1024 + 1,
                ..KdfParams::MAX
            },
            KdfParams {
                t: 17,
                ..KdfParams::MAX
            },
            KdfParams {
                p: 17,
                ..KdfParams::MAX
            },
        ];
        for p in below.iter().chain(above.iter()) {
            assert!(!p.within_bounds(), "{p:?}");
            assert!(!acceptable(p), "{p:?}");
        }
        assert!(!TEST_PARAMS.within_bounds());
    }
}
