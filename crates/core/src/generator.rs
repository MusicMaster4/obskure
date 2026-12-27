//! Random passwords and passphrases, sampled without bias, with their exact entropy.
//!
//! Random mode draws every character uniformly from the chosen alphabet and
//! redraws the whole password until each chosen class appears, so the result
//! is uniform over all passwords that satisfy the rules and the entropy is
//! the log of how many there are.
//!
//! Words mode joins words from the EFF large wordlist. Words that share a
//! character with the separator are left out, so the words can always be read
//! back from the phrase and the entropy is exact. Without a separator, every
//! word is capitalised for the same reason.

use crate::crypto::uniform;
use crate::error::{Error, Result};
use crate::strength::{strength, Strength};
use serde::ser::{Serialize, SerializeStruct, Serializer};
use serde::Deserialize;
use std::sync::OnceLock;
use zeroize::Zeroizing;

const LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const DIGITS: &str = "0123456789";
const SYMBOLS: &str = "!#$%&()*+,-./:;<=>?@[]^_{|}~";
const AMBIGUOUS: &str = "0Ol1I";
const LENGTH: std::ops::RangeInclusive<u32> = 4..=128;
const WORDS: std::ops::RangeInclusive<u32> = 3..=20;
const MAX_SEPARATOR: usize = 8;
const MIN_LIST: usize = 1000;
const WORDLIST: &str = include_str!("data/eff_large_wordlist.txt");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Random,
    Words,
}

/// The `GeneratorOptions` of `app/src/lib/api.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratorOptions {
    pub mode: Mode,
    pub length: u32,
    pub upper: bool,
    pub digits: bool,
    pub symbols: bool,
    /// Leave out 0 O l 1 I.
    pub readable: bool,
    pub words: u32,
    pub separator: String,
}

impl Default for GeneratorOptions {
    fn default() -> Self {
        GeneratorOptions {
            mode: Mode::Random,
            length: 20,
            upper: true,
            digits: true,
            symbols: true,
            readable: false,
            words: 5,
            separator: "-".into(),
        }
    }
}

/// The `Generated` of `app/src/lib/api.ts`. No `Debug`; the value wipes itself.
pub struct Generated {
    value: Zeroizing<String>,
    pub bits: f64,
    pub strength: Strength,
}

impl Generated {
    pub fn value(&self) -> &str {
        &self.value
    }
}

impl Serialize for Generated {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut s = serializer.serialize_struct("Generated", 3)?;
        s.serialize_field("value", self.value.as_str())?;
        s.serialize_field("bits", &self.bits)?;
        s.serialize_field("strength", &self.strength)?;
        s.end()
    }
}

pub fn generate(options: &GeneratorOptions) -> Result<Generated> {
    let (value, bits) = match options.mode {
        Mode::Random => random(options)?,
        Mode::Words => words(options)?,
    };
    let strength = strength(&value);
    Ok(Generated {
        value,
        bits,
        strength,
    })
}

/// The `generate` request from the extension: length and symbols, the rest default.
pub fn generate_for_site(length: Option<u32>, symbols: Option<bool>) -> Result<Generated> {
    let defaults = GeneratorOptions::default();
    generate(&GeneratorOptions {
        length: length.unwrap_or(defaults.length),
        symbols: symbols.unwrap_or(defaults.symbols),
        ..defaults
    })
}

fn class(chars: &str, readable: bool) -> Vec<char> {
    chars
        .chars()
        .filter(|c| !(readable && AMBIGUOUS.contains(*c)))
        .collect()
}

fn classes(options: &GeneratorOptions) -> Vec<Vec<char>> {
    let mut out = vec![class(LOWER, options.readable)];
    for (on, chars) in [
        (options.upper, UPPER),
        (options.digits, DIGITS),
        (options.symbols, SYMBOLS),
    ] {
        if on {
            out.push(class(chars, options.readable));
        }
    }
    out
}

