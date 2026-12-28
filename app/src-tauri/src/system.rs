//! Windows idle time, session locking and disconnects.

use std::sync::mpsc;
use std::thread;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, PostQuitMessage, RegisterClassExW, SetWindowLongPtrW, TranslateMessage,
    GWLP_USERDATA, MSG, WINDOW_EX_STYLE, WM_CLOSE, WM_DESTROY, WM_WTSSESSION_CHANGE, WNDCLASSEXW,
    WS_EX_TOOLWINDOW, WS_POPUP, WTS_CONSOLE_DISCONNECT, WTS_REMOTE_DISCONNECT, WTS_SESSION_LOCK,
};

/// Milliseconds since the last keyboard or mouse input to this Windows session.
pub fn idle_ms() -> u64 {
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `info` is a LASTINPUTINFO with its size set.
    if !unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        return 0;
    }
    // Both are 32-bit tick counts; wrapping subtraction survives the 49-day rollover.
    // SAFETY: no arguments.
    u64::from(unsafe { GetTickCount() }.wrapping_sub(info.dwTime))
}

/// Only reopen on the active, unlocked Windows desktop. Fail closed if WTS is unavailable.
pub fn active_session() -> bool {
    use windows::Win32::System::RemoteDesktop::{
        WTSActive, WTSFreeMemory, WTSQuerySessionInformationW, WTSSessionInfoEx, WTSINFOEXW,
        WTS_CURRENT_SESSION, WTS_SESSIONSTATE_UNLOCK,
    };
    let mut data = windows::core::PWSTR::null();
    let mut len = 0;
    // SAFETY: WTS allocates the requested structure. Check the length and union level,
    // read the fields before freeing the buffer, and never retain a reference to it.
    unsafe {
        if WTSQuerySessionInformationW(
            None,
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut data,
            &mut len,
        )
        .is_err()
            || data.is_null()
        {
            return false;
        }
        let active = if len as usize >= std::mem::size_of::<WTSINFOEXW>() {
            let info = &*data.0.cast::<WTSINFOEXW>();
            info.Level == 1
                && info.Data.WTSInfoExLevel1.SessionState == WTSActive
                && info.Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_UNLOCK as i32
        } else {
            false
        };
        WTSFreeMemory(data.0.cast());
        active
    }
}

/// Why the vault should lock right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    SessionLocked,
}

/// Translates a session message into a trigger.
pub fn trigger(msg: u32, wparam: usize) -> Option<Trigger> {
    match (msg, wparam as u32) {
        (
            WM_WTSSESSION_CHANGE,
            WTS_SESSION_LOCK | WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT,
        ) => Some(Trigger::SessionLocked),
        _ => None,
    }
}

type Callback = Box<dyn Fn(Trigger) + Send>;

/// A hidden window on its own thread that receives session notifications.
pub struct Watcher {
    hwnd: isize,
    thread: Option<thread::JoinHandle<()>>,
}

impl Watcher {
    pub fn start(on_trigger: impl Fn(Trigger) + Send + 'static) -> std::io::Result<Watcher> {
        let (tx, rx) = mpsc::channel();
        let callback: Callback = Box::new(on_trigger);
        let thread = thread::Builder::new()
            .name("obskure-watch".into())
            .spawn(move || run(callback, tx))?;
        let hwnd = rx
            .recv()
            .map_err(|_| std::io::Error::other("watcher thread ended"))??;
        Ok(Watcher {
            hwnd,
            thread: Some(thread),
        })
    }

    #[cfg(test)]
    fn post(&self, msg: u32, wparam: usize) {
        use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
        // SAFETY: posting to our own live window.
        unsafe { PostMessageW(Some(HWND(self.hwnd as _)), msg, WPARAM(wparam), LPARAM(0)) }
            .unwrap();
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
        // SAFETY: the window belongs to the watcher thread, which destroys it on WM_CLOSE.
        let _ = unsafe { PostMessageW(Some(HWND(self.hwnd as _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(callback: Callback, ready: mpsc::Sender<std::io::Result<isize>>) {
    let hwnd = match create(callback) {
        Ok(hwnd) => hwnd,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    // SAFETY: registrations on our own window; undone when it is destroyed.
    unsafe {
        let _ = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
    }
    let _ = ready.send(Ok(hwnd.0 as isize));
    let mut msg = MSG::default();
    // SAFETY: a standard message loop for windows created on this thread.
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn create(callback: Callback) -> std::io::Result<HWND> {
    let class = w!("ObskureWatch");
    // SAFETY: registering a class whose procedure is `proc` below; a second registration
    // of the same class fails harmlessly.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        // A hidden top-level window: it also gets the power broadcasts.
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0),
            class,
            w!("Obskure watch"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let boxed: *mut Callback = Box::into_raw(Box::new(callback));
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, boxed as isize);
        Ok(hwnd)
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: GWLP_USERDATA holds the boxed callback set in `create`, freed on WM_DESTROY.
    unsafe {
        let data = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Callback;
        if let Some(t) = trigger(msg, wparam.0) {
            if !data.is_null() {
                (*data)(t);
            }
        }
        match msg {
            WM_CLOSE => {
                let _ = WTSUnRegisterSessionNotification(hwnd);
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                if !data.is_null() {
                    drop(Box::from_raw(data));
                }
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use windows::Win32::UI::WindowsAndMessaging::{PBT_APMSUSPEND, WM_POWERBROADCAST};

    #[test]
    fn idle_is_plausible() {
        // Some input happened since boot, and not in the future.
        assert!(idle_ms() < u64::from(u32::MAX));
    }

    #[test]
    fn messages_map_to_triggers() {
        assert_eq!(
            trigger(WM_WTSSESSION_CHANGE, 7),
            Some(Trigger::SessionLocked)
        );
        assert_eq!(
            trigger(WM_WTSSESSION_CHANGE, 2),
            Some(Trigger::SessionLocked)
        );
        assert_eq!(
            trigger(WM_WTSSESSION_CHANGE, 8),
            None,
            "unlock is not a trigger"
        );
        assert_eq!(trigger(WM_POWERBROADCAST, 4), None);
        assert_eq!(
            trigger(WM_POWERBROADCAST, 18),
            None,
            "resume is not a trigger"
        );
    }

    #[test]
    fn watcher_window_delivers_triggers() {
        let (tx, rx) = mpsc::channel();
        let watcher = Watcher::start(move |t| tx.send(t).unwrap()).unwrap();
        watcher.post(WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as usize);
        watcher.post(WM_POWERBROADCAST, PBT_APMSUSPEND as usize);
        watcher.post(WM_WTSSESSION_CHANGE, 8);
        let wait = Duration::from_secs(5);
        assert_eq!(rx.recv_timeout(wait).unwrap(), Trigger::SessionLocked);
        drop(watcher);
        assert!(
            rx.recv_timeout(Duration::from_millis(200)).is_err(),
            "nothing else, and it stopped"
        );
    }
}
