// No console window. Inherited stdio still works when the browser starts us.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    obskure_host::run()
}
