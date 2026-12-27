//! Every derived value of the handshake and the session, as in `docs/PROTOCOL.md`.
//!
//! `H` is SHA-256, the curve is P-256 with uncompressed public keys, nonces are 32 bytes,
//! `K` and the session keys are 32 bytes.

use crate::entropy::{random, Entropy, EntropyError};
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::Aes256Gcm;
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use p256::elliptic_curve::sec1::ToSec1Point;
use p256::{PublicKey, SecretKey};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

pub const NONCE_LEN: usize = 32;
pub const KEY_LEN: usize = 32;
pub const PUBLIC_KEY_LEN: usize = 65;
pub const MAC_LEN: usize = 32;

pub type Nonce = [u8; NONCE_LEN];
pub type PublicKeyBytes = [u8; PUBLIC_KEY_LEN];
pub type Mac32 = [u8; MAC_LEN];

const TRANSCRIPT_LABEL: &[u8] = b"obskure pair v1";
const PAIR_INFO: &[u8] = b"obskure/v1/pair";
const E2A_INFO: &[u8] = b"obskure/v1/e2a";
const A2E_INFO: &[u8] = b"obskure/v1/a2e";

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("invalid public key")]
pub struct BadKey;

/// `K`: proves which extension is asking. Stored in the vault on the app side.
///
/// Wiped on drop. Deliberately has no `Debug`.
#[derive(Clone)]
pub struct PairKey(Zeroizing<[u8; KEY_LEN]>);

impl PairKey {
    pub fn from_bytes(bytes: [u8; KEY_LEN]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    pub fn from_slice(bytes: &[u8]) -> Option<Self> {
        let mut key = Zeroizing::new([0u8; KEY_LEN]);
        if bytes.len() != KEY_LEN {
            return None;
        }
        key.copy_from_slice(bytes);
        Some(Self(key))
    }

    /// The raw key, to store it in the vault.
    pub fn expose(&self) -> &[u8; KEY_LEN] {
        &self.0
    }
}

/// One direction's AES-256-GCM key. Wiped on drop, no `Debug`.
pub struct SessionKey(Zeroizing<[u8; KEY_LEN]>);

impl SessionKey {
    pub fn expose(&self) -> &[u8; KEY_LEN] {
        &self.0
    }

    pub(crate) fn cipher(&self) -> Aes256Gcm {
        // A 32-byte slice always fits Aes256Gcm.
        Aes256Gcm::new_from_slice(&self.0[..]).expect("32-byte key")
    }
}

/// Both directions: extension to app, app to extension.
pub struct SessionKeys {
    pub e2a: SessionKey,
    pub a2e: SessionKey,
}

/// A P-256 key used for one pairing. Wiped on drop, no `Debug`.
pub struct EphemeralKey {
    secret: SecretKey,
    public: PublicKeyBytes,
}

impl EphemeralKey {
    pub fn generate(entropy: &mut dyn Entropy) -> Result<Self, EntropyError> {
        loop {
            let bytes = Zeroizing::new(random::<32>(entropy)?);
            // Zero or above the group order: draw again (probability about 2^-128).
            if let Some(key) = Self::from_secret_bytes(&bytes) {
                return Ok(key);
            }
        }
    }

    /// For test vectors. `None` when the scalar is out of range.
    pub fn from_secret_bytes(bytes: &[u8; 32]) -> Option<Self> {
        let secret = SecretKey::from_slice(bytes).ok()?;
        let public = encode_public(&secret.public_key());
        Some(Self { secret, public })
    }

    pub fn public(&self) -> &PublicKeyBytes {
        &self.public
    }

    /// The ECDH shared secret: the x coordinate, 32 bytes.
    pub fn shared_secret(&self, peer: &PublicKeyBytes) -> Result<Zeroizing<[u8; 32]>, BadKey> {
        let peer = decode_public(peer)?;
        let shared = self.secret.diffie_hellman(&peer);
        let mut out = Zeroizing::new([0u8; 32]);
        out.copy_from_slice(shared.raw_secret_bytes().as_slice());
        Ok(out)
    }

