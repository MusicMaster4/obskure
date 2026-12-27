//! RFC 6238 one-time codes: the vault's authenticator and the codes saved in items.

use crate::base32;
use crate::clock::SECOND;
use crate::crypto::fill_random;
use crate::error::{Error, Result};
use hmac::{Hmac, KeyInit, Mac};
use serde::Serialize;
use sha1::Sha1;
use sha2::{Sha256, Sha512};
use subtle::ConstantTimeEq;
use url::Url;
use zeroize::Zeroizing;

const MIN_SECRET: usize = 5;
const MAX_SECRET: usize = 128;
const MAX_PERIOD: u32 = 86_400;
const VAULT_SECRET: usize = 20;
const VAULT_PERIOD: u64 = 30;
const VAULT_DIGITS: u8 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algorithm {
    Sha1,
    Sha256,
    Sha512,
}

impl Algorithm {
    fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_uppercase().as_str() {
            "SHA1" => Some(Algorithm::Sha1),
            "SHA256" => Some(Algorithm::Sha256),
            "SHA512" => Some(Algorithm::Sha512),
            _ => None,
        }
    }
}

/// The `Otp` of `app/src/lib/api.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Otp {
    pub code: String,
    pub period: u32,
    /// Epoch ms when this code stops working.
    pub expires_at: u64,
}

/// A code generator saved in an item. No `Debug`; the secret wipes itself.
pub struct Totp {
    secret: Zeroizing<Vec<u8>>,
    algorithm: Algorithm,
    digits: u8,
    period: u32,
}

impl Totp {
    /// A base32 secret, or an `otpauth://totp/` link with SHA1, SHA256 or SHA512,
    /// 6 to 8 digits and any period up to a day.
    pub fn parse(input: &str) -> Result<Self> {
        let input = input.trim();
        if input.len() > 4096 {
            return Err(Error::Invalid("otp"));
        }
        if input
            .get(..10)
            .is_some_and(|s| s.eq_ignore_ascii_case("otpauth://"))
        {
            return Self::parse_uri(input);
        }
        let secret = secret_from_base32(input)?;
        Ok(Totp {
            secret,
            algorithm: Algorithm::Sha1,
            digits: 6,
            period: 30,
        })
    }

    fn parse_uri(input: &str) -> Result<Self> {
        let url = Url::parse(input).map_err(|_| Error::Invalid("otp"))?;
        if !url
            .host_str()
            .is_some_and(|h| h.eq_ignore_ascii_case("totp"))
        {
            return Err(Error::Invalid("otp type"));
        }
        let (mut secret, mut algorithm, mut digits, mut period) = (None, None, None, None);
        for (key, value) in url.query_pairs() {
            let slot_taken = match key.to_ascii_lowercase().as_str() {
                "secret" => secret.replace(secret_from_base32(&value)?).is_some(),
                "algorithm" => algorithm
                    .replace(Algorithm::parse(&value).ok_or(Error::Invalid("otp algorithm"))?)
                    .is_some(),
                "digits" => digits
                    .replace(
                        value
                            .parse::<u8>()
                            .map_err(|_| Error::Invalid("otp digits"))?,
                    )
                    .is_some(),
                "period" => period
                    .replace(
                        value
                            .parse::<u32>()
                            .map_err(|_| Error::Invalid("otp period"))?,
                    )
                    .is_some(),
                _ => false,
            };
            if slot_taken {
                return Err(Error::Invalid("otp parameter repeated"));
            }
        }
        let digits = digits.unwrap_or(6);
        let period = period.unwrap_or(30);
        if !(6..=8).contains(&digits) {
            return Err(Error::Invalid("otp digits"));
        }
        if !(1..=MAX_PERIOD).contains(&period) {
            return Err(Error::Invalid("otp period"));
        }
        Ok(Totp {
            secret: secret.ok_or(Error::Invalid("otp secret"))?,
            algorithm: algorithm.unwrap_or(Algorithm::Sha1),
            digits,
            period,
        })
    }

    pub fn algorithm(&self) -> Algorithm {
        self.algorithm
    }

    pub fn digits(&self) -> u8 {
        self.digits
    }

    pub fn period(&self) -> u32 {
        self.period
    }

    pub fn code(&self, now_ms: u64) -> String {
        let step = now_ms / SECOND / u64::from(self.period);
        format_code(
            hotp(&self.secret, step, self.algorithm, self.digits),
            self.digits,
        )
    }

    pub fn otp(&self, now_ms: u64) -> Otp {
        let period_ms = u64::from(self.period) * SECOND;
        let step = now_ms / period_ms;
        Otp {
            code: self.code(now_ms),
            period: self.period,
            expires_at: (step + 1) * period_ms,
        }
    }
}

fn secret_from_base32(text: &str) -> Result<Zeroizing<Vec<u8>>> {
    let secret = base32::decode(text).ok_or(Error::Invalid("otp secret"))?;
    if !(MIN_SECRET..=MAX_SECRET).contains(&secret.len()) {
        return Err(Error::Invalid("otp secret"));
    }
    Ok(secret)
}

