//! The updater's decisions against fake download tools. This test binary plays `gh` when
//! started as `<exe> release download ...` and `curl.exe` when started as `<exe> -q ...`,
//! serving files from the scenario folder named by `OBSKURE_FAKE_TOOLS`. Nothing here
//! touches the network.

use obskure_app::error::Code;
use obskure_app::updater::fetch::Tools;
use obskure_app::updater::install::Launch;
use obskure_app::updater::{Config, UpdateHost, UpdateStatus, Updater};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SCENARIO: &str = "OBSKURE_FAKE_TOOLS";
const REPO: &str = "MusicMaster4/obskure";

// Signed with the test key of crates/core/src/update/fixtures.rs.
const TEST_KEY: &str = "RWQBAgMEBQYHCOpKbGPinFIKvvVQexMuxfmVR3auvr57kkIe6mkURtIs";
const OTHER_KEY: &str = "RWQREhMUFRYXGP0XJDhaoMdbZPt4zWAvodmR/ev3axPFjtcC6sg16fYY";
const INSTALLER: &[u8] = b"obskure installer test bytes";
const INSTALLER_NAME: &str = "Obskure_1.2.0_x64-setup.exe";
const STABLE_NEW: &str = r#"{"version":"1.2.0","channel":"stable","tag":"v1.2.0","notes":"Fixes","pub_date":"2026-12-01T00:00:00Z","installer":{"name":"Obskure_1.2.0_x64-setup.exe","size":28,"sha256":"02845f64d87b399f77af435c44db00a6741a504c9ae23c7dcb783f5f467f3dcc"}}"#;
const STABLE_NEW_SIG: &str = "untrusted comment: signature from minisign secret key\nRUQBAgMEBQYHCHO52QMFD3VWf7dsKberTKjnTjumLD+Fa/k7azPhJB+X0h5Or8HYoNYjYFK/qj4cwmxtGZvsWAIc9+nBZUKFPQ4=\ntrusted comment: timestamp:1767000000\tfile:release.json\nnTG+zPdbHTFwJAYxeIoFlzX4KqS8xNEsmJDXT6SrAnezUXOg+zYDPATH4gyj4GmDjYn4vEEfMw9RgB4uXEKnAw==\n";
const STABLE_OLD: &str = r#"{"version":"1.0.0","channel":"stable","tag":"v1.0.0","notes":"Fixes","pub_date":"2026-12-01T00:00:00Z","installer":{"name":"Obskure_1.0.0_x64-setup.exe","size":28,"sha256":"02845f64d87b399f77af435c44db00a6741a504c9ae23c7dcb783f5f467f3dcc"}}"#;
const STABLE_OLD_SIG: &str = "untrusted comment: signature from minisign secret key\nRUQBAgMEBQYHCELhLhtIdGMlSHyQ37UrfNA17s7LcpeN2UCB/+0GdATfy1L1RkIcuIDD3+Qzo3yNYKSSUWdPGACDXJD1s5TPJgI=\ntrusted comment: timestamp:1767000000\tfile:release.json\nidLC88SMlDe3pzEcA0MwvzNxoeynogB/+DRwSqnKnhSMJYWQfwUfQYKbkvysBYeaDDIBWbDnTAYLcPMcfQtADQ==\n";
const TESTING_NEW: &str = r#"{"version":"1.2.0-testing.3","channel":"testing","tag":"v1.2.0-testing.3","notes":"Fixes","pub_date":"2026-12-01T00:00:00Z","installer":{"name":"Obskure_1.2.0-testing.3_x64-setup.exe","size":28,"sha256":"02845f64d87b399f77af435c44db00a6741a504c9ae23c7dcb783f5f467f3dcc"}}"#;
const TESTING_NEW_SIG: &str = "untrusted comment: signature from minisign secret key\nRUQBAgMEBQYHCPXXWsePSgtQQlO8bpLw4w/Ukzu56sr5G7g0nAd6cJhRASyWCQa9UWbWQHNH5D49JnHsA69zjB7C3CRzvqbqlAU=\ntrusted comment: timestamp:1767000000\tfile:release.json\nxnIE6gFpKR45m/U9qyZZmKpRO/TzArsjetcdi7A7Ohqo5uzbOBL97ljPQ3LGf+PKEMzgZNY0ZrVo2uNz8xhjDA==\n";

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("release") => std::process::exit(fake_gh(&args[1..])),
        Some("-q") => std::process::exit(fake_curl(&args[1..])),
        _ => {}
    }
    let filter = args.iter().skip(1).find(|a| !a.starts_with('-')).cloned();
    let tests: &[(&str, fn())] = &[
        (
            "newer_signed_release_is_offered",
            newer_signed_release_is_offered,
        ),
        (
            "older_or_same_release_is_current",
            older_or_same_release_is_current,
        ),
        ("bad_signatures_are_refused", bad_signatures_are_refused),
        (
            "testing_reads_its_own_tag_and_channel",
            testing_reads_its_own_tag_and_channel,
        ),
        ("failures_say_what_happened", failures_say_what_happened),
        (
            "curl_serves_when_gh_is_missing",
            curl_serves_when_gh_is_missing,
        ),
        (
            "a_failed_check_keeps_the_offer",
            a_failed_check_keeps_the_offer,
        ),
        (
            "installer_comes_from_the_tag_and_is_held",
            installer_comes_from_the_tag_and_is_held,
        ),
        (
            "a_changed_installer_never_starts",
            a_changed_installer_never_starts,
        ),
        (
            "a_declined_prompt_offers_again",
            a_declined_prompt_offers_again,
        ),
    ];
    let mut failed = 0;
    for (name, test) in tests {
        if filter.as_deref().is_some_and(|f| !name.contains(f)) {
            continue;
        }
        let ok = std::panic::catch_unwind(test).is_ok();
        println!("test {name} ... {}", if ok { "ok" } else { "FAILED" });
        failed += usize::from(!ok);
    }
    if failed > 0 {
        println!("{failed} failed");
        std::process::exit(1);
    }
}

