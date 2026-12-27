//! The WebView2 runtime reads switches from the environment and from policy keys.
//! Either could turn on remote debugging or load another browser.

use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY};
use winreg::{RegKey, HKEY};

/// Value names are program names (or `*`), values are switches.
pub const POLICY_KEY: &str =
    r"Software\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments";

/// Removes every `WEBVIEW2_*` variable. Call before any thread starts.
pub fn clear_webview_env() {
    let names: Vec<_> = std::env::vars_os()
        .map(|(k, _)| k)
        .filter(|k| {
            k.to_string_lossy()
                .to_ascii_uppercase()
                .starts_with("WEBVIEW2_")
        })
        .collect();
    for name in names {
        std::env::remove_var(name);
    }
}

/// True when a machine or user policy adds browser arguments for `exe_name`.
pub fn policy_adds_args(exe_name: &str) -> bool {
    [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER]
        .into_iter()
        .any(|root| adds_args(root, POLICY_KEY, exe_name))
}

/// Whether the key at `path` names this program or every program with a non-empty value.
pub fn adds_args(root: HKEY, path: &str, exe_name: &str) -> bool {
    let Ok(key) = RegKey::predef(root).open_subkey_with_flags(path, KEY_READ | KEY_WOW64_64KEY)
    else {
        return false;
    };
    key.enum_values().flatten().any(|(name, value)| {
        let ours = name == "*" || name.eq_ignore_ascii_case(exe_name);
        ours && !value.to_string().trim().is_empty()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key of its own under HKCU, deleted at the end.
    struct TestKey(String);

    impl TestKey {
        fn new() -> TestKey {
            let mut b = [0u8; 4];
            getrandom::fill(&mut b).unwrap();
            TestKey(format!(
                r"Software\Obskure Test {}\Policy",
                crate::device::hex(&b)
            ))
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            let parent = self.0.rsplit_once('\\').unwrap().0;
            let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(parent);
        }
    }

    #[test]
    fn a_policy_naming_us_is_found() {
        let key = TestKey::new();
        assert!(
            !adds_args(HKEY_CURRENT_USER, &key.0, "obskure.exe"),
            "no key"
        );
        let (k, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(&key.0)
            .unwrap();
        k.set_value("other.exe", &"--remote-debugging-port=9222")
            .unwrap();
        assert!(
            !adds_args(HKEY_CURRENT_USER, &key.0, "obskure.exe"),
            "another program"
        );
        k.set_value("Obskure.EXE", &"").unwrap();
        assert!(
            !adds_args(HKEY_CURRENT_USER, &key.0, "obskure.exe"),
            "empty value"
        );
        k.set_value("Obskure.EXE", &"--remote-debugging-port=9222")
            .unwrap();
        assert!(adds_args(HKEY_CURRENT_USER, &key.0, "obskure.exe"));
        k.delete_value("Obskure.EXE").unwrap();
        k.set_value("*", &"--proxy-server=x").unwrap();
        assert!(
            adds_args(HKEY_CURRENT_USER, &key.0, "obskure.exe"),
            "every program"
        );
    }

    #[test]
    fn webview_variables_are_cleared() {
        std::env::set_var(
            "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
            "--remote-debugging-port=1",
        );
        std::env::set_var("webview2_user_data_folder", r"C:\x");
        std::env::set_var("OBSKURE_KEEP_ME", "1");
        clear_webview_env();
        assert!(std::env::var_os("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").is_none());
        assert!(std::env::var_os("webview2_user_data_folder").is_none());
        assert_eq!(std::env::var("OBSKURE_KEEP_ME").unwrap(), "1");
        std::env::remove_var("OBSKURE_KEEP_ME");
    }
}
