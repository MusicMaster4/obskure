//! An authenticated session: one key and one exact counter per direction.
//!
//! The counter is never sent. The receiver decrypts with the counter it expects, so a
//! replayed, reordered, dropped or reflected message fails to decrypt.

use crate::crypto::{open_with, seal_with, SessionKey};
use aes_gcm::Aes256Gcm;
use zeroize::Zeroizing;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelError {
    /// Wrong key, wrong counter or modified bytes.
    Rejected,
    /// The counter would wrap.
    Exhausted,
}

pub struct Channel {
    send: Aes256Gcm,
    recv: Aes256Gcm,
    sent: u64,
    received: u64,
}

impl Channel {
    pub fn new(send: &SessionKey, recv: &SessionKey) -> Self {
        Self {
            send: send.cipher(),
            recv: recv.cipher(),
            sent: 0,
            received: 0,
        }
    }

    pub fn seal(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, ChannelError> {
        let counter = self.sent;
        self.sent = counter.checked_add(1).ok_or(ChannelError::Exhausted)?;
        Ok(seal_with(&self.send, counter, plaintext))
    }

    pub fn open(&mut self, ciphertext: &[u8]) -> Result<Zeroizing<Vec<u8>>, ChannelError> {
        let counter = self.received;
        let next = counter.checked_add(1).ok_or(ChannelError::Exhausted)?;
        let plaintext = open_with(&self.recv, counter, ciphertext).ok_or(ChannelError::Rejected)?;
        self.received = next;
        Ok(plaintext)
    }

    #[cfg(test)]
    pub fn set_counters(&mut self, sent: u64, received: u64) {
        self.sent = sent;
        self.received = received;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::{session_keys, PairKey};

    fn pair() -> (Channel, Channel) {
        let keys = session_keys(&PairKey::from_bytes([1u8; 32]), &[2u8; 32], &[3u8; 32]);
        (
            Channel::new(&keys.e2a, &keys.a2e),
            Channel::new(&keys.a2e, &keys.e2a),
        )
    }

    #[test]
    fn in_order_both_ways() {
        let (mut ext, mut app) = pair();
        for n in 0..3u8 {
            let m = ext.seal(&[n]).unwrap();
            assert_eq!(&app.open(&m).unwrap()[..], &[n]);
            let r = app.seal(&[n, n]).unwrap();
            assert_eq!(&ext.open(&r).unwrap()[..], &[n, n]);
        }
    }

    #[test]
    fn replay_and_reorder_fail() {
        let (mut ext, mut app) = pair();
        let first = ext.seal(b"1").unwrap();
        let second = ext.seal(b"2").unwrap();
        assert_eq!(app.open(&second), Err(ChannelError::Rejected));
        assert_eq!(&app.open(&first).unwrap()[..], b"1");
        assert_eq!(app.open(&first), Err(ChannelError::Rejected));
        assert_eq!(&app.open(&second).unwrap()[..], b"2");
    }

    #[test]
    fn reflection_fails() {
        let (mut ext, _) = pair();
        let mine = ext.seal(b"x").unwrap();
        assert_eq!(ext.open(&mine), Err(ChannelError::Rejected));
    }

    #[test]
    fn a_failed_open_does_not_advance() {
        let (mut ext, mut app) = pair();
        let m = ext.seal(b"ok").unwrap();
        let mut bad = m.clone();
        bad[0] ^= 1;
        assert_eq!(app.open(&bad), Err(ChannelError::Rejected));
        assert_eq!(&app.open(&m).unwrap()[..], b"ok");
    }

    #[test]
    fn counters_never_wrap() {
        let (mut ext, mut app) = pair();
        ext.set_counters(u64::MAX - 1, 0);
        let last = ext.seal(b"last").unwrap();
        assert_eq!(ext.seal(b"over"), Err(ChannelError::Exhausted));
        app.set_counters(0, u64::MAX - 1);
        assert_eq!(&app.open(&last).unwrap()[..], b"last");
        assert_eq!(app.open(&last), Err(ChannelError::Exhausted));
    }
}
