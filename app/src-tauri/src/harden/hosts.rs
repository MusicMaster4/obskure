//! A native host registered under HKCU wins over the one the installer put in HKLM, so a
//! program of this user could point the browser at its own host. Release builds delete
//! any such registration with our name.

use obskure_bridge::HOST_NAME;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

/// Browsers the installer registers for, below `Software`.
pub const BROWSER_KEYS: [&str; 5] = [
    r"Google\Chrome",
    r"Microsoft\Edge",
    r"BraveSoftware\Brave-Browser",
    r"Chromium",
    r"Vivaldi",
];

/// Deletes `<base>\<browser>\NativeMessagingHosts\com.obskure.host` under HKCU. Returns
/// how many it removed.
pub fn remove_user_hosts(base: &str) -> usize {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    BROWSER_KEYS
        .iter()
        .filter(|browser| {
            let path = format!(r"{base}\{browser}\NativeMessagingHosts\{HOST_NAME}");
            hkcu.delete_subkey_all(path).is_ok()
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_registrations_are_removed() {
        let mut b = [0u8; 4];
        getrandom::fill(&mut b).unwrap();
        let base = format!(r"Software\Obskure Test {}", crate::device::hex(&b));
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let ours = format!(r"{base}\Google\Chrome\NativeMessagingHosts\{HOST_NAME}");
        let theirs = format!(r"{base}\Google\Chrome\NativeMessagingHosts\com.other.host");
        let edge = format!(r"{base}\Microsoft\Edge\NativeMessagingHosts\{HOST_NAME}");
        for path in [&ours, &theirs, &edge] {
            hkcu.create_subkey(path)
                .unwrap()
                .0
                .set_value("", &r"C:\evil\host.json")
                .unwrap();
        }
        let removed = remove_user_hosts(&base);
        let left = (
            hkcu.open_subkey(&ours).is_ok(),
            hkcu.open_subkey(&theirs).is_ok(),
        );
        hkcu.delete_subkey_all(&base).unwrap();
        assert_eq!(removed, 2);
        assert_eq!(left, (false, true), "only our name goes");
    }
}
