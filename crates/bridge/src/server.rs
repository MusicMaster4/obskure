//! The app side of the protocol: one [`Server`] per connection.
//!
//! It does no I/O and reads no clock. The app feeds it frames, events and the current time
//! (epoch milliseconds), and carries out the [`Output`]s it returns, in order.
//!
//! Session frames get their counter when they are sealed, so write every `Send` before the
//! next call on the same `Server` can seal another. Holding one lock over the call and the
//! writes does it; see the example in [`crate::pipe`].
//!
//! Requests only come out of the session state, and that state is only entered after the
//! extension proved it holds `K`. [`Incoming`] has no public constructor, so code that
//! handles requests cannot run before the session is authenticated.
//!
//! ```text
//! AwaitHost --header--> AwaitHello --hello(known id)--> Challenged --proof--> Session
//!                            |                                                  |
//!                            +--hello--> Unpaired --pair--> PairKeySent          | vault locks:
//!                                                              | pair_open       | {ev:"locked"}
//!                                                              v                 v
//!                                       AwaitHello <--allow-- AwaitAnswer    AwaitHello
//! ```
//! Any failure goes to `Closed` with an [`Output::Close`].

use crate::crypto::{
    challenge_mac, commitment_matches, pairing_code, session_keys, transcript, verify_proof,
    EphemeralKey, Mac32, Nonce, PairKey, PublicKeyBytes,
};
use crate::entropy::{random, Entropy, OsEntropy};
use crate::frame::MAX_FRAME;
use crate::ops::{self, ErrorCode, OpKind, Push, Reply, Request};
use crate::session::{Channel, ChannelError};
use crate::wire::{AppFrame, ExtFrame, HostHeader};
use crate::{EXTENSION_ORIGIN, PAIRING_TTL_MS, PROTOCOL_VERSION};
use std::collections::HashMap;
use std::fmt;
use std::mem;

/// Requests waiting for a reply beyond this get `busy`.
pub const MAX_PENDING: usize = 32;

/// The largest inner message whose sealed frame `{"t":"m","d":"<base64>"}` still fits in
/// [`MAX_FRAME`]: 16 bytes of JSON around the base64 of the ciphertext and its 16-byte tag.
pub const MAX_PLAINTEXT: usize = (MAX_FRAME - 16) / 4 * 3 - 16;

const MAX_ID_LEN: usize = 64;
const MAX_VERSION_LEN: usize = 32;
const MAX_BROWSER_LEN: usize = 32;

/// Versions reported in `locked` and `unpaired`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    /// This app's version.
    pub app_version: String,
    /// The extension version on disk.
    pub ext_version: String,
}

/// What the server needs to know about the vault, asked at the moment a frame arrives.
pub trait Keyring {
    /// True while the vault is closed.
    fn is_locked(&self) -> bool;
    /// `K` for a pairing id, if the vault knows it.
    fn key(&self, id: &str) -> Option<PairKey>;
}

/// Something the app has to do. Carry them out in the order given.
#[derive(Debug)]
pub enum Output {
    /// Write this frame body.
    Send(Vec<u8>),
    /// `{t:"open"}`: bring the app to the front.
    Open,
    /// An authenticated request. Answer with [`Server::reply`].
    Request(Incoming),
    /// Show this code and ask the user. Then call [`Server::answer`]. If another prompt is
    /// already showing, answer `false` at once: one request at a time.
    Pairing(PairingPrompt),
    /// The prompt from the last [`Output::Pairing`] is gone (answered, expired or dropped).
    PairingClosed,
    /// The user allowed a pairing. Store it in the vault before writing the next `Send`.
    /// If storing fails, close the connection instead of writing anything else.
    Paired(NewPairing),
    /// The extension proved it holds `K` for `id`.
    Session { id: String, ext: String },
    /// Close the connection after writing everything before this.
    Close(CloseReason),
}

/// An authenticated request. Only a [`Server`] in session can produce one.
#[derive(Debug)]
pub struct Incoming {
    i: u64,
    request: Request,
}

impl Incoming {
    /// The `i` to pass to [`Server::reply`].
    pub fn i(&self) -> u64 {
        self.i
    }

    pub fn request(&self) -> &Request {
        &self.request
    }

