//! Transcription engine running both TinyASR (pure-Rust INT4 Zipformer/Zapformer,
//! live streaming + tinylid + tinypar + context biasing) and transcribe-cpp
//! (Whisper, Parakeet, Nemotron, Canary, Cohere, Qwen3, Moonshine, GigaAM on
//! Apple Metal / CPU) on a dedicated background engine thread.

use crate::settings::TranscribeAccelerator;
use log::{info, warn};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Instant;
use transcribe_cpp::{Backend, BackendMask, Model, ModelOptions, RunOptions, StreamOptions};

#[allow(dead_code)]
const SAMPLE_RATE: usize = 16_000;
const AUTO_LID_VOICED_SAMPLES: usize = 12_800; // ~0.8 s voiced speech
const AUTO_LID_MAX_BUFFER_SAMPLES: usize = 32_000; // ~2.0 s max buffer
const VAD_THRESHOLD: f32 = 0.5;
const VAD_CHUNK: usize = 512;

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct LoadedModelInfo {
    pub model_id: String,
    pub arch: String,
    pub backend: String,
    pub device: String,
    pub languages: Vec<String>,
    pub supports_streaming: bool,
    pub supports_translate: bool,
    pub supports_language_detect: bool,
}

#[derive(Debug, Clone, Default)]
pub struct StreamSnapshot {
    pub committed: String,
    pub tentative: String,
    pub detected_language: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TranscriptionResult {
    pub text: String,
    pub language: Option<String>,
}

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

fn canonical_lang(code: &str) -> String {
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

fn resolve_tinyasr_lang<'a>(raw_langs: &[&'a str], requested: &str) -> Option<&'a str> {
    let req = requested.trim();
    if req.is_empty() || req.eq_ignore_ascii_case("auto") {
        return None;
    }
    let norm = |s: &str| s.to_ascii_lowercase().replace('_', "-");
    let req_norm = norm(req);
    if let Some(&exact) = raw_langs.iter().find(|&&c| norm(c) == req_norm) {
        return Some(exact);
    }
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
    let req_base = req_norm.split('-').next().unwrap_or(&req_norm);
    raw_langs
        .iter()
        .copied()
        .find(|&c| norm(c).split('-').next() == Some(req_base))
}

fn format_words(words: &[tinyasr::Word]) -> String {
    let mut out = String::new();
    for w in words {
        if !out.is_empty() && !w.join && !out.ends_with([' ', '\n']) {
            out.push(' ');
        }
        out.push_str(&w.text);
    }
    out
}

fn filter_allowed_langs(raw_langs: &[&str], allowed_langs: &[String]) -> Vec<String> {
    if !allowed_langs.is_empty() {
        let mut filtered = Vec::new();
        for code in allowed_langs {
            if let Some(matched) = resolve_tinyasr_lang(raw_langs, code) {
                let s = matched.to_string();
                if !filtered.contains(&s) {
                    filtered.push(s);
                }
            }
        }
        if !filtered.is_empty() {
            return filtered;
        }
    }
    raw_langs.iter().map(|&s| s.to_string()).collect()
}

fn format_stream_snapshot(
    committed: &[tinyasr::Word],
    tentative: &[tinyasr::Word],
    detected_language: Option<String>,
) -> StreamSnapshot {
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
    StreamSnapshot {
        committed: committed_text,
        tentative: tentative_text,
        detected_language,
    }
}

struct TinyAsrRuntime {
    models: tinyasr::Models,
    vad: tinyasr::Vad,
    vad_bytes: Vec<u8>,
    lid_path: Option<PathBuf>,
    lid: Option<tinyasr::lid::Model>,
    threads: usize,
    multilingual: bool,
}

impl TinyAsrRuntime {
    fn load(model_id: &str, path: &Path) -> Result<(Self, LoadedModelInfo), String> {
        let started = Instant::now();
        let vad_path = find_companion(path, "silero_vad.onnx")
            .ok_or_else(|| "TinyASR requires silero_vad.onnx; re-download the model".to_string())?;
        let vad_bytes =
            std::fs::read(&vad_path).map_err(|e| format!("Failed to read silero_vad.onnx: {e}"))?;
        let vad = tinyasr::Vad::from_onnx(&vad_bytes)
            .map_err(|e| format!("Failed to load silero_vad.onnx: {e}"))?;
        let mut models = tinyasr::Models::load_file(path, &vad_path)
            .map_err(|e| format!("Failed to load TinyASR model: {e}"))?;
        let threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(1, 4))
            .unwrap_or(4);
        models.set_threads(threads);

