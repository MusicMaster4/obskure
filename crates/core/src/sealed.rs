//! Secrets at rest in memory: each one sealed under a per-session key that
//! lives in locked pages, and opened one at a time into a buffer that wipes itself.

use crate::crypto::{fill_random, open, random_array, random_u32, seal, NONCE_LEN};
use crate::error::{Error, Result};
use crate::memlock::Locked;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use zeroize::{Zeroize, Zeroizing};

/// What a sealed value is, bound into its associated data so values cannot be swapped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field {
    Password,
    Notes,
    Otp,
    History,
    Authenticator,
    Recovery,
    Pairing,
    Import,
    Generated,
}

impl Field {
    fn label(self) -> &'static [u8] {
        match self {
            Field::Password => b"password",
            Field::Notes => b"notes",
            Field::Otp => b"otp",
            Field::History => b"history",
            Field::Authenticator => b"authenticator",
            Field::Recovery => b"recovery",
            Field::Pairing => b"pairing",
            Field::Import => b"import",
            Field::Generated => b"generated",
        }
    }
}

/// A nonce and ciphertext under the session key.
#[derive(Clone)]
pub(crate) struct Sealed(Box<[u8]>);

/// The session's sealing key and fingerprint key, and an id that tells sessions apart.
pub(crate) struct Session {
    keys: Locked<64>,
    id: u64,
}

impl Session {
    pub(crate) fn new() -> Result<Self> {
        let mut keys = Locked::<64>::zeroed();
        fill_random(keys.bytes_mut())?;
        let id = u64::from(random_u32()?) << 32 | u64::from(random_u32()?);
        Ok(Session { keys, id })
    }

    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    fn seal_key(&self) -> &[u8; 32] {
        self.keys.bytes()[..32]
            .try_into()
            .unwrap_or_else(|_| unreachable!("64-byte buffer"))
    }

    fn mac_key(&self) -> &[u8] {
        &self.keys.bytes()[32..]
    }

    pub(crate) fn seal(&self, field: Field, owner: &str, plaintext: &[u8]) -> Result<Sealed> {
        let nonce: [u8; NONCE_LEN] = random_array()?;
        let body = seal(self.seal_key(), &nonce, &aad(field, owner), plaintext)?;
        let mut out = Vec::with_capacity(NONCE_LEN + body.len());
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&body);
        Ok(Sealed(out.into_boxed_slice()))
    }

    pub(crate) fn open(
        &self,
        field: Field,
        owner: &str,
        sealed: &Sealed,
    ) -> Result<Zeroizing<Vec<u8>>> {
        let (nonce, body) = sealed.0.split_at_checked(NONCE_LEN).ok_or(Error::Corrupt)?;
        let nonce: &[u8; NONCE_LEN] = nonce.try_into().map_err(|_| Error::Corrupt)?;
        open(self.seal_key(), nonce, &aad(field, owner), body).ok_or(Error::Corrupt)
    }

    pub(crate) fn open_str(
        &self,
        field: Field,
        owner: &str,
        sealed: &Sealed,
    ) -> Result<Zeroizing<String>> {
        into_string(self.open(field, owner, sealed)?)
    }

    /// A keyed hash for telling equal secrets apart without opening them.
    /// Meaningless outside this session.
    pub(crate) fn fingerprint(&self, data: &[u8]) -> [u8; 32] {
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(self.mac_key())
            .unwrap_or_else(|_| unreachable!("hmac accepts any key length"));
        mac.update(data);
        mac.finalize().into_bytes().into()
    }
}

fn aad(field: Field, owner: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + owner.len());
    out.extend_from_slice(b"obskure/mem/");
    out.extend_from_slice(field.label());
    out.push(0);
    out.extend_from_slice(owner.as_bytes());
    out
}

/// Turns wiping bytes into a wiping string without leaving a copy behind.
pub(crate) fn into_string(mut bytes: Zeroizing<Vec<u8>>) -> Result<Zeroizing<String>> {
    let raw = std::mem::take(&mut *bytes);
    match String::from_utf8(raw) {
        Ok(s) => Ok(Zeroizing::new(s)),
        Err(e) => {
            e.into_bytes().zeroize();
            Err(Error::Corrupt)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seals_and_binds_to_field_and_owner() {
        let s = Session::new().unwrap();
        let sealed = s.seal(Field::Password, "item-1", b"hunter2").unwrap();
        assert_eq!(
            s.open_str(Field::Password, "item-1", &sealed)
                .unwrap()
                .as_str(),
            "hunter2"
        );
        assert_eq!(
            s.open(Field::Notes, "item-1", &sealed).unwrap_err(),
            Error::Corrupt
        );
        assert_eq!(
            s.open(Field::Password, "item-2", &sealed).unwrap_err(),
            Error::Corrupt
        );
        let other = Session::new().unwrap();
        assert_eq!(
            other.open(Field::Password, "item-1", &sealed).unwrap_err(),
            Error::Corrupt
        );
        assert_ne!(s.id(), other.id());
        assert!(!sealed.0.windows(7).any(|w| w == b"hunter2"));
    }

    #[test]
    fn fingerprints_are_per_session() {
        let s = Session::new().unwrap();
        assert_eq!(s.fingerprint(b"a"), s.fingerprint(b"a"));
        assert_ne!(s.fingerprint(b"a"), s.fingerprint(b"b"));
        assert_ne!(
            s.fingerprint(b"a"),
            Session::new().unwrap().fingerprint(b"a")
        );
    }
}