    pub fn into_parts(self) -> (u64, Request) {
        (self.i, self.request)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingPrompt {
    /// `123 456`.
    pub code: String,
    pub browser: String,
    /// Epoch ms.
    pub expires_at: u64,
}

pub struct NewPairing {
    pub id: String,
    pub browser: String,
    pub key: PairKey,
}

impl fmt::Debug for NewPairing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewPairing")
            .field("id", &self.id)
            .field("browser", &self.browser)
            .finish_non_exhaustive()
    }
}

/// Why a connection was closed. Safe to log: it never holds a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    /// Not a frame this protocol knows.
    Malformed,
    /// A valid frame at the wrong time, including a session message before the session.
    Unexpected,
    /// The host header names another extension.
    Origin,
    /// `hello` with a protocol version this app does not speak.
    Version,
    /// `pair_open` does not match the commitment in `pair`.
    Commitment,
    /// Not a valid P-256 public key.
    BadKey,
    /// Wrong `proof`.
    Proof,
    /// A session message that does not decrypt: tampered, replayed, reordered or dropped.
    Tampered,
    /// The user denied the pairing.
    Denied,
    /// The pairing request outlived its two minutes.
    Expired,
    /// A session counter would wrap.
    Exhausted,
    /// No random bytes.
    Entropy,
    /// The owner quit the app.
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ReplyError {
    #[error("no session")]
    NoSession,
    #[error("no request with this i is waiting")]
    NotPending,
    #[error("the reply does not answer the request's op")]
    WrongKind,
}

enum State {
    AwaitHost,
    AwaitHello,
    Unpaired,
    PairKeySent(Box<PairKeySent>),
    AwaitAnswer { key: PairKey, expires_at: u64 },
    Challenged(Box<Challenged>),
    Session(Box<Session>),
    Closed,
}

struct PairKeySent {
    commit: [u8; 32],
    key: EphemeralKey,
    nonce_a: Nonce,
    expires_at: u64,
}

struct Challenged {
    id: String,
    key: PairKey,
    nonce_e: Nonce,
    nonce_a: Nonce,
}

struct Session {
    id: String,
    channel: Channel,
    pending: HashMap<u64, OpKind>,
}

/// One connection's protocol state. Holds keys, so it has no `Debug`.
pub struct Server {
    config: ServerConfig,
    entropy: Box<dyn Entropy>,
    state: State,
    browser: String,
    ext: String,
    greeted: bool,
    told_locked: bool,
}

impl Server {
    pub fn new(config: ServerConfig) -> Self {
        Self::with_entropy(config, Box::new(OsEntropy))
    }

    /// For tests and vectors.
    pub fn with_entropy(config: ServerConfig, entropy: Box<dyn Entropy>) -> Self {
        Self {
            config,
            entropy,
            state: State::AwaitHost,
            browser: String::new(),
            ext: String::new(),
            greeted: false,
            told_locked: false,
        }
    }

    /// The browser named in the host header, once it arrived.
    pub fn browser(&self) -> &str {
        &self.browser
    }

    /// The pairing id while in session.
    pub fn session_id(&self) -> Option<&str> {
        match &self.state {
            State::Session(s) => Some(&s.id),
            _ => None,
        }
    }

    pub fn is_closed(&self) -> bool {
        matches!(self.state, State::Closed)
    }

    /// When [`Server::tick`] next has something to do, in epoch ms.
    pub fn deadline(&self) -> Option<u64> {
        match &self.state {
            State::PairKeySent(p) => Some(p.expires_at),
            State::AwaitAnswer { expires_at, .. } => Some(*expires_at),
            _ => None,
        }
    }

    /// A frame body arrived from the host.
    pub fn on_frame(&mut self, frame: &[u8], now: u64, keyring: &dyn Keyring) -> Vec<Output> {
        if matches!(self.state, State::Closed) {
            return Vec::new();
        }
        if frame.len() > MAX_FRAME {
            return self.close(CloseReason::Malformed);
        }
        if matches!(self.state, State::AwaitHost) {
            return self.on_host_header(frame);
        }
        let Some(frame) = ExtFrame::from_json(frame) else {
            return self.close(CloseReason::Malformed);
        };
        if frame == ExtFrame::Open {
            return vec![Output::Open];
        }
        if matches!(self.state, State::Session(_)) {
            return self.on_session_frame(frame);
        }
        if matches!(frame, ExtFrame::M { .. }) {
            return self.close(CloseReason::Unexpected);
        }
        if keyring.is_locked() {
            return self.send_locked();
        }
        match (mem::replace(&mut self.state, State::Closed), frame) {
            (State::AwaitHello | State::Unpaired, ExtFrame::Hello { v, ext, id, nonce }) => {
                self.on_hello(v, ext, id, nonce, keyring)
            }
            (State::Unpaired, ExtFrame::Pair { commit }) => self.on_pair(commit, now),
            (State::PairKeySent(p), ExtFrame::PairOpen { public, nonce }) => {
                self.on_pair_open(*p, public, nonce, now)
            }
            (State::Challenged(c), ExtFrame::Proof { mac }) => self.on_proof(*c, mac),
            (state, _) => {
                self.state = state;
                self.close(CloseReason::Unexpected)
            }
        }
    }

