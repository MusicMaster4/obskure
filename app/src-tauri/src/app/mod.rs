//! The desktop app: hardening, one instance, the Tauri app and its window.

mod commands;
mod glue;
mod setup;
mod state;
pub mod tray;
pub mod window;

use crate::harden::{self, Refusal};
use crate::instance::{self, Claim, Wish};
use crate::paths::{Overrides, Paths};
use state::App;
use std::sync::{Arc, OnceLock};
use tauri::{AppHandle, Manager, RunEvent, WindowEvent};

/// Started at login or by the host: no window until asked.
pub const BACKGROUND: &str = "--background";

pub fn run() {
    let release = !cfg!(debug_assertions);
    if let Err(refusal) = harden::early(release) {
        return refuse(refusal);
    }
    let overrides = Overrides::from_env(!release);
    let Ok(paths) = Paths::resolve(!release, &overrides) else {
        return message("Obskure cannot find its data folder.");
    };
    let background = std::env::args().any(|a| a == BACKGROUND);
    let handle: Arc<OnceLock<AppHandle>> = Arc::default();
    let wish = if background {
        Wish::Background
    } else {
        Wish::Show
    };
    let on_wish = {
        let handle = handle.clone();
        move |wish| {
            if let (Wish::Show, Some(app)) = (wish, handle.get()) {
                window::show(app);
            }
        }
    };
    let instance = match instance::claim(&paths.instance, wish, on_wish) {
        Ok(Claim::First(instance)) => instance,
        Ok(Claim::Running) => return,
        Err(_) => return message("Obskure could not start."),
    };
    let built = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            commands::vault::get_state,
            commands::vault::strength,
            commands::vault::setup_begin,
            commands::vault::setup_confirm,
            commands::vault::setup_finish,
            commands::vault::setup_cancel,
            commands::vault::pick_vault,
            commands::vault::recover_begin,
            commands::vault::recover_confirm,
            commands::vault::unlock,
            commands::vault::verify_code,
            commands::vault::lock,
            commands::vault::confirm_code,
            commands::items::list_items,
            commands::items::reveal,
            commands::items::reveal_history,
            commands::items::otp,
            commands::items::copy,
            commands::items::copy_text,
            commands::items::save_item,
            commands::items::delete_item,
            commands::items::restore_item,
            commands::items::purge_item,
            commands::items::open_site,
            commands::items::generate,
            commands::items::health,
            commands::files::import_pick,
            commands::files::import_commit,
            commands::files::export_backup,
            commands::settings::get_settings,
            commands::settings::set_settings,
            commands::account::change_master,
            commands::account::reset_authenticator_begin,
            commands::account::reset_authenticator_confirm,
            commands::account::new_recovery_key,
            commands::account::print_recovery_key,
            commands::browser::browser_status,
            commands::browser::open_extensions_page,
            commands::browser::open_extension_folder,
            commands::browser::copy_extension_path,
            commands::browser::answer_pairing,
            commands::browser::forget_browser,
            commands::update::update_status,
            commands::update::update_check,
            commands::update::update_install,
        ])
        .setup(move |app| {
            let options = setup::Options {
                paths,
                overrides,
                background,
                release,
            };
            setup::init(app.handle(), options)?;
            let _ = handle.set(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps the app in the tray.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!());
    let app = match built {
        Ok(app) => app,
        Err(_) => return message("Obskure could not start its window."),
    };
    app.run(move |app, event| {
        if let RunEvent::Exit = event {
            if let Some(state) = app.try_state::<Arc<App>>() {
                state.shut_down();
            }
        }
    });
    drop(instance);
}

/// Locks, cleans up and ends the process.
pub fn quit(app: &AppHandle) {
    if let Some(state) = app.try_state::<Arc<App>>() {
        state.shut_down();
    }
    app.exit(0);
}

fn refuse(refusal: Refusal) {
    match refusal {
        Refusal::WebViewPolicy => message(
            "A WebView2 policy on this computer adds browser arguments to Obskure. It will not start until the policy is removed.",
        ),
    }
}

fn message(text: &str) {
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    // SAFETY: two NUL-terminated strings that outlive the call.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            &HSTRING::from("Obskure"),
            MB_OK | MB_ICONERROR,
        )
    };
}
