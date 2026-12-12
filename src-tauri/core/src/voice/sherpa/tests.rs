use super::structs::*;
use std::mem::size_of;

/// Sizes the C compiler gives for sherpa-onnx 2.0.2's own header (all 64-bit targets agree: only pointers, 32/64-bit integers and floats).
#[test]
fn struct_sizes_match_the_c_header() {
    let want: &[(&str, usize, usize)] = &[
        ("OfflineTtsVitsModelConfig", size_of::<OfflineTtsVitsModelConfig>(), 56),
        ("OfflineTtsMatchaModelConfig", size_of::<OfflineTtsMatchaModelConfig>(), 56),
        ("OfflineTtsKokoroModelConfig", size_of::<OfflineTtsKokoroModelConfig>(), 64),
        ("OfflineTtsKittenModelConfig", size_of::<OfflineTtsKittenModelConfig>(), 48),
        ("OfflineTtsZipvoiceModelConfig", size_of::<OfflineTtsZipvoiceModelConfig>(), 64),
        ("OfflineTtsPocketModelConfig", size_of::<OfflineTtsPocketModelConfig>(), 64),
        ("OfflineTtsSupertonicModelConfig", size_of::<OfflineTtsSupertonicModelConfig>(), 56),
        ("OfflineTtsModelConfig", size_of::<OfflineTtsModelConfig>(), 424),
        ("OfflineTtsConfig", size_of::<OfflineTtsConfig>(), 456),
        ("GenerationConfig", size_of::<GenerationConfig>(), 104),
        ("FeatureConfig", size_of::<FeatureConfig>(), 8),
        ("OfflineTransducerModelConfig", size_of::<OfflineTransducerModelConfig>(), 24),
        ("OfflineParaformerModelConfig", size_of::<OfflineParaformerModelConfig>(), 8),
        ("OfflineNemoEncDecCtcModelConfig", size_of::<OfflineNemoEncDecCtcModelConfig>(), 8),
        ("OfflineWhisperModelConfig", size_of::<OfflineWhisperModelConfig>(), 48),
        ("OfflineTdnnModelConfig", size_of::<OfflineTdnnModelConfig>(), 8),
        ("OfflineSenseVoiceModelConfig", size_of::<OfflineSenseVoiceModelConfig>(), 24),
        ("OfflineMoonshineModelConfig", size_of::<OfflineMoonshineModelConfig>(), 40),
        ("OfflineFireRedAsrModelConfig", size_of::<OfflineFireRedAsrModelConfig>(), 16),
        ("OfflineDolphinModelConfig", size_of::<OfflineDolphinModelConfig>(), 8),
        ("OfflineZipformerCtcModelConfig", size_of::<OfflineZipformerCtcModelConfig>(), 8),
        ("OfflineCanaryModelConfig", size_of::<OfflineCanaryModelConfig>(), 40),
        ("OfflineWenetCtcModelConfig", size_of::<OfflineWenetCtcModelConfig>(), 8),
        ("OfflineOmnilingualAsrCtcModelConfig", size_of::<OfflineOmnilingualAsrCtcModelConfig>(), 8),
        ("OfflineMedAsrCtcModelConfig", size_of::<OfflineMedAsrCtcModelConfig>(), 8),
        ("OfflineFunASRNanoModelConfig", size_of::<OfflineFunASRNanoModelConfig>(), 88),
        ("OfflineFireRedAsrCtcModelConfig", size_of::<OfflineFireRedAsrCtcModelConfig>(), 8),
        ("OfflineQwen3ASRModelConfig", size_of::<OfflineQwen3ASRModelConfig>(), 64),
        ("OfflineCohereTranscribeModelConfig", size_of::<OfflineCohereTranscribeModelConfig>(), 32),
        ("OfflineModelConfig", size_of::<OfflineModelConfig>(), 504),
        ("OfflineLMConfig", size_of::<OfflineLMConfig>(), 16),
        ("HomophoneReplacerConfig", size_of::<HomophoneReplacerConfig>(), 24),
        ("OfflineCtcFstDecoderConfig", size_of::<OfflineCtcFstDecoderConfig>(), 16),
        ("OfflineRecognizerConfig", size_of::<OfflineRecognizerConfig>(), 624),
        ("OfflineRecognizerResult", size_of::<OfflineRecognizerResult>(), 128),
        ("SileroVadModelConfig", size_of::<SileroVadModelConfig>(), 32),
        ("TenVadModelConfig", size_of::<TenVadModelConfig>(), 32),
        ("VadModelConfig", size_of::<VadModelConfig>(), 88),
        ("SpeechSegment", size_of::<SpeechSegment>(), 24),
    ];
    for (name, have, expect) in want {
        assert_eq!(have, expect, "{name}");
    }
}

