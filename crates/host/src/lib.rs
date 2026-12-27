//! `obskure-host.exe`, the native messaging host the browser starts.
//!
//! It checks who started it, connects to the app's pipe (starting the app if needed),
//! sends the header frame and then copies frames both ways without reading them. It holds
//! no keys and writes nothing but frames to stdout.

pub mod browser;
#[cfg(windows)]
mod launch;
#[cfg(windows)]
mod relay;
#[cfg(windows)]
mod stdio;

use std::process::ExitCode;

/// Exit codes, for logs and tests. The browser ignores them.
pub mod exit {
    pub const DONE: u8 = 0;
    pub const IO: u8 = 1;
    pub const WRONG_ORIGIN: u8 = 2;
    pub const OFFLINE: u8 = 3;
}

#[cfg(not(windows))]
pub fn run() -> ExitCode {
    ExitCode::from(exit::IO)
}

#[cfg(windows)]
pub fn run() -> ExitCode {
    use obskure_bridge::frame::write_frame;
    use obskure_bridge::wire::HostHeader;
    use obskure_bridge::EXTENSION_ORIGIN;
    use std::ffi::OsStr;
    use std::time::Duration;

    // The browser passes the caller's origin first. Anything else is not ours to serve.
    if std::env::args_os().nth(1).as_deref() != Some(OsStr::new(EXTENSION_ORIGIN)) {
        return ExitCode::from(exit::WRONG_ORIGIN);
    }
    stdio::stop_inheritance();

    let Ok(exe) = std::env::current_exe() else {
        return offline();
    };
    let app = exe.with_file_name("obskure.exe");
    let Ok(name) = pipe_name() else {
        return offline();
    };
    let browser = browser::detect();
    let Ok(mut stream) = launch::connect(&name, &app, Duration::from_secs(10)) else {
        return offline();
    };
    if !cfg!(debug_assertions) && !stream.peer_is(&app) {
        return offline();
    }
    if write_frame(&mut stream, &HostHeader::new(browser).to_json()).is_err() {
        return ExitCode::from(exit::IO);
    }
    relay::run(stream);
    ExitCode::from(exit::DONE)
}

#[cfg(windows)]
fn offline() -> ExitCode {
    use obskure_bridge::wire::AppFrame;
    let _ = obskure_bridge::frame::write_frame(&mut *stdio::stdout(), &AppFrame::Offline.to_json());
    ExitCode::from(exit::OFFLINE)
}

/// Debug builds may be pointed at a test pipe with `OBSKURE_PIPE`. Release builds ignore it.
#[cfg(windows)]
fn pipe_name() -> std::io::Result<String> {
    if cfg!(debug_assertions) {
        if let Ok(name) = std::env::var("OBSKURE_PIPE") {
            if name.starts_with(r"\\.\pipe\") {
                return Ok(name);
            }
        }
    }
    obskure_bridge::pipe::user_pipe_name(cfg!(debug_assertions))
}
