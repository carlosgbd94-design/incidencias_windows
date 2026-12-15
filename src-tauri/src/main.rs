// Sin consola en Windows en la versión de release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    control_pases_lib::run();
}