// ---- real engine (ignored by default; needs the engine library and models on disk) --------------------------------
// STUDYDESK_SHERPA_LIB = folder with libsherpa-onnx-c-api, STUDYDESK_SHERPA_MODELS = folder with the unpacked
// kokoro-int8-multi-lang-v1_0, sherpa-onnx-moonshine-tiny-en-quantized-2026-02-27 and silero_vad.onnx.

fn env_dir(name: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var(name).unwrap_or_else(|_| panic!("set {name}")))
}

/// Straight-line resampling; good enough to feed the listener in a test.
fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    let n = (x.len() as u64 * to as u64 / from as u64) as usize;
    (0..n)
        .map(|i| {
            let pos = i as f64 * from as f64 / to as f64;
            let a = pos.floor() as usize;
            let b = (a + 1).min(x.len() - 1);
            let t = (pos - a as f64) as f32;
            x[a] * (1.0 - t) + x[b] * t
        })
        .collect()
}

#[test]
#[ignore = "needs the real engine library and models"]
fn real_sherpa_kokoro_says_a_sentence_and_moonshine_hears_it_back() {
    use super::*;
    let lib = std::sync::Arc::new(Lib::load(&env_dir("STUDYDESK_SHERPA_LIB")).expect("load the engine"));
    println!("engine version string: {}", lib.version());
    assert!(lib.version().contains("2.0.2"), "the layout was generated for 2.0.2");
    let models = env_dir("STUDYDESK_SHERPA_MODELS");

    let tts = Tts::new(lib.clone(), "kokoro", &models.join("kokoro-int8-multi-lang-v1_0"), 2).expect("load kokoro");
    let t0 = std::time::Instant::now();
    let said = tts.generate("Hello world. Please read this lesson carefully.", 3, 1.0, "en").expect("speak");
    println!("kokoro: {:.1}s of sound in {:?}", said.samples.len() as f32 / said.sample_rate as f32, t0.elapsed());
    assert_eq!(said.sample_rate, 24000);
    assert!(said.samples.len() > 24000 * 2, "at least two seconds of speech");
    assert!(said.samples.iter().any(|v| v.abs() > 0.1), "not silence");
    let faster = tts.generate("Hello world. Please read this lesson carefully.", 3, 1.6, "en").unwrap();
    assert!(faster.samples.len() < said.samples.len(), "a higher speed is shorter");

    let rec = Recognizer::new(lib.clone(), "moonshine", &models.join("sherpa-onnx-moonshine-tiny-en-quantized-2026-02-27"), 2).expect("load moonshine");
    let x = resample(&said.samples, 24000, 16000);
    // some quiet before the speech, like a real recording
    let mut rec_audio = vec![0.0f32; 8000];
    rec_audio.extend_from_slice(&x);
    let text = hear_all(&lib, &rec, &models.join("silero_vad.onnx"), &rec_audio, Default::default()).expect("hear");
    println!("heard: {text:?}");
    let low = text.to_lowercase();
    assert!(low.contains("hello") && low.contains("lesson"), "heard {text:?}");
    // silence gives no words, and no crash
    let nothing = hear_all(&lib, &rec, &models.join("silero_vad.onnx"), &vec![0.0f32; 16000 * 2], Default::default()).unwrap();
    assert_eq!(nothing, "");
}

#[test]
#[ignore = "needs the real engine library and models"]
fn real_sherpa_supertonic_speaks_english_and_turkish() {
    use super::*;
    let lib = std::sync::Arc::new(Lib::load(&env_dir("STUDYDESK_SHERPA_LIB")).expect("load the engine"));
    let models = env_dir("STUDYDESK_SHERPA_MODELS");
    let tts = Tts::new(lib.clone(), "supertonic", &models.join("sherpa-onnx-supertonic-3-tts-int8-2026-05-11"), 2).expect("load supertonic");
    let en = tts.generate("Hello world. Please read this lesson carefully.", 0, 1.0, "en").expect("english");
    let tr = tts.generate("Merhaba dünya, bu bir derstir.", 0, 1.0, "tr").expect("turkish");
    println!("supertonic: en {:.1}s, tr {:.1}s at {} Hz", en.samples.len() as f32 / en.sample_rate as f32, tr.samples.len() as f32 / tr.sample_rate as f32, en.sample_rate);
    assert!(en.samples.len() > en.sample_rate as usize && tr.samples.len() > tr.sample_rate as usize);
    // the English line is understood by the listener
    let rec = Recognizer::new(lib.clone(), "moonshine", &models.join("sherpa-onnx-moonshine-tiny-en-quantized-2026-02-27"), 2).unwrap();
    let mut audio = vec![0.0f32; 8000];
    audio.extend(resample(&en.samples, en.sample_rate, 16000));
    let text = hear_all(&lib, &rec, &models.join("silero_vad.onnx"), &audio, Default::default()).unwrap();
    println!("heard: {text:?}");
    assert!(text.to_lowercase().contains("lesson"), "heard {text:?}");
}
