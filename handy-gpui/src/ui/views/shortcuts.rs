//! Shortcuts screen: activation mode (Toggle / Push-to-Talk / Hold-or-Toggle),
//! hold threshold, and interactive global hotkey recorder.

use crate::controller::AppController;
use crate::i18n::{resolve_lang, t};
use crate::settings::ShortcutActivation;
use crate::ui::theme::{
    divider, glass_button, glass_card, section_label, segmented_pill, setting_row, GlassPalette,
};
use gpui::*;
use std::sync::Arc;

pub fn render_shortcuts(ctrl: &Arc<AppController>, p: &GlassPalette) -> Div {
    let settings = ctrl.settings.lock().unwrap().clone();
    let lang = resolve_lang(settings.ui_language);
    let recording_id = ctrl.recording_shortcut_id.lock().unwrap().clone();
    let ctrl_act = Arc::clone(ctrl);
    let ctrl_hold = Arc::clone(ctrl);

    let mut root = div().flex().flex_col().gap(px(18.0)).w_full();

    // Activation behavior
    let mut act_card = glass_card(p).flex().flex_col().child(setting_row(
        p,
        t(lang, "Shortcut activation", "Режим активации"),
        t(
            lang,
            "Choose how your dictation hotkey starts and stops recording",
            "Как горячая клавиша запускает и останавливает запись",
        ),
        segmented_pill(
            "sc-activation",
            p,
            &[
                (
                    ShortcutActivation::Toggle,
                    t(lang, "Toggle", "Переключатель"),
                ),
                (
                    ShortcutActivation::PushToTalk,
                    t(lang, "Push to Talk", "Удержание"),
                ),
                (
                    ShortcutActivation::HoldOrToggle,
                    t(lang, "Hold or Toggle", "Удерж./Клик"),
                ),
            ],
            settings.shortcut_activation,
            move |v, _, _| ctrl_act.update_settings(|s| s.shortcut_activation = v),
        ),
    ));

    if settings.shortcut_activation == ShortcutActivation::HoldOrToggle {
        act_card = act_card.child(divider(p)).child(setting_row(
            p,
            t(lang, "Hold threshold", "Порог удержания"),
            t(
                lang,
                "Presses longer than this stop on release; shorter taps lock recording on",
                "Дольше этого времени — запись до отпускания; короткое нажатие — переключатель",
            ),
            segmented_pill(
                "sc-hold-ms",
                p,
                &[
                    (200u64, "200ms"),
                    (300u64, "300ms"),
                    (450u64, "450ms"),
                    (600u64, "600ms"),
                ],
                settings.hold_threshold_ms,
                move |v, _, _| ctrl_hold.update_settings(|s| s.hold_threshold_ms = v),
            ),
        ));
    }

    root = root.child(
        div()
            .flex()
            .flex_col()
            .child(section_label(
                p,
                t(lang, "ACTIVATION MODE", "РЕЖИМ АКТИВАЦИИ"),
            ))
            .child(act_card),
    );

    // Hotkeys
    let order = ["transcribe", "transcribe_with_post_process", "cancel"];
    let mut keys_card = glass_card(p).flex().flex_col();

    for (idx, key_id) in order.iter().enumerate() {
        let Some(binding) = settings.bindings.get(*key_id) else {
            continue;
        };
        if idx > 0 {
            keys_card = keys_card.child(divider(p));
        }
        let is_rec = recording_id.as_deref() == Some(*key_id);
        let id_rec = key_id.to_string();
        let id_reset = key_id.to_string();
        let ctrl_rec = Arc::clone(ctrl);
        let ctrl_rst = Arc::clone(ctrl);

        let keycap = div()
            .px(px(12.0))
            .py(px(5.5))
            .rounded(px(9.0))
            .bg(if is_rec { p.danger_soft } else { p.input_bg })
            .border_1()
            .border_color(if is_rec { p.danger } else { p.border_rim })
            .text_size(px(12.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(if is_rec { p.danger } else { p.text_primary })
            .child(if is_rec {
                t(lang, "Press keys…", "Нажмите клавиши…").to_string()
            } else {
                format_hotkey_display(&binding.current_binding)
            });

        let (b_name, b_desc) = match *key_id {
            "transcribe" => (
                t(lang, "Transcribe", "Диктовка").to_string(),
                t(
                    lang,
                    "Start or stop voice dictation",
                    "Запустить или остановить голосовую диктовку",
                )
                .to_string(),
            ),
            "transcribe_with_post_process" => (
                t(
                    lang,
                    "Transcribe with Post-Processing",
                    "Диктовка с ИИ-обработкой",
                )
                .to_string(),
                t(
                    lang,
                    "Dictate and polish with AI",
                    "Надиктовать и обработать текст через LLM",
                )
                .to_string(),
            ),
            "cancel" => (
                t(lang, "Cancel", "Отмена").to_string(),
                t(
                    lang,
                    "Cancel active recording or transcription",
                    "Отменить текущую запись или расшифровку",
                )
                .to_string(),
            ),
            _ => (binding.name.clone(), binding.description.clone()),
        };

        keys_card = keys_card.child(setting_row(
            p,
            b_name,
            b_desc,
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(keycap)
                .child(glass_button(
                    ("sc-rec", idx),
                    p,
                    if is_rec {
                        t(lang, "Cancel", "Отмена")
                    } else {
                        t(lang, "Record", "Назначить")
                    },
                    is_rec,
                    move |_, _, _| {
                        if is_rec {
                            ctrl_rec.cancel_shortcut_capture();
                        } else {
                            ctrl_rec.start_shortcut_capture(id_rec.clone());
                        }
                    },
                ))
                .child(glass_button(
                    ("sc-reset", idx),
                    p,
                    t(lang, "Reset", "Сброс"),
                    false,
                    move |_, _, _| {
                        let id = id_reset.clone();
                        ctrl_rst.update_settings(|s| {
                            if let Some(b) = s.bindings.get_mut(&id) {
                                b.current_binding = b.default_binding.clone();
                            }
                        });
                    },
                )),
        ));
    }

    root = root.child(
        div()
            .flex()
            .flex_col()
            .child(section_label(
                p,
                t(lang, "GLOBAL HOTKEYS", "ГЛОБАЛЬНЫЕ КЛАВИШИ"),
            ))
            .child(keys_card),
    );

    root
}

fn format_hotkey_display(raw: &str) -> String {
    raw.split('+')
        .map(|part| {
            let trimmed = part.trim();
            match trimmed.to_ascii_lowercase().as_str() {
                "option" | "alt" => "⌥".to_string(),
                "command" | "cmd" | "super" | "meta" => "⌘".to_string(),
                "shift" => "⇧".to_string(),
                "control" | "ctrl" => "⌃".to_string(),
                "space" => "Space".to_string(),
                "escape" | "esc" => "Esc".to_string(),
                "return" | "enter" => "↩".to_string(),
                _ => trimmed.to_uppercase(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
