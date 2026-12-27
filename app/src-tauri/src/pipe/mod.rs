//! The named pipe server the native messaging host talks to.
//!
//! One reader thread per connection drives a [`Server`] from `obskure-bridge`. Each
//! connection's server and writer sit behind one lock, held while a frame is handled
//! and its replies are written, so frames leave in the order their counters were
//! given. Vault events reach the connections through a notifier thread, never from
//! inside a session call, and pairing deadlines through a ticker thread.
//!
//! Lock order: connection, then vault, then the pairing prompt. Nothing that holds the
//! vault or the prompt ever waits for a connection.

mod requests;
mod status;

pub use status::{Browser, BrowserStatus, Pending};

use crate::error::{ApiError, ApiResult};
use crate::session::Session;
use obskure_bridge::crypto::PairKey;
use obskure_bridge::frame::{read_frame, write_frame};
use obskure_bridge::ops::Push;
use obskure_bridge::pipe::{PipeCloser, PipeListener, PipeStream, PipeWriter, Stopper};
use obskure_bridge::server::{Keyring, Output, PairingPrompt, Server, ServerConfig};
use obskure_core::PairingKey;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

/// Connections beyond this are dropped. Each browser profile holds one.
const MAX_CONNECTIONS: usize = 16;
const TICK: Duration = Duration::from_millis(500);

/// What the pipe needs from the app around it.
pub trait PipeHost: Send + Sync {
    /// Bring the window to the front, on an item if one is named.
    fn show(&self, item: Option<&str>);
    /// Paired browsers, their connections or the pairing prompt changed.
    fn browsers_changed(&self, status: BrowserStatus);
}

/// The extension folder shipped beside the app.
#[derive(Debug, Clone)]
pub struct Extension {
    pub path: PathBuf,
    pub version: String,
}

pub struct PipeOptions {
    pub name: String,
    pub app_version: String,
    pub extension: Extension,
    /// Release builds accept only this executable on the other end.
    pub host_exe: Option<PathBuf>,
}

enum Event {
    Locked,
    Opened,
    Items,
    Browsers,
}

struct Conn {
    id: u64,
    state: Mutex<ConnState>,
    closer: PipeCloser,
}

struct ConnState {
    server: Server,
    writer: PipeWriter,
}

struct Prompt {
    conn: u64,
    prompt: PairingPrompt,
}

pub struct Bridge {
    session: Arc<Session>,
    host: Arc<dyn PipeHost>,
    config: ServerConfig,
    extension: Extension,
    host_exe: Option<PathBuf>,
    conns: Mutex<HashMap<u64, Arc<Conn>>>,
    /// Connection id to the pairing id it holds a session for.
    connected: Mutex<HashMap<u64, String>>,
    prompt: Mutex<Option<Prompt>>,
    next_id: AtomicU64,
    events: Mutex<Option<Sender<Event>>>,
    stopper: Mutex<Option<Stopper>>,
}

fn guard<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

struct Keys<'a>(&'a Session);

impl Keyring for Keys<'_> {
    fn is_locked(&self) -> bool {
        !self.0.is_unlocked()
    }

    fn key(&self, id: &str) -> Option<PairKey> {
        self.0
            .pairing_key(id)
            .and_then(|key| PairKey::from_slice(key.expose()))
    }
}

/// The name shown for a browser named in the host header.
pub fn browser_name(id: &str) -> String {
    match id {
        "chrome" => "Chrome".into(),
        "edge" => "Edge".into(),
        "brave" => "Brave".into(),
        "vivaldi" => "Vivaldi".into(),
        "chromium" => "Chromium".into(),
        "opera" => "Opera".into(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                None => "Browser".into(),
            }
        }
    }
}

fn prepend(queue: &mut VecDeque<Output>, outputs: Vec<Output>) {
    for output in outputs.into_iter().rev() {
        queue.push_front(output);
    }
}

impl Bridge {
    pub fn new(session: Arc<Session>, host: Arc<dyn PipeHost>, options: &PipeOptions) -> Arc<Bridge> {
        Arc::new(Bridge {
            session,
            host,
            config: ServerConfig {
                app_version: options.app_version.clone(),
                ext_version: options.extension.version.clone(),
            },
            extension: options.extension.clone(),
            host_exe: options.host_exe.clone(),
            conns: Mutex::new(HashMap::new()),
            connected: Mutex::new(HashMap::new()),
            prompt: Mutex::new(None),
            next_id: AtomicU64::new(1),
            events: Mutex::new(None),
            stopper: Mutex::new(None),
        })
    }

