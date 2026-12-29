//! TinyASR runtime integration for the transcription worker process.
//!
//! Runs quantized INT4 Zipformer/Zapformer `.tzf` models on CPU via pure-Rust
//! SIMD kernels, with live streaming + full-context second-pass refinement,
//! optional `tinypar` paragraphing, custom-word context biasing, and `tinylid`
//! spoken language identification for Auto mode on multilingual packs.

use super::protocol::LoadedInfo;
use log::{debug, info, warn};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Instant;
use transcribe_cpp::{
    Capabilities, RunOptions, Segment, StreamText, StreamUpdate, TimestampKind, Timings,
    Transcript, Word as CppWord,
};

const SAMPLE_RATE: i64 = 16_000;
/// Voiced speech needed before locking Auto language during live streaming (~0.8 s).
const AUTO_LID_VOICED_SAMPLES: usize = 12_800;
/// Upper bound on total buffered audio before forcing Auto language detection (~2.0 s).
const AUTO_LID_MAX_BUFFER_SAMPLES: usize = 32_000;
const VAD_SPEECH_THRESHOLD: f32 = 0.5;
const VAD_CHUNK: usize = 512;

pub fn is_tinyasr_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("tzf"))
}

fn find_companion(model_path: &Path, filename: &str) -> Option<PathBuf> {
    let parent = model_path.parent()?;
    let beside = parent.join(filename);
    if beside.is_file() {
        return Some(beside);
    }
    let nested = parent.join("tinyasr").join(filename);
    if nested.is_file() {
        return Some(nested);
    }
    None
}

/// Normalize a TinyASR internal language code (`no-Bokmål`, `zh-Hans`, `sr_latn`, …)
/// to Handy's canonical language picker code (`nb`, `zh`, `sr`, …).
pub(crate) fn canonical_lang(code: &str) -> String {
    let lower = code.trim().to_ascii_lowercase().replace('_', "-");
    match lower.as_str() {
        "no-bokmål" | "no-bokmal" | "no" => "nb".to_string(),
        "no-nynorsk" => "nn".to_string(),
        "iw" => "he".to_string(),
        "jw" => "jv".to_string(),
        "tl" => "fil".to_string(),
        _ => lower.split('-').next().unwrap_or(&lower).to_string(),
    }
}

fn advertised_languages(raw_langs: &[&str]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(raw_langs.len());
    for code in raw_langs {
        let canonical = canonical_lang(code);
        if seen.insert(canonical.clone()) {
            out.push(canonical);
        }
    }
    out
}

/// Map a Handy language hint (`nb`, `nn`, `zh`, `ru`, …) to one of this model's
/// exact language codes.
pub(crate) fn resolve_model_lang<'a>(raw_langs: &[&'a str], requested: &str) -> Option<&'a str> {
    let req = requested.trim();
    if req.is_empty() || req.eq_ignore_ascii_case("auto") {
        return None;
    }
    let norm = |s: &str| s.to_ascii_lowercase().replace('_', "-");
    let req_norm = norm(req);

    // Exact match first (case- and separator-insensitive).
    if let Some(&exact) = raw_langs.iter().find(|&&c| norm(c) == req_norm) {
        return Some(exact);
    }

    // Norwegian Bokmål / Nynorsk and legacy alias mappings.
    match req_norm.as_str() {
        "nb" | "no" => {
            if let Some(&c) = raw_langs
                .iter()
                .find(|&&c| norm(c).starts_with("no-bokm") || norm(c) == "no")
            {
                return Some(c);
            }
        }
        "nn" => {
            if let Some(&c) = raw_langs
                .iter()
                .find(|&&c| norm(c).starts_with("no-nynorsk"))
            {
                return Some(c);
            }
        }
        "iw" | "he" => {
            if let Some(&c) = raw_langs.iter().find(|&&c| norm(c) == "he") {
                return Some(c);
            }
        }
        _ => {}
    }

    // Base prefix match (e.g. `zh` -> `zh-Hans`, `uz` -> `uz-Latn`, `ku` -> `ku-Kurmanji`).
    let req_base = req_norm.split('-').next().unwrap_or(&req_norm);
    raw_langs
        .iter()
        .copied()
        .find(|&c| norm(c).split('-').next() == Some(req_base))
}

