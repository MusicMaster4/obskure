//! `obskure-host.exe` end to end: real stdio, real pipes, a fake app.
//!
//! This binary has its own `main` because it doubles as the fake `obskure.exe` the host
//! starts with `--background`. Test names can be given as filters on the command line.

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    if std::env::args().any(|a| a == "--background") {
        return windows_only::fake_app_main();
    }
    windows_only::run_tests()
}

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
mod windows_only {
    use obskure_bridge::client::{Client, ClientEvent, ClientOutput};
    use obskure_bridge::crypto::PairKey;
    use obskure_bridge::frame::{read_frame, write_frame, MAX_FRAME};
    use obskure_bridge::ops::{ErrorCode, OpKind, Push, Reply, Request};
    use obskure_bridge::pipe::{PipeListener, PipeStream};
    use obskure_bridge::server::{CloseReason, Keyring, Output, Server, ServerConfig};
    use obskure_bridge::wire::{AppFrame, HostHeader};
    use obskure_bridge::EXTENSION_ORIGIN;
    use obskure_host::browser::browser_name;
    use std::collections::{HashMap, VecDeque};
    use std::io::Write;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{Child, ChildStdin, Command, ExitCode, Stdio};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc::{self, Receiver};
    use std::sync::Mutex;
    use std::thread;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    const HOST: &str = env!("CARGO_BIN_EXE_obskure-host");
    const WAIT: Duration = Duration::from_secs(10);

    type Test = (&'static str, fn());

    /// Debug hosts take `OBSKURE_PIPE` and skip the server image check.
    fn debug_tests() -> Vec<Test> {
        vec![
            (
                "relays_a_full_session_through_cmd",
                relays_a_full_session_through_cmd,
            ),
            ("exits_when_the_app_closes", exits_when_the_app_closes),
            ("refuses_other_origins", refuses_other_origins),
            (
                "drops_oversized_frames_from_the_browser",
                drops_oversized_frames_from_the_browser,
            ),
            (
                "drops_oversized_frames_from_the_app",
                drops_oversized_frames_from_the_app,
            ),
            ("forwards_no_partial_frame", forwards_no_partial_frame),
            (
                "offline_when_the_app_cannot_start",
                offline_when_the_app_cannot_start,
            ),
            (
                "starts_the_app_and_leaks_no_handles",
                starts_the_app_and_leaks_no_handles,
            ),
            ("offline_after_ten_seconds", offline_after_ten_seconds),
        ]
    }

    /// Release hosts use the real pipe name and check the server image. Run with
    /// `cargo test --release -p obskure-host --test e2e`.
    fn release_tests() -> Vec<Test> {
        vec![
            (
                "release_refuses_a_server_that_is_not_the_app",
                release_refuses_a_server_that_is_not_the_app,
            ),
            (
                "release_talks_to_the_app_beside_it",
                release_talks_to_the_app_beside_it,
            ),
        ]
    }

    pub fn run_tests() -> ExitCode {
        let tests = if cfg!(debug_assertions) {
            debug_tests()
        } else {
            release_tests()
        };
        let filters: Vec<String> = std::env::args()
            .skip(1)
            .filter(|a| !a.starts_with('-'))
            .collect();
        let chosen: Vec<Test> = tests
            .into_iter()
            .filter(|(name, _)| {
                filters.is_empty() || filters.iter().any(|f| name.contains(f.as_str()))
            })
            .collect();
        println!("running {} tests", chosen.len());
        // Debug tests each have their own pipe and run together. Release tests share the
        // real pipe name, so they take turns.
        let together = cfg!(debug_assertions);
        let mut running = Vec::new();
        let mut failed = 0;
        let mut report = |name: &str, handle: thread::JoinHandle<()>| {
            let ok = handle.join().is_ok();
            failed += usize::from(!ok);
            println!("test {name} ... {}", if ok { "ok" } else { "FAILED" });
        };
        for (name, f) in chosen {
            let handle = thread::spawn(f);
            if together {
                running.push((name, handle));
            } else {
                report(name, handle);
            }
        }
        for (name, handle) in running {
            report(name, handle);
        }
        println!(
            "test result: {}. {failed} failed",
            if failed == 0 { "ok" } else { "FAILED" }
        );
        if failed == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        }
    }

