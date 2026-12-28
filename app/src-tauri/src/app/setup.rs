//! Builds the app once Tauri is ready: the device key, the session, the pipe, the
//! updater, the auto-lock loop, the window and the tray.

use super::glue::{PipeUi, SessionSink, Ui, UpdateUi};
use super::recycle::Recycler;
use super::state::App;
use super::tray::{self, TrayActions};
use super::window::{self, Spec};
use super::Farewell;
use crate::clipboard::Clipboard;
use crate::config::AppSettings;
use crate::desktop;
use crate::device::{Device, Plan};
use crate::login::Login;
use crate::paths::{Overrides, Paths};
use crate::pipe::{Bridge, Extension, PipeOptions};
use crate::session::{Kdf, Parts, Phase, Session};
use crate::system::{self, Watcher};
use crate::updater::{Config, Updater};
use obskure_core::{Env, SystemClock, Version};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;
use tauri::{AppHandle, Manager};

pub struct Options {
    pub paths: Paths,
    pub overrides: Overrides,
    pub background: bool,
    pub release: bool,
}

/// The first update check waits until startup is over and the network is likely up,
/// which matters most when Windows starts the app at login.
const FIRST_CHECK: Duration = Duration::from_secs(30);
const TICK: Duration = Duration::from_secs(1);

/// Windows' own idle time. Test runs drive the page with synthetic input Windows never
/// sees, so there the idle lock stays off (debug only: `test_dir` is never set in release).
fn idle_source(test_run: bool) -> Box<dyn Fn() -> u64 + Send + Sync> {
    if test_run {
        Box::new(|| 0)
    } else {
        Box::new(system::idle_ms)
    }
}

/// The extension version on disk: `version_name`, as the extension reports it.
pub fn extension_version(dir: &Path) -> String {
    let read = || -> Option<String> {
        let text = std::fs::read_to_string(dir.join("manifest.json")).ok()?;
        let manifest: serde_json::Value = serde_json::from_str(&text).ok()?;
        manifest
            .get("version_name")
            .or_else(|| manifest.get("version"))?
            .as_str()
            .map(str::to_owned)
    };
    read().unwrap_or_default()
}

fn pipe_name(release: bool, overrides: &Overrides) -> std::io::Result<String> {
    match &overrides.pipe {
        Some(name) if !release => Ok(name.clone()),
        _ => obskure_bridge::pipe::user_pipe_name(!release),
    }
}

