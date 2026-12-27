//! Thin wrappers over the primitives: Argon2id, HKDF-SHA256, XChaCha20-Poly1305, SHA-256.

use crate::error::{Error, Result};
use crate::kdf::KdfParams;
use argon2::{Algorithm, Argon2, Block, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::{Zeroize, Zeroizing};

pub(crate) const NONCE_LEN: usize = 24;
pub(crate) const TAG_LEN: usize = 16;

pub(crate) fn fill_random(buf: &mut [u8]) -> Result<()> {
    getrandom::fill(buf).map_err(|_| Error::Random)
}

/// For public values only (salts, nonces, ids). Secrets go through `fill_random`
/// into a buffer that wipes itself.
pub(crate) fn random_array<const N: usize>() -> Result<[u8; N]> {
    let mut out = [0u8; N];
    fill_random(&mut out)?;
    Ok(out)
}

pub(crate) fn random_u32() -> Result<u32> {
    getrandom::u32().map_err(|_| Error::Random)
}

/// Uniform in `0..n` by rejection, so no value is more likely than another.
pub(crate) fn uniform(n: u32) -> Result<u32> {
    debug_assert!(n > 0);
    let n = u64::from(n);
    let zone = (1u64 << 32) / n * n;
    loop {
        let x = u64::from(random_u32()?);
        if x < zone {
            return Ok(u32::try_from(x % n).unwrap_or(0));
        }
    }
}

pub(crate) fn argon2id(
    password: &[u8],
    salt: &[u8],
    params: &KdfParams,
    out: &mut [u8; 32],
) -> Result<()> {
    let params = Params::new(params.m_kib, params.t, params.p, Some(out.len()))
        .map_err(|_| Error::Invalid("kdf parameters"))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params.clone());
    let count = params.block_count();
    let mut memory: Vec<Block> = Vec::new();
    memory
        .try_reserve_exact(count)
        .map_err(|_| Error::Io(std::io::ErrorKind::OutOfMemory))?;
    memory.resize(count, Block::new());
    let result = argon.hash_password_into_with_memory(password, salt, out, &mut memory[..]);
    // The working memory is derived from the password: wipe it before handing it back.
    memory.zeroize();
    result.map_err(|_| Error::Invalid("kdf input"))
}

pub(crate) fn hkdf_sha256(ikm: &[u8], salt: &[u8], info: &[u8], out: &mut [u8]) -> Result<()> {
    Hkdf::<Sha256>::new(Some(salt), ikm)
        .expand(info, out)
        .map_err(|_| Error::Invalid("hkdf length"))
}