        if let Some(para_path) = find_companion(path, "tinypar.tpar") {
            if let Err(e) = models.set_para_file(Some(&para_path)) {
                warn!("Optional tinypar load failed: {e}");
            }
        }

        let lid_path = find_companion(path, "tinylid.bin");
        let raw_langs = models.langs();
        let mut seen = HashSet::new();
        let mut languages = Vec::new();
        for c in &raw_langs {
            let can = canonical_lang(c);
            if seen.insert(can.clone()) {
                languages.push(can);
            }
        }
        let multilingual = languages.len() > 1;
        let supports_language_detect = multilingual && lid_path.is_some();

        info!(
            "Loaded TinyASR '{}' in {}ms ({} threads, langs={:?}, lid={})",
            model_id,
            started.elapsed().as_millis(),
            threads,
            raw_langs,
            supports_language_detect
        );

        let info = LoadedModelInfo {
            model_id: model_id.to_string(),
            arch: "tinyasr".into(),
            backend: "cpu".into(),
            device: "Apple Silicon CPU (INT4 SIMD)".into(),
            languages,
            supports_streaming: true,
            supports_translate: false,
            supports_language_detect,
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

    fn ensure_lid(&mut self) {
        if self.lid.is_some() {
            return;
        }
        let Some(path) = self.lid_path.as_ref() else {
            return;
        };
        match std::fs::read(path)
            .map_err(|e| e.to_string())
            .and_then(|bytes| {
                let mut m = tinyasr::lid::Model::from_bytes(&bytes).map_err(|e| e.to_string())?;
                m.set_vad(&self.vad_bytes).map_err(|e| e.to_string())?;
                m.set_threads(self.threads);
                Ok(m)
            }) {
            Ok(m) => self.lid = Some(m),
            Err(e) => {
                warn!("Failed to load tinylid: {e}");
                self.lid_path = None;
            }
        }
    }

    fn detect_loaded(&self, pcm: &[f32], allowed_langs: &[String]) -> (String, Option<String>) {
        let raw = self.models.langs();
        let pool = filter_allowed_langs(&raw, allowed_langs);
        let fallback = pool.first().cloned().unwrap_or_else(|| "en".to_string());
        if pool.len() <= 1 || !self.multilingual || pcm.is_empty() {
            let can = canonical_lang(&fallback);
            return (fallback, Some(can));
        }
        let candidates: Vec<&str> = pool.iter().map(String::as_str).collect();
        if let Some(lid) = self.lid.as_ref() {
            if let Some((picked, p)) = lid.detect(pcm, &candidates) {
                let canonical = canonical_lang(&picked);
                info!(
                    "tinylid picked '{picked}' ({canonical}, p={p:.2}, candidates={candidates:?})"
                );
                return (picked, Some(canonical));
            }
        }
        let can = canonical_lang(&fallback);
        (fallback, Some(can))
    }

    fn pick_fixed(&self, requested: Option<&str>, allowed_langs: &[String]) -> Option<String> {
        let raw = self.models.langs();
        if let Some(req) = requested {
            if let Some(found) = resolve_tinyasr_lang(&raw, req) {
                return Some(found.to_string());
            }
        }
        let pool = filter_allowed_langs(&raw, allowed_langs);
        if !self.multilingual || pool.len() == 1 {
            return pool.into_iter().next();
        }
        None
    }

    fn run_batch(
        &mut self,
        pcm: &[f32],
        requested_lang: Option<&str>,
        allowed_langs: &[String],
        vocabulary: &[String],
    ) -> Result<TranscriptionResult, String> {
        let (lang, detected) = match self.pick_fixed(requested_lang, allowed_langs) {
            Some(fixed) => {
                let can = canonical_lang(&fixed);
                (fixed, Some(can))
            }
            None => {
                self.ensure_lid();
                self.detect_loaded(pcm, allowed_langs)
            }
        };
        let mut tr = tinyasr::Transcription::new(&self.models, &lang, tinyasr::DEFAULT_BEAM)?;
        if !vocabulary.is_empty() {
            let phrases: Vec<&str> = vocabulary.iter().map(String::as_str).collect();
            tr.set_context_phrases(&phrases, tinyasr::DEFAULT_CONTEXT_SCORE);
        }
        tr.push(pcm);
        tr.finish();
        let mut words = Vec::new();
        for piece in tr {
            words.extend(piece);
        }
        Ok(TranscriptionResult {
            text: format_words(&words),
            language: detected,
        })
    }
}

enum LoadedBackend {
    TinyAsr(Box<TinyAsrRuntime>),
    TranscribeCpp(transcribe_cpp::Session),
}

type StreamCallback = Arc<dyn Fn(StreamSnapshot) + Send + Sync>;

enum EngineCmd {
    Load {
        model_id: String,
        path: PathBuf,
        accelerator: TranscribeAccelerator,
        reply: mpsc::Sender<Result<LoadedModelInfo, String>>,
    },
    Unload {
        reply: mpsc::Sender<()>,
    },
    Transcribe {
        pcm: Vec<f32>,
        language: Option<String>,
        allowed_langs: Vec<String>,
        translate: bool,
        vocabulary: Vec<String>,
        reply: mpsc::Sender<Result<TranscriptionResult, String>>,
    },
    StreamBegin {
        language: Option<String>,
        allowed_langs: Vec<String>,
        translate: bool,
        vocabulary: Vec<String>,
        on_update: StreamCallback,
        feed_rx: mpsc::Receiver<StreamMsg>,
        reply: mpsc::Sender<Result<TranscriptionResult, String>>,
    },
}

pub enum StreamMsg {
    Feed(Vec<f32>),
    Finalize,
    Cancel,
}

#[allow(dead_code)]
#[derive(Clone)]
pub struct EngineHandle {
    tx: mpsc::Sender<EngineCmd>,
    loaded: Arc<Mutex<Option<LoadedModelInfo>>>,
    cpp_initialized: Arc<AtomicBool>,
}

impl EngineHandle {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<EngineCmd>();
        let loaded = Arc::new(Mutex::new(None));
        let cpp_initialized = Arc::new(AtomicBool::new(false));
        let loaded_bg = Arc::clone(&loaded);
        let cpp_bg = Arc::clone(&cpp_initialized);

