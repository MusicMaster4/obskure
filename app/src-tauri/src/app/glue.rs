//! Where the session, the pipe and the updater send their news: the window's events
//! (`Events` in `app/src/lib/api.ts`), the tray, and each other.

use super::recycle::Recycler;
use super::{tray, window};
use crate::pipe::{Bridge, BrowserStatus, PipeHost};
use crate::session::{AppState, Phase, Sink};
use crate::updater::install::{self, Launch};
use crate::updater::{UpdateHost, UpdateStatus};
use serde::Serialize;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use tauri::{AppHandle, Emitter};

/// Sends events to the window only.
#[derive(Clone)]
pub struct Ui(pub AppHandle);

impl Ui {
    pub fn emit<S: Serialize + Clone>(&self, event: &str, payload: S) {
        let _ = self.0.emit_to(window::LABEL, event, payload);
    }
}

pub struct SessionSink {
    pub ui: Ui,
    pub bridge: OnceLock<Arc<Bridge>>,
    pub recycler: Arc<Recycler>,
}

impl Sink for SessionSink {
    fn state(&self, state: &AppState) {
        self.ui.emit("state", state.clone());
        tray::set_unlocked(&self.ui.0, state.phase == Phase::Unlocked);
    }

    fn items(&self) {
        self.ui.emit("items", ());
        if let Some(bridge) = self.bridge.get() {
            bridge.items_changed();
        }
    }

    fn opened(&self) {
        if let Some(bridge) = self.bridge.get() {
            bridge.vault_opened();
        }
    }

    /// The vault is wiped by now: the window follows.
    fn locked(&self) {
        self.recycler.renew();
        if let Some(bridge) = self.bridge.get() {
            bridge.vault_locked();
        }
    }
}

pub struct PipeUi(pub Ui);

#[derive(Clone, Serialize)]
struct Open {
    id: String,
}

impl PipeHost for PipeUi {
    fn show(&self, item: Option<&str>) {
        window::show(&self.0 .0);
        if let Some(id) = item {
            self.0.emit("open", Open { id: id.to_owned() });
        }
    }

    fn browsers_changed(&self, status: BrowserStatus) {
        self.0.emit("browser", status);
    }
}

pub struct UpdateUi {
    pub ui: Ui,
    /// Locks and quits once the installer runs.
    pub quit: Box<dyn Fn() + Send + Sync>,
}

impl UpdateHost for UpdateUi {
    fn status(&self, status: &UpdateStatus) {
        self.ui.emit("update", status.clone());
    }

    fn launch(&self, installer: &Path) -> Launch {
        install::launch(installer)
    }

    fn launched(&self) {
        (self.quit)();
    }
}
