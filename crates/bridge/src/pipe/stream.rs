use super::event::{overlapped, Event};
use super::process::{process_image, same_file};
use super::wide;
use std::io::{self, ErrorKind, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_OPERATION_ABORTED, ERROR_PIPE_NOT_CONNECTED, GENERIC_READ,
    GENERIC_WRITE, HANDLE,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE, OPEN_EXISTING,
    SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};
use windows::Win32::System::Pipes::{GetNamedPipeServerProcessId, WaitNamedPipeW};

/// Largest single read or write handed to the kernel.
const CHUNK: usize = 1 << 20;

struct Shared {
    handle: OwnedHandle,
    stop: Event,
    peer_pid: u32,
}

impl Shared {
    fn raw(&self) -> HANDLE {
        HANDLE(self.handle.as_raw_handle())
    }
}

/// One end of a connected pipe.
pub struct PipeStream {
    shared: Arc<Shared>,
    read_event: Event,
    write_event: Event,
}

/// The reading half. Reads return `Ok(0)` when the other end closed.
pub struct PipeReader {
    shared: Arc<Shared>,
    event: Event,
}

/// The writing half.
pub struct PipeWriter {
    shared: Arc<Shared>,
    event: Event,
}

/// Wakes any blocked read or write on the connection and makes later ones fail.
/// The handle itself closes when the last half is dropped.
#[derive(Clone)]
pub struct PipeCloser(Arc<Shared>);

impl PipeStream {
    pub(crate) fn from_handle(handle: OwnedHandle, peer_pid: u32) -> io::Result<Self> {
        Ok(Self {
            shared: Arc::new(Shared {
                handle,
                stop: Event::new()?,
                peer_pid,
            }),
            read_event: Event::new()?,
            write_event: Event::new()?,
        })
    }

    /// Connects to a listening pipe. `NotFound` when no server exists; raw OS error 231
    /// (`ERROR_PIPE_BUSY`) when every instance is taken, see [`PipeStream::wait`].
    ///
    /// The server may identify the client but not impersonate it.
    pub fn connect(name: &str) -> io::Result<Self> {
        let name = wide(name);
        // SAFETY: `name` is NUL terminated and outlives the call.
        let raw = unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                None,
            )
        }?;
        // SAFETY: CreateFileW returned a new handle that nothing else owns.
        let handle = unsafe { OwnedHandle::from_raw_handle(raw.0) };
        let mut pid = 0u32;
        // SAFETY: `raw` is the live pipe handle owned by `handle`.
        unsafe { GetNamedPipeServerProcessId(raw, &mut pid) }?;
        Self::from_handle(handle, pid)
    }

    /// Waits until an instance of `name` is free. False on timeout or if it does not exist.
    pub fn wait(name: &str, timeout: Duration) -> bool {
        let name = wide(name);
        let ms = u32::try_from(timeout.as_millis())
            .unwrap_or(u32::MAX - 1)
            .max(1);
        // SAFETY: `name` is NUL terminated and outlives the call.
        unsafe { WaitNamedPipeW(PCWSTR(name.as_ptr()), ms) }.as_bool()
    }

    /// The server's process id on a client, the client's on a server.
    pub fn peer_process_id(&self) -> u32 {
        self.shared.peer_pid
    }

    /// True when the process on the other end runs from the file at `image`. False when
    /// it cannot be checked.
    pub fn peer_is(&self, image: &Path) -> bool {
        process_image(self.shared.peer_pid)
            .and_then(|actual| same_file(&actual, image))
            .unwrap_or(false)
    }

    pub fn closer(&self) -> PipeCloser {
        PipeCloser(self.shared.clone())
    }

    /// Splits into halves that can be used from two threads at once.
    pub fn split(self) -> (PipeReader, PipeWriter) {
        (
            PipeReader {
                shared: self.shared.clone(),
                event: self.read_event,
            },
            PipeWriter {
                shared: self.shared,
                event: self.write_event,
            },
        )
    }
}

impl PipeCloser {
    pub fn close(&self) {
        self.0.stop.set();
    }
}

fn closed_locally() -> io::Error {
    io::Error::new(ErrorKind::ConnectionAborted, "pipe closed locally")
}

fn is_os(e: &io::Error, code: windows::Win32::Foundation::WIN32_ERROR) -> bool {
    e.raw_os_error() == Some(code.0 as i32)
}

fn read_on(shared: &Shared, event: &Event, buf: &mut [u8]) -> io::Result<usize> {
    if buf.is_empty() {
        return Ok(0);
    }
    if shared.stop.is_set() {
        return Err(closed_locally());
    }
    let len = buf.len().min(CHUNK);
    let file = shared.raw();
    // SAFETY: `overlapped` waits for the read to finish before `buf` goes out of scope.
    let result = overlapped(file, event, &shared.stop, |ov| unsafe {
        ReadFile(file, Some(&mut buf[..len]), None, Some(ov))
    });
    match result {
        Ok(n) => Ok(n as usize),
        Err(e) if is_os(&e, ERROR_BROKEN_PIPE) || is_os(&e, ERROR_PIPE_NOT_CONNECTED) => Ok(0),
        Err(e) if is_os(&e, ERROR_OPERATION_ABORTED) => Err(closed_locally()),
        Err(e) => Err(e),
    }
}

fn write_on(shared: &Shared, event: &Event, buf: &[u8]) -> io::Result<usize> {
    if buf.is_empty() {
        return Ok(0);
    }
    if shared.stop.is_set() {
        return Err(closed_locally());
    }
    let len = buf.len().min(CHUNK);
    let file = shared.raw();
    // SAFETY: `overlapped` waits for the write to finish before `buf` goes out of scope.
    let result = overlapped(file, event, &shared.stop, |ov| unsafe {
        WriteFile(file, Some(&buf[..len]), None, Some(ov))
    });
    match result {
        Ok(0) => Err(io::Error::new(
            ErrorKind::WriteZero,
            "pipe accepted nothing",
        )),
        Ok(n) => Ok(n as usize),
        Err(e) if is_os(&e, ERROR_OPERATION_ABORTED) => Err(closed_locally()),
        Err(e) => Err(e),
    }
}

impl Read for PipeStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        read_on(&self.shared, &self.read_event, buf)
    }
}

impl Write for PipeStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        write_on(&self.shared, &self.write_event, buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for PipeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        read_on(&self.shared, &self.event, buf)
    }
}

impl Write for PipeWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        write_on(&self.shared, &self.event, buf)
    }

    /// A completed write is already in the pipe.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