        thread::Builder::new()
            .name("handy-engine".into())
            .spawn(move || engine_loop(rx, loaded_bg, cpp_bg))
            .expect("spawn handy-engine thread");

        Self {
            tx,
            loaded,
            cpp_initialized,
        }
    }

    pub fn loaded_info(&self) -> Option<LoadedModelInfo> {
        self.loaded.lock().unwrap().clone()
    }

    pub fn load(
        &self,
        model_id: String,
        path: PathBuf,
        accelerator: TranscribeAccelerator,
    ) -> Result<LoadedModelInfo, String> {
        let (reply, rx) = mpsc::channel();
        self.tx
            .send(EngineCmd::Load {
                model_id,
                path,
                accelerator,
                reply,
            })
            .map_err(|_| "Engine thread stopped".to_string())?;
        rx.recv().map_err(|_| "Engine reply dropped".to_string())?
    }

    pub fn unload(&self) {
        let (reply, rx) = mpsc::channel();
        if self.tx.send(EngineCmd::Unload { reply }).is_ok() {
            let _ = rx.recv();
        }
    }

    pub fn transcribe(
        &self,
        pcm: Vec<f32>,
        language: Option<String>,
        allowed_langs: Vec<String>,
        translate: bool,
        vocabulary: Vec<String>,
    ) -> Result<TranscriptionResult, String> {
        let (reply, rx) = mpsc::channel();
        self.tx
            .send(EngineCmd::Transcribe {
                pcm,
                language,
                allowed_langs,
                translate,
                vocabulary,
                reply,
            })
            .map_err(|_| "Engine thread stopped".to_string())?;
        rx.recv().map_err(|_| "Engine reply dropped".to_string())?
    }

