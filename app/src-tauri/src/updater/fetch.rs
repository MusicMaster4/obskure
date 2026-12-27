//! Downloads through `gh` or `curl.exe`, run as hidden child processes from absolute
//! paths. The app itself opens no socket.

use std::ffi::OsString;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MAX_STDERR: u64 = 64 * 1024;

/// The two tools, wherever they were found. Never a relative path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tools {
    pub gh: Option<PathBuf>,
    pub curl: Option<PathBuf>,
}

impl Tools {
    /// `gh` from an absolute PATH entry or its usual install folders; `curl.exe` only
    /// from System32, where Windows ships it.
    pub fn find() -> Tools {
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
        let mut places: Vec<PathBuf> = std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).collect())
            .unwrap_or_default();
        places.extend(env("ProgramFiles").map(|p| p.join("GitHub CLI")));
        places.extend(env("LOCALAPPDATA").map(|p| p.join(r"Programs\GitHub CLI")));
        Tools {
            gh: first_file(&places, "gh.exe"),
            curl: env("SystemRoot")
                .map(|r| r.join(r"System32\curl.exe"))
                .filter(|p| p.is_absolute() && p.is_file()),
        }
    }
}

/// The first absolute folder that holds `name`.
pub fn first_file(places: &[PathBuf], name: &str) -> Option<PathBuf> {
    places
        .iter()
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
}

/// How a child process ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ran {
    Ok,
    Failed { code: Option<i32>, stderr: String },
    TimedOut,
    NotStarted,
}

/// Runs `program` with `args` in `dir`, no window, no input, killed after `limit`.
pub fn run(
    program: &Path,
    args: &[OsString],
    dir: &Path,
    envs: &[(&str, &str)],
    limit: Duration,
) -> Ran {
    if !program.is_absolute() || !dir.is_absolute() {
        return Ran::NotStarted;
    }
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
    for (k, v) in envs {
        command.env(k, v);
    }
    let Ok(mut child) = command.spawn() else {
        return Ran::NotStarted;
    };
    let stderr = child.stderr.take().map(|err| {
        thread::spawn(move || {
            let mut text = String::new();
            let _ = err.take(MAX_STDERR).read_to_string(&mut text);
            text
        })
    });
    let deadline = Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => thread::sleep(Duration::from_millis(50)),
            Err(_) => break None,
        }
    };
    let stderr = stderr.and_then(|t| t.join().ok()).unwrap_or_default();
    match status {
        None => Ran::TimedOut,
        Some(s) if s.success() => Ran::Ok,
        Some(s) => Ran::Failed {
            code: s.code(),
            stderr,
        },
    }
}

/// What a failed download means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// No such release or file, or no access to it: GitHub answers both the same way.
    Missing,
    /// No network, DNS, TLS or a timeout.
    Offline,
    /// Anything else, a missing login included.
    Other,
}

pub fn classify_gh(ran: &Ran) -> Failure {
    match ran {
        Ran::TimedOut => Failure::Offline,
        Ran::Failed { stderr, .. } => {
            let e = stderr.to_ascii_lowercase();
            if [
                "gh auth login",
                "gh_token",
                "authentication",
                "bad credentials",
                "401",
            ]
            .iter()
            .any(|w| e.contains(w))
            {
                Failure::Other
            } else if ["release not found", "no assets", "not found"]
                .iter()
                .any(|w| e.contains(w))
            {
                Failure::Missing
            } else if [
                "dial tcp",
                "no such host",
                "timeout",
                "connection",
                "network",
                "tls",
                "proxy",
            ]
            .iter()
            .any(|w| e.contains(w))
            {
                Failure::Offline
            } else {
                Failure::Other
            }
        }
        Ran::Ok | Ran::NotStarted => Failure::Other,
    }
}

pub fn classify_curl(ran: &Ran) -> Failure {
    match ran {
        Ran::TimedOut => Failure::Offline,
        // 22: HTTP error, 404 on a missing or private release.
        Ran::Failed { code: Some(22), .. } => Failure::Missing,
        // DNS, connect, timeout, TLS, receive errors.
        Ran::Failed {
            code: Some(5 | 6 | 7 | 28 | 35 | 52 | 55 | 56 | 60),
            ..
        } => Failure::Offline,
        _ => Failure::Other,
    }
}

