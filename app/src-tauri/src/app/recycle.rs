//! The window dies with the lock. The renderer is where the master password and shown
//! secrets pass through, and nothing here can wipe its memory, so each lock closes the
//! WebView, waits for its processes to end (ending the ones that do not), and only then
//! puts a fresh one in the same window. While the window is hidden there is no WebView at
//! all until it is opened.
//!
//! Callers lock the vault first: this only ever runs after the vault is wiped.

mod plan;

use super::environment;
use super::window::{self, Spec};
use crate::harden::{Ended, Processes};
use plan::{Plan, Show};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, Webview};

/// How long a closed WebView gets to end by itself before its processes are terminated.
pub const GRACE: Duration = Duration::from_millis(700);
/// How often the live processes are checked for new threads. WebView2 names each new
/// process itself; a full look for unnamed children runs every `CHILDREN_EVERY` sweeps.
const SWEEP: Duration = Duration::from_millis(500);
const CHILDREN_EVERY: u64 = 10;

/// Closes the vault; true when the session will report the lock itself.
type Hook = Box<dyn Fn() -> bool + Send + Sync>;

pub struct Recycler {
    app: AppHandle,
    spec: Spec,
    plan: Mutex<Plan>,
    requests: AtomicU64,
    /// Set once the session exists.
    lock_vault: OnceLock<Hook>,
}

impl Recycler {
    pub fn new(app: AppHandle, spec: Spec) -> Arc<Recycler> {
        Arc::new(Recycler {
            app,
            spec,
            plan: Mutex::default(),
            requests: AtomicU64::new(0),
            lock_vault: OnceLock::new(),
        })
    }

    fn plan(&self) -> MutexGuard<'_, Plan> {
        self.plan.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn set_lock(&self, lock_vault: impl Fn() -> bool + Send + Sync + 'static) {
        let _ = self.lock_vault.set(Box::new(lock_vault));
    }

    /// Creates the window and its first WebView, shown once loaded unless `background`.
    /// On the window's thread.
    pub fn start(self: &Arc<Self>, background: bool) -> Result<(), Box<dyn std::error::Error>> {
        window::create_window(&self.app, &self.spec)?;
        *self.plan() = Plan::starting(background);
        self.build()?;
        let me = Arc::downgrade(self);
        thread::Builder::new()
            .name("obskure-sweep".into())
            .spawn(move || {
                for round in 1u64.. {
                    thread::sleep(SWEEP);
                    let Some(me) = me.upgrade() else { return };
                    let live = me.plan().live();
                    match live {
                        Some(processes) if round % CHILDREN_EVERY == 0 => processes.sweep(),
                        Some(processes) => processes.sweep_threads(),
                        None => {}
                    }
                }
            })?;
        Ok(())
    }

    /// Locks the vault, then renews the window unless the session did or will.
    pub fn lock(self: &Arc<Self>) {
        let before = self.requests.load(Ordering::SeqCst);
        let reported = self.lock_vault.get().is_some_and(|lock_vault| lock_vault());
        if !reported && self.requests.load(Ordering::SeqCst) == before {
            self.renew();
        }
    }

    /// Replaces the WebView. Returns at once; the work runs on its own thread and on the
    /// window's. A request while one is under way joins it.
    pub fn renew(self: &Arc<Self>) {
        self.requests.fetch_add(1, Ordering::SeqCst);
        let Some(old) = self.plan().renew() else {
            return;
        };
        let me = self.clone();
        let spawned = thread::Builder::new()
            .name("obskure-renew".into())
            .spawn(move || me.replace(old));
        if spawned.is_err() {
            self.plan().renew_failed();
        }
    }

    fn replace(self: Arc<Self>, old: Arc<Processes>) {
        let start = Instant::now();
        let visible = window::is_visible(&self.app);
        if let Some(webview) = self.app.get_webview(window::LABEL) {
            let _ = webview.close();
        }
        let ended = old.end(GRACE);
        report("lock", start, ended);
        if !self.plan().ended(visible) {
            return;
        }
        let me = self.clone();
        let _ = self.app.run_on_main_thread(move || {
            if let Err(e) = me.build() {
                if cfg!(debug_assertions) {
                    eprintln!("window: {e}");
                }
            }
        });
    }

    /// Builds a WebView in the window unless it has one. On the window's thread.
    fn build(self: &Arc<Self>) -> Result<(), Box<dyn std::error::Error>> {
        let processes = Arc::new(Processes::default());
        let Some(generation) = self.plan().begin_build(processes.clone()) else {
            return Ok(());
        };
        let built = self.build_webview(generation, processes);
        if built.is_err() {
            self.plan().build_failed();
        }
        built
    }

    fn build_webview(
        self: &Arc<Self>,
        generation: u64,
        processes: Arc<Processes>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let start = Instant::now();
        let window = self
            .app
            .get_window(window::LABEL)
            .ok_or("the window is gone")?;
        let args = window::browser_args(self.spec.cdp_port);
        let env = environment::create(&self.spec.data_dir, &args, processes)?;
        // Creating it pumps the window's messages, and one of them may have been quit.
        if self.plan().quitting() {
            return Ok(());
        }
        let focused = window::is_foreground(&self.app);
        let on_load = self.clone();
        let on_fail = Arc::downgrade(self);
        window::add_webview(
            &window,
            &self.spec,
            env,
            focused,
            move |webview| on_load.loaded(generation, start, webview),
            move || {
                if let Some(me) = on_fail.upgrade() {
                    me.failed(generation);
                }
            },
        )?;
        Ok(())
    }

    fn loaded(self: &Arc<Self>, generation: u64, start: Instant, webview: Webview) {
        let Some(loaded) = self.plan().loaded(generation) else {
            return;
        };
        // Children WebView2 does not name, and threads started since, before any input.
        if let Some(processes) = loaded.live {
            processes.sweep();
        }
        report("show", start, Ended::default());
        if loaded.renew {
            return self.renew();
        }
        if loaded.show {
            window::show_now(&self.app);
        } else if window::is_foreground(&self.app) {
            let _ = webview.set_focus();
        }
    }

    /// The page's browser or renderer died: the window no longer works and may have
    /// left a dump behind. Lock and start again.
    fn failed(self: &Arc<Self>, generation: u64) {
        if self.plan().is_current(generation) {
            self.lock();
        }
    }

    /// Brings the window forward, building its WebView first when it has none.
    pub fn show(self: &Arc<Self>) {
        let show = self.plan().show();
        match show {
            Some(Show::Now) => window::show_now(&self.app),
            Some(Show::Build) => {
                let me = self.clone();
                let _ = self.app.run_on_main_thread(move || {
                    let _ = me.build();
                });
            }
            Some(Show::WhenLoaded) | None => {}
        }
    }

    /// From now on locks leave the window alone: the app is ending.
    pub fn stop_renewing(&self) {
        self.plan().stop();
    }

    /// For quitting: closes the WebView and ends its processes now, the dying ones too.
    pub fn end_now(&self) {
        let left = self.plan().quit();
        if let Some(webview) = self.app.get_webview(window::LABEL) {
            let _ = webview.close();
        }
        let start = Instant::now();
        for processes in left {
            report("quit", start, processes.end(Duration::ZERO));
        }
    }
}

/// Debug builds print how long locking and showing take.
fn report(what: &str, start: Instant, ended: Ended) {
    if cfg!(debug_assertions) {
        eprintln!(
            "window {what}: {} ms (exited {}, terminated {}, stuck {})",
            start.elapsed().as_millis(),
            ended.exited,
            ended.terminated,
            ended.stuck
        );
    }
}
