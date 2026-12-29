//! General screen: Hero dictation test card, permissions banner, languages,
//! microphone & audio feedback, overlay & appearance controls.

use crate::catalog::{self, language_display_name, POPULAR_LANGUAGES};
use crate::controller::{AppController, ModelLoadStatus, OverlayPhase};
use crate::macos_glass;
use crate::paste::copy_to_clipboard;
use crate::settings::{OverlayPosition, OverlayStyle, SoundTheme, Theme};
use crate::ui::overlay::waveform_bars;
use crate::ui::theme::{
    badge, divider, glass_button, glass_card, glass_switch, keycap_row, section_label,
    segmented_pill, setting_row, GlassPalette,
};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::sync::Arc;

pub fn render_general(
    ctrl: &Arc<AppController>,
    p: &GlassPalette,
    on_open_models: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let settings = ctrl.settings.lock().unwrap().clone();
    let model_status = ctrl.model_status.lock().unwrap().clone();
    let ov = ctrl.overlay.lock().unwrap().clone();
    let devices = ctrl.input_devices.lock().unwrap().clone();
    let is_recording = ctrl.is_recording();
    let last_transcript = ctrl.last_transcript.lock().unwrap().clone();
    let active_model_name = ctrl.active_model_display_name();
    let active_catalog = catalog::find_by_id(&settings.selected_model);
    let has_accessibility = macos_glass::has_accessibility_permission();

    let (status_label, status_bg, status_fg) = match &model_status {
        ModelLoadStatus::Loaded(info) => (
            format!("Ready · {}", info.device),
            p.success_soft,
            p.success,
        ),
        ModelLoadStatus::Loading(_) => ("Loading model…".into(), p.accent_soft, p.accent_text),
        ModelLoadStatus::Error(e) => (format!("Error: {e}"), p.danger_soft, p.danger),
        ModelLoadStatus::Unloaded => ("Idle".into(), p.pill_bg, p.text_muted),
    };

    let mut root = div().flex().flex_col().gap(px(18.0)).w_full();

    // Accessibility permission banner (macOS)
    if !has_accessibility {
        root = root.child(
            glass_card(p)
                .border_color(p.warning)
                .bg(p.warning_soft)
                .px(px(16.0))
                .py(px(12.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text_primary)
                                .child("Accessibility permission needed"),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(p.text_secondary)
                                .child("Enable Handy in Privacy & Security → Accessibility for global shortcuts and instant Cmd+V paste."),
                        ),
                )
                .child(glass_button(
                    "open-ax-settings",
                    p,
                    "Open Settings",
                    true,
                    |_, _, _| macos_glass::open_accessibility_settings(),
                )),
        );
    }

    // Hero Dictation Card
    let ctrl_rec = Arc::clone(ctrl);
    let shortcut_hint = settings
        .bindings
        .get("transcribe")
        .map(|b| b.current_binding.clone())
        .unwrap_or_else(|| "option+space".into());

    let mut hero = glass_card(p)
        .p(px(22.0))
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(14.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(7.0))
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(19.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(p.text_primary)
                                        .child(active_model_name),
                                )
                                .when(active_catalog.is_some_and(|m| m.is_tinyasr), |d| {
                                    d.child(badge(p.accent_soft, p.accent_text, "TinyASR INT4"))
                                })
                                .when(active_catalog.is_some_and(|m| m.supports_streaming), |d| {
                                    d.child(badge(p.success_soft, p.success, "Live Stream"))
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .child(badge(status_bg, status_fg, status_label))
                                .child(keycap_row(p, &shortcut_hint)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .flex_shrink_0()
                        .child(glass_button(
                            "hero-switch-model",
                            p,
                            "Models",
                            false,
                            on_open_models,
                        ))
                        .child(
                            div()
                                .id("hero-dictate-btn")
                                .cursor_pointer()
                                .px(px(18.0))
                                .py(px(9.0))
                                .rounded_full()
                                .bg(if is_recording { p.danger } else { p.accent })
                                .border_1()
                                .border_color(if is_recording {
                                    p.danger
                                } else {
                                    p.border_active
                                })
                                .shadow(vec![
                                    BoxShadow {
                                        color: if is_recording {
                                            rgba(0xff527750).into()
                                        } else {
                                            p.accent_glow.into()
                                        },
                                        offset: point(px(0.0), px(4.0)),
                                        blur_radius: px(16.0),
                                        spread_radius: px(0.0),
                                        inset: false,
                                    },
                                    BoxShadow {
                                        color: rgba(0xffffff4c).into(),
                                        offset: point(px(0.0), px(1.0)),
                                        blur_radius: px(0.0),
                                        spread_radius: px(0.0),
                                        inset: true,
                                    },
                                ])
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgba(0xffffffff))
                                .hover(|s| s.opacity(0.92))
                                .on_click(move |_, _, _| ctrl_rec.toggle_dictation(false))
                                .child(if is_recording {
                                    "Stop Dictation"
                                } else {
                                    "Start Dictation"
                                }),
                        ),
                ),
        );

    // Live transcript or last dictation preview inside Hero card
    if matches!(ov.phase, OverlayPhase::Recording { .. })
        || last_transcript.as_ref().is_some_and(|t| !t.is_empty())
    {
        let recording_now = matches!(ov.phase, OverlayPhase::Recording { .. });
        let preview_text = if recording_now {
            let live = format!("{}{}", ov.committed, ov.tentative);
            if live.is_empty() {
                "Listening… speak now".to_string()
            } else {
                live
            }
        } else {
            last_transcript.clone().unwrap_or_default()
        };
        let copy_text = preview_text.clone();
        let ctrl_copy = Arc::clone(ctrl);
        hero = hero.child(
            div()
                .rounded(px(14.0))
                .bg(p.input_bg)
                .border_1()
                .border_color(if recording_now {
                    p.border_active
                } else {
                    p.border_subtle
                })
                .px(px(15.0))
                .py(px(12.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .when(recording_now, |d| {
                    d.child(waveform_bars(&ov.levels[3..13], 18.0, p.accent))
                })
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_primary)
                        .flex_1()
                        .min_w_0()
                        .child(preview_text),
                )
                .child(glass_button(
                    "hero-copy-last",
                    p,
                    "Copy",
                    false,
                    move |_, _, _| {
                        let _ = copy_to_clipboard(&copy_text);
                        ctrl_copy.notify("Copied to clipboard", false);
                    },
                )),
        );
    }
    root = root.child(hero);

    // Recognition Language & Spoken Languages
    let mut lang_chips = div().flex().flex_wrap().gap(px(6.0));
    let mut model_langs: Vec<String> = vec!["auto".into()];
    if let Some(m) = active_catalog {
        for l in m.languages.iter().take(16) {
            if !model_langs.contains(l) {
                model_langs.push(l.clone());
            }
        }
    } else {
        for &l in &["en", "ru", "uk", "de", "fr", "es"] {
            model_langs.push(l.to_string());
        }
    }
    for (idx, code) in model_langs.iter().enumerate() {
        let active = settings.selected_language == *code;
        let c_owned = code.clone();
        let ctrl_l = Arc::clone(ctrl);
        let bg = if active { p.card_active_bg } else { p.pill_bg };
        let border = if active {
            p.border_active
        } else {
            p.border_subtle
        };
        let fg = if active {
            p.text_primary
        } else {
            p.text_secondary
        };
        lang_chips = lang_chips.child(
            div()
                .id(("rec-lang", idx))
                .cursor_pointer()
                .px(px(10.0))
                .py(px(4.5))
                .rounded_full()
                .bg(bg)
                .border_1()
                .border_color(border)
                .text_size(px(12.0))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(fg)
                .on_click(move |_, _, _| {
                    let c = c_owned.clone();
                    ctrl_l.update_settings(|s| s.selected_language = c);
                })
                .child(language_display_name(code)),
        );
    }

    let mut spoken_chips = div().flex().flex_wrap().gap(px(5.0));
    for (idx, &code) in POPULAR_LANGUAGES.iter().enumerate() {
        let selected = settings.spoken_languages.iter().any(|l| l == code);
        let ctrl_s = Arc::clone(ctrl);
        let bg = if selected { p.accent_soft } else { p.pill_bg };
        let border = if selected {
            p.border_active
        } else {
            p.border_subtle
        };
        let fg = if selected {
            p.accent_text
        } else {
            p.text_secondary
        };
        spoken_chips = spoken_chips.child(
            div()
                .id(("spoken-lang", idx))
                .cursor_pointer()
                .px(px(9.0))
                .py(px(4.0))
                .rounded_full()
                .bg(bg)
                .border_1()
                .border_color(border)
                .text_size(px(11.5))
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(fg)
                .on_click(move |_, _, _| {
                    ctrl_s.update_settings(|s| {
                        if let Some(pos) = s.spoken_languages.iter().position(|x| x == code) {
                            if s.spoken_languages.len() > 1 {
                                s.spoken_languages.remove(pos);
                            }
                        } else {
                            s.spoken_languages.push(code.to_string());
                        }
                    });
                })
                .child(language_display_name(code)),
        );
    }

    root = root.child(
        div().flex().flex_col().child(section_label(p, "LANGUAGES")).child(
            glass_card(p)
                .flex()
                .flex_col()
                .child(
                    div()
                        .px(px(16.0))
                        .py(px(12.0))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.text_primary)
                                .child("Active recognition language"),
                        )
                        .child(lang_chips),
                )
                .child(divider(p))
                .child(
                    div()
                        .px(px(16.0))
                        .py(px(12.0))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.text_primary)
                                        .child("Languages I speak"),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(p.text_secondary)
                                        .child("Restricts Auto language detection to only these languages and drives model grading."),
                                ),
                        )
                        .child(spoken_chips),
                ),
        ),
    );

    // Microphone & Sound Feedback
    let mut mic_pills = div().flex().flex_wrap().gap(px(6.0));
    {
        let is_default_sel = settings.selected_microphone.is_none();
        let ctrl_m = Arc::clone(ctrl);
        mic_pills = mic_pills.child(
            div()
                .id("mic-default")
                .cursor_pointer()
                .px(px(10.0))
                .py(px(5.0))
                .rounded_full()
                .bg(if is_default_sel {
                    p.card_active_bg
                } else {
                    p.pill_bg
                })
                .border_1()
                .border_color(if is_default_sel {
                    p.border_active
                } else {
                    p.border_subtle
                })
                .text_size(px(12.0))
                .text_color(p.text_primary)
                .on_click(move |_, _, _| ctrl_m.update_settings(|s| s.selected_microphone = None))
                .child("System Default"),
        );
        for (i, dev) in devices.iter().enumerate() {
            let active = settings.selected_microphone.as_deref() == Some(dev.name.as_str());
            let dev_name = dev.name.clone();
            let ctrl_m = Arc::clone(ctrl);
            mic_pills = mic_pills.child(
                div()
                    .id(("mic-dev", i))
                    .cursor_pointer()
                    .px(px(10.0))
                    .py(px(5.0))
                    .rounded_full()
                    .bg(if active { p.card_active_bg } else { p.pill_bg })
                    .border_1()
                    .border_color(if active {
                        p.border_active
                    } else {
                        p.border_subtle
                    })
                    .text_size(px(12.0))
                    .text_color(if active {
                        p.text_primary
                    } else {
                        p.text_secondary
                    })
                    .on_click(move |_, _, _| {
                        let name = dev_name.clone();
                        ctrl_m.update_settings(|s| s.selected_microphone = Some(name));
                    })
                    .child(dev.name.clone()),
            );
        }
    }

    let ctrl_af = Arc::clone(ctrl);
    let ctrl_st = Arc::clone(ctrl);
    let ctrl_mute = Arc::clone(ctrl);
    let ctrl_ov_style = Arc::clone(ctrl);
    let ctrl_ov_pos = Arc::clone(ctrl);
    let ctrl_theme = Arc::clone(ctrl);

    root = root.child(
        div()
            .flex()
            .flex_col()
            .child(section_label(p, "AUDIO & FEEDBACK"))
            .child(
                glass_card(p)
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px(px(16.0))
                            .py(px(12.0))
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.text_primary)
                                    .child("Microphone"),
                            )
                            .child(mic_pills),
                    )
                    .child(divider(p))
                    .child(setting_row(
                        p,
                        "Audio feedback",
                        "Play subtle chimes when recording starts and stops",
                        glass_switch("sw-audio-fb", p, settings.audio_feedback, move |_, _, _| {
                            ctrl_af.update_settings(|s| s.audio_feedback = !s.audio_feedback);
                        }),
                    ))
                    .child(divider(p))
                    .child(setting_row(
                        p,
                        "Sound theme",
                        "Choose the recording chime style",
                        segmented_pill(
                            "sound-theme",
                            p,
                            &[(SoundTheme::Marimba, "Marimba"), (SoundTheme::Pop, "Pop")],
                            settings.sound_theme,
                            move |v, _, _| {
                                ctrl_st.update_settings(|s| s.sound_theme = v);
                                crate::audio::play_feedback_sound(
                                    v,
                                    true,
                                    settings.audio_feedback_volume,
                                );
                            },
                        ),
                    ))
                    .child(divider(p))
                    .child(setting_row(
                        p,
                        "Mute system audio while recording",
                        "Temporarily mute macOS output via CoreAudio during dictation",
                        glass_switch(
                            "sw-mute-rec",
                            p,
                            settings.mute_while_recording,
                            move |_, _, _| {
                                ctrl_mute.update_settings(|s| {
                                    s.mute_while_recording = !s.mute_while_recording
                                });
                            },
                        ),
                    )),
            ),
    );

    // Liquid Glass Overlay & Appearance
    root = root.child(
        div()
            .flex()
            .flex_col()
            .child(section_label(p, "LIQUID GLASS & OVERLAY"))
            .child(
                glass_card(p)
                    .flex()
                    .flex_col()
                    .child(setting_row(
                        p,
                        "Recording overlay",
                        "Floating macOS Liquid Glass capsule with real-time live preview",
                        segmented_pill(
                            "ov-style",
                            p,
                            &[
                                (OverlayStyle::Live, "Live Preview"),
                                (OverlayStyle::Minimal, "Compact"),
                                (OverlayStyle::None, "Off"),
                            ],
                            settings.overlay_style,
                            move |v, _, _| ctrl_ov_style.update_settings(|s| s.overlay_style = v),
                        ),
                    ))
                    .child(divider(p))
                    .child(setting_row(
                        p,
                        "Overlay position",
                        "Anchor the floating pill at the top or bottom of your active display",
                        segmented_pill(
                            "ov-pos",
                            p,
                            &[
                                (OverlayPosition::Bottom, "Bottom"),
                                (OverlayPosition::Top, "Top"),
                            ],
                            settings.overlay_position,
                            move |v, _, _| ctrl_ov_pos.update_settings(|s| s.overlay_position = v),
                        ),
                    ))
                    .child(divider(p))
                    .child(setting_row(
                        p,
                        "Appearance",
                        "Adaptive macOS Liquid Glass tint",
                        segmented_pill(
                            "app-theme",
                            p,
                            &[
                                (Theme::System, "System"),
                                (Theme::Dark, "Dark"),
                                (Theme::Light, "Light"),
                            ],
                            settings.theme,
                            move |v, _, _| ctrl_theme.update_settings(|s| s.theme = v),
                        ),
                    )),
            ),
    );

    root
}
