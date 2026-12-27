//! What counts as an email address: something@something, short enough for SMTP.

pub(crate) const MAX_EMAIL: usize = 254;

/// One `@` splitting two non-empty parts, no spaces or control characters.
pub(crate) fn is_email(text: &str) -> bool {
    let Some((local, domain)) = text.rsplit_once('@') else {
        return false;
    };
    text.len() <= MAX_EMAIL
        && !local.is_empty()
        && !domain.is_empty()
        && !local.contains('@')
        && !text.chars().any(|c| c.is_whitespace() || c.is_control())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn something_at_something() {
        for good in ["a@b", "ana@example.com", "first.last+tag@sub.example.co.uk"] {
            assert!(is_email(good), "{good}");
        }
        let long = format!("{}@b.com", "a".repeat(MAX_EMAIL));
        for bad in [
            "",
            "ana",
            "@example.com",
            "ana@",
            "a@b@c",
            "an a@b.com",
            "ana@b\u{7}",
            &long,
        ] {
            assert!(!is_email(bad), "{bad}");
        }
    }
}