    /// Takes the pipe name and starts serving. `AddrInUse` if another process owns it.
    pub fn start(self: &Arc<Self>, name: &str) -> io::Result<()> {
        let mut listener = PipeListener::bind(name)?;
        *guard(&self.stopper) = Some(listener.stopper());
        let (tx, rx) = mpsc::channel();
        *guard(&self.events) = Some(tx);
        let me = self.clone();
        thread::Builder::new()
            .name("obskure-pipe-notify".into())
            .spawn(move || me.notifier(rx))?;
        let me = self.clone();
        thread::Builder::new()
            .name("obskure-pipe".into())
            .spawn(move || {
                while let Ok(Some(stream)) = listener.accept() {
                    me.admit(stream);
                }
            })?;
        Ok(())
    }

    /// Stops accepting and closes every connection.
    pub fn stop(&self) {
        if let Some(stopper) = guard(&self.stopper).take() {
            stopper.stop();
        }
        guard(&self.events).take();
        for conn in guard(&self.conns).values() {
            conn.closer.close();
        }
    }

    fn send(&self, event: Event) {
        if let Some(tx) = guard(&self.events).as_ref() {
            let _ = tx.send(event);
        }
    }

    pub fn vault_locked(&self) {
        self.send(Event::Locked);
    }

    pub fn vault_opened(&self) {
        self.send(Event::Opened);
    }

    pub fn items_changed(&self) {
        self.send(Event::Items);
    }

    fn admit(self: &Arc<Self>, stream: PipeStream) {
        if let Some(host) = &self.host_exe {
            if !stream.peer_is(host) {
                return;
            }
        }
        if guard(&self.conns).len() >= MAX_CONNECTIONS {
            return;
        }
        let closer = stream.closer();
        let (reader, writer) = stream.split();
        let conn = Arc::new(Conn {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            state: Mutex::new(ConnState {
                server: Server::new(self.config.clone()),
                writer,
            }),
            closer,
        });
        guard(&self.conns).insert(conn.id, conn.clone());
        let me = self.clone();
        let spawned = thread::Builder::new()
            .name("obskure-pipe-conn".into())
            .spawn(move || me.serve(&conn, reader));
        if spawned.is_err() {
            // Dropping the closure dropped the connection: forget it too.
            guard(&self.conns).retain(|_, c| Arc::strong_count(c) > 1);
        }
    }

    fn serve(&self, conn: &Arc<Conn>, mut reader: obskure_bridge::pipe::PipeReader) {
        while let Ok(Some(frame)) = read_frame(&mut reader) {
            let mut st = guard(&conn.state);
            let now = self.session.env().now();
            let outputs = st.server.on_frame(&frame, now, &Keys(&self.session));
            if !self.apply(conn, &mut st, outputs) {
                break;
            }
        }
        let mut st = guard(&conn.state);
        let outputs = st.server.disconnect();
        self.apply(conn, &mut st, outputs);
        drop(st);
        conn.closer.close();
        guard(&self.conns).remove(&conn.id);
        guard(&self.connected).remove(&conn.id);
        self.send(Event::Browsers);
    }

    /// Carries out a server's outputs in order. False when the connection must close.
    fn apply(&self, conn: &Conn, st: &mut ConnState, outputs: Vec<Output>) -> bool {
        let mut queue: VecDeque<Output> = outputs.into();
        let mut browsers = false;
        let mut open = true;
        while let Some(output) = queue.pop_front() {
            match output {
                Output::Send(frame) => {
                    if write_frame(&mut st.writer, &frame).is_err() {
                        open = false;
                        break;
                    }
                }
                Output::Open => self.host.show(None),
                Output::Request(incoming) => {
                    let (i, request) = incoming.into_parts();
                    let cx = requests::Context {
                        session: &self.session,
                        host: self.host.as_ref(),
                        version: &self.config.app_version,
                        ext_on_disk: &self.config.ext_version,
                    };
                    let result = requests::handle(&cx, request);
                    if let Ok(more) = st.server.reply(i, result) {
                        prepend(&mut queue, more);
                    }
                }
                Output::Pairing(prompt) => {
                    let mut slot = guard(&self.prompt);
                    if slot.as_ref().is_some_and(|p| p.conn != conn.id) {
                        // One prompt at a time, across every connection.
                        drop(slot);
                        let now = self.session.env().now();
                        prepend(&mut queue, st.server.answer(false, now));
                    } else {
                        *slot = Some(Prompt {
                            conn: conn.id,
                            prompt,
                        });
                        drop(slot);
                        self.host.show(None);
                        browsers = true;
                    }
                }
                Output::PairingClosed => {
                    let mut slot = guard(&self.prompt);
                    if slot.as_ref().is_some_and(|p| p.conn == conn.id) {
                        *slot = None;
                    }
                    browsers = true;
                }
                Output::Paired(new) => {
                    let stored = PairingKey::from_slice(new.key.expose())
                        .map_err(ApiError::from)
                        .and_then(|key| {
                            self.session
                                .add_pairing(&new.id, &browser_name(&new.browser), &key)
                        });
                    if stored.is_err() {
                        open = false;
                        break;
                    }
                    browsers = true;
                }
                Output::Session { id, ext } => {
                    self.session.touch_pairing(&id);
                    guard(&self.connected).insert(conn.id, id);
                    browsers = true;
                    if ext != self.config.ext_version {
                        let push = Push::Update {
                            ext: self.config.ext_version.clone(),
                        };
                        prepend(&mut queue, st.server.push(&push));
                    }
                }
                Output::Close(_) => {
                    open = false;
                    break;
                }
            }
        }
        if browsers || !open {
            self.send(Event::Browsers);
        }
        open
    }

