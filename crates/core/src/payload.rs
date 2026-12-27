//! The decrypted payload: JSON on disk, sealed field by field in memory.

use crate::error::{Error, Result};
use crate::format::{pad, padded_len};
use crate::items::{Entry, HistorySealed, ItemKind};
use crate::pairing::Pairing;
use crate::recent::{Recent, MAX_HOST};
use crate::recovery::RecoveryKey;
use crate::sealed::{Field, Sealed, Session};
use crate::settings::{CodePolicy, VaultSettings};
use crate::strength;
use crate::totp::Enrollment;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::de::Deserializer;
use serde::ser::{Error as _, Serializer};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::Write;
use zeroize::Zeroizing;

const MAX_ID: usize = 64;

/// Everything the payload holds, with every secret sealed under the session key.
#[derive(Clone)]
pub(crate) struct Contents {
    pub items: Vec<Entry>,
    pub authenticator: Sealed,
    pub last_step: u64,
    pub recovery: Sealed,
    pub pairings: Vec<Pairing>,
    pub settings: VaultSettings,
    /// Newest first.
    pub generated: Vec<Recent>,
    pub created_at: u64,
    pub updated_at: u64,
}

impl Contents {
    pub(crate) fn new(
        session: &Session,
        authenticator: &Enrollment,
        last_step: u64,
        recovery: &RecoveryKey,
        now: u64,
    ) -> Result<Self> {
        Ok(Contents {
            items: Vec::new(),
            authenticator: session.seal(
                Field::Authenticator,
                "",
                authenticator.base32().as_bytes(),
            )?,
            last_step,
            recovery: session.seal(Field::Recovery, "", recovery.text().as_bytes())?,
            pairings: Vec::new(),
            settings: VaultSettings::default(),
            generated: Vec::new(),
            created_at: now,
            updated_at: now,
        })
    }

    pub(crate) fn authenticator(&self, session: &Session) -> Result<Enrollment> {
        Enrollment::from_base32(&session.open_str(Field::Authenticator, "", &self.authenticator)?)
    }

    pub(crate) fn set_authenticator(
        &mut self,
        session: &Session,
        e: &Enrollment,
        last_step: u64,
    ) -> Result<()> {
        self.authenticator = session.seal(Field::Authenticator, "", e.base32().as_bytes())?;
        self.last_step = last_step;
        Ok(())
    }

    pub(crate) fn recovery_key(&self, session: &Session) -> Result<RecoveryKey> {
        RecoveryKey::parse(&session.open_str(Field::Recovery, "", &self.recovery)?)
            .map_err(|_| Error::Corrupt)
    }

    pub(crate) fn set_recovery_key(&mut self, session: &Session, key: &RecoveryKey) -> Result<()> {
        self.recovery = session.seal(Field::Recovery, "", key.text().as_bytes())?;
        Ok(())
    }
}

/// A JSON string that wipes itself.
struct Secret(Zeroizing<String>);

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d).map(|s| Secret(Zeroizing::new(s)))
    }
}

