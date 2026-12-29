//! Central reactive application state & orchestration controller.
//! Connects global shortcuts, audio capture, streaming transcription, TinyASR &
//! transcribe-cpp model loading/downloading, history, post-processing, and paste.

use crate::audio::{
    decode_audio_file_16k, list_input_devices, play_feedback_sound, AudioCapture, AudioDeviceInfo,
    AudioPlayer,
};
use crate::catalog::{self, CatalogEntry};
use crate::engine::{EngineHandle, LoadedModelInfo, StreamMsg, StreamSnapshot};
use crate::history::{HistoryEntry, HistoryManager};
use crate::macos_glass;
use crate::models::{DownloadState, ModelManager};
use crate::paste::paste_transcript;
use crate::post_process::{clean_transcript, run_llm_post_process};
use crate::settings::{AppSettings, ShortcutActivation};
use crate::shortcuts::{ShortcutEvent, ShortcutService};
use log::{error, info, warn};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OverlayPhase {
    Hidden,
    Recording { streaming: bool },
    Transcribing,
    Polishing,
    Error(String),
}

#[derive(Debug, Clone)]
pub struct OverlayState {
    pub phase: OverlayPhase,
    pub levels: [f32; 16],
    pub committed: String,
    pub tentative: String,
    pub model_name: String,
    pub detected_language: Option<String>,
}

