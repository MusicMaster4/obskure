//! The recovery key: 160 random bits written as 8 groups of 4 Crockford base32 characters.

use crate::crypto::{fill_random, uniform};
use crate::error::{Error, Result};
use serde::ser::{Serialize, SerializeSeq, Serializer};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const BYTES: usize = 20;
const CHARS: usize = 32;
pub(crate) const GROUPS: usize = 8;
const GROUP_LEN: usize = 4;

/// The recovery key. No `Debug`, `Clone` or `Serialize`; wiped on drop.
pub struct RecoveryKey(Zeroizing<[u8; BYTES]>);

impl RecoveryKey {
    pub(crate) fn generate() -> Result<Self> {
        let mut bytes = Zeroizing::new([0u8; BYTES]);
        fill_random(bytes.as_mut())?;
        Ok(RecoveryKey(bytes))
    }

    pub(crate) fn display_groups(bytes: Zeroizing<[u8; BYTES]>) -> RecoveryGroups {
        Self(bytes).groups()
    }

    /// Reads a typed key forgivingly: any case, whitespace and dashes ignored,
    /// `I` and `L` read as `1`, `O` as `0`.
    pub fn parse(text: &str) -> Result<Self> {
        let symbols = symbols(text).ok_or(Error::WrongRecoveryKey)?;
        if symbols.len() != CHARS {
            return Err(Error::WrongRecoveryKey);
        }
        let mut bytes = Zeroizing::new([0u8; BYTES]);
        let mut acc: u64 = 0;
        let mut bits = 0;
        let mut at = 0;
        for &s in symbols.iter() {
            acc = (acc << 5) | u64::from(s);
            bits += 5;
            while bits >= 8 {
                bits -= 8;
                bytes[at] = u8::try_from((acc >> bits) & 0xff).unwrap_or(0);
                at += 1;
            }
            acc &= (1 << bits) - 1;
        }
        Ok(RecoveryKey(bytes))
    }

    pub(crate) fn bytes(&self) -> &[u8; BYTES] {
        &self.0
    }

    /// The 32 characters without separators, as stored in the payload.
    pub(crate) fn text(&self) -> Zeroizing<String> {
        let mut out = Zeroizing::new(String::with_capacity(CHARS));
        let mut acc: u64 = 0;
        let mut bits = 0;
        for &b in self.0.iter() {
            acc = (acc << 8) | u64::from(b);
            bits += 8;
            while bits >= 5 {
                bits -= 5;
                out.push(char::from(
                    ALPHABET[usize::try_from((acc >> bits) & 31).unwrap_or(0)],
                ));
            }
            acc &= (1 << bits) - 1;
        }
        out
    }

    /// The 8 groups the user writes down.
    pub fn groups(&self) -> RecoveryGroups {
        let text = self.text();
        RecoveryGroups(
            text.as_bytes()
                .chunks(GROUP_LEN)
                .map(|c| Zeroizing::new(String::from_utf8_lossy(c).into_owned()))
                .collect(),
        )
    }

    /// Whether `answer` is group `index`, read with the same forgiveness as `parse`.
    pub(crate) fn group_matches(&self, index: usize, answer: &str) -> bool {
        let Some(given) = symbols(answer) else {
            return false;
        };
        let text = self.text();
        let Some(expected) = text.as_bytes().chunks(GROUP_LEN).nth(index) else {
            return false;
        };
        let expected: Vec<u8> = expected.iter().filter_map(|&c| symbol(c)).collect();
        given.len() == GROUP_LEN && bool::from(given.as_slice().ct_eq(&expected))
    }
}

/// Two distinct group indexes, in order, for the user to type back.
pub(crate) fn pick_two() -> Result<[usize; 2]> {
    let n = u32::try_from(GROUPS).unwrap_or(8);
    let a = uniform(n)?;
    let mut b = uniform(n - 1)?;
    if b >= a {
        b += 1;
    }
    let (a, b) = (a.min(b), a.max(b));
    Ok([a as usize, b as usize])
}

/// The groups of a recovery key, shown once. Serializes as an array of strings.
pub struct RecoveryGroups(Vec<Zeroizing<String>>);

impl RecoveryGroups {
    pub fn as_strs(&self) -> Vec<&str> {
        self.0.iter().map(|s| s.as_str()).collect()
    }
}

impl Serialize for RecoveryGroups {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(self.0.len()))?;
        for g in &self.0 {
            seq.serialize_element(g.as_str())?;
        }
        seq.end()
    }
}

/// The `RecoveryKey` of `app/src/lib/api.ts`: the groups and the two to ask back.
#[derive(serde::Serialize)]
pub struct RecoveryKeyView {
    pub groups: RecoveryGroups,
    pub ask: [usize; 2],
}

fn symbol(c: u8) -> Option<u8> {
    let c = c.to_ascii_uppercase();
    let c = match c {
        b'I' | b'L' => b'1',
        b'O' => b'0',
        other => other,
    };
    ALPHABET
        .iter()
        .position(|&a| a == c)
        .and_then(|p| u8::try_from(p).ok())
}

