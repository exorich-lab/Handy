//! Global macOS keyboard shortcuts via `handy-keys` (supports modifier-only,
//! Option+Space, Push-to-Talk, Toggle, Hold-or-Toggle, and interactive UI
//! shortcut recording).

use crate::settings::ShortcutBinding;
use handy_keys::{Hotkey, HotkeyId, HotkeyManager, HotkeyState, KeyboardListener};
use log::{debug, error, info, warn};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct ShortcutEvent {
    pub binding_id: String,
    pub is_pressed: bool,
}

enum Cmd {
    Sync(HashMap<String, ShortcutBinding>),
    Shutdown,
}

#[allow(dead_code)]
pub struct ShortcutService {
    cmd_tx: Option<Sender<Cmd>>,
    capture_running: Arc<AtomicBool>,
    pub available: bool,
    pub error: Option<String>,
}

impl ShortcutService {
    pub fn start(on_event: Arc<dyn Fn(ShortcutEvent) + Send + Sync>) -> Self {
        match HotkeyManager::new_with_blocking() {
            Ok(manager) => {
                let (tx, rx) = mpsc::channel::<Cmd>();
                thread::Builder::new()
                    .name("handy-shortcuts".into())
                    .spawn(move || {
                        let mut by_binding: HashMap<String, HotkeyId> = HashMap::new();
                        let mut by_id: HashMap<HotkeyId, String> = HashMap::new();
                        loop {
                            while let Some(ev) = manager.try_recv() {
                                if let Some(binding_id) = by_id.get(&ev.id) {
                                    on_event(ShortcutEvent {
                                        binding_id: binding_id.clone(),
                                        is_pressed: ev.state == HotkeyState::Pressed,
                                    });
                                }
                            }
                            match rx.recv_timeout(Duration::from_millis(12)) {
                                Ok(Cmd::Sync(bindings)) => {
                                    for (_, id) in by_binding.drain() {
                                        let _ = manager.unregister(id);
                                    }
                                    by_id.clear();
                                    for (id_key, b) in bindings {
                                        let raw = b.current_binding.trim();
                                        if raw.is_empty() {
                                            continue;
                                        }
                                        // Only register `cancel` during active recording or always?
                                        // Skip plain Escape globally so it doesn't swallow Esc in other apps!
                                        if id_key == "cancel" && raw.eq_ignore_ascii_case("escape")
                                        {
                                            continue;
                                        }
                                        match raw.parse::<Hotkey>() {
                                            Ok(hk) => match manager.register(hk) {
                                                Ok(hk_id) => {
                                                    debug!("Registered shortcut {id_key} -> {raw}");
                                                    by_binding.insert(id_key.clone(), hk_id);
                                                    by_id.insert(hk_id, id_key);
                                                }
                                                Err(e) => warn!("Register '{raw}' failed: {e}"),
                                            },
                                            Err(e) => warn!("Parse hotkey '{raw}' failed: {e}"),
                                        }
                                    }
                                }
                                Ok(Cmd::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                                    break;
                                }
                                Err(mpsc::RecvTimeoutError::Timeout) => {}
                            }
                        }
                    })
                    .ok();
                info!("Global shortcut manager started");
                Self {
                    cmd_tx: Some(tx),
                    capture_running: Arc::new(AtomicBool::new(false)),
                    available: true,
                    error: None,
                }
            }
            Err(e) => {
                error!("Failed to start HotkeyManager (check Accessibility): {e}");
                Self {
                    cmd_tx: None,
                    capture_running: Arc::new(AtomicBool::new(false)),
                    available: false,
                    error: Some(format!("{e}")),
                }
            }
        }
    }

    pub fn sync_bindings(&self, bindings: &HashMap<String, ShortcutBinding>) {
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(Cmd::Sync(bindings.clone()));
        }
    }

    /// Capture one key combo from `KeyboardListener` for the Shortcuts UI.
    pub fn start_capture(&self, on_captured: Arc<dyn Fn(String) + Send + Sync>) {
        self.stop_capture();
        let running = Arc::clone(&self.capture_running);
        running.store(true, Ordering::SeqCst);

        thread::spawn(move || {
            let Ok(listener) = KeyboardListener::new() else {
                running.store(false, Ordering::SeqCst);
                return;
            };
            let best: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
            while running.load(Ordering::SeqCst) {
                if let Some(ev) = listener.try_recv() {
                    if let Ok(hk) = ev.as_hotkey() {
                        let s = hk.to_string();
                        if !s.is_empty() {
                            if ev.is_key_down {
                                *best.lock().unwrap() = Some(s);
                            } else if let Some(captured) = best.lock().unwrap().take() {
                                running.store(false, Ordering::SeqCst);
                                on_captured(captured);
                                return;
                            }
                        }
                    } else if !ev.is_key_down {
                        if let Some(captured) = best.lock().unwrap().take() {
                            running.store(false, Ordering::SeqCst);
                            on_captured(captured);
                            return;
                        }
                    }
                }
                thread::sleep(Duration::from_millis(12));
            }
        });
    }

    pub fn stop_capture(&self) {
        self.capture_running.store(false, Ordering::SeqCst);
    }
}

impl Drop for ShortcutService {
    fn drop(&mut self) {
        self.stop_capture();
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(Cmd::Shutdown);
        }
    }
}