// The fake tools.

fn scenario() -> PathBuf {
    PathBuf::from(std::env::var_os(SCENARIO).expect("scenario folder"))
}

fn log_call(line: &str) {
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(scenario().join("calls.log"))
        .unwrap();
    writeln!(log, "{line}").unwrap();
}

/// `release download [tag] --repo R --pattern=P... --dir D --clobber`
fn fake_gh(args: &[String]) -> i32 {
    let mut tag = None;
    let mut dir = None;
    let mut patterns = Vec::new();
    let mut rest = args[2..].iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--repo" => assert_eq!(rest.next().map(String::as_str), Some(REPO)),
            "--dir" => dir = rest.next().map(PathBuf::from),
            "--clobber" => {}
            p if p.starts_with("--pattern=") => patterns.push(p["--pattern=".len()..].to_owned()),
            t if tag.is_none() && !t.starts_with('-') => tag = Some(t.to_owned()),
            other => panic!("unexpected argument {other}"),
        }
    }
    let env_ok = std::env::var("GH_HOST").as_deref() == Ok("github.com")
        && std::env::var("GH_PROMPT_DISABLED").as_deref() == Ok("1");
    let tag = tag.unwrap_or_else(|| "latest".into());
    log_call(&format!("gh {tag} {} env={env_ok}", patterns.join(",")));
    if let Ok(text) = fs::read_to_string(scenario().join("gh-stderr.txt")) {
        eprintln!("{text}");
        return 1;
    }
    let dir = dir.expect("--dir");
    for p in &patterns {
        let Ok(bytes) = fs::read(scenario().join(&tag).join(p)) else {
            eprintln!("no assets match the file pattern");
            return 1;
        };
        fs::write(dir.join(p), bytes).unwrap();
    }
    0
}

/// `-q ... --output OUT URL`
fn fake_curl(args: &[String]) -> i32 {
    let url = args.last().unwrap();
    let out = args
        .windows(2)
        .find(|w| w[0] == "--output")
        .map(|w| PathBuf::from(&w[1]))
        .unwrap();
    log_call(&format!("curl {url}"));
    let prefix = format!("https://github.com/{REPO}/releases/");
    let Some(path) = url.strip_prefix(&prefix) else {
        return 22;
    };
    let path = path
        .replace("latest/download/", "latest/")
        .replace("download/", "");
    match fs::read(scenario().join(path)) {
        Ok(bytes) => {
            fs::write(out, bytes).unwrap();
            0
        }
        Err(_) => 22,
    }
}

// The rig.

