//! The WebView2 environment, made here rather than by wry so that we hear of every process
//! it starts from the very first: each gets the app's DACLs as it appears, before the page
//! that will take input has even loaded.
//!
//! No crash report leaves the computer, and none is written: the crash handler's database
//! is a file, so the handler gives up and no dump of a renderer can exist.

use crate::harden::Processes;
use std::io;
use std::path::Path;
use std::sync::Arc;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2Environment,
    ICoreWebView2Environment8, ICoreWebView2EnvironmentOptions, COREWEBVIEW2_PROCESS_FAILED_KIND,
    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE,
};
use webview2_com::{
    CoreWebView2EnvironmentOptions, CreateCoreWebView2EnvironmentCompletedHandler,
    ProcessFailedEventHandler, ProcessInfosChangedEventHandler,
};
use windows_core_wv::{Interface, HSTRING, PCWSTR};

/// WebView2 keeps its profile in this folder of the data directory.
const PROFILE: &str = "EBWebView";
const CRASH_DATABASE: &str = "Crashpad";

/// Makes the crash handler's database a file. A folder left by an older run, and any dump
/// in it, goes first.
pub fn block_crash_reports(data_dir: &Path) -> io::Result<()> {
    let profile = data_dir.join(PROFILE);
    let database = profile.join(CRASH_DATABASE);
    if database.is_dir() {
        std::fs::remove_dir_all(&database)?;
    }
    if !database.is_file() {
        std::fs::create_dir_all(&profile)?;
        std::fs::write(&database, b"")?;
    }
    Ok(())
}

/// Creates the environment and starts protecting its processes. Runs on the window's
/// thread, which it pumps while WebView2 starts.
pub fn create(
    data_dir: &Path,
    browser_args: &str,
    processes: Arc<Processes>,
) -> webview2_com::Result<ICoreWebView2Environment> {
    let _ = block_crash_reports(data_dir);
    let options = CoreWebView2EnvironmentOptions::default();
    // SAFETY: setters on an options object we own.
    unsafe {
        options.set_additional_browser_arguments(browser_args.to_owned());
        options.set_are_browser_extensions_enabled(false);
        // No other program may start a WebView in our browser process.
        options.set_exclusive_user_data_folder_access(true);
        // Crash data stays on this computer instead of going to Microsoft.
        options.set_is_custom_crash_reporting_enabled(true);
    }
    let options = ICoreWebView2EnvironmentOptions::from(options);
    let folder = HSTRING::from(data_dir.as_os_str());
    let (tx, rx) = std::sync::mpsc::channel();
    // SAFETY: the strings and options outlive the call; the handler owns its sender.
    unsafe {
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &folder,
            &options,
            &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, env| {
                let _ = tx.send(result.and_then(|()| {
                    env.ok_or_else(|| windows_core_wv::Error::from(windows_core_wv::HRESULT(-1)))
                }));
                Ok(())
            })),
        )?;
    }
    let env = webview2_com::wait_with_pump(rx)??;
    watch_processes(&env, processes)?;
    Ok(env)
}

/// Protects every process the environment has now and each one it starts later.
fn watch_processes(
    env: &ICoreWebView2Environment,
    processes: Arc<Processes>,
) -> windows_core_wv::Result<()> {
    let env8 = env.cast::<ICoreWebView2Environment8>()?;
    protect_all(&env8, &processes);
    let handler = ProcessInfosChangedEventHandler::create(Box::new(move |sender, _| {
        // The sender, not a captured environment: holding one would keep it alive.
        if let Some(env8) = sender.and_then(|e| e.cast::<ICoreWebView2Environment8>().ok()) {
            protect_all(&env8, &processes);
        }
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: a live environment; the handler is reference counted by it.
    unsafe { env8.add_ProcessInfosChanged(&handler, &mut token) }
}

/// Cheap enough for the window's thread: no snapshot of the system, only the processes
/// WebView2 names. Their children and later threads are left to `Processes::sweep`.
fn protect_all(env: &ICoreWebView2Environment8, processes: &Processes) {
    for pid in process_ids(env) {
        let _ = processes.protect(pid);
    }
}

fn process_ids(env: &ICoreWebView2Environment8) -> Vec<u32> {
    let mut ids = Vec::new();
    // SAFETY: COM calls on live objects; out pointers point at locals.
    unsafe {
        let Ok(infos) = env.GetProcessInfos() else {
            return ids;
        };
        let mut count = 0u32;
        if infos.Count(&mut count).is_err() {
            return ids;
        }
        for i in 0..count {
            let mut pid = 0i32;
            if let Ok(info) = infos.GetValueAtIndex(i) {
                if info.ProcessId(&mut pid).is_ok() && pid > 0 {
                    ids.push(pid as u32);
                }
            }
        }
    }
    ids
}

/// The failures after which the window cannot be trusted to work: the browser or the
/// page's renderer is gone or stuck.
pub fn is_fatal(kind: COREWEBVIEW2_PROCESS_FAILED_KIND) -> bool {
    [
        COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE,
    ]
    .contains(&kind)
}

/// Calls `on_fatal` when the page's browser or renderer process fails.
pub fn watch_failures(webview: &ICoreWebView2, on_fatal: impl Fn() + 'static) {
    let handler = ProcessFailedEventHandler::create(Box::new(move |_, args| {
        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
        if let Some(args) = args {
            // SAFETY: a live event argument; `kind` is a local.
            let _ = unsafe { args.ProcessFailedKind(&mut kind) };
            if is_fatal(kind) {
                on_fatal();
            }
        }
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: a live webview; the handler is reference counted by it.
    let _ = unsafe { webview.add_ProcessFailed(&handler, &mut token) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_UTILITY_PROCESS_EXITED,
    };

    #[test]
    fn the_crash_database_becomes_a_file() {
        let dir = std::env::temp_dir().join(format!("obskure-crashdb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let reports = dir.join(PROFILE).join(CRASH_DATABASE).join("reports");
        std::fs::create_dir_all(&reports).unwrap();
        std::fs::write(reports.join("old.dmp"), b"secret").unwrap();
        block_crash_reports(&dir).unwrap();
        let database = dir.join(PROFILE).join(CRASH_DATABASE);
        assert!(database.is_file(), "a file where the folder was");
        assert!(!reports.exists(), "old dumps are gone");
        block_crash_reports(&dir).unwrap();
        assert!(database.is_file(), "again is fine");
        let fresh = dir.join("fresh");
        block_crash_reports(&fresh).unwrap();
        assert!(fresh.join(PROFILE).join(CRASH_DATABASE).is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_page_failures_are_fatal() {
        assert!(is_fatal(
            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
        ));
        assert!(is_fatal(
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
        ));
        assert!(!is_fatal(
            COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED
        ));
        assert!(!is_fatal(
            COREWEBVIEW2_PROCESS_FAILED_KIND_UTILITY_PROCESS_EXITED
        ));
    }
}
