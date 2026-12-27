//! The vault file: magic, header length, JSON header, then the payload ciphertext.
//!
//! The parser trusts nothing: every length is bounded before anything is
//! allocated, every field is checked, and unknown fields are refused.

use crate::crypto::{NONCE_LEN, TAG_LEN};
use crate::device::{Provider, MAX_ID_LEN, MAX_SEALED_LEN};
use crate::error::{Error, Result};
use crate::kdf::{self, KdfParams};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::de::{Deserializer, Error as _};
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

pub(crate) const MAGIC: &[u8; 8] = b"OBSKURE1";
pub(crate) const MAX_HEADER: usize = 64 * 1024;
pub(crate) const MAX_PAYLOAD: usize = 64 * 1024 * 1024;
pub(crate) const BLOCK: usize = 4096;
pub(crate) const PREFIX: usize = MAGIC.len() + 4;
pub(crate) const MAX_FILE: usize = PREFIX + MAX_HEADER + MAX_PAYLOAD;
pub(crate) const VERSION: u32 = 1;
pub(crate) const ID_LEN: usize = 16;
pub(crate) const SALT_LEN: usize = 32;
pub(crate) const WRAPPED_LEN: usize = 32 + TAG_LEN;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Header {
    pub v: u32,
    pub vault_id: Bytes<ID_LEN>,
    pub kdf: Kdf,
    pub slots: Vec<Slot>,
    pub nonce: Bytes<NONCE_LEN>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Kdf {
    pub alg: String,
    pub m: u32,
    pub t: u32,
    pub p: u32,
    pub salt: Bytes<SALT_LEN>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub(crate) enum Slot {
    Device {
        id: String,
        provider: Provider,
        sealed: Blob,
        nonce: Bytes<NONCE_LEN>,
        wrapped: Bytes<WRAPPED_LEN>,
    },
    Recovery {
        nonce: Bytes<NONCE_LEN>,
        wrapped: Bytes<WRAPPED_LEN>,
    },
}

pub(crate) struct DeviceSlot<'a> {
    pub id: &'a str,
    pub provider: Provider,
    pub sealed: &'a [u8],
    pub nonce: &'a [u8; NONCE_LEN],
    pub wrapped: &'a [u8; WRAPPED_LEN],
}

pub(crate) struct RecoverySlot<'a> {
    pub nonce: &'a [u8; NONCE_LEN],
    pub wrapped: &'a [u8; WRAPPED_LEN],
}

impl Kdf {
    pub(crate) fn params(&self) -> KdfParams {
        KdfParams {
            m_kib: self.m,
            t: self.t,
            p: self.p,
        }
    }
}

impl Header {
    pub(crate) fn validate(&self) -> Result<()> {
        if self.v != VERSION || self.kdf.alg != "argon2id" || !kdf::acceptable(&self.kdf.params()) {
            return Err(Error::Corrupt);
        }
        let devices = self
            .slots
            .iter()
            .filter(|s| matches!(s, Slot::Device { .. }))
            .count();
        let recoveries = self
            .slots
            .iter()
            .filter(|s| matches!(s, Slot::Recovery { .. }))
            .count();
        if self.slots.len() != 2 || devices != 1 || recoveries != 1 {
            return Err(Error::Corrupt);
        }
        let device = self.device_slot();
        let id_ok = !device.id.is_empty() && device.id.len() <= MAX_ID_LEN;
        let sealed_ok = !device.sealed.is_empty() && device.sealed.len() <= MAX_SEALED_LEN;
        if !id_ok || !sealed_ok {
            return Err(Error::Corrupt);
        }
        Ok(())
    }

