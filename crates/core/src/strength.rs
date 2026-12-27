//! Password strength through zxcvbn, in the shape of `Strength` in `app/src/lib/api.ts`.

use serde::Serialize;
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;
use zxcvbn::feedback::{Feedback, Suggestion, Warning};

/// A master password needs at least this score.
pub const MASTER_MIN_SCORE: u8 = 3;
/// zxcvbn only looks at the first 100 characters.
const ZXCVBN_CHARS: usize = 100;
// NFKC grows text by at most 18 code points per code point (UAX #15).
const NFKC_GROWTH: usize = 18;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Strength {
    /// 0 to 4.
    pub score: u8,
    /// Short and human: "3 hours", "centuries".
    pub crack_time: String,
    pub hint: Option<&'static str>,
}

/// Crack time assumes an offline attack on a slow hash, 10 000 guesses a second.
/// Scores the NFKC form, which is what Argon2id receives for a master password:
/// typed with a full-width IME, `password` is still `password`.
pub fn strength(password: &str) -> Strength {
    let entropy = zxcvbn::zxcvbn(&nfkc_head(password), &[]);
    let score = u8::from(entropy.score());
    let crack_time = match entropy
        .crack_times()
        .offline_slow_hashing_1e4_per_second()
        .to_string()
    {
        t if t == "less than a second" => "instant".to_owned(),
        t => t,
    };
    let hint = (score < MASTER_MIN_SCORE).then(|| hint(entropy.feedback()));
    Strength {
        score,
        crack_time,
        hint,
    }
}

pub(crate) fn score(password: &str) -> u8 {
    u8::from(zxcvbn::zxcvbn(password, &[]).score())
}

/// The score of a master password, taken on the text Argon2id receives.
pub(crate) fn master_score(password: &str) -> u8 {
    score(&nfkc_head(password))
}

/// NFKC of the characters zxcvbn looks at, sized so it never reallocates.
fn nfkc_head(password: &str) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(ZXCVBN_CHARS * NFKC_GROWTH * 4));
    out.extend(password.chars().take(ZXCVBN_CHARS).nfkc());
    out
}

fn hint(feedback: Option<&Feedback>) -> &'static str {
    let Some(feedback) = feedback else {
        return "Make it longer";
    };
    if let Some(warning) = feedback.warning() {
        return match warning {
            Warning::StraightRowsOfKeysAreEasyToGuess
            | Warning::ShortKeyboardPatternsAreEasyToGuess => "Avoid keyboard patterns",
            Warning::RepeatsLikeAaaAreEasyToGuess
            | Warning::RepeatsLikeAbcAbcAreOnlySlightlyHarderToGuess => "Avoid repeats",
            Warning::ThisIsATop10Password
            | Warning::ThisIsATop100Password
            | Warning::ThisIsACommonPassword
            | Warning::ThisIsSimilarToACommonlyUsedPassword => "Too common",
            Warning::SequencesLikeAbcAreEasyToGuess => "Avoid sequences",
            Warning::RecentYearsAreEasyToGuess | Warning::DatesAreOftenEasyToGuess => {
                "Avoid dates and years"
            }
            Warning::AWordByItselfIsEasyToGuess => "Add more words",
            Warning::NamesAndSurnamesByThemselvesAreEasyToGuess
            | Warning::CommonNamesAndSurnamesAreEasyToGuess => "Avoid names",
        };
    }
    match feedback.suggestions().first() {
        Some(Suggestion::AddAnotherWordOrTwo | Suggestion::UseAFewWordsAvoidCommonPhrases) => {
            "Add another word or two"
        }
        Some(Suggestion::AvoidRepeatedWordsAndCharacters) => "Avoid repeats",
        Some(Suggestion::AvoidSequences) => "Avoid sequences",
        Some(
            Suggestion::AvoidRecentYears
            | Suggestion::AvoidYearsThatAreAssociatedWithYou
            | Suggestion::AvoidDatesAndYearsThatAreAssociatedWithYou,
        ) => "Avoid dates and years",
        _ => "Make it longer",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weak_and_strong() {
        let weak = strength("password");
        assert_eq!(weak.score, 0);
        assert_eq!(weak.hint, Some("Too common"));
        assert_eq!(weak.crack_time, "instant");

        let empty = strength("");
        assert_eq!((empty.score, empty.crack_time.as_str()), (0, "instant"));
        assert!(empty.hint.is_some());

        let keys = strength("zxcvbnm,./");
        assert!(keys.score < 3);
        assert_eq!(keys.hint, Some("Avoid keyboard patterns"));
        assert_eq!(strength("aaaaaaaaaa").hint, Some("Avoid repeats"));
        assert_eq!(strength("abcdefghij").hint, Some("Avoid sequences"));
        assert_eq!(strength("1987").hint, Some("Avoid dates and years"));

        let strong = strength("correct horse battery staple glacier");
        assert_eq!(strong.score, 4);
        assert_eq!(strong.hint, None);
        assert_eq!(strong.crack_time, "centuries");
    }

    #[test]
    fn serializes_camel_case() {
        let json = serde_json::to_string(&strength("password")).unwrap();
        assert_eq!(
            json,
            r#"{"score":0,"crackTime":"instant","hint":"Too common"}"#
        );
    }
}