pub(crate) fn format_words(words: &[tinyasr::Word]) -> String {
    let mut out = String::new();
    for w in words {
        if !out.is_empty() && !w.join && !out.ends_with([' ', '\n']) {
            out.push(' ');
        }
        out.push_str(&w.text);
    }
    out
}

pub(crate) fn format_stream_text(
    committed: &[tinyasr::Word],
    tentative: &[tinyasr::Word],
) -> StreamText {
    let committed_text = format_words(committed);
    let mut tentative_text = String::new();
    for (i, w) in tentative.iter().enumerate() {
        let need_space = if i == 0 {
            !committed_text.is_empty() && !w.join && !committed_text.ends_with([' ', '\n'])
        } else {
            !tentative_text.is_empty() && !w.join && !tentative_text.ends_with([' ', '\n'])
        };
        if need_space {
            tentative_text.push(' ');
        }
        tentative_text.push_str(&w.text);
    }
    let full = format!("{committed_text}{tentative_text}");
    StreamText {
        full,
        committed: committed_text,
        tentative: tentative_text,
    }
}

fn samples_to_ms(samples: usize) -> i64 {
    (samples as i64 * 1000) / SAMPLE_RATE
}

pub struct TinyAsrSession {
    models: tinyasr::Models,
    vad: tinyasr::Vad,
    vad_bytes: Vec<u8>,
    lid_path: Option<PathBuf>,
    lid: Option<tinyasr::lid::Model>,
    threads: usize,
    multilingual: bool,
}

impl TinyAsrSession {
    pub fn load(path: &Path) -> Result<(Self, LoadedInfo), String> {
        let started = Instant::now();
        let vad_path = find_companion(path, "silero_vad.onnx")
            .ok_or_else(|| "TinyASR requires silero_vad.onnx alongside the model".to_string())?;
        let vad_bytes = std::fs::read(&vad_path)
            .map_err(|e| format!("Failed to read TinyASR VAD file: {e}"))?;
        let vad = tinyasr::Vad::from_onnx(&vad_bytes)
            .map_err(|e| format!("Failed to load TinyASR VAD: {e}"))?;

        let mut models = tinyasr::Models::load_file(path, &vad_path)
            .map_err(|e| format!("Failed to load TinyASR model: {e}"))?;

        let threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(1, 4))
            .unwrap_or(4);
        models.set_threads(threads);

        if let Some(para_path) = find_companion(path, "tinypar.tpar") {
            if let Err(e) = models.set_para_file(Some(&para_path)) {
                warn!("Failed to load optional TinyASR tinypar model: {e}");
            }
        }

        let lid_path = find_companion(path, "tinylid.bin");
        let raw_langs = models.langs();
        let languages = advertised_languages(&raw_langs);
        let multilingual = languages.len() > 1;
        let supports_language_detect = multilingual && lid_path.is_some();

        let variant = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("tinyasr")
            .to_string();

        info!(
            "Loaded TinyASR '{}' in {}ms (threads={}, langs={:?}, lid={})",
            variant,
            started.elapsed().as_millis(),
            threads,
            raw_langs,
            supports_language_detect
        );

        let info = LoadedInfo {
            arch: "tinyasr".to_string(),
            variant,
            backend: "cpu".to_string(),
            device: "CPU (tinyasr)".to_string(),
            device_uuid: None,
            on_gpu: false,
            capabilities: Capabilities {
                native_sample_rate: SAMPLE_RATE as i32,
                languages,
                translate_target_languages: Vec::new(),
                max_timestamp_kind: TimestampKind::Word,
                supports_language_detect,
                supports_translate: false,
                supports_streaming: true,
                supports_spec_decode: false,
                max_audio_ms: 0,
            },
            supports_initial_prompt: false,
            supports_long_form: true,
            supports_vocabulary: true,
        };

