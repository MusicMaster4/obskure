//! The tray icon: a full moon while the vault is open, a new one while it is closed.
//! Left click opens the window; the menu opens, locks or quits.

use std::sync::atomic::{AtomicU8, Ordering};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::AppHandle;

pub const ID: &str = "main";

const LOCKED: [&[u8]; 4] = [
    include_bytes!("../../icons/tray-locked-16.png"),
    include_bytes!("../../icons/tray-locked-20.png"),
    include_bytes!("../../icons/tray-locked-24.png"),
    include_bytes!("../../icons/tray-locked-32.png"),
];
const UNLOCKED: [&[u8]; 4] = [
    include_bytes!("../../icons/tray-unlocked-16.png"),
    include_bytes!("../../icons/tray-unlocked-20.png"),
    include_bytes!("../../icons/tray-unlocked-24.png"),
    include_bytes!("../../icons/tray-unlocked-32.png"),
];

/// Which of the 16, 20, 24 and 32 pixel icons suits a screen at `dpi`.
pub fn size_index(dpi: u32) -> usize {
    match dpi * 16 / 96 {
        0..=17 => 0,
        18..=21 => 1,
        22..=27 => 2,
        _ => 3,
    }
}

fn system_dpi() -> u32 {
    // SAFETY: no arguments.
    match unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() } {
        0 => 96,
        dpi => dpi,
    }
}

fn icon(unlocked: bool) -> Option<Image<'static>> {
    let set = if unlocked { UNLOCKED } else { LOCKED };
    Image::from_bytes(set[size_index(system_dpi())]).ok()
}

/// What the menu and clicks ask the app to do.
pub trait TrayActions: Send + Sync + 'static {
    fn open(&self, app: &AppHandle);
    fn lock(&self, app: &AppHandle);
    fn quit(&self, app: &AppHandle);
}

pub fn create(app: &AppHandle, actions: impl TrayActions) -> tauri::Result<TrayIcon> {
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "open", "Open", true, None::<&str>)?,
            &MenuItem::with_id(app, "lock", "Lock now", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?,
        ],
    )?;
    let actions = std::sync::Arc::new(actions);
    let on_menu = actions.clone();
    let mut builder = TrayIconBuilder::with_id(ID)
        .tooltip("Obskure")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "open" => on_menu.open(app),
            "lock" => on_menu.lock(app),
            "quit" => on_menu.quit(app),
            _ => {}
        })
        .on_tray_icon_event(move |tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                actions.open(tray.app_handle());
            }
        });
    if let Some(image) = icon(false) {
        builder = builder.icon(image);
    }
    builder.build(app)
}

/// 0 unknown, 1 locked, 2 unlocked: only real changes reach the shell.
static SHOWN: AtomicU8 = AtomicU8::new(0);

pub fn set_unlocked(app: &AppHandle, unlocked: bool) {
    let want = if unlocked { 2 } else { 1 };
    if SHOWN.swap(want, Ordering::SeqCst) == want {
        return;
    }
    if let Some(tray) = app.tray_by_id(ID) {
        let _ = tray.set_icon(icon(unlocked));
        let _ = tray.set_tooltip(Some(if unlocked {
            "Obskure"
        } else {
            "Obskure, locked"
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_sizes_follow_dpi() {
        assert_eq!(size_index(96), 0);
        assert_eq!(size_index(120), 1);
        assert_eq!(size_index(144), 2);
        assert_eq!(
            size_index(168),
            3,
            "28 px wanted, the larger icon scales down"
        );
        assert_eq!(size_index(192), 3);
        assert_eq!(size_index(288), 3);
        for set in [LOCKED, UNLOCKED] {
            for (bytes, px) in set.iter().zip([16u32, 20, 24, 32]) {
                let image = Image::from_bytes(bytes).unwrap();
                assert_eq!((image.width(), image.height()), (px, px));
            }
        }
    }
}