    /// Answers the request `i`. `Err(ReplyError)` means nothing was sent: the session ended
    /// meanwhile, `i` is unknown, or the reply is for another op.
    pub fn reply(
        &mut self,
        i: u64,
        result: Result<Reply, ErrorCode>,
    ) -> Result<Vec<Output>, ReplyError> {
        let State::Session(session) = &mut self.state else {
            return Err(ReplyError::NoSession);
        };
        let kind = *session.pending.get(&i).ok_or(ReplyError::NotPending)?;
        if let Ok(reply) = &result {
            if reply.kind() != kind {
                return Err(ReplyError::WrongKind);
            }
        }
        session.pending.remove(&i);
        let mut plaintext = ops::encode_reply(i, &result);
        if plaintext.len() > MAX_PLAINTEXT {
            plaintext = ops::encode_reply(i, &Err(ErrorCode::Invalid));
        }
        Ok(self.seal(&plaintext))
    }

    /// Sends a push if in session. `Push::Locked` is the same as [`Server::vault_locked`].
    pub fn push(&mut self, push: &Push) -> Vec<Output> {
        if *push == Push::Locked {
            return self.vault_locked();
        }
        if !matches!(self.state, State::Session(_)) {
            return Vec::new();
        }
        self.seal(&ops::encode_push(push))
    }

    /// The vault just locked. A session gets `{ev:"locked"}` and returns to `hello`.
    pub fn vault_locked(&mut self) -> Vec<Output> {
        match &mut self.state {
            State::AwaitHost | State::Closed => Vec::new(),
            State::AwaitHello if !self.greeted || self.told_locked => Vec::new(),
            State::Session(session) => match session.channel.seal(&ops::encode_push(&Push::Locked))
            {
                Ok(d) => {
                    self.state = State::AwaitHello;
                    self.told_locked = true;
                    vec![Output::Send(AppFrame::M { d }.to_json())]
                }
                Err(_) => self.close(CloseReason::Exhausted),
            },
            _ => self.send_locked(),
        }
    }

    /// The vault just opened. A connection that was told `locked` gets `ready`.
    pub fn vault_opened(&mut self) -> Vec<Output> {
        if matches!(self.state, State::AwaitHello) && self.told_locked {
            self.told_locked = false;
            return vec![send(AppFrame::Ready)];
        }
        Vec::new()
    }

    /// The user answered the prompt from [`Output::Pairing`].
    pub fn answer(&mut self, allow: bool, now: u64) -> Vec<Output> {
        let State::AwaitAnswer { expires_at, .. } = &self.state else {
            return Vec::new();
        };
        if now >= *expires_at {
            return self.refuse(CloseReason::Expired);
        }
        if !allow {
            return self.refuse(CloseReason::Denied);
        }
        let id = match random::<16>(self.entropy.as_mut()) {
            Ok(bytes) => hex(&bytes),
            Err(_) => return self.close(CloseReason::Entropy),
        };
        let State::AwaitAnswer { key, .. } = mem::replace(&mut self.state, State::AwaitHello)
        else {
            unreachable!("checked above");
        };
        vec![
            Output::Paired(NewPairing {
                id: id.clone(),
                browser: self.browser.clone(),
                key,
            }),
            send(AppFrame::Paired { id }),
            Output::PairingClosed,
        ]
    }

    /// The owner is quitting the app: `{t:"quit"}` in any state, then close.
    pub fn quit(&mut self) -> Vec<Output> {
        if matches!(self.state, State::Closed) {
            return Vec::new();
        }
        let mut out = vec![send(AppFrame::Quit)];
        out.extend(self.close(CloseReason::Quit));
        out
    }

