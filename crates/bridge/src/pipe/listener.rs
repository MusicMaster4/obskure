use super::event::{overlapped, Event};
use super::security::UserOnly;
use super::stream::PipeStream;
use super::wide;
use std::io::{self, ErrorKind};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, HANDLE,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};

const BUFFER: u32 = 64 * 1024;

/// The app's end: accepts one connection at a time, each on its own pipe instance.
///
/// The name stays owned for as long as the listener lives: the first instance is created
/// with `FILE_FLAG_FIRST_PIPE_INSTANCE`, and the next one always exists before a connected
/// instance is handed out. That does not stop other processes of the same user from adding
/// instances of their own: the access that lets them connect also lets them create one.
/// Clients must check the server's image (the host does, in release builds) and must not
/// trust the pipe for anything the session's keys do not protect.
pub struct PipeListener {
    name: Vec<u16>,
    security: UserOnly,
    next: Option<OwnedHandle>,
    connect_event: Event,
    stop: Arc<Event>,
}

/// Ends a blocked or future [`PipeListener::accept`]. Can be sent to another thread.
#[derive(Clone)]
pub struct Stopper(Arc<Event>);

impl Stopper {
    pub fn stop(&self) {
        self.0.set();
    }
}

impl PipeListener {
    /// Creates the first instance of `name`. `AddrInUse` if any process already has one.
    pub fn bind(name: &str) -> io::Result<Self> {
        let mut listener = Self {
            name: wide(name),
            security: UserOnly::new()?,
            next: None,
            connect_event: Event::new()?,
            stop: Arc::new(Event::new()?),
        };
        let first = listener.create(true).map_err(|e| {
            if e.raw_os_error() == Some(ERROR_ACCESS_DENIED.0 as i32) {
                io::Error::new(ErrorKind::AddrInUse, "pipe name already taken")
            } else {
                e
            }
        })?;
        listener.next = Some(first);
        Ok(listener)
    }

    pub fn stopper(&self) -> Stopper {
        Stopper(self.stop.clone())
    }

    /// Waits for the next client. `Ok(None)` once stopped.
    ///
    /// Check the client with [`PipeStream::peer_process_id`] and
    /// [`super::process_image`] before trusting it.
    pub fn accept(&mut self) -> io::Result<Option<PipeStream>> {
        loop {
            if self.stop.is_set() {
                return Ok(None);
            }
            let instance = match self.next.take() {
                Some(instance) => instance,
                None => self.create(false)?,
            };
            let raw = HANDLE(instance.as_raw_handle());
            // SAFETY: `overlapped` waits for the connect to finish before returning.
            let result = overlapped(raw, &self.connect_event, &self.stop, |ov| unsafe {
                ConnectNamedPipe(raw, Some(ov))
            });
            match result {
                Ok(_) => {}
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_CONNECTED.0 as i32) => {}
                // The client came and went before we looked.
                Err(e) if e.raw_os_error() == Some(ERROR_NO_DATA.0 as i32) => continue,
                Err(_) if self.stop.is_set() => {
                    self.next = Some(instance);
                    return Ok(None);
                }
                Err(e) => return Err(e),
            }
            // Keep the name owned before this instance leaves our hands. If that fails the
            // next accept tries again.
            self.next = self.create(false).ok();
            let mut pid = 0u32;
            // SAFETY: `raw` is the connected instance owned by `instance`.
            if unsafe { GetNamedPipeClientProcessId(raw, &mut pid) }.is_err() {
                continue;
            }
            return PipeStream::from_handle(instance, pid).map(Some);
        }
    }

    fn create(&self, first: bool) -> io::Result<OwnedHandle> {
        let mut open_mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
        if first {
            open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
        }
        let attributes = self.security.attributes();
        // SAFETY: `name` is NUL terminated; `attributes` points at a descriptor owned by self.
        let raw = unsafe {
            CreateNamedPipeW(
                PCWSTR(self.name.as_ptr()),
                open_mode,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                BUFFER,
                BUFFER,
                0,
                Some(&attributes),
            )
        };
        if raw.is_invalid() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a new handle that nothing else owns.
        Ok(unsafe { OwnedHandle::from_raw_handle(raw.0) })
    }
}
