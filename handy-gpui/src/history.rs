//! SQLite transcription history compatible with Handy's `history.db` and `recordings/`.

use crate::settings::{app_data_dir, recordings_dir};
use anyhow::Result;
use chrono::{Local, TimeZone};
use rusqlite::{params, Connection};
use std::fs;
use std::path::PathBuf;

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct HistoryEntry {
    pub id: i64,
    pub file_name: String,
    pub timestamp: i64,
    pub saved: bool,
    pub title: String,
    pub transcription_text: String,
    pub post_processed_text: Option<String>,
    pub post_process_prompt: Option<String>,
    pub language: Option<String>,
}

impl HistoryEntry {
    pub fn display_text(&self) -> &str {
        self.post_processed_text
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&self.transcription_text)
    }

    pub fn formatted_time(&self) -> String {
        Local
            .timestamp_opt(self.timestamp, 0)
            .single()
            .map(|dt| dt.format("%b %e, %H:%M").to_string())
            .unwrap_or_else(|| self.title.clone())
    }

    pub fn audio_path(&self) -> PathBuf {
        recordings_dir().join(&self.file_name)
    }
}

pub struct HistoryManager {
    db_path: PathBuf,
}

impl HistoryManager {
    pub fn new() -> Result<Self> {
        let db_path = app_data_dir().join("history.db");
        let mgr = Self { db_path };
        mgr.init_schema()?;
        Ok(mgr)
    }

    fn connect(&self) -> Result<Connection> {
        Ok(Connection::open(&self.db_path)?)
    }

    fn init_schema(&self) -> Result<()> {
        let conn = self.connect()?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS transcription_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                file_name TEXT NOT NULL,
                timestamp INTEGER NOT NULL,
                saved BOOLEAN NOT NULL DEFAULT 0,
                title TEXT NOT NULL,
                transcription_text TEXT NOT NULL,
                post_processed_text TEXT,
                post_process_prompt TEXT,
                post_process_requested BOOLEAN NOT NULL DEFAULT 0,
                source_name TEXT,
                language TEXT,
                language_source TEXT
            );",
        )?;
        // Upgrade older Handy DBs safely if any columns are missing.
        for col in [
            ("post_processed_text", "TEXT"),
            ("post_process_prompt", "TEXT"),
            ("post_process_requested", "BOOLEAN NOT NULL DEFAULT 0"),
            ("source_name", "TEXT"),
            ("language", "TEXT"),
            ("language_source", "TEXT"),
        ] {
            let mut stmt = conn.prepare("PRAGMA table_info(transcription_history)")?;
            let exists = stmt
                .query_map([], |row| row.get::<_, String>(1))?
                .filter_map(Result::ok)
                .any(|c| c == col.0);
            if !exists {
                let _ = conn.execute(
                    &format!(
                        "ALTER TABLE transcription_history ADD COLUMN {} {};",
                        col.0, col.1
                    ),
                    [],
                );
            }
        }
        Ok(())
    }

    pub fn list(&self, limit: usize) -> Vec<HistoryEntry> {
        let Ok(conn) = self.connect() else {
            return Vec::new();
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, file_name, timestamp, saved, title, transcription_text,
                    post_processed_text, post_process_prompt, language
             FROM transcription_history
             ORDER BY timestamp DESC, id DESC
             LIMIT ?1",
        ) else {
            return Vec::new();
        };
        stmt.query_map(params![limit as i64], |row| {
            Ok(HistoryEntry {
                id: row.get(0)?,
                file_name: row.get(1)?,
                timestamp: row.get(2)?,
                saved: row.get(3)?,
                title: row.get(4)?,
                transcription_text: row.get(5)?,
                post_processed_text: row.get(6)?,
                post_process_prompt: row.get(7)?,
                language: row.get(8)?,
            })
        })
        .map(|rows| rows.filter_map(Result::ok).collect())
        .unwrap_or_default()
    }

    pub fn save_entry(
        &self,
        samples: &[f32],
        transcription_text: &str,
        post_processed_text: Option<&str>,
        post_process_prompt: Option<&str>,
        language: Option<&str>,
        history_limit: usize,
    ) -> Result<i64> {
        let now = chrono::Utc::now().timestamp();
        let file_name = format!("handy-{now}.wav");
        let wav_path = recordings_dir().join(&file_name);
        if !samples.is_empty() {
            let spec = hound::WavSpec {
                channels: 1,
                sample_rate: 16_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            if let Ok(mut writer) = hound::WavWriter::create(&wav_path, spec) {
                for &s in samples {
                    let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                    let _ = writer.write_sample(v);
                }
                let _ = writer.finalize();
            }
        }
        let title = Local::now().format("%B %e, %Y - %l:%M%p").to_string();
        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO transcription_history (
                file_name, timestamp, saved, title, transcription_text,
                post_processed_text, post_process_prompt, post_process_requested, language
             ) VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                file_name,
                now,
                title,
                transcription_text,
                post_processed_text,
                post_process_prompt,
                post_processed_text.is_some(),
                language,
            ],
        )?;
        let id = conn.last_insert_rowid();
        self.prune_unsaved(history_limit);
        Ok(id)
    }

    pub fn toggle_saved(&self, id: i64) -> Result<()> {
        let conn = self.connect()?;
        conn.execute(
            "UPDATE transcription_history SET saved = NOT saved WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    pub fn update_text(&self, id: i64, text: &str, language: Option<&str>) -> Result<()> {
        let conn = self.connect()?;
        conn.execute(
            "UPDATE transcription_history
             SET transcription_text = ?2, post_processed_text = NULL, language = COALESCE(?3, language)
             WHERE id = ?1",
            params![id, text, language],
        )?;
        Ok(())
    }

    pub fn delete(&self, id: i64) -> Result<()> {
        let conn = self.connect()?;
        let file_name: Option<String> = conn
            .query_row(
                "SELECT file_name FROM transcription_history WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .ok();
        conn.execute(
            "DELETE FROM transcription_history WHERE id = ?1",
            params![id],
        )?;
        if let Some(f) = file_name {
            let _ = fs::remove_file(recordings_dir().join(f));
        }
        Ok(())
    }

    fn prune_unsaved(&self, limit: usize) {
        if limit == 0 {
            return;
        }
        let Ok(conn) = self.connect() else { return };
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, file_name FROM transcription_history
             WHERE saved = 0
             ORDER BY timestamp DESC, id DESC
             LIMIT -1 OFFSET ?1",
        ) else {
            return;
        };
        let to_delete: Vec<(i64, String)> = stmt
            .query_map(params![limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default();
        for (id, file) in to_delete {
            let _ = conn.execute(
                "DELETE FROM transcription_history WHERE id = ?1",
                params![id],
            );
            let _ = fs::remove_file(recordings_dir().join(file));
        }
    }
}
