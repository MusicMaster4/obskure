//! Which browser started us, for the header. Informational only: it is shown in the app,
//! never used to decide anything.

const MAX_LEN: usize = 32;

/// A short lowercase name for a browser executable file name.
pub fn browser_name(exe: &str) -> String {
    let exe = exe.to_ascii_lowercase();
    let known = match exe.as_str() {
        "chrome.exe" => Some("chrome"),
        "msedge.exe" => Some("edge"),
        "brave.exe" => Some("brave"),
        "vivaldi.exe" => Some("vivaldi"),
        "chromium.exe" => Some("chromium"),
        "opera.exe" => Some("opera"),
        _ => None,
    };
    if let Some(name) = known {
        return name.to_owned();
    }
    let stem = exe.strip_suffix(".exe").unwrap_or(&exe);
    let name: String = stem
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-')
        .take(MAX_LEN)
        .collect();
    if name.is_empty() {
        "browser".to_owned()
    } else {
        name
    }
}

/// Chrome starts native hosts through `cmd.exe /c`, so the browser is the first ancestor
/// that is not the shell. Falls back to "browser".
#[cfg(windows)]
pub fn detect() -> String {
    imp::ancestors()
        .into_iter()
        .find(|exe| !exe.eq_ignore_ascii_case("cmd.exe"))
        .map(|exe| browser_name(&exe))
        .unwrap_or_else(|| "browser".to_owned())
}

#[cfg(windows)]
mod imp {
    use std::collections::HashMap;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows::Win32::Foundation::{FILETIME, HANDLE};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcessId, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    const MAX_DEPTH: usize = 4;

    /// Executable names of our parent, its parent and so on, stopping where a process id
    /// may have been reused (the "parent" started after the child).
    pub fn ancestors() -> Vec<String> {
        let table = processes();
        let mut out = Vec::new();
        // SAFETY: plain call.
        let mut pid = unsafe { GetCurrentProcessId() };
        for _ in 0..MAX_DEPTH {
            let Some(parent) = table.get(&pid).map(|(parent, _)| *parent) else {
                break;
            };
            let Some((_, name)) = table.get(&parent) else {
                break;
            };
            if !started_before(parent, pid) {
                break;
            }
            out.push(name.clone());
            pid = parent;
        }
        out
    }

    fn processes() -> HashMap<u32, (u32, String)> {
        let mut table = HashMap::new();
        // SAFETY: the snapshot handle is owned right away.
        let Ok(raw) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
            return table;
        };
        let snapshot = unsafe { OwnedHandle::from_raw_handle(raw.0) };
        let snapshot = HANDLE(snapshot.as_raw_handle());
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        // SAFETY: `entry` has its size set as the API requires.
        let mut more = unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok();
        while more {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            table.insert(entry.th32ProcessID, (entry.th32ParentProcessID, name));
            more = unsafe { Process32NextW(snapshot, &mut entry) }.is_ok();
        }
        table
    }

    fn created(pid: u32) -> Option<u64> {
        // SAFETY: the process handle is owned right away; the out parameters are locals.
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
        let process = unsafe { OwnedHandle::from_raw_handle(raw.0) };
        let (mut created, mut exited, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        unsafe {
            GetProcessTimes(
                HANDLE(process.as_raw_handle()),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        }
        .ok()?;
        Some((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
    }

    /// When either time cannot be read the link is kept: a wrong name is only cosmetic.
    fn started_before(parent: u32, child: u32) -> bool {
        match (created(parent), created(child)) {
            (Some(p), Some(c)) => p <= c,
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_browsers() {
        assert_eq!(browser_name("chrome.exe"), "chrome");
        assert_eq!(browser_name("Chrome.EXE"), "chrome");
        assert_eq!(browser_name("msedge.exe"), "edge");
        assert_eq!(browser_name("brave.exe"), "brave");
        assert_eq!(browser_name("vivaldi.exe"), "vivaldi");
        assert_eq!(browser_name("chromium.exe"), "chromium");
    }

    #[test]
    fn unknown_names_are_sanitized() {
        assert_eq!(browser_name("Arc.exe"), "arc");
        assert_eq!(browser_name("my_browser 2.exe"), "mybrowser2");
        assert_eq!(browser_name("e2e-0123abcd.exe"), "e2e-0123abcd");
        assert_eq!(browser_name("ñ.exe"), "browser");
        assert_eq!(browser_name(""), "browser");
        assert_eq!(
            browser_name(&format!("{}.exe", "a".repeat(80))).len(),
            MAX_LEN
        );
    }

    #[cfg(windows)]
    #[test]
    fn detection_sees_the_test_runner() {
        // Our parent is cargo (or whatever runs the tests), never an empty chain.
        let chain = imp::ancestors();
        assert!(!chain.is_empty());
        assert!(!detect().is_empty());
    }
}
