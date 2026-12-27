//! What a connection did that it may still come back to: its automatic saves, to take them
//! back, and the passwords it generated for no page yet, to keep one once it is used. A
//! browser can only name its own.

use obskure_bridge::ops::Secret;
use obskure_core::Undo;

/// More than a page can show at once. The vault refuses an undo after two minutes anyway.
const KEEP: usize = 16;
/// The generator makes a new password with every move of its slider; only the last shown
/// can be used.
const MADE: usize = 8;

#[derive(Default)]
pub struct Saves {
    undos: Vec<Undo>,
    made: Vec<Secret>,
}

impl Saves {
    pub fn add(&mut self, undo: Undo) {
        push(&mut self.undos, undo, KEEP);
    }

    /// The latest save of `id`, taken out.
    pub fn take(&mut self, id: &str) -> Option<Undo> {
        let at = self.undos.iter().rposition(|u| u.id() == id)?;
        Some(self.undos.remove(at))
    }

    pub fn add_made(&mut self, password: Secret) {
        push(&mut self.made, password, MADE);
    }

    /// True once for each password this connection generated without a page.
    pub fn take_made(&mut self, password: &Secret) -> bool {
        match self.made.iter().position(|m| m == password) {
            Some(at) => {
                self.made.remove(at);
                true
            }
            None => false,
        }
    }

    pub fn clear(&mut self) {
        self.undos.clear();
        self.made.clear();
    }
}

fn push<T>(list: &mut Vec<T>, value: T, max: usize) {
    if list.len() == max {
        list.remove(0);
    }
    list.push(value);
}
