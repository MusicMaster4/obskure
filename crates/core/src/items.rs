//! Items as held in memory, their input and their summaries.

use crate::clock::DAY;
use crate::error::{Error, Result};
use crate::sealed::{Field, Sealed, Session};
use crate::strength;
use crate::totp::Totp;
use crate::urlmatch::Address;
use serde::de::Deserializer;
use serde::ser::{Serialize, SerializeStruct, Serializer};
use serde::Deserialize;
use zeroize::Zeroizing;

pub(crate) const HISTORY_KEEP: usize = 10;
pub(crate) const PURGE_AFTER: u64 = 30 * DAY;
const MAX_TEXT: usize = 1024;
const MAX_URLS: usize = 32;
const MAX_URL: usize = 2048;
pub(crate) const MAX_PASSWORD: usize = 4096;
const MAX_NOTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemKind {
    Login,
    Note,
}

/// An item in memory. Its secrets stay sealed under the session key.
#[derive(Clone)]
pub(crate) struct Entry {
    pub id: String,
    pub kind: ItemKind,
    pub title: String,
    pub username: String,
    pub urls: Vec<String>,
    pub favorite: bool,
    pub created_at: u64,
    pub updated_at: u64,
    pub password_updated_at: Option<u64>,
    pub deleted_at: Option<u64>,
    /// When the browser last saved this item without asking. Any other change clears it.
    pub auto_saved_at: Option<u64>,
    pub password: Option<Sealed>,
    pub notes: Option<Sealed>,
    pub otp: Option<Sealed>,
    pub history: Vec<HistorySealed>,
    // Derived when the password is set; never written to disk.
    pub strength: Option<u8>,
    pub fingerprint: Option<[u8; 32]>,
    pub used_at: Option<u64>,
}

#[derive(Clone)]
pub(crate) struct HistorySealed {
    pub password: Sealed,
    pub replaced_at: u64,
}

/// The `ItemSummary` of `app/src/lib/api.ts`. Holds no secret.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemSummary {
    pub id: String,
    pub kind: ItemKind,
    pub title: String,
    pub username: String,
    pub urls: Vec<String>,
    pub host: String,
    pub favorite: bool,
    pub has_password: bool,
    pub has_otp: bool,
    pub has_notes: bool,
    pub history_count: usize,
    pub strength: Option<u8>,
    pub reused: bool,
    pub created_at: u64,
    pub updated_at: u64,
    pub password_updated_at: Option<u64>,
    pub deleted_at: Option<u64>,
}

/// One replaced password, revealed. No `Debug`; wipes itself.
pub struct HistoryEntry {
    password: Zeroizing<String>,
    pub replaced_at: u64,
}

impl HistoryEntry {
    pub fn password(&self) -> &str {
        &self.password
    }
}

impl Serialize for HistoryEntry {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut s = serializer.serialize_struct("HistoryEntry", 2)?;
        s.serialize_field("password", self.password.as_str())?;
        s.serialize_field("replacedAt", &self.replaced_at)?;
        s.end()
    }
}

/// A change to one secret field.
#[derive(Default)]
pub enum Patch {
    /// Leave the stored value as it is.
    #[default]
    Keep,
    /// Remove it.
    Clear,
    Set(Zeroizing<String>),
}

impl Patch {
    pub fn set(value: &str) -> Patch {
        if value.is_empty() {
            Patch::Clear
        } else {
            Patch::Set(Zeroizing::new(value.to_owned()))
        }
    }
}

/// `undefined` keeps, `null` and `""` remove, any other string sets.
fn patch<'de, D: Deserializer<'de>>(d: D) -> Result<Patch, D::Error> {
    let value: Option<String> = Option::deserialize(d)?;
    Ok(match value {
        None => Patch::Clear,
        Some(s) if s.is_empty() => Patch::Clear,
        Some(s) => Patch::Set(Zeroizing::new(s)),
    })
}

/// The `ItemInput` of `app/src/lib/api.ts`. No `Debug`; secrets wipe themselves.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemInput {
    #[serde(default)]
    pub id: Option<String>,
    pub kind: ItemKind,
    pub title: String,
    pub username: String,
    pub urls: Vec<String>,
    pub favorite: bool,
    #[serde(default, deserialize_with = "patch")]
    pub password: Patch,
    /// Base32 secret or a full `otpauth://` link.
    #[serde(default, deserialize_with = "patch")]
    pub otp: Patch,
    #[serde(default, deserialize_with = "patch")]
    pub notes: Patch,
}

/// Input that passed every check, with the otp normalised.
pub(crate) struct CleanInput {
    pub kind: ItemKind,
    pub title: String,
    pub username: String,
    pub urls: Vec<String>,
    pub favorite: bool,
    pub password: Patch,
    pub otp: Patch,
    pub notes: Patch,
}