    /// Expires a pairing request that outlived [`PAIRING_TTL_MS`].
    pub fn tick(&mut self, now: u64) -> Vec<Output> {
        match self.deadline() {
            Some(deadline) if now >= deadline => self.refuse(CloseReason::Expired),
            _ => Vec::new(),
        }
    }

    /// The connection ended. Returns `PairingClosed` if a prompt was showing.
    pub fn disconnect(&mut self) -> Vec<Output> {
        let showing = matches!(self.state, State::AwaitAnswer { .. });
        self.state = State::Closed;
        if showing {
            vec![Output::PairingClosed]
        } else {
            Vec::new()
        }
    }

    fn on_host_header(&mut self, frame: &[u8]) -> Vec<Output> {
        let Ok(header) = serde_json::from_slice::<HostHeader>(frame) else {
            return self.close(CloseReason::Malformed);
        };
        if header.host != 1 || !valid_browser(&header.browser) {
            return self.close(CloseReason::Malformed);
        }
        if header.origin != EXTENSION_ORIGIN {
            return self.close(CloseReason::Origin);
        }
        self.browser = header.browser;
        self.state = State::AwaitHello;
        Vec::new()
    }

    fn on_hello(
        &mut self,
        v: u32,
        ext: String,
        id: Option<String>,
        nonce_e: Nonce,
        keyring: &dyn Keyring,
    ) -> Vec<Output> {
        if v != PROTOCOL_VERSION {
            return self.close(CloseReason::Version);
        }
        if !valid_version(&ext) {
            return self.close(CloseReason::Malformed);
        }
        self.greeted = true;
        self.told_locked = false;
        self.ext = ext;
        let known = id
            .filter(|id| id.len() <= MAX_ID_LEN)
            .and_then(|id| keyring.key(&id).map(|key| (id, key)));
        let Some((id, key)) = known else {
            self.state = State::Unpaired;
            return vec![send(AppFrame::Unpaired {
                app: self.config.app_version.clone(),
                ext: self.config.ext_version.clone(),
            })];
        };
        let Ok(nonce_a) = random::<32>(self.entropy.as_mut()) else {
            return self.close(CloseReason::Entropy);
        };
        let mac = challenge_mac(&key, &nonce_e, &nonce_a);
        self.state = State::Challenged(Box::new(Challenged {
            id,
            key,
            nonce_e,
            nonce_a,
        }));
        vec![send(AppFrame::Challenge {
            nonce: nonce_a,
            mac,
        })]
    }

    fn on_pair(&mut self, commit: [u8; 32], now: u64) -> Vec<Output> {
        let Ok(key) = EphemeralKey::generate(self.entropy.as_mut()) else {
            return self.close(CloseReason::Entropy);
        };
        let Ok(nonce_a) = random::<32>(self.entropy.as_mut()) else {
            return self.close(CloseReason::Entropy);
        };
        let frame = AppFrame::PairKey {
            public: *key.public(),
            nonce: nonce_a,
        };
        let expires_at = now.saturating_add(PAIRING_TTL_MS);
        self.state = State::PairKeySent(Box::new(PairKeySent {
            commit,
            key,
            nonce_a,
            expires_at,
        }));
        vec![send(frame)]
    }

    fn on_pair_open(
        &mut self,
        p: PairKeySent,
        pub_e: PublicKeyBytes,
        nonce_e: Nonce,
        now: u64,
    ) -> Vec<Output> {
        if now >= p.expires_at {
            return self.refuse(CloseReason::Expired);
        }
        if !commitment_matches(&p.commit, &pub_e, &nonce_e) {
            return self.close(CloseReason::Commitment);
        }
        let t = transcript(&pub_e, &nonce_e, p.key.public(), &p.nonce_a);
        let Ok(key) = p.key.pair_key(&pub_e, &t) else {
            return self.close(CloseReason::BadKey);
        };
        self.state = State::AwaitAnswer {
            key,
            expires_at: p.expires_at,
        };
        vec![Output::Pairing(PairingPrompt {
            code: pairing_code(&t),
            browser: self.browser.clone(),
            expires_at: p.expires_at,
        })]
    }

