//! A stand-in for the voice helper, used only by the tests of the host. What it does is chosen by the model kind it is
//! asked to load: ok, slow, crash, err, badload, stall-load. Every load is noted in `<pack_dir>/loads.log`.

use studydesk_core::voice::worker::{serve, Init, Said, Voice};

struct Fake(String);

impl Voice for Fake {
    fn speak(&mut self, text: &str, _sid: i32, _speed: f32, lang: &str) -> Result<Said, String> {
        println!("native noise on stdout that must never be mistaken for a message");
        match self.0.as_str() {
            "crash" => std::process::exit(9),
            "err" => return Err("boom".into()),
            "slow" => std::thread::sleep(std::time::Duration::from_millis(text.len() as u64 * 100)),
            _ => {}
        }
        let rate = if lang == "tr" { 16000 } else { 22050 };
        let n = rate / 4;
        Ok(Said { samples: (0..n).map(|i| (i as f32 * 0.06).sin() * 0.5).collect(), sample_rate: rate })
    }
    fn hear(&mut self, samples: &[f32]) -> Result<String, String> {
        Ok(format!("heard {} samples", samples.len()))
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = serve(&args, &|init: &Init| {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(init.pack_dir.join("loads.log")) {
            let _ = writeln!(f, "{}:{}:{}", init.mode, init.kind, init.threads);
        }
        match init.kind.as_str() {
            "badload" => Err("The model files are damaged.".into()),
            "stall-load" => {
                std::thread::sleep(std::time::Duration::from_secs(10));
                Err("late".into())
            }
            k => Ok(Box::new(Fake(k.to_string())) as Box<dyn Voice>),
        }
    });
    std::process::exit(code);
}