    /// Only called on validated headers, which always hold exactly one of each slot.
    pub(crate) fn device_slot(&self) -> DeviceSlot<'_> {
        self.slots
            .iter()
            .find_map(|s| match s {
                Slot::Device {
                    id,
                    provider,
                    sealed,
                    nonce,
                    wrapped,
                } => Some(DeviceSlot {
                    id,
                    provider: *provider,
                    sealed: &sealed.0,
                    nonce: &nonce.0,
                    wrapped: &wrapped.0,
                }),
                Slot::Recovery { .. } => None,
            })
            .unwrap_or_else(|| unreachable!("validated header has a device slot"))
    }

    pub(crate) fn recovery_slot(&self) -> RecoverySlot<'_> {
        self.slots
            .iter()
            .find_map(|s| match s {
                Slot::Recovery { nonce, wrapped } => Some(RecoverySlot {
                    nonce: &nonce.0,
                    wrapped: &wrapped.0,
                }),
                Slot::Device { .. } => None,
            })
            .unwrap_or_else(|| unreachable!("validated header has a recovery slot"))
    }
}

/// A file split into its parts. `header_bytes` are the exact bytes read,
/// which are the associated data of the payload.
#[derive(Clone)]
pub(crate) struct VaultBytes {
    pub header: Header,
    pub header_bytes: Vec<u8>,
    pub ciphertext: Vec<u8>,
}

/// The header length announced by the first `PREFIX` bytes of a file.
pub(crate) fn header_len(prefix: &[u8]) -> Result<usize> {
    if prefix.len() < PREFIX || &prefix[..MAGIC.len()] != MAGIC {
        return Err(Error::Corrupt);
    }
    let len_bytes: [u8; 4] = prefix[MAGIC.len()..PREFIX]
        .try_into()
        .map_err(|_| Error::Corrupt)?;
    let len = usize::try_from(u32::from_le_bytes(len_bytes)).map_err(|_| Error::Corrupt)?;
    if len == 0 || len > MAX_HEADER {
        return Err(Error::Corrupt);
    }
    Ok(len)
}

pub(crate) fn parse_header(header_bytes: &[u8]) -> Result<Header> {
    let header: Header = serde_json::from_slice(header_bytes).map_err(|_| Error::Corrupt)?;
    header.validate()?;
    Ok(header)
}

pub(crate) fn parse(bytes: &[u8]) -> Result<VaultBytes> {
    if bytes.len() > MAX_FILE {
        return Err(Error::Corrupt);
    }
    let header_len = header_len(bytes)?;
    if bytes.len() < PREFIX + header_len {
        return Err(Error::Corrupt);
    }
    let header_bytes = &bytes[PREFIX..PREFIX + header_len];
    let ciphertext = &bytes[PREFIX + header_len..];
    let padded = ciphertext
        .len()
        .checked_sub(TAG_LEN)
        .ok_or(Error::Corrupt)?;
    if padded == 0 || padded % BLOCK != 0 || ciphertext.len() > MAX_PAYLOAD {
        return Err(Error::Corrupt);
    }
    let header = parse_header(header_bytes)?;
    Ok(VaultBytes {
        header,
        header_bytes: header_bytes.to_vec(),
        ciphertext: ciphertext.to_vec(),
    })
}

pub(crate) fn build(header_bytes: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>> {
    if header_bytes.len() > MAX_HEADER {
        return Err(Error::Invalid("header size"));
    }
    if ciphertext.len() > MAX_PAYLOAD {
        return Err(Error::Invalid("vault size"));
    }
    let len = u32::try_from(header_bytes.len()).map_err(|_| Error::Invalid("header size"))?;
    let mut out = Vec::with_capacity(PREFIX + header_bytes.len() + ciphertext.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(header_bytes);
    out.extend_from_slice(ciphertext);
    Ok(out)
}

/// The padded size for `len` bytes of JSON: the next multiple of 4 KiB, at least one block.
pub(crate) fn padded_len(len: usize) -> usize {
    len.div_ceil(BLOCK).max(1) * BLOCK
}

/// Pads with spaces, which JSON parsers skip as trailing whitespace.
pub(crate) fn pad(json: &mut Zeroizing<Vec<u8>>) {
    let target = padded_len(json.len());
    json.resize(target, b' ');
}

/// Fixed-length binary value, base64 in JSON.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Bytes<const N: usize>(pub [u8; N]);

impl<const N: usize> Serialize for Bytes<N> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(self.0))
    }
}

impl<'de, const N: usize> Deserialize<'de> for Bytes<N> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = <&str>::deserialize(d)?;
        let bytes = STANDARD.decode(text).map_err(D::Error::custom)?;
        let array: [u8; N] = bytes
            .try_into()
            .map_err(|_| D::Error::custom("wrong length"))?;
        Ok(Bytes(array))
    }
}

