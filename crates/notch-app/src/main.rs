#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use core_state::NotchState;

fn main() {
    shell_win32::run(NotchState::default());
}
