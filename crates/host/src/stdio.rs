use std::fs::File;
use std::mem::ManuallyDrop;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{SetHandleInformation, HANDLE, HANDLE_FLAGS, HANDLE_FLAG_INHERIT};
use windows::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows::Win32::System::IO::CancelSynchronousIo;

/// The browser's pipes reach us as inheritable handles. If the app we start inherited them,
/// the browser would not see our stdout close when we exit.
pub fn stop_inheritance() {
    for id in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        if let Some(handle) = std_handle(id) {
            // SAFETY: a live handle of this process. Failure leaves it as it was.
            let _ = unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)) };
        }
    }
}

fn std_handle(id: STD_HANDLE) -> Option<HANDLE> {
    // SAFETY: plain call.
    let handle = unsafe { GetStdHandle(id) }.ok()?;
    (!handle.is_invalid() && !handle.0.is_null()).then_some(handle)
}

/// Unbuffered access to a std handle. `ManuallyDrop` because the handle is not ours to close.
fn std_file(id: STD_HANDLE) -> ManuallyDrop<File> {
    let raw = std_handle(id).map_or(std::ptr::null_mut(), |h| h.0);
    // SAFETY: never dropped, so the handle is only borrowed. A null handle fails every call.
    ManuallyDrop::new(unsafe { File::from_raw_handle(raw) })
}

pub fn stdin() -> ManuallyDrop<File> {
    std_file(STD_INPUT_HANDLE)
}

pub fn stdout() -> ManuallyDrop<File> {
    std_file(STD_OUTPUT_HANDLE)
}

/// Keeps cancelling the blocking read `thread` is stuck in until it ends. A cancel can land
/// between two reads and be lost, hence the loop. False if it did not end within `limit`.
pub fn cancel_until_done<T>(thread: &JoinHandle<T>, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    while !thread.is_finished() {
        if Instant::now() >= deadline {
            return false;
        }
        // SAFETY: the thread handle stays valid while the JoinHandle lives.
        let _ = unsafe { CancelSynchronousIo(HANDLE(thread.as_raw_handle())) };
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}