        Ok((
            Self {
                models,
                vad,
                vad_bytes,
                lid_path,
                lid: None,
                threads,
                multilingual,
            },
            info,
        ))
    }

    fn ensure_lid(&mut self) -> Option<&tinyasr::lid::Model> {
        if self.lid.is_none() {
            let path = self.lid_path.as_ref()?;
            let started = Instant::now();
            match std::fs::read(path)
                .map_err(|e| e.to_string())
                .and_then(|bytes| {
                    let mut m =
                        tinyasr::lid::Model::from_bytes(&bytes).map_err(|e| e.to_string())?;
                    m.set_vad(&self.vad_bytes).map_err(|e| e.to_string())?;
                    m.set_threads(self.threads);
                    Ok(m)
                }) {
                Ok(model) => {
                    debug!(
                        "Loaded tinylid in {}ms (threads={})",
                        started.elapsed().as_millis(),
                        self.threads
                    );
                    self.lid = Some(model);
                }
                Err(e) => {
                    warn!("Failed to load tinylid for TinyASR auto language detection: {e}");
                    self.lid_path = None;
                    return None;
                }
            }
        }
        self.lid.as_ref()
    }

    /// Detect the spoken language among this model's own languages using an
    /// already-loaded `tinylid` instance. Returns `(model_raw_code, canonical_code)`.
    fn detect_language_loaded(&self, pcm: &[f32]) -> (String, Option<String>) {
        let raw_langs: Vec<String> = self.models.langs().into_iter().map(String::from).collect();
        let fallback = raw_langs
            .first()
            .cloned()
            .unwrap_or_else(|| "en".to_string());
        if !self.multilingual || pcm.is_empty() {
            return (fallback, None);
        }
        let candidates: Vec<&str> = raw_langs.iter().map(String::as_str).collect();
        if let Some(lid) = self.lid.as_ref() {
            if let Some((picked, prob)) = lid.detect(pcm, &candidates) {
                let canonical = canonical_lang(&picked);
                debug!(
                    "tinylid detected '{}' (canonical '{}', p={:.2}) among {:?}",
                    picked, canonical, prob, candidates
                );
                return (picked, Some(canonical));
            }
        }
        (fallback, None)
    }

    /// Detect the spoken language, lazily loading `tinylid` if needed.
    fn detect_language(&mut self, pcm: &[f32]) -> (String, Option<String>) {
        if self.multilingual && !pcm.is_empty() {
            self.ensure_lid();
        }
        self.detect_language_loaded(pcm)
    }

    /// Pick the TinyASR model language code for an explicit request, or `None`
    /// when Auto detection is needed on a multilingual pack.
    fn pick_fixed_language(&self, requested: Option<&str>) -> Option<String> {
        let raw_langs = self.models.langs();
        if let Some(req) = requested {
            if let Some(matched) = resolve_model_lang(&raw_langs, req) {
                return Some(matched.to_string());
            }
        }
        if !self.multilingual {
            return raw_langs.first().map(|s| (*s).to_string());
        }
        None
    }

    fn run_full_context(
        &self,
        pcm: &[f32],
        lang: &str,
        vocabulary: &[String],
        detected_language: Option<String>,
    ) -> Result<Transcript, String> {
        let started = Instant::now();
        let mut tr = tinyasr::Transcription::new(&self.models, lang, tinyasr::DEFAULT_BEAM)?;
        if !vocabulary.is_empty() {
            let phrases: Vec<&str> = vocabulary.iter().map(String::as_str).collect();
            tr.set_context_phrases(&phrases, tinyasr::DEFAULT_CONTEXT_SCORE);
        }
        tr.push(pcm);
        tr.finish();

        let mut all_words = Vec::new();
        for piece in tr {
            all_words.extend(piece);
        }

        let text = format_words(&all_words);
        let words: Vec<CppWord> = all_words
            .iter()
            .map(|w| CppWord {
                t0_ms: (w.start * 1000.0).round() as i64,
                t1_ms: (w.end * 1000.0).round() as i64,
                seg_index: 0,
                first_token: 0,
                n_tokens: 0,
                text: w.text.clone(),
            })
            .collect();
        let segments = if text.is_empty() {
            Vec::new()
        } else {
            let t0_ms = words.first().map_or(0, |w| w.t0_ms);
            let t1_ms = words.last().map_or(0, |w| w.t1_ms);
            vec![Segment {
                t0_ms,
                t1_ms,
                first_word: 0,
                n_words: words.len() as i32,
                first_token: 0,
                n_tokens: 0,
                text: text.clone(),
                speaker_id: 0,
            }]
        };
        let elapsed_ms = started.elapsed().as_secs_f32() * 1000.0;

        Ok(Transcript {
            raw_text: text.clone(),
            text,
            language: detected_language,
            timestamp_kind: TimestampKind::Word,
            segments,
            speaker_segments: Vec::new(),
            words,
            tokens: Vec::new(),
            timings: Timings {
                load_ms: 0.0,
                mel_ms: 0.0,
                encode_ms: 0.0,
                decode_ms: elapsed_ms,
            },
        })
    }

    pub fn run(&mut self, pcm: &[f32], options: &RunOptions) -> Result<Transcript, String> {
        let (lang, detected) = match self.pick_fixed_language(options.language.as_deref()) {
            Some(fixed) => (fixed, None),
            None => self.detect_language(pcm),
        };
        self.run_full_context(pcm, &lang, &options.vocabulary, detected)
    }

    pub fn begin_stream(&mut self, run: &RunOptions) -> Result<TinyAsrStream, String> {
        let fixed_lang = self.pick_fixed_language(run.language.as_deref());
        // Pre-warm tinylid only if this stream needs Auto detection.
        if fixed_lang.is_none() {
            self.ensure_lid();
        }
        Ok(TinyAsrStream::new(fixed_lang, run.vocabulary.clone()))
    }
}

