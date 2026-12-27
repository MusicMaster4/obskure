//! The Windows clipboard, written with the formats that keep a secret out of
//! clipboard history, cloud sync and clipboard monitors.

use super::Board;
use std::io;
use std::thread::sleep;
use std::time::Duration;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows::Win32::System::Ole::CF_UNICODETEXT;

/// Registered format names Windows reads to decide what to do with clipboard data.
pub const EXCLUDE_MONITORS: PCWSTR = w!("ExcludeClipboardContentFromMonitorProcessing");
pub const HISTORY: PCWSTR = w!("CanIncludeInClipboardHistory");
pub const CLOUD: PCWSTR = w!("CanUploadToCloudClipboard");

pub struct WinBoard;

/// The clipboard, open. Another program may hold it for a moment, so opening retries.
struct Open;

impl Open {
    fn new() -> io::Result<Open> {
        for _ in 0..20 {
            // SAFETY: no owner window; closed when `Open` drops.
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Ok(Open);
            }
            sleep(Duration::from_millis(15));
        }
        Err(io::Error::other("clipboard busy"))
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: we opened it.
        let _ = unsafe { CloseClipboard() };
    }
}

pub fn format(name: PCWSTR) -> io::Result<u32> {
    // SAFETY: `name` is a static NUL-terminated string.
    match unsafe { RegisterClipboardFormatW(name) } {
        0 => Err(io::Error::last_os_error()),
        id => Ok(id),
    }
}

/// Global memory holding `bytes`, for SetClipboardData. Freed on drop unless taken.
struct Global(Option<HGLOBAL>);

impl Global {
    fn with(bytes: &[u8]) -> io::Result<Global> {
        // SAFETY: a fresh allocation, locked only to copy into it.
        unsafe {
            let mem = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1))?;
            let global = Global(Some(mem));
            let ptr = GlobalLock(mem) as *mut u8;
            if ptr.is_null() {
                return Err(io::Error::last_os_error());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
            let _ = GlobalUnlock(mem);
            Ok(global)
        }
    }

    fn set(mut self, format: u32) -> io::Result<()> {
        let mem = self.0.take().expect("set once");
        // SAFETY: the clipboard is open and emptied; on success it owns `mem`.
        match unsafe { SetClipboardData(format, Some(HANDLE(mem.0))) } {
            Ok(_) => Ok(()),
            Err(e) => {
                self.0 = Some(mem);
                Err(e.into())
            }
        }
    }
}

impl Drop for Global {
    fn drop(&mut self) {
        if let Some(mem) = self.0.take() {
            wipe(mem);
            // SAFETY: still ours: the clipboard never took it.
            let _ = unsafe { GlobalFree(Some(mem)) };
        }
    }
}

fn wipe(mem: HGLOBAL) {
    // SAFETY: `mem` is a live global allocation of `GlobalSize` bytes.
    unsafe {
        let size = GlobalSize(mem);
        let ptr = GlobalLock(mem) as *mut u8;
        if !ptr.is_null() {
            for i in 0..size {
                std::ptr::write_volatile(ptr.add(i), 0);
            }
            let _ = GlobalUnlock(mem);
        }
    }
}