pub(crate) fn hotp(secret: &[u8], counter: u64, algorithm: Algorithm, digits: u8) -> u32 {
    let msg = counter.to_be_bytes();
    let mac: Vec<u8> = match algorithm {
        Algorithm::Sha1 => mac::<Hmac<Sha1>>(secret, &msg),
        Algorithm::Sha256 => mac::<Hmac<Sha256>>(secret, &msg),
        Algorithm::Sha512 => mac::<Hmac<Sha512>>(secret, &msg),
    };
    let offset = usize::from(mac[mac.len() - 1] & 0x0f);
    let word = u32::from_be_bytes([
        mac[offset],
        mac[offset + 1],
        mac[offset + 2],
        mac[offset + 3],
    ]) & 0x7fff_ffff;
    word % 10u32.pow(u32::from(digits))
}

fn mac<M: Mac + KeyInit>(key: &[u8], msg: &[u8]) -> Vec<u8> {
    // HMAC takes keys of any length, so this cannot fail.
    let mut m = <M as KeyInit>::new_from_slice(key)
        .unwrap_or_else(|_| unreachable!("hmac accepts any key length"));
    m.update(msg);
    m.finalize().into_bytes().to_vec()
}

fn format_code(value: u32, digits: u8) -> String {
    format!("{value:0width$}", width = usize::from(digits))
}

/// The vault's own authenticator: SHA-1, 6 digits, 30 seconds.
/// No `Debug`; the secret wipes itself.
pub struct Enrollment {
    secret: Zeroizing<Vec<u8>>,
}

impl Enrollment {
    pub(crate) fn generate() -> Result<Self> {
        let mut secret = Zeroizing::new(vec![0u8; VAULT_SECRET]);
        fill_random(&mut secret)?;
        Ok(Enrollment { secret })
    }

    pub(crate) fn from_base32(text: &str) -> Result<Self> {
        Ok(Enrollment {
            secret: secret_from_base32(text).map_err(|_| Error::Corrupt)?,
        })
    }

    pub(crate) fn base32(&self) -> Zeroizing<String> {
        base32::encode(&self.secret)
    }

    /// The secret as the user types it into an authenticator app: base32 in groups of 4.
    pub fn secret(&self) -> Zeroizing<String> {
        base32::grouped(&self.base32())
    }

    /// The `otpauth://` link the QR code carries.
    pub fn uri(&self) -> Zeroizing<String> {
        let mut uri = Zeroizing::new(String::with_capacity(128));
        uri.push_str("otpauth://totp/Obskure:vault?secret=");
        uri.push_str(&self.base32());
        uri.push_str("&issuer=Obskure&algorithm=SHA1&digits=6&period=30");
        uri
    }

    /// The step of `code` if it is valid now (one step of drift either way) and
    /// newer than `last_step`. Every candidate is computed and compared in constant time.
    pub(crate) fn verify(&self, code: &str, last_step: u64, now_ms: u64) -> Option<u64> {
        let typed: Zeroizing<Vec<u8>> =
            Zeroizing::new(code.bytes().filter(|c| *c != b' ').collect());
        let well_formed =
            typed.len() == usize::from(VAULT_DIGITS) && typed.iter().all(u8::is_ascii_digit);
        let step = now_ms / SECOND / VAULT_PERIOD;
        let mut accepted = None;
        for candidate in [step.saturating_sub(1), step, step + 1] {
            let expected = format_code(
                hotp(&self.secret, candidate, Algorithm::Sha1, VAULT_DIGITS),
                VAULT_DIGITS,
            );
            let same = bool::from(expected.as_bytes().ct_eq(&typed));
            if same && well_formed && candidate > last_step {
                accepted = Some(candidate);
            }
        }
        accepted
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn code_at(&self, now_ms: u64) -> String {
        format_code(
            hotp(
                &self.secret,
                now_ms / SECOND / VAULT_PERIOD,
                Algorithm::Sha1,
                VAULT_DIGITS,
            ),
            VAULT_DIGITS,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA1_KEY: &str = "12345678901234567890";

    #[test]
    fn otp_matches_api() {
        let totp =
            Totp::parse("otpauth://totp/x?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&period=60")
                .unwrap();
        let otp = totp.otp(59_000);
        assert_eq!((otp.period, otp.expires_at), (60, 60_000));
        let json = serde_json::to_value(&otp).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "code": otp.code, "period": 60, "expiresAt": 60_000 })
        );
    }
    const SHA256_KEY: &str = "12345678901234567890123456789012";
    const SHA512_KEY: &str = "1234567890123456789012345678901234567890123456789012345678901234";

    fn totp(key: &str, algorithm: Algorithm) -> Totp {
        Totp {
            secret: Zeroizing::new(key.as_bytes().to_vec()),
            algorithm,
            digits: 8,
            period: 30,
        }
    }