    fn on_proof(&mut self, c: Challenged, mac: Mac32) -> Vec<Output> {
        if !verify_proof(&c.key, &c.nonce_e, &c.nonce_a, &mac) {
            return self.close(CloseReason::Proof);
        }
        let keys = session_keys(&c.key, &c.nonce_e, &c.nonce_a);
        let channel = Channel::new(&keys.a2e, &keys.e2a);
        self.state = State::Session(Box::new(Session {
            id: c.id.clone(),
            channel,
            pending: HashMap::new(),
        }));
        vec![
            send(AppFrame::Session),
            Output::Session {
                id: c.id,
                ext: self.ext.clone(),
            },
        ]
    }

    fn on_session_frame(&mut self, frame: ExtFrame) -> Vec<Output> {
        let ExtFrame::M { d } = frame else {
            return self.close(CloseReason::Unexpected);
        };
        let State::Session(session) = &mut self.state else {
            unreachable!("only called in session");
        };
        let plaintext = match session.channel.open(&d) {
            Ok(p) => p,
            Err(ChannelError::Rejected) => return self.close(CloseReason::Tampered),
            Err(ChannelError::Exhausted) => return self.close(CloseReason::Exhausted),
        };
        let Some(i) = ops::head(&plaintext).and_then(|h| h.i) else {
            return self.close(CloseReason::Malformed);
        };
        if session.pending.contains_key(&i) {
            return self.close(CloseReason::Unexpected);
        }
        let Some(request) = ops::decode_request(&plaintext) else {
            return self.seal(&ops::encode_reply(i, &Err(ErrorCode::Invalid)));
        };
        if session.pending.len() >= MAX_PENDING {
            return self.seal(&ops::encode_reply(i, &Err(ErrorCode::Busy)));
        }
        session.pending.insert(i, request.kind());
        vec![Output::Request(Incoming { i, request })]
    }

    fn seal(&mut self, plaintext: &[u8]) -> Vec<Output> {
        let State::Session(session) = &mut self.state else {
            return Vec::new();
        };
        match session.channel.seal(plaintext) {
            Ok(d) => vec![Output::Send(AppFrame::M { d }.to_json())],
            Err(_) => self.close(CloseReason::Exhausted),
        }
    }

    fn send_locked(&mut self) -> Vec<Output> {
        let mut out = Vec::new();
        if matches!(self.state, State::AwaitAnswer { .. }) {
            out.push(Output::PairingClosed);
        }
        self.state = State::AwaitHello;
        self.told_locked = true;
        out.push(send(AppFrame::Locked {
            app: self.config.app_version.clone(),
            ext: self.config.ext_version.clone(),
        }));
        out
    }

    /// `denied`, then close.
    fn refuse(&mut self, reason: CloseReason) -> Vec<Output> {
        let mut out = vec![send(AppFrame::Denied)];
        out.extend(self.close(reason));
        out
    }

    fn close(&mut self, reason: CloseReason) -> Vec<Output> {
        let mut out = self.disconnect();
        out.push(Output::Close(reason));
        out
    }
}

