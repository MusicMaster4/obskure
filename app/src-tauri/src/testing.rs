//! Debug builds only: a desktop made of files, for end-to-end tests.
//!
//! - `dialog.txt`: the answer to the next file dialog, a path or nothing for cancel.
//!   Read and deleted by the dialog.
//! - `actions.log`: one line per thing handed to the shell or the printer.
//! - `clipboard.json`: what the clipboard would hold, as a SHA-256 so no secret lands in
//!   a file, and whether it carried the private formats.

use crate::clipboard::Board;
use crate::desktop::{Desktop, Filter};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::WebviewWindow;

pub struct TestDesktop {
    dir: PathBuf,
}

impl TestDesktop {
    pub fn new(dir: PathBuf) -> TestDesktop {
        let _ = fs::create_dir_all(&dir);
        TestDesktop { dir }
    }

    fn answer(&self) -> Option<PathBuf> {
        let file = self.dir.join("dialog.txt");
        let text = fs::read_to_string(&file).ok()?;
        let _ = fs::remove_file(&file);
        let path = text.trim();
        (!path.is_empty()).then(|| PathBuf::from(path))
    }

    fn record(&self, line: &str) -> io::Result<()> {
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("actions.log"))?;
        writeln!(log, "{line}")
    }
}

impl Desktop for TestDesktop {
    fn pick_file(&self, _: Option<&WebviewWindow>, title: &str, _: Filter) -> Option<PathBuf> {
        let _ = self.record(&format!("dialog {title}"));
        self.answer()
    }

    fn save_file(
        &self,
        _: Option<&WebviewWindow>,
        title: &str,
        _: &str,
        _: Filter,
    ) -> Option<PathBuf> {
        let _ = self.record(&format!("dialog {title}"));
        self.answer()
    }

    fn board(&self) -> Box<dyn Board> {
        Box::new(TestBoard {
            file: self.dir.join("clipboard.json"),
            state: Arc::new(Mutex::new(0)),
        })
    }

    fn open_url(&self, url: &str) -> io::Result<()> {
        if !crate::shell::web_address(url) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a web address",
            ));
        }
        self.record(&format!("open_url {url}"))
    }

    fn open_folder(&self, path: &Path) -> io::Result<()> {
        if !path.is_dir() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no such folder"));
        }
        self.record(&format!("open_folder {}", path.display()))
    }

    fn open_extensions_page(&self) -> io::Result<()> {
        self.record("open_extensions_page")
    }

    fn print(&self, _: isize, groups: &[String]) -> io::Result<bool> {
        self.record(&format!("print {} groups", groups.len()))?;
        Ok(true)
    }
}

struct TestBoard {
    file: PathBuf,
    state: Arc<Mutex<u32>>,
}

impl TestBoard {
    fn save(&self, sequence: u32, text: Option<(&str, bool)>) -> io::Result<()> {
        let body = match text {
            Some((text, private)) => serde_json::json!({
                "sequence": sequence,
                "sha256": crate::device::hex(&Sha256::digest(text.as_bytes())),
                "private": private,
            }),
            None => serde_json::json!({ "sequence": sequence, "empty": true }),
        };
        let tmp = self.file.with_extension("tmp");
        fs::write(&tmp, body.to_string())?;
        fs::rename(tmp, &self.file)
    }
}

impl Board for TestBoard {
    fn write(&self, text: &str, private: bool) -> io::Result<u32> {
        let mut seq = self.state.lock().unwrap_or_else(|p| p.into_inner());
        *seq += 1;
        self.save(*seq, Some((text, private)))?;
        Ok(*seq)
    }

    fn sequence(&self) -> u32 {
        *self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn clear_if(&self, sequence: u32) -> io::Result<bool> {
        let mut seq = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if *seq != sequence {
            return Ok(false);
        }
        *seq += 1;
        self.save(*seq, None)?;
        Ok(true)
    }
}