    pub fn start_stream(
        &self,
        language: Option<String>,
        allowed_langs: Vec<String>,
        translate: bool,
        vocabulary: Vec<String>,
        on_update: StreamCallback,
    ) -> Result<
        (
            mpsc::Sender<StreamMsg>,
            mpsc::Receiver<Result<TranscriptionResult, String>>,
        ),
        String,
    > {
        let (feed_tx, feed_rx) = mpsc::channel();
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(EngineCmd::StreamBegin {
                language,
                allowed_langs,
                translate,
                vocabulary,
                on_update,
                feed_rx,
                reply: reply_tx,
            })
            .map_err(|_| "Engine thread stopped".to_string())?;
        Ok((feed_tx, reply_rx))
    }

    #[allow(dead_code)]
    pub fn is_cpp_ready(&self) -> bool {
        self.cpp_initialized.load(Ordering::Relaxed)
    }
}

fn ensure_cpp_backends(initialized: &AtomicBool, cpu_only: bool) -> Result<(), String> {
    if initialized.load(Ordering::Acquire) {
        return Ok(());
    }
    transcribe_cpp::init_logging();
    let res = if cpu_only {
        transcribe_cpp::init_backends_with(None::<&Path>, BackendMask::CPU)
    } else {
        transcribe_cpp::init_backends_default()
    };
    res.map_err(|e| format!("Failed to init transcribe.cpp backends: {e}"))?;
    initialized.store(true, Ordering::Release);
    Ok(())
}

fn engine_loop(
    rx: mpsc::Receiver<EngineCmd>,
    loaded_shared: Arc<Mutex<Option<LoadedModelInfo>>>,
    cpp_initialized: Arc<AtomicBool>,
) {
    let mut backend: Option<(LoadedBackend, LoadedModelInfo)> = None;

    while let Ok(cmd) = rx.recv() {
        match cmd {
            EngineCmd::Load {
                model_id,
                path,
                accelerator,
                reply,
            } => {
                backend = None;
                *loaded_shared.lock().unwrap() = None;
                let res = if is_tinyasr_path(&path) {
                    TinyAsrRuntime::load(&model_id, &path)
                        .map(|(rt, info)| (LoadedBackend::TinyAsr(Box::new(rt)), info))
                } else {
                    load_transcribe_cpp(&model_id, &path, accelerator, &cpp_initialized)
                };
                match res {
                    Ok((b, info)) => {
                        *loaded_shared.lock().unwrap() = Some(info.clone());
                        backend = Some((b, info.clone()));
                        let _ = reply.send(Ok(info));
                    }
                    Err(e) => {
                        let _ = reply.send(Err(e));
                    }
                }
            }
            EngineCmd::Unload { reply } => {
                backend = None;
                *loaded_shared.lock().unwrap() = None;
                #[cfg(target_os = "macos")]
                unsafe {
                    extern "C" {
                        fn malloc_zone_pressure_relief(
                            zone: *mut std::ffi::c_void,
                            goal: usize,
                        ) -> usize;
                    }
                    malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
                }
                let _ = reply.send(());
            }
            EngineCmd::Transcribe {
                pcm,
                language,
                allowed_langs,
                translate,
                vocabulary,
                reply,
            } => {
                let res = match backend.as_mut() {
                    Some((LoadedBackend::TinyAsr(rt), _)) => {
                        rt.run_batch(&pcm, language.as_deref(), &allowed_langs, &vocabulary)
                    }
                    Some((LoadedBackend::TranscribeCpp(session), info)) => {
                        let opts = build_cpp_run_options(info, language, translate, vocabulary);
                        session
                            .run(&pcm, &opts)
                            .map(|t| TranscriptionResult {
                                text: t.text,
                                language: t.language,
                            })
                            .map_err(|e| format!("Transcription failed: {e}"))
                    }
                    None => Err("No model loaded".to_string()),
                };
                let _ = reply.send(res);
            }
            EngineCmd::StreamBegin {
                language,
                allowed_langs,
                translate,
                vocabulary,
                on_update,
                feed_rx,
                reply,
            } => {
                let res = match backend.as_mut() {
                    Some((LoadedBackend::TinyAsr(rt), _)) => run_tinyasr_stream(
                        rt,
                        language.as_deref(),
                        &allowed_langs,
                        &vocabulary,
                        on_update,
                        feed_rx,
                    ),
                    Some((LoadedBackend::TranscribeCpp(session), info)) => {
                        if info.supports_streaming {
                            let opts = build_cpp_run_options(info, language, translate, vocabulary);
                            run_cpp_stream(session, &opts, on_update, feed_rx)
                        } else {
                            // Buffer and run batch on finalize for non-streaming models.
                            let mut all = Vec::new();
                            let mut cancelled = false;
                            while let Ok(msg) = feed_rx.recv() {
                                match msg {
                                    StreamMsg::Feed(chunk) => all.extend_from_slice(&chunk),
                                    StreamMsg::Finalize => break,
                                    StreamMsg::Cancel => {
                                        cancelled = true;
                                        break;
                                    }
                                }
                            }
                            if cancelled || all.is_empty() {
                                Ok(TranscriptionResult {
                                    text: String::new(),
                                    language: None,
                                })
                            } else {
                                let opts =
                                    build_cpp_run_options(info, language, translate, vocabulary);
                                session
                                    .run(&all, &opts)
                                    .map(|t| TranscriptionResult {
                                        text: t.text,
                                        language: t.language,
                                    })
                                    .map_err(|e| format!("Transcription failed: {e}"))
                            }
                        }
                    }
                    None => Err("No model loaded".to_string()),
                };
                let _ = reply.send(res);
            }
        }
    }
}

