//! Length-prefixed frames: a 32-bit little-endian length, then the body.
//!
//! The same framing runs on the host's stdio and on the pipe.

use std::io::{self, ErrorKind, Read, Write};

/// Largest body allowed in either direction.
pub const MAX_FRAME: usize = 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    #[error("frame of {0} bytes is over the limit")]
    TooLarge(usize),
    #[error("stream ended inside a frame")]
    Truncated,
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Reads one frame. `Ok(None)` means the stream ended cleanly between frames.
///
/// The length is checked before anything is allocated.
pub fn read_frame<R: Read + ?Sized>(reader: &mut R) -> Result<Option<Vec<u8>>, FrameError> {
    let mut header = [0u8; 4];
    let mut filled = 0;
    while filled < header.len() {
        match reader.read(&mut header[filled..]) {
            Ok(0) if filled == 0 => return Ok(None),
            Ok(0) => return Err(FrameError::Truncated),
            Ok(n) => filled += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    let len = u32::from_le_bytes(header) as usize;
    if len > MAX_FRAME {
        return Err(FrameError::TooLarge(len));
    }
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body).map_err(|e| match e.kind() {
        ErrorKind::UnexpectedEof => FrameError::Truncated,
        _ => FrameError::Io(e),
    })?;
    Ok(Some(body))
}

/// Prefixes `body` with its length.
pub fn encode_frame(body: &[u8]) -> Result<Vec<u8>, FrameError> {
    if body.len() > MAX_FRAME {
        return Err(FrameError::TooLarge(body.len()));
    }
    let mut out = Vec::with_capacity(4 + body.len());
    // Cannot truncate: MAX_FRAME fits in a u32.
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(body);
    Ok(out)
}

/// Writes one frame with a single `write_all`, then flushes.
pub fn write_frame<W: Write + ?Sized>(writer: &mut W, body: &[u8]) -> Result<(), FrameError> {
    let frame = encode_frame(body)?;
    writer.write_all(&frame)?;
    writer.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn framed(body: &[u8]) -> Vec<u8> {
        encode_frame(body).unwrap()
    }

    #[test]
    fn round_trip() {
        let mut buf = Vec::new();
        write_frame(&mut buf, br#"{"t":"open"}"#).unwrap();
        write_frame(&mut buf, b"").unwrap();
        let mut r = Cursor::new(buf);
        assert_eq!(read_frame(&mut r).unwrap().unwrap(), br#"{"t":"open"}"#);
        assert_eq!(read_frame(&mut r).unwrap().unwrap(), b"");
        assert!(read_frame(&mut r).unwrap().is_none());
    }

    #[test]
    fn little_endian_length() {
        assert_eq!(&framed(&[7u8; 258])[..4], &[2, 1, 0, 0]);
    }

    #[test]
    fn largest_frame_passes() {
        let body = vec![b'x'; MAX_FRAME];
        let mut r = Cursor::new(framed(&body));
        assert_eq!(read_frame(&mut r).unwrap().unwrap().len(), MAX_FRAME);
    }

    #[test]
    fn oversized_write_is_refused() {
        let mut buf = Vec::new();
        let err = write_frame(&mut buf, &vec![0u8; MAX_FRAME + 1]).unwrap_err();
        assert!(matches!(err, FrameError::TooLarge(n) if n == MAX_FRAME + 1));
        assert!(buf.is_empty());
    }

    #[test]
    fn oversized_read_is_refused_before_allocating() {
        let mut r = Cursor::new(u32::MAX.to_le_bytes().to_vec());
        assert!(
            matches!(read_frame(&mut r), Err(FrameError::TooLarge(n)) if n == u32::MAX as usize)
        );
        let mut r = Cursor::new(((MAX_FRAME + 1) as u32).to_le_bytes().to_vec());
        assert!(matches!(read_frame(&mut r), Err(FrameError::TooLarge(_))));
    }

    #[test]
    fn truncated_header() {
        let mut r = Cursor::new(vec![5, 0]);
        assert!(matches!(read_frame(&mut r), Err(FrameError::Truncated)));
    }

    #[test]
    fn truncated_body() {
        let mut bytes = framed(b"hello");
        bytes.truncate(7);
        let mut r = Cursor::new(bytes);
        assert!(matches!(read_frame(&mut r), Err(FrameError::Truncated)));
    }

    /// A reader that hands out one byte per call, like a slow pipe.
    struct Trickle(Cursor<Vec<u8>>);

    impl Read for Trickle {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = buf.len().min(1);
            self.0.read(&mut buf[..n])
        }
    }

    #[test]
    fn short_reads_are_reassembled() {
        let mut r = Trickle(Cursor::new(framed(b"abcdef")));
        assert_eq!(read_frame(&mut r).unwrap().unwrap(), b"abcdef");
        assert!(read_frame(&mut r).unwrap().is_none());
    }

    struct Failing;

    impl Read for Failing {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::new(ErrorKind::BrokenPipe, "gone"))
        }
    }

    #[test]
    fn io_errors_surface() {
        assert!(matches!(read_frame(&mut Failing), Err(FrameError::Io(_))));
    }
}
