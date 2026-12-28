//! The Obskure desktop app: vault session, Windows integration, pipe server and updater.

pub mod app;
pub mod clipboard;
pub mod config;
pub mod desktop;
pub mod device;
pub mod error;
pub mod harden;
pub mod instance;
pub mod login;
pub mod paths;
mod phone;
pub mod pipe;
pub mod print;
pub mod qr;
pub mod session;
pub mod shell;
pub mod system;
#[cfg(debug_assertions)]
pub mod testing;
pub mod updater;
