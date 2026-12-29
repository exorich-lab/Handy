//! macOS clipboard & text pasting (Cmd+V, Direct typing, Clipboard-only,
//! clipboard preservation, and optional Auto-Submit).
//!
//! All `Enigo` keyboard synthesis runs on the macOS main thread via
//! `macos_glass::run_on_main_sync` because macOS HIToolbox / TIS APIs abort
//! with SIGTRAP if called from a background thread.

use crate::macos_glass;
use crate::settings::{AppSettings, AutoSubmitKey, ClipboardHandling, PasteMethod};
use anyhow::Result;
use arboard::Clipboard;
use enigo::{Direction, Enigo, Key, Keyboard, Settings as EnigoSettings};
use log::warn;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

// Physical macOS virtual keycode for ANSI 'V' — works regardless of active
// keyboard layout (Russian, Ukrainian, English, etc.).
const KVK_ANSI_V: u16 = 9;

static PASTE_LOCK: Mutex<()> = Mutex::new(());

pub fn copy_to_clipboard(text: &str) -> Result<()> {
    let mut cb = Clipboard::new()?;
    cb.set_text(text.to_string())?;
    Ok(())
}

pub fn paste_transcript(text: &str, settings: &AppSettings) -> Result<()> {
    if text.is_empty() {
        return Ok(());
    }
    let _guard = PASTE_LOCK.lock().unwrap();
    match settings.paste_method {
        PasteMethod::None => {
            copy_to_clipboard(text)?;
            return Ok(());
        }
        PasteMethod::Direct => {
            let owned = text.to_string();
            macos_glass::run_on_main_sync(move || -> Result<()> {
                let mut enigo = Enigo::new(&EnigoSettings::default())?;
                enigo.text(&owned)?;
                Ok(())
            })?;
        }
        PasteMethod::CtrlV => {
            let mut cb = Clipboard::new()?;
            let saved = if settings.clipboard_handling == ClipboardHandling::DontModify {
                cb.get_text().ok()
            } else {
                None
            };
            cb.set_text(text.to_string())?;
            thread::sleep(Duration::from_millis(settings.paste_delay_ms.max(25)));

            macos_glass::run_on_main_sync(|| -> Result<()> {
                let mut enigo = Enigo::new(&EnigoSettings::default())?;
                enigo.key(Key::Meta, Direction::Press)?;
                enigo.key(Key::Other(KVK_ANSI_V as u32), Direction::Click)?;
                enigo.key(Key::Meta, Direction::Release)?;
                Ok(())
            })?;

            if let Some(prev) = saved {
                thread::sleep(Duration::from_millis(120));
                if let Err(e) = cb.set_text(prev) {
                    warn!("Failed to restore previous clipboard text: {e}");
                }
            }
        }
    }

    if settings.auto_submit {
        thread::sleep(Duration::from_millis(40));
        let key = settings.auto_submit_key;
        macos_glass::run_on_main_sync(move || -> Result<()> {
            let mut enigo = Enigo::new(&EnigoSettings::default())?;
            match key {
                AutoSubmitKey::Enter => {
                    enigo.key(Key::Return, Direction::Click)?;
                }
                AutoSubmitKey::CmdEnter => {
                    enigo.key(Key::Meta, Direction::Press)?;
                    enigo.key(Key::Return, Direction::Click)?;
                    enigo.key(Key::Meta, Direction::Release)?;
                }
                AutoSubmitKey::CtrlEnter => {
                    enigo.key(Key::Control, Direction::Press)?;
                    enigo.key(Key::Return, Direction::Click)?;
                    enigo.key(Key::Control, Direction::Release)?;
                }
            }
            Ok(())
        })?;
    }
    Ok(())
}
