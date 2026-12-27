//! The app's pipe server on real pipes, driven by the bridge's extension client. Tiny
//! Argon2 parameters, an in-memory device, a clock the tests move.
#![cfg(windows)]

use obskure_app::clipboard::fake::FakeBoard;
use obskure_app::clipboard::Clipboard;
use obskure_app::error::ApiError;
use obskure_app::pipe::{Bridge, BrowserStatus, Extension, PipeHost, PipeOptions};
use obskure_app::session::{AppState, Kdf, Parts, Session, Sink};
use obskure_bridge::client::{Client, ClientEvent, ClientOutput};
use obskure_bridge::frame::{read_frame, write_frame};
use obskure_bridge::ops::{CopyField, ErrorCode, Push, Reply, Request, Secret};
use obskure_bridge::pipe::{PipeCloser, PipeStream, PipeWriter};
use obskure_bridge::wire::HostHeader;
use obskure_bridge::PAIRING_TTL_MS;
use obskure_core::{Clock, ManualClock, MemoryDevice, Provider, Totp};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

const PASSWORD: &str = "correct horse battery staple velvet";
const WAIT: Duration = Duration::from_secs(10);

// The app around the bridge.

#[derive(Default)]
struct Host {
    shown: Mutex<Vec<Option<String>>>,
    status: Mutex<Option<BrowserStatus>>,
}

impl PipeHost for Host {
    fn show(&self, item: Option<&str>) {
        self.shown.lock().unwrap().push(item.map(str::to_owned));
    }
    fn browsers_changed(&self, status: BrowserStatus) {
        *self.status.lock().unwrap() = Some(status);
    }
}

#[derive(Default)]
struct ToBridge(OnceLock<Arc<Bridge>>);

impl Sink for ToBridge {
    fn state(&self, _: &AppState) {}
    fn items(&self) {
        if let Some(b) = self.0.get() {
            b.items_changed();
        }
    }
    fn opened(&self) {
        if let Some(b) = self.0.get() {
            b.vault_opened();
        }
    }
    fn locked(&self) {
        if let Some(b) = self.0.get() {
            b.vault_locked();
        }
    }
}

struct App {
    session: Arc<Session>,
    bridge: Arc<Bridge>,
    host: Arc<Host>,
    clock: Arc<ManualClock>,
    board: Arc<FakeBoard>,
    totp: Totp,
    pipe: String,
    dir: PathBuf,
    item: String,
}