impl Default for OverlayState {
    fn default() -> Self {
        Self {
            phase: OverlayPhase::Hidden,
            levels: [0.08; 16],
            committed: String::new(),
            tentative: String::new(),
            model_name: String::new(),
            detected_language: None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum ModelLoadStatus {
    Unloaded,
    Loading(String),
    Loaded(LoadedModelInfo),
    Error(String),
}

struct ActiveDictation {
    post_process: bool,
    stream_tx: Option<mpsc::Sender<StreamMsg>>,
    stream_reply: Option<mpsc::Receiver<Result<crate::engine::TranscriptionResult, String>>>,
    muted_system: bool,
}

pub struct AppController {
    pub settings: Mutex<AppSettings>,
    pub engine: EngineHandle,
    pub models: Arc<ModelManager>,
    pub history: Arc<HistoryManager>,
    pub player: Arc<AudioPlayer>,
    pub runtime: tokio::runtime::Runtime,
    capture: Mutex<AudioCapture>,
    active_dictation: Mutex<Option<ActiveDictation>>,
    pub overlay: Mutex<OverlayState>,
    pub model_status: Mutex<ModelLoadStatus>,
    pub downloads: Mutex<HashMap<String, DownloadState>>,
    pub downloaded_ids: Mutex<HashSet<String>>,
    pub history_entries: Mutex<Vec<HistoryEntry>>,
    pub input_devices: Mutex<Vec<AudioDeviceInfo>>,
    pub toast: Mutex<Option<(String, bool, Instant)>>,
    pub shortcut_service: Mutex<Option<ShortcutService>>,
    pub recording_shortcut_id: Mutex<Option<String>>,
    pub open_main_requested: AtomicBool,
    pub quit_requested: AtomicBool,
    /// Monotonic revision bumped on every state change so GPUI repaints immediately.
    pub revision: AtomicU64,
    /// Hold-or-toggle press timestamp for the active hotkey.
    press_started: Mutex<Option<(String, Instant, bool)>>,
    last_activity: AtomicU64,
    /// Optional local-only test dictation result for General screen "Try it" card.
    pub last_transcript: Mutex<Option<String>>,
}

impl AppController {
    pub fn new() -> Arc<Self> {
        let settings = AppSettings::load();
        let models = Arc::new(ModelManager::new());
        let history = Arc::new(HistoryManager::new().expect("init history.db"));
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(2)
            .build()
            .expect("tokio runtime");

        let mut downloaded = HashSet::new();
        for entry in catalog::ALL_MODELS.iter() {
            if models.is_downloaded(entry) {
                downloaded.insert(entry.id.clone());
            }
        }

        let mut settings = settings;
        // Auto-select a downloaded model if current selection isn't downloaded.
        if settings.selected_model.is_empty() || !downloaded.contains(&settings.selected_model) {
            if let Some(first) = catalog::ALL_MODELS
                .iter()
                .find(|m| downloaded.contains(&m.id))
            {
                settings.selected_model = first.id.clone();
                settings.save();
            }
        }

        let entries = history.list(settings.history_limit.max(50));
        let devices = list_input_devices();

        let ctrl = Arc::new(Self {
            settings: Mutex::new(settings),
            engine: EngineHandle::new(),
            models,
            history,
            player: Arc::new(AudioPlayer::new()),
            runtime,
            capture: Mutex::new(AudioCapture::new()),
            active_dictation: Mutex::new(None),
            overlay: Mutex::new(OverlayState::default()),
            model_status: Mutex::new(ModelLoadStatus::Unloaded),
            downloads: Mutex::new(HashMap::new()),
            downloaded_ids: Mutex::new(downloaded),
            history_entries: Mutex::new(entries),
            input_devices: Mutex::new(devices),
            toast: Mutex::new(None),
            shortcut_service: Mutex::new(None),
            recording_shortcut_id: Mutex::new(None),
            open_main_requested: AtomicBool::new(false),
            quit_requested: AtomicBool::new(false),
            revision: AtomicU64::new(1),
            press_started: Mutex::new(None),
            last_activity: AtomicU64::new(now_ms()),
            last_transcript: Mutex::new(None),
        });

        // Start global shortcut listener.
        {
            let weak = Arc::downgrade(&ctrl);
            let svc = ShortcutService::start(Arc::new(move |ev| {
                if let Some(c) = weak.upgrade() {
                    c.handle_shortcut(ev);
                }
            }));
            let bindings = ctrl.settings.lock().unwrap().bindings.clone();
            svc.sync_bindings(&bindings);
            *ctrl.shortcut_service.lock().unwrap() = Some(svc);
        }

        // Pre-load selected model in background if already downloaded.
        {
            let selected = ctrl.settings.lock().unwrap().selected_model.clone();
            if !selected.is_empty() && ctrl.downloaded_ids.lock().unwrap().contains(&selected) {
                ctrl.load_model_async(selected);
            }
        }

        // Idle model unload watcher.
        {
            let weak = Arc::downgrade(&ctrl);
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(10));
                let Some(c) = weak.upgrade() else { break };
                let timeout = c.settings.lock().unwrap().model_unload_timeout;
                let Some(secs) = timeout.to_seconds() else {
                    continue;
                };
                if secs == 0 || c.is_busy() {
                    continue;
                }
                let idle_ms = now_ms().saturating_sub(c.last_activity.load(Ordering::Relaxed));
                if idle_ms > secs * 1000 && c.engine.loaded_info().is_some() {
                    info!("Unloading idle model after {}s", idle_ms / 1000);
                    c.engine.unload();
                    *c.model_status.lock().unwrap() = ModelLoadStatus::Unloaded;
                    c.bump();
                }
            });
        }

        ctrl
    }

    pub fn bump(&self) {
        self.revision.fetch_add(1, Ordering::Release);
    }

    pub fn notify(&self, message: impl Into<String>, is_error: bool) {
        *self.toast.lock().unwrap() = Some((message.into(), is_error, Instant::now()));
        self.bump();
    }

    pub fn active_toast(&self) -> Option<(String, bool)> {
        let mut guard = self.toast.lock().unwrap();
        if let Some((msg, err, at)) = guard.as_ref() {
            if at.elapsed() > Duration::from_secs(4) {
                *guard = None;
                return None;
            }
            return Some((msg.clone(), *err));
        }
        None
    }

    pub fn update_settings(&self, f: impl FnOnce(&mut AppSettings)) {
        let mut s = self.settings.lock().unwrap();
        f(&mut s);
        s.save();
        let bindings = s.bindings.clone();
        drop(s);
        if let Some(svc) = self.shortcut_service.lock().unwrap().as_ref() {
            svc.sync_bindings(&bindings);
        }
        self.bump();
    }