struct Rig {
    root: PathBuf,
    statuses: Arc<Mutex<Vec<UpdateStatus>>>,
    launched: Receiver<String>,
}

struct Host {
    statuses: Arc<Mutex<Vec<UpdateStatus>>>,
    launch: Launch,
    tx: Mutex<Sender<String>>,
}

impl UpdateHost for Host {
    fn status(&self, status: &UpdateStatus) {
        self.statuses.lock().unwrap().push(status.clone());
        if matches!(
            status,
            UpdateStatus::Error { .. } | UpdateStatus::Available { .. }
        ) {
            let _ = self.tx.lock().unwrap().send(format!("status {status:?}"));
        }
    }

    fn launch(&self, installer: &Path) -> Launch {
        let held = fs::OpenOptions::new().write(true).open(installer).is_err();
        let bytes = fs::read(installer).unwrap_or_default();
        let _ = self.tx.lock().unwrap().send(format!(
            "launch {} held={held} same={}",
            installer.file_name().unwrap().to_string_lossy(),
            bytes == INSTALLER
        ));
        match self.launch {
            Launch::Started => Launch::Started,
            Launch::Cancelled => Launch::Cancelled,
            Launch::Failed => Launch::Failed,
        }
    }

    fn launched(&self) {
        let _ = self.tx.lock().unwrap().send("launched".into());
    }
}

