//! A stand-in for the browser extension, for end-to-end tests.
//!
//! `bridge-client <pipe>` connects to the app's pipe the way the host does, sends the
//! header and `hello`, then speaks JSON lines: commands on stdin, events on stdout.
//!
//! Commands: `{"cmd":"hello"}`, `{"cmd":"pair"}`, `{"cmd":"open"}`, `{"cmd":"quit"}`,
//! `{"cmd":"request","request":{"op":"match","url":"https://example.com/"}}`.
//! Events: `{"event":"unpaired"}`, `{"event":"code","code":"123456"}`, `{"event":"reply",
//! "i":0,"ok":true,"reply":{...}}`, `{"event":"quit"}` and so on, `{"event":"closed"}` last.
//!
//! Replies are printed whole, passwords included: this is a test tool and never ships.

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    run::main()
}

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
mod run {
    use obskure_bridge::client::{Client, ClientError, ClientEvent, ClientOutput};
    use obskure_bridge::frame::{read_frame, write_frame};
    use obskure_bridge::ops::Request;
    use obskure_bridge::pipe::{PipeStream, PipeWriter};
    use obskure_bridge::wire::HostHeader;
    use serde::Deserialize;
    use serde_json::{json, Value};
    use std::io::{self, BufRead, Write};
    use std::process::ExitCode;
    use std::sync::mpsc;
    use std::thread;

    #[derive(Deserialize)]
    #[serde(tag = "cmd", rename_all = "snake_case")]
    enum Command {
        Hello,
        Pair,
        Open,
        Request { request: Request },
        Quit,
    }

    enum Input {
        Frame(Vec<u8>),
        Line(String),
        Ended,
    }

    fn say(value: Value) {
        let mut out = io::stdout().lock();
        let _ = writeln!(out, "{value}");
        let _ = out.flush();
    }

    fn event_json(event: ClientEvent) -> Value {
        match event {
            ClientEvent::Locked { app, ext } => json!({"event": "locked", "app": app, "ext": ext}),
            ClientEvent::Ready => json!({"event": "ready"}),
            ClientEvent::Unpaired { app, ext } => {
                json!({"event": "unpaired", "app": app, "ext": ext})
            }
            ClientEvent::Code(code) => json!({"event": "code", "code": code}),
            ClientEvent::Paired(id) => json!({"event": "paired", "id": id}),
            ClientEvent::Denied => json!({"event": "denied"}),
            ClientEvent::Session => json!({"event": "session"}),
            ClientEvent::Reply {
                i,
                result: Ok(reply),
            } => {
                json!({"event": "reply", "i": i, "ok": true, "reply": reply})
            }
            ClientEvent::Reply {
                i,
                result: Err(code),
            } => {
                json!({"event": "reply", "i": i, "ok": false, "error": code})
            }
            ClientEvent::Push(push) => json!({"event": "push", "push": push}),
            ClientEvent::Offline => json!({"event": "offline"}),
            ClientEvent::Quit => json!({"event": "quit"}),
        }
    }

    fn send(writer: &mut PipeWriter, frame: Result<Vec<u8>, ClientError>) -> bool {
        match frame {
            Ok(frame) => write_frame(writer, &frame).is_ok(),
            Err(e) => {
                say(json!({"event": "error", "message": e.to_string()}));
                true
            }
        }
    }

    pub fn main() -> ExitCode {
        let Some(name) = std::env::args().nth(1) else {
            eprintln!("usage: bridge-client <pipe>");
            return ExitCode::FAILURE;
        };
        let stream = match PipeStream::connect(&name) {
            Ok(stream) => stream,
            Err(e) => {
                say(json!({"event": "error", "message": e.to_string()}));
                return ExitCode::FAILURE;
            }
        };
        let (mut reader, mut writer) = stream.split();
        let mut client = Client::new("0.1.0", None);
        if write_frame(&mut writer, &HostHeader::new("chrome").to_json()).is_err()
            || !send(&mut writer, client.hello())
        {
            say(json!({"event": "closed"}));
            return ExitCode::FAILURE;
        }

        let (tx, rx) = mpsc::channel();
        let frames = tx.clone();
        thread::spawn(move || {
            while let Ok(Some(frame)) = read_frame(&mut reader) {
                if frames.send(Input::Frame(frame)).is_err() {
                    return;
                }
            }
            let _ = frames.send(Input::Ended);
        });
        thread::spawn(move || {
            for line in io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if tx.send(Input::Line(line)).is_err() {
                    return;
                }
            }
            let _ = tx.send(Input::Ended);
        });

        while let Ok(input) = rx.recv() {
            let open = match input {
                Input::Ended => false,
                Input::Frame(frame) => match client.on_frame(&frame) {
                    Ok(outputs) => outputs.into_iter().all(|output| match output {
                        ClientOutput::Send(frame) => write_frame(&mut writer, &frame).is_ok(),
                        ClientOutput::Event(event) => {
                            say(event_json(event));
                            true
                        }
                    }),
                    Err(e) => {
                        say(json!({"event": "error", "message": e.to_string()}));
                        false
                    }
                },
                Input::Line(line) => match serde_json::from_str::<Command>(&line) {
                    Ok(Command::Hello) => send(&mut writer, client.hello()),
                    Ok(Command::Pair) => send(&mut writer, client.pair()),
                    Ok(Command::Open) => send(&mut writer, Ok(client.open())),
                    Ok(Command::Request { request }) => match client.request(&request) {
                        Ok((i, frame)) => {
                            say(json!({"event": "sent", "i": i}));
                            send(&mut writer, Ok(frame))
                        }
                        Err(e) => send(&mut writer, Err(e)),
                    },
                    Ok(Command::Quit) => false,
                    Err(e) => {
                        say(json!({"event": "error", "message": e.to_string()}));
                        true
                    }
                },
            };
            if !open {
                break;
            }
        }
        say(json!({"event": "closed"}));
        ExitCode::SUCCESS
    }
}