    pub fn rescan_models(&self) {
        let mut set = HashSet::new();
        for entry in catalog::ALL_MODELS.iter() {
            if self.models.is_downloaded(entry) {
                set.insert(entry.id.clone());
            }
        }
        *self.downloaded_ids.lock().unwrap() = set;
        *self.input_devices.lock().unwrap() = list_input_devices();
        self.bump();
    }

    pub fn refresh_history(&self) {
        let limit = self.settings.lock().unwrap().history_limit.max(50);
        *self.history_entries.lock().unwrap() = self.history.list(limit);
        self.bump();
    }

    pub fn is_recording(&self) -> bool {
        self.capture.lock().unwrap().is_recording()
    }

    pub fn is_busy(&self) -> bool {
        !matches!(
            self.overlay.lock().unwrap().phase,
            OverlayPhase::Hidden | OverlayPhase::Error(_)
        )
    }

    pub fn active_model_display_name(&self) -> String {
        let selected = self.settings.lock().unwrap().selected_model.clone();
        if selected.is_empty() {
            return "None selected".into();
        }
        catalog::find_by_id(&selected)
            .map(|m| m.name.clone())
            .unwrap_or(selected)
    }

    pub fn select_and_load_model(self: &Arc<Self>, model_id: String) {
        self.update_settings(|s| s.selected_model = model_id.clone());
        self.load_model_async(model_id);
    }

    pub fn load_model_async(self: &Arc<Self>, model_id: String) {
        let ctrl = Arc::clone(self);
        let accel = self.settings.lock().unwrap().transcribe_accelerator;
        *self.model_status.lock().unwrap() = ModelLoadStatus::Loading(model_id.clone());
        self.bump();

        std::thread::spawn(move || {
            let path = match ctrl.models.resolve_model_path(&model_id) {
                Ok(p) => p,
                Err(e) => {
                    *ctrl.model_status.lock().unwrap() = ModelLoadStatus::Error(e.to_string());
                    ctrl.notify(format!("Model load failed: {e}"), true);
                    ctrl.bump();
                    return;
                }
            };
            match ctrl.engine.load(model_id.clone(), path, accel) {
                Ok(info) => {
                    ctrl.last_activity.store(now_ms(), Ordering::Relaxed);
                    *ctrl.model_status.lock().unwrap() = ModelLoadStatus::Loaded(info);
                    ctrl.bump();
                }
                Err(e) => {
                    error!("Model load failed: {e}");
                    *ctrl.model_status.lock().unwrap() = ModelLoadStatus::Error(e.clone());
                    ctrl.notify(format!("Model load failed: {e}"), true);
                    ctrl.bump();
                }
            }
        });
    }

    pub fn download_model(self: &Arc<Self>, entry: &'static CatalogEntry) {
        if self.downloads.lock().unwrap().contains_key(&entry.id) {
            return;
        }
        self.downloads.lock().unwrap().insert(
            entry.id.clone(),
            DownloadState {
                model_id: entry.id.clone(),
                downloaded: 0,
                total: entry.size_bytes,
                speed_bps: 0.0,
                stage: "Connecting…".into(),
            },
        );
        self.bump();

        let ctrl = Arc::clone(self);
        self.runtime.spawn(async move {
            let progress_ctrl = Arc::clone(&ctrl);
            let on_progress = Arc::new(move |st: DownloadState| {
                progress_ctrl
                    .downloads
                    .lock()
                    .unwrap()
                    .insert(st.model_id.clone(), st);
                progress_ctrl.bump();
            });

            match ctrl.models.download_model(entry, on_progress).await {
                Ok(true) => {
                    ctrl.downloads.lock().unwrap().remove(&entry.id);
                    ctrl.downloaded_ids.lock().unwrap().insert(entry.id.clone());
                    ctrl.notify(format!("Downloaded {}", entry.name), false);
                    ctrl.select_and_load_model(entry.id.clone());
                }
                Ok(false) => {
                    ctrl.downloads.lock().unwrap().remove(&entry.id);
                    ctrl.notify(format!("Cancelled {}", entry.name), false);
                    ctrl.bump();
                }
                Err(e) => {
                    error!("Download failed for {}: {e:#}", entry.name);
                    ctrl.downloads.lock().unwrap().remove(&entry.id);
                    ctrl.notify(format!("Download failed: {e}"), true);
                    ctrl.bump();
                }
            }
        });
    }

