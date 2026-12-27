// Release builds have no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[global_allocator]
static HEAP: obskure_app::harden::Wiping = obskure_app::harden::Wiping;

fn main() {
    obskure_app::app::run();
}
