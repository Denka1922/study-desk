//! Settings for the speech listener that need no engine: which files each kind of model needs and how one stretch of
//! speech is cut out of a recording. Port of desktop/voice/ears-config.js.

pub const RATE: usize = 16_000;
pub const EAR_KINDS: [&str; 3] = ["nemo-ctc", "moonshine", "transducer"];

/// The files a listening model of this kind must have.
pub fn required(kind: &str) -> &'static [&'static str] {
    match kind {
        "nemo-ctc" => &["model.int8.onnx", "tokens.txt"],
        "moonshine" => &["encoder_model.ort", "decoder_model_merged.ort", "tokens.txt"],
        "transducer" => &["encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt"],
        _ => &[],
    }
}

/// Small per-model adjustments: a little recording around each stretch of speech, and/or louder sound.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Tune {
    pub gain: Option<f32>,
    pub context: Option<f32>,
}

/// One stretch of speech, ready for the recogniser: optionally with a little of the recording on each side (the model writes
/// capitals and full stops better when words are not cut off exactly), and optionally louder.
pub fn prepare_segment(all: &[f32], start: i64, seg: &[f32], tune: Tune) -> Vec<f32> {
    let pad = (tune.context.unwrap_or(0.0) * RATE as f32).round() as i64;
    let mut x: Vec<f32> = if pad > 0 {
        let from = (start - pad).max(0) as usize;
        let to = ((start + seg.len() as i64 + pad).max(0) as usize).min(all.len());
        all[from.min(to)..to].to_vec()
    } else {
        seg.to_vec()
    };
    if let Some(g) = tune.gain {
        if g != 1.0 {
            for v in &mut x {
                *v *= g;
            }
        }
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn required_files_per_kind() {
        assert_eq!(required("nemo-ctc"), ["model.int8.onnx", "tokens.txt"]);
        assert_eq!(required("moonshine").len(), 3);
        assert_eq!(required("transducer").len(), 4);
        assert!(required("whisper").is_empty());
        for k in EAR_KINDS {
            assert!(!required(k).is_empty());
        }
    }

    #[test]
    fn plain_segment_is_copied_unchanged() {
        let all: Vec<f32> = (0..100).map(|i| i as f32).collect();
        assert_eq!(prepare_segment(&all, 10, &all[10..20], Tune::default()), &all[10..20]);
    }

    #[test]
    fn context_adds_recording_on_both_sides_and_stops_at_the_edges() {
        let all: Vec<f32> = (0..40_000).map(|i| i as f32).collect();
        let t = Tune { context: Some(0.1), gain: None }; // 1600 samples
        let x = prepare_segment(&all, 10_000, &all[10_000..12_000], t);
        assert_eq!(x.len(), 2000 + 3200);
        assert_eq!(x[0], 8400.0);
        let edge = prepare_segment(&all, 500, &all[500..1000], t);
        assert_eq!(edge[0], 0.0, "never before the start");
        let end = prepare_segment(&all, 39_000, &all[39_000..40_000], t);
        assert_eq!(*end.last().unwrap(), 39_999.0, "never past the end");
    }

    #[test]
    fn gain_makes_it_louder() {
        let all = vec![0.1f32; 100];
        let x = prepare_segment(&all, 0, &all[0..10], Tune { gain: Some(4.0), context: None });
        assert!(x.iter().all(|v| (v - 0.4).abs() < 1e-6));
        let same = prepare_segment(&all, 0, &all[0..10], Tune { gain: Some(1.0), context: None });
        assert!(same.iter().all(|v| (v - 0.1).abs() < 1e-6));
    }
}
