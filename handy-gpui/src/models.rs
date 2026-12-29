//! Model disk resolution, Hugging Face + TinyASR downloads, atomic gunzip
//! extraction, cancellation, deletion, and local model scanning.

use crate::catalog::{self, AssetSpec, CatalogEntry, TINYASR_ASSETS};
use crate::settings::models_dir;
use anyhow::Result;
use flate2::read::GzDecoder;
use futures_util::StreamExt;
use hf_hub::{Cache, Repo, RepoType};
use log::{info, warn};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct DownloadState {
    pub model_id: String,
    pub downloaded: u64,
    pub total: u64,
    pub speed_bps: f64,
    pub stage: String,
}

impl DownloadState {
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.downloaded as f64 / self.total as f64).clamp(0.0, 1.0) as f32
        }
    }
}

pub struct ModelManager {
    models_dir: PathBuf,
    cancel_flags: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    asset_lock: Arc<tokio::sync::Mutex<()>>,
}

impl ModelManager {
    pub fn new() -> Self {
        Self {
            models_dir: models_dir(),
            cancel_flags: Arc::new(Mutex::new(HashMap::new())),
            asset_lock: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    pub fn tinyasr_dir(&self) -> PathBuf {
        self.models_dir.join("tinyasr")
    }

    fn extracted_name(filename: &str) -> Option<String> {
        let base = filename.rsplit('/').next()?;
        let raw = base.strip_suffix(".gz").unwrap_or(base);
        (!raw.is_empty()).then(|| raw.to_string())
    }

    pub fn tinyasr_model_path(&self, filename: &str) -> Option<PathBuf> {
        if !catalog::is_tinyasr_filename(filename) {
            return None;
        }
        Some(self.tinyasr_dir().join(Self::extracted_name(filename)?))
    }

    fn tinyasr_asset_path(&self, asset: &AssetSpec) -> PathBuf {
        self.tinyasr_dir()
            .join(Self::extracted_name(&asset.filename).expect("valid asset"))
    }

    fn hf_cached_path(repo_id: &str, revision: &str, filename: &str) -> Option<PathBuf> {
        let cache = Cache::from_env();
        let repo_dir = cache
            .path()
            .join(Repo::new(repo_id.to_string(), RepoType::Model).folder_name());
        let snapshots = repo_dir.join("snapshots");
        let pin = snapshots.join(revision).join(filename);
        if pin.is_file() {
            return Some(pin);
        }
        let entries = fs::read_dir(&snapshots).ok()?;
        for e in entries.flatten() {
            let candidate = e.path().join(filename);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        None
    }

    pub fn is_downloaded(&self, entry: &CatalogEntry) -> bool {
        if entry.is_tinyasr {
            let model_ok = self
                .tinyasr_model_path(&entry.filename)
                .is_some_and(|p| p.is_file())
                || Self::hf_cached_path(&entry.repo_id, &entry.revision, &entry.filename).is_some()
                || self.models_dir.join(&entry.filename).is_file();
            let vad_ok = self.tinyasr_asset_path(&TINYASR_ASSETS.vad).is_file()
                || Self::hf_cached_path(
                    &TINYASR_ASSETS.repo_id,
                    &TINYASR_ASSETS.revision,
                    &TINYASR_ASSETS.vad.filename,
                )
                .is_some();
            model_ok && vad_ok
        } else {
            Self::hf_cached_path(&entry.repo_id, &entry.revision, &entry.filename).is_some()
                || self.models_dir.join(&entry.filename).is_file()
        }
    }

    pub fn resolve_model_path(&self, model_id: &str) -> Result<PathBuf> {
        if let Some(entry) = catalog::find_by_id(model_id) {
            if entry.is_tinyasr {
                let assets = &*TINYASR_ASSETS;
                self.ensure_asset_extracted(&assets.vad)?;
                let _ = self.ensure_asset_extracted(&assets.lid);
                let _ = self.ensure_asset_extracted(&assets.para);
                let extracted = self
                    .tinyasr_model_path(&entry.filename)
                    .ok_or_else(|| anyhow::anyhow!("Invalid TinyASR filename"))?;
                if extracted.is_file() {
                    return Ok(extracted);
                }
                if let Some(gz) =
                    Self::hf_cached_path(&entry.repo_id, &entry.revision, &entry.filename).or_else(
                        || {
                            let local = self.models_dir.join(&entry.filename);
                            local.is_file().then_some(local)
                        },
                    )
                {
                    Self::gunzip_atomic(&gz, &extracted)?;
                    return Ok(extracted);
                }
                anyhow::bail!("TinyASR model not downloaded: {}", entry.name);
            } else {
                if let Some(p) =
                    Self::hf_cached_path(&entry.repo_id, &entry.revision, &entry.filename)
                {
                    return Ok(p);
                }
                let local = self.models_dir.join(&entry.filename);
                if local.is_file() {
                    return Ok(local);
                }
                anyhow::bail!("Model not downloaded: {}", entry.name);
            }
        }
        // Fallback: legacy or custom file directly in models_dir.
        for candidate in [
            self.models_dir.join(model_id),
            self.models_dir.join(format!("{model_id}.gguf")),
            self.models_dir.join(format!("{model_id}.bin")),
            self.models_dir.join(format!("{model_id}.tzf")),
        ] {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
        anyhow::bail!("Model not found: {model_id}")
    }

    fn ensure_asset_extracted(&self, asset: &AssetSpec) -> Result<()> {
        let dst = self.tinyasr_asset_path(asset);
        if dst.is_file() {
            return Ok(());
        }
        if let Some(gz) = Self::hf_cached_path(
            &TINYASR_ASSETS.repo_id,
            &TINYASR_ASSETS.revision,
            &asset.filename,
        ) {
            Self::gunzip_atomic(&gz, &dst)?;
            return Ok(());
        }
        anyhow::bail!("Missing TinyASR runtime asset: {}", asset.filename)
    }

    pub fn cancel_download(&self, model_id: &str) {
        if let Some(flag) = self.cancel_flags.lock().unwrap().get(model_id) {
            flag.store(true, Ordering::SeqCst);
        }
    }

    pub async fn download_model(
        &self,
        entry: &'static CatalogEntry,
        on_progress: Arc<dyn Fn(DownloadState) + Send + Sync>,
    ) -> Result<bool> {
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_flags
            .lock()
            .unwrap()
            .insert(entry.id.clone(), Arc::clone(&cancel));

        let result = self
            .download_inner(entry, Arc::clone(&cancel), on_progress)
            .await;
        self.cancel_flags.lock().unwrap().remove(&entry.id);
        result
    }

    async fn download_inner(
        &self,
        entry: &'static CatalogEntry,
        cancel: Arc<AtomicBool>,
        on_progress: Arc<dyn Fn(DownloadState) + Send + Sync>,
    ) -> Result<bool> {
        if entry.is_tinyasr {
            let assets = &*TINYASR_ASSETS;
            let asset_specs = [
                ("Silero VAD", &assets.vad, true),
                (
                    "Language ID",
                    &assets.lid,
                    entry.supports_language_detection,
                ),
                ("Paragrapher", &assets.para, false),
            ];
            let missing_assets: Vec<(&str, &AssetSpec, bool)> = asset_specs
                .into_iter()
                .filter(|(_, a, _)| !self.tinyasr_asset_path(a).is_file())
                .collect();
            let model_dst = self
                .tinyasr_model_path(&entry.filename)
                .ok_or_else(|| anyhow::anyhow!("Invalid filename"))?;
            let need_model = !model_dst.is_file();

            let total_bytes: u64 = missing_assets
                .iter()
                .map(|(_, a, _)| a.size_bytes)
                .sum::<u64>()
                + if need_model { entry.size_bytes } else { 0 };
            let mut offset = 0u64;

            for (label, asset, required) in missing_assets {
                let _guard = self.asset_lock.lock().await;
                let dst = self.tinyasr_asset_path(asset);
                if !dst.is_file() {
                    let url = format!(
                        "https://huggingface.co/{}/resolve/{}/{}",
                        assets.repo_id, assets.revision, asset.filename
                    );
                    let tmp_gz = self.tinyasr_dir().join(format!(
                        "{}.gz.partial",
                        Self::extracted_name(&asset.filename).unwrap_or_default()
                    ));
                    match Self::download_http(
                        &entry.id,
                        &format!("Downloading {label}…"),
                        &url,
                        &tmp_gz,
                        &asset.sha256,
                        offset,
                        total_bytes,
                        &cancel,
                        &on_progress,
                    )
                    .await
                    {
                        Ok(true) => {
                            let src = tmp_gz.clone();
                            let dst_clone = dst.clone();
                            tokio::task::spawn_blocking(move || {
                                Self::gunzip_atomic(&src, &dst_clone)
                            })
                            .await??;
                            let _ = fs::remove_file(&tmp_gz);
                        }
                        Ok(false) => return Ok(false),
                        Err(e) if required => return Err(e),
                        Err(e) => warn!("Optional {label} failed: {e}"),
                    }
                }
                offset += asset.size_bytes;
            }

            if need_model {
                let tmp_gz = self.tinyasr_dir().join(format!(
                    "{}.gz.partial",
                    Self::extracted_name(&entry.filename).unwrap_or_default()
                ));
                let ok = Self::download_http(
                    &entry.id,
                    "Downloading model…",
                    &entry.download_url(),
                    &tmp_gz,
                    &entry.sha256,
                    offset,
                    total_bytes,
                    &cancel,
                    &on_progress,
                )
                .await?;
                if !ok {
                    return Ok(false);
                }
                on_progress(DownloadState {
                    model_id: entry.id.clone(),
                    downloaded: total_bytes,
                    total: total_bytes,
                    speed_bps: 0.0,
                    stage: "Extracting…".into(),
                });
                let src = tmp_gz.clone();
                let dst = model_dst.clone();
                tokio::task::spawn_blocking(move || Self::gunzip_atomic(&src, &dst)).await??;
                let _ = fs::remove_file(&tmp_gz);
            }
            info!("TinyASR model ready: {}", entry.name);
            Ok(true)
        } else {
            let dst = self.models_dir.join(&entry.filename);
            if dst.is_file()
                || Self::hf_cached_path(&entry.repo_id, &entry.revision, &entry.filename).is_some()
            {
                return Ok(true);
            }
            let partial = self.models_dir.join(format!("{}.partial", entry.filename));
            let ok = match Self::download_http(
                &entry.id,
                "Downloading model…",
                &entry.download_url(),
                &partial,
                &entry.sha256,
                0,
                entry.size_bytes,
                &cancel,
                &on_progress,
            )
            .await
            {
                Ok(v) => v,
                Err(hf_err) => {
                    // Fallback to Handy mirror
                    let mirror_url = format!(
                        "https://blob.handy.computer/{}/{}/{}",
                        entry.repo_id, entry.revision, entry.filename
                    );
                    warn!("HF download failed ({hf_err}); trying mirror {mirror_url}");
                    Self::download_http(
                        &entry.id,
                        "Downloading from mirror…",
                        &mirror_url,
                        &partial,
                        &entry.sha256,
                        0,
                        entry.size_bytes,
                        &cancel,
                        &on_progress,
                    )
                    .await?
                }
            };
            if !ok {
                return Ok(false);
            }
            fs::rename(&partial, &dst)?;
            info!("Model ready: {}", entry.name);
            Ok(true)
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn download_http(
        model_id: &str,
        stage: &str,
        url: &str,
        partial_path: &Path,
        expected_sha256: &str,
        offset: u64,
        grand_total: u64,
        cancel: &Arc<AtomicBool>,
        on_progress: &Arc<dyn Fn(DownloadState) + Send + Sync>,
    ) -> Result<bool> {
        if let Some(parent) = partial_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut existing = partial_path.metadata().map(|m| m.len()).unwrap_or(0);
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .build()?;

        let mut req = client.get(url);
        if existing > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={existing}-"));
        }
        let resp = req.send().await?;
        let status = resp.status();
        let mut file = if status == reqwest::StatusCode::PARTIAL_CONTENT {
            fs::OpenOptions::new().append(true).open(partial_path)?
        } else if status.is_success() {
            existing = 0;
            File::create(partial_path)?
        } else if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
            // File may already be completely downloaded; verify below.
            fs::OpenOptions::new().read(true).open(partial_path)?
        } else {
            anyhow::bail!("HTTP {status} downloading {url}");
        };

        if status != reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
            let content_len = resp.content_length().unwrap_or(0);
            let total = grand_total.max(offset + existing + content_len);
            let mut stream = resp.bytes_stream();
            let mut downloaded = existing;
            let started = Instant::now();
            let mut last_emit = Instant::now() - Duration::from_secs(1);

            while let Some(chunk) = stream.next().await {
                if cancel.load(Ordering::SeqCst) {
                    return Ok(false);
                }
                let bytes = chunk?;
                file.write_all(&bytes)?;
                downloaded += bytes.len() as u64;
                if last_emit.elapsed() >= Duration::from_millis(80) {
                    let secs = started.elapsed().as_secs_f64().max(0.05);
                    let speed = (downloaded.saturating_sub(existing)) as f64 / secs;
                    on_progress(DownloadState {
                        model_id: model_id.to_string(),
                        downloaded: offset + downloaded,
                        total,
                        speed_bps: speed,
                        stage: stage.to_string(),
                    });
                    last_emit = Instant::now();
                }
            }
            file.flush()?;
        }

        if !expected_sha256.is_empty() {
            on_progress(DownloadState {
                model_id: model_id.to_string(),
                downloaded: offset + partial_path.metadata().map(|m| m.len()).unwrap_or(0),
                total: grand_total,
                speed_bps: 0.0,
                stage: "Verifying SHA-256…".into(),
            });
            let path_buf = partial_path.to_path_buf();
            let expected = expected_sha256.to_string();
            let ok = tokio::task::spawn_blocking(move || {
                let mut f = File::open(&path_buf)?;
                let mut hasher = Sha256::new();
                let mut buf = [0u8; 65536];
                loop {
                    let n = f.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    hasher.update(&buf[..n]);
                }
                let got = format!("{:x}", hasher.finalize());
                Ok::<bool, anyhow::Error>(got == expected)
            })
            .await??;
            if !ok {
                let _ = fs::remove_file(partial_path);
                anyhow::bail!("SHA-256 checksum mismatch for {model_id}");
            }
        }
        Ok(true)
    }

    pub fn delete_model(&self, entry: &CatalogEntry) -> Result<()> {
        if entry.is_tinyasr {
            if let Some(p) = self.tinyasr_model_path(&entry.filename) {
                if p.exists() {
                    fs::remove_file(&p)?;
                }
            }
        }
        let local = self.models_dir.join(&entry.filename);
        if local.exists() {
            let _ = fs::remove_file(&local);
        }
        let partial = self.models_dir.join(format!("{}.partial", entry.filename));
        if partial.exists() {
            let _ = fs::remove_file(&partial);
        }
        if let Some(cached) = Self::hf_cached_path(&entry.repo_id, &entry.revision, &entry.filename)
        {
            let _ = fs::remove_file(&cached);
        }
        Ok(())
    }

    fn gunzip_atomic(src: &Path, dst: &Path) -> Result<()> {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = dst.with_extension(format!("extracting.{}", std::process::id()));
        let res = (|| -> Result<()> {
            let mut dec = GzDecoder::new(BufReader::new(File::open(src)?));
            let mut out = BufWriter::new(File::create(&tmp)?);
            std::io::copy(&mut dec, &mut out)?;
            out.flush()?;
            drop(out);
            fs::rename(&tmp, dst)?;
            Ok(())
        })();
        if res.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        res
    }
}