fn load_transcribe_cpp(
    model_id: &str,
    path: &Path,
    accelerator: TranscribeAccelerator,
    cpp_initialized: &AtomicBool,
) -> Result<(LoadedBackend, LoadedModelInfo), String> {
    let cpu_only = accelerator == TranscribeAccelerator::Cpu;
    ensure_cpp_backends(cpp_initialized, cpu_only)?;
    let req_backend = match accelerator {
        TranscribeAccelerator::Auto => Backend::Auto,
        TranscribeAccelerator::Cpu => Backend::Cpu,
        TranscribeAccelerator::Gpu => Backend::Metal,
    };
    let started = Instant::now();
    let model = Model::load_with(
        path,
        &ModelOptions {
            backend: req_backend,
            ..Default::default()
        },
    )
    .map_err(|e| format!("Failed to load model: {e}"))?;
    let session = model
        .session()
        .map_err(|e| format!("Failed to create session: {e}"))?;
    let caps = model
        .capabilities()
        .map_err(|e| format!("Failed to read capabilities: {e}"))?;
    let device = model
        .device()
        .ok()
        .map(|d| {
            if d.description.is_empty() {
                d.name
            } else {
                d.description
            }
        })
        .unwrap_or_else(|| "Apple Silicon".into());
    let backend_name = model.backend();
    info!(
        "Loaded transcribe-cpp '{}' in {}ms (backend={}, device={}, streaming={})",
        model_id,
        started.elapsed().as_millis(),
        backend_name,
        device,
        caps.supports_streaming
    );
    let info = LoadedModelInfo {
        model_id: model_id.to_string(),
        arch: model.arch(),
        backend: backend_name,
        device,
        languages: caps.languages,
        supports_streaming: caps.supports_streaming,
        supports_translate: caps.supports_translate,
        supports_language_detect: caps.supports_language_detect,
    };
    Ok((LoadedBackend::TranscribeCpp(session), info))
}

fn build_cpp_run_options(
    info: &LoadedModelInfo,
    language: Option<String>,
    translate: bool,
    vocabulary: Vec<String>,
) -> RunOptions {
    let lang = language
        .filter(|l| !l.is_empty() && l != "auto")
        .filter(|l| info.languages.is_empty() || info.languages.iter().any(|m| m == l));
    let task = if translate && info.supports_translate {
        transcribe_cpp::Task::Translate
    } else {
        transcribe_cpp::Task::Transcribe
    };
    RunOptions {
        task,
        language: lang,
        target_language: if translate && info.supports_translate {
            Some("en".into())
        } else {
            None
        },
        vocabulary,
        ..Default::default()
    }
}

