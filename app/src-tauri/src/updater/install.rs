//! Holding the downloaded installer against replacement and starting it.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED};
use windows::Win32::UI::Shell::{
    ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
    SHELLEXECUTEINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const FILE_SHARE_READ: u32 = 1;

/// Opens the file for reading and lets others only read it: while this handle lives
/// nobody can write, replace, rename or delete it.
pub fn hold(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Launch {
    Started,
    /// The elevation prompt was declined.
    Cancelled,
    Failed,
}

fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
    text.encode_wide().chain(Some(0)).collect()
}

/// Starts the per-machine installer passively with a restart afterwards. ShellExecute,
/// not CreateProcess, because only the shell can show the elevation prompt.
pub fn launch(installer: &Path) -> Launch {
    if !installer.is_absolute() {
        return Launch::Failed;
    }
    let file = wide(installer.as_os_str());
    let dir = installer.parent().map(|d| wide(d.as_os_str()));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: w!("/P /R"),
        lpDirectory: dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    match unsafe { ShellExecuteExW(&mut info) } {
        Ok(()) => {
            if !info.hProcess.is_invalid() {
                let _ = unsafe { CloseHandle(info.hProcess) };
            }
            Launch::Started
        }
        Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Launch::Cancelled,
        Err(_) => Launch::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn a_held_file_can_be_read_but_not_changed() {
        let dir = std::env::temp_dir().join(format!("obskure-hold-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("setup.exe");
        std::fs::write(&path, b"bytes").unwrap();
        let held = hold(&path).unwrap();
        assert!(OpenOptions::new().write(true).open(&path).is_err());
        assert!(std::fs::remove_file(&path).is_err());
        assert!(std::fs::rename(&path, dir.join("other.exe")).is_err());
        let mut text = String::new();
        File::open(&path)
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        assert_eq!(text, "bytes");
        drop(held);
        OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .write_all(b"x")
            .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn relative_paths_are_not_launched() {
        assert_eq!(launch(Path::new("setup.exe")), Launch::Failed);
    }
}