/// Active streaming state. Uses two phases so Auto mode on multilingual packs
/// buffers ~0.8 s of voiced speech, locks language with `tinylid`, replays
/// that buffer into a live `tinyasr::Session`, and streams seamlessly from then on.
pub struct TinyAsrStream {
    vocabulary: Vec<String>,
    /// Fixed or detected model language code; `None` while buffering for Auto LID.
    active_lang: Option<String>,
    /// Canonical language code when detected by `tinylid` (returned on Finalize).
    detected_language: Option<String>,
    /// Buffered PCM before language is locked.
    pending_pcm: Vec<f32>,
    vad_state: tinyasr::VadState,
    vad_tail: Vec<f32>,
    voiced_samples: usize,
    total_samples: usize,
    revision: i32,
    committed: Vec<tinyasr::Word>,
    tentative: Vec<tinyasr::Word>,
    last_committed_text: String,
    last_tentative_text: String,
}

impl TinyAsrStream {
    fn new(fixed_lang: Option<String>, vocabulary: Vec<String>) -> Self {
        Self {
            vocabulary,
            active_lang: fixed_lang,
            detected_language: None,
            pending_pcm: Vec::new(),
            vad_state: tinyasr::VadState::new(),
            vad_tail: Vec::new(),
            voiced_samples: 0,
            total_samples: 0,
            revision: 0,
            committed: Vec::new(),
            tentative: Vec::new(),
            last_committed_text: String::new(),
            last_tentative_text: String::new(),
        }
    }

    fn count_voiced(&mut self, vad: &tinyasr::Vad, pcm: &[f32]) {
        self.vad_tail.extend_from_slice(pcm);
        let chunk = VAD_CHUNK;
        let mut consumed = 0;
        while consumed + chunk <= self.vad_tail.len() {
            let p = vad.chunk(
                &mut self.vad_state,
                &self.vad_tail[consumed..consumed + chunk],
            );
            if p >= VAD_SPEECH_THRESHOLD {
                self.voiced_samples += chunk;
            }
            consumed += chunk;
        }
        if consumed > 0 {
            self.vad_tail.drain(..consumed);
        }
    }

    fn apply_events(&mut self, events: Vec<tinyasr::Event>) {
        for event in events {
            match event {
                tinyasr::Event::Commit(words) => {
                    self.committed.extend(words);
                    self.tentative.clear();
                }
                tinyasr::Event::Replace(words) => {
                    self.committed = words;
                    self.tentative.clear();
                }
                tinyasr::Event::Partial { open, tail } => {
                    self.tentative = open;
                    self.tentative.extend(tail);
                }
                tinyasr::Event::Eou { .. } => {}
            }
        }
    }

    fn build_update(&mut self, is_final: bool) -> (StreamUpdate, Option<StreamText>) {
        let text = format_stream_text(&self.committed, &self.tentative);
        let committed_changed = text.committed != self.last_committed_text;
        let tentative_changed = text.tentative != self.last_tentative_text;
        let result_changed = committed_changed || tentative_changed || is_final;
        if result_changed {
            self.revision += 1;
            self.last_committed_text = text.committed.clone();
            self.last_tentative_text = text.tentative.clone();
        }
        let received_ms = samples_to_ms(self.total_samples);
        let committed_ms = self
            .committed
            .last()
            .map_or(0, |w| (w.end * 1000.0).round() as i64)
            .min(received_ms);
        let update = StreamUpdate {
            result_changed,
            is_final,
            revision: self.revision,
            input_received_ms: received_ms,
            audio_committed_ms: if is_final { received_ms } else { committed_ms },
            buffered_ms: if is_final {
                0
            } else {
                (received_ms - committed_ms).max(0)
            },
            committed_changed,
            tentative_changed,
        };
        let emitted = (committed_changed || tentative_changed || is_final).then_some(text);
        (update, emitted)
    }