/// The 5-bit values of `text`, skipping whitespace (line breaks from a pasted
/// printout included) and dashes. `None` on any other stray character.
fn symbols(text: &str) -> Option<Zeroizing<Vec<u8>>> {
    let mut out = Zeroizing::new(Vec::with_capacity(text.len()));
    for c in text.chars() {
        if c.is_whitespace() || c == '-' {
            continue;
        }
        let byte = u8::try_from(c).ok().filter(u8::is_ascii)?;
        out.push(symbol(byte)?);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_groups() {
        let key = RecoveryKey::generate().unwrap();
        let groups = key.groups();
        assert_eq!(groups.0.len(), GROUPS);
        assert!(groups.0.iter().all(|g| g.len() == GROUP_LEN));
        let typed = groups.as_strs().join("-");
        assert_eq!(RecoveryKey::parse(&typed).unwrap().bytes(), key.bytes());
    }

    #[test]
    fn view_matches_api() {
        let key = RecoveryKey(Zeroizing::new([0xff; BYTES]));
        let view = RecoveryKeyView {
            groups: key.groups(),
            ask: [1, 6],
        };
        let groups = vec!["ZZZZ"; GROUPS];
        let expected = serde_json::json!({ "groups": groups, "ask": [1, 6] });
        assert_eq!(serde_json::to_value(&view).unwrap(), expected);
    }

    #[test]
    fn known_encoding() {
        let key = RecoveryKey(Zeroizing::new([0xff; BYTES]));
        assert_eq!(key.text().as_str(), "ZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ");
        let key = RecoveryKey(Zeroizing::new([0; BYTES]));
        assert_eq!(key.text().as_str(), "00000000000000000000000000000000");
        let mut bytes = [0u8; BYTES];
        bytes[19] = 1;
        assert_eq!(
            RecoveryKey(Zeroizing::new(bytes)).text().as_str(),
            "00000000000000000000000000000001"
        );
    }

    #[test]
    fn forgiving_input() {
        let canonical = "0123-4567-89AB-CDEF-GHJK-MNPQ-RSTV-WXYZ";
        let key = RecoveryKey::parse(canonical).unwrap();
        for variant in [
            "0123 4567 89ab cdef ghjk mnpq rstv wxyz",
            "o123456789abcdefghjkmnpqrstvwxyz",
            "O1234567 89ABCDEF GHJKMNPQ RSTVWXYZ",
            "0I23-4567-89AB-CDEF-GHJK-MNPQ-RSTV-WXYZ",
            "0l23-4567-89AB-CDEF-GHJK-MNPQ-RSTV-WXYZ",
            " 0123-4567-89AB-CDEF-GHJK-MNPQ-RSTV-WXYZ\t",
        ] {
            assert_eq!(
                RecoveryKey::parse(variant).unwrap().bytes(),
                key.bytes(),
                "{variant}"
            );
        }
    }

    #[test]
    fn pasted_line_breaks_and_wide_spaces_are_ignored() {
        let key = RecoveryKey::parse("0123-4567-89AB-CDEF-GHJK-MNPQ-RSTV-WXYZ").unwrap();
        for pasted in [
            "0123 4567 89AB CDEF\r\nGHJK MNPQ RSTV WXYZ\r\n",
            "0123\u{a0}4567\u{a0}89AB\u{a0}CDEF\nGHJK-MNPQ-RSTV-WXYZ",
        ] {
            assert_eq!(
                RecoveryKey::parse(pasted).unwrap().bytes(),
                key.bytes(),
                "{pasted:?}"
            );
        }
        assert!(key.group_matches(1, "4567\r\n"));
    }

    #[test]
    fn rejects_malformed() {
        for bad in [
            "",
            "0123-4567-89AB-CDEF-GHJK-MNPQ-RSTV-WXY",
            "0123-4567-89AB-CDEF-GHJK-MNPQ-RSTV-WXYZ0",
            "U123-4567-89AB-CDEF-GHJK-MNPQ-RSTV-WXYZ",
            "0123_4567_89AB_CDEF_GHJK_MNPQ_RSTV_WXYZ",
            "0123-4567-89AB-CDEF-GHJK-MNPQ-RSTV-WXYÉ",
        ] {
            assert_eq!(
                RecoveryKey::parse(bad).err(),
                Some(Error::WrongRecoveryKey),
                "{bad}"
            );
        }
    }

    #[test]
    fn group_answers() {
        let key = RecoveryKey::parse("0123-4567-89AB-CDEF-GHJK-MNPQ-RSTV-WXYZ").unwrap();
        assert!(key.group_matches(0, "o123"));
        assert!(key.group_matches(2, "89ab"));
        assert!(key.group_matches(7, " W X Y Z "));
        assert!(!key.group_matches(7, "WXY"));
        assert!(!key.group_matches(1, "89AB"));
        assert!(!key.group_matches(8, "0123"));
    }

    #[test]
    fn picks_two_distinct_sorted() {
        for _ in 0..200 {
            let [a, b] = pick_two().unwrap();
            assert!(a < b && b < GROUPS);
        }
    }
}
