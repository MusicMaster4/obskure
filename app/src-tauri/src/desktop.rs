//! What the app asks of the desktop around it: file dialogs, the clipboard, the shell
//! and the printer. Debug builds can swap all of it for files in a test folder, so an
//! end-to-end test never opens a dialog or touches the real clipboard.

use crate::clipboard::{Board, WinBoard};
use std::io;
use std::path::{Path, PathBuf};
use tauri::WebviewWindow;

/// A file type for a dialog: a name and extensions without dots.
#[derive(Debug, Clone, Copy)]
pub struct Filter {
    pub name: &'static str,
    pub extensions: &'static [&'static str],
}

pub trait Desktop: Send + Sync {
    fn pick_file(
        &self,
        owner: Option<&WebviewWindow>,
        title: &str,
        filter: Filter,
    ) -> Option<PathBuf>;
    fn save_file(
        &self,
        owner: Option<&WebviewWindow>,
        title: &str,
        name: &str,
        filter: Filter,
    ) -> Option<PathBuf>;
    fn board(&self) -> Box<dyn Board>;
    fn open_url(&self, url: &str) -> io::Result<()>;
    fn open_folder(&self, path: &Path) -> io::Result<()>;
    fn open_extensions_page(&self) -> io::Result<()>;
    /// False when the person cancelled.
    fn print(&self, owner: isize, groups: &[String]) -> io::Result<bool>;
}

pub struct RealDesktop;

impl Desktop for RealDesktop {
    fn pick_file(
        &self,
        owner: Option<&WebviewWindow>,
        title: &str,
        filter: Filter,
    ) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .add_filter(filter.name, filter.extensions);
        if let Some(owner) = owner {
            dialog = dialog.set_parent(owner);
        }
        dialog.pick_file()
    }

    fn save_file(
        &self,
        owner: Option<&WebviewWindow>,
        title: &str,
        name: &str,
        filter: Filter,
    ) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .set_file_name(name)
            .add_filter(filter.name, filter.extensions);
        if let Some(owner) = owner {
            dialog = dialog.set_parent(owner);
        }
        dialog.save_file()
    }

    fn board(&self) -> Box<dyn Board> {
        Box::new(WinBoard)
    }

    fn open_url(&self, url: &str) -> io::Result<()> {
        crate::shell::open_url(url)
    }

    fn open_folder(&self, path: &Path) -> io::Result<()> {
        crate::shell::open_folder(path)
    }

    fn open_extensions_page(&self) -> io::Result<()> {
        crate::shell::open_extensions_page()
    }

    fn print(&self, owner: isize, groups: &[String]) -> io::Result<bool> {
        crate::print::print(owner, groups)
    }
}

/// The real desktop, or in debug builds with `OBSKURE_TEST_DIR` the test one.
pub fn choose(test_dir: Option<&Path>) -> Box<dyn Desktop> {
    #[cfg(debug_assertions)]
    if let Some(dir) = test_dir {
        return Box::new(crate::testing::TestDesktop::new(dir.to_path_buf()));
    }
    let _ = test_dir;
    Box::new(RealDesktop)
}