    fn start_live_session<'m>(
        &self,
        models: &'m tinyasr::Models,
        lang: &str,
    ) -> Result<tinyasr::Session<'m>, String> {
        let t0 = Instant::now();
        let options = tinyasr::Options {
            clock: Some(Box::new(move || t0.elapsed().as_secs_f64())),
            beam: tinyasr::DEFAULT_BEAM,
            ..Default::default()
        };
        let mut session = tinyasr::Session::new(models, lang, options)?;
        if !self.vocabulary.is_empty() {
            let phrases: Vec<&str> = self.vocabulary.iter().map(String::as_str).collect();
            session.set_context_phrases(&phrases, tinyasr::DEFAULT_CONTEXT_SCORE);
        }
        Ok(session)
    }
}

/// Serve `Feed` / `Finalize` / `StreamReset` for a TinyASR stream until finished.
pub fn serve_stream(
    owner: &TinyAsrSession,
    mut state: TinyAsrStream,
    requests: &std::sync::mpsc::Receiver<super::worker::Incoming>,
    output: &mut impl std::io::Write,
) -> std::io::Result<()> {
    use super::protocol::{write_message, Request, Response};

    // If language is already known (explicit or single-language pack), start
    // the live Session immediately so words appear with zero detection delay.
    let mut active_session = if let Some(lang) = state.active_lang.clone() {
        match state.start_live_session(&owner.models, &lang) {
            Ok(session) => Some(session),
            Err(e) => {
                // Should not happen for a validated language, fall back cleanly.
                warn!("TinyASR failed to start immediate stream for '{lang}': {e}");
                None
            }
        }
    } else {
        None
    };

    // Note: `active_session` borrows `&owner.models`, so when we need `&mut owner`
    // for `detect_language`, `active_session` is guaranteed to be `None`.
    while let Ok(super::worker::Incoming { request, pcm }) = requests.recv() {
        let (response, done) = match request {
            Request::Feed => {
                state.total_samples += pcm.len();
                if let Some(session) = active_session.as_mut() {
                    let events = session.push(&pcm);
                    state.apply_events(events);
                    let (update, text) = state.build_update(false);
                    (Response::Fed { update, text }, false)
                } else {
                    state.pending_pcm.extend_from_slice(&pcm);
                    state.count_voiced(&owner.vad, &pcm);
                    if state.voiced_samples >= AUTO_LID_VOICED_SAMPLES
                        || state.pending_pcm.len() >= AUTO_LID_MAX_BUFFER_SAMPLES
                    {
                        let (lang, detected) = owner.detect_language_loaded(&state.pending_pcm);
                        state.active_lang = Some(lang.clone());
                        state.detected_language = detected;
                        match state.start_live_session(&owner.models, &lang) {
                            Ok(mut session) => {
                                let buffered = std::mem::take(&mut state.pending_pcm);
                                let events = session.push(&buffered);
                                state.apply_events(events);
                                active_session = Some(session);
                                let (update, text) = state.build_update(false);
                                (Response::Fed { update, text }, false)
                            }
                            Err(e) => (Response::Error(e), false),
                        }
                    } else {
                        let (update, text) = state.build_update(false);
                        (Response::Fed { update, text }, false)
                    }
                }
            }
            Request::Finalize { want_language } => {
                if let Some(mut session) = active_session.take() {
                    let events = session.finish();
                    state.apply_events(events);
                    state.tentative.clear();
                    let (update, maybe_text) = state.build_update(true);
                    let text =
                        maybe_text.unwrap_or_else(|| format_stream_text(&state.committed, &[]));
                    let language = want_language
                        .then(|| state.detected_language.clone())
                        .flatten();
                    (
                        Response::Finalized {
                            update,
                            text,
                            language,
                        },
                        true,
                    )
                } else {
                    // Utterance ended before the Auto LID buffer filled: detect
                    // language on all buffered audio and run full-context pass.
                    let buffered = std::mem::take(&mut state.pending_pcm);
                    let (lang, detected) = match state.active_lang.clone() {
                        Some(fixed) => (fixed, None),
                        None => owner.detect_language_loaded(&buffered),
                    };
                    match owner.run_full_context(
                        &buffered,
                        &lang,
                        &state.vocabulary,
                        detected.clone(),
                    ) {
                        Ok(transcript) => {
                            let received_ms = samples_to_ms(state.total_samples);
                            let update = StreamUpdate {
                                result_changed: !transcript.text.is_empty(),
                                is_final: true,
                                revision: state.revision + 1,
                                input_received_ms: received_ms,
                                audio_committed_ms: received_ms,
                                buffered_ms: 0,
                                committed_changed: !transcript.text.is_empty(),
                                tentative_changed: false,
                            };
                            let text = StreamText {
                                full: transcript.text.clone(),
                                committed: transcript.text,
                                tentative: String::new(),
                            };
                            let language = want_language.then_some(detected).flatten();
                            (
                                Response::Finalized {
                                    update,
                                    text,
                                    language,
                                },
                                true,
                            )
                        }
                        Err(e) => (Response::Error(e), true),
                    }
                }
            }
            Request::StreamReset => {
                drop(active_session.take());
                (Response::Ok, true)
            }
            _ => (
                Response::Error("a stream is active; finalize or reset it first".to_string()),
                false,
            ),
        };
        write_message(output, &response, None)?;
        if done {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_norwegian_and_variant_language_codes() {
        let nordic = ["nl", "sv", "no-Bokmål", "no-Nynorsk", "da", "is", "af"];
        assert_eq!(resolve_model_lang(&nordic, "nb"), Some("no-Bokmål"));
        assert_eq!(resolve_model_lang(&nordic, "no"), Some("no-Bokmål"));
        assert_eq!(resolve_model_lang(&nordic, "nn"), Some("no-Nynorsk"));

        let zh = ["zh-Hans", "zh-Hant"];
        assert_eq!(resolve_model_lang(&zh, "zh"), Some("zh-Hans"));
        assert_eq!(resolve_model_lang(&zh, "zh-Hant"), Some("zh-Hant"));

        let uz = ["en", "uz-Latn", "uz-Latin-Russian", "uz-Cyrl"];
        assert_eq!(resolve_model_lang(&uz, "uz"), Some("uz-Latn"));
        assert_eq!(resolve_model_lang(&uz, "en"), Some("en"));
        assert_eq!(resolve_model_lang(&uz, "auto"), None);
    }

    #[test]
    fn formats_words_respecting_join_and_paragraphs() {
        let w = |text: &str, join: bool| tinyasr::Word {
            text: text.to_string(),
            start: 0.0,
            end: 0.5,
            join,
        };
        let words = vec![
            w("Hello", false),
            w("world.", false),
            w("\n\n", true),
            w("Next", true),
            w("line.", false),
        ];
        assert_eq!(format_words(&words), "Hello world.\n\nNext line.");

        let st = format_stream_text(&[w("Hello", false)], &[w("world", false)]);
        assert_eq!(st.committed, "Hello");
        assert_eq!(st.tentative, " world");
        assert_eq!(st.full, "Hello world");

        let cjk = format_stream_text(&[w("你", false)], &[w("好", true)]);
        assert_eq!(cjk.committed, "你");
        assert_eq!(cjk.tentative, "好");
        assert_eq!(cjk.full, "你好");
    }

    /// Real end-to-end check against downloaded `.tzf` + `silero_vad.onnx` + `tinylid.bin`
    /// and 16 kHz mono WAVs (`en.wav`, `ru.wav`) pointed to by `HANDY_TINYASR_TEST_DIR`.
    #[test]
    #[ignore]
    fn tinyasr_e2e_real_model_and_streaming() {
        use super::super::protocol::{read_message, Request, Response};
        use super::super::worker::Incoming;
        use std::sync::mpsc;

        let dir = PathBuf::from(
            std::env::var("HANDY_TINYASR_TEST_DIR").expect("set HANDY_TINYASR_TEST_DIR"),
        );
        let load_wav = |name: &str| -> Vec<f32> {
            let mut reader = hound::WavReader::open(dir.join(name)).unwrap();
            reader
                .samples::<i16>()
                .map(|s| s.unwrap() as f32 / i16::MAX as f32)
                .collect()
        };

        let en_pcm = load_wav("en.wav");
        let ru_pcm = load_wav("ru.wav");

        let (mut session, info) = TinyAsrSession::load(&dir.join("en-ru-uk.tzf")).unwrap();
        assert_eq!(info.arch, "tinyasr");
        assert!(info.capabilities.supports_streaming);
        assert!(info.capabilities.supports_language_detect);
        assert_eq!(info.capabilities.languages, vec!["en", "ru", "uk"]);

        // 1. Batch explicit EN
        let en_tr = session
            .run(
                &en_pcm,
                &RunOptions {
                    language: Some("en".into()),
                    vocabulary: vec!["TinyASR".into(), "Handy".into()],
                    ..Default::default()
                },
            )
            .unwrap();
        println!("BATCH EN: {:?}", en_tr.text);
        assert!(en_tr.text.to_lowercase().contains("hello"));

        // 2. Batch Auto LID on RU
        let ru_auto = session.run(&ru_pcm, &RunOptions::default()).unwrap();
        println!("BATCH RU AUTO ({:?}): {:?}", ru_auto.language, ru_auto.text);
        assert_eq!(ru_auto.language.as_deref(), Some("ru"));
        assert!(ru_auto.text.to_lowercase().contains("привет"));

        // 3. Live streaming Auto LID on EN (100 ms chunks)
        let stream_state = session.begin_stream(&RunOptions::default()).unwrap();
        let (tx, rx) = mpsc::channel();
        for chunk in en_pcm.chunks(1600) {
            tx.send(Incoming {
                request: Request::Feed,
                pcm: chunk.to_vec(),
            })
            .unwrap();
        }
        tx.send(Incoming {
            request: Request::Finalize {
                want_language: true,
            },
            pcm: Vec::new(),
        })
        .unwrap();
        drop(tx);

        let mut wire = Vec::new();
        serve_stream(&session, stream_state, &rx, &mut wire).unwrap();

        let mut cursor = wire.as_slice();
        let mut partial_emits = 0usize;
        let mut final_text = String::new();
        let mut final_lang = None;
        while let Some((resp, _)) = read_message::<Response>(&mut cursor).unwrap() {
            match resp {
                Response::Fed { text: Some(t), .. } => {
                    partial_emits += 1;
                    println!(
                        "STREAM EN PARTIAL #{partial_emits}: committed={:?} tentative={:?}",
                        t.committed, t.tentative
                    );
                }
                Response::Finalized { text, language, .. } => {
                    final_text = text.full;
                    final_lang = language;
                }
                Response::Error(e) => panic!("stream error: {e}"),
                _ => {}
            }
        }
        println!("STREAM EN FINAL ({:?}): {:?}", final_lang, final_text);
        assert!(partial_emits > 0, "expected live partial updates");
        assert_eq!(final_lang.as_deref(), Some("en"));
        assert!(final_text.to_lowercase().contains("hello"));

        // 4. Live streaming explicit RU (100 ms chunks)
        let stream_state = session
            .begin_stream(&RunOptions {
                language: Some("ru".into()),
                ..Default::default()
            })
            .unwrap();
        let (tx, rx) = mpsc::channel();
        for chunk in ru_pcm.chunks(1600) {
            tx.send(Incoming {
                request: Request::Feed,
                pcm: chunk.to_vec(),
            })
            .unwrap();
        }
        tx.send(Incoming {
            request: Request::Finalize {
                want_language: false,
            },
            pcm: Vec::new(),
        })
        .unwrap();
        drop(tx);

        let mut wire = Vec::new();
        serve_stream(&session, stream_state, &rx, &mut wire).unwrap();
        let mut cursor = wire.as_slice();
        let mut ru_final = String::new();
        let mut ru_partials = 0usize;
        while let Some((resp, _)) = read_message::<Response>(&mut cursor).unwrap() {
            match resp {
                Response::Fed { text: Some(_), .. } => ru_partials += 1,
                Response::Finalized { text, .. } => ru_final = text.full,
                Response::Error(e) => panic!("stream error: {e}"),
                _ => {}
            }
        }
        println!("STREAM RU FINAL (partials={ru_partials}): {:?}", ru_final);
        assert!(ru_partials > 0);
        assert!(ru_final.to_lowercase().contains("привет"));
    }
}
