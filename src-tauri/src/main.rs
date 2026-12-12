// No console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // The voice engine runs in a helper process: this same program, started with `--voice-worker <port> <token>`. It never
    // opens a window; it serves the app that started it and ends when that app closes the connection.
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = studydesk_core::voice::worker::run_if_worker(&args) {
        std::process::exit(code);
    }
    study_desk_lib::run()
}