pub(crate) fn seal(
    key: &[u8; 32],
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>> {
    let key: &Key = key.into();
    let nonce: &XNonce = nonce.into();
    XChaCha20Poly1305::new(key)
        .encrypt(
            nonce,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| Error::Invalid("plaintext length"))
}

/// `None` when the key, nonce, associated data or ciphertext is not the one sealed.
pub(crate) fn open(
    key: &[u8; 32],
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
    ciphertext: &[u8],
) -> Option<Zeroizing<Vec<u8>>> {
    let key: &Key = key.into();
    let nonce: &XNonce = nonce.into();
    XChaCha20Poly1305::new(key)
        .decrypt(
            nonce,
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .ok()
        .map(Zeroizing::new)
}

#[cfg(test)]
pub(crate) fn sha256(data: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    Sha256::digest(data).into()
}

#[cfg(test)]
pub(crate) fn hex(s: &str) -> Vec<u8> {
    data_encoding::HEXLOWER_PERMISSIVE
        .decode(s.as_bytes())
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argon2id_reference_vector() {
        // phc-winner-argon2 test.c, Argon2id v1.3, t=2, m=2^16, p=1.
        let mut out = [0u8; 32];
        let params = KdfParams {
            m_kib: 65_536,
            t: 2,
            p: 1,
        };
        argon2id(b"password", b"somesalt", &params, &mut out).unwrap();
        assert_eq!(
            out.to_vec(),
            hex("09316115d5cf24ed5a15a31a3ba326e5cf32edc24702987c02b6566f61913cf7")
        );
    }

    #[test]
    fn argon2id_lanes_and_salt_length_vector() {
        // Same shape as a vault (32-byte salt, 4 lanes), cross-checked with OpenSSL's Argon2id.
        let salt: Vec<u8> = (0u8..32).collect();
        let mut out = [0u8; 32];
        argon2id(
            b"correct horse",
            &salt,
            &KdfParams {
                m_kib: 256,
                t: 3,
                p: 4,
            },
            &mut out,
        )
        .unwrap();
        assert_eq!(
            out.to_vec(),
            hex("f9e11a93a2e07f0887e3e147d9dcadb8c8868d3f619dfb479757cc74cc0d5738")
        );
    }

    #[test]
    fn hkdf_rfc5869_case_1() {
        let ikm = [0x0bu8; 22];
        let salt = hex("000102030405060708090a0b0c");
        let info = hex("f0f1f2f3f4f5f6f7f8f9");
        let mut okm = [0u8; 42];
        hkdf_sha256(&ikm, &salt, &info, &mut okm).unwrap();
        assert_eq!(
            okm.to_vec(),
            hex("3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865")
        );
    }

    #[test]
    fn xchacha20poly1305_draft_vector() {
        // draft-irtf-cfrg-xchacha-03, appendix A.3.1.
        let plaintext = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
        let aad = hex("50515253c0c1c2c3c4c5c6c7");
        let key: [u8; 32] = hex("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f")
            .try_into()
            .unwrap();
        let nonce: [u8; 24] = hex("404142434445464748494a4b4c4d4e4f5051525354555657")
            .try_into()
            .unwrap();
        let expected = hex(concat!(
            "bd6d179d3e83d43b9576579493c0e939572a1700252bfaccbed2902c21396cbb",
            "731c7f1b0b4aa6440bf3a82f4eda7e39ae64c6708c54c216cb96b72e1213b452",
            "2f8c9ba40db5d945b11b69b982c1bb9e3f3fac2bc369488f76b2383565d3fff9",
            "21f9664c97637da9768812f615c68b13b52e",
            "c0875924c1c7987947deafd8780acf49"
        ));
        let sealed = seal(&key, &nonce, &aad, plaintext).unwrap();
        assert_eq!(sealed, expected);
        assert_eq!(
            open(&key, &nonce, &aad, &sealed).unwrap().as_slice(),
            plaintext
        );
    }

    #[test]
    fn open_rejects_any_change() {
        let key = [3u8; 32];
        let nonce = [4u8; 24];
        let sealed = seal(&key, &nonce, b"aad", b"secret").unwrap();
        for i in 0..sealed.len() {
            let mut bad = sealed.clone();
            bad[i] ^= 1;
            assert!(open(&key, &nonce, b"aad", &bad).is_none());
        }
        assert!(open(&key, &nonce, b"aaD", &sealed).is_none());
        assert!(open(&[5u8; 32], &nonce, b"aad", &sealed).is_none());
        assert!(open(&key, &[5u8; 24], b"aad", &sealed).is_none());
        assert!(open(&key, &nonce, b"aad", &sealed[..sealed.len() - 1]).is_none());
    }

    #[test]
    fn uniform_is_flat() {
        let mut counts = [0u32; 7];
        let n = 70_000;
        for _ in 0..n {
            counts[uniform(7).unwrap() as usize] += 1;
        }
        let expected = f64::from(n) / 7.0;
        let chi: f64 = counts
            .iter()
            .map(|&c| (f64::from(c) - expected).powi(2) / expected)
            .sum();
        // 6 degrees of freedom: p = 0.0001 at 27.9.
        assert!(chi < 27.9, "chi square {chi} for {counts:?}");
    }
}