    fn notifier(&self, rx: Receiver<Event>) {
        loop {
            let event = match rx.recv_timeout(TICK) {
                Ok(event) => Some(event),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            match event {
                Some(Event::Browsers) => self.host.browsers_changed(self.status()),
                Some(Event::Locked) => {
                    guard(&self.connected).clear();
                    self.each(|server, _| server.vault_locked());
                    self.host.browsers_changed(self.status());
                }
                Some(Event::Opened) => self.each(|server, _| server.vault_opened()),
                Some(Event::Items) => self.each(|server, _| server.push(&Push::Items)),
                None => self.each(|server, now| server.tick(now)),
            }
        }
    }

    /// Runs `f` on every connection's server and carries out what it returns.
    fn each(&self, f: impl Fn(&mut Server, u64) -> Vec<Output>) {
        let conns: Vec<Arc<Conn>> = guard(&self.conns).values().cloned().collect();
        for conn in conns {
            let mut st = guard(&conn.state);
            let outputs = f(&mut st.server, self.session.env().now());
            if !outputs.is_empty() && !self.apply(&conn, &mut st, outputs) {
                conn.closer.close();
            }
        }
    }

    /// The user's answer to the pairing prompt.
    pub fn answer(&self, allow: bool) -> ApiResult<()> {
        let conn_id = guard(&self.prompt)
            .as_ref()
            .map(|p| p.conn)
            .ok_or(ApiError::EXPIRED)?;
        let Some(conn) = guard(&self.conns).get(&conn_id).cloned() else {
            guard(&self.prompt).take();
            self.send(Event::Browsers);
            return Err(ApiError::EXPIRED);
        };
        let mut st = guard(&conn.state);
        let outputs = st.server.answer(allow, self.session.env().now());
        let paired = outputs.iter().any(|o| matches!(o, Output::Paired(_)));
        let open = self.apply(&conn, &mut st, outputs);
        drop(st);
        if !open {
            conn.closer.close();
        }
        // Whatever happened, this prompt is over.
        let mut slot = guard(&self.prompt);
        if slot.as_ref().is_some_and(|p| p.conn == conn_id) {
            *slot = None;
        }
        drop(slot);
        self.send(Event::Browsers);
        match (allow, paired, open) {
            (true, true, true) | (false, _, _) => Ok(()),
            (true, true, false) => Err(ApiError::IO),
            (true, false, _) => Err(ApiError::EXPIRED),
        }
    }

    /// Forgets a paired browser and drops its open connections.
    pub fn forget(&self, id: &str) -> ApiResult<()> {
        self.session.forget_pairing(id)?;
        let drop_ids: Vec<u64> = guard(&self.connected)
            .iter()
            .filter(|(_, pairing)| pairing.as_str() == id)
            .map(|(conn, _)| *conn)
            .collect();
        for conn in drop_ids {
            if let Some(c) = guard(&self.conns).get(&conn) {
                c.closer.close();
            }
        }
        self.send(Event::Browsers);
        Ok(())
    }

    pub fn status(&self) -> BrowserStatus {
        let connected: Vec<String> = guard(&self.connected).values().cloned().collect();
        let browsers = self
            .session
            .pairings()
            .into_iter()
            .map(|p| Browser {
                connected: connected.contains(&p.id),
                id: p.id,
                name: p.name,
                last_seen: p.last_seen,
            })
            .collect();
        let pending = guard(&self.prompt).as_ref().map(|p| Pending {
            browser: browser_name(&p.prompt.browser),
            code: p.prompt.code.clone(),
            expires_at: p.prompt.expires_at,
        });
        BrowserStatus {
            browsers,
            extension_path: self.extension.path.to_string_lossy().into_owned(),
            extension_version: self.extension.version.clone(),
            pending,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_names() {
        assert_eq!(browser_name("chrome"), "Chrome");
        assert_eq!(browser_name("edge"), "Edge");
        assert_eq!(browser_name("arc"), "Arc");
        assert_eq!(browser_name(""), "Browser");
    }
}