/// Variable-length binary value, base64 in JSON, at most `MAX_SEALED_LEN` bytes.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Blob(pub Vec<u8>);

impl Serialize for Blob {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for Blob {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = <&str>::deserialize(d)?;
        if text.len() > MAX_SEALED_LEN.div_ceil(3) * 4 {
            return Err(D::Error::custom("too long"));
        }
        STANDARD.decode(text).map(Blob).map_err(D::Error::custom)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::kdf::TEST_PARAMS;

    pub(crate) fn sample_header() -> Header {
        Header {
            v: VERSION,
            vault_id: Bytes([1; ID_LEN]),
            kdf: Kdf {
                alg: "argon2id".into(),
                m: TEST_PARAMS.m_kib,
                t: TEST_PARAMS.t,
                p: TEST_PARAMS.p,
                salt: Bytes([2; SALT_LEN]),
            },
            slots: vec![
                Slot::Device {
                    id: "pc".into(),
                    provider: Provider::Tpm,
                    sealed: Blob(vec![3; 40]),
                    nonce: Bytes([4; NONCE_LEN]),
                    wrapped: Bytes([5; WRAPPED_LEN]),
                },
                Slot::Recovery {
                    nonce: Bytes([6; NONCE_LEN]),
                    wrapped: Bytes([7; WRAPPED_LEN]),
                },
            ],
            nonce: Bytes([8; NONCE_LEN]),
        }
    }

    fn file_with(header_json: &str, payload_len: usize) -> Vec<u8> {
        build(header_json.as_bytes(), &vec![0u8; payload_len]).unwrap()
    }

    fn json(h: &Header) -> String {
        serde_json::to_string(h).unwrap()
    }