pub(crate) fn text(value: &str, what: &'static str) -> Result<String> {
    let value = value.trim();
    if value.len() > MAX_TEXT || value.chars().any(char::is_control) {
        return Err(Error::Invalid(what));
    }
    Ok(value.to_owned())
}

fn check_secret(p: &Patch, max: usize, what: &'static str) -> Result<()> {
    match p {
        Patch::Set(v) if v.len() > max => Err(Error::Invalid(what)),
        _ => Ok(()),
    }
}

pub(crate) fn clean(input: ItemInput) -> Result<CleanInput> {
    let ItemInput {
        kind,
        title,
        username,
        urls,
        favorite,
        password,
        otp,
        notes,
        ..
    } = input;
    let mut clean_urls = Vec::new();
    for url in urls {
        let url = url.trim();
        if url.is_empty() {
            continue;
        }
        if url.len() > MAX_URL || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(Error::Invalid("url"));
        }
        clean_urls.push(url.to_owned());
    }
    if clean_urls.len() > MAX_URLS {
        return Err(Error::Invalid("urls"));
    }
    let username = text(&username, "username")?;
    let mut title = text(&title, "title")?;
    if title.is_empty() {
        title = clean_urls
            .iter()
            .find_map(|u| Address::saved(u))
            .map(|a| a.display_host())
            .unwrap_or_default();
    }
    if title.is_empty() {
        title = username.clone();
    }
    if title.is_empty() {
        return Err(Error::Invalid("title"));
    }
    check_secret(&password, MAX_PASSWORD, "password")?;
    check_secret(&notes, MAX_NOTES, "notes")?;
    let otp = match otp {
        Patch::Set(v) => Patch::Set(normalize_otp(&v)?),
        other => other,
    };
    Ok(CleanInput {
        kind,
        title,
        username,
        urls: clean_urls,
        favorite,
        password,
        otp,
        notes,
    })
}

/// Links are kept as given so their parameters survive; bare secrets are
/// stored as canonical base32.
pub(crate) fn normalize_otp(value: &str) -> Result<Zeroizing<String>> {
    let value = value.trim();
    Totp::parse(value)?;
    if value
        .get(..10)
        .is_some_and(|s| s.eq_ignore_ascii_case("otpauth://"))
    {
        Ok(Zeroizing::new(value.to_owned()))
    } else {
        let mut out = Zeroizing::new(String::with_capacity(value.len()));
        out.extend(
            value
                .chars()
                .filter(|c| !matches!(c, ' ' | '-' | '\t' | '='))
                .map(|c| c.to_ascii_uppercase()),
        );
        Ok(out)
    }
}

impl Entry {
    pub(crate) fn new(id: String, kind: ItemKind, now: u64) -> Entry {
        Entry {
            id,
            kind,
            title: String::new(),
            username: String::new(),
            urls: Vec::new(),
            favorite: false,
            created_at: now,
            updated_at: now,
            password_updated_at: None,
            deleted_at: None,
            auto_saved_at: None,
            password: None,
            notes: None,
            otp: None,
            history: Vec::new(),
            strength: None,
            fingerprint: None,
            used_at: None,
        }
    }

    pub(crate) fn live(&self) -> bool {
        self.deleted_at.is_none()
    }

