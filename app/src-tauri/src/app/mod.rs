//! The desktop app: hardening, one instance, the Tauri app and its window.

mod commands;
mod environment;
mod glue;
pub mod recycle;
mod setup;
mod state;
pub mod tray;
pub mod window;

use crate::harden::{self, Refusal};
use crate::instance::{self, Claim, Wish};
use crate::paths::{Overrides, Paths};
use recycle::Recycler;
use state::App;
use std::sync::{Arc, OnceLock};
use tauri::{AppHandle, Manager, RunEvent, WindowEvent};

/// Started at login or by the host: no window until asked.
pub const BACKGROUND: &str = "--background";
/// Debug builds under test (`OBSKURE_TEST_DIR`) have no tray: a later launch with this
/// argument quits the running copy as the tray's Quit would.
const QUIT: &str = "--quit";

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
    let under_test = !release && overrides.test_dir.is_some();
    let handle: Arc<OnceLock<AppHandle>> = Arc::default();
    let wish = if under_test && std::env::args().any(|a| a == QUIT) {
        Wish::Quit
    } else if background {
        Wish::Background
    } else {
        Wish::Show
    };
    let on_wish = {
        let handle = handle.clone();
        move |wish| match (wish, handle.get()) {
            (Wish::Show, Some(app)) => window::show(app),
            (Wish::Quit, Some(app)) if under_test => {
                let main = app.clone();
                let _ = app.run_on_main_thread(move || quit(&main, Farewell::ForGood));
            }
            _ => {}
        }
    };
    let instance = match instance::claim(&paths.instance, wish, on_wish) {
        // Nothing to quit.
        Ok(Claim::First(_)) if wish == Wish::Quit => return,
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
            commands::generated::list_generated,
            commands::generated::reveal_generated,
            commands::generated::copy_generated,
            commands::generated::clear_generated,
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
            commands::phone::link_phone,
            commands::phone::unlink_phone,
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
            end(app, Farewell::Exit);
        }
    });
    drop(instance);
}

/// How the app ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Farewell {
    /// The owner quit: the extension is told to leave the app alone.
    ForGood,
    /// An update restarts the app: the extension should come back to it.
    Restart,
    /// Ending for another reason, quietly.
    Exit,
}

impl Farewell {
    /// Only the owner quitting sends the extension away; after an update it reconnects.
    pub fn tells_extension(self) -> bool {
        self == Farewell::ForGood
    }
}

/// Locks, ends the WebView, cleans up and ends the process.
pub fn quit(app: &AppHandle, farewell: Farewell) {
    end(app, farewell);
    app.exit(0);
}

/// The vault first, then the window, then the extension. Safe to run twice.
fn end(app: &AppHandle, farewell: Farewell) {
    let recycler = app.try_state::<Arc<Recycler>>();
    if let Some(recycler) = &recycler {
        recycler.stop_renewing();
    }
    let state = app.try_state::<Arc<App>>();
    if let Some(state) = &state {
        state.session.pause();
    }
    if let Some(recycler) = &recycler {
        recycler.end_now();
    }
    if let Some(state) = &state {
        if farewell.tells_extension() {
            state.bridge.quit();
        }
        state.shut_down();
    }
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

#[cfg(test)]
mod tests {
    use super::Farewell;

    #[test]
    fn only_quitting_for_good_sends_the_extension_away() {
        assert!(Farewell::ForGood.tells_extension());
        assert!(
            !Farewell::Restart.tells_extension(),
            "an update restarts: it comes back"
        );
        assert!(!Farewell::Exit.tells_extension());
    }
}
