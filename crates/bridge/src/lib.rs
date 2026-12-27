//! Framing, handshake and session encryption between the extension and the app.
//!
//! The contract is `docs/PROTOCOL.md`. The pieces:
//!
//! - [`frame`]: 32-bit little-endian length prefix, 1 MiB limit, over any `Read`/`Write`.
//! - [`wire`]: the JSON frames exchanged before the session.
//! - [`crypto`]: commitment, transcript, pairing code, MACs and key derivation.
//! - [`ops`]: typed requests, replies and pushes carried inside the session.
//! - [`server`]: the app side state machine. No I/O, no clock: time is passed in.
//! - [`client`]: the extension side state machine, for tests and tools.
//! - [`pipe`] (Windows): the named pipe listener and client used by the app and the host.

mod b64;
pub mod client;
pub mod crypto;
mod entropy;
pub mod frame;
mod json;
pub mod ops;
#[cfg(windows)]
pub mod pipe;
mod pipe_name;
pub mod server;
mod session;
pub mod wire;

pub use entropy::{Entropy, EntropyError, OsEntropy};
pub use pipe_name::pipe_name;

/// Fixed by the `key` in the extension manifest. See `docs/IDS.md`.
pub const EXTENSION_ID: &str = "hjeamaeppfbienbpfalmjlajogcadadp";

/// What Chrome passes to the host as its first argument, and what the host reports to the app.
pub const EXTENSION_ORIGIN: &str = "chrome-extension://hjeamaeppfbienbpfalmjlajogcadadp/";

/// Native messaging host name registered for the browsers.
pub const HOST_NAME: &str = "com.obskure.host";

/// The `v` in `hello`.
pub const PROTOCOL_VERSION: u32 = 1;

/// How long a pairing request lives.
pub const PAIRING_TTL_MS: u64 = 2 * 60 * 1000;