fn run_cpp_stream(
    session: &mut transcribe_cpp::Session,
    opts: &RunOptions,
    on_update: StreamCallback,
    feed_rx: mpsc::Receiver<StreamMsg>,
) -> Result<TranscriptionResult, String> {
    let mut stream = session
        .stream(opts, &StreamOptions::default())
        .map_err(|e| format!("Stream begin failed: {e}"))?;
    let mut all_pcm = Vec::new();
    while let Ok(msg) = feed_rx.recv() {
        match msg {
            StreamMsg::Feed(pcm) => {
                all_pcm.extend_from_slice(&pcm);
                if let Ok(upd) = stream.feed(&pcm) {
                    if upd.committed_changed || upd.tentative_changed {
                        let txt = stream.text();
                        let detected_language = stream.snapshot().language;
                        on_update(StreamSnapshot {
                            committed: txt.committed,
                            tentative: txt.tentative,
                            detected_language,
                        });
                    }
                }
            }
            StreamMsg::Finalize => {
                let _ = stream.finalize();
                let txt = stream.text();
                let lang = stream.snapshot().language;
                if txt.full.trim().is_empty() && !all_pcm.is_empty() {
                    drop(stream);
                    return session
                        .run(&all_pcm, opts)
                        .map(|t| TranscriptionResult {
                            text: t.text,
                            language: t.language,
                        })
                        .map_err(|e| format!("Batch fallback failed: {e}"));
                }
                return Ok(TranscriptionResult {
                    text: txt.full,
                    language: lang,
                });
            }
            StreamMsg::Cancel => {
                stream.reset();
                return Ok(TranscriptionResult {
                    text: String::new(),
                    language: None,
                });
            }
        }
    }
    Ok(TranscriptionResult {
        text: String::new(),
        language: None,
    })
}