    pub(crate) fn addresses(&self) -> impl Iterator<Item = Address> + '_ {
        self.urls.iter().filter_map(|u| Address::saved(u))
    }

    pub(crate) fn host(&self) -> String {
        self.urls
            .first()
            .and_then(|u| Address::saved(u))
            .map(|a| a.display_host())
            .unwrap_or_default()
    }

    pub(crate) fn summary(&self, reused: bool) -> ItemSummary {
        ItemSummary {
            id: self.id.clone(),
            kind: self.kind,
            title: self.title.clone(),
            username: self.username.clone(),
            urls: self.urls.clone(),
            host: self.host(),
            favorite: self.favorite,
            has_password: self.password.is_some(),
            has_otp: self.otp.is_some(),
            has_notes: self.notes.is_some(),
            history_count: self.history.len(),
            strength: self.strength,
            reused,
            created_at: self.created_at,
            updated_at: self.updated_at,
            password_updated_at: self.password_updated_at,
            deleted_at: self.deleted_at,
        }
    }

    /// Sets the password, keeping the old one in history when it changes.
    pub(crate) fn set_password(
        &mut self,
        session: &Session,
        value: Option<&str>,
        now: u64,
    ) -> Result<()> {
        let value = value.filter(|v| !v.is_empty());
        let next_print = value.map(|v| session.fingerprint(v.as_bytes()));
        if next_print == self.fingerprint {
            return Ok(());
        }
        if let Some(old) = self.password.take() {
            let old = session.open(Field::Password, &self.id, &old)?;
            let resealed = session.seal(Field::History, &self.id, &old)?;
            self.history.insert(
                0,
                HistorySealed {
                    password: resealed,
                    replaced_at: now,
                },
            );
            self.history.truncate(HISTORY_KEEP);
        }
        match value {
            Some(v) => {
                self.password = Some(session.seal(Field::Password, &self.id, v.as_bytes())?);
                self.strength = Some(strength::score(v));
                self.password_updated_at = Some(now);
            }
            None => {
                self.strength = None;
                self.password_updated_at = None;
            }
        }
        self.fingerprint = next_print;
        Ok(())
    }

    pub(crate) fn apply(&mut self, session: &Session, input: CleanInput, now: u64) -> Result<()> {
        self.auto_saved_at = None;
        self.kind = input.kind;
        self.title = input.title;
        self.username = input.username;
        self.urls = input.urls;
        self.favorite = input.favorite;
        match input.password {
            Patch::Keep => {}
            Patch::Clear => self.set_password(session, None, now)?,
            Patch::Set(v) => self.set_password(session, Some(&v), now)?,
        }
        self.notes = seal_patch(
            session,
            Field::Notes,
            &self.id,
            input.notes,
            self.notes.take(),
        )?;
        self.otp = seal_patch(session, Field::Otp, &self.id, input.otp, self.otp.take())?;
        self.updated_at = now;
        Ok(())
    }

    /// Undoes the last `set_password`, made at `at`: the newest history entry becomes the
    /// password again when there was one before, otherwise the password goes.
    pub(crate) fn take_back_password(
        &mut self,
        session: &Session,
        had_password: bool,
        at: u64,
    ) -> Result<()> {
        let previous = match self.history.first() {
            Some(h) if had_password && h.replaced_at == at => {
                Some(session.open_str(Field::History, &self.id, &h.password)?)
            }
            _ if had_password => return Err(Error::Invalid("undo")),
            _ => None,
        };
        if previous.is_some() {
            self.history.remove(0);
        }
        self.password = None;
        self.strength = None;
        self.fingerprint = None;
        if let Some(p) = previous {
            self.password = Some(session.seal(Field::Password, &self.id, p.as_bytes())?);
            self.strength = Some(strength::score(&p));
            self.fingerprint = Some(session.fingerprint(p.as_bytes()));
        }
        Ok(())
    }

    pub(crate) fn reveal_history(&self, session: &Session) -> Result<Vec<HistoryEntry>> {
        self.history
            .iter()
            .map(|h| {
                Ok(HistoryEntry {
                    password: session.open_str(Field::History, &self.id, &h.password)?,
                    replaced_at: h.replaced_at,
                })
            })
            .collect()
    }
}

