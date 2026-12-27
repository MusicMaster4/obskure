//! CSV import. The exporter is recognised by its header row.

use crate::error::{Error, Result};
use crate::items::{ItemInput, ItemKind, Patch};
use crate::totp::Totp;
use zeroize::Zeroizing;

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_ROWS: usize = 50_000;
/// Bytes kept of a title or username: under what an item accepts.
const MAX_FIELD: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Also Edge and Brave, which export the same file.
    Chrome,
    Firefox,
    Bitwarden,
    OnePassword,
    LastPass,
    KeePassXc,
    Generic,
}

impl Source {
    /// The `source` of `ImportPreview`.
    pub fn name(self) -> &'static str {
        match self {
            Source::Chrome => "Chrome",
            Source::Firefox => "Firefox",
            Source::Bitwarden => "Bitwarden",
            Source::OnePassword => "1Password",
            Source::LastPass => "LastPass",
            Source::KeePassXc => "KeePassXC",
            Source::Generic => "CSV",
        }
    }
}

/// One row, ready to become an item.
pub(crate) struct Row {
    pub input: ItemInput,
    /// When the exporter says the password last changed, epoch ms.
    pub changed_at: Option<u64>,
    /// Its row in a spreadsheet: the header is row 1.
    pub number: usize,
}

#[derive(Default)]
struct Columns {
    title: Option<usize>,
    url: Option<usize>,
    username: Option<usize>,
    password: Option<usize>,
    notes: Option<usize>,
    otp: Option<usize>,
    favorite: Option<usize>,
    kind: Option<usize>,
    changed: Option<usize>,
}