fn utf16z(text: &str) -> zeroize::Zeroizing<Vec<u8>> {
    let mut out = zeroize::Zeroizing::new(Vec::with_capacity(text.len() * 2 + 2));
    for unit in text.encode_utf16().chain(Some(0)) {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

impl Board for WinBoard {
    fn write(&self, text: &str, private: bool) -> io::Result<u32> {
        let text = utf16z(text);
        let mut extra = Vec::new();
        if private {
            for name in [EXCLUDE_MONITORS, HISTORY, CLOUD] {
                extra.push((format(name)?, Global::with(&0u32.to_le_bytes())?));
            }
        }
        let body = Global::with(&text)?;
        let open = Open::new()?;
        // SAFETY: the clipboard is open.
        unsafe { EmptyClipboard() }?;
        // The exclusion formats go first so no listener sees the text without them.
        for (format, mem) in extra {
            mem.set(format)?;
        }
        body.set(CF_UNICODETEXT.0.into())?;
        drop(open);
        Ok(self.sequence())
    }

    fn sequence(&self) -> u32 {
        // SAFETY: no arguments, no state.
        unsafe { GetClipboardSequenceNumber() }
    }

    fn clear_if(&self, sequence: u32) -> io::Result<bool> {
        if self.sequence() != sequence {
            return Ok(false);
        }
        let open = Open::new()?;
        // Checked again while open, when nobody else can write.
        if self.sequence() != sequence {
            return Ok(false);
        }
        // Our text still sits in memory this process allocated: wipe it before letting go.
        // SAFETY: the clipboard is open; the handle stays valid until EmptyClipboard.
        if let Ok(handle) = unsafe { GetClipboardData(CF_UNICODETEXT.0.into()) } {
            if !handle.is_invalid() {
                wipe(HGLOBAL(handle.0));
            }
        }
        // SAFETY: the clipboard is open.
        unsafe { EmptyClipboard() }?;
        drop(open);
        Ok(true)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::Mutex;
    use windows::Win32::System::DataExchange::{EnumClipboardFormats, GetClipboardFormatNameW};
    use windows::Win32::System::StationsAndDesktops::{
        CreateWindowStationW, SetProcessWindowStation,
    };

    /// Moves this test process off the interactive window station, so tests never touch
    /// the clipboard of the person using this computer. Standard users may not name a
    /// new window station; without a name Windows makes one for this logon session.
    pub fn private_station() -> std::sync::MutexGuard<'static, ()> {
        static SWITCHED: std::sync::Once = std::sync::Once::new();
        static SERIAL: Mutex<()> = Mutex::new(());
        SWITCHED.call_once(|| {
            // SAFETY: a window station for this process; the handle is kept for its life.
            unsafe {
                let station = CreateWindowStationW(PCWSTR::null(), 0, 0x37F, None)
                    .expect("create window station");
                SetProcessWindowStation(station).expect("switch window station");
            }
            assert!(!on_interactive_station(), "still on WinSta0");
        });
        SERIAL.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn on_interactive_station() -> bool {
        use windows::Win32::System::StationsAndDesktops::{
            GetProcessWindowStation, GetUserObjectInformationW, UOI_NAME,
        };
        let mut name = [0u16; 256];
        let mut len = 0u32;
        // SAFETY: the buffer and its byte size describe `name`.
        let ok = unsafe {
            let station = GetProcessWindowStation().expect("window station");
            GetUserObjectInformationW(
                windows::Win32::Foundation::HANDLE(station.0),
                UOI_NAME,
                Some(name.as_mut_ptr().cast()),
                (name.len() * 2) as u32,
                Some(&mut len),
            )
        };
        ok.is_err()
            || String::from_utf16_lossy(&name)
                .trim_end_matches('\0')
                .eq_ignore_ascii_case("WinSta0")
    }

    fn read_text() -> Option<String> {
        let _open = Open::new().ok()?;
        // SAFETY: the clipboard is open; the data is a NUL-terminated UTF-16 string.
        unsafe {
            let handle = GetClipboardData(CF_UNICODETEXT.0.into()).ok()?;
            let ptr = GlobalLock(HGLOBAL(handle.0)) as *const u16;
            let mut len = 0;
            while *ptr.add(len) != 0 {
                len += 1;
            }
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(HGLOBAL(handle.0));
            Some(text)
        }
    }

    /// Registered formats on the clipboard, by name, with their first DWORD.
    fn named_formats() -> Vec<(String, u32)> {
        let _open = Open::new().unwrap();
        let mut out = Vec::new();
        let mut format = 0;
        loop {
            // SAFETY: the clipboard is open.
            format = unsafe { EnumClipboardFormats(format) };
            if format == 0 {
                break;
            }
            let mut name = [0u16; 128];
            // SAFETY: `name` is a writable buffer of the given length.
            let len = unsafe { GetClipboardFormatNameW(format, &mut name) };
            if len > 0 {
                let value = unsafe {
                    let h = GetClipboardData(format).unwrap();
                    let p = GlobalLock(HGLOBAL(h.0)) as *const u32;
                    let v = *p;
                    let _ = GlobalUnlock(HGLOBAL(h.0));
                    v
                };
                out.push((String::from_utf16_lossy(&name[..len as usize]), value));
            }
        }
        out
    }

    #[test]
    fn private_write_sets_exclusion_formats() {
        let _station = private_station();
        let seq = WinBoard.write("hunter2 \u{e9}", true).unwrap();
        assert_eq!(read_text().as_deref(), Some("hunter2 \u{e9}"));
        let formats = named_formats();
        for name in [
            "ExcludeClipboardContentFromMonitorProcessing",
            "CanIncludeInClipboardHistory",
            "CanUploadToCloudClipboard",
        ] {
            assert!(
                formats.iter().any(|(n, v)| n == name && *v == 0),
                "{name}: {formats:?}"
            );
        }
        assert!(WinBoard.clear_if(seq).unwrap());
        assert_eq!(read_text(), None);

        WinBoard.write("folder path", false).unwrap();
        assert_eq!(read_text().as_deref(), Some("folder path"));
        assert!(named_formats().is_empty());
    }

    #[test]
    fn clears_only_its_own_value() {
        let _station = private_station();
        let ours = WinBoard.write("secret", true).unwrap();
        let theirs = WinBoard.write("someone else", false).unwrap();
        assert_ne!(ours, theirs);
        assert!(!WinBoard.clear_if(ours).unwrap());
        assert_eq!(read_text().as_deref(), Some("someone else"));
        assert!(WinBoard.clear_if(theirs).unwrap());
    }
}
