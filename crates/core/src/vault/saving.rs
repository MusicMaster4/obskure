//! Logins typed on a page: whether to save them, saving them, and taking an automatic
//! save back. The extension only follows; every rule is decided here.

use super::bridge::{best, page, recency};
use super::open::{new_id, Vault};
use crate::clock::MINUTE;
use crate::error::{Error, Result};
use crate::items::{self, Entry, ItemKind, MAX_PASSWORD};
use crate::urlmatch::{Address, UrlMatch};

/// At most this many saves without asking in `AUTO_WINDOW`.
const AUTO_LIMIT: usize = 10;
const AUTO_WINDOW: u64 = 10 * MINUTE;
/// An item saved without asking may take a corrected password without asking for this long.
const RETRY_WINDOW: u64 = 10 * MINUTE;
const UNDO_WINDOW: u64 = 2 * MINUTE;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckAction {
    None,
    Save,
    Update,
}

/// The `check` reply: whether to save a login just typed, and whether to ask first.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CheckResult {
    pub action: CheckAction,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub title: String,
    /// Save without asking.
    pub auto: bool,
}

/// What `save_login` did.
pub struct SavedLogin {
    pub id: String,
    /// For a save made without asking: what `undo` needs to take it back.
    pub undo: Option<Undo>,
}

/// An automatic save, taken back by `Vault::undo` within two minutes if nothing changed
/// the item since and the vault was not locked meanwhile. Only the vault makes one, so
/// whoever holds it is whoever asked for the save.
pub struct Undo {
    session: u64,
    id: String,
    at: u64,
    created: bool,
    username: String,
    updated_at: u64,
    password_updated_at: Option<u64>,
    auto_saved_at: Option<u64>,
    had_password: bool,
}

impl Undo {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn at(&self) -> u64 {
        self.at
    }
}

impl Vault {
    /// Whether a login just typed on a page is new, changed, or already saved, and
    /// whether the rules let it be saved without asking.
    pub fn check_login(&self, url: &str, username: &str, password: &str) -> Result<CheckResult> {
        self.usable()?;
        let page = page(url)?;
        let title = page.display_host();
        if password.is_empty() {
            return Ok(CheckResult {
                action: CheckAction::None,
                id: None,
                title,
                auto: false,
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
                auto: false,
            },
            Some(e) => CheckResult {
                action: CheckAction::Update,
                id: Some(e.id.clone()),
                title: e.title.clone(),
                auto: self.may_update_alone(e, &page, &print),
            },
            None => CheckResult {
                action: CheckAction::Save,
                id: None,
                title,
                auto: self.may_save_alone(&page),
            },
        })
    }

    /// "Save logins automatically" is on, the page is secure, and the limit is not reached.
    fn may_save_alone(&self, page: &Address) -> bool {
        let now = self.core.env.now();
        let recent = self
            .auto_saves
            .iter()
            .filter(|&&t| now.saturating_sub(t) < AUTO_WINDOW)
            .count();
        self.core.contents.settings.auto_save && page.secure() && recent < AUTO_LIMIT
    }

    /// A changed password, on the item's own address, that Obskure generated for this
    /// host or that corrects an automatic save of the last ten minutes.
    fn may_update_alone(&self, e: &Entry, page: &Address, print: &[u8; 32]) -> bool {
        let now = self.core.env.now();
        let host = page.display_host();
        let generated_here = self
            .core
            .contents
            .generated
            .iter()
            .any(|g| g.fresh(now) && g.host == host && g.fingerprint == *print);
        let just_saved = e
            .auto_saved_at
            .is_some_and(|t| now.saturating_sub(t) <= RETRY_WINDOW);
        self.may_save_alone(page)
            && best(e, page) == UrlMatch::Exact
            && (generated_here || just_saved)
    }

    /// Saves a login typed on a page: a new item for the page's origin, or a new password
    /// for `id`, which must match the page. With `auto` the rules of `check_login` are
    /// checked again and must allow exactly this save, or it is `Busy`: then the
    /// extension asks.
    pub fn save_login(
        &mut self,
        url: &str,
        title: &str,
        username: &str,
        password: &str,
        id: Option<&str>,
        auto: bool,
    ) -> Result<SavedLogin> {
        self.usable()?;
        let page = page(url)?;
        if password.is_empty() || password.len() > MAX_PASSWORD {
            return Err(Error::Invalid("login"));
        }
        let username = items::text(username, "username")?;
        let title = match items::text(title, "title")? {
            t if t.is_empty() => page.display_host(),
            t => t,
        };
        if auto {
            let check = self.check_login(url, &username, password)?;
            let fits = check.auto
                && match check.action {
                    CheckAction::Save => id.is_none(),
                    CheckAction::Update => id.is_some() && id == check.id.as_deref(),
                    CheckAction::None => false,
                };
            if !fits {
                return Err(Error::Busy);
            }
        } else if let Some(id) = id {
            self.entry_for(id, url)?;
        }
        let session_id = self.core.session.id();
        let id = id.map(str::to_owned);
        let saved = self.core.commit(|c, session, now| {
            let created = id.is_none();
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
            let undo = auto.then(|| Undo {
                session: session_id,
                id: entry.id.clone(),
                at: now,
                created,
                username: entry.username.clone(),
                updated_at: entry.updated_at,
                password_updated_at: entry.password_updated_at,
                auto_saved_at: entry.auto_saved_at,
                had_password: entry.password.is_some(),
            });
            if !username.is_empty() {
                entry.username = username;
            }
            entry.set_password(session, Some(password), now)?;
            entry.updated_at = now;
            entry.auto_saved_at = auto.then_some(now);
            Ok(SavedLogin {
                id: entry.id.clone(),
                undo,
            })
        })?;
        if let Some(undo) = &saved.undo {
            let now = undo.at;
            self.auto_saves
                .retain(|&t| now.saturating_sub(t) < AUTO_WINDOW);
            self.auto_saves.push(now);
        }
        Ok(saved)
    }

    /// Takes back an automatic save: a new login is removed for good, a changed password
    /// goes back. Refused after two minutes, after a lock, or once anything changed the
    /// item since. A save taken back still counts towards the limit.
    pub fn undo(&mut self, undo: &Undo) -> Result<()> {
        self.usable()?;
        let now = self.core.env.now();
        let current =
            undo.session == self.core.session.id() && now.saturating_sub(undo.at) <= UNDO_WINDOW;
        let untouched = self
            .entry(&undo.id)
            .is_ok_and(|e| e.live() && e.auto_saved_at == Some(undo.at) && e.updated_at == undo.at);
        if !(current && untouched) {
            return Err(Error::Invalid("undo"));
        }
        self.core.commit(|c, session, _| {
            let index = c
                .items
                .iter()
                .position(|e| e.id == undo.id)
                .ok_or(Error::NotFound)?;
            if undo.created {
                c.items.remove(index);
                return Ok(());
            }
            let e = &mut c.items[index];
            e.take_back_password(session, undo.had_password, undo.at)?;
            e.username.clone_from(&undo.username);
            e.updated_at = undo.updated_at;
            e.password_updated_at = undo.password_updated_at;
            e.auto_saved_at = undo.auto_saved_at;
            Ok(())
        })
    }
}
