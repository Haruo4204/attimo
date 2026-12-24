//! Hears "clip that". Attimo starts this program while a game is held and "clip that" is on, sends
//! it the microphone as 16 kHz mono s16le on standard input, and reads one line for each time the
//! phrase was said. It ends when its input does, stores nothing and has no network code. Being a
//! program of its own keeps the speech engine out of Attimo's memory when it is not needed.
#![windows_subsystem = "windows"]

use std::ffi::{c_char, c_void, CStr};
use std::io::{Read, Write};
use std::ptr::null;

/// Word pieces of the model, how strongly to favour them, how sure to be, and a name. The other
/// phrases sound alike; having them as answers of their own keeps them from passing as the first.
const PHRASES: &CStr = c"\u{2581}C LI P \u{2581}THAT :2.5 #0.08 @clip
\u{2581}E QU I P \u{2581}THAT :1.5 #0.1 @other
\u{2581}S LI P \u{2581}THAT :1.5 #0.1 @other
\u{2581}C LI CK \u{2581}THAT :1.5 #0.1 @other
\u{2581}F LI P \u{2581}THAT :1.5 #0.1 @other
";
const RATE: i32 = 16_000;
/// 0.1 s of sound at a time.
const STEP: usize = 3_200;

type Text = *const c_char;

/// `SherpaOnnxKeywordSpotterConfig` of sherpa-onnx 2.0.4, its nested structs written out.
#[repr(C)]
struct Config {
    sample_rate: i32,
    feature_dim: i32,
    encoder: Text,
    decoder: Text,
    joiner: Text,
    paraformer: [Text; 2],
    zipformer2_ctc: Text,
    tokens: Text,
    num_threads: i32,
    provider: Text,
    debug: i32,
    model_type: Text,
    modeling_unit: Text,
    bpe_vocab: Text,
    tokens_buf: Text,
    tokens_buf_size: i32,
    nemo_ctc: Text,
    t_one_ctc: Text,
    kaldi: Text,
    max_active_paths: i32,
    num_trailing_blanks: i32,
    keywords_score: f32,
    keywords_threshold: f32,
    keywords_file: Text,
    keywords_buf: Text,
    keywords_buf_size: i32,
}

/// The start of `SherpaOnnxKeywordResult`; the rest is not read.
#[repr(C)]
struct Heard {
    keyword: Text,
}

#[link(name = "sherpa-onnx-c-api", kind = "dylib")]
extern "C" {
    fn SherpaOnnxCreateKeywordSpotter(config: *const Config) -> *const c_void;
    fn SherpaOnnxCreateKeywordStream(spotter: *const c_void) -> *const c_void;
    fn SherpaOnnxDestroyOnlineStream(stream: *const c_void);
    fn SherpaOnnxOnlineStreamAcceptWaveform(stream: *const c_void, rate: i32, samples: *const f32, n: i32);
    fn SherpaOnnxIsKeywordStreamReady(spotter: *const c_void, stream: *const c_void) -> i32;
    fn SherpaOnnxDecodeKeywordStream(spotter: *const c_void, stream: *const c_void);
    fn SherpaOnnxGetKeywordResult(spotter: *const c_void, stream: *const c_void) -> *const Heard;
    fn SherpaOnnxDestroyKeywordResult(result: *const Heard);
}

fn main() -> std::io::Result<()> {
    // The files are named relative to this folder, so its own name can hold any letters.
    if let Some(here) = std::env::current_exe()?.parent() { std::env::set_current_dir(here)?; }
    // The engine ends the program without a word when a file is missing.
    for file in ["encoder.onnx", "decoder.onnx", "joiner.onnx", "tokens.txt"] { std::fs::metadata(file)?; }
    let config = Config {
        sample_rate: RATE, feature_dim: 80,
        encoder: c"encoder.onnx".as_ptr(), decoder: c"decoder.onnx".as_ptr(), joiner: c"joiner.onnx".as_ptr(),
        paraformer: [null(); 2], zipformer2_ctc: null(), tokens: c"tokens.txt".as_ptr(),
        num_threads: 1, provider: c"cpu".as_ptr(), debug: 0,
        model_type: null(), modeling_unit: null(), bpe_vocab: null(), tokens_buf: null(), tokens_buf_size: 0,
        nemo_ctc: null(), t_one_ctc: null(), kaldi: null(),
        max_active_paths: 4, num_trailing_blanks: 1, keywords_score: 1.0, keywords_threshold: 0.25,
        keywords_file: null(), keywords_buf: PHRASES.as_ptr(), keywords_buf_size: PHRASES.count_bytes() as i32,
    };
    let (mut input, mut output) = (std::io::stdin().lock(), std::io::stdout().lock());
    // SAFETY: the layouts are those of the header, every text ends in a zero and outlives the
    // calls, and the spotter lives until the program ends. A stream or a result is not used after
    // it is given back.
    unsafe {
        let spotter = SherpaOnnxCreateKeywordSpotter(&config);
        if spotter.is_null() { return Err(std::io::Error::other("the speech model could not be loaded")); }
        let mut stream = SherpaOnnxCreateKeywordStream(spotter);
        writeln!(output, "ready")?;
        output.flush()?;
        let mut bytes = [0u8; STEP];
        while input.read_exact(&mut bytes).is_ok() {
            let sound: Vec<f32> = bytes.chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32_768.0).collect();
            SherpaOnnxOnlineStreamAcceptWaveform(stream, RATE, sound.as_ptr(), sound.len() as i32);
            while SherpaOnnxIsKeywordStreamReady(spotter, stream) != 0 {
                SherpaOnnxDecodeKeywordStream(spotter, stream);
                let result = SherpaOnnxGetKeywordResult(spotter, stream);
                let found = match result.as_ref() {
                    Some(r) if !r.keyword.is_null() => CStr::from_ptr(r.keyword).to_bytes().to_vec(),
                    _ => Vec::new(),
                };
                SherpaOnnxDestroyKeywordResult(result);
                if found.is_empty() { continue; }
                if found == b"clip" {
                    writeln!(output, "clip")?;
                    output.flush()?;
                }
                // What was heard would get in the way of hearing it again.
                SherpaOnnxDestroyOnlineStream(stream);
                stream = SherpaOnnxCreateKeywordStream(spotter);
                break;
            }
        }
    }
    Ok(())
}