impl Drop for App {
    fn drop(&mut self) {
        self.bridge.stop();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn unique(kind: &str) -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    format!(
        "obskure-test.app-{kind}.{}.{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

/// An open vault holding one login for example.com, served on a pipe of its own.
fn app_with(host_exe: Option<PathBuf>) -> App {
    let dir = std::env::temp_dir().join(unique("pipe"));
    std::fs::create_dir_all(&dir).unwrap();
    let clock = Arc::new(ManualClock::new(1_800_000_000_000));
    let board = Arc::new(FakeBoard::default());
    let sink = Arc::new(ToBridge::default());
    let session = Arc::new(Session::new(Parts {
        env: obskure_core::Env::new(Arc::new(MemoryDevice::new("memory:pipe")), clock.clone()),
        vault_path: dir.join("vault.obsk"),
        idle: Box::new(|| 0),
        provider: Box::new(|| Provider::Dpapi),
        sink: sink.clone(),
        clipboard: Arc::new(Clipboard::new(
            Box::new(board.clone()),
            clock.clone(),
            Box::new(|_| {}),
        )),
        version: "1.0.0".into(),
        kdf: Kdf::Test,
    }));
    let view = session.setup_begin(PASSWORD).unwrap();
    let totp = Totp::parse(view.secret()).unwrap();
    let key = session.setup_confirm(&totp.code(clock.now_ms())).unwrap();
    let groups = key.groups.as_strs();
    session
        .setup_finish([groups[key.ask[0]], groups[key.ask[1]]])
        .unwrap();
    let input = serde_json::from_value(serde_json::json!({
        "kind": "login", "title": "Example", "username": "ana", "urls": ["https://example.com"],
        "favorite": false, "password": "hunter2-hunter2"
    }))
    .unwrap();
    let item = session.save_item(input).unwrap().id;

    let host = Arc::new(Host::default());
    let options = PipeOptions {
        app_version: "1.0.0".into(),
        extension: Extension {
            path: dir.join("extension"),
            version: "0.1.0".into(),
        },
        host_exe,
    };
    let bridge = Bridge::new(session.clone(), host.clone(), &options);
    let _ = sink.0.set(bridge.clone());
    let pipe = format!(r"\\.\pipe\{}", unique("bridge"));
    bridge.start(&pipe).unwrap();
    App {
        session,
        bridge,
        host,
        clock,
        board,
        totp,
        pipe,
        dir,
        item,
    }
}

fn app() -> App {
    app_with(None)
}

impl App {
    fn unlock(&self) {
        self.session.unlock(PASSWORD).unwrap();
        self.clock.advance(30_000);
        self.session
            .verify_code(&self.totp.code(self.clock.now_ms()))
            .unwrap();
    }

    fn pending_code(&self) -> Option<String> {
        self.host
            .status
            .lock()
            .unwrap()
            .as_ref()?
            .pending
            .as_ref()
            .map(|p| p.code.clone())
    }

    /// Waits until the last browser status the app was told about satisfies `f`.
    fn status_until(&self, what: &str, f: impl Fn(&BrowserStatus) -> bool) {
        let end = Instant::now() + WAIT;
        while Instant::now() < end {
            if self.host.status.lock().unwrap().as_ref().is_some_and(&f) {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!(
            "browser status never showed {what}: {:?}",
            self.host.status.lock().unwrap()
        );
    }
}

// The extension.

enum Got {
    Frame(Vec<u8>),
    Closed,
}

struct Ext {
    client: Client,
    writer: PipeWriter,
    frames: Receiver<Got>,
    closed: bool,
    closer: PipeCloser,
}

/// Like the host exiting: the reader thread would otherwise keep the handle open.
impl Drop for Ext {
    fn drop(&mut self) {
        self.closer.close();
    }
}

impl Ext {
    /// Connects as the host would and says hello.
    fn connect(app: &App) -> Ext {
        let stream = PipeStream::connect(&app.pipe).unwrap();
        let closer = stream.closer();
        let (mut reader, mut writer) = stream.split();
        let (tx, frames) = mpsc::channel();
        thread::spawn(move || {
            while let Ok(Some(frame)) = read_frame(&mut reader) {
                if tx.send(Got::Frame(frame)).is_err() {
                    return;
                }
            }
            let _ = tx.send(Got::Closed);
        });
        let _ = write_frame(&mut writer, &HostHeader::new("chrome").to_json());
        let mut ext = Ext {
            client: Client::new("0.1.0", None),
            writer,
            frames,
            closed: false,
            closer,
        };
        let hello = ext.client.hello().unwrap();
        ext.send(&hello);
        ext
    }

    /// A write to a connection the app dropped fails; the next `event` says so.
    fn send(&mut self, frame: &[u8]) {
        let _ = write_frame(&mut self.writer, frame);
    }

    /// The next event, answering whatever the protocol answers on its own. None once the
    /// app closed the connection.
    fn event(&mut self) -> Option<ClientEvent> {
        loop {
            if self.closed {
                return None;
            }
            match self.frames.recv_timeout(WAIT).expect("the app answered") {
                Got::Closed => {
                    self.closed = true;
                    return None;
                }
                Got::Frame(frame) => {
                    let outputs = self.client.on_frame(&frame).expect("a valid frame");
                    let mut found = None;
                    for output in outputs {
                        match output {
                            ClientOutput::Send(frame) => self.send(&frame),
                            ClientOutput::Event(event) => found = Some(event),
                        }
                    }
                    if found.is_some() {
                        return found;
                    }
                }
            }
        }
    }

    fn expect(&mut self, want: ClientEvent) {
        assert_eq!(self.event(), Some(want));
    }

    fn pair(&mut self) -> String {
        assert!(matches!(self.event(), Some(ClientEvent::Unpaired { .. })));
        let pair = self.client.pair().unwrap();
        self.send(&pair);
        match self.event() {
            Some(ClientEvent::Code(code)) => code,
            other => panic!("expected a code, got {other:?}"),
        }
    }

    fn hello(&mut self) {
        let hello = self.client.hello().unwrap();
        self.send(&hello);
    }

    /// Sends a request and waits for its reply. Item pushes sent meanwhile are skipped.
    fn request(&mut self, request: Request) -> Result<Reply, ErrorCode> {
        let (i, frame) = self.client.request(&request).unwrap();
        self.send(&frame);
        loop {
            match self.event() {
                Some(ClientEvent::Push(Push::Items)) => {}
                Some(ClientEvent::Reply { i: got, result }) if got == i => return result,
                other => panic!("expected reply {i}, got {other:?}"),
            }
        }
    }

    /// Paired and in session.
    fn paired(app: &App) -> Ext {
        let mut ext = Ext::connect(app);
        let code = ext.pair();
        app.status_until("the prompt", |s| s.pending.is_some());
        assert_eq!(
            app.pending_code(),
            Some(code),
            "both sides show the same code"
        );
        app.bridge.answer(true).unwrap();
        assert!(matches!(ext.event(), Some(ClientEvent::Paired(_))));
        ext.hello();
        ext.expect(ClientEvent::Session);
        ext
    }
}

// The tests.

#[test]
fn pairs_and_answers_requests() {
    let app = app();
    let mut ext = Ext::paired(&app);
    assert_eq!(
        app.host.shown.lock().unwrap().first(),
        Some(&None),
        "the prompt brought the window up"
    );
    assert_eq!(
        app.session.pairings().len(),
        1,
        "the pairing is stored in the vault"
    );
    app.status_until("a connected browser", |s| {
        s.browsers.len() == 1 && s.browsers[0].connected
    });

    match ext.request(Request::Status) {
        Ok(Reply::Status { count, version, .. }) => {
            assert_eq!((count, version.as_str()), (1, "1.0.0"))
        }
        other => panic!("{other:?}"),
    }
    let url = "https://example.com/login".to_owned();
    match ext.request(Request::Match { url: url.clone() }) {
        Ok(Reply::Match { items }) => assert_eq!(items.len(), 1),
        other => panic!("{other:?}"),
    }
    match ext.request(Request::Fill {
        id: app.item.clone(),
        url: url.clone(),
    }) {
        Ok(Reply::Fill {
            username, password, ..
        }) => {
            assert_eq!(
                (username.as_str(), password.expose()),
                ("ana", "hunter2-hunter2")
            );
        }
        other => panic!("{other:?}"),
    }
    let elsewhere = ext.request(Request::Fill {
        id: app.item.clone(),
        url: "https://example.org/".into(),
    });
    assert_eq!(elsewhere, Err(ErrorCode::Mismatch));
    assert!(matches!(
        ext.request(Request::Copy {
            id: app.item.clone(),
            field: CopyField::Password
        }),
        Ok(Reply::Copy { .. })
    ));
    assert_eq!(app.board.text(), Some(("hunter2-hunter2".into(), true)));
    ext.request(Request::Open {
        id: Some(app.item.clone()),
    })
    .unwrap();
    assert_eq!(
        app.host.shown.lock().unwrap().last(),
        Some(&Some(app.item.clone()))
    );
}

#[test]
fn locking_reaches_the_connection_and_unlocking_reopens_it() {
    let app = app();
    let mut ext = Ext::paired(&app);
    app.session.lock();
    ext.expect(ClientEvent::Push(Push::Locked));
    app.status_until("no connected browser", |s| {
        s.browsers.iter().all(|b| !b.connected)
    });
    ext.hello();
    assert!(matches!(ext.event(), Some(ClientEvent::Locked { .. })));
    app.unlock();
    ext.expect(ClientEvent::Ready);
    ext.hello();
    ext.expect(ClientEvent::Session);
    // The extension can lock too.
    ext.request(Request::Lock).unwrap();
    assert!(!app.session.is_unlocked());
}

#[test]
fn item_changes_are_pushed() {
    let app = app();
    let mut ext = Ext::paired(&app);
    let input = serde_json::from_value(serde_json::json!({
        "kind": "login", "title": "Other", "username": "bo", "urls": ["https://other.example"],
        "favorite": false, "password": "another-password-1"
    }))
    .unwrap();
    app.session.save_item(input).unwrap();
    ext.expect(ClientEvent::Push(Push::Items));
}

#[test]
fn one_pairing_prompt_at_a_time() {
    let app = app();
    let mut first = Ext::connect(&app);
    let code = first.pair();
    app.status_until("the first prompt", |s| s.pending.is_some());
    let mut second = Ext::connect(&app);
    assert!(matches!(second.event(), Some(ClientEvent::Unpaired { .. })));
    let pair = second.client.pair().unwrap();
    second.send(&pair);
    // The second request is refused at once; the first prompt is untouched.
    let mut refused = false;
    while let Some(event) = second.event() {
        refused |= event == ClientEvent::Denied;
    }
    assert!(refused, "the second pairing request was denied");
    assert_eq!(app.pending_code(), Some(code));
    app.bridge.answer(true).unwrap();
    assert!(matches!(first.event(), Some(ClientEvent::Paired(_))));
}

#[test]
fn a_closed_connection_takes_its_prompt_away() {
    let app = app();
    let mut ext = Ext::connect(&app);
    ext.pair();
    app.status_until("the prompt", |s| s.pending.is_some());
    drop(ext);
    app.status_until("no prompt", |s| s.pending.is_none());
    assert_eq!(app.bridge.answer(true), Err(ApiError::EXPIRED));
    assert!(app.session.pairings().is_empty());
}

#[test]
fn an_unanswered_prompt_expires() {
    let app = app();
    let mut ext = Ext::connect(&app);
    ext.pair();
    app.status_until("the prompt", |s| s.pending.is_some());
    app.clock.advance(PAIRING_TTL_MS + 1);
    ext.expect(ClientEvent::Denied);
    assert_eq!(ext.event(), None, "the connection closes");
    app.status_until("no prompt", |s| s.pending.is_none());
}

#[test]
fn a_denied_prompt_stores_nothing() {
    let app = app();
    let mut ext = Ext::connect(&app);
    ext.pair();
    app.status_until("the prompt", |s| s.pending.is_some());
    app.bridge.answer(false).unwrap();
    ext.expect(ClientEvent::Denied);
    assert!(app.session.pairings().is_empty());
}

#[test]
fn forgetting_a_browser_drops_its_connection() {
    let app = app();
    let mut ext = Ext::paired(&app);
    let id = app.session.pairings()[0].id.clone();
    app.bridge.forget(&id).unwrap();
    assert_eq!(ext.event(), None, "the connection closes");
    assert!(app.session.pairings().is_empty());
    // Coming back it is a stranger.
    let mut again = Ext::connect(&app);
    assert!(matches!(again.event(), Some(ClientEvent::Unpaired { .. })));
}

#[test]
fn release_builds_serve_only_the_host() {
    let cmd = PathBuf::from(std::env::var("SystemRoot").unwrap()).join(r"System32\cmd.exe");
    let app = app_with(Some(cmd));
    let mut ext = Ext::connect(&app);
    assert_eq!(
        ext.event(),
        None,
        "this test is not obskure-host.exe, so it is dropped"
    );
    let app = app_with(Some(std::env::current_exe().unwrap()));
    let mut ext = Ext::connect(&app);
    assert!(matches!(ext.event(), Some(ClientEvent::Unpaired { .. })));
}

#[test]
fn a_client_that_never_reads_cannot_stall_the_others() {
    let app = app();
    let mut ext = Ext::paired(&app);
    // Any program of this user can start the host: this one floods the app with hellos
    // and never reads the answers, so the app's writes to it stop completing.
    let stalled = PipeStream::connect(&app.pipe).unwrap();
    let closer = stalled.closer();
    let (_reader, mut writer) = stalled.split();
    thread::spawn(move || {
        let _ = write_frame(&mut writer, &HostHeader::new("chrome").to_json());
        let hello = br#"{"t":"hello","v":1,"ext":"0.1.0","nonce":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="}"#;
        for _ in 0..5_000 {
            if write_frame(&mut writer, hello).is_err() {
                return;
            }
        }
    });
    thread::sleep(Duration::from_millis(500));
    app.session.lock();
    ext.expect(ClientEvent::Push(Push::Locked));
    app.unlock();
    ext.expect(ClientEvent::Ready);
    closer.close();
}

/// A login for `https://site{n}.com`, saved in the app.
fn add_site(app: &App, n: usize) -> String {
    let input = serde_json::from_value(serde_json::json!({
        "kind": "login", "title": format!("Site {n}"), "username": "ana",
        "urls": [format!("https://site{n}.com")], "favorite": false, "password": "Pa55-word"
    }))
    .unwrap();
    app.session.save_item(input).unwrap().id
}

#[test]
fn quitting_tells_every_connection() {
    let app = app();
    let mut paired = Ext::paired(&app);
    let mut stranger = Ext::connect(&app);
    assert!(matches!(
        stranger.event(),
        Some(ClientEvent::Unpaired { .. })
    ));
    app.bridge.quit();
    for ext in [&mut paired, &mut stranger] {
        ext.expect(ClientEvent::Quit);
        assert_eq!(ext.event(), None, "the connection closes");
    }
}

#[test]
fn an_automatic_save_is_taken_back_only_by_its_browser() {
    let app = app();
    let mut mine = Ext::paired(&app);
    app.status_until("the first prompt gone", |s| s.pending.is_none());
    let mut other = Ext::paired(&app);
    let url = "https://shop.com/login".to_owned();
    let check = mine.request(Request::Check {
        url: url.clone(),
        username: "ana".into(),
        password: Secret::new("Shop-Pa55"),
    });
    assert!(
        matches!(check, Ok(Reply::Check { auto: true, .. })),
        "{check:?}"
    );
    let save = |auto: bool, url: &str| Request::Save {
        url: url.into(),
        title: String::new(),
        username: "ana".into(),
        password: Secret::new("Shop-Pa55"),
        id: None,
        auto,
    };
    assert_eq!(
        mine.request(save(true, "http://shop.com/")),
        Err(ErrorCode::Busy),
        "an http page asks first"
    );
    let id = match mine.request(save(true, &url)) {
        Ok(Reply::Save { id }) => id,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        other.request(Request::Undo { id: id.clone() }),
        Err(ErrorCode::Invalid)
    );
    assert_eq!(app.session.list_items().unwrap().len(), 2);
    assert_eq!(
        mine.request(Request::Undo { id: id.clone() }),
        Ok(Reply::Undo {})
    );
    assert_eq!(app.session.list_items().unwrap().len(), 1);
    assert_eq!(
        mine.request(Request::Undo {
            id: app.item.clone()
        }),
        Err(ErrorCode::Invalid),
        "an item it never saved"
    );
    assert_eq!(mine.request(Request::Undo { id }), Err(ErrorCode::Invalid));
}

#[test]
fn a_browser_collecting_logins_locks_the_app() {
    let app = app();
    let mut ext = Ext::paired(&app);
    let ids: Vec<String> = (0..10).map(|n| add_site(&app, n)).collect();
    let fill = |id: &str, n: usize| Request::Fill {
        id: id.to_owned(),
        url: format!("https://site{n}.com/"),
    };
    for (n, id) in ids[..9].iter().enumerate() {
        assert!(ext.request(fill(id, n)).is_ok());
    }
    let example = Request::Otp {
        id: app.item.clone(),
        url: "https://example.com/".into(),
    };
    // The example login has no code: refused before it counts.
    assert_eq!(ext.request(example), Err(ErrorCode::NotFound));
    let example = Request::Fill {
        id: app.item.clone(),
        url: "https://example.com/".into(),
    };
    assert!(ext.request(example).is_ok(), "the tenth");
    assert_eq!(ext.request(fill(&ids[9], 9)), Err(ErrorCode::Locked));
    assert!(!app.session.is_unlocked());
    assert!(app.session.state().locked_by_guard);
    ext.expect(ClientEvent::Push(Push::Locked));
}

#[test]
fn copying_passwords_counts_like_filling() {
    let app = app();
    let mut ext = Ext::paired(&app);
    let ids: Vec<String> = (0..10).map(|n| add_site(&app, n)).collect();
    let copy = |id: &str, field: CopyField| Request::Copy {
        id: id.to_owned(),
        field,
    };
    for id in &ids {
        assert!(ext.request(copy(id, CopyField::Username)).is_ok());
    }
    assert!(app.session.is_unlocked(), "usernames are not logins");
    for id in &ids {
        assert!(ext.request(copy(id, CopyField::Password)).is_ok());
    }
    assert_eq!(
        ext.request(copy(&app.item, CopyField::Password)),
        Err(ErrorCode::Locked),
        "the eleventh"
    );
    assert!(app.session.state().locked_by_guard);
    ext.expect(ClientEvent::Push(Push::Locked));
}

#[test]
fn emails_and_generated_passwords() {
    let app = app();
    let mut ext = Ext::paired(&app);
    let url = "https://shop.com/signup".to_owned();
    assert_eq!(
        ext.request(Request::Emails { url: url.clone() }),
        Ok(Reply::Emails {
            default: None,
            emails: vec![]
        })
    );
    app.session
        .set_vault_settings(&obskure_core::SettingsPatch {
            default_email: Some("ana@example.com".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        ext.request(Request::Emails { url: url.clone() }),
        Ok(Reply::Emails {
            default: Some("ana@example.com".into()),
            emails: vec![]
        })
    );
    let generate = |url: Option<String>| Request::Generate {
        length: Some(24),
        symbols: None,
        url,
    };
    let made = match ext.request(generate(Some(url))) {
        Ok(Reply::Generate { password }) => password,
        other => panic!("{other:?}"),
    };
    assert_eq!(made.expose().chars().count(), 24);
    let loose = match ext.request(generate(None)) {
        Ok(Reply::Generate { password }) => password,
        other => panic!("{other:?}"),
    };
    let kept = app.session.list_generated().unwrap();
    assert_eq!(kept.len(), 1, "only the one made for a page");
    assert_eq!(kept[0].host, "shop.com");
    assert_eq!(
        app.session.reveal_generated(&kept[0].id).unwrap().as_str(),
        made.expose()
    );
    assert_eq!(
        ext.request(generate(Some("javascript:alert(1)".into()))),
        Err(ErrorCode::Invalid)
    );

    // From the popup: made for no page, kept once it goes into one.
    let keep = |password: &str| Request::Keep {
        url: "https://forum.example/join".into(),
        password: Secret::new(password),
    };
    assert_eq!(
        ext.request(keep("chosen by the browser")),
        Err(ErrorCode::Invalid),
        "only what this app generated"
    );
    assert_eq!(ext.request(keep(loose.expose())), Ok(Reply::Keep {}));
    assert_eq!(
        ext.request(keep(loose.expose())),
        Err(ErrorCode::Invalid),
        "once"
    );
    let kept = app.session.list_generated().unwrap();
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0].host, "forum.example");
    assert_eq!(
        app.session.reveal_generated(&kept[0].id).unwrap().as_str(),
        loose.expose()
    );
}
