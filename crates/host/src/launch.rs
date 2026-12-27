use obskure_bridge::pipe::PipeStream;
use std::io::{self, ErrorKind};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY};
use windows::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS,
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
    let mut command = Command::new(app);
    command
        .arg("--background")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(dir) = app.parent() {
        command.current_dir(dir);
    }
    let detached = DETACHED_PROCESS.0 | CREATE_NEW_PROCESS_GROUP.0;
    // Leave the browser's job if it has one, so the app outlives the browser window. Jobs
    // that forbid it make the spawn fail with access denied; then stay in it.
    command.creation_flags(detached | CREATE_BREAKAWAY_FROM_JOB.0);
    match command.spawn() {
        Ok(_) => Ok(()),
        Err(e) if e.raw_os_error() == Some(ERROR_ACCESS_DENIED.0 as i32) => {
            command.creation_flags(detached);
            command.spawn().map(drop)
        }
        Err(e) => Err(e),
    }
}