    pub fn cancel_download(&self, model_id: &str) {
        self.models.cancel_download(model_id);
        self.downloads.lock().unwrap().remove(model_id);
        self.bump();
    }

    pub fn delete_model(&self, entry: &'static CatalogEntry) {
        let was_selected = self.settings.lock().unwrap().selected_model == entry.id;
        if was_selected {
            self.engine.unload();
            *self.model_status.lock().unwrap() = ModelLoadStatus::Unloaded;
        }
        match self.models.delete_model(entry) {
            Ok(()) => {
                self.downloaded_ids.lock().unwrap().remove(&entry.id);
                if was_selected {
                    let next = catalog::ALL_MODELS
                        .iter()
                        .find(|m| self.downloaded_ids.lock().unwrap().contains(&m.id))
                        .map(|m| m.id.clone())
                        .unwrap_or_default();
                    self.update_settings(|s| s.selected_model = next);
                }
                self.notify(format!("Deleted {}", entry.name), false);
                self.bump();
            }
            Err(e) => {
                self.notify(format!("Delete failed: {e}"), true);
            }
        }
    }

    pub fn handle_shortcut(self: &Arc<Self>, ev: ShortcutEvent) {
        if self.recording_shortcut_id.lock().unwrap().is_some() {
            return;
        }
        if ev.binding_id == "cancel" {
            if ev.is_pressed {
                self.cancel_dictation();
            }
            return;
        }
        let post_process = ev.binding_id == "transcribe_with_post_process";
        let (activation, hold_ms) = {
            let s = self.settings.lock().unwrap();
            (s.shortcut_activation, s.hold_threshold_ms)
        };

        match activation {
            ShortcutActivation::Toggle => {
                if ev.is_pressed {
                    if self.is_recording() {
                        self.stop_dictation();
                    } else {
                        self.start_dictation(post_process);
                    }
                }
            }
            ShortcutActivation::PushToTalk => {
                if ev.is_pressed {
                    if !self.is_recording() {
                        self.start_dictation(post_process);
                    }
                } else if self.is_recording() {
                    self.stop_dictation();
                }
            }
            ShortcutActivation::HoldOrToggle => {
                let mut guard = self.press_started.lock().unwrap();
                if ev.is_pressed {
                    if self.is_recording() {
                        *guard = None;
                        drop(guard);
                        self.stop_dictation();
                    } else {
                        *guard = Some((ev.binding_id.clone(), Instant::now(), post_process));
                        drop(guard);
                        self.start_dictation(post_process);
                    }
                } else if let Some((id, started, _)) = guard.take() {
                    drop(guard);
                    if id == ev.binding_id
                        && started.elapsed() >= Duration::from_millis(hold_ms)
                        && self.is_recording()
                    {
                        self.stop_dictation();
                    }
                }
            }
        }
    }

    pub fn toggle_dictation(self: &Arc<Self>, post_process: bool) {
        if self.is_recording() {
            self.stop_dictation();
        } else {
            self.start_dictation(post_process);
        }
    }