fn seal_patch(
    session: &Session,
    field: Field,
    id: &str,
    patch: Patch,
    current: Option<Sealed>,
) -> Result<Option<Sealed>> {
    match patch {
        Patch::Keep => Ok(current),
        Patch::Clear => Ok(None),
        Patch::Set(v) if v.is_empty() => Ok(None),
        Patch::Set(v) => Ok(Some(session.seal(field, id, v.as_bytes())?)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(json: &str) -> ItemInput {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn patch_semantics_follow_api() {
        let i = input(r#"{"kind":"login","title":"t","username":"u","urls":[],"favorite":false}"#);
        assert!(matches!(
            (&i.password, &i.otp, &i.notes),
            (Patch::Keep, Patch::Keep, Patch::Keep)
        ));
        let i = input(
            r#"{"kind":"login","title":"t","username":"u","urls":[],"favorite":false,"password":null,"notes":"","otp":"JBSWY3DPEHPK3PXP"}"#,
        );
        assert!(matches!(i.password, Patch::Clear));
        assert!(matches!(i.notes, Patch::Clear));
        assert!(matches!(&i.otp, Patch::Set(v) if v.as_str() == "JBSWY3DPEHPK3PXP"));
    }

    #[test]
    fn clean_validates_and_fills_title() {
        let i = input(
            r#"{"kind":"login","title":"  ","username":"me","urls":[" https://www.github.com/login ",""],"favorite":true}"#,
        );
        let c = clean(i).unwrap();
        assert_eq!(c.title, "github.com");
        assert_eq!(c.urls, vec!["https://www.github.com/login"]);
        let i = input(r#"{"kind":"note","title":"","username":"","urls":[],"favorite":false}"#);
        assert_eq!(clean(i).err(), Some(Error::Invalid("title")));
        let i = input(
            r#"{"kind":"login","title":"x","username":"","urls":["https://a b"],"favorite":false}"#,
        );
        assert_eq!(clean(i).err(), Some(Error::Invalid("url")));
        let i = input(
            r#"{"kind":"login","title":"x","username":"","urls":[],"favorite":false,"otp":"not a secret!"}"#,
        );
        assert!(clean(i).is_err());
        let i = input(
            r#"{"kind":"login","title":"x","username":"","urls":[],"favorite":false,"otp":"jbsw y3dp ehpk 3pxp"}"#,
        );
        assert!(matches!(clean(i).unwrap().otp, Patch::Set(v) if v.as_str() == "JBSWY3DPEHPK3PXP"));
        let long = "a".repeat(MAX_PASSWORD + 1);
        let i = input(&format!(
            r#"{{"kind":"login","title":"x","username":"","urls":[],"favorite":false,"password":"{long}"}}"#
        ));
        assert_eq!(clean(i).err(), Some(Error::Invalid("password")));
        let i = input("{\"kind\":\"login\",\"title\":\"a\\u0007\",\"username\":\"\",\"urls\":[],\"favorite\":false}");
        assert_eq!(clean(i).err(), Some(Error::Invalid("title")));
    }

    #[test]
    fn history_keeps_ten_newest() {
        let s = Session::new().unwrap();
        let mut e = Entry::new("id".into(), ItemKind::Login, 0);
        for n in 0..13u64 {
            e.set_password(&s, Some(&format!("pw{n}")), n).unwrap();
        }
        e.set_password(&s, Some("pw12"), 99).unwrap();
        assert_eq!(
            e.password_updated_at,
            Some(12),
            "same password is not a change"
        );
        let h = e.reveal_history(&s).unwrap();
        assert_eq!(h.len(), HISTORY_KEEP);
        assert_eq!((h[0].password(), h[0].replaced_at), ("pw11", 12));
        assert_eq!(h[9].password(), "pw2");
        e.set_password(&s, None, 20).unwrap();
        assert!(e.password.is_none() && e.strength.is_none() && e.password_updated_at.is_none());
        assert_eq!(e.reveal_history(&s).unwrap()[0].password(), "pw12");
        let json = serde_json::to_string(&e.reveal_history(&s).unwrap()[0]).unwrap();
        assert_eq!(json, r#"{"password":"pw12","replacedAt":20}"#);
    }

    #[test]
    fn a_password_can_be_taken_back() {
        let s = Session::new().unwrap();
        let mut e = Entry::new("id".into(), ItemKind::Login, 0);
        e.set_password(&s, Some("old"), 1).unwrap();
        e.set_password(&s, Some("new"), 2).unwrap();
        assert_eq!(
            e.take_back_password(&s, true, 3),
            Err(Error::Invalid("undo"))
        );
        e.take_back_password(&s, true, 2).unwrap();
        assert_eq!(e.fingerprint, Some(s.fingerprint(b"old")));
        assert!(e.history.is_empty());
        let mut bare = Entry::new("b".into(), ItemKind::Login, 0);
        bare.set_password(&s, Some("first"), 5).unwrap();
        bare.take_back_password(&s, false, 5).unwrap();
        assert!(bare.password.is_none() && bare.strength.is_none() && bare.fingerprint.is_none());
    }

    #[test]
    fn owner_edits_clear_the_automatic_mark() {
        let s = Session::new().unwrap();
        let mut e = Entry::new("id".into(), ItemKind::Login, 0);
        e.auto_saved_at = Some(1);
        let i = input(r#"{"kind":"login","title":"t","username":"u","urls":[],"favorite":false}"#);
        e.apply(&s, clean(i).unwrap(), 2).unwrap();
        assert_eq!(e.auto_saved_at, None);
    }

    #[test]
    fn summary_shape() {
        let s = Session::new().unwrap();
        let mut e = Entry::new("id".into(), ItemKind::Login, 5);
        e.urls = vec!["https://www.example.com".into()];
        e.set_password(&s, Some("correct horse battery staple"), 6)
            .unwrap();
        let json = serde_json::to_value(e.summary(true)).unwrap();
        let keys: Vec<&str> = json
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        for k in [
            "id",
            "kind",
            "title",
            "username",
            "urls",
            "host",
            "favorite",
            "hasPassword",
            "hasOtp",
            "hasNotes",
            "historyCount",
            "strength",
            "reused",
            "createdAt",
            "updatedAt",
            "passwordUpdatedAt",
            "deletedAt",
        ] {
            assert!(keys.contains(&k), "{k}");
        }
        assert_eq!(keys.len(), 17);
        assert_eq!(json["host"], "example.com");
        assert_eq!(json["kind"], "login");
        assert_eq!(json["passwordUpdatedAt"], 6);
        assert!(json["deletedAt"].is_null());
    }
}
