//! The one window: frameless, hidden until its page has loaded, and a WebView that
//! can reach nothing but the app.

use std::path::PathBuf;
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::window::Color;
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

pub const LABEL: &str = "main";
const BACKGROUND: Color = Color(0x12, 0x10, 0x16, 0xff);

/// wry's defaults, which setting our own arguments replaces: no mini menu, no PDF
/// viewer UI, no SmartScreen.
const WRY_DEFAULTS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection";
/// Every request the browser would send goes to an address nothing can listen on.
/// `<-loopback>` drops Chromium's implicit loopback bypass, so localhost gets no
/// exception. The app origin and IPC are answered inside WebView2 and never reach it.
pub const DEAD_PROXY: &str = "--proxy-server=http://0.0.0.0:1 --proxy-bypass-list=<-loopback>";

pub struct Options {
    pub data_dir: PathBuf,
    pub background: bool,
    pub capture_protected: bool,
    pub cdp_port: Option<u16>,
    pub offscreen: bool,
}

/// The DevTools port exists for test runs only. Release builds leave the switch out of
/// the binary altogether, so no input can reach it.
pub fn browser_args(cdp_port: Option<u16>) -> String {
    #[allow(unused_mut)]
    let mut args = format!("{WRY_DEFAULTS} {DEAD_PROXY}");
    #[cfg(debug_assertions)]
    if let Some(port) = cdp_port {
        args.push_str(&format!(" --remote-debugging-port={port}"));
    }
    #[cfg(not(debug_assertions))]
    let _ = cdp_port;
    args
}

/// The origin the app is served from: the embedded assets, or the dev server when the
/// build has no custom protocol.
pub fn app_origin(app: &AppHandle) -> Option<Url> {
    if tauri::is_dev() {
        return app.config().build.dev_url.clone();
    }
    Url::parse("http://tauri.localhost/").ok()
}

/// Only the app's own pages, never another site, file or scheme.
pub fn allowed(origin: &Url, url: &Url) -> bool {
    url.scheme() == origin.scheme()
        && url.host_str() == origin.host_str()
        && url.port_or_known_default() == origin.port_or_known_default()
}

pub fn create(app: &AppHandle, options: Options) -> tauri::Result<WebviewWindow> {
    let origin = app_origin(app);
    let background = options.background;
    let offscreen = options.offscreen;
    let mut builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        .title("Obskure")
        .inner_size(1080.0, 720.0)
        .min_inner_size(820.0, 560.0)
        .decorations(false)
        .background_color(BACKGROUND)
        .visible(false)
        .incognito(true)
        .devtools(false)
        .browser_accelerator_keys(false)
        .general_autofill_enabled(false)
        .content_protected(options.capture_protected)
        .data_directory(options.data_dir)
        .additional_browser_args(&browser_args(options.cdp_port))
        .on_navigation(move |url| origin.as_ref().is_some_and(|o| allowed(o, url)))
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_download(|_, _| false)
        .on_page_load(move |window, payload| {
            if payload.event() == PageLoadEvent::Finished && !background {
                show(window.app_handle());
            }
        });
    builder = if offscreen {
        builder
            .position(-20_000.0, -20_000.0)
            .focused(false)
            .skip_taskbar(true)
    } else {
        builder.center()
    };
    let window = builder.build()?;
    let _ = window.with_webview(|webview| lock_down(&webview.controller()));
    Ok(window)
}

/// Settings Tauri does not expose.
fn lock_down(controller: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings4;
    use windows_core_wv::Interface;
    // SAFETY: COM calls on the live controller, on the thread that owns it.
    unsafe {
        let Ok(settings) = controller.CoreWebView2().and_then(|w| w.Settings()) else {
            return;
        };
        let _ = settings.SetAreDefaultContextMenusEnabled(false);
        let _ = settings.SetAreHostObjectsAllowed(false);
        if let Ok(settings4) = settings.cast::<ICoreWebView2Settings4>() {
            let _ = settings4.SetIsPasswordAutosaveEnabled(false);
        }
    }
}

/// Brings the window forward. Out of sight in off-screen test runs, and never focused
/// there, so a test never takes the keyboard from the person at the computer.
pub fn show(app: &AppHandle) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    let offscreen = window.outer_position().is_ok_and(|p| p.x <= -10_000);
    if offscreen {
        if let Ok(hwnd) = window.hwnd() {
            use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOWNOACTIVATE};
            // SAFETY: our own top-level window.
            let _ =
                unsafe { ShowWindow(windows::Win32::Foundation::HWND(hwnd.0), SW_SHOWNOACTIVATE) };
        }
        return;
    }
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

pub fn hide(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.hide();
    }
}

/// The raw window handle, to own dialogs.
pub fn hwnd(app: &AppHandle) -> isize {
    app.get_webview_window(LABEL)
        .and_then(|w| w.hwnd().ok())
        .map_or(0, |h| h.0 as isize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_app_origin_is_allowed() {
        let origin = Url::parse("http://tauri.localhost/").unwrap();
        let ok = |u: &str| allowed(&origin, &Url::parse(u).unwrap());
        assert!(ok("http://tauri.localhost/index.html"));
        assert!(ok("http://tauri.localhost/assets/x.js?y#z"));
        for bad in [
            "https://tauri.localhost/",
            "http://tauri.localhost:8080/",
            "http://evil.localhost/",
            "http://tauri.localhost.evil.com/",
            "file:///C:/Windows/win.ini",
            "about:blank",
            "data:text/html,hi",
            "http://ipc.localhost/plugin",
        ] {
            assert!(!ok(bad), "{bad}");
        }
    }

    #[test]
    fn browser_args_keep_defaults_and_the_dead_proxy() {
        let args = browser_args(None);
        assert!(args.starts_with(WRY_DEFAULTS));
        assert!(args.contains("--proxy-server=http://0.0.0.0:1"));
        assert!(args.contains("--proxy-bypass-list=<-loopback>"));
        assert!(!args.contains("remote-debugging"));
        assert!(browser_args(Some(9333)).ends_with("--remote-debugging-port=9333"));
    }
}