    pub fn start_dictation(self: &Arc<Self>, force_post_process: bool) {
        if self.is_recording() {
            return;
        }
        let settings = self.settings.lock().unwrap().clone();
        if settings.selected_model.is_empty() {
            self.show_overlay_error("Select or download a model first");
            return;
        }

        // Ensure model is loaded (if not yet, load synchronously in background first).
        let loaded = self.engine.loaded_info();
        if loaded
            .as_ref()
            .is_none_or(|i| i.model_id != settings.selected_model)
        {
            if let Ok(path) = self.models.resolve_model_path(&settings.selected_model) {
                *self.model_status.lock().unwrap() =
                    ModelLoadStatus::Loading(settings.selected_model.clone());
                self.bump();
                match self.engine.load(
                    settings.selected_model.clone(),
                    path,
                    settings.transcribe_accelerator,
                ) {
                    Ok(info) => {
                        *self.model_status.lock().unwrap() = ModelLoadStatus::Loaded(info);
                    }
                    Err(e) => {
                        *self.model_status.lock().unwrap() = ModelLoadStatus::Error(e.clone());
                        self.show_overlay_error(&e);
                        return;
                    }
                }
            } else {
                self.show_overlay_error("Selected model is not downloaded");
                return;
            }
        }

        let info = self.engine.loaded_info();
        let streaming = info.as_ref().is_some_and(|i| i.supports_streaming);
        let model_name = self.active_model_display_name();

        if settings.audio_feedback {
            play_feedback_sound(settings.sound_theme, true, settings.audio_feedback_volume);
        }
        let muted_system = if settings.mute_while_recording {
            macos_glass::set_system_output_mute(true);
            true
        } else {
            false
        };

        // Start live stream on the engine thread if model supports it.
        let lang_opt =
            (settings.selected_language != "auto").then(|| settings.selected_language.clone());
        let stream_ctrl = Arc::clone(self);
        let (stream_tx, stream_reply) = match self.engine.start_stream(
            lang_opt.clone(),
            settings.spoken_languages.clone(),
            settings.translate_to_english,
            settings.custom_words.clone(),
            Arc::new(move |snap: StreamSnapshot| {
                let mut ov = stream_ctrl.overlay.lock().unwrap();
                ov.committed = snap.committed;
                ov.tentative = snap.tentative;
                if snap.detected_language.is_some() {
                    ov.detected_language = snap.detected_language;
                }
                drop(ov);
                stream_ctrl.bump();
            }),
        ) {
            Ok((tx, rx)) => (Some(tx), Some(rx)),
            Err(e) => {
                warn!("Stream start failed: {e}");
                (None, None)
            }
        };

        let tx_for_audio = stream_tx.clone();
        let levels_ctrl = Arc::clone(self);
        let start_res = self.capture.lock().unwrap().start(
            settings.selected_microphone.clone(),
            Arc::new(move |frame: &[f32]| {
                if let Some(tx) = &tx_for_audio {
                    let _ = tx.send(StreamMsg::Feed(frame.to_vec()));
                }
            }),
            Arc::new(move |bars: [f32; 16]| {
                levels_ctrl.overlay.lock().unwrap().levels = bars;
                levels_ctrl.bump();
            }),
        );

        if let Err(e) = start_res {
            if muted_system {
                macos_glass::set_system_output_mute(false);
            }
            if let Some(tx) = stream_tx {
                let _ = tx.send(StreamMsg::Cancel);
            }
            self.show_overlay_error(&format!("Microphone error: {e}"));
            return;
        }

        *self.active_dictation.lock().unwrap() = Some(ActiveDictation {
            post_process: force_post_process || settings.post_process_enabled,
            stream_tx,
            stream_reply,
            muted_system,
        });
        {
            let mut ov = self.overlay.lock().unwrap();
            ov.phase = OverlayPhase::Recording { streaming };
            ov.committed.clear();
            ov.tentative.clear();
            ov.model_name = model_name;
            ov.detected_language = lang_opt;
        }
        self.last_activity.store(now_ms(), Ordering::Relaxed);
        self.bump();
    }

