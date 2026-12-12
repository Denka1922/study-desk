//! The real voice helper as a program of its own, for the ignored end-to-end test. The app itself starts its own executable
//! with `--voice-worker` instead (see voice::worker::run_if_worker).

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(studydesk_core::voice::worker::serve(&args, &studydesk_core::voice::worker::sherpa_loader));
}
