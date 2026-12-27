//! The automatic saves a connection made, so it can take them back. A browser can take
//! back only its own; the vault decides whether it still may.

use obskure_core::Undo;

/// More than a page can show at once. The vault refuses an undo after two minutes anyway.
const KEEP: usize = 16;

#[derive(Default)]
pub struct Saves(Vec<Undo>);

impl Saves {
    pub fn add(&mut self, undo: Undo) {
        if self.0.len() == KEEP {
            self.0.remove(0);
        }
        self.0.push(undo);
    }

    /// The latest save of `id`, taken out.
    pub fn take(&mut self, id: &str) -> Option<Undo> {
        let at = self.0.iter().rposition(|u| u.id() == id)?;
        Some(self.0.remove(at))
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}