    #[test]
    fn rfc6238_appendix_b() {
        let table: [(u64, &str, &str, &str); 6] = [
            (59, "94287082", "46119246", "90693936"),
            (1_111_111_109, "07081804", "68084774", "25091201"),
            (1_111_111_111, "14050471", "67062674", "99943326"),
            (1_234_567_890, "89005924", "91819424", "93441116"),
            (2_000_000_000, "69279037", "90698825", "38618901"),
            (20_000_000_000, "65353130", "77737706", "47863826"),
        ];
        for (t, sha1, sha256, sha512) in table {
            let ms = t * 1000;
            assert_eq!(totp(SHA1_KEY, Algorithm::Sha1).code(ms), sha1);
            assert_eq!(totp(SHA256_KEY, Algorithm::Sha256).code(ms), sha256);
            assert_eq!(totp(SHA512_KEY, Algorithm::Sha512).code(ms), sha512);
        }
    }

    #[test]
    fn parses_base32_and_links() {
        let b32 = base32::encode(SHA1_KEY.as_bytes());
        let plain = Totp::parse(&format!(" {} ", b32.to_lowercase())).unwrap();
        assert_eq!(
            (plain.algorithm(), plain.digits(), plain.period()),
            (Algorithm::Sha1, 6, 30)
        );
        assert_eq!(plain.secret.as_slice(), SHA1_KEY.as_bytes());

        let b32 = base32::encode(SHA512_KEY.as_bytes());
        let link = format!("otpauth://totp/Site:me%40mail.com?secret={}&issuer=Site&algorithm=sha512&digits=8&period=60", b32.as_str());
        let t = Totp::parse(&link).unwrap();
        assert_eq!(
            (t.algorithm(), t.digits(), t.period()),
            (Algorithm::Sha512, 8, 60)
        );
        // Period 60 doubles the step length: T=59 s is still step 0 of the 60 s clock.
        assert_eq!(t.code(59_000), totp(SHA512_KEY, Algorithm::Sha512).code(0));
        let otp = t.otp(61_000);
        assert_eq!((otp.period, otp.expires_at), (60, 120_000));

        let odd = Totp::parse(&format!(
            "OTPAUTH://TOTP/x?SECRET={}&PERIOD=45&DIGITS=7",
            b32.as_str()
        ))
        .unwrap();
        assert_eq!((odd.digits(), odd.period()), (7, 45));
        assert_eq!(odd.code(0).len(), 7);
    }

    #[test]
    fn rejects_bad_otp() {
        let b32 = base32::encode(SHA1_KEY.as_bytes());
        let s = b32.as_str();
        for bad in [
            String::new(),
            "not base32 !".to_owned(),
            "MZXW".to_owned(),
            format!("otpauth://hotp/x?secret={s}&counter=1"),
            format!("otpauth://totp/x?secret={s}&algorithm=MD5"),
            format!("otpauth://totp/x?secret={s}&digits=5"),
            format!("otpauth://totp/x?secret={s}&digits=9"),
            format!("otpauth://totp/x?secret={s}&period=0"),
            format!("otpauth://totp/x?secret={s}&period=86401"),
            format!("otpauth://totp/x?secret={s}&secret={s}"),
            "otpauth://totp/x?issuer=nobody".to_owned(),
            format!("https://totp/x?secret={s}"),
        ] {
            assert!(Totp::parse(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn vault_codes_drift_and_replay() {
        let e = Enrollment::generate().unwrap();
        let now = 1_700_000_000_000u64;
        let step = now / 1000 / 30;
        let current = e.code_at(now);
        assert_eq!(e.verify(&current, 0, now), Some(step));
        assert_eq!(e.verify(&current, step, now), None, "same step twice");
        let previous = e.code_at(now - 30_000);
        assert_eq!(e.verify(&previous, 0, now), Some(step - 1));
        assert_eq!(e.verify(&previous, step - 1, now), None);
        let next = e.code_at(now + 30_000);
        assert_eq!(e.verify(&next, 0, now), Some(step + 1));
        let stale = e.code_at(now - 60_000);
        assert_eq!(e.verify(&stale, 0, now), None);
        let spaced = format!("{} {}", &current[..3], &current[3..]);
        assert_eq!(e.verify(&spaced, 0, now), Some(step));
        assert_eq!(e.verify("12345", 0, now), None);
        assert_eq!(e.verify("abcdef", 0, now), None);
        assert_eq!(e.verify(&format!("{current}0"), 0, now), None);
    }

    #[test]
    fn enrollment_text() {
        let e = Enrollment::from_base32("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ").unwrap();
        assert_eq!(
            e.secret().as_str(),
            "GEZD GNBV GY3T QOJQ GEZD GNBV GY3T QOJQ"
        );
        assert!(e
            .uri()
            .starts_with("otpauth://totp/Obskure:vault?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&"));
        let parsed = Totp::parse(&e.uri()).unwrap();
        assert_eq!(parsed.code(59_000), e.code_at(59_000));
    }
}
