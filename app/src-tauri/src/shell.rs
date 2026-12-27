//! Handing things to the rest of Windows: a site to the default browser, a folder to
//! Explorer, the extensions page to Chrome.

use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows::core::{w, PCWSTR};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY};
use winreg::RegKey;

pub const EXTENSIONS_PAGE: &str = "chrome://extensions/";

/// Only `http` and `https` addresses, with nothing the shell could read as something else.
pub fn web_address(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"));
    rest.is_some_and(|r| !r.is_empty() && !r.starts_with('/'))
        && url.len() <= 2048
        && !url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '"')
}

fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
    text.encode_wide().chain(Some(0)).collect()
}

fn shell_open(target: &std::ffi::OsStr) -> io::Result<()> {
    let target = wide(target);
    // SAFETY: NUL-terminated strings that outlive the call.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecute reports success as a value above 32.
    if result.0 as isize > 32 {
        Ok(())
    } else {
        Err(io::Error::other("shell refused"))
    }
}

pub fn open_url(url: &str) -> io::Result<()> {
    if !web_address(url) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a web address",
        ));
    }
    shell_open(url.as_ref())
}

pub fn open_folder(path: &Path) -> io::Result<()> {
    if !path.is_absolute() || !path.is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no such folder"));
    }
    shell_open(path.as_os_str())
}

/// Chrome's executable from App Paths, or its usual folders.
pub fn chrome() -> Option<PathBuf> {
    let app_paths = r"Software\Microsoft\Windows\CurrentVersion\App Paths\chrome.exe";
    let registered = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
        .into_iter()
        .find_map(|root| {
            RegKey::predef(root)
                .open_subkey_with_flags(app_paths, KEY_READ | KEY_WOW64_64KEY)
                .and_then(|k| k.get_value::<String, _>(""))
                .ok()
                .map(|v| PathBuf::from(v.trim_matches('"')))
        });
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let usual = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .into_iter()
        .filter_map(env)
        .map(|base| base.join(r"Google\Chrome\Application\chrome.exe"));
    registered
        .into_iter()
        .chain(usual)
        .find(|p| p.is_absolute() && p.is_file())
}

/// Opens the extensions page in Chrome. `NotFound` without Chrome.
pub fn open_extensions_page() -> io::Result<()> {
    let chrome = chrome().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no Chrome"))?;
    std::process::Command::new(chrome)
        .arg(EXTENSIONS_PAGE)
        .spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_reach_the_shell() {
        assert!(web_address("https://github.com/login"));
        assert!(web_address("HTTP://localhost:8080"));
        for bad in [
            "file:///C:/Windows/System32/calc.exe",
            "javascript:alert(1)",
            r"C:\Windows\System32\calc.exe",
            "https://",
            "https:///x",
            "https://a b",
            "https://a\"b",
            "ms-settings:privacy",
            "https://a\n.com",
        ] {
            assert!(!web_address(bad), "{bad}");
        }
        assert!(open_url("calc.exe").is_err());
        assert!(open_folder(Path::new("relative")).is_err());
    }
}