    #[test]
    fn header_shape_matches_architecture() {
        let text = json(&sample_header());
        assert!(text.starts_with(r#"{"v":1,"vault_id":"AQEBAQEBAQEBAQEBAQEBAQ==","kdf":{"alg":"argon2id","m":64,"t":1,"p":1,"salt":"#), "{text}");
        assert!(
            text.contains(r#"{"type":"device","id":"pc","provider":"tpm","sealed":"#),
            "{text}"
        );
        assert!(text.contains(r#"{"type":"recovery","nonce":"#), "{text}");
        let parsed = parse(&file_with(&text, BLOCK + TAG_LEN)).unwrap();
        assert_eq!(parsed.header_bytes, text.as_bytes());
        assert_eq!(parsed.header.device_slot().id, "pc");
        assert_eq!(parsed.header.recovery_slot().nonce, &[6; NONCE_LEN]);
    }

    #[test]
    fn rejects_bad_framing() {
        let text = json(&sample_header());
        let good = file_with(&text, BLOCK + TAG_LEN);
        assert!(parse(&good).is_ok());
        assert!(parse(b"").is_err());
        assert!(parse(b"OBSKURE1").is_err());
        assert!(parse(&good[..good.len() - 1]).is_err(), "truncated payload");
        assert!(parse(&good[..PREFIX + text.len()]).is_err(), "no payload");
        assert!(parse(&good[..PREFIX + 10]).is_err(), "truncated header");
        let mut magic = good.clone();
        magic[7] = b'2';
        assert!(parse(&magic).is_err());
        let mut zero_len = good.clone();
        zero_len[8..12].copy_from_slice(&0u32.to_le_bytes());
        assert!(parse(&zero_len).is_err());
        let mut huge_len = good.clone();
        huge_len[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse(&huge_len).is_err());
        let mut over = good.clone();
        over[8..12].copy_from_slice(&u32::try_from(MAX_HEADER + 1).unwrap().to_le_bytes());
        assert!(parse(&over).is_err());
        assert!(
            parse(&file_with(&text, BLOCK)).is_err(),
            "not a whole block plus tag"
        );
        assert!(parse(&file_with(&text, TAG_LEN)).is_err(), "empty payload");
        assert!(parse(&file_with(&text, 2 * BLOCK + TAG_LEN)).is_ok());
    }

    #[test]
    fn rejects_oversized() {
        let text = json(&sample_header());
        let big = MAX_PAYLOAD + BLOCK + TAG_LEN - (MAX_PAYLOAD % BLOCK);
        let mut file = file_with(&text, BLOCK + TAG_LEN);
        file.resize(PREFIX + text.len() + big, 0);
        assert!(parse(&file).is_err());
        assert!(build(text.as_bytes(), &vec![0; MAX_PAYLOAD + 1]).is_err());
        let long_header = format!("{}{}", text, " ".repeat(MAX_HEADER));
        assert!(build(long_header.as_bytes(), &[0; BLOCK + TAG_LEN]).is_err());
    }

    #[test]
    fn rejects_bad_headers() {
        let base = sample_header();
        let mut cases: Vec<String> = Vec::new();
        let mut h = base.clone();
        h.v = 2;
        cases.push(json(&h));
        let mut h = base.clone();
        h.kdf.alg = "argon2i".into();
        cases.push(json(&h));
        let mut h = base.clone();
        h.kdf.m = 32 * 1024;
        h.kdf.t = 3;
        cases.push(json(&h));
        let mut h = base.clone();
        h.slots.pop();
        cases.push(json(&h));
        let mut h = base.clone();
        h.slots.push(h.slots[1].clone());
        cases.push(json(&h));
        let mut h = base.clone();
        h.slots.swap(0, 1);
        h.slots[0] = h.slots[1].clone();
        cases.push(json(&h));
        let mut h = base.clone();
        if let Slot::Device { id, .. } = &mut h.slots[0] {
            *id = String::new();
        }
        cases.push(json(&h));
        let mut h = base.clone();
        if let Slot::Device { id, .. } = &mut h.slots[0] {
            *id = "x".repeat(MAX_ID_LEN + 1);
        }
        cases.push(json(&h));
        let mut h = base.clone();
        if let Slot::Device { sealed, .. } = &mut h.slots[0] {
            sealed.0 = vec![1; MAX_SEALED_LEN + 1];
        }
        cases.push(json(&h));
        let good = json(&base);
        cases.push(good.replacen(r#""v":1,"#, r#""v":1,"extra":true,"#, 1));
        cases.push(good.replacen(r#""type":"recovery","#, r#""type":"recovery","x":1,"#, 1));
        cases.push(good.replacen(r#""type":"recovery""#, r#""type":"other""#, 1));
        cases.push(good.replacen(r#""v":1,"#, r#""v":1,"v":1,"#, 1));
        cases.push(good.replacen(r#""provider":"tpm""#, r#""provider":"tpm2""#, 1));
        cases.push(good.replacen("AQEBAQEBAQEBAQEBAQEBAQ==", "AQEBAQEBAQEBAQEBAQEB", 1));
        cases.push(good.replacen("AQEBAQEBAQEBAQEBAQEBAQ==", "AQEBAQEBAQEBAQEBAQEBAQ=!", 1));
        cases.push(good.replacen("AQEBAQEBAQEBAQEBAQEBAQ==", "AQEBAQEBAQEBAQEBAQEBAR==", 1));
        cases.push(good.replacen('{', "[", 1));
        cases.push("null".into());
        for (i, case) in cases.iter().enumerate() {
            assert!(
                parse(&file_with(case, BLOCK + TAG_LEN)).is_err(),
                "case {i}: {case}"
            );
        }
        let mut bad_utf8 = good.clone().into_bytes();
        bad_utf8[30] = 0xff;
        assert!(parse(&build(&bad_utf8, &[0; BLOCK + TAG_LEN]).unwrap()).is_err());
    }

    #[test]
    fn padding_is_whole_blocks_of_spaces() {
        for len in [0, 1, BLOCK - 1, BLOCK, BLOCK + 1, 3 * BLOCK] {
            let mut v = Zeroizing::new(vec![b'x'; len]);
            pad(&mut v);
            assert_eq!(v.len() % BLOCK, 0);
            assert!(v.len() >= len.max(1));
            assert!(v[len..].iter().all(|&c| c == b' '));
        }
    }
}
