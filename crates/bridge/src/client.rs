//! The extension side of the protocol, for tests and end-to-end tools.
//!
//! The real extension is TypeScript; this mirrors it so the app and the host can be driven
//! without a browser. Like [`crate::server::Server`] it does no I/O.

use crate::crypto::{
    commitment, pairing_code, proof_mac, session_keys, transcript, verify_challenge, EphemeralKey,
    Nonce, PairKey,
};
use crate::entropy::{random, Entropy, OsEntropy};
use crate::ops::{self, ErrorCode, OpKind, Push, Reply, Request};
use crate::session::{Channel, ChannelError};
use crate::wire::{AppFrame, ExtFrame};
use crate::PROTOCOL_VERSION;
use std::collections::HashMap;
use std::fmt;
use std::mem;

/// What the extension keeps in `chrome.storage.local`.
#[derive(Clone)]
pub struct Pairing {
    pub id: String,
    pub key: PairKey,
}

impl fmt::Debug for Pairing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pairing")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientEvent {
    Locked {
        app: String,
        ext: String,
    },
    Ready,
    Unpaired {
        app: String,
        ext: String,
    },
    /// Show this code next to the one in the app.
    Code(String),
    /// Stored: [`Client::pairing`] now returns it. Say `hello` again to open a session.
    Paired(String),
    Denied,
    Session,
    Reply {
        i: u64,
        result: Result<Reply, ErrorCode>,
    },
    Push(Push),
    /// From the host: the app could not be reached.
    Offline,
    /// The owner quit the app. Do not start it again until they click something of ours.
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientOutput {
    Send(Vec<u8>),
    Event(ClientEvent),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ClientError {
    #[error("malformed frame")]
    Malformed,
    #[error("unexpected frame")]
    Unexpected,
    #[error("invalid public key")]
    BadKey,
    #[error("the app failed the challenge")]
    BadChallenge,
    #[error("session message rejected")]
    Tampered,
    #[error("session counter exhausted")]
    Exhausted,
    #[error("no random bytes")]
    Entropy,
    #[error("not possible in this state")]
    NotReady,
    #[error("closed")]
    Closed,
}

enum State {
    Idle,
    HelloSent {
        nonce_e: Nonce,
    },
    Unpaired,
    PairSent {
        key: Box<EphemeralKey>,
        nonce_e: Nonce,
    },
    AwaitAnswer {
        key: PairKey,
    },
    AwaitSession {
        channel: Box<Channel>,
    },
    Session {
        channel: Box<Channel>,
        pending: HashMap<u64, OpKind>,
    },
    Closed,
}

/// Holds keys, so it has no `Debug`.
pub struct Client {
    ext_version: String,
    entropy: Box<dyn Entropy>,
    pairing: Option<Pairing>,
    state: State,
    next_i: u64,
}

impl Client {
    pub fn new(ext_version: impl Into<String>, pairing: Option<Pairing>) -> Self {
        Self::with_entropy(ext_version, pairing, Box::new(OsEntropy))
    }

    pub fn with_entropy(
        ext_version: impl Into<String>,
        pairing: Option<Pairing>,
        entropy: Box<dyn Entropy>,
    ) -> Self {
        Self {
            ext_version: ext_version.into(),
            entropy,
            pairing,
            state: State::Idle,
            next_i: 1,
        }
    }

    pub fn pairing(&self) -> Option<&Pairing> {
        self.pairing.as_ref()
    }

    pub fn is_session(&self) -> bool {
        matches!(self.state, State::Session { .. })
    }

    pub fn is_closed(&self) -> bool {
        matches!(self.state, State::Closed)
    }

    /// `{t:"hello"}`, with the pairing id when there is one.
    pub fn hello(&mut self) -> Result<Vec<u8>, ClientError> {
        if !matches!(self.state, State::Idle | State::Unpaired) {
            return Err(ClientError::NotReady);
        }
        let nonce_e = random::<32>(self.entropy.as_mut()).map_err(|_| ClientError::Entropy)?;
        self.state = State::HelloSent { nonce_e };
        Ok(ExtFrame::Hello {
            v: PROTOCOL_VERSION,
            ext: self.ext_version.clone(),
            id: self.pairing.as_ref().map(|p| p.id.clone()),
            nonce: nonce_e,
        }
        .to_json())
    }

    /// `{t:"open"}`. Allowed at any time.
    pub fn open(&self) -> Vec<u8> {
        ExtFrame::Open.to_json()
    }

    /// `{t:"pair", commit}`. Only after `unpaired`.
    pub fn pair(&mut self) -> Result<Vec<u8>, ClientError> {
        if !matches!(self.state, State::Unpaired) {
            return Err(ClientError::NotReady);
        }
        let key =
            EphemeralKey::generate(self.entropy.as_mut()).map_err(|_| ClientError::Entropy)?;
        let nonce_e = random::<32>(self.entropy.as_mut()).map_err(|_| ClientError::Entropy)?;
        let commit = commitment(key.public(), &nonce_e);
        self.state = State::PairSent {
            key: Box::new(key),
            nonce_e,
        };
        Ok(ExtFrame::Pair { commit }.to_json())
    }

    /// Encrypts a request. Returns its `i` and the frame.
    pub fn request(&mut self, request: &Request) -> Result<(u64, Vec<u8>), ClientError> {
        let State::Session { channel, pending } = &mut self.state else {
            return Err(ClientError::NotReady);
        };
        let i = self.next_i;
        let d = channel
            .seal(&ops::encode_request(i, request))
            .map_err(|_| ClientError::Exhausted)?;
        self.next_i += 1;
        pending.insert(i, request.kind());
        Ok((i, ExtFrame::M { d }.to_json()))
    }

    /// A frame body arrived from the host. Any error closes the client.
    pub fn on_frame(&mut self, frame: &[u8]) -> Result<Vec<ClientOutput>, ClientError> {
        if matches!(self.state, State::Closed) {
            return Err(ClientError::Closed);
        }
        let result = match AppFrame::from_json(frame) {
            Some(frame) => self.step(frame),
            None => Err(ClientError::Malformed),
        };
        if result.is_err() {
            self.state = State::Closed;
        }
        result
    }

    fn step(&mut self, frame: AppFrame) -> Result<Vec<ClientOutput>, ClientError> {
        let event = |e| Ok(vec![ClientOutput::Event(e)]);
        match (mem::replace(&mut self.state, State::Closed), frame) {
            (_, AppFrame::Offline) => event(ClientEvent::Offline),
            (_, AppFrame::Quit) => event(ClientEvent::Quit),
            // In session a lock arrives as a push. Before it, even right after the proof,
            // the app answers `locked` instead.
            (State::Session { .. }, AppFrame::Locked { .. }) => Err(ClientError::Unexpected),
            (_, AppFrame::Locked { app, ext }) => {
                self.state = State::Idle;
                event(ClientEvent::Locked { app, ext })
            }
            (State::Idle, AppFrame::Ready) => {
                self.state = State::Idle;
                event(ClientEvent::Ready)
            }
            (State::HelloSent { .. }, AppFrame::Unpaired { app, ext }) => {
                self.state = State::Unpaired;
                event(ClientEvent::Unpaired { app, ext })
            }
            (State::PairSent { key, nonce_e }, AppFrame::PairKey { public, nonce }) => {
                let t = transcript(key.public(), &nonce_e, &public, &nonce);
                let pair_key = key.pair_key(&public, &t).map_err(|_| ClientError::BadKey)?;
                let open = ExtFrame::PairOpen {
                    public: *key.public(),
                    nonce: nonce_e,
                };
                self.state = State::AwaitAnswer { key: pair_key };
                Ok(vec![
                    ClientOutput::Send(open.to_json()),
                    ClientOutput::Event(ClientEvent::Code(pairing_code(&t))),
                ])
            }
            (State::AwaitAnswer { key }, AppFrame::Paired { id }) => {
                self.pairing = Some(Pairing {
                    id: id.clone(),
                    key,
                });
                self.state = State::Idle;
                event(ClientEvent::Paired(id))
            }
            (State::PairSent { .. } | State::AwaitAnswer { .. }, AppFrame::Denied) => {
                event(ClientEvent::Denied)
            }
            (State::HelloSent { nonce_e }, AppFrame::Challenge { nonce, mac }) => {
                let pairing = self.pairing.as_ref().ok_or(ClientError::Unexpected)?;
                if !verify_challenge(&pairing.key, &nonce_e, &nonce, &mac) {
                    return Err(ClientError::BadChallenge);
                }
                let proof = proof_mac(&pairing.key, &nonce_e, &nonce);
                let keys = session_keys(&pairing.key, &nonce_e, &nonce);
                self.state = State::AwaitSession {
                    channel: Box::new(Channel::new(&keys.e2a, &keys.a2e)),
                };
                Ok(vec![ClientOutput::Send(
                    ExtFrame::Proof { mac: proof }.to_json(),
                )])
            }
            (State::AwaitSession { channel }, AppFrame::Session) => {
                self.state = State::Session {
                    channel,
                    pending: HashMap::new(),
                };
                event(ClientEvent::Session)
            }
            (
                State::Session {
                    mut channel,
                    mut pending,
                },
                AppFrame::M { d },
            ) => {
                let plaintext = channel.open(&d).map_err(|e| match e {
                    ChannelError::Rejected => ClientError::Tampered,
                    ChannelError::Exhausted => ClientError::Exhausted,
                })?;
                let head = ops::head(&plaintext).ok_or(ClientError::Malformed)?;
                if head.ev.is_some() {
                    let push = ops::decode_push(&plaintext).ok_or(ClientError::Malformed)?;
                    self.state = if push == Push::Locked {
                        State::Idle
                    } else {
                        State::Session { channel, pending }
                    };
                    return event(ClientEvent::Push(push));
                }
                let i = head.i.ok_or(ClientError::Malformed)?;
                let kind = pending.remove(&i).ok_or(ClientError::Unexpected)?;
                let result = match (head.ok, head.error) {
                    (Some(true), _) => {
                        Ok(Reply::parse(kind, &plaintext).ok_or(ClientError::Malformed)?)
                    }
                    (Some(false), Some(code)) => Err(code),
                    _ => return Err(ClientError::Malformed),
                };
                self.state = State::Session { channel, pending };
                event(ClientEvent::Reply { i, result })
            }
            _ => Err(ClientError::Unexpected),
        }
    }
}
