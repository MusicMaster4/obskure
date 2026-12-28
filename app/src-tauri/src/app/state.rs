//! Everything the commands reach, built once at startup.

use crate::config::AppSettings;
use crate::desktop::Desktop;
use crate::login::Login;
use crate::paths::Paths;
use crate::pipe::{Bridge, Extension};
use crate::session::Session;
use crate::system::Watcher;
use crate::updater::Updater;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::AppHandle;

pub struct App {
    pub handle: AppHandle,
    pub session: Arc<Session>,
    pub bridge: Arc<Bridge>,
    pub updater: Arc<Updater>,
    pub settings: Arc<Mutex<AppSettings>>,
    pub paths: Paths,
    pub desktop: Arc<dyn Desktop>,
    pub login: Login,
    pub extension: Extension,
    pub exe: PathBuf,
    /// Kept alive for the life of the app.
    pub _watcher: Option<Watcher>,
}

impl App {
    pub fn settings(&self) -> MutexGuard<'_, AppSettings> {
        self.settings.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Closes the vault, empties the clipboard of our values and stops the pipe.
    pub fn shut_down(&self) {
        self.session.pause();
        self.session.clipboard().clear_now();
        self.bridge.stop();
    }
}