fn run_tinyasr_stream(
    rt: &mut TinyAsrRuntime,
    requested_lang: Option<&str>,
    allowed_langs: &[String],
    vocabulary: &[String],
    on_update: StreamCallback,
    feed_rx: mpsc::Receiver<StreamMsg>,
) -> Result<TranscriptionResult, String> {
    let fixed_lang = rt.pick_fixed(requested_lang, allowed_langs);
    if fixed_lang.is_none() {
        rt.ensure_lid();
    }

    fn make_session<'a>(
        rt: &'a TinyAsrRuntime,
        lang: &str,
        vocabulary: &[String],
    ) -> Result<tinyasr::Session<'a>, String> {
        let t0 = Instant::now();
        let mut s = tinyasr::Session::new(
            &rt.models,
            lang,
            tinyasr::Options {
                clock: Some(Box::new(move || t0.elapsed().as_secs_f64())),
                beam: tinyasr::DEFAULT_BEAM,
                ..Default::default()
            },
        )?;
        if !vocabulary.is_empty() {
            let phrases: Vec<&str> = vocabulary.iter().map(String::as_str).collect();
            s.set_context_phrases(&phrases, tinyasr::DEFAULT_CONTEXT_SCORE);
        }
        Ok(s)
    }

    let rt_ref: &TinyAsrRuntime = rt;
    let mut active_session = match fixed_lang.as_deref() {
        Some(lang) => Some(make_session(rt_ref, lang, &vocabulary)?),
        None => None,
    };
    let mut active_lang = fixed_lang;
    let mut detected_canonical: Option<String> = active_lang.as_deref().map(canonical_lang);
    let mut pending_pcm: Vec<f32> = Vec::new();
    let mut vad_state = tinyasr::VadState::new();
    let mut vad_tail: Vec<f32> = Vec::new();
    let mut voiced_samples = 0usize;
    let mut committed: Vec<tinyasr::Word> = Vec::new();
    let mut tentative: Vec<tinyasr::Word> = Vec::new();
    let mut last_snap = StreamSnapshot::default();

    let apply = |events: Vec<tinyasr::Event>,
                 committed: &mut Vec<tinyasr::Word>,
                 tentative: &mut Vec<tinyasr::Word>,
                 detected_lang: &Option<String>,
                 last: &mut StreamSnapshot| {
        for ev in events {
            match ev {
                tinyasr::Event::Commit(ws) => {
                    committed.extend(ws);
                    tentative.clear();
                }
                tinyasr::Event::Replace(ws) => {
                    *committed = ws;
                    tentative.clear();
                }
                tinyasr::Event::Partial { open, tail } => {
                    *tentative = open;
                    tentative.extend(tail);
                }
                tinyasr::Event::Eou { .. } => {}
            }
        }
        let snap = format_stream_snapshot(committed, tentative, detected_lang.clone());
        if snap.committed != last.committed
            || snap.tentative != last.tentative
            || snap.detected_language != last.detected_language
        {
            *last = snap.clone();
            on_update(snap);
        }
    };

    while let Ok(msg) = feed_rx.recv() {
        match msg {
            StreamMsg::Feed(pcm) => {
                if let Some(session) = active_session.as_mut() {
                    let evs = session.push(&pcm);
                    apply(
                        evs,
                        &mut committed,
                        &mut tentative,
                        &detected_canonical,
                        &mut last_snap,
                    );
                } else {
                    pending_pcm.extend_from_slice(&pcm);
                    vad_tail.extend_from_slice(&pcm);
                    let mut consumed = 0;
                    while consumed + VAD_CHUNK <= vad_tail.len() {
                        if rt_ref
                            .vad
                            .chunk(&mut vad_state, &vad_tail[consumed..consumed + VAD_CHUNK])
                            >= VAD_THRESHOLD
                        {
                            voiced_samples += VAD_CHUNK;
                        }
                        consumed += VAD_CHUNK;
                    }
                    if consumed > 0 {
                        vad_tail.drain(..consumed);
                    }
                    if voiced_samples >= AUTO_LID_VOICED_SAMPLES
                        || pending_pcm.len() >= AUTO_LID_MAX_BUFFER_SAMPLES
                    {
                        let (lang, canonical) = rt_ref.detect_loaded(&pending_pcm, allowed_langs);
                        active_lang = Some(lang.clone());
                        detected_canonical = canonical;
                        let mut session = make_session(rt_ref, &lang, &vocabulary)?;
                        let buf = std::mem::take(&mut pending_pcm);
                        let evs = session.push(&buf);
                        apply(
                            evs,
                            &mut committed,
                            &mut tentative,
                            &detected_canonical,
                            &mut last_snap,
                        );
                        active_session = Some(session);
                    }
                }
            }
            StreamMsg::Finalize => {
                if let Some(mut session) = active_session.take() {
                    let evs = session.finish();
                    apply(
                        evs,
                        &mut committed,
                        &mut tentative,
                        &detected_canonical,
                        &mut last_snap,
                    );
                    return Ok(TranscriptionResult {
                        text: format_words(&committed),
                        language: detected_canonical
                            .or_else(|| active_lang.map(|l| canonical_lang(&l))),
                    });
                } else {
                    let buf = std::mem::take(&mut pending_pcm);
                    if buf.is_empty() {
                        return Ok(TranscriptionResult {
                            text: String::new(),
                            language: None,
                        });
                    }
                    let (lang, canonical) = match active_lang.take() {
                        Some(l) => (l.clone(), Some(canonical_lang(&l))),
                        None => rt_ref.detect_loaded(&buf, allowed_langs),
                    };
                    let mut tr =
                        tinyasr::Transcription::new(&rt_ref.models, &lang, tinyasr::DEFAULT_BEAM)?;
                    if !vocabulary.is_empty() {
                        let phrases: Vec<&str> = vocabulary.iter().map(String::as_str).collect();
                        tr.set_context_phrases(&phrases, tinyasr::DEFAULT_CONTEXT_SCORE);
                    }
                    tr.push(&buf);
                    tr.finish();
                    let mut words = Vec::new();
                    for piece in tr {
                        words.extend(piece);
                    }
                    return Ok(TranscriptionResult {
                        text: format_words(&words),
                        language: canonical,
                    });
                }
            }
            StreamMsg::Cancel => {
                return Ok(TranscriptionResult {
                    text: String::new(),
                    language: None,
                });
            }
        }
    }
    Ok(TranscriptionResult {
        text: String::new(),
        language: None,
    })
}

#[allow(dead_code)]
pub fn sample_rate() -> usize {
    SAMPLE_RATE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowed_languages_restricts_auto_lid_candidates() {
        let model_langs = ["en", "ru", "uk"];
        assert_eq!(
            filter_allowed_langs(&model_langs, &["en".into(), "ru".into()]),
            vec!["en", "ru"]
        );
        assert_eq!(
            filter_allowed_langs(&model_langs, &["ru".into()]),
            vec!["ru"]
        );
        assert_eq!(
            filter_allowed_langs(&model_langs, &["de".into()]),
            vec!["en", "ru", "uk"]
        );
    }
}