// Fields added after the first release carry `serde(default)`, so older vaults open.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PayloadIn {
    items: Vec<ItemIn>,
    totp: TotpIn,
    recovery_key: Secret,
    pairings: Vec<PairingIn>,
    settings: SettingsRecord,
    #[serde(default)]
    generated: Vec<GeneratedIn>,
    created_at: u64,
    updated_at: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemIn {
    id: String,
    kind: ItemKind,
    title: String,
    username: String,
    password: Option<Secret>,
    urls: Vec<String>,
    totp: Option<Secret>,
    notes: Option<Secret>,
    favorite: bool,
    created_at: u64,
    updated_at: u64,
    password_updated_at: Option<u64>,
    deleted_at: Option<u64>,
    #[serde(default)]
    auto_saved_at: Option<u64>,
    history: Vec<HistoryIn>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HistoryIn {
    password: Secret,
    replaced_at: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TotpIn {
    secret: Secret,
    last_step: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PairingIn {
    id: String,
    name: String,
    key: Secret,
    created_at: u64,
    last_seen: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GeneratedIn {
    id: String,
    host: String,
    password: Secret,
    created_at: u64,
}

fn on() -> bool {
    true
}

/// `autofill` has no default: older vaults keep what they stored.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsRecord {
    auto_lock_minutes: u32,
    code_for_secrets: CodePolicy,
    clipboard_seconds: u32,
    autofill: bool,
    #[serde(default = "on")]
    auto_save: bool,
    #[serde(default)]
    default_email: String,
}

impl From<&VaultSettings> for SettingsRecord {
    fn from(s: &VaultSettings) -> Self {
        SettingsRecord {
            auto_lock_minutes: s.auto_lock_minutes,
            code_for_secrets: s.code_for_secrets,
            clipboard_seconds: s.clipboard_seconds,
            autofill: s.autofill,
            auto_save: s.auto_save,
            default_email: s.default_email.clone(),
        }
    }
}

impl From<SettingsRecord> for VaultSettings {
    fn from(s: SettingsRecord) -> Self {
        VaultSettings {
            auto_lock_minutes: s.auto_lock_minutes,
            code_for_secrets: s.code_for_secrets,
            clipboard_seconds: s.clipboard_seconds,
            autofill: s.autofill,
            auto_save: s.auto_save,
            default_email: s.default_email,
        }
        .clamped()
    }
}

fn valid_id(id: &str, seen: &mut HashSet<String>) -> Result<()> {
    if id.is_empty() || id.len() > MAX_ID || !seen.insert(id.to_owned()) {
        return Err(Error::Corrupt);
    }
    Ok(())
}

fn non_empty(s: Option<Secret>) -> Option<Secret> {
    s.filter(|s| !s.0.is_empty())
}

/// Parses decrypted payload bytes and seals every secret under `session`.
pub(crate) fn load(plaintext: &[u8], session: &Session) -> Result<Contents> {
    let p: PayloadIn = serde_json::from_slice(plaintext).map_err(|_| Error::Corrupt)?;
    let mut seen = HashSet::new();
    let mut items = Vec::with_capacity(p.items.len());
    for it in p.items {
        valid_id(&it.id, &mut seen)?;
        let mut e = Entry::new(it.id, it.kind, it.created_at);
        e.title = it.title;
        e.username = it.username;
        e.urls = it.urls;
        e.favorite = it.favorite;
        e.updated_at = it.updated_at;
        e.deleted_at = it.deleted_at;
        e.auto_saved_at = it.auto_saved_at;
        if let Some(pw) = non_empty(it.password) {
            e.password = Some(session.seal(Field::Password, &e.id, pw.0.as_bytes())?);
            e.strength = Some(strength::score(&pw.0));
            e.fingerprint = Some(session.fingerprint(pw.0.as_bytes()));
            e.password_updated_at = it.password_updated_at;
        }
        if let Some(notes) = non_empty(it.notes) {
            e.notes = Some(session.seal(Field::Notes, &e.id, notes.0.as_bytes())?);
        }
        if let Some(otp) = non_empty(it.totp) {
            e.otp = Some(session.seal(Field::Otp, &e.id, otp.0.as_bytes())?);
        }
        for h in it.history {
            let password = session.seal(Field::History, &e.id, h.password.0.as_bytes())?;
            e.history.push(HistorySealed {
                password,
                replaced_at: h.replaced_at,
            });
        }
        items.push(e);
    }
    let authenticator = Enrollment::from_base32(&p.totp.secret.0)?;
    let recovery = RecoveryKey::parse(&p.recovery_key.0).map_err(|_| Error::Corrupt)?;
    let mut pairing_ids = HashSet::new();
    let mut pairings = Vec::with_capacity(p.pairings.len());
    for pr in p.pairings {
        valid_id(&pr.id, &mut pairing_ids)?;
        let key = Zeroizing::new(
            STANDARD
                .decode(pr.key.0.as_bytes())
                .map_err(|_| Error::Corrupt)?,
        );
        if key.len() != 32 {
            return Err(Error::Corrupt);
        }
        let sealed = session.seal(Field::Pairing, &pr.id, &key)?;
        pairings.push(Pairing {
            id: pr.id,
            name: pr.name,
            key: sealed,
            created_at: pr.created_at,
            last_seen: pr.last_seen,
        });
    }
    let mut generated_ids = HashSet::new();
    let mut generated = Vec::with_capacity(p.generated.len());
    for g in p.generated {
        valid_id(&g.id, &mut generated_ids)?;
        if g.password.0.is_empty() || g.host.len() > MAX_HOST {
            return Err(Error::Corrupt);
        }
        generated.push(Recent {
            password: session.seal(Field::Generated, &g.id, g.password.0.as_bytes())?,
            fingerprint: session.fingerprint(g.password.0.as_bytes()),
            id: g.id,
            host: g.host,
            created_at: g.created_at,
        });
    }
    let mut contents = Contents::new(
        session,
        &authenticator,
        p.totp.last_step,
        &recovery,
        p.created_at,
    )?;
    contents.items = items;
    contents.pairings = pairings;
    contents.settings = p.settings.into();
    contents.generated = generated;
    contents.updated_at = p.updated_at;
    Ok(contents)
}

#[derive(Clone, Copy)]
enum Encoding {
    Text,
    Base64,
}

/// A sealed value that opens itself only while being written out.
struct Open<'a> {
    session: &'a Session,
    field: Field,
    owner: &'a str,
    sealed: &'a Sealed,
    encoding: Encoding,
}

impl Serialize for Open<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let plain = self
            .session
            .open(self.field, self.owner, self.sealed)
            .map_err(S::Error::custom)?;
        match self.encoding {
            Encoding::Text => {
                s.serialize_str(std::str::from_utf8(&plain).map_err(S::Error::custom)?)
            }
            Encoding::Base64 => s.serialize_str(&Zeroizing::new(STANDARD.encode(&plain))),
        }
    }
}