fn pick<T: Copy>(from: &[T]) -> Result<T> {
    let n = u32::try_from(from.len()).map_err(|_| Error::Invalid("alphabet"))?;
    Ok(from[uniform(n)? as usize])
}

fn random(options: &GeneratorOptions) -> Result<(Zeroizing<String>, f64)> {
    if !LENGTH.contains(&options.length) {
        return Err(Error::Invalid("length"));
    }
    let classes = classes(options);
    let alphabet: Vec<char> = classes.concat();
    let len = options.length as usize;
    loop {
        let mut out = Zeroizing::new(String::with_capacity(len));
        for _ in 0..len {
            out.push(pick(&alphabet)?);
        }
        if classes
            .iter()
            .all(|c| out.chars().any(|ch| c.contains(&ch)))
        {
            let sizes: Vec<usize> = classes.iter().map(Vec::len).collect();
            return Ok((out, exact_bits(options.length, &sizes)));
        }
    }
}

/// log2 of the number of strings of length `n` over the union of `sizes`
/// that contain at least one character of every class, by inclusion-exclusion.
pub(crate) fn exact_bits(n: u32, sizes: &[usize]) -> f64 {
    let total: usize = sizes.iter().sum();
    let n_i = i32::try_from(n).unwrap_or(i32::MAX);
    let mut share = 0.0f64;
    for mask in 0u32..(1 << sizes.len()) {
        let missing: usize = sizes
            .iter()
            .enumerate()
            .filter(|(i, _)| mask & (1 << i) != 0)
            .map(|(_, s)| *s)
            .sum();
        let sign = if mask.count_ones() % 2 == 0 {
            1.0
        } else {
            -1.0
        };
        share += sign * ((total - missing) as f64 / total as f64).powi(n_i);
    }
    f64::from(n) * (total as f64).log2() + share.log2()
}

pub(crate) fn wordlist() -> &'static [&'static str] {
    static LIST: OnceLock<Vec<&'static str>> = OnceLock::new();
    LIST.get_or_init(|| {
        WORDLIST
            .lines()
            .filter_map(|line| line.trim_end().split_once('\t').map(|(_, w)| w))
            .collect()
    })
}

fn render(word: &str, capitalize: bool) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) if capitalize => first.to_uppercase().chain(chars).collect(),
        _ => word.to_owned(),
    }
}