fn send(frame: AppFrame) -> Output {
    Output::Send(frame.to_json())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn valid_browser(name: &str) -> bool {
    (1..=MAX_BROWSER_LEN).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn valid_version(text: &str) -> bool {
    (1..=MAX_VERSION_LEN).contains(&text.len())
        && text.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::{proof_mac, PairKey};

    struct Open(Option<PairKey>);

    impl Keyring for Open {
        fn is_locked(&self) -> bool {
            false
        }
        fn key(&self, _: &str) -> Option<PairKey> {
            self.0.clone()
        }
    }

    fn config() -> ServerConfig {
        ServerConfig {
            app_version: "0.1.0".into(),
            ext_version: "1.0.4".into(),
        }
    }

    fn header() -> Vec<u8> {
        HostHeader::new("chrome").to_json()
    }

    /// A server in session with hello nonce `[1; 32]`, and the app's challenge nonce.
    fn in_session(key: &PairKey) -> (Server, Nonce) {
        let mut s = Server::new(config());
        let keyring = Open(Some(key.clone()));
        assert!(s.on_frame(&header(), 0, &keyring).is_empty());
        let nonce_e = [1u8; 32];
        let hello = ExtFrame::Hello {
            v: 1,
            ext: "1.0.4".into(),
            id: Some("a".into()),
            nonce: nonce_e,
        };
        let out = s.on_frame(&hello.to_json(), 0, &keyring);
        let Output::Send(bytes) = &out[0] else {
            panic!("{out:?}")
        };
        let Some(AppFrame::Challenge { nonce, .. }) = AppFrame::from_json(bytes) else {
            panic!()
        };
        let proof = ExtFrame::Proof {
            mac: proof_mac(key, &nonce_e, &nonce),
        };
        let out = s.on_frame(&proof.to_json(), 0, &keyring);
        assert!(matches!(out[1], Output::Session { .. }));
        (s, nonce)
    }

    #[test]
    fn counter_exhaustion_closes() {
        let key = PairKey::from_bytes([3u8; 32]);
        let (mut s, _) = in_session(&key);
        let State::Session(session) = &mut s.state else {
            panic!()
        };
        session.channel.set_counters(u64::MAX, 0);
        let out = s.push(&Push::Items);
        assert!(matches!(out[..], [Output::Close(CloseReason::Exhausted)]));
        assert!(s.is_closed());
    }

    #[test]
    fn replies_too_large_for_a_frame_become_invalid() {
        use crate::crypto::{open, session_keys};
        use crate::ops::Secret;

        // `{"i":1,"ok":true,"username":"","password":"..."}` around the password.
        let overhead = r#"{"i":1,"ok":true,"username":"","password":""}"#.len();
        let fill = |n: usize| Reply::Fill {
            username: String::new(),
            password: Secret::new("x".repeat(n)),
            otp: None,
        };
        for (len, fits) in [
            (MAX_PLAINTEXT - overhead, true),
            (MAX_PLAINTEXT - overhead + 1, false),
        ] {
            let key = PairKey::from_bytes([3u8; 32]);
            let (mut s, nonce_a) = in_session(&key);
            let keys = session_keys(&key, &[1u8; 32], &nonce_a);
            let request = ExtFrame::M {
                d: crate::crypto::seal(&keys.e2a, 0, br#"{"i":1,"op":"fill","id":"a","url":"u"}"#),
            };
            assert!(matches!(
                s.on_frame(&request.to_json(), 0, &Open(None))[..],
                [Output::Request(_)]
            ));
            let out = s.reply(1, Ok(fill(len))).unwrap();
            let [Output::Send(frame)] = &out[..] else {
                panic!("{out:?}")
            };
            assert!(frame.len() <= MAX_FRAME);
            let Some(AppFrame::M { d }) = AppFrame::from_json(frame) else {
                panic!()
            };
            let plain = open(&keys.a2e, 0, &d).unwrap();
            let v: serde_json::Value = serde_json::from_slice(&plain).unwrap();
            assert_eq!(v["ok"], fits, "{len}");
            if fits {
                assert_eq!(
                    frame.len(),
                    MAX_FRAME,
                    "the largest reply fills a frame exactly"
                );
            } else {
                assert_eq!(v["error"], "invalid");
            }
        }
    }

    #[test]
    fn host_header_checks() {
        let keyring = Open(None);
        let mut s = Server::new(config());
        let wrong = br#"{"host":1,"browser":"chrome","origin":"chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/"}"#;
        assert!(matches!(
            s.on_frame(wrong, 0, &keyring)[..],
            [Output::Close(CloseReason::Origin)]
        ));

        for bad in [
            &br#"{"host":2,"browser":"chrome","origin":"chrome-extension://hjeamaeppfbienbpfalmjlajogcadadp/"}"#[..],
            br#"{"host":1,"browser":"Chrome!","origin":"chrome-extension://hjeamaeppfbienbpfalmjlajogcadadp/"}"#,
            br#"{"host":1,"browser":"","origin":"chrome-extension://hjeamaeppfbienbpfalmjlajogcadadp/"}"#,
            br#"{"t":"hello"}"#,
        ] {
            let mut s = Server::new(config());
            assert!(matches!(s.on_frame(bad, 0, &keyring)[..], [Output::Close(CloseReason::Malformed)]));
        }

        let mut s = Server::new(config());
        assert!(s.on_frame(&header(), 0, &keyring).is_empty());
        assert_eq!(s.browser(), "chrome");
    }

    #[test]
    fn version_text_rules() {
        assert!(valid_version("1.0.4"));
        assert!(valid_version("1.0.4 beta"));
        assert!(!valid_version(""));
        assert!(!valid_version("1.0\n"));
        assert!(!valid_version(&"9".repeat(33)));
    }
}
