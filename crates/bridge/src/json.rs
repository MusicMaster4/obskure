//! JSON that may hold secrets is written into one exactly sized buffer, so no
//! reallocation leaves a stray copy behind, and that buffer is wiped on drop.

use serde::Serialize;
use std::io;
use zeroize::Zeroizing;

struct Counter(usize);

impl io::Write for Counter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0 += buf.len();
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub fn to_secret_json<T: Serialize + ?Sized>(value: &T) -> serde_json::Result<Zeroizing<Vec<u8>>> {
    let mut counter = Counter(0);
    serde_json::to_writer(&mut counter, value)?;
    let mut out = Zeroizing::new(Vec::with_capacity(counter.0));
    serde_json::to_writer(&mut *out, value)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_capacity() {
        let out = to_secret_json(&serde_json::json!({"a": "b\"c", "n": [1, 2, 3]})).unwrap();
        assert_eq!(out.len(), out.capacity());
        assert_eq!(&out[..], br#"{"a":"b\"c","n":[1,2,3]}"#);
    }
}
