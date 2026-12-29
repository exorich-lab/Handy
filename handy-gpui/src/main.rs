//! Handy GPUI — Native macOS Metal + Liquid Glass speech-to-text application.

mod audio;
mod catalog;
mod controller;
mod engine;
mod history;
mod macos_glass;
mod models;
mod paste;
mod post_process;
mod settings;
mod shortcuts;
mod tray;
mod ui;

use controller::AppController;
use gpui::*;
use std::sync::{Arc, Mutex};
use ui::main_window::MainWindow;
use ui::overlay::{OverlayView, COMPACT_H, COMPACT_W};

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let ctrl = AppController::new();
    let show_tray = ctrl.settings.lock().unwrap().show_tray_icon;
    let main_win_slot: Arc<Mutex<Option<WindowHandle<MainWindow>>>> = Arc::new(Mutex::new(None));
    let reopen_slot = Arc::clone(&main_win_slot);

    let app = gpui_platform::application();
    app.on_reopen(move |cx: &mut App| {
        if let Some(handle) = *reopen_slot.lock().unwrap() {
            let _ = handle.update(cx, |_, window, _| {
                macos_glass::show_and_focus_main_window(window);
            });
        }
    });

    log::info!("Starting GPUI application run loop...");
    app.run(move |cx: &mut App| {
        log::info!("GPUI application finished launching, opening windows...");
        cx.activate(true);

        // Keep standard macOS Cmd+Q / Edit menu bindings responsive.
        cx.set_menus(vec![Menu {
            name: "Handy".into(),
            items: vec![
                MenuItem::os_submenu("Services", SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action("Quit Handy", Quit),
            ],
            disabled: false,
        }]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);

        if show_tray {
            // Keep Dock icon visible while the main window is open; user can toggle in Advanced.
            macos_glass::set_dock_icon_visible(true);
        }

        // 1. Open main Liquid Glass window
        // Use Transparent on macOS 26+ so native NSGlassEffectView renders cleanly without
        // double-blurring under GPUI's NSVisualEffectView; fall back to Blurred on macOS 14/15.
        let main_bg = if macos_glass::supports_liquid_glass() {
            WindowBackgroundAppearance::Transparent
        } else {
            WindowBackgroundAppearance::Blurred
        };
        let bounds = Bounds::centered(None, size(px(1000.0), px(700.0)), cx);
        let start_visible = !ctrl.settings.lock().unwrap().start_hidden;
        let ctrl_main = Arc::clone(&ctrl);
        let main_win_task = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Handy".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(22.0), px(20.0))),
                }),
                window_background: main_bg,
                window_min_size: Some(size(px(820.0), px(540.0))),
                focus: start_visible,
                show: start_visible,
                ..Default::default()
            },
            move |window, cx| cx.new(|cx| MainWindow::new(ctrl_main, window, cx)),
        );
        let store_slot = Arc::clone(&main_win_slot);
        cx.spawn(async move |_cx| match main_win_task.await {
            Ok(handle) => {
                log::info!("Main window opened successfully");
                *store_slot.lock().unwrap() = Some(handle);
            }
            Err(e) => {
                log::error!("FAILED to open main window: {e:#}");
            }
        })
        .detach();

        // 2. Open floating non-activating Liquid Glass overlay pill (hidden until dictation starts)
        let overlay_bounds = Bounds::new(
            point(px(0.0), px(0.0)),
            size(px(COMPACT_W as f32), px(COMPACT_H as f32)),
        );
        let ctrl_ov = Arc::clone(&ctrl);
        let ov_task = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(overlay_bounds)),
                titlebar: None,
                focus: false,
                show: false,
                kind: WindowKind::PopUp,
                is_movable: false,
                is_resizable: false,
                is_minimizable: false,
                window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            },
            move |window, cx| cx.new(|cx| OverlayView::new(ctrl_ov, window, cx)),
        );
        cx.spawn(async move |_cx| {
            if let Err(e) = ov_task.await {
                log::error!("FAILED to open overlay window: {e:#}");
            } else {
                log::info!("Overlay window opened successfully");
            }
        })
        .detach();
    });
}

actions!(handy, [Quit]);