    // The fake app

    #[derive(Default)]
    struct Keys(Mutex<HashMap<String, PairKey>>);

    struct Snapshot(HashMap<String, PairKey>);

    impl Keyring for Snapshot {
        fn is_locked(&self) -> bool {
            false
        }
        fn key(&self, id: &str) -> Option<PairKey> {
            self.0.get(id).cloned()
        }
    }

    struct Served {
        header: HostHeader,
        requests: Vec<OpKind>,
        closed: Option<CloseReason>,
    }

    fn now() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
    }

    /// Serves one connection the way the app would, allowing every pairing.
    fn serve(mut stream: PipeStream, keys: &Keys) -> Served {
        let header_bytes = read_frame(&mut stream).unwrap().expect("header first");
        let header: HostHeader = serde_json::from_slice(&header_bytes).unwrap();
        let mut server = Server::new(ServerConfig {
            app_version: "0.1.0".into(),
            ext_version: "1.0.4".into(),
        });
        let snapshot = || Snapshot(keys.0.lock().unwrap().clone());
        assert!(server
            .on_frame(&header_bytes, now(), &snapshot())
            .is_empty());
        let mut requests = Vec::new();
        while let Ok(Some(frame)) = read_frame(&mut stream) {
            let mut queue: VecDeque<Output> = server.on_frame(&frame, now(), &snapshot()).into();
            while let Some(output) = queue.pop_front() {
                match output {
                    Output::Send(bytes) => write_frame(&mut stream, &bytes).unwrap(),
                    Output::Pairing(_) => queue.extend(server.answer(true, now())),
                    Output::Paired(new) => {
                        keys.0.lock().unwrap().insert(new.id, new.key);
                    }
                    Output::Request(incoming) => {
                        let (i, request) = incoming.into_parts();
                        requests.push(request.kind());
                        let reply = match request {
                            Request::Status => Ok(Reply::Status {
                                version: "0.1.0".into(),
                                ext: "1.0.4".into(),
                                count: 1,
                                autofill: true,
                            }),
                            _ => Err(ErrorCode::NotFound),
                        };
                        queue.extend(server.reply(i, reply).unwrap());
                        queue.extend(server.push(&Push::Items));
                    }
                    Output::Close(reason) => {
                        return Served {
                            header,
                            requests,
                            closed: Some(reason),
                        }
                    }
                    _ => {}
                }
            }
        }
        Served {
            header,
            requests,
            closed: None,
        }
    }

    /// `obskure.exe --background` as started by the host, in a test folder.
    pub fn fake_app_main() -> ExitCode {
        // Never outlive the test run, whatever happens.
        thread::spawn(|| {
            thread::sleep(Duration::from_secs(60));
            std::process::exit(9);
        });
        let dir = PathBuf::from(std::env::var_os("OBSKURE_FAKE_DIR").expect("test folder"));
        let cwd = std::env::current_dir().unwrap();
        let args: Vec<String> = std::env::args().skip(1).collect();
        let started = format!(
            "{}\n{}\n{}",
            std::process::id(),
            cwd.display(),
            args.join(" ")
        );
        std::fs::write(dir.join("started"), started).unwrap();
        if std::env::var("OBSKURE_FAKE_APP").as_deref() == Ok("silent") {
            thread::sleep(Duration::from_secs(11));
        } else {
            let pipe = std::env::var("OBSKURE_PIPE").unwrap();
            let mut listener = PipeListener::bind(&pipe).unwrap();
            if let Ok(Some(stream)) = listener.accept() {
                let served = serve(stream, &Keys::default());
                std::fs::write(dir.join("served"), format!("{:?}", served.requests)).unwrap();
            }
            // Linger, so the test can see the host's stdout close while we still run.
            thread::sleep(Duration::from_secs(3));
        }
        std::fs::write(dir.join("done"), "").unwrap();
        ExitCode::SUCCESS
    }

    // Driving the host

    enum Item {
        Frame(Vec<u8>),
        End,
        Garbage(String),
    }

    struct Host {
        child: Child,
        stdin: Option<ChildStdin>,
        items: Receiver<Item>,
    }

    impl Host {
        fn start(exe: &Path, origin: Option<&str>, via_cmd: bool, env: &[(&str, &str)]) -> Host {
            let mut command = if via_cmd {
                // As Chrome does it: cmd.exe /d /s /c ""host.exe" origin --parent-window=0"
                let mut c = Command::new("cmd.exe");
                c.args(["/d", "/s", "/c"]);
                c.raw_arg(format!(
                    "\"\"{}\" {} --parent-window=0\"",
                    exe.display(),
                    origin.unwrap_or("")
                ));
                c
            } else {
                let mut c = Command::new(exe);
                c.args(origin);
                c
            };
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            for (k, v) in env {
                command.env(k, v);
            }
            let mut child = command.spawn().unwrap();
            let mut stdout = child.stdout.take().unwrap();
            let (tx, items) = mpsc::channel();
            thread::spawn(move || loop {
                let item = match read_frame(&mut stdout) {
                    Ok(Some(frame)) => Item::Frame(frame),
                    Ok(None) => Item::End,
                    Err(e) => Item::Garbage(e.to_string()),
                };
                let last = !matches!(item, Item::Frame(_));
                if tx.send(item).is_err() || last {
                    return;
                }
            });
            Host {
                stdin: child.stdin.take(),
                child,
                items,
            }
        }

        fn send(&mut self, body: &[u8]) {
            write_frame(self.stdin.as_mut().unwrap(), body).unwrap();
        }

        fn send_raw(&mut self, bytes: &[u8]) {
            let stdin = self.stdin.as_mut().unwrap();
            stdin.write_all(bytes).unwrap();
            stdin.flush().unwrap();
        }

        fn close_stdin(&mut self) {
            self.stdin.take();
        }

        fn next(&self, limit: Duration) -> Item {
            self.items
                .recv_timeout(limit)
                .expect("host said nothing in time")
        }

        fn frame(&self) -> Vec<u8> {
            match self.next(WAIT) {
                Item::Frame(f) => f,
                Item::End => panic!("stdout ended"),
                Item::Garbage(e) => panic!("not a frame on stdout: {e}"),
            }
        }

        /// stdout closes cleanly, with nothing but whole frames before.
        fn expect_end(&self, limit: Duration) {
            match self.next(limit) {
                Item::End => {}
                Item::Frame(f) => panic!("unexpected frame {}", String::from_utf8_lossy(&f)),
                Item::Garbage(e) => panic!("not a frame on stdout: {e}"),
            }
        }

        fn exit_code(&mut self, limit: Duration) -> i32 {
            let deadline = Instant::now() + limit;
            loop {
                if let Some(status) = self.child.try_wait().unwrap() {
                    return status.code().unwrap();
                }
                assert!(Instant::now() < deadline, "host still running");
                thread::sleep(Duration::from_millis(20));
            }
        }
    }

    impl Drop for Host {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    fn unique_pipe() -> String {
        static N: AtomicU32 = AtomicU32::new(0);
        format!(
            r"\\.\pipe\obskure-test.host.{}.{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        )
    }

    /// Feeds the next frame from the host to the client and sends whatever it answers.
    fn step(host: &mut Host, client: &mut Client) -> Vec<ClientEvent> {
        let outputs = client.on_frame(&host.frame()).unwrap();
        let mut events = Vec::new();
        for output in outputs {
            match output {
                ClientOutput::Send(bytes) => host.send(&bytes),
                ClientOutput::Event(e) => events.push(e),
            }
        }
        events
    }

    /// Pairs, then opens a session, all through the host.
    fn handshake(host: &mut Host) -> Client {
        let mut client = Client::new("1.0.4", None);
        host.send(&client.hello().unwrap());
        assert!(matches!(
            step(host, &mut client)[..],
            [ClientEvent::Unpaired { .. }]
        ));
        host.send(&client.pair().unwrap());
        assert!(matches!(
            step(host, &mut client)[..],
            [ClientEvent::Code(_)]
        ));
        assert!(matches!(
            step(host, &mut client)[..],
            [ClientEvent::Paired(_)]
        ));
        host.send(&client.hello().unwrap());
        assert!(
            step(host, &mut client).is_empty(),
            "challenge answered with a proof"
        );
        assert_eq!(step(host, &mut client), vec![ClientEvent::Session]);
        client
    }

    fn status_round_trip(host: &mut Host, client: &mut Client) {
        let (i, frame) = client.request(&Request::Status).unwrap();
        host.send(&frame);
        let events = step(host, client);
        assert!(
            matches!(&events[..], [ClientEvent::Reply { i: got, result: Ok(Reply::Status { .. }) }] if *got == i)
        );
        assert_eq!(step(host, client), vec![ClientEvent::Push(Push::Items)]);
    }

    /// A folder in %TEMP% removed on drop.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Folder {
            static N: AtomicU32 = AtomicU32::new(0);
            let path = std::env::temp_dir().join(format!(
                "obskure-host-e2e-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&path).unwrap();
            Folder(path)
        }

        fn wait_for(&self, file: &str, limit: Duration) -> bool {
            let deadline = Instant::now() + limit;
            while Instant::now() < deadline {
                if self.0.join(file).exists() {
                    return true;
                }
                thread::sleep(Duration::from_millis(50));
            }
            false
        }

        /// Stops a fake app that did not finish, by the pid it wrote.
        fn stop_app(&self) {
            if self.wait_for("done", Duration::from_secs(20)) {
                return;
            }
            if let Some(pid) = std::fs::read_to_string(self.0.join("started"))
                .ok()
                .and_then(|s| s.lines().next().map(str::to_owned))
            {
                let _ = Command::new("taskkill")
                    .args(["/F", "/PID", &pid])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            if self.0.join("started").exists() {
                self.stop_app();
            }
            for _ in 0..50 {
                if std::fs::remove_dir_all(&self.0).is_ok() {
                    return;
                }
                thread::sleep(Duration::from_millis(100));
            }
        }
    }

    fn host_copy_in(folder: &Folder, with_app: bool) -> PathBuf {
        let host = folder.0.join("obskure-host.exe");
        std::fs::copy(HOST, &host).unwrap();
        if with_app {
            std::fs::copy(
                std::env::current_exe().unwrap(),
                folder.0.join("obskure.exe"),
            )
            .unwrap();
        }
        host
    }

    // The tests

    fn relays_a_full_session_through_cmd() {
        let pipe = unique_pipe();
        let mut listener = PipeListener::bind(&pipe).unwrap();
        let app =
            thread::spawn(move || serve(listener.accept().unwrap().unwrap(), &Keys::default()));
        let mut host = Host::start(
            Path::new(HOST),
            Some(EXTENSION_ORIGIN),
            true,
            &[("OBSKURE_PIPE", &pipe)],
        );

        let mut client = handshake(&mut host);
        status_round_trip(&mut host, &mut client);
        host.send(&client.open());

        host.close_stdin();
        assert_eq!(host.exit_code(Duration::from_secs(5)), 0);
        host.expect_end(Duration::from_secs(5));
        let served = app.join().unwrap();
        assert_eq!(served.header.host, 1);
        assert_eq!(served.header.origin, EXTENSION_ORIGIN);
        // cmd.exe is skipped: the "browser" is this test binary.
        let me = std::env::current_exe().unwrap();
        assert_eq!(
            served.header.browser,
            browser_name(&me.file_name().unwrap().to_string_lossy())
        );
        assert_eq!(served.requests, vec![OpKind::Status]);
        assert_eq!(served.closed, None);
    }

    fn exits_when_the_app_closes() {
        let pipe = unique_pipe();
        let mut listener = PipeListener::bind(&pipe).unwrap();
        let app = thread::spawn(move || {
            let mut stream = listener.accept().unwrap().unwrap();
            read_frame(&mut stream).unwrap().unwrap();
            write_frame(&mut stream, &AppFrame::Ready.to_json()).unwrap();
        });
        let mut host = Host::start(
            Path::new(HOST),
            Some(EXTENSION_ORIGIN),
            false,
            &[("OBSKURE_PIPE", &pipe)],
        );
        app.join().unwrap();
        assert_eq!(host.frame(), AppFrame::Ready.to_json());
        // stdin stays open: the host has to end its own blocked read.
        let since = Instant::now();
        assert_eq!(host.exit_code(Duration::from_secs(5)), 0);
        assert!(
            since.elapsed() < Duration::from_millis(1500),
            "took {:?}",
            since.elapsed()
        );
        host.expect_end(Duration::from_secs(2));
    }

    fn refuses_other_origins() {
        let pipe = unique_pipe();
        let mut listener = PipeListener::bind(&pipe).unwrap();
        let stopper = listener.stopper();
        let app = thread::spawn(move || listener.accept().unwrap().is_none());
        let other = "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/";
        let longer = format!("{EXTENSION_ORIGIN}x");
        for origin in [
            Some(other),
            Some(longer.as_str()),
            Some("hjeamaeppfbienbpfalmjlajogcadadp"),
            None,
        ] {
            let mut host = Host::start(Path::new(HOST), origin, false, &[("OBSKURE_PIPE", &pipe)]);
            assert_eq!(
                host.exit_code(Duration::from_secs(5)),
                i32::from(obskure_host::exit::WRONG_ORIGIN)
            );
            host.expect_end(Duration::from_secs(2));
        }
        stopper.stop();
        assert!(app.join().unwrap(), "the pipe was never opened");
    }

    fn drops_oversized_frames_from_the_browser() {
        let pipe = unique_pipe();
        let mut listener = PipeListener::bind(&pipe).unwrap();
        let app = thread::spawn(move || {
            let mut stream = listener.accept().unwrap().unwrap();
            read_frame(&mut stream).unwrap().unwrap();
            read_frame(&mut stream).unwrap().is_none()
        });
        let mut host = Host::start(
            Path::new(HOST),
            Some(EXTENSION_ORIGIN),
            false,
            &[("OBSKURE_PIPE", &pipe)],
        );
        let mut raw = ((MAX_FRAME + 1) as u32).to_le_bytes().to_vec();
        raw.extend_from_slice(b"{\"t\":\"open\"}");
        host.send_raw(&raw);
        assert_eq!(host.exit_code(Duration::from_secs(5)), 0);
        host.expect_end(Duration::from_secs(2));
        assert!(
            app.join().unwrap(),
            "nothing after the header reached the app"
        );
    }

    fn drops_oversized_frames_from_the_app() {
        let pipe = unique_pipe();
        let mut listener = PipeListener::bind(&pipe).unwrap();
        let app = thread::spawn(move || {
            let mut stream = listener.accept().unwrap().unwrap();
            read_frame(&mut stream).unwrap().unwrap();
            let mut raw = (2 * MAX_FRAME as u32).to_le_bytes().to_vec();
            raw.extend_from_slice(&[b'x'; 100]);
            stream.write_all(&raw).unwrap();
            read_frame(&mut stream).unwrap().is_none()
        });
        let mut host = Host::start(
            Path::new(HOST),
            Some(EXTENSION_ORIGIN),
            false,
            &[("OBSKURE_PIPE", &pipe)],
        );
        assert_eq!(host.exit_code(Duration::from_secs(5)), 0);
        host.expect_end(Duration::from_secs(2));
        assert!(app.join().unwrap(), "the host closed its end");
    }

    fn forwards_no_partial_frame() {
        let pipe = unique_pipe();
        let mut listener = PipeListener::bind(&pipe).unwrap();
        let app = thread::spawn(move || {
            let mut stream = listener.accept().unwrap().unwrap();
            read_frame(&mut stream).unwrap().unwrap();
            read_frame(&mut stream).unwrap().is_none()
        });
        let mut host = Host::start(
            Path::new(HOST),
            Some(EXTENSION_ORIGIN),
            false,
            &[("OBSKURE_PIPE", &pipe)],
        );
        let mut raw = 100u32.to_le_bytes().to_vec();
        raw.extend_from_slice(b"{\"t\":\"op");
        host.send_raw(&raw);
        host.close_stdin();
        assert_eq!(host.exit_code(Duration::from_secs(5)), 0);
        host.expect_end(Duration::from_secs(2));
        assert!(app.join().unwrap());
    }

    fn offline_when_the_app_cannot_start() {
        let folder = Folder::new();
        let host_exe = host_copy_in(&folder, false);
        let since = Instant::now();
        let mut host = Host::start(
            &host_exe,
            Some(EXTENSION_ORIGIN),
            false,
            &[("OBSKURE_PIPE", &unique_pipe())],
        );
        assert_eq!(host.frame(), br#"{"t":"offline"}"#);
        assert!(
            since.elapsed() < Duration::from_secs(3),
            "took {:?}",
            since.elapsed()
        );
        host.expect_end(Duration::from_secs(2));
        assert_eq!(
            host.exit_code(Duration::from_secs(2)),
            i32::from(obskure_host::exit::OFFLINE)
        );
    }

    fn starts_the_app_and_leaks_no_handles() {
        let folder = Folder::new();
        let host_exe = host_copy_in(&folder, true);
        let pipe = unique_pipe();
        let dir = folder.0.to_string_lossy().into_owned();
        let env = [
            ("OBSKURE_PIPE", pipe.as_str()),
            ("OBSKURE_FAKE_APP", "serve"),
            ("OBSKURE_FAKE_DIR", dir.as_str()),
        ];
        let mut host = Host::start(&host_exe, Some(EXTENSION_ORIGIN), true, &env);

        let mut client = handshake(&mut host);
        status_round_trip(&mut host, &mut client);
        host.close_stdin();
        assert_eq!(host.exit_code(Duration::from_secs(5)), 0);
        // The app is still running, and yet stdout closes: it did not inherit our pipes.
        host.expect_end(Duration::from_secs(2));
        assert!(
            !folder.0.join("done").exists(),
            "the fake app is still alive here"
        );

        let started = std::fs::read_to_string(folder.0.join("started")).unwrap();
        let lines: Vec<&str> = started.lines().collect();
        assert!(
            std::fs::canonicalize(lines[1]).unwrap() == std::fs::canonicalize(&folder.0).unwrap()
        );
        assert_eq!(lines[2], "--background");
        assert!(folder.wait_for("done", Duration::from_secs(15)));
        assert_eq!(
            std::fs::read_to_string(folder.0.join("served")).unwrap(),
            "[Status]"
        );
    }

    fn offline_after_ten_seconds() {
        let folder = Folder::new();
        let host_exe = host_copy_in(&folder, true);
        let dir = folder.0.to_string_lossy().into_owned();
        let pipe = unique_pipe();
        let env = [
            ("OBSKURE_PIPE", pipe.as_str()),
            ("OBSKURE_FAKE_APP", "silent"),
            ("OBSKURE_FAKE_DIR", dir.as_str()),
        ];
        let since = Instant::now();
        let mut host = Host::start(&host_exe, Some(EXTENSION_ORIGIN), false, &env);
        match host.next(Duration::from_secs(15)) {
            Item::Frame(f) => assert_eq!(f, br#"{"t":"offline"}"#),
            _ => panic!("expected offline"),
        }
        let took = since.elapsed();
        assert!(
            took >= Duration::from_millis(9900) && took < Duration::from_secs(13),
            "took {took:?}"
        );
        assert!(folder.0.join("started").exists(), "the app was started");
        host.expect_end(Duration::from_secs(2));
        assert_eq!(
            host.exit_code(Duration::from_secs(2)),
            i32::from(obskure_host::exit::OFFLINE)
        );
    }

    /// The pipe name a release host uses for this user, if nothing holds it. When the real
    /// app is running the release tests skip rather than talk to it.
    fn free_production_pipe() -> Option<String> {
        let name = obskure_bridge::pipe::user_pipe_name(false).unwrap();
        match PipeStream::connect(&name) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(name),
            _ => {
                println!("skipped: {name} is in use");
                None
            }
        }
    }

    fn release_refuses_a_server_that_is_not_the_app() {
        let Some(pipe) = free_production_pipe() else {
            return;
        };
        // This test binary holds the pipe: it is not the obskure.exe beside the host.
        let mut listener = PipeListener::bind(&pipe).unwrap();
        let impostor = thread::spawn(move || {
            let mut stream = listener.accept().unwrap().unwrap();
            read_frame(&mut stream).unwrap().is_none()
        });
        // A release host must also ignore OBSKURE_PIPE.
        let decoy_name = unique_pipe();
        let mut decoy = PipeListener::bind(&decoy_name).unwrap();
        let decoy_stop = decoy.stopper();
        let decoy = thread::spawn(move || decoy.accept().unwrap().is_none());

        let mut host = Host::start(
            Path::new(HOST),
            Some(EXTENSION_ORIGIN),
            false,
            &[("OBSKURE_PIPE", &decoy_name)],
        );
        assert_eq!(host.frame(), br#"{"t":"offline"}"#);
        host.expect_end(Duration::from_secs(2));
        assert_eq!(
            host.exit_code(Duration::from_secs(2)),
            i32::from(obskure_host::exit::OFFLINE)
        );
        assert!(
            impostor.join().unwrap(),
            "not even the header reached the impostor"
        );
        decoy_stop.stop();
        assert!(decoy.join().unwrap(), "OBSKURE_PIPE was ignored");
    }

    fn release_talks_to_the_app_beside_it() {
        let Some(pipe) = free_production_pipe() else {
            return;
        };
        let folder = Folder::new();
        let host_exe = host_copy_in(&folder, true);
        let dir = folder.0.to_string_lossy().into_owned();
        // OBSKURE_PIPE is for the fake app the host starts; the host itself derives the name.
        let env = [
            ("OBSKURE_PIPE", pipe.as_str()),
            ("OBSKURE_FAKE_APP", "serve"),
            ("OBSKURE_FAKE_DIR", dir.as_str()),
        ];
        let mut host = Host::start(&host_exe, Some(EXTENSION_ORIGIN), true, &env);
        let mut client = handshake(&mut host);
        status_round_trip(&mut host, &mut client);
        host.close_stdin();
        assert_eq!(host.exit_code(Duration::from_secs(5)), 0);
        host.expect_end(Duration::from_secs(2));
        assert!(folder.wait_for("done", Duration::from_secs(15)));
        assert_eq!(
            std::fs::read_to_string(folder.0.join("served")).unwrap(),
            "[Status]"
        );
    }
}