fn words(options: &GeneratorOptions) -> Result<(Zeroizing<String>, f64)> {
    if !WORDS.contains(&options.words) {
        return Err(Error::Invalid("words"));
    }
    let sep = options.separator.as_str();
    if sep.chars().count() > MAX_SEPARATOR || sep.chars().any(char::is_control) {
        return Err(Error::Invalid("separator"));
    }
    let capitalize = options.upper || sep.is_empty();
    let list: Vec<String> = wordlist()
        .iter()
        .map(|w| render(w, capitalize))
        .filter(|w| !w.chars().any(|c| sep.contains(c)))
        .collect();
    if list.len() < MIN_LIST {
        return Err(Error::Invalid("separator"));
    }
    let mut out = Zeroizing::new(String::with_capacity(
        options.words as usize * (10 + sep.len()) + 2,
    ));
    for i in 0..options.words {
        if i > 0 {
            out.push_str(sep);
        }
        out.push_str(&list[uniform(u32::try_from(list.len()).unwrap_or(u32::MAX))? as usize]);
    }
    let mut bits = f64::from(options.words) * (list.len() as f64).log2();
    // Fixed positions at the end, so they never blur where a word stops.
    for (on, chars) in [(options.digits, DIGITS), (options.symbols, SYMBOLS)] {
        if on {
            let class = class(chars, options.readable);
            out.push(pick(&class)?);
            bits += (class.len() as f64).log2();
        }
    }
    Ok((out, bits))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    fn opts() -> GeneratorOptions {
        GeneratorOptions::default()
    }

    #[test]
    fn wordlist_is_the_eff_large_list() {
        let list = wordlist();
        assert_eq!(list.len(), 7776);
        assert_eq!(list.iter().collect::<HashSet<_>>().len(), 7776);
        assert_eq!(list[0], "abacus");
        assert_eq!(list[7775], "zoom");
        assert!(list
            .iter()
            .all(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase() || c == '-')));
        // Dice numbers 11111..66666 in order, each once.
        let mut expected = Vec::new();
        for n in 0..7776u32 {
            let mut digits = String::new();
            let mut v = n;
            let mut d = [0u32; 5];
            for slot in d.iter_mut().rev() {
                *slot = v % 6 + 1;
                v /= 6;
            }
            for x in d {
                digits.push(char::from_digit(x, 10).unwrap());
            }
            expected.push(digits);
        }
        let dice: Vec<&str> = WORDLIST
            .lines()
            .map(|l| l.split('\t').next().unwrap())
            .collect();
        assert_eq!(dice, expected);
        assert_eq!(
            crate::crypto::sha256(WORDLIST.as_bytes()).to_vec(),
            crate::crypto::hex("addd35536511597a02fa0a9ff1e5284677b8883b83e986e43f15a3db996b903e")
        );
    }

    #[test]
    fn random_respects_options_and_classes() {
        for (upper, digits, symbols, readable) in [
            (true, true, true, false),
            (false, false, false, false),
            (true, false, true, true),
            (false, true, false, true),
        ] {
            let o = GeneratorOptions {
                length: 4,
                upper,
                digits,
                symbols,
                readable,
                ..opts()
            };
            for _ in 0..300 {
                let g = generate(&o).unwrap();
                let v = g.value();
                assert_eq!(v.chars().count(), 4);
                assert!(v.chars().any(|c| c.is_ascii_lowercase()));
                assert_eq!(v.chars().any(|c| c.is_ascii_uppercase()), upper, "{v}");
                assert_eq!(v.chars().any(|c| c.is_ascii_digit()), digits, "{v}");
                assert_eq!(v.chars().any(|c| SYMBOLS.contains(c)), symbols, "{v}");
                if readable {
                    assert!(!v.chars().any(|c| AMBIGUOUS.contains(c)), "{v}");
                }
            }
        }
    }

    #[test]
    fn random_is_uniform_per_character() {
        let o = GeneratorOptions {
            length: 64,
            readable: true,
            ..opts()
        };
        let alphabet: Vec<char> = classes(&o).concat();
        let mut counts: HashMap<char, u32> = HashMap::new();
        let mut total = 0u32;
        for _ in 0..400 {
            for c in generate(&o).unwrap().value().chars() {
                *counts.entry(c).or_default() += 1;
                total += 1;
            }
        }
        assert_eq!(counts.len(), alphabet.len());
        let expected = f64::from(total) / alphabet.len() as f64;
        let chi: f64 = alphabet
            .iter()
            .map(|c| (f64::from(counts[c]) - expected).powi(2) / expected)
            .sum();
        // 83 degrees of freedom; p = 0.0001 at about 135.
        assert!(chi < 135.0, "chi square {chi}");
    }

    #[test]
    fn bits_are_exact() {
        // Compare against a direct count in integers for lengths small enough to fit.
        let sizes = [26usize, 26, 10, 28];
        for n in 4..=12u32 {
            let total: u128 = sizes.iter().sum::<usize>() as u128;
            let mut count: i128 = 0;
            for mask in 0u32..16 {
                let missing: u128 = (0..4)
                    .filter(|i| mask & (1 << i) != 0)
                    .map(|i| sizes[i] as u128)
                    .sum();
                let term = (total - missing).pow(n) as i128;
                count += if mask.count_ones() % 2 == 0 {
                    term
                } else {
                    -term
                };
            }
            let expected = (count as f64).log2();
            assert!((exact_bits(n, &sizes) - expected).abs() < 1e-9, "n={n}");
        }
        assert!((exact_bits(20, &[26]) - 20.0 * 26f64.log2()).abs() < 1e-9);
        let g = generate(&GeneratorOptions {
            length: 20,
            ..opts()
        })
        .unwrap();
        assert!((g.bits - exact_bits(20, &[26, 26, 10, 28])).abs() < 1e-9);
        assert!(g.bits > 125.0 && g.bits < 130.0);
    }

    #[test]
    fn words_mode() {
        let o = GeneratorOptions {
            mode: Mode::Words,
            words: 5,
            separator: "-".into(),
            upper: false,
            digits: false,
            symbols: false,
            ..opts()
        };
        let list: HashSet<&str> = wordlist().iter().copied().collect();
        for _ in 0..200 {
            let g = generate(&o).unwrap();
            let parts: Vec<&str> = g.value().split('-').collect();
            assert_eq!(parts.len(), 5);
            assert!(parts.iter().all(|p| list.contains(p) && !p.contains('-')));
        }
        let hyphenated = wordlist().iter().filter(|w| w.contains('-')).count();
        assert_eq!(hyphenated, 4);
        let g = generate(&o).unwrap();
        assert!((g.bits - 5.0 * ((7776 - hyphenated) as f64).log2()).abs() < 1e-9);

        let spaced = GeneratorOptions {
            separator: " ".into(),
            ..o.clone()
        };
        assert!((generate(&spaced).unwrap().bits - 5.0 * 7776f64.log2()).abs() < 1e-9);

        let joined = GeneratorOptions {
            separator: String::new(),
            words: 4,
            ..o.clone()
        };
        let g = generate(&joined).unwrap();
        assert_eq!(
            g.value().chars().filter(char::is_ascii_uppercase).count(),
            4,
            "{}",
            g.value()
        );

        let extras = GeneratorOptions {
            separator: ".".into(),
            upper: true,
            digits: true,
            symbols: true,
            readable: true,
            ..o.clone()
        };
        let g = generate(&extras).unwrap();
        let v = g.value();
        let tail: Vec<char> = v.chars().rev().take(2).collect();
        assert!(
            SYMBOLS.contains(tail[0]) && tail[1].is_ascii_digit() && !"01".contains(tail[1]),
            "{v}"
        );
        let expected = 5.0 * 7776f64.log2() + 8f64.log2() + 28f64.log2();
        assert!((g.bits - expected).abs() < 1e-9);
        assert!(v
            .split('.')
            .take(5)
            .all(|w| w.chars().next().unwrap().is_ascii_uppercase()));
    }

    #[test]
    fn rejects_out_of_range() {
        for o in [
            GeneratorOptions {
                length: 3,
                ..opts()
            },
            GeneratorOptions {
                length: 129,
                ..opts()
            },
            GeneratorOptions {
                mode: Mode::Words,
                words: 2,
                ..opts()
            },
            GeneratorOptions {
                mode: Mode::Words,
                words: 21,
                ..opts()
            },
            GeneratorOptions {
                mode: Mode::Words,
                separator: "\n".into(),
                ..opts()
            },
            GeneratorOptions {
                mode: Mode::Words,
                separator: "aeiou".into(),
                ..opts()
            },
            GeneratorOptions {
                mode: Mode::Words,
                separator: "-".repeat(9),
                ..opts()
            },
        ] {
            assert!(generate(&o).is_err(), "{o:?}");
        }
    }

    #[test]
    fn options_deserialize_from_api() {
        let o: GeneratorOptions = serde_json::from_str(
            r#"{"mode":"words","length":16,"upper":true,"digits":false,"symbols":false,"readable":true,"words":6,"separator":"_"}"#,
        )
        .unwrap();
        assert_eq!(
            (o.mode, o.words, o.separator.as_str()),
            (Mode::Words, 6, "_")
        );
        let g = generate(&o).unwrap();
        let json = serde_json::to_value(&g).unwrap();
        assert_eq!(json["value"], g.value());
        assert!(json["strength"]["score"].is_number());
        let site = generate_for_site(Some(32), Some(false)).unwrap();
        assert_eq!(site.value().len(), 32);
        assert!(!site.value().chars().any(|c| SYMBOLS.contains(c)));
    }
}
