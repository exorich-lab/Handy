//! Audio recording (handy-recorder), 16-band spectrum levels for the Liquid
//! Glass waveform, feedback sounds (rodio), WAV/audio decoding (symphonia +
//! rubato), and history audio playback.

use crate::settings::SoundTheme;
use anyhow::Result;
use handy_recorder::{AudioChunk, Recorder, RecorderConfig, Sink as RecorderSink};
use log::{debug, warn};
use rodio::{Decoder, DeviceSinkBuilder, Player};
use std::fs::File;
use std::io::{BufReader, Cursor};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const MARIMBA_START: &[u8] = include_bytes!("../../src-tauri/resources/marimba_start.wav");
const MARIMBA_STOP: &[u8] = include_bytes!("../../src-tauri/resources/marimba_stop.wav");
const POP_START: &[u8] = include_bytes!("../../src-tauri/resources/pop_start.wav");
const POP_STOP: &[u8] = include_bytes!("../../src-tauri/resources/pop_stop.wav");

#[derive(Debug, Clone)]
pub struct AudioDeviceInfo {
    pub name: String,
    #[allow(dead_code)]
    pub is_default: bool,
}

pub fn list_input_devices() -> Vec<AudioDeviceInfo> {
    handy_recorder::list_input_devices()
        .map(|devs| {
            devs.into_iter()
                .map(|d| AudioDeviceInfo {
                    name: d.name,
                    is_default: d.is_default,
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn play_feedback_sound(theme: SoundTheme, is_start: bool, volume: f32) {
    let bytes: &'static [u8] = match (theme, is_start) {
        (SoundTheme::Pop, true) => POP_START,
        (SoundTheme::Pop, false) => POP_STOP,
        (_, true) => MARIMBA_START,
        (_, false) => MARIMBA_STOP,
    };
    let vol = volume.clamp(0.0, 1.0);
    std::thread::spawn(move || {
        let Ok(mut sink_handle) = DeviceSinkBuilder::open_default_sink() else {
            return;
        };
        sink_handle.log_on_drop(false);
        let player = Player::connect_new(sink_handle.mixer());
        player.set_volume(vol);
        if let Ok(source) = Decoder::new(Cursor::new(bytes)) {
            player.append(source);
            player.sleep_until_end();
        }
    });
}

/// Simple single-active WAV player for the History view.
pub struct AudioPlayer {
    stop_flag: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    playing_id: Arc<Mutex<Option<i64>>>,
}

impl AudioPlayer {
    pub fn new() -> Self {
        Self {
            stop_flag: Arc::new(Mutex::new(None)),
            playing_id: Arc::new(Mutex::new(None)),
        }
    }

    pub fn playing_id(&self) -> Option<i64> {
        *self.playing_id.lock().unwrap()
    }

    pub fn stop(&self) {
        if let Some(flag) = self.stop_flag.lock().unwrap().take() {
            flag.store(true, Ordering::SeqCst);
        }
        *self.playing_id.lock().unwrap() = None;
    }

    pub fn toggle(&self, entry_id: i64, path: &Path, on_done: Arc<dyn Fn() + Send + Sync>) {
        if self.playing_id() == Some(entry_id) {
            self.stop();
            on_done();
            return;
        }
        self.stop();
        let path = path.to_path_buf();
        let stop = Arc::new(AtomicBool::new(false));
        *self.stop_flag.lock().unwrap() = Some(Arc::clone(&stop));
        *self.playing_id.lock().unwrap() = Some(entry_id);
        let playing_ref = Arc::clone(&self.playing_id);

        std::thread::spawn(move || {
            if let Ok(file) = File::open(&path) {
                if let Ok(mut sink_handle) = DeviceSinkBuilder::open_default_sink() {
                    sink_handle.log_on_drop(false);
                    let player = Player::connect_new(sink_handle.mixer());
                    if let Ok(src) = Decoder::new(BufReader::new(file)) {
                        player.append(src);
                        while !player.empty() && !stop.load(Ordering::Relaxed) {
                            std::thread::sleep(std::time::Duration::from_millis(50));
                        }
                        player.stop();
                    }
                }
            }
            let mut guard = playing_ref.lock().unwrap();
            if *guard == Some(entry_id) {
                *guard = None;
            }
            drop(guard);
            on_done();
        });
    }
}

struct LiveCaptureSink {
    samples: Arc<Mutex<Vec<f32>>>,
    on_frame: Arc<dyn Fn(&[f32]) + Send + Sync>,
    on_levels: Arc<dyn Fn([f32; 16]) + Send + Sync>,
    smooth_bars: [f32; 16],
}

impl RecorderSink for LiveCaptureSink {
    fn process_chunk(&mut self, chunk: AudioChunk<'_>) {
        let real = chunk.valid_frames * chunk.channels as usize;
        let frame = &chunk.samples[..real];
        if frame.is_empty() {
            return;
        }
        self.samples.lock().unwrap().extend_from_slice(frame);
        (self.on_frame)(frame);

        let n = frame.len().max(1);
        let step = (n / 16).max(1);
        for (i, bar) in self.smooth_bars.iter_mut().enumerate() {
            let start = (i * step).min(n - 1);
            let end = ((i + 1) * step).min(n);
            let slice = &frame[start..end];
            let rms = (slice.iter().map(|s| s * s).sum::<f32>() / slice.len().max(1) as f32).sqrt();
            let center = 1.0 - ((i as f32 - 7.5).abs() / 8.5) * 0.45;
            let target = (rms * 11.0 * center).clamp(0.06, 1.0);
            *bar = *bar * 0.52 + target * 0.48;
        }
        (self.on_levels)(self.smooth_bars);
    }
}

/// Active microphone recording session.
pub struct AudioCapture {
    recorder: Option<Recorder<LiveCaptureSink>>,
    samples: Arc<Mutex<Vec<f32>>>,
    is_recording: Arc<AtomicBool>,
}

impl AudioCapture {
    pub fn new() -> Self {
        Self {
            recorder: None,
            samples: Arc::new(Mutex::new(Vec::new())),
            is_recording: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_recording(&self) -> bool {
        self.is_recording.load(Ordering::Acquire)
    }

    pub fn start(
        &mut self,
        device_name: Option<String>,
        on_frame: Arc<dyn Fn(&[f32]) + Send + Sync>,
        on_levels: Arc<dyn Fn([f32; 16]) + Send + Sync>,
    ) -> Result<()> {
        if self.is_recording() {
            return Ok(());
        }
        self.samples.lock().unwrap().clear();
        let samples_ref = Arc::clone(&self.samples);
        let resolved_device = device_name.and_then(|wanted| {
            handy_recorder::list_input_devices()
                .ok()
                .and_then(|devs| {
                    devs.into_iter()
                        .find(|d| d.id == wanted || d.name == wanted)
                        .map(|d| d.id)
                })
                .or(Some(wanted))
        });

        let mut config = RecorderConfig::speech();
        config.device = resolved_device;

        let recorder = Recorder::<LiveCaptureSink>::open(config)
            .map_err(|e| anyhow::anyhow!("Failed to open microphone: {e}"))?;
        let sink = LiveCaptureSink {
            samples: samples_ref,
            on_frame,
            on_levels,
            smooth_bars: [0.0f32; 16],
        };
        recorder
            .start(sink)
            .map_err(|e| anyhow::anyhow!("Failed to start microphone: {}", e.error))?;

        self.recorder = Some(recorder);
        self.is_recording.store(true, Ordering::Release);
        debug!("Microphone capture started");
        Ok(())
    }

    pub fn stop(&mut self) -> Vec<f32> {
        self.is_recording.store(false, Ordering::Release);
        if let Some(rec) = self.recorder.take() {
            let _ = rec.stop();
        }
        std::mem::take(&mut *self.samples.lock().unwrap())
    }
}

/// Decode any WAV/MP3/M4A/FLAC/OGG file into 16 kHz mono f32 PCM for file transcription.
pub fn decode_audio_file_16k(path: &Path) -> Result<Vec<f32>> {
    // Fast path for 16 kHz mono WAV (e.g. Handy history recordings).
    if let Ok(mut reader) = hound::WavReader::open(path) {
        let spec = reader.spec();
        if spec.sample_rate == 16_000 && spec.channels == 1 {
            let pcm: Vec<f32> = match spec.sample_format {
                hound::SampleFormat::Int => reader
                    .samples::<i16>()
                    .filter_map(Result::ok)
                    .map(|s| s as f32 / i16::MAX as f32)
                    .collect(),
                hound::SampleFormat::Float => {
                    reader.samples::<f32>().filter_map(Result::ok).collect()
                }
            };
            return Ok(pcm);
        }
    }

    // General path via symphonia + linear resample to 16 kHz mono.
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::DecoderOptions;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    let file = File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe().format(
        &hint,
        mss,
        &FormatOptions::default(),
        &MetadataOptions::default(),
    )?;
    let mut format = probed.format;
    let track = format
        .default_track()
        .ok_or_else(|| anyhow::anyhow!("No audio track found"))?;
    let track_id = track.id;
    let src_rate = track.codec_params.sample_rate.unwrap_or(16_000);
    let channels = track
        .codec_params
        .channels
        .map(|c| c.count())
        .unwrap_or(1)
        .max(1);
    let mut decoder =
        symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default())?;

    let mut mono = Vec::new();
    while let Ok(packet) = format.next_packet() {
        if packet.track_id() != track_id {
            continue;
        }
        let Ok(decoded) = decoder.decode(&packet) else {
            continue;
        };
        let mut buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, *decoded.spec());
        buf.copy_interleaved_ref(decoded);
        let samples = buf.samples();
        for frame in samples.chunks(channels) {
            let avg = frame.iter().sum::<f32>() / frame.len() as f32;
            mono.push(avg);
        }
    }

    if src_rate == 16_000 || mono.is_empty() {
        return Ok(mono);
    }
    // High-speed linear resampling to 16 kHz.
    let ratio = src_rate as f64 / 16_000.0;
    let out_len = ((mono.len() as f64) / ratio).round() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = pos.floor() as usize;
        let frac = (pos - idx as f64) as f32;
        let a = mono.get(idx).copied().unwrap_or(0.0);
        let b = mono.get(idx + 1).copied().unwrap_or(a);
        out.push(a + (b - a) * frac);
    }
    warn!(
        "Resampled {} ({}Hz -> 16000Hz, {} samples)",
        path.display(),
        src_rate,
        out.len()
    );
    Ok(out)
}
