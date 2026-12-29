//! Native macOS Menu Bar tray icon & quick menu (`tray-icon` + `muda`).

use crate::i18n::{t, UiLang};
use log::warn;
use muda::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use std::sync::mpsc;
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

const ICON_IDLE_PNG: &[u8] = include_bytes!("../../src-tauri/resources/tray_idle_dark.png");
const ICON_REC_PNG: &[u8] = include_bytes!("../../src-tauri/resources/tray_recording_dark.png");
const ICON_TRANS_PNG: &[u8] =
    include_bytes!("../../src-tauri/resources/tray_transcribing_dark.png");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayStatus {
    Idle,
    Recording,
    Transcribing,
}

#[derive(Debug, Clone)]
pub enum TrayAction {
    OpenWindow,
    ToggleRecording,
    CancelRecording,
    Quit,
}

pub struct TrayController {
    tray: Option<TrayIcon>,
    icon_idle: Option<Icon>,
    icon_rec: Option<Icon>,
    icon_trans: Option<Icon>,
    status_item: MenuItem,
    toggle_item: MenuItem,
    lang: UiLang,
    action_rx: mpsc::Receiver<TrayAction>,
}

fn load_icon(png_bytes: &[u8]) -> Option<Icon> {
    let img = image::load_from_memory(png_bytes).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    Icon::from_rgba(img.into_raw(), w, h).ok()
}

impl TrayController {
    /// Must be constructed on the macOS main thread after NSApplication is initialized.
    pub fn new(visible: bool, lang: UiLang) -> Self {
        let icon_idle = load_icon(ICON_IDLE_PNG);
        let icon_rec = load_icon(ICON_REC_PNG);
        let icon_trans = load_icon(ICON_TRANS_PNG);

        let open_item =
            MenuItem::with_id("open", t(lang, "Open Handy", "Открыть Handy"), true, None);
        let status_item = MenuItem::with_id(
            "status",
            t(lang, "Model: Not loaded", "Модель: не загружена"),
            false,
            None,
        );
        let toggle_item = MenuItem::with_id(
            "toggle",
            t(lang, "Start Dictation", "Начать диктовку"),
            true,
            None,
        );
        let cancel_item = MenuItem::with_id(
            "cancel",
            t(lang, "Cancel Recording", "Отменить запись"),
            true,
            None,
        );
        let quit_item =
            MenuItem::with_id("quit", t(lang, "Quit Handy", "Выйти из Handy"), true, None);

        let menu = Menu::new();
        let _ = menu.append(&open_item);
        let _ = menu.append(&status_item);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&toggle_item);
        let _ = menu.append(&cancel_item);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&quit_item);

        let tray = if visible {
            let mut builder = TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip("Handy — Speech to Text")
                .with_icon_as_template(true);
            if let Some(icon) = icon_idle.clone() {
                builder = builder.with_icon(icon);
            }
            match builder.build() {
                Ok(t) => Some(t),
                Err(e) => {
                    warn!("Failed to build macOS tray icon: {e}");
                    None
                }
            }
        } else {
            None
        };

        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let menu_rx = MenuEvent::receiver();
            while let Ok(ev) = menu_rx.recv() {
                let action = match ev.id.0.as_str() {
                    "open" => Some(TrayAction::OpenWindow),
                    "toggle" => Some(TrayAction::ToggleRecording),
                    "cancel" => Some(TrayAction::CancelRecording),
                    "quit" => Some(TrayAction::Quit),
                    _ => None,
                };
                if let Some(a) = action {
                    if tx.send(a).is_err() {
                        break;
                    }
                }
            }
        });

        Self {
            tray,
            icon_idle,
            icon_rec,
            icon_trans,
            status_item,
            toggle_item,
            lang,
            action_rx: rx,
        }
    }

    pub fn poll_actions(&self) -> Vec<TrayAction> {
        let mut out = Vec::new();
        while let Ok(a) = self.action_rx.try_recv() {
            out.push(a);
        }
        out
    }

    pub fn set_status(&self, status: TrayStatus, model_label: &str) {
        self.status_item.set_text(format!(
            "{}: {model_label}",
            t(self.lang, "Model", "Модель")
        ));
        match status {
            TrayStatus::Idle => {
                self.toggle_item
                    .set_text(t(self.lang, "Start Dictation", "Начать диктовку"));
                if let (Some(t), Some(icon)) = (&self.tray, &self.icon_idle) {
                    let _ = t.set_icon_with_as_template(Some(icon.clone()), true);
                }
            }
            TrayStatus::Recording => {
                self.toggle_item
                    .set_text(t(self.lang, "Stop Dictation", "Остановить диктовку"));
                if let (Some(t), Some(icon)) = (&self.tray, &self.icon_rec) {
                    let _ = t.set_icon_with_as_template(Some(icon.clone()), true);
                }
            }
            TrayStatus::Transcribing => {
                self.toggle_item
                    .set_text(t(self.lang, "Transcribing…", "Расшифровка…"));
                if let (Some(t), Some(icon)) = (&self.tray, &self.icon_trans) {
                    let _ = t.set_icon_with_as_template(Some(icon.clone()), true);
                }
            }
        }
    }
}
