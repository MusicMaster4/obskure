//! Asks the real release channel what an install at some version would be offered, and
//! fetches and verifies the installer the way the app does. Never runs it.
//!
//! ```sh
//! cargo run -p obskure --example live-update -- 1.0.0-testing.1
//! ```

use obskure_app::updater::install::Launch;
use obskure_app::updater::{Config, UpdateHost, UpdateStatus, Updater};
use std::path::Path;
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::Duration;

struct Look(Sender<UpdateStatus>);

impl UpdateHost for Look {
    fn status(&self, status: &UpdateStatus) {
        println!("{status:?}");
        let _ = self.0.send(status.clone());
    }

    fn launch(&self, installer: &Path) -> Launch {
        let size = std::fs::metadata(installer).map_or(0, |m| m.len());
        println!(
            "verified, not started: {} ({size} bytes)",
            installer.file_name().unwrap_or_default().to_string_lossy()
        );
        Launch::Cancelled
    }

    fn launched(&self) {}
}

fn main() {
    let version = std::env::args().nth(1).expect("the installed version");
    let work = std::env::temp_dir().join(format!("obskure-live-update-{}", std::process::id()));
    let (tx, rx) = channel();
    let config = Config::new(version.parse().expect("a version"), work.clone());
    let updater = Arc::new(Updater::new(config, Box::new(Look(tx))));
    if let UpdateStatus::Available { .. } = updater.check() {
        while rx.try_recv().is_ok() {}
        updater.install().expect("starts");
        // Downloading, installing, and available again once "cancelled".
        while let Ok(status) = rx.recv_timeout(Duration::from_secs(300)) {
            if matches!(
                status,
                UpdateStatus::Available { .. } | UpdateStatus::Error { .. }
            ) {
                break;
            }
        }
    }
    drop(updater);
    let _ = std::fs::remove_dir_all(work);
}