#[derive(Serialize)]
struct PayloadOut<'a> {
    items: Vec<ItemOut<'a>>,
    totp: TotpOut<'a>,
    recovery_key: Open<'a>,
    pairings: Vec<PairingOut<'a>>,
    settings: SettingsRecord,
    generated: Vec<GeneratedOut<'a>>,
    created_at: u64,
    updated_at: u64,
}

#[derive(Serialize)]
struct ItemOut<'a> {
    id: &'a str,
    kind: ItemKind,
    title: &'a str,
    username: &'a str,
    password: Option<Open<'a>>,
    urls: &'a [String],
    totp: Option<Open<'a>>,
    notes: Option<Open<'a>>,
    favorite: bool,
    created_at: u64,
    updated_at: u64,
    password_updated_at: Option<u64>,
    deleted_at: Option<u64>,
    auto_saved_at: Option<u64>,
    history: Vec<HistoryOut<'a>>,
}

#[derive(Serialize)]
struct HistoryOut<'a> {
    password: Open<'a>,
    replaced_at: u64,
}

#[derive(Serialize)]
struct TotpOut<'a> {
    secret: Open<'a>,
    last_step: u64,
}

#[derive(Serialize)]
struct GeneratedOut<'a> {
    id: &'a str,
    host: &'a str,
    password: Open<'a>,
    created_at: u64,
}

#[derive(Serialize)]
struct PairingOut<'a> {
    id: &'a str,
    name: &'a str,
    key: Open<'a>,
    created_at: u64,
    last_seen: Option<u64>,
}