    pub fn stop_dictation(self: &Arc<Self>) {
        if !self.is_recording() {
            return;
        }
        let samples = self.capture.lock().unwrap().stop();
        let active = self.active_dictation.lock().unwrap().take();
        let settings = self.settings.lock().unwrap().clone();

        if let Some(a) = &active {
            if a.muted_system {
                macos_glass::set_system_output_mute(false);
            }
        }
        if settings.audio_feedback {
            play_feedback_sound(settings.sound_theme, false, settings.audio_feedback_volume);
        }

        self.overlay.lock().unwrap().phase = OverlayPhase::Transcribing;
        self.bump();

        let ctrl = Arc::clone(self);
        std::thread::spawn(move || {
            let result = if let Some(ActiveDictation {
                stream_tx: Some(tx),
                stream_reply: Some(rx),
                post_process,
                ..
            }) = active
            {
                let _ = tx.send(StreamMsg::Finalize);
                let res = rx
                    .recv()
                    .unwrap_or_else(|_| Err("Stream reply dropped".into()));
                (res, post_process)
            } else {
                let lang = (settings.selected_language != "auto")
                    .then(|| settings.selected_language.clone());
                let res = ctrl.engine.transcribe(
                    samples.clone(),
                    lang,
                    settings.spoken_languages.clone(),
                    settings.translate_to_english,
                    settings.custom_words.clone(),
                );
                let pp = active.is_some_and(|a| a.post_process);
                (res, pp)
            };

            let (transcription, do_post_process) = result;
            match transcription {
                Ok(res) => {
                    let cleaned = clean_transcript(&res.text, &settings);
                    if cleaned.trim().is_empty() {
                        ctrl.hide_overlay();
                        return;
                    }

                    let mut final_text = cleaned.clone();
                    let mut post_processed_text = None;
                    let mut post_prompt = None;

                    if do_post_process {
                        ctrl.overlay.lock().unwrap().phase = OverlayPhase::Polishing;
                        ctrl.bump();
                        match ctrl
                            .runtime
                            .block_on(run_llm_post_process(&settings, &cleaned))
                        {
                            Ok((polished, prompt)) => {
                                final_text = polished.clone();
                                post_processed_text = Some(polished);
                                post_prompt = Some(prompt);
                            }
                            Err(e) => {
                                warn!("Post-processing failed: {e}");
                                ctrl.notify(format!("AI polish failed: {e}"), true);
                            }
                        }
                    }

                    let _ = ctrl.history.save_entry(
                        &samples,
                        &cleaned,
                        post_processed_text.as_deref(),
                        post_prompt.as_deref(),
                        res.language.as_deref(),
                        settings.history_limit,
                    );
                    ctrl.refresh_history();
                    *ctrl.last_transcript.lock().unwrap() = Some(final_text.clone());

                    // Hide overlay before pasting so focus stays cleanly on target app.
                    ctrl.hide_overlay();
                    if let Err(e) = paste_transcript(&final_text, &settings) {
                        warn!("Paste failed: {e}");
                        ctrl.notify(format!("Copied (paste failed: {e})"), true);
                    }
                    ctrl.last_activity.store(now_ms(), Ordering::Relaxed);
                    if settings.model_unload_timeout.to_seconds() == Some(0) {
                        ctrl.engine.unload();
                        *ctrl.model_status.lock().unwrap() = ModelLoadStatus::Unloaded;
                        ctrl.bump();
                    }
                }
                Err(e) => {
                    error!("Transcription error: {e}");
                    ctrl.show_overlay_error(&e);
                }
            }
        });
    }

    pub fn cancel_dictation(&self) {
        if self.is_recording() {
            let _ = self.capture.lock().unwrap().stop();
        }
        if let Some(active) = self.active_dictation.lock().unwrap().take() {
            if active.muted_system {
                macos_glass::set_system_output_mute(false);
            }
            if let Some(tx) = active.stream_tx {
                let _ = tx.send(StreamMsg::Cancel);
            }
        }
        self.hide_overlay();
    }

