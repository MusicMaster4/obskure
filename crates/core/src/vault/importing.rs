//! Importing a CSV export: preview with duplicate counts, then commit.

use super::open::{new_id, Vault};
use crate::error::{Error, Result};
use crate::import::{self, Source};
use crate::items::{self, CleanInput, Entry, ItemKind, Patch};
use crate::sealed::{Field, Sealed, Session};
use crate::urlmatch::Address;
use serde::Serialize;
use std::collections::HashSet;

/// Names listed in `ImportPreview.skipped`; `total` still counts every row.
const SKIPPED_NAMES: usize = 100;
const SKIPPED_NAME_CHARS: usize = 60;

/// The `ImportPreview` of `app/src/lib/api.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportPreview {
    pub file: String,
    pub source: String,
    /// Every row with something in it: fresh, duplicates and skipped.
    pub total: usize,
    pub fresh: usize,
    pub duplicates: usize,
    /// Rows that cannot be stored, as their title or "Row 12". At most 100 names.
    pub skipped: Vec<String>,
}

/// Parsed rows waiting for `import_commit`, their secrets already sealed
/// under this session's key. Useless once the vault is locked.
pub struct ImportPlan {
    session: u64,
    source: Source,
    rows: Vec<PlannedRow>,
    skipped: Vec<String>,
    skipped_count: usize,
}

struct PlannedRow {
    input: CleanInput,
    password: Option<Sealed>,
    notes: Option<Sealed>,
    otp: Option<Sealed>,
    changed_at: Option<u64>,
    duplicate: bool,
}

type DuplicateKey = (ItemKind, String, String, Option<[u8; 32]>);

fn key(
    kind: ItemKind,
    urls: &[String],
    title: &str,
    username: &str,
    print: Option<[u8; 32]>,
) -> DuplicateKey {
    let site = urls
        .iter()
        .find_map(|u| Address::saved(u))
        .map(|a| a.site_key())
        .unwrap_or_else(|| title.to_lowercase());
    (kind, site, username.to_owned(), print)
}

fn take_sealed(session: &Session, patch: &mut Patch, owner: &str) -> Result<Option<Sealed>> {
    match std::mem::take(patch) {
        Patch::Set(v) if !v.is_empty() => {
            Ok(Some(session.seal(Field::Import, owner, v.as_bytes())?))
        }
        _ => Ok(None),
    }
}

impl ImportPlan {
    pub fn source(&self) -> Source {
        self.source
    }

    pub fn preview(&self, file: &str) -> ImportPreview {
        let duplicates = self.rows.iter().filter(|r| r.duplicate).count();
        ImportPreview {
            file: file.to_owned(),
            source: self.source.name().to_owned(),
            total: self.rows.len() + self.skipped_count,
            fresh: self.rows.len() - duplicates,
            duplicates,
            skipped: self.skipped.clone(),
        }
    }
}

/// How a row that cannot be stored is named to the user.
fn skipped_name(title: &str, number: usize) -> String {
    let title = title.trim();
    if title.is_empty() {
        format!("Row {number}")
    } else {
        title.chars().take(SKIPPED_NAME_CHARS).collect()
    }
}

impl Vault {
    /// Reads a CSV export. A row is a duplicate when an item, or an earlier
    /// row, has the same site, username and password (or notes, for notes).
    /// A row no item can hold (nothing to name it by, a password or notes
    /// over the limits) is listed in `skipped`, so it is never lost silently.
    pub fn import_prepare(&self, csv: &[u8]) -> Result<ImportPlan> {
        self.usable()?;
        let session = &self.core.session;
        let (source, rows) = import::parse(csv)?;
        let mut seen: HashSet<DuplicateKey> = HashSet::new();
        for e in self.core.contents.items.iter().filter(|e| e.live()) {
            let print = match (&e.password, &e.notes) {
                (Some(_), _) => e.fingerprint,
                (None, Some(n)) => {
                    Some(session.fingerprint(&session.open(Field::Notes, &e.id, n)?))
                }
                (None, None) => None,
            };
            seen.insert(key(e.kind, &e.urls, &e.title, &e.username, print));
        }
        let mut planned = Vec::with_capacity(rows.len());
        let mut skipped = Vec::new();
        let mut skipped_count = 0;
        for (n, row) in rows.into_iter().enumerate() {
            let name = skipped_name(&row.input.title, row.number);
            let Ok(mut input) = items::clean(row.input) else {
                skipped_count += 1;
                if skipped.len() < SKIPPED_NAMES {
                    skipped.push(name);
                }
                continue;
            };
            let print = match (&input.password, &input.notes) {
                (Patch::Set(p), _) => Some(session.fingerprint(p.as_bytes())),
                (_, Patch::Set(notes)) => Some(session.fingerprint(notes.as_bytes())),
                _ => None,
            };
            let duplicate = !seen.insert(key(
                input.kind,
                &input.urls,
                &input.title,
                &input.username,
                print,
            ));
            let password = take_sealed(session, &mut input.password, &format!("{n}/password"))?;
            let notes = take_sealed(session, &mut input.notes, &format!("{n}/notes"))?;
            let otp = take_sealed(session, &mut input.otp, &format!("{n}/otp"))?;
            planned.push(PlannedRow {
                input,
                password,
                notes,
                otp,
                changed_at: row.changed_at,
                duplicate,
            });
        }
        Ok(ImportPlan {
            session: session.id(),
            source,
            rows: planned,
            skipped,
            skipped_count,
        })
    }

    /// Adds the rows that are not duplicates, in one save. Returns how many.
    pub fn import_commit(&mut self, plan: ImportPlan) -> Result<usize> {
        self.usable()?;
        if plan.session != self.core.session.id() {
            return Err(Error::Expired);
        }
        self.core.commit(|c, session, now| {
            let mut added = 0;
            for (n, row) in plan.rows.into_iter().enumerate() {
                if row.duplicate {
                    continue;
                }
                let mut e = Entry::new(new_id()?, row.input.kind, now);
                let reopen = |sealed: &Option<Sealed>, what: &str| -> Result<Patch> {
                    match sealed {
                        Some(s) => Ok(Patch::Set(session.open_str(
                            Field::Import,
                            &format!("{n}/{what}"),
                            s,
                        )?)),
                        None => Ok(Patch::Keep),
                    }
                };
                let input = CleanInput {
                    password: reopen(&row.password, "password")?,
                    notes: reopen(&row.notes, "notes")?,
                    otp: reopen(&row.otp, "otp")?,
                    ..row.input
                };
                e.apply(session, input, now)?;
                if e.password.is_some() {
                    e.password_updated_at = Some(row.changed_at.unwrap_or(now).min(now));
                }
                c.items.push(e);
                added += 1;
            }
            Ok(added)
        })
    }
}