fn view<'a>(c: &'a Contents, session: &'a Session) -> PayloadOut<'a> {
    let open = |field, owner, sealed, encoding| Open {
        session,
        field,
        owner,
        sealed,
        encoding,
    };
    let text = |field, owner, sealed| open(field, owner, sealed, Encoding::Text);
    PayloadOut {
        items: c
            .items
            .iter()
            .map(|e| ItemOut {
                id: &e.id,
                kind: e.kind,
                title: &e.title,
                username: &e.username,
                password: e.password.as_ref().map(|s| text(Field::Password, &e.id, s)),
                urls: &e.urls,
                totp: e.otp.as_ref().map(|s| text(Field::Otp, &e.id, s)),
                notes: e.notes.as_ref().map(|s| text(Field::Notes, &e.id, s)),
                favorite: e.favorite,
                created_at: e.created_at,
                updated_at: e.updated_at,
                password_updated_at: e.password_updated_at,
                deleted_at: e.deleted_at,
                auto_saved_at: e.auto_saved_at,
                history: e
                    .history
                    .iter()
                    .map(|h| HistoryOut {
                        password: text(Field::History, &e.id, &h.password),
                        replaced_at: h.replaced_at,
                    })
                    .collect(),
            })
            .collect(),
        totp: TotpOut {
            secret: text(Field::Authenticator, "", &c.authenticator),
            last_step: c.last_step,
        },
        recovery_key: text(Field::Recovery, "", &c.recovery),
        pairings: c
            .pairings
            .iter()
            .map(|p| PairingOut {
                id: &p.id,
                name: &p.name,
                key: open(Field::Pairing, &p.id, &p.key, Encoding::Base64),
                created_at: p.created_at,
                last_seen: p.last_seen,
            })
            .collect(),
        settings: (&c.settings).into(),
        generated: c
            .generated
            .iter()
            .map(|g| GeneratedOut {
                id: &g.id,
                host: &g.host,
                password: text(Field::Generated, &g.id, &g.password),
                created_at: g.created_at,
            })
            .collect(),
        created_at: c.created_at,
        updated_at: c.updated_at,
    }
}

struct Counter(usize);

