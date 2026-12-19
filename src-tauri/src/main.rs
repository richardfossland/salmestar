// Skjuler konsollvinduet på Windows i release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    salmestar_lib::run()
}
