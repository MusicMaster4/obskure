//! The named pipe between the host and the app (Windows only).
//!
//! - [`PipeListener`] is the app side: first instance only, remote clients rejected, a DACL
//!   that admits only the current user, and an accept loop that [`Stopper::stop`] ends.
//! - [`PipeStream`] is one connection, on either side. Handles are overlapped, so a
//!   [`PipeReader`] and a [`PipeWriter`] can block on different threads at the same time,
//!   and a [`PipeCloser`] can wake both.
//! - [`process_image`] and [`same_file`] check who is on the other end.
//!
//! How the app wires a connection to a [`crate::server::Server`]. The reader thread and the
//! app's own events (lock, unlock, the user's answer, pushes) share one lock, and frames are
//! written while it is held, so they leave in the order their counters were given.
//!
//! ```no_run
//! use obskure_bridge::frame::{read_frame, write_frame};
//! use obskure_bridge::pipe::{user_pipe_name, PipeListener, PipeWriter};
//! use obskure_bridge::server::{Keyring, Output, Server, ServerConfig};
//! use std::sync::{Arc, Mutex};
//!
//! struct Connection {
//!     server: Server,
//!     writer: PipeWriter,
//! }
//!
//! impl Connection {
//!     /// Carries out outputs in order. False when the connection should close.
//!     fn apply(&mut self, outputs: Vec<Output>) -> bool {
//!         for output in outputs {
//!             match output {
//!                 Output::Send(frame) => {
//!                     if write_frame(&mut self.writer, &frame).is_err() {
//!                         return false;
//!                     }
//!                 }
//!                 Output::Close(_) => return false,
//!                 // The app shows prompts, stores pairings and answers requests with
//!                 // `Server::reply`, then calls `apply` again with the result.
//!                 _ => {}
//!             }
//!         }
//!         true
//!     }
//! }
//!
//! fn serve(keyring: Arc<dyn Keyring + Send + Sync>, now: fn() -> u64) -> std::io::Result<()> {
//!     let mut listener = PipeListener::bind(&user_pipe_name(cfg!(debug_assertions))?)?;
//!     let host = std::env::current_exe()?.with_file_name("obskure-host.exe");
//!     while let Some(stream) = listener.accept()? {
//!         if !cfg!(debug_assertions) && !stream.peer_is(&host) {
//!             continue;
//!         }
//!         let closer = stream.closer();
//!         let (mut reader, writer) = stream.split();
//!         let config = ServerConfig { app_version: "0.1.0".into(), ext_version: "1.0.4".into() };
//!         let connection = Arc::new(Mutex::new(Connection { server: Server::new(config), writer }));
//!         // Keep `connection` (and `closer`, to drop it) where the app's events can reach it.
//!         let keyring = keyring.clone();
//!         std::thread::spawn(move || {
//!             while let Ok(Some(frame)) = read_frame(&mut reader) {
//!                 let mut c = connection.lock().unwrap();
//!                 let outputs = c.server.on_frame(&frame, now(), keyring.as_ref());
//!                 if !c.apply(outputs) {
//!                     break;
//!                 }
//!             }
//!             let mut c = connection.lock().unwrap();
//!             let outputs = c.server.disconnect();
//!             c.apply(outputs);
//!             closer.close();
//!         });
//!     }
//!     Ok(())
//! }
//! ```

mod event;
mod listener;
mod process;
mod security;
mod stream;

pub use listener::{PipeListener, Stopper};
pub use process::{current_user_sid, process_image, same_file};
pub use stream::{PipeCloser, PipeReader, PipeStream, PipeWriter};

use std::io;

/// This user's pipe name. Pass `cfg!(debug_assertions)` from the calling binary.
pub fn user_pipe_name(debug: bool) -> io::Result<String> {
    Ok(crate::pipe_name(&current_user_sid()?, debug))
}

pub(crate) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}
