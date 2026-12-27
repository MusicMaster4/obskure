//! A crash must leave no dump behind: a dump of this process can hold the vault key and
//! whatever was decrypted at that moment.
//!
//! A panic ends the process from its hook, before Rust's abort, which Windows would report
//! as a fast fail with a dump. Exceptions nobody handles end it the same way, before
//! Windows Error Reporting sees them. What still reaches WER (a fast fail from native
//! code) finds the app excluded, and the key pages excluded from any dump (see
//! `obskure-core`'s locked memory).

use windows::core::HSTRING;
use windows::Win32::System::Diagnostics::Debug::{
    SetErrorMode, SetUnhandledExceptionFilter, EXCEPTION_EXECUTE_HANDLER, EXCEPTION_POINTERS,
    SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX,
};
use windows::Win32::System::ErrorReporting::{
    WerAddExcludedApplication, WerSetFlags, WER_FAULT_REPORTING_FLAG_NOHEAP,
};
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};

/// Exit code after a panic or an unhandled exception.
pub const CRASHED: u32 = 0x0B5C_DEAD;

fn end_now() -> ! {
    // SAFETY: ends this process; nothing runs after it.
    let _ = unsafe { TerminateProcess(GetCurrentProcess(), CRASHED) };
    // TerminateProcess on ourselves does not return; satisfy the type anyway.
    std::process::abort()
}

unsafe extern "system" fn on_exception(_: *const EXCEPTION_POINTERS) -> i32 {
    end_now();
    #[allow(unreachable_code)]
    EXCEPTION_EXECUTE_HANDLER
}

/// Installs the panic hook and the exception filter, and keeps Windows from showing or
/// collecting anything for this process. Child processes inherit the error mode.
pub fn guard() {
    std::panic::set_hook(Box::new(|info| {
        // Debug builds say where, never what: a payload could carry a secret.
        if cfg!(debug_assertions) {
            if let Some(at) = info.location() {
                eprintln!("panic at {}:{}", at.file(), at.line());
            }
        }
        end_now();
    }));
    // SAFETY: process-wide settings, no pointers kept beyond a function pointer.
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
        SetUnhandledExceptionFilter(Some(on_exception));
        let _ = WerSetFlags(WER_FAULT_REPORTING_FLAG_NOHEAP);
    }
}

/// Excludes the program named `exe` from error reporting for this user. Writes one value
/// under HKCU, so only release builds call it at startup.
pub fn exclude_from_reports(exe: &str) -> windows::core::Result<()> {
    // SAFETY: a NUL-terminated string that outlives the call.
    unsafe { WerAddExcludedApplication(&HSTRING::from(exe), false) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    const EXCLUDED: &str =
        r"Software\Microsoft\Windows\Windows Error Reporting\ExcludedApplications";

    fn child(test: &str) -> std::process::Output {
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test, "--nocapture", "--include-ignored"])
            .env("OBSKURE_CRASH_CHILD", "1")
            .output()
            .unwrap()
    }

    #[test]
    fn a_panic_ends_the_process_at_once_and_quietly() {
        if std::env::var_os("OBSKURE_CRASH_CHILD").is_some() {
            return;
        }
        let out = child("harden::crash::tests::child_panics");
        let text = String::from_utf8_lossy(&out.stderr) + String::from_utf8_lossy(&out.stdout);
        assert_eq!(out.status.code(), Some(CRASHED as i32), "{text}");
        assert!(
            !text.contains("secret-payload"),
            "the payload is never printed: {text}"
        );
        assert!(text.contains("before the panic"), "the child ran: {text}");
        assert!(
            !text.contains("after the panic"),
            "nothing ran after: {text}"
        );
    }

    #[test]
    fn an_access_violation_ends_the_process_at_once() {
        if std::env::var_os("OBSKURE_CRASH_CHILD").is_some() {
            return;
        }
        let out = child("harden::crash::tests::child_faults");
        assert_eq!(out.status.code(), Some(CRASHED as i32));
    }

    #[test]
    #[ignore = "run by a_panic_ends_the_process_at_once_and_quietly"]
    fn child_panics() {
        if std::env::var_os("OBSKURE_CRASH_CHILD").is_none() {
            return;
        }
        guard();
        println!("before the panic");
        let secret = String::from("secret-payload");
        std::thread::spawn(move || panic!("{secret}")).join().ok();
        println!("after the panic");
    }

    #[test]
    #[ignore = "run by an_access_violation_ends_the_process_at_once"]
    fn child_faults() {
        if std::env::var_os("OBSKURE_CRASH_CHILD").is_none() {
            return;
        }
        guard();
        // SAFETY: deliberately not; the filter ends the process before anything else runs.
        unsafe { std::ptr::read_volatile(std::ptr::null::<u8>().wrapping_add(16)) };
        println!("after the fault");
    }

    #[test]
    fn exclusion_is_written_for_the_named_program() {
        let mut b = [0u8; 4];
        getrandom::fill(&mut b).unwrap();
        let name = format!("obskure-test-{}.exe", crate::device::hex(&b));
        exclude_from_reports(&name).unwrap();
        let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(
            EXCLUDED,
            winreg::enums::KEY_READ | winreg::enums::KEY_SET_VALUE,
        );
        let key = key.unwrap();
        let value: Result<u32, _> = key.get_value(&name);
        let _ = key.delete_value(&name);
        assert_eq!(value.unwrap(), 1);
        assert!(key.get_value::<u32, _>(&name).is_err(), "cleaned up");
    }
}
