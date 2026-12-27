//! The named pipe transport on real pipes. Names are unique per test and never the app's.
#![cfg(windows)]

use obskure_bridge::frame::{read_frame, write_frame};
use obskure_bridge::pipe::{current_user_sid, process_image, same_file, PipeListener, PipeStream};
use std::io::{ErrorKind, Read, Write};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

fn unique_name() -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    format!(
        r"\\.\pipe\obskure-test.bridge.{}.{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

/// Runs `f` on a thread and fails the test if it takes longer than `limit`.
fn within<T: Send + 'static>(limit: Duration, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(limit).expect("timed out")
}

fn accept_one(name: &str) -> (PipeListener, thread::JoinHandle<PipeStream>, PipeStream) {
    let mut listener = PipeListener::bind(name).unwrap();
    let (tx, rx) = mpsc::channel();
    let name = name.to_owned();
    let client = thread::spawn(move || {
        let stream = PipeStream::connect(&name).unwrap();
        tx.send(()).unwrap();
        stream
    });
    let server = listener.accept().unwrap().expect("a client");
    rx.recv_timeout(Duration::from_secs(5)).unwrap();
    (listener, client, server)
}

#[test]
fn frames_both_ways_and_peer_identity() {
    let name = unique_name();
    let (_listener, client, mut server) = accept_one(&name);
    let mut client = client.join().unwrap();

    write_frame(&mut client, br#"{"t":"hello"}"#).unwrap();
    assert_eq!(
        read_frame(&mut server).unwrap().unwrap(),
        br#"{"t":"hello"}"#
    );
    // Larger than the pipe buffer, so the write only finishes while the client reads.
    let big = vec![b'x'; 300_000];
    let writer = thread::spawn({
        let big = big.clone();
        move || {
            write_frame(&mut server, &big).unwrap();
            server
        }
    });
    assert_eq!(read_frame(&mut client).unwrap().unwrap(), big);
    let server = writer.join().unwrap();

    let me = std::process::id();
    assert_eq!(server.peer_process_id(), me);
    assert_eq!(client.peer_process_id(), me);
    let exe = std::env::current_exe().unwrap();
    assert!(same_file(&process_image(server.peer_process_id()).unwrap(), &exe).unwrap());
    assert!(server.peer_is(&exe) && client.peer_is(&exe));
    let cmd =
        std::path::PathBuf::from(std::env::var("SystemRoot").unwrap()).join(r"System32\cmd.exe");
    assert!(!server.peer_is(&cmd));
    assert!(!server.peer_is(&exe.with_file_name("missing.exe")));
}

#[test]
fn full_duplex_on_two_threads() {
    const FRAMES: u32 = 500;
    let name = unique_name();
    let (_listener, client, server) = accept_one(&name);
    let client = client.join().unwrap();
    // The server echoes; the client writes on one thread while it reads on another, so a
    // read and a write are pending on the same handle at once.
    let (mut server_r, mut server_w) = server.split();
    let echo = thread::spawn(move || {
        while let Some(frame) = read_frame(&mut server_r).unwrap() {
            write_frame(&mut server_w, &frame).unwrap();
        }
    });
    let (mut client_r, mut client_w) = client.split();
    let reader = thread::spawn(move || {
        for n in 0..FRAMES {
            assert_eq!(
                read_frame(&mut client_r).unwrap().unwrap(),
                n.to_le_bytes().repeat(1000)
            );
        }
        client_r
    });
    let client_w = within(Duration::from_secs(20), move || {
        for n in 0..FRAMES {
            write_frame(&mut client_w, &n.to_le_bytes().repeat(1000)).unwrap();
        }
        client_w
    });
    let client_r = within(Duration::from_secs(20), move || reader.join().unwrap());
    // Both halves gone closes the handle, which ends the echo loop with EOF.
    drop((client_r, client_w));
    within(Duration::from_secs(5), move || echo.join().unwrap());
}

#[test]
fn eof_after_the_peer_closes_and_data_still_arrives() {
    let name = unique_name();
    let (_listener, client, mut server) = accept_one(&name);
    let mut client = client.join().unwrap();
    write_frame(&mut server, b"last words").unwrap();
    drop(server);
    assert_eq!(read_frame(&mut client).unwrap().unwrap(), b"last words");
    assert!(read_frame(&mut client).unwrap().is_none());
    assert_eq!(
        client.write(b"x").unwrap_err().kind(),
        ErrorKind::BrokenPipe
    );
}

#[test]
fn closer_wakes_a_blocked_read() {
    let name = unique_name();
    let (_listener, client, server) = accept_one(&name);
    let _client = client.join().unwrap();
    let closer = server.closer();
    let (mut reader, _writer) = server.split();
    let started = Instant::now();
    let blocked = thread::spawn(move || reader.read(&mut [0u8; 16]));
    thread::sleep(Duration::from_millis(200));
    assert!(!blocked.is_finished());
    closer.close();
    let err = within(Duration::from_secs(5), move || blocked.join().unwrap()).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::ConnectionAborted);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn closer_wakes_a_blocked_write() {
    let name = unique_name();
    let (_listener, client, server) = accept_one(&name);
    let _client = client.join().unwrap();
    let closer = server.closer();
    let (_reader, mut writer) = server.split();
    // Nobody reads, so the pipe buffer fills and the write blocks.
    let blocked = thread::spawn(move || {
        let chunk = vec![0u8; 64 * 1024];
        loop {
            if let Err(e) = writer.write_all(&chunk) {
                return e;
            }
        }
    });
    thread::sleep(Duration::from_millis(300));
    assert!(!blocked.is_finished());
    closer.close();
    let err = within(Duration::from_secs(5), move || blocked.join().unwrap());
    assert_eq!(err.kind(), ErrorKind::ConnectionAborted);
}

#[test]
fn stopper_ends_accept() {
    let name = unique_name();
    let mut listener = PipeListener::bind(&name).unwrap();
    let stopper = listener.stopper();
    let waiting = thread::spawn(move || listener.accept().map(|s| s.is_none()));
    thread::sleep(Duration::from_millis(200));
    assert!(!waiting.is_finished());
    stopper.stop();
    assert!(within(Duration::from_secs(5), move || waiting
        .join()
        .unwrap()
        .unwrap()));
}

#[test]
fn accept_serves_clients_one_after_another() {
    let name = unique_name();
    let mut listener = PipeListener::bind(&name).unwrap();
    let stopper = listener.stopper();
    let server = thread::spawn(move || {
        let mut served = 0;
        while let Some(mut stream) = listener.accept().unwrap() {
            let frame = read_frame(&mut stream).unwrap().unwrap();
            write_frame(&mut stream, &frame).unwrap();
            served += 1;
        }
        served
    });
    for n in 0..5u8 {
        let mut c = PipeStream::connect(&name).unwrap();
        write_frame(&mut c, &[n]).unwrap();
        assert_eq!(read_frame(&mut c).unwrap().unwrap(), vec![n]);
    }
    stopper.stop();
    assert_eq!(
        within(Duration::from_secs(5), move || server.join().unwrap()),
        5
    );
}

#[test]
fn first_instance_only_and_the_name_stays_owned() {
    let name = unique_name();
    let listener = PipeListener::bind(&name).unwrap();
    assert_eq!(
        PipeListener::bind(&name).err().unwrap().kind(),
        ErrorKind::AddrInUse
    );
    drop(listener);

    // After a connection is handed out and dropped, the next instance still holds the name.
    let (listener, client, server) = accept_one(&name);
    drop(client.join().unwrap());
    drop(server);
    assert_eq!(
        PipeListener::bind(&name).err().unwrap().kind(),
        ErrorKind::AddrInUse
    );
    drop(listener);
    assert!(PipeListener::bind(&name).is_ok());
}

#[test]
fn missing_pipe_is_not_found() {
    let err = PipeStream::connect(&unique_name()).err().unwrap();
    assert_eq!(err.kind(), ErrorKind::NotFound);
    assert!(!PipeStream::wait(&unique_name(), Duration::from_millis(10)));
}

#[test]
fn connecting_between_accepts_works() {
    let name = unique_name();
    let (mut listener, client, _server) = accept_one(&name);
    let _client = client.join().unwrap();
    // The next instance already exists, so a client can connect before accept is called.
    let mut late = PipeStream::connect(&name).unwrap();
    let mut accepted = within(Duration::from_secs(5), move || {
        listener.accept().unwrap().unwrap()
    });
    write_frame(&mut late, b"late").unwrap();
    assert_eq!(read_frame(&mut accepted).unwrap().unwrap(), b"late");
}

#[test]
fn clients_that_already_left_are_skipped() {
    let name = unique_name();
    let (mut listener, client, _server) = accept_one(&name);
    let _client = client.join().unwrap();
    drop(PipeStream::connect(&name).unwrap());
    let live = thread::spawn({
        let name = name.clone();
        move || {
            thread::sleep(Duration::from_millis(200));
            let mut stream = PipeStream::connect(&name).unwrap();
            write_frame(&mut stream, b"live").unwrap();
            stream
        }
    });
    let mut accepted = within(Duration::from_secs(5), move || {
        listener.accept().unwrap().unwrap()
    });
    assert_eq!(read_frame(&mut accepted).unwrap().unwrap(), b"live");
    drop(live.join().unwrap());
}

#[test]
fn dacl_admits_only_the_current_user() {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows::core::HSTRING;
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{LocalFree, HANDLE, HLOCAL};
    use windows::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW,
        ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
        SE_KERNEL_OBJECT,
    };
    use windows::Win32::Security::{DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};

    /// The text Windows writes for a descriptor, which it frees.
    fn text_of(sd: PSECURITY_DESCRIPTOR) -> String {
        let mut text = PWSTR::null();
        unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                sd,
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &mut text,
                None,
            )
            .unwrap();
            let owned = text.to_string().unwrap();
            LocalFree(Some(HLOCAL(text.0.cast())));
            LocalFree(Some(HLOCAL(sd.0)));
            owned
        }
    }

    let name = unique_name();
    let _listener = PipeListener::bind(&name).unwrap();
    const READ_CONTROL: u32 = 0x0002_0000;
    let probe = std::fs::OpenOptions::new()
        .access_mode(READ_CONTROL)
        .open(&name)
        .unwrap();
    let mut sd = PSECURITY_DESCRIPTOR::default();
    let status = unsafe {
        GetSecurityInfo(
            HANDLE(probe.as_raw_handle()),
            SE_KERNEL_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            None,
            None,
            Some(&mut sd),
        )
    };
    assert!(status.is_ok());

    // Windows shortens some accounts (the built-in administrator is "LA"), so the
    // expected text takes the same way through its parser.
    let only_us = HSTRING::from(format!("D:P(A;;FA;;;{})", current_user_sid().unwrap()));
    let mut expected = PSECURITY_DESCRIPTOR::default();
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &only_us,
            SDDL_REVISION_1,
            &mut expected,
            None,
        )
    }
    .unwrap();
    assert_eq!(text_of(sd), text_of(expected));
}

#[test]
fn image_lookup_and_file_identity() {
    let exe = std::env::current_exe().unwrap();
    let image = process_image(std::process::id()).unwrap();
    assert!(same_file(&image, &exe).unwrap());
    let shouted = std::path::PathBuf::from(exe.to_string_lossy().to_uppercase());
    assert!(same_file(&shouted, &exe).unwrap());
    let verbatim = std::path::PathBuf::from(format!(r"\\?\{}", exe.display()));
    assert!(same_file(&verbatim, &exe).unwrap());
    let system =
        std::path::PathBuf::from(std::env::var("SystemRoot").unwrap()).join(r"System32\cmd.exe");
    assert!(!same_file(&system, &exe).unwrap());
    assert!(same_file(&exe.with_file_name("does-not-exist.exe"), &exe).is_err());
    assert!(process_image(u32::MAX - 3).is_err());
    assert!(current_user_sid().unwrap().starts_with("S-1-5-"));
}
