//! RFC 4648 base32 for authenticator secrets, read forgivingly.

use zeroize::Zeroizing;

const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

pub(crate) fn encode(bytes: &[u8]) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(bytes.len().div_ceil(5) * 8));
    let mut acc: u64 = 0;
    let mut bits = 0;
    for &b in bytes {
        acc = (acc << 8) | u64::from(b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(char::from(ALPHABET[index(acc >> bits)]));
        }
        acc &= (1 << bits) - 1;
    }
    if bits > 0 {
        out.push(char::from(ALPHABET[index(acc << (5 - bits))]));
    }
    out
}

/// Any case, spaces, dashes and trailing `=` ignored. Leftover bits are dropped.
/// `None` on any other character or when nothing is left.
pub(crate) fn decode(text: &str) -> Option<Zeroizing<Vec<u8>>> {
    let trimmed = text.trim().trim_end_matches('=');
    let mut out = Zeroizing::new(Vec::with_capacity(trimmed.len() * 5 / 8 + 1));
    let mut acc: u64 = 0;
    let mut bits = 0;
    for c in trimmed.bytes() {
        if matches!(c, b' ' | b'-' | b'\t') {
            continue;
        }
        let c = c.to_ascii_uppercase();
        let v = ALPHABET.iter().position(|&a| a == c)?;
        acc = (acc << 5) | v as u64;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((acc >> bits) & 0xff).unwrap_or(0));
        }
        acc &= (1 << bits) - 1;
    }
    (!out.is_empty()).then_some(out)
}

/// Groups of four separated by spaces, as the onboarding screen shows them.
pub(crate) fn grouped(text: &str) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(text.len() + text.len() / 4));
    for (i, c) in text.chars().enumerate() {
        if i > 0 && i % 4 == 0 {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

fn index(v: u64) -> usize {
    usize::try_from(v & 31).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc4648_vectors() {
        for (plain, coded) in [
            ("f", "MY"),
            ("fo", "MZXQ"),
            ("foo", "MZXW6"),
            ("foob", "MZXW6YQ"),
            ("fooba", "MZXW6YTB"),
            ("foobar", "MZXW6YTBOI"),
        ] {
            assert_eq!(encode(plain.as_bytes()).as_str(), coded);
            assert_eq!(decode(coded).unwrap().as_slice(), plain.as_bytes());
        }
    }

    #[test]
    fn forgiving() {
        assert_eq!(decode("mzxw 6ytb oi======").unwrap().as_slice(), b"foobar");
        assert_eq!(decode("MZXW-6YTB-OI").unwrap().as_slice(), b"foobar");
        assert!(decode("MZXW1").is_none());
        assert!(decode("").is_none());
        assert!(decode("A").is_none());
        assert!(decode("====").is_none());
    }

    #[test]
    fn groups_of_four() {
        assert_eq!(grouped("ABCDEFGHIJ").as_str(), "ABCD EFGH IJ");
    }
}
