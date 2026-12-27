#![allow(dead_code)]

use obskure_bridge::client::{Client, ClientEvent, ClientOutput};
use obskure_bridge::crypto::PairKey;
use obskure_bridge::server::{Keyring, Output, Server, ServerConfig};
use obskure_bridge::wire::HostHeader;
use obskure_bridge::{Entropy, EntropyError};
use std::collections::{HashMap, VecDeque};

/// Hands out scripted byte strings, each exactly the size asked for.
pub struct FixedEntropy(VecDeque<Vec<u8>>);

impl FixedEntropy {
    pub fn boxed(chunks: Vec<Vec<u8>>) -> Box<Self> {
        Box::new(Self(chunks.into()))
    }
}

impl Entropy for FixedEntropy {
    fn fill(&mut self, buf: &mut [u8]) -> Result<(), EntropyError> {
        let chunk = self.0.pop_front().ok_or(EntropyError)?;
        assert_eq!(chunk.len(), buf.len(), "scripted entropy out of step");
        buf.copy_from_slice(&chunk);
        Ok(())
    }
}

#[derive(Default)]
pub struct MemKeyring {
    pub locked: bool,
    pub keys: HashMap<String, PairKey>,
}

impl Keyring for MemKeyring {
    fn is_locked(&self) -> bool {
        self.locked
    }

    fn key(&self, id: &str) -> Option<PairKey> {
        self.keys.get(id).cloned()
    }
}

pub fn config() -> ServerConfig {
    ServerConfig {
        app_version: "0.1.0".into(),
        ext_version: "1.0.4".into(),
    }
}

pub fn header() -> Vec<u8> {
    HostHeader::new("chrome").to_json()
}

/// A server that has read the host header.
pub fn server() -> Server {
    let mut s = Server::new(config());
    assert!(s.on_frame(&header(), 0, &MemKeyring::default()).is_empty());
    s
}

pub fn sends(outputs: &[Output]) -> Vec<Vec<u8>> {
    outputs
        .iter()
        .filter_map(|o| match o {
            Output::Send(b) => Some(b.clone()),
            _ => None,
        })
        .collect()
}

pub fn client_sends(outputs: &[ClientOutput]) -> Vec<Vec<u8>> {
    outputs
        .iter()
        .filter_map(|o| match o {
            ClientOutput::Send(b) => Some(b.clone()),
            _ => None,
        })
        .collect()
}

pub fn client_events(outputs: &[ClientOutput]) -> Vec<ClientEvent> {
    outputs
        .iter()
        .filter_map(|o| match o {
            ClientOutput::Event(e) => Some(e.clone()),
            _ => None,
        })
        .collect()
}

pub fn json(bytes: &[u8]) -> serde_json::Value {
    serde_json::from_slice(bytes).expect("valid JSON")
}

/// Everything that passed between the two, and what each side reported.
#[derive(Default)]
pub struct Trace {
    pub server: Vec<Output>,
    pub client: Vec<ClientEvent>,
    /// `true` for frames from the extension.
    pub frames: Vec<(bool, Vec<u8>)>,
}

/// Feeds `first` (from the client) to the server and relays frames both ways until both
/// sides are quiet.
pub fn pump(
    server: &mut Server,
    client: &mut Client,
    keyring: &MemKeyring,
    now: u64,
    first: impl FnOnce(&mut Client) -> Vec<u8>,
) -> Trace {
    let mut trace = Trace::default();
    let mut to_server = VecDeque::from([first(client)]);
    while let Some(frame) = to_server.pop_front() {
        trace.frames.push((true, frame.clone()));
        for output in server.on_frame(&frame, now, keyring) {
            match output {
                Output::Send(bytes) => {
                    trace.frames.push((false, bytes.clone()));
                    let outputs = client
                        .on_frame(&bytes)
                        .expect("client accepts the server's frames");
                    to_server.extend(client_sends(&outputs));
                    trace.client.extend(client_events(&outputs));
                }
                other => trace.server.push(other),
            }
        }
    }
    trace
}

/// Feeds server outputs (from `answer`, `tick`, pushes...) to the client.
pub fn deliver(
    outputs: Vec<Output>,
    client: &mut Client,
) -> (Vec<Output>, Vec<ClientEvent>, Vec<Vec<u8>>) {
    let mut rest = Vec::new();
    let mut events = Vec::new();
    let mut replies = Vec::new();
    for output in outputs {
        match output {
            Output::Send(bytes) => {
                let outputs = client
                    .on_frame(&bytes)
                    .expect("client accepts the server's frames");
                replies.extend(client_sends(&outputs));
                events.extend(client_events(&outputs));
            }
            other => rest.push(other),
        }
    }
    (rest, events, replies)
}
