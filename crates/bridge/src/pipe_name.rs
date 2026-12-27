use sha2::{Digest, Sha256};
use std::fmt::Write;

/// `\\.\pipe\obskure.v1.<first 16 hex of SHA-256(user SID)>`, or `obskure-dev.v1...` for
/// debug builds.
///
/// `user_sid` is the SID in its string form (`S-1-5-21-...`), hashed as UTF-8. The host and
/// the app both call this, so they always agree.
pub fn pipe_name(user_sid: &str, debug: bool) -> String {
    let digest = Sha256::digest(user_sid.as_bytes());
    let mut hex = String::with_capacity(16);
    for byte in &digest[..8] {
        let _ = write!(hex, "{byte:02x}");
    }
    let base = if debug { "obskure-dev" } else { "obskure" };
    format!(r"\\.\pipe\{base}.v1.{hex}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derivation() {
        // Known answer from `printf %s S-1-5-21-1-2-3-1001 | sha256sum`.
        let sid = "S-1-5-21-1-2-3-1001";
        assert_eq!(
            pipe_name(sid, false),
            r"\\.\pipe\obskure.v1.c169ebe52e9c0ba4"
        );
        assert_eq!(
            pipe_name(sid, true),
            r"\\.\pipe\obskure-dev.v1.c169ebe52e9c0ba4"
        );
        assert_ne!(
            pipe_name("S-1-5-21-1-2-3-1002", false),
            pipe_name(sid, false)
        );
    }
}
