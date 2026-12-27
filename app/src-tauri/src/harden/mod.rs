//! Process hardening from `docs/ARCHITECTURE.md`, applied first thing in `main`.
//!
//! Debug builds skip the environment cleanup (so the WebView can be driven over CDP in
//! tests), the HKCU host cleanup (developers register a debug host there) and the error
//! reporting exclusion (a value under HKCU). Capture exclusion and the WebView2 processes
//! live with the window.

mod crash;
mod dacl;
mod env;
mod hosts;
mod mitigate;
mod webview;
mod wipe;

pub use crash::{exclude_from_reports, CRASHED};
pub use dacl::{
    protect_process, protect_process_handle, protect_threads, protect_threads_of, PROCESS_DENIED,
    THREAD_DENIED,
};
pub use env::{clear_webview_env, policy_adds_args, POLICY_KEY};
pub use hosts::{remove_user_hosts, BROWSER_KEYS};
pub use mitigate::{limit_dll_search, set_mitigations};
pub use webview::{Ended, Processes};
pub use wipe::Wiping;

/// Why the app refuses to start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// A WebView2 policy key adds browser arguments for this program.
    WebViewPolicy,
}

/// Everything that must happen before any secret exists or any thread starts.
pub fn early(release: bool) -> Result<(), Refusal> {
    crash::guard();
    if release {
        clear_webview_env();
    }
    // Hardening that fails leaves the app as safe as an ordinary program: keep going.
    let _ = limit_dll_search();
    let _ = set_mitigations();
    let _ = protect_process();
    protect_threads();
    let exe = std::env::current_exe().ok();
    let name = exe
        .as_deref()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "obskure.exe".into());
    if policy_adds_args(&name) {
        return Err(Refusal::WebViewPolicy);
    }
    if release {
        remove_user_hosts(r"Software");
        let _ = exclude_from_reports(&name);
    }
    Ok(())
}