pub fn init(app: &AppHandle, options: Options) -> Result<(), Box<dyn std::error::Error>> {
    let Options {
        paths,
        overrides,
        background,
        release,
    } = options;
    let exe = std::env::current_exe()?;
    let exe_dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    let version = app.package_info().version.to_string();
    let ui = Ui(app.clone());
    let recycler = Recycler::new(
        app.clone(),
        Spec {
            data_dir: paths.webview.clone(),
            capture_protected: release,
            cdp_port: overrides.cdp_port,
            offscreen: overrides.offscreen,
        },
    );
    app.manage(recycler.clone());
    let settings = Arc::new(Mutex::new(AppSettings::load(&paths.settings)));
    let desktop: Arc<dyn desktop::Desktop> = desktop::choose(overrides.test_dir.as_deref()).into();

    let device = Arc::new(Device::new(Plan::for_vault(
        &paths.vault,
        &paths.device_key,
    )));
    let clock = Arc::new(SystemClock);
    let clipboard_ui = ui.clone();
    let clipboard = Arc::new(Clipboard::new(
        desktop.board(),
        clock.clone(),
        Box::new(move |copied| clipboard_ui.emit("clipboard", copied)),
    ));
    let sink = Arc::new(SessionSink {
        ui: ui.clone(),
        bridge: OnceLock::new(),
        recycler: recycler.clone(),
    });
    let provider = device.clone();
    let session = Arc::new(Session::new(Parts {
        env: Env::new(device.clone(), clock),
        vault_path: paths.vault.clone(),
        idle: idle_source(overrides.test_dir.is_some()),
        provider: Box::new(move || provider.provider_now()),
        sink: sink.clone(),
        clipboard,
        version: version.clone(),
        kdf: Kdf::Real,
    }));
    {
        let session = session.clone();
        recycler.set_lock(move || {
            // Work holding an open vault closes it when it returns, and reports the lock then.
            let open = session.is_unlocked();
            session.lock_now();
            open
        });
    }
    // Opening or creating the TPM key can take seconds: do it before anyone asks.
    {
        let session = session.clone();
        thread::Builder::new()
            .name("obskure-device".into())
            .spawn(move || {
                let late = device.warm();
                // A lock screen drawn while the key would not open took the vault for
                // another computer's. Locking again draws it anew.
                if late && session.state().phase == Phase::Locked {
                    session.pause();
                }
                session.refresh_device();
            })?;
    }

    let extension_dir = exe_dir.join("extension");
    let extension = Extension {
        version: extension_version(&extension_dir),
        path: extension_dir,
    };
    let bridge = Bridge::new(
        session.clone(),
        Arc::new(PipeUi(ui.clone())),
        &PipeOptions {
            app_version: version.clone(),
            extension: extension.clone(),
            host_exe: release.then(|| exe_dir.join("obskure-host.exe")),
        },
    );
    let _ = sink.bridge.set(bridge.clone());
    // Without the pipe the app still works; only the extension cannot reach it.
    if let Ok(name) = pipe_name(release, &overrides) {
        let _ = bridge.start(&name);
    }

    let quit_app = app.clone();
    let updater = Arc::new(Updater::new(
        Config::new(version.parse::<Version>()?, paths.updates.clone()),
        Box::new(UpdateUi {
            ui: ui.clone(),
            quit: Box::new(move || super::quit(&quit_app, Farewell::Restart)),
        }),
    ));
    let auto = settings.clone();
    updater.schedule(FIRST_CHECK, move || {
        auto.lock().unwrap_or_else(|p| p.into_inner()).auto_update
    });

    let login = Login::new(!release);
    login.refresh(
        settings
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .launch_at_login,
        &exe,
    );

    let locker = session.clone();
    let windows = recycler.clone();
    let watcher = Watcher::start(move |_| {
        let was_open = locker.is_unlocked() || locker.state().phase == Phase::Code;
        locker.pause();
        if !was_open {
            windows.renew();
        }
    })
    .ok();
    crate::phone::start(&session, &updater)?;
    let ticker = session.clone();
    thread::Builder::new()
        .name("obskure-tick".into())
        .spawn(move || loop {
            ticker.resume_when_active(system::active_session);
            ticker.tick();
            thread::sleep(TICK);
        })?;

    app.manage(Arc::new(App {
        handle: app.clone(),
        session,
        bridge,
        updater,
        settings,
        paths: paths.clone(),
        desktop,
        login,
        extension,
        exe,
        _watcher: watcher,
    }));

    recycler.start(background)?;
    if !overrides.offscreen {
        tray::create(app, Actions)?;
    }
    Ok(())
}

struct Actions;

impl TrayActions for Actions {
    fn open(&self, app: &AppHandle) {
        window::show(app);
    }

    fn lock(&self, app: &AppHandle) {
        if let Some(recycler) = app.try_state::<Arc<Recycler>>() {
            recycler.lock();
        }
    }

    fn quit(&self, app: &AppHandle) {
        super::quit(app, Farewell::ForGood);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_version_prefers_version_name() {
        let dir = std::env::temp_dir().join(format!("obskure-ext-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(extension_version(&dir), "");
        std::fs::write(
            dir.join("manifest.json"),
            r#"{"version":"1.0.4","version_name":"1.0.4-testing.2"}"#,
        )
        .unwrap();
        assert_eq!(extension_version(&dir), "1.0.4-testing.2");
        std::fs::write(dir.join("manifest.json"), r#"{"version":"1.0.4"}"#).unwrap();
        assert_eq!(extension_version(&dir), "1.0.4");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
