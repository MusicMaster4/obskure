//! Address matching, as specified under "Address rules" in `docs/PROTOCOL.md`.
//!
//! Hosts come out of the `url` crate already lowercased, IDNA-mapped to
//! punycode and with IP literals normalised, so lookalike characters and
//! alternative IP spellings never compare equal by accident.

use std::net::IpAddr;
use url::{Host, Url};

/// How a page address relates to a saved one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum UrlMatch {
    None,
    /// The hosts match but the page is `http` and the item is not allowed over it.
    Insecure,
    /// Same registrable domain (Public Suffix List, private section included).
    Domain,
    /// Same host ignoring a leading `www.`, same port.
    Exact,
}

impl UrlMatch {
    /// Whether a login may be offered.
    pub fn usable(self) -> bool {
        matches!(self, UrlMatch::Domain | UrlMatch::Exact)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Address {
    https: bool,
    host: HostKind,
    port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum HostKind {
    Ip(IpAddr),
    Name(String),
}

impl Address {
    /// A page address: must be a full `http` or `https` URL.
    pub(crate) fn page(url: &str) -> Option<Address> {
        Self::from_url(&Url::parse(url.trim()).ok()?)
    }

    /// A saved address: a URL, or a bare host which is taken as `https`.
    pub(crate) fn saved(text: &str) -> Option<Address> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let url = if text.contains("://") {
            Url::parse(text)
        } else {
            Url::parse(&format!("https://{text}"))
        };
        Self::from_url(&url.ok()?)
    }

    fn from_url(url: &Url) -> Option<Address> {
        let https = match url.scheme() {
            "https" => true,
            "http" => false,
            _ => return None,
        };
        let host = match url.host()? {
            Host::Ipv4(ip) => HostKind::Ip(IpAddr::V4(ip)),
            Host::Ipv6(ip) => HostKind::Ip(IpAddr::V6(ip)),
            Host::Domain(name) => HostKind::Name(clean_name(name)?),
        };
        Some(Address {
            https,
            host,
            port: url.port_or_known_default()?,
        })
    }

    fn loopback(&self) -> bool {
        match &self.host {
            HostKind::Ip(ip) => ip.is_loopback(),
            HostKind::Name(n) => n == "localhost" || n.ends_with(".localhost"),
        }
    }

    /// The host without a leading `www.`, for display: `ItemSummary.host`.
    pub(crate) fn display_host(&self) -> String {
        match &self.host {
            HostKind::Ip(IpAddr::V6(ip)) => format!("[{ip}]"),
            HostKind::Ip(ip) => ip.to_string(),
            HostKind::Name(n) => strip_www(n).to_owned(),
        }
    }

    /// `scheme://host[:port]`, what the extension saves for a new login.
    pub(crate) fn origin(&self) -> String {
        let scheme = if self.https { "https" } else { "http" };
        let default = if self.https { 443 } else { 80 };
        let host = match &self.host {
            HostKind::Ip(IpAddr::V6(ip)) => format!("[{ip}]"),
            HostKind::Ip(ip) => ip.to_string(),
            HostKind::Name(n) => n.clone(),
        };
        if self.port == default {
            format!("{scheme}://{host}")
        } else {
            format!("{scheme}://{host}:{}", self.port)
        }
    }

    pub(crate) fn is_http(&self) -> bool {
        !self.https
    }

    /// `https`, or a loopback address where `http` is as private.
    pub(crate) fn secure(&self) -> bool {
        self.https || self.loopback()
    }

    /// Lowercased registrable domain, or the whole host when it has none,
    /// for grouping duplicates on import.
    pub(crate) fn site_key(&self) -> String {
        match &self.host {
            HostKind::Name(n) => registrable(n).unwrap_or(n).to_owned(),
            HostKind::Ip(ip) => ip.to_string(),
        }
    }
}

/// Matches a page address against one saved address.
pub fn match_url(page: &str, saved: &str) -> UrlMatch {
    match (Address::page(page), Address::saved(saved)) {
        (Some(p), Some(s)) => match_addresses(&p, &s),
        _ => UrlMatch::None,
    }
}

pub(crate) fn match_addresses(page: &Address, saved: &Address) -> UrlMatch {
    let hosts = match_hosts(page, saved);
    if hosts == UrlMatch::None {
        return UrlMatch::None;
    }
    // A page served over http must not receive a login saved for https.
    let http_ok = page.https || page.loopback() || !saved.https;
    if http_ok {
        hosts
    } else {
        UrlMatch::Insecure
    }
}

fn match_hosts(page: &Address, saved: &Address) -> UrlMatch {
    let same_host = match (&page.host, &saved.host) {
        (HostKind::Ip(a), HostKind::Ip(b)) => a == b,
        (HostKind::Name(a), HostKind::Name(b)) => strip_www(a) == strip_www(b),
        _ => false,
    };
    if same_host && page.port == saved.port {
        return UrlMatch::Exact;
    }
    let (HostKind::Name(a), HostKind::Name(b)) = (&page.host, &saved.host) else {
        return UrlMatch::None;
    };
    if !a.contains('.') || !b.contains('.') {
        return UrlMatch::None;
    }
    match (registrable(a), registrable(b)) {
        (Some(x), Some(y)) if x == y => UrlMatch::Domain,
        _ => UrlMatch::None,
    }
}

/// The registrable domain, or `None` when the host is itself a public suffix.
fn registrable(host: &str) -> Option<&str> {
    let domain = psl::domain(host.as_bytes())?;
    std::str::from_utf8(domain.as_bytes()).ok()
}

/// One trailing dot is the same host; anything stranger is not a host we match.
fn clean_name(name: &str) -> Option<String> {
    let name = name.strip_suffix('.').unwrap_or(name);
    let valid = !name.is_empty()
        && name
            .split('.')
            .all(|label| !label.is_empty() && label.len() <= 63)
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.' || b == b'_');
    valid.then(|| name.to_ascii_lowercase())
}

fn strip_www(host: &str) -> &str {
    match host.strip_prefix("www.") {
        Some(rest) if rest.contains('.') => rest,
        _ => host,
    }
}

#[cfg(test)]
mod tests {
    use super::UrlMatch::{Domain, Exact, Insecure, None as No};
    use super::*;

    #[test]
    fn address_rules_table() {
        let table: &[(&str, &str, UrlMatch)] = &[
            // Plain cases.
            ("https://github.com/login", "https://github.com", Exact),
            ("https://github.com/login", "github.com", Exact),
            ("https://www.github.com/", "github.com", Exact),
            ("https://github.com/", "https://www.github.com/x?y", Exact),
            ("https://gist.github.com/", "github.com", Domain),
            (
                "https://a.b.example.co.uk/",
                "https://example.co.uk",
                Domain,
            ),
            ("https://GitHub.COM/", "github.com", Exact),
            ("https://www2.github.com/", "github.com", Domain),
            // Lookalikes.
            ("https://github.com.evil.com/", "github.com", No),
            ("https://evilgithub.com/", "github.com", No),
            ("https://github.co/", "github.com", No),
            ("https://github-com.evil.io/", "github.com", No),
            ("https://xn--github-8za.com/", "github.com", No),
            ("https://gíthub.com/", "github.com", No),
            ("https://аpple.com/", "apple.com", No),
            ("https://xn--pple-43d.com/", "apple.com", No),
            ("https://example.com.au/", "example.com", No),
            // Userinfo tricks: the host is what follows the @.
            ("https://github.com@evil.com/", "github.com", No),
            ("https://github.com:443@evil.com/", "github.com", No),
            ("https://evil.com\\@github.com/", "github.com", No),
            ("https://user:pass@github.com/", "github.com", Exact),
            ("https://evil.com/github.com", "github.com", No),
            ("https://evil.com/?u=https://github.com", "github.com", No),
            // Trailing dots.
            ("https://github.com./", "github.com", Exact),
            ("https://github.com/", "github.com.", Exact),
            ("https://github.com../", "github.com", No),
            ("https://gist.github.com./", "github.com", Domain),
            // IDN: Unicode and punycode are the same host.
            ("https://bücher.de/", "https://xn--bcher-kva.de", Exact),
            ("https://xn--bcher-kva.de/", "bücher.de", Exact),
            ("https://shop.bücher.de/", "bücher.de", Domain),
            ("https://xn--80aswg.xn--p1ai/", "https://сайт.рф", Exact),
            ("https://xn--bcher-kva.de/", "bucher.de", No),
            // Ports.
            ("https://github.com:8443/", "github.com", Domain),
            ("https://github.com:443/", "github.com", Exact),
            ("https://github.com:8443/", "https://github.com:8443", Exact),
            (
                "https://intranet.example.com:8443/",
                "https://example.com:9000",
                Domain,
            ),
            // IP literals match exactly or not at all.
            ("https://192.168.1.1/", "192.168.1.1", Exact),
            ("https://192.168.1.1/", "192.168.1.2", No),
            ("https://192.168.1.1:8443/", "192.168.1.1", No),
            ("https://3232235777/", "192.168.1.1", Exact),
            ("https://0xC0.0xA8.1.1/", "192.168.1.1", Exact),
            ("https://[::1]/", "https://[0:0:0:0:0:0:0:1]", Exact),
            ("https://[2001:db8::1]/", "https://[2001:db8::2]", No),
            ("https://1.1.1.1/", "one.one.one.one", No),
            // Single-label hosts.
            ("https://intranet/", "https://intranet", Exact),
            ("https://intranet/", "https://other", No),
            ("http://localhost:3000/", "http://localhost:3000", Exact),
            ("http://localhost:3000/", "localhost:3001", No),
            // Public suffix list, private section included.
            ("https://a.github.io/", "https://b.github.io", No),
            ("https://a.github.io/", "https://a.github.io/x", Exact),
            ("https://x.a.github.io/", "https://a.github.io", Domain),
            ("https://github.io/", "https://a.github.io", No),
            (
                "https://alice.blogspot.com/",
                "https://bob.blogspot.com",
                No,
            ),
            (
                "https://bucket.s3.amazonaws.com/",
                "https://other.s3.amazonaws.com",
                No,
            ),
            ("https://co.uk/", "https://example.co.uk", No),
            ("https://example.co.uk/", "https://co.uk", No),
            (
                "https://foo.herokuapp.com/",
                "https://bar.herokuapp.com",
                No,
            ),
            // http downgrade.
            ("http://github.com/", "https://github.com", Insecure),
            ("http://github.com/", "github.com", Insecure),
            ("http://gist.github.com/", "github.com", Insecure),
            ("http://github.com/", "http://github.com", Exact),
            ("https://github.com/", "http://github.com", Domain),
            ("http://localhost:8080/", "https://localhost:8080", Exact),
            ("http://localhost:8080/", "https://localhost:8081", No),
            ("http://localhost/", "https://localhost:80", Exact),
            ("http://127.0.0.1:5000/", "https://127.0.0.1:5000", Exact),
            ("http://[::1]:5000/", "https://[::1]:5000", Exact),
            ("http://app.localhost/", "https://app.localhost:80", Exact),
            ("http://192.168.1.1/", "https://192.168.1.1:80", Insecure),
            // Not web pages.
            ("ftp://github.com/", "github.com", No),
            ("javascript:alert(1)", "github.com", No),
            ("data:text/html,github.com", "github.com", No),
            ("file:///C:/github.com", "github.com", No),
            ("chrome-extension://abc/github.com", "github.com", No),
            ("not a url", "github.com", No),
            ("", "github.com", No),
            ("https://github.com/", "", No),
            ("https://github.com/", "ftp://github.com", No),
            ("https://github.com/", "android://com.github", No),
        ];
        for (page, saved, expected) in table {
            assert_eq!(
                match_url(page, saved),
                *expected,
                "page {page:?} saved {saved:?}"
            );
        }
    }

    #[test]
    fn display_and_origin() {
        let a = Address::saved("www.GitHub.com/login").unwrap();
        assert_eq!(a.display_host(), "github.com");
        assert_eq!(a.origin(), "https://www.github.com");
        let b = Address::page("http://example.com:8080/a?b").unwrap();
        assert_eq!(b.origin(), "http://example.com:8080");
        assert!(b.is_http());
        assert_eq!(
            Address::saved("https://[::1]:99/").unwrap().display_host(),
            "[::1]"
        );
        assert_eq!(
            Address::saved("https://www.com").unwrap().display_host(),
            "www.com"
        );
        assert_eq!(
            Address::saved("gist.github.com").unwrap().site_key(),
            "github.com"
        );
        assert_eq!(
            Address::saved("a.github.io").unwrap().site_key(),
            "a.github.io"
        );
    }
}
