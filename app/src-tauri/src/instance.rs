//! One app per Windows session and per data folder. The first instance owns a named
//! mutex and a message-only window; a later one sends that window its wish (show, or
//! stay in the background) and exits.

use std::io;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    FindWindowExW, GetMessageW, GetWindowLongPtrW, GetWindowThreadProcessId, PostMessageW,
    PostQuitMessage, RegisterClassExW, SendMessageTimeoutW, SetWindowLongPtrW, GWLP_USERDATA,
    HWND_MESSAGE, MSG, SMTO_ABORTIFHUNG, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_COPYDATA,
    WM_DESTROY, WNDCLASSEXW,
};

/// What a later instance asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    Show,
    /// Started with `--background`, by the host or at login: only make sure we run.
    Background,
    /// The tray's Quit, for end-to-end tests of debug builds. Others ignore it.
    Quit,
}

impl Wish {
    fn byte(self) -> u8 {
        match self {
            Wish::Background => 0,
            Wish::Show => 1,
            Wish::Quit => 2,
        }
    }

    fn from_byte(b: u8) -> Wish {
        match b {
            1 => Wish::Show,
            2 => Wish::Quit,
            _ => Wish::Background,
        }
    }
}

const TAG: usize = 0x0b5c;

type OnWish = Box<dyn Fn(Wish) + Send>;

/// Held by the first instance for its whole life.
pub struct Instance {
    mutex: HANDLE,
    window: isize,
    thread: Option<thread::JoinHandle<()>>,
}

// SAFETY: the handles are plain kernel and window handles, used from any thread.
unsafe impl Send for Instance {}
unsafe impl Sync for Instance {}

pub enum Claim {
    First(Instance),
    /// Another instance runs and was told.
    Running,
}

fn names(id: &str) -> (HSTRING, HSTRING) {
    (
        HSTRING::from(format!("{id}.mutex")),
        HSTRING::from(format!("{id}.window")),
    )
}

/// Becomes the first instance for `id`, or tells the one that is.
pub fn claim(id: &str, wish: Wish, on_wish: impl Fn(Wish) + Send + 'static) -> io::Result<Claim> {
    let (mutex_name, class) = names(id);
    // SAFETY: a named mutex in this session's namespace, closed when the Instance drops.
    let mutex = unsafe { CreateMutexW(None, true, &mutex_name) }?;
    // SAFETY: reads the error left by CreateMutexW.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        // SAFETY: ours, unused.
        let _ = unsafe { CloseHandle(mutex) };
        tell(&class, wish);
        return Ok(Claim::Running);
    }
    let (tx, rx) = mpsc::channel();
    let callback: OnWish = Box::new(on_wish);
    let thread = thread::Builder::new()
        .name("obskure-instance".into())
        .spawn(move || listen(class, callback, tx))?;
    let window = rx
        .recv()
        .map_err(|_| io::Error::other("instance thread ended"))??;
    Ok(Claim::First(Instance {
        mutex,
        window,
        thread: Some(thread),
    }))
}

/// Finds the first instance's window, waiting a moment in case it is still starting.
fn tell(class: &HSTRING, wish: Wish) {
    for _ in 0..40 {
        // SAFETY: looks up a message-only window by class name.
        if let Ok(hwnd) = unsafe { FindWindowExW(Some(HWND_MESSAGE), None, class, PCWSTR::null()) }
        {
            send(hwnd, wish);
            return;
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn send(hwnd: HWND, wish: Wish) {
    let mut pid = 0u32;
    // SAFETY: a window handle just found; `pid` receives its owner.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid != 0 && wish == Wish::Show {
        // Only the foreground process may hand the right to come forward to another.
        // SAFETY: no pointers.
        let _ = unsafe { AllowSetForegroundWindow(pid) };
    }
    let byte = [wish.byte()];
    let data = COPYDATASTRUCT {
        dwData: TAG,
        cbData: 1,
        lpData: byte.as_ptr() as *mut _,
    };
    // SAFETY: `data` and `byte` outlive the synchronous send.
    unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(std::ptr::from_ref(&data) as isize),
            SMTO_ABORTIFHUNG,
            5_000,
            None,
        )
    };
}

fn listen(class: HSTRING, callback: OnWish, ready: mpsc::Sender<io::Result<isize>>) {
    // SAFETY: registers a class whose procedure is `proc`, then a message-only window of
    // it; the boxed callback is freed on WM_DESTROY.
    let hwnd = unsafe {
        let instance = match GetModuleHandleW(None) {
            Ok(m) => m,
            Err(e) => {
                let _ = ready.send(Err(e.into()));
                return;
            }
        };
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            &class,
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance.into()),
            None,
        ) {
            Ok(hwnd) => hwnd,
            Err(e) => {
                let _ = ready.send(Err(e.into()));
                return;
            }
        }
    };
    let boxed: *mut OnWish = Box::into_raw(Box::new(callback));
    // SAFETY: our window; the pointer is read back in `proc`.
    unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, boxed as isize) };
    let _ = ready.send(Ok(hwnd.0 as isize));
    let mut msg = MSG::default();
    // SAFETY: a message loop for the window created on this thread.
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: GWLP_USERDATA holds the callback set in `listen`; WM_COPYDATA's lparam is a
    // COPYDATASTRUCT valid for the duration of the message.
    unsafe {
        let data = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut OnWish;
        match msg {
            WM_COPYDATA => {
                let copy = &*(lparam.0 as *const COPYDATASTRUCT);
                if copy.dwData == TAG && copy.cbData == 1 && !data.is_null() {
                    (*data)(Wish::from_byte(*(copy.lpData as *const u8)));
                }
                LRESULT(1)
            }
            WM_CLOSE => {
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

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: our window and mutex.
        unsafe {
            let _ = PostMessageW(Some(HWND(self.window as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        // SAFETY: owned since `claim`.
        let _ = unsafe { CloseHandle(self.mutex) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_claim_reaches_the_first() {
        let mut b = [0u8; 6];
        getrandom::fill(&mut b).unwrap();
        let id = format!("obskure-test-instance-{}", crate::device::hex(&b));
        let (tx, rx) = mpsc::channel();
        let first = match claim(&id, Wish::Show, move |w| tx.send(w).unwrap()).unwrap() {
            Claim::First(i) => i,
            Claim::Running => panic!("nothing else holds this id"),
        };
        assert!(matches!(
            claim(&id, Wish::Background, |_| {}).unwrap(),
            Claim::Running
        ));
        assert!(matches!(
            claim(&id, Wish::Show, |_| {}).unwrap(),
            Claim::Running
        ));
        assert!(matches!(
            claim(&id, Wish::Quit, |_| {}).unwrap(),
            Claim::Running
        ));
        let wait = Duration::from_secs(5);
        assert_eq!(rx.recv_timeout(wait).unwrap(), Wish::Background);
        assert_eq!(rx.recv_timeout(wait).unwrap(), Wish::Show);
        assert_eq!(rx.recv_timeout(wait).unwrap(), Wish::Quit);
        drop(first);
        let again = claim(&id, Wish::Show, |_| {}).unwrap();
        assert!(
            matches!(again, Claim::First(_)),
            "free once the first is gone"
        );
    }
}