    /// `K = HKDF(ECDH, salt = T, info = "obskure/v1/pair")`.
    pub fn pair_key(
        &self,
        peer: &PublicKeyBytes,
        transcript: &[u8; 32],
    ) -> Result<PairKey, BadKey> {
        let shared = self.shared_secret(peer)?;
        Ok(pair_key_from_shared(&shared, transcript))
    }
}

fn encode_public(key: &PublicKey) -> PublicKeyBytes {
    let point = key.to_sec1_point(false);
    let mut out = [0u8; PUBLIC_KEY_LEN];
    out.copy_from_slice(point.as_bytes());
    out
}

/// Accepts only the uncompressed form of a valid point that is not the identity.
pub fn decode_public(bytes: &PublicKeyBytes) -> Result<PublicKey, BadKey> {
    if bytes[0] != 0x04 {
        return Err(BadKey);
    }
    PublicKey::from_sec1_bytes(bytes).map_err(|_| BadKey)
}

pub fn pair_key_from_shared(shared: &[u8; 32], transcript: &[u8; 32]) -> PairKey {
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    Hkdf::<Sha256>::new(Some(transcript), shared)
        .expand(PAIR_INFO, &mut key[..])
        .expect("32 bytes is a valid HKDF length");
    PairKey(key)
}

/// `commit = H(pubE || nonceE)`.
pub fn commitment(public: &PublicKeyBytes, nonce: &Nonce) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(public);
    h.update(nonce);
    h.finalize().into()
}

/// `T = H("obskure pair v1" || pubE || nonceE || pubA || nonceA)`.
pub fn transcript(
    pub_e: &PublicKeyBytes,
    nonce_e: &Nonce,
    pub_a: &PublicKeyBytes,
    nonce_a: &Nonce,
) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(TRANSCRIPT_LABEL);
    h.update(pub_e);
    h.update(nonce_e);
    h.update(pub_a);
    h.update(nonce_a);
    h.finalize().into()
}

/// `u32be(T[0..4]) mod 1000000`, shown as `123 456`.
pub fn pairing_code(transcript: &[u8; 32]) -> String {
    let n = u32::from_be_bytes([transcript[0], transcript[1], transcript[2], transcript[3]])
        % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}

fn mac(key: &PairKey, label: &[u8], nonce_e: &Nonce, nonce_a: &Nonce) -> Hmac<Sha256> {
    let mut m =
        <Hmac<Sha256> as KeyInit>::new_from_slice(key.expose()).expect("HMAC takes any key length");
    m.update(label);
    m.update(nonce_e);
    m.update(nonce_a);
    m
}

/// `HMAC(K, "app" || nonceE || nonceA)`, sent in `challenge`.
pub fn challenge_mac(key: &PairKey, nonce_e: &Nonce, nonce_a: &Nonce) -> Mac32 {
    mac(key, b"app", nonce_e, nonce_a)
        .finalize()
        .into_bytes()
        .into()
}

/// `HMAC(K, "ext" || nonceE || nonceA)`, sent in `proof`.
pub fn proof_mac(key: &PairKey, nonce_e: &Nonce, nonce_a: &Nonce) -> Mac32 {
    mac(key, b"ext", nonce_e, nonce_a)
        .finalize()
        .into_bytes()
        .into()
}

/// Constant time.
pub fn verify_challenge(key: &PairKey, nonce_e: &Nonce, nonce_a: &Nonce, tag: &Mac32) -> bool {
    mac(key, b"app", nonce_e, nonce_a).verify_slice(tag).is_ok()
}

/// Constant time.
pub fn verify_proof(key: &PairKey, nonce_e: &Nonce, nonce_a: &Nonce, tag: &Mac32) -> bool {
    mac(key, b"ext", nonce_e, nonce_a).verify_slice(tag).is_ok()
}

/// Constant time comparison of a commitment.
pub fn commitment_matches(expected: &[u8; 32], public: &PublicKeyBytes, nonce: &Nonce) -> bool {
    commitment(public, nonce).ct_eq(expected).into()
}

/// `HKDF(K, salt = nonceE || nonceA, info = "obskure/v1/e2a" | "obskure/v1/a2e")`.
pub fn session_keys(key: &PairKey, nonce_e: &Nonce, nonce_a: &Nonce) -> SessionKeys {
    let mut salt = [0u8; 2 * NONCE_LEN];
    salt[..NONCE_LEN].copy_from_slice(nonce_e);
    salt[NONCE_LEN..].copy_from_slice(nonce_a);
    let hk = Hkdf::<Sha256>::new(Some(&salt), key.expose());
    let derive = |info: &[u8]| {
        let mut out = Zeroizing::new([0u8; KEY_LEN]);
        hk.expand(info, &mut out[..])
            .expect("32 bytes is a valid HKDF length");
        SessionKey(out)
    };
    SessionKeys {
        e2a: derive(E2A_INFO),
        a2e: derive(A2E_INFO),
    }
}

/// `4 zero bytes || u64be counter`.
pub fn gcm_nonce(counter: u64) -> [u8; 12] {
    let mut nonce = [0u8; 12];
    nonce[4..].copy_from_slice(&counter.to_be_bytes());
    nonce
}

