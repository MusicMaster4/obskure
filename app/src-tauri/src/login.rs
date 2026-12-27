//! Launch at login: a value under HKCU `Run` that starts the app in the background.
//! Off unless the person turns it on.

use std::io;
use std::path::Path;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
use winreg::RegKey;

pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub struct Login {
    key: String,
    name: String,
}

impl Login {
    /// Debug builds use a value of their own, so they never replace the installed app's.
    pub fn new(debug: bool) -> Login {
        Login::at(RUN_KEY, if debug { "Obskure Dev" } else { "Obskure" })
    }

    pub fn at(key: &str, name: &str) -> Login {
        Login {
            key: key.to_owned(),
            name: name.to_owned(),
        }
    }

    pub fn command(exe: &Path) -> String {
        format!("\"{}\" --background", exe.display())
    }

    /// True when the value starts this executable.
    pub fn is_set(&self, exe: &Path) -> bool {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(&self.key, KEY_READ)
            .and_then(|k| k.get_value::<String, _>(&self.name))
            .is_ok_and(|v| v == Login::command(exe))
    }

    pub fn set(&self, on: bool, exe: &Path) -> io::Result<()> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if on {
            let (key, _) = hkcu.create_subkey(&self.key)?;
            return key.set_value(&self.name, &Login::command(exe));
        }
        match hkcu.open_subkey_with_flags(&self.key, KEY_SET_VALUE) {
            Ok(key) => match key.delete_value(&self.name) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// When on, points the value at this executable again, in case the app moved.
    pub fn refresh(&self, on: bool, exe: &Path) {
        if on && !self.is_set(exe) {
            let _ = self.set(true, exe);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_off_and_moved() {
        let mut b = [0u8; 4];
        getrandom::fill(&mut b).unwrap();
        let base = format!(r"Software\Obskure Test {}", crate::device::hex(&b));
        let login = Login::at(&format!(r"{base}\Run"), "Obskure");
        let exe = Path::new(r"C:\Program Files\Obskure\obskure.exe");
        let check = || -> io::Result<()> {
            assert!(!login.is_set(exe), "off by default");
            login.set(false, exe)?;
            login.set(true, exe)?;
            assert!(login.is_set(exe));
            let value: String = RegKey::predef(HKEY_CURRENT_USER)
                .open_subkey(format!(r"{base}\Run"))?
                .get_value("Obskure")?;
            assert_eq!(
                value,
                r#""C:\Program Files\Obskure\obskure.exe" --background"#
            );
            let moved = Path::new(r"D:\Apps\Obskure\obskure.exe");
            assert!(!login.is_set(moved));
            login.refresh(true, moved);
            assert!(login.is_set(moved));
            login.set(false, moved)?;
            assert!(!login.is_set(moved));
            login.set(false, moved)
        };
        let result = check();
        let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&base);
        result.unwrap();
    }
}
