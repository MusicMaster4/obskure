use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_IO_PENDING, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject, INFINITE,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

/// A manual-reset event.
pub(crate) struct Event(OwnedHandle);

impl Event {
    pub fn new() -> io::Result<Self> {
        // SAFETY: plain call; the returned handle is owned from here on.
        let handle = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }?;
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(handle.0) }))
    }

    pub fn raw(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }

    pub fn set(&self) {
        // SAFETY: the handle is a live event. Failure is impossible for a valid handle.
        let _ = unsafe { SetEvent(self.raw()) };
    }

    pub fn is_set(&self) -> bool {
        // SAFETY: the handle is a live event.
        unsafe { WaitForSingleObject(self.raw(), 0) == WAIT_OBJECT_0 }
    }
}

/// Starts one overlapped operation on `file` and returns only once it is over.
///
/// If `stop` fires first the operation is cancelled, and still waited for, because the
/// `OVERLAPPED` and the caller's buffer must outlive it.
pub(crate) fn overlapped(
    file: HANDLE,
    event: &Event,
    stop: &Event,
    start: impl FnOnce(*mut OVERLAPPED) -> windows::core::Result<()>,
) -> io::Result<u32> {
    let mut ov = OVERLAPPED {
        hEvent: event.raw(),
        ..Default::default()
    };
    match start(&mut ov) {
        Ok(()) => {}
        Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
            // SAFETY: both handles are live events.
            let woke =
                unsafe { WaitForMultipleObjects(&[event.raw(), stop.raw()], false, INFINITE) };
            if woke != WAIT_OBJECT_0 {
                // SAFETY: `ov` belongs to the operation started above on `file`.
                let _ = unsafe { CancelIoEx(file, Some(&ov)) };
            }
        }
        Err(e) => return Err(e.into()),
    }
    let mut transferred = 0u32;
    // SAFETY: waits for the operation that uses `ov` to finish, whatever the outcome.
    unsafe { GetOverlappedResult(file, &ov, &mut transferred, true) }?;
    Ok(transferred)
}