/// No prompts, no colors, and always github.com whatever the user environment says.
pub fn gh_env() -> [(&'static str, &'static str); 6] {
    [
        ("GH_HOST", "github.com"),
        ("GH_PROMPT_DISABLED", "1"),
        ("GH_NO_UPDATE_NOTIFIER", "1"),
        ("GH_SPINNER_DISABLED", "1"),
        ("NO_COLOR", "1"),
        ("CLICOLOR", "0"),
    ]
}

/// `gh release download [tag] --repo R --pattern=P... --dir D --clobber`. The pattern
/// is joined to its flag so a value can never be read as another flag.
pub fn gh_args(repo: &str, tag: Option<&str>, patterns: &[&str], dir: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["release".into(), "download".into()];
    if let Some(tag) = tag {
        args.push(tag.into());
    }
    args.push("--repo".into());
    args.push(repo.into());
    for p in patterns {
        args.push(format!("--pattern={p}").into());
    }
    args.push("--dir".into());
    args.push(dir.into());
    args.push("--clobber".into());
    args
}

/// `curl.exe` for one https file, ignoring any curlrc, never leaving https.
pub fn curl_args(url: &str, out: &Path, max_bytes: u64, seconds: u64) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "-q",
        "--fail",
        "--silent",
        "--show-error",
        "--location",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--tlsv1.2",
    ]
    .iter()
    .map(OsString::from)
    .collect();
    args.push("--max-filesize".into());
    args.push(max_bytes.to_string().into());
    args.push("--max-time".into());
    args.push(seconds.to_string().into());
    args.push("--output".into());
    args.push(out.into());
    args.push(url.into());
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_places_are_never_searched() {
        let exe = std::env::current_exe().unwrap();
        let name = exe.file_name().unwrap().to_str().unwrap();
        let dir = exe.parent().unwrap().to_path_buf();
        assert_eq!(
            first_file(&[PathBuf::from("."), dir.clone()], name),
            Some(dir.join(name))
        );
        assert_eq!(first_file(&[PathBuf::from("relative")], name), None);
        assert_eq!(
            run(Path::new("gh.exe"), &[], &dir, &[], Duration::from_secs(1)),
            Ran::NotStarted
        );
    }

    #[test]
    fn failures_are_classified() {
        let gh = |s: &str| Ran::Failed {
            code: Some(1),
            stderr: s.into(),
        };
        assert_eq!(classify_gh(&gh("release not found")), Failure::Missing);
        assert_eq!(
            classify_gh(&gh("HTTP 404: Not Found (https://api.github.com/...)")),
            Failure::Missing
        );
        assert_eq!(
            classify_gh(&gh(
                "To get started with GitHub CLI, please run:  gh auth login"
            )),
            Failure::Other
        );
        assert_eq!(
            classify_gh(&gh("dial tcp: lookup api.github.com: no such host")),
            Failure::Offline
        );
        assert_eq!(classify_gh(&Ran::TimedOut), Failure::Offline);
        let curl = |c: i32| Ran::Failed {
            code: Some(c),
            stderr: String::new(),
        };
        assert_eq!(classify_curl(&curl(22)), Failure::Missing);
        assert_eq!(classify_curl(&curl(6)), Failure::Offline);
        assert_eq!(classify_curl(&curl(63)), Failure::Other);
    }

    #[test]
    fn argument_lists() {
        let dir = Path::new(r"C:\x");
        let args = gh_args("o/r", None, &["release.json", "release.json.sig"], dir);
        let text: Vec<&str> = args.iter().map(|a| a.to_str().unwrap()).collect();
        assert_eq!(
            text,
            [
                "release",
                "download",
                "--repo",
                "o/r",
                "--pattern=release.json",
                "--pattern=release.json.sig",
                "--dir",
                r"C:\x",
                "--clobber"
            ]
        );
        let tagged = gh_args("o/r", Some("channel-testing"), &["a"], dir);
        assert_eq!(tagged[2], "channel-testing");
        let curl = curl_args("https://e/x", Path::new(r"C:\x\f"), 10, 60);
        assert_eq!(curl[0], "-q", "curlrc is skipped only when -q comes first");
        assert!(curl
            .windows(2)
            .any(|w| w[0] == "--proto" && w[1] == "=https"));
        assert_eq!(curl.last().unwrap(), "https://e/x");
    }
}
