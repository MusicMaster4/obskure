use obskure_bridge::pipe::PipeStream;
use std::ffi::{c_void, OsStr};
use std::io::{self, ErrorKind};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY, HANDLE};
use windows::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS, PROCESS_INFORMATION,
    STARTF_USESTDHANDLES, STARTUPINFOW,
};

const RETRY: Duration = Duration::from_millis(100);

/// Connects to the app's pipe. If nobody listens, starts the app once and keeps trying
/// until `wait` has passed.
pub fn connect(name: &str, app: &Path, wait: Duration) -> io::Result<PipeStream> {
    let deadline = Instant::now() + wait;
    let mut started = false;
    loop {
        match PipeStream::connect(name) {
            Ok(stream) => return Ok(stream),
            Err(e) if e.kind() == ErrorKind::NotFound => {
                if !started {
                    start(app)?;
                    started = true;
                }
            }
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) => {
                let left = deadline.saturating_duration_since(Instant::now());
                PipeStream::wait(name, left.min(Duration::from_secs(1)));
            }
            Err(e) => return Err(e),
        }
        if Instant::now() >= deadline {
            return Err(ErrorKind::TimedOut.into());
        }
        sleep(RETRY);
    }
}

/// Starts `obskure.exe --background`, detached from us and from the browser.
fn start(app: &Path) -> io::Result<()> {
    spawn_detached(app, &["--background"])
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateProcessW(
        application: *const u16,
        command_line: *mut u16,
        process_attributes: *const c_void,
        thread_attributes: *const c_void,
        inherit_handles: BOOL,
        flags: u32,
        environment: *const c_void,
        current_directory: *const u16,
        startup_info: *const STARTUPINFOW,
        process_information: *mut PROCESS_INFORMATION,
    ) -> BOOL;
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// Starts `app` with `args` in its folder, with no console, no standard handles and none
/// of our handles: whatever the browser let us inherit stays with us. Leaves the browser's
/// job if it has one, so the app outlives the browser window; a job that forbids it makes
/// that fail with access denied, and then the app stays in it.
fn spawn_detached(app: &Path, args: &[&str]) -> io::Result<()> {
    // Windows paths cannot contain quotes, so quoting the path is enough.
    let mut line = format!("\"{}\"", app.display());
    for arg in args {
        line.push(' ');
        line.push_str(arg);
    }
    let application = wide(app.as_os_str());
    let folder = app.parent().map(|dir| wide(dir.as_os_str()));
    let detached = DETACHED_PROCESS.0 | CREATE_NEW_PROCESS_GROUP.0;
    match create(
        &application,
        &line,
        folder.as_deref(),
        detached | CREATE_BREAKAWAY_FROM_JOB.0,
    ) {
        Err(e) if e.raw_os_error() == Some(ERROR_ACCESS_DENIED.0 as i32) => {
            create(&application, &line, folder.as_deref(), detached)
        }
        other => other,
    }
}

fn create(application: &[u16], line: &str, folder: Option<&[u16]>, flags: u32) -> io::Result<()> {
    // CreateProcessW may write to the command line, so it gets its own buffer each time.
    let mut command_line = wide(OsStr::new(line));
    // Null standard handles, set explicitly: otherwise Windows may copy our handle values
    // into the child, where they would name whatever it opens next.
    let startup = STARTUPINFOW {
        cb: std::mem::size_of::<STARTUPINFOW>() as u32,
        dwFlags: STARTF_USESTDHANDLES,
        hStdInput: HANDLE::default(),
        hStdOutput: HANDLE::default(),
        hStdError: HANDLE::default(),
        ..Default::default()
    };
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: every string is NUL-terminated and outlives the call; the structures are
    // initialised and sized; no handle is inherited, so nothing of ours leaks.
    let created = unsafe {
        CreateProcessW(
            application.as_ptr(),
            command_line.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            BOOL(0),
            flags,
            std::ptr::null(),
            folder.map_or(std::ptr::null(), <[u16]>::as_ptr),
            &startup,
            &mut info,
        )
    };
    if !created.as_bool() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: both handles were just returned to us and are closed once.
    unsafe {
        let _ = CloseHandle(info.hThread);
        let _ = CloseHandle(info.hProcess);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT};

    const CHILD: &str = "OBSKURE_LAUNCH_CHILD";

    /// The child: stays alive a few seconds, long enough to hold a leaked pipe open.
    #[test]
    #[ignore = "run by started_apps_inherit_no_handle"]
    fn linger() {
        if std::env::var_os(CHILD).is_some() {
            std::thread::sleep(Duration::from_secs(4));
        }
    }

    /// We hold an inheritable pipe, as a host can when the browser leaves one open. The
    /// app must not get it: once we drop our end the pipe ends at once, while the app
    /// still runs.
    #[test]
    fn started_apps_inherit_no_handle() {
        let (mut read, write) = std::io::pipe().unwrap();
        let raw = HANDLE(write.as_raw_handle());
        // SAFETY: a live handle we own; it becomes inheritable like one the browser passed.
        unsafe { SetHandleInformation(raw, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT) }.unwrap();

        std::env::set_var(CHILD, "1");
        let exe = std::env::current_exe().unwrap();
        spawn_detached(&exe, &["--exact", "launch::tests::linger", "--ignored"]).unwrap();
        drop(write);

        let start = Instant::now();
        let mut buf = [0u8; 1];
        let n = read.read(&mut buf).unwrap_or(0);
        assert_eq!(n, 0);
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "the pipe stayed open: the app inherited it"
        );
    }

    #[test]
    fn a_missing_app_is_an_error() {
        let missing = std::env::temp_dir().join("obskure-no-such-app.exe");
        assert!(spawn_detached(&missing, &["--background"]).is_err());
    }
}
