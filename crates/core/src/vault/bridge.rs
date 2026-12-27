//! What the extension may ask for, and paired browsers. Every address check
//! happens here, against the item, never on the extension's word.

use super::open::{new_id, Vault};
use crate::error::{Error, Result};
use crate::items::{Entry, ItemKind};
use crate::keys::PairingKey;
use crate::pairing::{Pairing, PairingSummary, MAX_NAME, MAX_PAIRINGS, MAX_PAIRING_ID};
use crate::sealed::Field;
use crate::totp::{Otp, Totp};
use crate::urlmatch::{match_addresses, Address, UrlMatch};
use serde::ser::{Serialize, SerializeStruct, Serializer};
use std::cmp::Reverse;
use zeroize::Zeroizing;

const SEARCH_LIMIT: usize = 50;

/// One login offered for a page: the `match` reply in `docs/PROTOCOL.md`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SiteLogin {
    pub id: String,
    pub title: String,
    pub username: String,
    pub otp: bool,
    pub exact: bool,
}

/// One `search` result.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SearchHit {
    pub id: String,
    pub title: String,
    pub username: String,
    pub host: String,
    pub otp: bool,
}

/// The `fill` reply. No `Debug`; the password wipes itself.
pub struct Fill {
    pub username: String,
    password: Zeroizing<String>,
    pub otp: Option<String>,
}

impl Fill {
    pub fn password(&self) -> &str {
        &self.password
    }
}

impl Serialize for Fill {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut s = serializer.serialize_struct("Fill", 2 + usize::from(self.otp.is_some()))?;
        s.serialize_field("username", &self.username)?;
        s.serialize_field("password", self.password.as_str())?;
        if let Some(otp) = &self.otp {
            s.serialize_field("otp", otp)?;
        }
        s.end()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckAction {
    None,
    Save,
    Update,
}

/// The `check` reply: whether to offer saving a login just typed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CheckResult {
    pub action: CheckAction,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub title: String,
}

fn page(url: &str) -> Result<Address> {
    Address::page(url).ok_or(Error::Invalid("url"))
}

/// The best relation between a page and any of an item's addresses.
fn best(entry: &Entry, page: &Address) -> UrlMatch {
    entry
        .addresses()
        .map(|a| match_addresses(page, &a))
        .max()
        .unwrap_or(UrlMatch::None)
}

fn recency(e: &Entry) -> u64 {
    e.used_at.unwrap_or(0).max(e.updated_at)
}

impl Vault {
    fn live_entry(&self, id: &str) -> Result<&Entry> {
        self.entry(id)
            .ok()
            .filter(|e| e.live())
            .ok_or(Error::NotFound)
    }

    /// The item, if `url` may receive it.
    fn entry_for(&self, id: &str, url: &str) -> Result<&Entry> {
        let page = page(url)?;
        let entry = self.live_entry(id)?;
        match best(entry, &page) {
            m if m.usable() => Ok(entry),
            UrlMatch::Insecure => Err(Error::Insecure),
            _ => Err(Error::Mismatch),
        }
    }

    fn mark_used(&mut self, id: &str) {
        let now = self.core.env.now();
        if let Some(e) = self.core.contents.items.iter_mut().find(|e| e.id == id) {
            e.used_at = Some(now);
        }
    }

    /// Whether filling on page load is switched on.
    pub fn autofill(&self) -> bool {
        self.core.contents.settings.autofill
    }

    /// Logins for a page, exact matches first, then most recently used.
    pub fn matches(&self, url: &str) -> Result<Vec<SiteLogin>> {
        self.usable()?;
        let page = page(url)?;
        let mut found: Vec<(&Entry, UrlMatch)> = self
            .core
            .contents
            .items
            .iter()
            .filter(|e| e.live() && e.kind == ItemKind::Login)
            .map(|e| (e, best(e, &page)))
            .filter(|(_, m)| m.usable())
            .collect();
        found.sort_by_key(|(e, m)| (Reverse(*m), Reverse(recency(e))));
        Ok(found
            .into_iter()
            .map(|(e, m)| SiteLogin {
                id: e.id.clone(),
                title: e.title.clone(),
                username: e.username.clone(),
                otp: e.otp.is_some(),
                exact: m == UrlMatch::Exact,
            })
            .collect())
    }

    /// Username, password and current code for a page, after checking the
    /// page against the item's own addresses.
    pub fn fill(&mut self, id: &str, url: &str) -> Result<Fill> {
        self.usable()?;
        let e = self.entry_for(id, url)?;
        let session = &self.core.session;
        let password = match &e.password {
            Some(p) => session.open_str(Field::Password, &e.id, p)?,
            None => Zeroizing::new(String::new()),
        };
        let otp = match &e.otp {
            Some(o) => Some(
                Totp::parse(&session.open_str(Field::Otp, &e.id, o)?)?.code(self.core.env.now()),
            ),
            None => None,
        };
        let fill = Fill {
            username: e.username.clone(),
            password,
            otp,
        };
        self.mark_used(id);
        Ok(fill)
    }

    /// The current code for a page, after the same address check as `fill`.
    pub fn otp_for(&mut self, id: &str, url: &str) -> Result<Otp> {
        self.usable()?;
        let e = self.entry_for(id, url)?;
        let sealed = e.otp.as_ref().ok_or(Error::NotFound)?;
        let otp = Totp::parse(&self.core.session.open_str(Field::Otp, &e.id, sealed)?)?
            .otp(self.core.env.now());
        self.mark_used(id);
        Ok(otp)
    }

