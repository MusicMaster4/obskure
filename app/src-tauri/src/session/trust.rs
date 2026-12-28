use super::{Effects, Inner, Phase, Session, Stage};
use std::{fs, io::Read, path::PathBuf};

pub(super) const TERM: u64 = 30 * 24 * 60 * 60 * 1000;

impl Inner {
    pub(super) fn trusted(&self, now: u64) -> bool {
        self.trusted_until
            .is_some_and(|end| (end.saturating_sub(TERM)..end).contains(&now))
    }
}

impl Session {
    fn ticket(&self) -> PathBuf {
        self.vault_path.with_extension("ticket")
    }

    pub(super) fn forget(&self, g: &mut Inner) {
        g.resume_pending = false;
        g.trusted_until = None;
        let path = self.ticket();
        if let Err(e) = fs::remove_file(&path) {
            if e.kind() != std::io::ErrorKind::NotFound {
                // A reader may allow truncation but deny deletion.
                let _ = fs::OpenOptions::new().write(true).truncate(true).open(path);
            }
        }
    }

    pub(super) fn remember(&self, g: &mut Inner, vault: &obskure_core::Vault) {
        self.forget(g);
        if let Ok((bytes, end)) = vault.remember() {
            use std::io::Write;
            let saved = fs::File::create_new(self.ticket()).and_then(|mut file| {
                file.write_all(&bytes)?;
                file.sync_all()
            });
            if saved.is_ok() {
                g.trusted_until = Some(end);
            }
        }
    }

    /// Called by the desktop ticker, never by an extension or WebView command.
    pub fn resume_when_active(&self, active: impl Fn() -> bool) {
        let g = self.inner();
        if !g.resume_pending || !matches!(g.stage, Stage::Locked(_)) {
            return;
        }
        drop(g);
        if !self.ticket().is_file() {
            let mut g = self.inner();
            if matches!(g.stage, Stage::Locked(_)) {
                g.resume_pending = false;
            }
            return;
        }
        if !active() {
            return;
        }
        let mut g = self.inner();
        if !g.resume_pending || !matches!(g.stage, Stage::Locked(_)) {
            return;
        }
        let Stage::Locked(locked) = std::mem::replace(&mut g.stage, Stage::Busy(Phase::Locked))
        else {
            unreachable!()
        };
        drop(g);
        let mut bytes = Vec::new();
        let result = fs::File::open(self.ticket())
            .and_then(|file| file.take(128).read_to_end(&mut bytes))
            .map_err(obskure_core::Error::from)
            .and_then(|_| locked.resume(&bytes));
        let mut g = self.inner();
        let interrupted = std::mem::take(&mut g.lock_requested);
        let mut opened = false;
        if let Ok((vault, end)) = result {
            if !interrupted && active() && g.resume_pending {
                g.trusted_until = Some(end);
                g.resume_pending = false;
                self.set_stage(&mut g, Stage::Unlocked(Box::new(vault)));
                opened = true;
            }
        } else if !interrupted {
            self.forget(&mut g);
        }
        if !opened {
            self.set_stage(&mut g, Stage::Locked(locked));
        }
        drop(g);
        self.returned.notify_all();
        if opened {
            self.emit(Effects::OPENED);
        }
    }
}