pub(crate) fn parse(bytes: &[u8]) -> Result<(Source, Vec<Row>)> {
    if bytes.len() > MAX_BYTES {
        return Err(Error::Invalid("csv size"));
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let mut reader = csv::ReaderBuilder::new()
        .flexible(true)
        .has_headers(false)
        .from_reader(bytes);
    let mut record = csv::ByteRecord::new();
    if !reader
        .read_byte_record(&mut record)
        .map_err(|_| Error::Invalid("csv"))?
    {
        return Err(Error::Invalid("csv empty"));
    }
    let header: Vec<String> = record
        .iter()
        .map(|f| {
            String::from_utf8_lossy(f)
                .trim()
                .trim_matches('"')
                .to_ascii_lowercase()
        })
        .collect();
    let (source, columns) = detect(&header)?;
    let mut rows = Vec::new();
    let mut number = 1;
    while reader
        .read_byte_record(&mut record)
        .map_err(|_| Error::Invalid("csv"))?
    {
        number += 1;
        if rows.len() >= MAX_ROWS {
            return Err(Error::Invalid("csv rows"));
        }
        let fields: Vec<Zeroizing<String>> = record
            .iter()
            .map(|f| {
                std::str::from_utf8(f)
                    .map(|s| Zeroizing::new(s.to_owned()))
                    .map_err(|_| Error::Invalid("csv encoding"))
            })
            .collect::<Result<_>>()?;
        if let Some(row) = to_row(source, &columns, &fields, number) {
            rows.push(row);
        }
    }
    Ok((source, rows))
}

fn detect(header: &[String]) -> Result<(Source, Columns)> {
    let has = |name: &str| header.iter().any(|h| h == name);
    let col = |names: &[&str]| {
        names
            .iter()
            .find_map(|n| header.iter().position(|h| h == n))
    };
    if has("login_uri") && has("login_password") {
        let c = Columns {
            title: col(&["name"]),
            url: col(&["login_uri"]),
            username: col(&["login_username"]),
            password: col(&["login_password"]),
            notes: col(&["notes"]),
            otp: col(&["login_totp"]),
            favorite: col(&["favorite"]),
            kind: col(&["type"]),
            changed: None,
        };
        return Ok((Source::Bitwarden, c));
    }
    if has("httprealm") && has("formactionorigin") && has("guid") {
        let c = Columns {
            url: col(&["url"]),
            username: col(&["username"]),
            password: col(&["password"]),
            changed: col(&["timepasswordchanged"]),
            ..Columns::default()
        };
        return Ok((Source::Firefox, c));
    }
    if has("grouping") && has("extra") && has("fav") {
        let c = Columns {
            title: col(&["name"]),
            url: col(&["url"]),
            username: col(&["username"]),
            password: col(&["password"]),
            notes: col(&["extra"]),
            otp: col(&["totp"]),
            favorite: col(&["fav"]),
            ..Columns::default()
        };
        return Ok((Source::LastPass, c));
    }
    if has("group") && has("title") && has("url") && has("password") {
        let c = Columns {
            title: col(&["title"]),
            url: col(&["url"]),
            username: col(&["username"]),
            password: col(&["password"]),
            notes: col(&["notes"]),
            otp: col(&["totp"]),
            ..Columns::default()
        };
        return Ok((Source::KeePassXc, c));
    }
    if has("title") && (has("otpauth") || has("website") || (has("url") && has("archived"))) {
        let c = Columns {
            title: col(&["title"]),
            url: col(&["url", "website"]),
            username: col(&["username"]),
            password: col(&["password"]),
            notes: col(&["notes", "notesplain"]),
            otp: col(&["otpauth"]),
            favorite: col(&["favorite"]),
            ..Columns::default()
        };
        return Ok((Source::OnePassword, c));
    }
    if header.len() >= 4 && header[..4] == ["name", "url", "username", "password"] {
        let c = Columns {
            title: Some(0),
            url: Some(1),
            username: Some(2),
            password: Some(3),
            notes: col(&["note", "notes"]),
            ..Columns::default()
        };
        return Ok((Source::Chrome, c));
    }
    let c = Columns {
        title: col(&["title", "name", "item", "entry"]),
        url: col(&[
            "url",
            "uri",
            "website",
            "web site",
            "login_uri",
            "address",
            "site",
            "hostname",
        ]),
        username: col(&[
            "username",
            "user name",
            "user",
            "login",
            "login_username",
            "email",
            "e-mail",
            "account",
        ]),
        password: col(&["password", "pass", "passwd", "login_password"]),
        notes: col(&["notes", "note", "extra", "comments", "comment"]),
        otp: col(&["totp", "otp", "otpauth", "login_totp", "2fa"]),
        favorite: col(&["favorite", "favourite", "fav"]),
        ..Columns::default()
    };
    if c.password.is_none() && c.username.is_none() {
        return Err(Error::Invalid("csv columns"));
    }
    Ok((Source::Generic, c))
}

fn field(fields: &[Zeroizing<String>], index: Option<usize>) -> &str {
    exact(fields, index).trim()
}

fn exact(fields: &[Zeroizing<String>], index: Option<usize>) -> &str {
    index
        .and_then(|i| fields.get(i))
        .map(|s| s.as_str())
        .unwrap_or("")
}

/// Without control characters, cut at a character boundary to `MAX_FIELD` bytes.
fn clip(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().filter(|c| !c.is_control()) {
        if out.len() + c.len_utf8() > MAX_FIELD {
            break;
        }
        out.push(c);
    }
    out
}

fn to_row(source: Source, c: &Columns, fields: &[Zeroizing<String>], number: usize) -> Option<Row> {
    let title = field(fields, c.title);
    let raw_url = field(fields, c.url);
    let username = field(fields, c.username);
    // Exporters write a password exactly, spaces included; only hand-made files get trimmed.
    let password = match source {
        Source::Generic => field(fields, c.password),
        _ => exact(fields, c.password),
    };
    let notes = field(fields, c.notes);
    let otp = field(fields, c.otp);
    if [title, raw_url, username, password, notes]
        .iter()
        .all(|s| s.is_empty())
    {
        return None;
    }
    let mut kind = ItemKind::Login;
    let mut urls: Vec<String> = match source {
        Source::Bitwarden => raw_url
            .split(',')
            .map(str::trim)
            .map(str::to_owned)
            .collect(),
        _ => vec![raw_url.to_owned()],
    };
    urls.retain(|u| {
        !u.is_empty()
            && u.len() <= 2048
            && !u.chars().any(|ch| ch.is_whitespace() || ch.is_control())
    });
    if source == Source::LastPass && raw_url == "http://sn" {
        kind = ItemKind::Note;
        urls.clear();
    }
    if source == Source::Bitwarden && !field(fields, c.kind).eq_ignore_ascii_case("login") {
        kind = ItemKind::Note;
    }
    let favorite = matches!(
        field(fields, c.favorite).to_ascii_lowercase().as_str(),
        "1" | "true" | "yes"
    );
    let otp = if !otp.is_empty() && Totp::parse(otp).is_ok() {
        Patch::set(otp)
    } else {
        Patch::Keep
    };
    let changed_at = field(fields, c.changed)
        .parse::<u64>()
        .ok()
        .filter(|&t| t > 0);
    let input = ItemInput {
        id: None,
        kind,
        title: clip(title),
        username: clip(username),
        urls,
        favorite,
        password: Patch::set(password),
        otp,
        notes: Patch::set(notes),
    };
    Some(Row {
        input,
        changed_at,
        number,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(p: &Patch) -> &str {
        match p {
            Patch::Set(v) => v.as_str(),
            _ => "",
        }
    }

    fn one(csv: &str) -> (Source, Vec<Row>) {
        parse(csv.as_bytes()).unwrap()
    }

    #[test]
    fn chrome() {
        let (s, rows) = one("name,url,username,password,note\ngithub.com,https://github.com/login,me,\"p,w\"\"x\",hi\n\n");
        assert_eq!(s, Source::Chrome);
        assert_eq!(rows.len(), 1);
        let r = &rows[0].input;
        assert_eq!(
            (r.title.as_str(), r.urls[0].as_str(), r.username.as_str()),
            ("github.com", "https://github.com/login", "me")
        );
        assert_eq!(secret(&r.password), "p,w\"x");
        assert_eq!(secret(&r.notes), "hi");
        let (s, _) = one("\u{feff}name,url,username,password\r\na,https://a.com,u,p\r\n");
        assert_eq!(s, Source::Chrome);
    }

    #[test]
    fn firefox() {
        let csv = "\"url\",\"username\",\"password\",\"httpRealm\",\"formActionOrigin\",\"guid\",\"timeCreated\",\"timeLastUsed\",\"timePasswordChanged\"\n\"https://example.com\",\"me\",\"pw\",,\"https://example.com\",\"{abc}\",\"1600000000000\",\"1600000000000\",\"1650000000000\"\n";
        let (s, rows) = one(csv);
        assert_eq!(s, Source::Firefox);
        assert_eq!(rows[0].changed_at, Some(1_650_000_000_000));
        assert_eq!(rows[0].input.title, "");
        assert_eq!(secret(&rows[0].input.password), "pw");
    }

    #[test]
    fn bitwarden() {
        let csv = "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n\
                   ,1,login,GitHub,note,,0,\"https://github.com,https://gist.github.com\",me,pw,JBSWY3DPEHPK3PXP\n\
                   ,,note,Secret note,body,,0,,,,\n";
        let (s, rows) = one(csv);
        assert_eq!(s, Source::Bitwarden);
        assert_eq!(rows.len(), 2);
        assert!(rows[0].input.favorite);
        assert_eq!(
            rows[0].input.urls,
            vec!["https://github.com", "https://gist.github.com"]
        );
        assert_eq!(secret(&rows[0].input.otp), "JBSWY3DPEHPK3PXP");
        assert_eq!(rows[1].input.kind, ItemKind::Note);
        assert_eq!(secret(&rows[1].input.notes), "body");
    }

    #[test]
    fn one_password() {
        let csv = "Title,Url,Username,Password,OTPAuth,Favorite,Archived,Tags,Notes\n\
                   Mail,https://mail.com,me,pw,otpauth://totp/x?secret=JBSWY3DPEHPK3PXP,true,false,,n\n";
        let (s, rows) = one(csv);
        assert_eq!(s, Source::OnePassword);
        assert!(rows[0].input.favorite);
        assert!(secret(&rows[0].input.otp).starts_with("otpauth://"));
        let (s, _) = one("title,website,username,password,notes\nA,https://a.com,u,p,\n");
        assert_eq!(s, Source::OnePassword);
    }

    #[test]
    fn lastpass() {
        let csv = "url,username,password,totp,extra,name,grouping,fav\n\
                   https://a.com,me,pw,,notes here,A,Work,1\n\
                   http://sn,,,,secret note body,Note,,0\n";
        let (s, rows) = one(csv);
        assert_eq!(s, Source::LastPass);
        assert!(rows[0].input.favorite);
        assert_eq!(rows[1].input.kind, ItemKind::Note);
        assert!(rows[1].input.urls.is_empty());
    }

    #[test]
    fn keepassxc() {
        let csv = "\"Group\",\"Title\",\"Username\",\"Password\",\"URL\",\"Notes\",\"TOTP\",\"Icon\",\"Last Modified\",\"Created\"\n\
                   \"Root\",\"Bank\",\"me\",\"pw\",\"https://bank.com\",\"\",\"bad otp!\",\"0\",\"2024-01-01T00:00:00Z\",\"2024-01-01T00:00:00Z\"\n";
        let (s, rows) = one(csv);
        assert_eq!(s, Source::KeePassXc);
        assert_eq!(rows[0].input.title, "Bank");
        assert!(
            matches!(rows[0].input.otp, Patch::Keep),
            "invalid otp dropped"
        );
    }

    #[test]
    fn passwords_keep_their_spaces() {
        let (_, rows) = one("name,url,username,password\na,https://a.com,u,\" pass word \"\n");
        assert_eq!(secret(&rows[0].input.password), " pass word ");
        let (s, rows) = one("Website, E-mail, Pass\nhttps://x.com, me@x.com, pw\n");
        assert_eq!(s, Source::Generic);
        assert_eq!(
            secret(&rows[0].input.password),
            "pw",
            "hand-spaced files still trim"
        );
    }

    #[test]
    fn long_titles_fit_an_item() {
        let title = "\u{5bc6}".repeat(MAX_FIELD);
        let (_, rows) = one(&format!(
            "name,url,username,password\n{title},https://a.com,u,p\n"
        ));
        let clipped = &rows[0].input.title;
        assert!(clipped.len() <= MAX_FIELD, "{} bytes", clipped.len());
        assert!(!clipped.is_empty() && title.starts_with(clipped.as_str()));
    }

    #[test]
    fn generic_and_failures() {
        let (s, rows) = one("Website,E-mail,Pass,Comments\nhttps://x.com,me@x.com,pw,c\n");
        assert_eq!(s, Source::Generic);
        assert_eq!(rows[0].input.username, "me@x.com");
        assert_eq!(secret(&rows[0].input.password), "pw");
        assert!(parse(b"").is_err());
        assert!(parse(b"a,b,c\n1,2,3\n").is_err());
        assert!(parse(b"name,url,username,password\na,b,c,\xff\xfe\n").is_err());
        assert!(parse(&vec![b'a'; MAX_BYTES + 1]).is_err());
        // Short rows are padded with empty fields.
        let (_, rows) = one("name,url,username,password\nonly-a-name\n");
        assert_eq!(rows[0].input.title, "only-a-name");
    }

    #[test]
    fn rows_know_their_spreadsheet_number() {
        let (_, rows) =
            one("name,url,username,password\na,https://a.com,u,p\n,,,\n\"b\nc\",https://b.com,u,p\nd,,,\n");
        let numbers: Vec<usize> = rows.iter().map(|r| r.number).collect();
        assert_eq!(
            numbers,
            vec![2, 4, 5],
            "an empty row is skipped but still counted"
        );
    }
}