    /// Whether a login just typed on a page is new, changed, or already saved.
    pub fn check_login(&self, url: &str, username: &str, password: &str) -> Result<CheckResult> {
        self.usable()?;
        let page = page(url)?;
        let title = page.display_host();
        if password.is_empty() {
            return Ok(CheckResult {
                action: CheckAction::None,
                id: None,
                title,
            });
        }
        let username = username.trim();
        let print = self.core.session.fingerprint(password.as_bytes());
        let same_user = self
            .core
            .contents
            .items
            .iter()
            .filter(|e| {
                e.live()
                    && e.kind == ItemKind::Login
                    && e.username == username
                    && best(e, &page).usable()
            })
            .max_by_key(|e| (best(e, &page), recency(e)));
        Ok(match same_user {
            Some(e) if e.fingerprint == Some(print) => CheckResult {
                action: CheckAction::None,
                id: Some(e.id.clone()),
                title: e.title.clone(),
            },
            Some(e) => CheckResult {
                action: CheckAction::Update,
                id: Some(e.id.clone()),
                title: e.title.clone(),
            },
            None => CheckResult {
                action: CheckAction::Save,
                id: None,
                title,
            },
        })
    }

    /// Saves a login typed on a page: a new item for the page's origin, or a
    /// new password for `id`, which must match the page.
    pub fn save_login(
        &mut self,
        url: &str,
        title: &str,
        username: &str,
        password: &str,
        id: Option<&str>,
    ) -> Result<String> {
        self.usable()?;
        let page = page(url)?;
        if password.is_empty()
            || password.len() > 4096
            || username.len() > 1024
            || title.len() > 1024
        {
            return Err(Error::Invalid("login"));
        }
        if let Some(id) = id {
            self.entry_for(id, url)?;
        }
        let username = username.trim().to_owned();
        let title = match title.trim() {
            "" => page.display_host(),
            t => t.to_owned(),
        };
        let id = id.map(str::to_owned);
        self.core.commit(|c, session, now| {
            let entry = match id {
                Some(id) => c
                    .items
                    .iter_mut()
                    .find(|e| e.id == id)
                    .ok_or(Error::NotFound)?,
                None => {
                    let mut e = Entry::new(new_id()?, ItemKind::Login, now);
                    e.title = title;
                    e.urls = vec![page.origin()];
                    c.items.push(e);
                    c.items.last_mut().ok_or(Error::NotFound)?
                }
            };
            if !username.is_empty() {
                entry.username = username;
            }
            entry.set_password(session, Some(password), now)?;
            entry.updated_at = now;
            Ok(entry.id.clone())
        })
    }

    /// Live items whose title, username or address contains `q`, at most 50.
    /// An empty `q` lists the most recently used.
    pub fn search(&self, q: &str) -> Result<Vec<SearchHit>> {
        self.usable()?;
        let q = q.trim().to_lowercase();
        let mut hits: Vec<&Entry> = self
            .core
            .contents
            .items
            .iter()
            .filter(|e| e.live())
            .filter(|e| {
                q.is_empty()
                    || e.title.to_lowercase().contains(&q)
                    || e.username.to_lowercase().contains(&q)
                    || e.urls.iter().any(|u| u.to_lowercase().contains(&q))
            })
            .collect();
        hits.sort_by_key(|e| Reverse(recency(e)));
        Ok(hits
            .into_iter()
            .take(SEARCH_LIMIT)
            .map(|e| SearchHit {
                id: e.id.clone(),
                title: e.title.clone(),
                username: e.username.clone(),
                host: e.host(),
                otp: e.otp.is_some(),
            })
            .collect())
    }

    pub fn pairings(&self) -> Vec<PairingSummary> {
        self.core
            .contents
            .pairings
            .iter()
            .map(Pairing::summary)
            .collect()
    }

    /// Stores the key of a newly allowed extension under `id`, the id the
    /// bridge already chose and is about to send to the extension.
    pub fn add_pairing(&mut self, id: &str, name: &str, key: &PairingKey) -> Result<()> {
        self.usable()?;
        let name = name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(char::is_control)
        {
            return Err(Error::Invalid("browser name"));
        }
        let well_formed = (1..=MAX_PAIRING_ID).contains(&id.len())
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if !well_formed || self.core.contents.pairings.iter().any(|p| p.id == id) {
            return Err(Error::Invalid("pairing id"));
        }
        if self.core.contents.pairings.len() >= MAX_PAIRINGS {
            return Err(Error::Invalid("too many browsers"));
        }
        let id = id.to_owned();
        let name = name.to_owned();
        self.core.commit(|c, session, now| {
            let sealed = session.seal(Field::Pairing, &id, key.expose())?;
            c.pairings.push(Pairing {
                id: id.clone(),
                name,
                key: sealed,
                created_at: now,
                last_seen: None,
            });
            Ok(())
        })
    }

    pub fn pairing_key(&self, id: &str) -> Result<PairingKey> {
        self.usable()?;
        let p = self
            .core
            .contents
            .pairings
            .iter()
            .find(|p| p.id == id)
            .ok_or(Error::NotFound)?;
        PairingKey::from_slice(&self.core.session.open(Field::Pairing, &p.id, &p.key)?)
    }

    /// Records a connection in memory; it reaches the disk with the next save.
    pub fn touch_pairing(&mut self, id: &str) -> Result<()> {
        let now = self.core.env.now();
        let p = self
            .core
            .contents
            .pairings
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or(Error::NotFound)?;
        p.last_seen = Some(now);
        Ok(())
    }

    pub fn forget_pairing(&mut self, id: &str) -> Result<()> {
        self.usable()?;
        self.core.commit(|c, _, _| {
            let before = c.pairings.len();
            c.pairings.retain(|p| p.id != id);
            if c.pairings.len() == before {
                Err(Error::NotFound)
            } else {
                Ok(())
            }
        })
    }
}