impl Rig {
    fn new(name: &str) -> Rig {
        let root =
            std::env::temp_dir().join(format!("obskure-updater-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("serve")).unwrap();
        std::env::set_var(SCENARIO, root.join("serve"));
        let (_, launched) = mpsc::channel();
        Rig {
            root,
            statuses: Arc::default(),
            launched,
        }
    }

    fn serve(&self, tag: &str, name: &str, bytes: &[u8]) {
        let dir = self.root.join("serve").join(tag);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(name), bytes).unwrap();
    }

    fn release(&self, tag: &str, json: &str, sig: &str) {
        self.serve(tag, "release.json", json.as_bytes());
        self.serve(tag, "release.json.sig", sig.as_bytes());
    }

    fn gh_fails(&self, stderr: &str) {
        fs::write(self.root.join("serve").join("gh-stderr.txt"), stderr).unwrap();
    }

    fn calls(&self) -> Vec<String> {
        fs::read_to_string(self.root.join("serve").join("calls.log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn work(&self) -> PathBuf {
        self.root.join("work")
    }

    fn updater(
        &mut self,
        current: &str,
        key: &'static str,
        tools: Tools,
        launch: Launch,
    ) -> Arc<Updater> {
        let exe = std::env::current_exe().unwrap();
        let tools = Tools {
            gh: tools.gh.map(|_| exe.clone()),
            curl: tools.curl.map(|_| exe),
        };
        let mut config = Config::new(current.parse().unwrap(), self.work());
        config.public_key = key;
        config.tools = tools;
        config.manifest_time = Duration::from_secs(20);
        config.installer_time = Duration::from_secs(20);
        let (tx, rx) = mpsc::channel();
        self.launched = rx;
        Arc::new(Updater::new(
            config,
            Box::new(Host {
                statuses: self.statuses.clone(),
                launch,
                tx: Mutex::new(tx),
            }),
        ))
    }

    fn next(&self) -> String {
        self.launched
            .recv_timeout(Duration::from_secs(30))
            .expect("the installer thread reported")
    }

    /// Only empty or missing folders are left in the work folder.
    fn work_is_clean(&self) -> bool {
        fs::read_dir(self.work()).map_or(true, |d| d.count() == 0)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn gh() -> Tools {
    Tools {
        gh: Some(PathBuf::new()),
        curl: None,
    }
}

fn available(version: &str) -> UpdateStatus {
    UpdateStatus::Available {
        version: version.into(),
        notes: "Fixes".into(),
    }
}

fn error(code: Code) -> UpdateStatus {
    UpdateStatus::Error { code }
}

// The tests.

fn newer_signed_release_is_offered() {
    let mut rig = Rig::new("newer");
    rig.release("latest", STABLE_NEW, STABLE_NEW_SIG);
    let updater = rig.updater("1.1.0", TEST_KEY, gh(), Launch::Started);
    assert_eq!(updater.check(), available("1.2.0"));
    assert_eq!(
        rig.calls(),
        ["gh latest release.json,release.json.sig env=true"]
    );
    let seen = rig.statuses.lock().unwrap().clone();
    assert!(
        matches!(seen[0], UpdateStatus::Checking { checked_at: None }),
        "{seen:?}"
    );
    assert!(rig.work_is_clean(), "the check folder is removed");
}

fn older_or_same_release_is_current() {
    let mut rig = Rig::new("older");
    rig.release("latest", STABLE_OLD, STABLE_OLD_SIG);
    let updater = rig.updater("1.1.0", TEST_KEY, gh(), Launch::Started);
    assert!(matches!(
        updater.check(),
        UpdateStatus::Current {
            checked_at: Some(_)
        }
    ));
    // A replayed manifest for the running version offers nothing either.
    rig.release("latest", STABLE_NEW, STABLE_NEW_SIG);
    let updater = rig.updater("1.2.0", TEST_KEY, gh(), Launch::Started);
    assert!(matches!(updater.check(), UpdateStatus::Current { .. }));
}

fn bad_signatures_are_refused() {
    let mut rig = Rig::new("badsig");
    rig.release("latest", STABLE_NEW, STABLE_OLD_SIG);
    let updater = rig.updater("1.1.0", TEST_KEY, gh(), Launch::Started);
    assert_eq!(updater.check(), error(Code::BadSignature));
    rig.release("latest", STABLE_NEW, STABLE_NEW_SIG);
    let updater = rig.updater("1.1.0", OTHER_KEY, gh(), Launch::Started);
    assert_eq!(
        updater.check(),
        error(Code::BadSignature),
        "signed by a key we do not trust"
    );
    rig.release("latest", STABLE_NEW, "not a signature");
    let updater = rig.updater("1.1.0", TEST_KEY, gh(), Launch::Started);
    assert_eq!(updater.check(), error(Code::BadSignature));
    let big = vec![b' '; 70 * 1024];
    rig.serve("latest", "release.json", &big);
    assert_eq!(
        updater.check(),
        error(Code::BadSignature),
        "oversized manifest"
    );
}

fn testing_reads_its_own_tag_and_channel() {
    let mut rig = Rig::new("testing");
    rig.release("channel-testing", TESTING_NEW, TESTING_NEW_SIG);
    let updater = rig.updater("1.2.0-testing.1", TEST_KEY, gh(), Launch::Started);
    assert_eq!(updater.check(), available("1.2.0-testing.3"));
    assert_eq!(
        rig.calls(),
        ["gh channel-testing release.json,release.json.sig env=true"]
    );
    // A stable manifest signed and served under the testing tag is refused.
    rig.release("channel-testing", STABLE_NEW, STABLE_NEW_SIG);
    let updater = rig.updater("1.2.0-testing.1", TEST_KEY, gh(), Launch::Started);
    assert_eq!(updater.check(), error(Code::Invalid));
    // And stable never looks at testing.
    rig.release("latest", TESTING_NEW, TESTING_NEW_SIG);
    let updater = rig.updater("1.1.0", TEST_KEY, gh(), Launch::Started);
    assert_eq!(updater.check(), error(Code::Invalid));
}

fn failures_say_what_happened() {
    let mut rig = Rig::new("fail");
    let updater = rig.updater("1.1.0", TEST_KEY, gh(), Launch::Started);
    assert_eq!(
        updater.check(),
        error(Code::NotFound),
        "a logged in gh that finds nothing"
    );
    let none = Tools::default();
    let updater = rig.updater("1.1.0", TEST_KEY, none, Launch::Started);
    assert_eq!(updater.check(), error(Code::NoGh), "no tool at all");
    rig.gh_fails("dial tcp: lookup api.github.com: no such host");
    let updater = rig.updater("1.1.0", TEST_KEY, gh(), Launch::Started);
    assert_eq!(updater.check(), error(Code::Offline));
    rig.gh_fails("To get started with GitHub CLI, please run:  gh auth login");
    let both = Tools {
        gh: Some(PathBuf::new()),
        curl: Some(PathBuf::new()),
    };
    let updater = rig.updater("1.1.0", TEST_KEY, both, Launch::Started);
    assert_eq!(
        updater.check(),
        error(Code::NoGh),
        "curl gets 404, the release may be private"
    );
    assert!(rig
        .calls()
        .last()
        .unwrap()
        .starts_with("curl https://github.com/"));
}

fn curl_serves_when_gh_is_missing() {
    let mut rig = Rig::new("curl");
    rig.release("latest", STABLE_NEW, STABLE_NEW_SIG);
    let curl = Tools {
        gh: None,
        curl: Some(PathBuf::new()),
    };
    let updater = rig.updater("1.1.0", TEST_KEY, curl, Launch::Started);
    assert_eq!(updater.check(), available("1.2.0"));
    let base = format!("curl https://github.com/{REPO}/releases/latest/download");
    assert_eq!(
        rig.calls(),
        [
            format!("{base}/release.json"),
            format!("{base}/release.json.sig")
        ]
    );
}

fn a_failed_check_keeps_the_offer() {
    let mut rig = Rig::new("keep");
    rig.release("latest", STABLE_NEW, STABLE_NEW_SIG);
    let updater = rig.updater("1.1.0", TEST_KEY, gh(), Launch::Started);
    assert_eq!(updater.check(), available("1.2.0"));
    rig.gh_fails("dial tcp: i/o timeout");
    assert_eq!(updater.check(), available("1.2.0"));
}

fn installer_comes_from_the_tag_and_is_held() {
    let mut rig = Rig::new("install");
    rig.release("latest", STABLE_NEW, STABLE_NEW_SIG);
    rig.serve("v1.2.0", INSTALLER_NAME, INSTALLER);
    let updater = rig.updater("1.1.0", TEST_KEY, gh(), Launch::Started);
    assert!(updater.install().is_err(), "nothing offered yet");
    updater.check();
    rig.next();
    updater.install().unwrap();
    assert!(updater.install().is_err(), "one install at a time");
    assert_eq!(
        rig.next(),
        format!("launch {INSTALLER_NAME} held=true same=true")
    );
    assert_eq!(rig.next(), "launched");
    assert_eq!(
        rig.calls()[1],
        format!("gh v1.2.0 {INSTALLER_NAME} env=true")
    );
    let seen = rig.statuses.lock().unwrap().clone();
    let tail: Vec<_> = seen.iter().rev().take(2).rev().cloned().collect();
    assert_eq!(
        tail,
        [
            UpdateStatus::Downloading {
                version: "1.2.0".into()
            },
            UpdateStatus::Installing {
                version: "1.2.0".into()
            }
        ]
    );
}

fn a_changed_installer_never_starts() {
    let mut rig = Rig::new("tampered");
    rig.release("latest", STABLE_NEW, STABLE_NEW_SIG);
    let mut bytes = INSTALLER.to_vec();
    bytes[0] ^= 1;
    rig.serve("v1.2.0", INSTALLER_NAME, &bytes);
    let updater = rig.updater("1.1.0", TEST_KEY, gh(), Launch::Started);
    updater.check();
    rig.next();
    updater.install().unwrap();
    assert_eq!(
        rig.next(),
        format!("status {:?}", error(Code::BadSignature))
    );
    assert!(rig.work_is_clean(), "the bad installer is deleted");
    // Too long is refused the same way.
    rig.serve("v1.2.0", INSTALLER_NAME, &[INSTALLER, b"x"].concat());
    let updater = rig.updater("1.1.0", TEST_KEY, gh(), Launch::Started);
    updater.check();
    rig.next();
    updater.install().unwrap();
    assert!(rig.next().starts_with("status Error"));
}

fn a_declined_prompt_offers_again() {
    let mut rig = Rig::new("declined");
    rig.release("latest", STABLE_NEW, STABLE_NEW_SIG);
    rig.serve("v1.2.0", INSTALLER_NAME, INSTALLER);
    let updater = rig.updater("1.1.0", TEST_KEY, gh(), Launch::Cancelled);
    updater.check();
    rig.next();
    updater.install().unwrap();
    assert!(rig.next().starts_with("launch "));
    assert_eq!(rig.next(), format!("status {:?}", available("1.2.0")));
    assert!(rig.work_is_clean());
    let updater = rig.updater("1.1.0", TEST_KEY, gh(), Launch::Failed);
    updater.check();
    rig.next();
    updater.install().unwrap();
    rig.next();
    assert_eq!(rig.next(), format!("status {:?}", error(Code::Io)));
}