impl Write for Counter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0 += buf.len();
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The padded plaintext. Measured first so the buffer never grows and never
/// leaves a stale copy of a secret behind in freed memory.
pub(crate) fn dump(c: &Contents, session: &Session) -> Result<Zeroizing<Vec<u8>>> {
    let v = view(c, session);
    let mut counter = Counter(0);
    serde_json::to_writer(&mut counter, &v).map_err(|_| Error::Corrupt)?;
    let mut out = Zeroizing::new(Vec::with_capacity(padded_len(counter.0)));
    serde_json::to_writer(&mut *out, &v).map_err(|_| Error::Corrupt)?;
    pad(&mut out);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(session: &Session) -> Contents {
        let mut c = Contents::new(
            session,
            &Enrollment::generate().unwrap(),
            7,
            &RecoveryKey::generate().unwrap(),
            100,
        )
        .unwrap();
        let mut e = Entry::new("a".into(), ItemKind::Login, 100);
        e.title = "Site".into();
        e.urls = vec!["https://site.com".into()];
        e.set_password(session, Some("first \"quoted\" \\ password"), 101)
            .unwrap();
        e.set_password(session, Some("second"), 102).unwrap();
        e.notes = Some(
            session
                .seal(Field::Notes, "a", "line1\nline2 ✓".as_bytes())
                .unwrap(),
        );
        e.otp = Some(session.seal(Field::Otp, "a", b"JBSWY3DPEHPK3PXP").unwrap());
        c.items.push(e);
        c.pairings.push(Pairing {
            id: "p1".into(),
            name: "Chrome".into(),
            key: session.seal(Field::Pairing, "p1", &[9u8; 32]).unwrap(),
            created_at: 5,
            last_seen: Some(6),
        });
        c.items[0].auto_saved_at = Some(4);
        c.generated.push(Recent {
            id: "g1".into(),
            host: "site.com".into(),
            password: session.seal(Field::Generated, "g1", b"Gen3rated!").unwrap(),
            fingerprint: session.fingerprint(b"Gen3rated!"),
            created_at: 9,
        });
        c
    }

    #[test]
    fn round_trips_through_json() {
        let s = Session::new().unwrap();
        let c = sample(&s);
        let bytes = dump(&c, &s).unwrap();
        assert_eq!(bytes.len() % crate::format::BLOCK, 0);
        let text = std::str::from_utf8(&bytes).unwrap().trim_end();
        assert!(text.starts_with(r#"{"items":[{"id":"a","kind":"login","title":"Site","username":"","password":"second","urls":["https://site.com"],"totp":"JBSWY3DPEHPK3PXP","notes":"line1\nline2 ✓","favorite":false,"created_at":100,"#), "{text}");
        assert!(text.contains(
            r#""history":[{"password":"first \"quoted\" \\ password","replaced_at":102}]"#
        ));
        assert!(text.contains(r#""totp":{"secret":""#));
        assert!(text.contains(r#""pairings":[{"id":"p1","name":"Chrome","key":"CQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQk=","created_at":5,"last_seen":6}]"#));
        assert!(text.contains(r#""settings":{"auto_lock_minutes":10,"code_for_secrets":"five_minutes","clipboard_seconds":30,"autofill":true,"auto_save":true,"default_email":""}"#));
        assert!(text.contains(
            r#""generated":[{"id":"g1","host":"site.com","password":"Gen3rated!","created_at":9}]"#
        ));
        assert!(text.contains(r#""deleted_at":null,"auto_saved_at":4,"history""#));

        let other = Session::new().unwrap();
        let back = load(&bytes, &other).unwrap();
        let again = dump(&back, &other).unwrap();
        assert_eq!(bytes.as_slice(), again.as_slice());
        assert_eq!(back.items[0].strength, c.items[0].strength);
        assert_eq!(
            back.recovery_key(&other).unwrap().bytes(),
            c.recovery_key(&s).unwrap().bytes()
        );
    }

    #[test]
    fn fields_added_later_have_defaults() {
        let s = Session::new().unwrap();
        let good = String::from_utf8(dump(&sample(&s), &s).unwrap().to_vec()).unwrap();
        let older = good
            .replacen(r#","auto_saved_at":4"#, "", 1)
            .replacen(r#","auto_save":true,"default_email":"""#, "", 1)
            .replacen(
                r#","generated":[{"id":"g1","host":"site.com","password":"Gen3rated!","created_at":9}]"#,
                "",
                1,
            );
        assert!(!older.contains("auto_sav") && !older.contains("generated"));
        let c = load(older.as_bytes(), &s).unwrap();
        assert_eq!(c.items[0].auto_saved_at, None);
        assert!(c.settings.auto_save);
        assert_eq!(c.settings.default_email, "");
        assert!(c.settings.autofill, "kept as stored");
        assert!(c.generated.is_empty());
        let off = older.replacen(r#""autofill":true"#, r#""autofill":false"#, 1);
        assert!(!load(off.as_bytes(), &s).unwrap().settings.autofill);
    }

    #[test]
    fn rejects_inconsistent_payloads() {
        let s = Session::new().unwrap();
        let good = String::from_utf8(dump(&sample(&s), &s).unwrap().to_vec()).unwrap();
        assert!(load(good.as_bytes(), &s).is_ok());
        let mut dup = sample(&s);
        let copy = dup.items[0].clone();
        dup.items.push(copy);
        let dup = dump(&dup, &s).unwrap();
        assert_eq!(load(&dup, &s).err(), Some(Error::Corrupt), "duplicate ids");
        for bad in [
            good.replacen(r#"{"items":"#, r#"{"extra":1,"items":"#, 1),
            good.replacen(r#""id":"a","#, r#""id":"","#, 1),
            good.replacen(r#""kind":"login""#, r#""kind":"card""#, 1),
            good.replacen(r#""key":"CQkJ"#, r#""key":"CQ"#, 1),
            good.replacen(r#""recovery_key":""#, r#""recovery_key":"U"#, 1),
            good.replacen(r#""secret":""#, r#""secret":"!"#, 1),
            good.replacen(r#""last_step":7"#, r#""last_step":-1"#, 1),
            good.replacen(r#""id":"g1""#, r#""id":"""#, 1),
            good.replacen(r#""password":"Gen3rated!""#, r#""password":"""#, 1),
            good.replacen(r#""auto_save":true"#, r#""auto_save":1"#, 1),
            good.replacen(r#""created_at":9}"#, r#""created_at":9,"x":1}"#, 1),
            format!("{} x", good.trim_end()),
            "{}".to_string(),
        ] {
            assert_eq!(
                load(bad.as_bytes(), &s).err(),
                Some(Error::Corrupt),
                "{}",
                &bad[..bad.len().min(200)]
            );
        }
    }
}