/// AES-256-GCM, no associated data. Output is ciphertext then the 16-byte tag.
pub fn seal(key: &SessionKey, counter: u64, plaintext: &[u8]) -> Vec<u8> {
    seal_with(&key.cipher(), counter, plaintext)
}

/// `None` when the tag does not verify under this key and counter.
pub fn open(key: &SessionKey, counter: u64, ciphertext: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    open_with(&key.cipher(), counter, ciphertext)
}

pub(crate) fn seal_with(cipher: &Aes256Gcm, counter: u64, plaintext: &[u8]) -> Vec<u8> {
    cipher
        .encrypt(&gcm_nonce(counter).into(), plaintext)
        .expect("AES-GCM encryption of a frame-sized message cannot fail")
}

pub(crate) fn open_with(
    cipher: &Aes256Gcm,
    counter: u64,
    ciphertext: &[u8],
) -> Option<Zeroizing<Vec<u8>>> {
    cipher
        .decrypt(&gcm_nonce(counter).into(), ciphertext)
        .ok()
        .map(Zeroizing::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_is_zero_padded() {
        let mut t = [0u8; 32];
        assert_eq!(pairing_code(&t), "000 000");
        t[3] = 7;
        assert_eq!(pairing_code(&t), "000 007");
        t[..4].copy_from_slice(&123_456u32.to_be_bytes());
        assert_eq!(pairing_code(&t), "123 456");
        t[..4].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(pairing_code(&t), "967 295");
    }

    #[test]
    fn public_keys_are_uncompressed_and_validated() {
        let key = EphemeralKey::from_secret_bytes(&[1u8; 32]).unwrap();
        assert_eq!(key.public()[0], 0x04);
        assert!(decode_public(key.public()).is_ok());

        let mut off_curve = *key.public();
        off_curve[64] ^= 1;
        assert_eq!(decode_public(&off_curve).unwrap_err(), BadKey);

        let mut wrong_tag = *key.public();
        wrong_tag[0] = 0x02;
        assert_eq!(decode_public(&wrong_tag).unwrap_err(), BadKey);

        assert_eq!(decode_public(&[0u8; 65]).unwrap_err(), BadKey);
    }

    #[test]
    fn scalars_out_of_range_are_refused() {
        assert!(EphemeralKey::from_secret_bytes(&[0u8; 32]).is_none());
        assert!(EphemeralKey::from_secret_bytes(&[0xffu8; 32]).is_none());
    }

    #[test]
    fn both_sides_derive_the_same_key() {
        let e = EphemeralKey::from_secret_bytes(&[2u8; 32]).unwrap();
        let a = EphemeralKey::from_secret_bytes(&[3u8; 32]).unwrap();
        let t = transcript(e.public(), &[4u8; 32], a.public(), &[5u8; 32]);
        let ke = e.pair_key(a.public(), &t).unwrap();
        let ka = a.pair_key(e.public(), &t).unwrap();
        assert_eq!(ke.expose(), ka.expose());
    }

    #[test]
    fn macs_are_direction_bound() {
        let k = PairKey::from_bytes([9u8; 32]);
        let (ne, na) = ([1u8; 32], [2u8; 32]);
        let c = challenge_mac(&k, &ne, &na);
        let p = proof_mac(&k, &ne, &na);
        assert_ne!(c, p);
        assert!(verify_challenge(&k, &ne, &na, &c));
        assert!(!verify_challenge(&k, &ne, &na, &p));
        assert!(verify_proof(&k, &ne, &na, &p));
        assert!(!verify_proof(&k, &na, &ne, &p));
    }

    #[test]
    fn counters_bind_messages() {
        let keys = session_keys(&PairKey::from_bytes([7u8; 32]), &[1u8; 32], &[2u8; 32]);
        assert_ne!(keys.e2a.expose(), keys.a2e.expose());
        let sealed = seal(&keys.e2a, 3, b"hi");
        assert_eq!(sealed.len(), 2 + 16);
        assert_eq!(&open(&keys.e2a, 3, &sealed).unwrap()[..], b"hi");
        assert!(open(&keys.e2a, 4, &sealed).is_none());
        assert!(open(&keys.a2e, 3, &sealed).is_none());
    }

    #[test]
    fn nonce_layout() {
        assert_eq!(gcm_nonce(0x0102), [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2]);
    }

    #[test]
    fn pair_key_slices() {
        assert!(PairKey::from_slice(&[0u8; 31]).is_none());
        assert_eq!(
            PairKey::from_slice(&[5u8; 32]).unwrap().expose(),
            &[5u8; 32]
        );
    }
}