    pub fn retranscribe_history_entry(self: &Arc<Self>, entry: HistoryEntry) {
        let ctrl = Arc::clone(self);
        let settings = self.settings.lock().unwrap().clone();
        self.notify("Re-transcribing recording…", false);
        std::thread::spawn(move || {
            let path = entry.audio_path();
            let pcm = match decode_audio_file_16k(&path) {
                Ok(p) => p,
                Err(e) => {
                    ctrl.notify(format!("Cannot read audio: {e}"), true);
                    return;
                }
            };
            let lang =
                (settings.selected_language != "auto").then(|| settings.selected_language.clone());
            match ctrl.engine.transcribe(
                pcm,
                lang,
                settings.spoken_languages.clone(),
                settings.translate_to_english,
                settings.custom_words.clone(),
            ) {
                Ok(res) => {
                    let cleaned = clean_transcript(&res.text, &settings);
                    if !cleaned.is_empty() {
                        let _ =
                            ctrl.history
                                .update_text(entry.id, &cleaned, res.language.as_deref());
                        ctrl.refresh_history();
                        ctrl.notify("Updated transcription", false);
                    }
                }
                Err(e) => ctrl.notify(format!("Re-transcription failed: {e}"), true),
            }
        });
    }

    pub fn transcribe_external_file(self: &Arc<Self>, path: PathBuf) {
        let ctrl = Arc::clone(self);
        let settings = self.settings.lock().unwrap().clone();
        self.notify(
            format!(
                "Transcribing {}…",
                path.file_name().unwrap_or_default().to_string_lossy()
            ),
            false,
        );
        std::thread::spawn(move || {
            let pcm = match decode_audio_file_16k(&path) {
                Ok(p) => p,
                Err(e) => {
                    ctrl.notify(format!("Audio decode failed: {e}"), true);
                    return;
                }
            };
            let lang =
                (settings.selected_language != "auto").then(|| settings.selected_language.clone());
            match ctrl.engine.transcribe(
                pcm.clone(),
                lang,
                settings.spoken_languages.clone(),
                settings.translate_to_english,
                settings.custom_words.clone(),
            ) {
                Ok(res) => {
                    let cleaned = clean_transcript(&res.text, &settings);
                    let _ = ctrl.history.save_entry(
                        &pcm,
                        &cleaned,
                        None,
                        None,
                        res.language.as_deref(),
                        settings.history_limit,
                    );
                    ctrl.refresh_history();
                    ctrl.notify("File transcribed & saved to history", false);
                }
                Err(e) => ctrl.notify(format!("File transcription failed: {e}"), true),
            }
        });
    }

    pub fn start_shortcut_capture(self: &Arc<Self>, binding_id: String) {
        *self.recording_shortcut_id.lock().unwrap() = Some(binding_id.clone());
        self.bump();
        let ctrl = Arc::clone(self);
        if let Some(svc) = self.shortcut_service.lock().unwrap().as_ref() {
            svc.start_capture(Arc::new(move |captured| {
                *ctrl.recording_shortcut_id.lock().unwrap() = None;
                ctrl.update_settings(|s| {
                    if let Some(b) = s.bindings.get_mut(&binding_id) {
                        b.current_binding = captured.clone();
                    }
                });
                ctrl.notify(format!("Shortcut updated: {captured}"), false);
            }));
        }
    }

    pub fn cancel_shortcut_capture(&self) {
        *self.recording_shortcut_id.lock().unwrap() = None;
        if let Some(svc) = self.shortcut_service.lock().unwrap().as_ref() {
            svc.stop_capture();
        }
        self.bump();
    }

    fn hide_overlay(&self) {
        let mut ov = self.overlay.lock().unwrap();
        ov.phase = OverlayPhase::Hidden;
        ov.committed.clear();
        ov.tentative.clear();
        ov.levels = [0.08; 16];
        drop(ov);
        self.bump();
    }

    fn show_overlay_error(self: &Arc<Self>, message: &str) {
        {
            let mut ov = self.overlay.lock().unwrap();
            ov.phase = OverlayPhase::Error(message.to_string());
        }
        self.bump();
        let ctrl = Arc::clone(self);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(3));
            let mut ov = ctrl.overlay.lock().unwrap();
            if matches!(ov.phase, OverlayPhase::Error(_)) {
                ov.phase = OverlayPhase::Hidden;
                drop(ov);
                ctrl.bump();
            }
        });
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
