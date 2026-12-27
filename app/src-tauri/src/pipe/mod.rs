//! The named pipe server the native messaging host talks to.
//!
//! One reader thread per connection drives a [`Server`] from `obskure-bridge`. Each
//! connection's server and outbox sit behind one lock, held while a frame is handled
//! and its replies are queued, so frames leave in the order their counters were given.
//! A writer thread per connection empties the outbox, so a client that stops reading
//! holds up nobody else. Vault events reach the connections through a notifier thread,
//! never from inside a session call, and pairing deadlines through a ticker thread.
//!
//! Lock order: connection, then vault, then the pairing prompt. Nothing that holds the
//! vault or the prompt ever waits for a connection.

mod outbox;
mod requests;
mod saves;
mod status;

pub use status::{Browser, BrowserStatus, Pending};

use crate::error::{ApiError, ApiResult};
use crate::session::Session;
use obskure_bridge::crypto::PairKey;
use obskure_bridge::frame::read_frame;
use obskure_bridge::ops::Push;
use obskure_bridge::pipe::{PipeCloser, PipeListener, PipeStream, Stopper};
use obskure_bridge::server::{Keyring, Output, PairingPrompt, Server, ServerConfig};
use obskure_core::PairingKey;
use outbox::Outbox;
use saves::Saves;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

/// Connections beyond this are dropped. Each browser profile holds one.
const MAX_CONNECTIONS: usize = 16;
const TICK: Duration = Duration::from_millis(500);
/// How long quitting waits for the quit frame to leave.
const QUIT_WAIT: Duration = Duration::from_secs(1);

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
    out: Outbox,
    saves: Saves,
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
    pub fn new(
        session: Arc<Session>,
        host: Arc<dyn PipeHost>,
        options: &PipeOptions,
    ) -> Arc<Bridge> {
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

    /// Tells every connection the app is quitting, so the extension stops asking, waits
    /// a moment for the frames to leave, then stops.
    pub fn quit(&self) {
        let conns: Vec<Arc<Conn>> = guard(&self.conns).values().cloned().collect();
        for conn in &conns {
            let mut st = guard(&conn.state);
            let outputs = st.server.quit();
            self.apply(conn, &mut st, outputs);
            st.out.close();
        }
        let deadline = Instant::now() + QUIT_WAIT;
        for conn in &conns {
            guard(&conn.state).out.wait(deadline);
        }
        self.stop();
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
        let Ok(out) = Outbox::start(writer, closer.clone()) else {
            return;
        };
        let conn = Arc::new(Conn {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            state: Mutex::new(ConnState {
                server: Server::new(self.config.clone()),
                out,
                saves: Saves::default(),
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
        st.out.close();
        drop(st);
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
                    if !st.out.send(frame) {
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
                    let result = requests::handle(&cx, &mut st.saves, request);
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

    /// Carries vault events to every connection, and ticks each server at least every
    /// [`TICK`] however busy the events are, so a pairing request expires on time.
    fn notifier(&self, rx: Receiver<Event>) {
        let mut next_tick = Instant::now() + TICK;
        loop {
            let wait = next_tick.saturating_duration_since(Instant::now());
            match rx.recv_timeout(wait) {
                Ok(Event::Browsers) => self.host.browsers_changed(self.status()),
                Ok(Event::Locked) => {
                    guard(&self.connected).clear();
                    self.each(|st, _| {
                        st.saves.clear();
                        st.server.vault_locked()
                    });
                    self.host.browsers_changed(self.status());
                }
                Ok(Event::Opened) => self.each(|st, _| st.server.vault_opened()),
                Ok(Event::Items) => self.each(|st, _| st.server.push(&Push::Items)),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if Instant::now() >= next_tick {
                self.each(|st, now| st.server.tick(now));
                next_tick = Instant::now() + TICK;
            }
        }
    }

    /// Runs `f` on every connection and carries out what its server returns.
    fn each(&self, f: impl Fn(&mut ConnState, u64) -> Vec<Output>) {
        let conns: Vec<Arc<Conn>> = guard(&self.conns).values().cloned().collect();
        for conn in conns {
            let mut st = guard(&conn.state);
            let outputs = f(&mut st, self.session.env().now());
            if !outputs.is_empty() && !self.apply(&conn, &mut st, outputs) {
                st.out.close();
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
        if !open {
            st.out.close();
        }
        drop(st);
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
