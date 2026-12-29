//! Advanced settings: Paste method, clipboard handling, auto-submit, custom
//! words tag editor, text cleanup, compute accelerator, unload timeout, VAD,
//! history limit, system options, and About.

use crate::controller::AppController;
use crate::i18n::{resolve_lang, t};
use crate::macos_glass;
use crate::settings::{
    app_data_dir, AutoSubmitKey, ChineseScript, ClipboardHandling, ModelUnloadTimeout, PasteMethod,
    TranscribeAccelerator,
};
use crate::ui::input::GlassTextInput;
use crate::ui::theme::{
    divider, glass_button, glass_card, glass_switch, section_label, segmented_pill, setting_row,
    GlassPalette,
};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::sync::Arc;

pub fn render_advanced(
    ctrl: &Arc<AppController>,
    p: &GlassPalette,
    custom_word_input: &Entity<GlassTextInput>,
    on_add_word: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let settings = ctrl.settings.lock().unwrap().clone();
    let lang = resolve_lang(settings.ui_language);
    let mut root = div().flex().flex_col().gap(px(18.0)).w_full();

    // Paste & Clipboard
    let ctrl_pm = Arc::clone(ctrl);
    let ctrl_cb = Arc::clone(ctrl);
    let ctrl_as = Arc::clone(ctrl);
    let ctrl_ask = Arc::clone(ctrl);
    let ctrl_sp = Arc::clone(ctrl);

    let mut paste_card = glass_card(p)
        .flex()
        .flex_col()
        .child(setting_row(
            p,
            t(lang, "Paste method", "Способ вставки"),
            t(
                lang,
                "How Handy inserts transcribed text into your active app",
                "Как Handy вставляет распознанный текст в активное окно",
            ),
            segmented_pill(
                "adv-paste",
                p,
                &[
                    (PasteMethod::CtrlV, "Cmd+V"),
                    (PasteMethod::Direct, t(lang, "Direct", "Прямой ввод")),
                    (PasteMethod::None, t(lang, "Clipboard Only", "Только буфер")),
                ],
                settings.paste_method,
                move |v, _, _| ctrl_pm.update_settings(|s| s.paste_method = v),
            ),
        ))
        .child(divider(p))
        .child(setting_row(
            p,
            t(lang, "Clipboard handling", "Буфер обмена"),
            t(
                lang,
                "Restore your previous clipboard contents after pasting",
                "Восстанавливать прежний буфер обмена после вставки текста",
            ),
            segmented_pill(
                "adv-clip",
                p,
                &[
                    (
                        ClipboardHandling::DontModify,
                        t(lang, "Restore", "Восстановить"),
                    ),
                    (
                        ClipboardHandling::CopyToClipboard,
                        t(lang, "Keep", "Оставить"),
                    ),
                ],
                settings.clipboard_handling,
                move |v, _, _| ctrl_cb.update_settings(|s| s.clipboard_handling = v),
            ),
        ))
        .child(divider(p))
        .child(setting_row(
            p,
            t(
                lang,
                "Auto-submit after paste",
                "Автоотправка после вставки",
            ),
            t(
                lang,
                "Automatically press Enter after inserting the transcript",
                "Автоматически нажимать Enter после вставки текста",
            ),
            glass_switch("adv-autosubmit", p, settings.auto_submit, move |_, _, _| {
                ctrl_as.update_settings(|s| s.auto_submit = !s.auto_submit);
            }),
        ));

    if settings.auto_submit {
        paste_card = paste_card.child(divider(p)).child(setting_row(
            p,
            t(lang, "Submit key", "Клавиша отправки"),
            t(
                lang,
                "Key combination sent after pasting",
                "Комбинация клавиш после вставки",
            ),
            segmented_pill(
                "adv-subkey",
                p,
                &[
                    (AutoSubmitKey::Enter, "Enter"),
                    (AutoSubmitKey::CmdEnter, "⌘ Enter"),
                    (AutoSubmitKey::CtrlEnter, "⌃ Enter"),
                ],
                settings.auto_submit_key,
                move |v, _, _| ctrl_ask.update_settings(|s| s.auto_submit_key = v),
            ),
        ));
    }

    paste_card = paste_card.child(divider(p)).child(setting_row(
        p,
        t(lang, "Append trailing space", "Пробел в конце"),
        t(
            lang,
            "Add a space at the end so consecutive dictations separate cleanly",
            "Добавлять пробел в конце, чтобы фразы не склеивались",
        ),
        glass_switch(
            "adv-space",
            p,
            settings.append_trailing_space,
            move |_, _, _| {
                ctrl_sp.update_settings(|s| s.append_trailing_space = !s.append_trailing_space);
            },
        ),
    ));

    root = root.child(
        div()
            .flex()
            .flex_col()
            .child(section_label(
                p,
                t(lang, "OUTPUT & PASTE", "ВЫВОД И ВСТАВКА"),
            ))
            .child(paste_card),
    );

    // Custom Words & Text Processing
    let mut word_tags = div().flex().flex_wrap().gap(px(6.0));
    for (idx, word) in settings.custom_words.iter().enumerate() {
        let w_owned = word.clone();
        let ctrl_rm = Arc::clone(ctrl);
        word_tags = word_tags.child(
            div()
                .id(("cw-tag", idx))
                .cursor_pointer()
                .px(px(10.0))
                .py(px(4.0))
                .rounded_full()
                .bg(p.accent_soft)
                .border_1()
                .border_color(p.border_active)
                .text_size(px(12.0))
                .text_color(p.accent_text)
                .hover(|s| s.bg(p.danger_soft).text_color(p.danger))
                .on_click(move |_, _, _| {
                    let target = w_owned.clone();
                    ctrl_rm.update_settings(|s| s.custom_words.retain(|w| w != &target));
                })
                .child(format!("{word}  ×")),
        );
    }

    let ctrl_fill = Arc::clone(ctrl);
    let ctrl_zh = Arc::clone(ctrl);
    let ctrl_tr = Arc::clone(ctrl);

    root = root.child(
        div()
            .flex()
            .flex_col()
            .child(section_label(
                p,
                t(lang, "TEXT & VOCABULARY", "ТЕКСТ И СЛОВАРЬ"),
            ))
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
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.text_primary)
                                            .child(t(
                                                lang,
                                                "Custom words (beam-search boosting)",
                                                "Словарь терминов (подсказки модели)",
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(p.text_secondary)
                                            .child(t(
                                                lang,
                                                "Names, jargon, or brands. Passed natively to TinyASR context biasing & fuzzy correction.",
                                                "Имена, бренды и термины. Передаются напрямую в TinyASR и нечёткую коррекцию.",
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(div().flex_1().child(custom_word_input.clone()))
                                    .child(glass_button(
                                        "cw-add",
                                        p,
                                        t(lang, "Add", "Добавить"),
                                        true,
                                        on_add_word,
                                    )),
                            )
                            .when(!settings.custom_words.is_empty(), |d| d.child(word_tags)),
                    )
                    .child(divider(p))
                    .child(setting_row(
                        p,
                        t(lang, "Remove filler words", "Удалять слова-паразиты"),
                        t(
                            lang,
                            "Strip hesitation sounds like um, uh, hmm",
                            "Вырезать междометия вроде um, uh, hmm",
                        ),
                        glass_switch(
                            "adv-fillers",
                            p,
                            settings.filler_word_removal_enabled,
                            move |_, _, _| {
                                ctrl_fill.update_settings(|s| {
                                    s.filler_word_removal_enabled = !s.filler_word_removal_enabled
                                });
                            },
                        ),
                    ))
                    .child(divider(p))
                    .child(setting_row(
                        p,
                        t(lang, "Chinese script", "Китайская письменность"),
                        t(
                            lang,
                            "Convert Mandarin output between Simplified and Traditional",
                            "Преобразование между упрощённым и традиционным письмом",
                        ),
                        segmented_pill(
                            "adv-zh",
                            p,
                            &[
                                (ChineseScript::Auto, t(lang, "Auto", "Авто")),
                                (ChineseScript::Simplified, t(lang, "Simplified", "Упрощ.")),
                                (ChineseScript::Traditional, t(lang, "Traditional", "Традиц.")),
                            ],
                            settings.chinese_script,
                            move |v, _, _| ctrl_zh.update_settings(|s| s.chinese_script = v),
                        ),
                    ))
                    .child(divider(p))
                    .child(setting_row(
                        p,
                        t(lang, "Translate to English", "Переводить на английский"),
                        t(
                            lang,
                            "For Whisper/Canary models that support speech translation",
                            "Для моделей Whisper/Canary с поддержкой перевода речи",
                        ),
                        glass_switch(
                            "adv-translate",
                            p,
                            settings.translate_to_english,
                            move |_, _, _| {
                                ctrl_tr.update_settings(|s| {
                                    s.translate_to_english = !s.translate_to_english
                                });
                            },
                        ),
                    )),
            ),
    );

    // Engine & System
    let ctrl_acc = Arc::clone(ctrl);
    let ctrl_unload = Arc::clone(ctrl);
    let ctrl_hist = Arc::clone(ctrl);
    let ctrl_hidden = Arc::clone(ctrl);
    let ctrl_tray = Arc::clone(ctrl);

    root = root.child(
        div()
            .flex()
            .flex_col()
            .child(section_label(
                p,
                t(lang, "ENGINE & SYSTEM", "ДВИЖОК И СИСТЕМА"),
            ))
            .child(
                glass_card(p)
                    .flex()
                    .flex_col()
                    .child(setting_row(
                        p,
                        t(lang, "Compute accelerator", "Ускоритель вычислений"),
                        t(
                            lang,
                            "TinyASR always uses ultra-fast INT4 CPU SIMD; applies to transcribe.cpp models",
                            "TinyASR всегда работает на быстром INT4 CPU SIMD; настройка для моделей transcribe.cpp",
                        ),
                        segmented_pill(
                            "adv-accel",
                            p,
                            &[
                                (TranscribeAccelerator::Auto, t(lang, "Auto", "Авто")),
                                (TranscribeAccelerator::Gpu, "Metal GPU"),
                                (TranscribeAccelerator::Cpu, "CPU"),
                            ],
                            settings.transcribe_accelerator,
                            move |v, _, _| {
                                ctrl_acc.update_settings(|s| s.transcribe_accelerator = v);
                                let sel =
                                    ctrl_acc.settings.lock().unwrap().selected_model.clone();
                                if !sel.is_empty() {
                                    ctrl_acc.load_model_async(sel);
                                }
                            },
                        ),
                    ))
                    .child(divider(p))
                    .child(setting_row(
                        p,
                        t(lang, "Unload idle model", "Выгружать модель в простое"),
                        t(
                            lang,
                            "Automatically free RAM after inactivity",
                            "Автоматически освобождать память после бездействия",
                        ),
                        segmented_pill(
                            "adv-unload",
                            p,
                            &[
                                (ModelUnloadTimeout::Never, t(lang, "Never", "Никогда")),
                                (ModelUnloadTimeout::Immediately, t(lang, "Instant", "Сразу")),
                                (ModelUnloadTimeout::Min5, t(lang, "5m", "5м")),
                                (ModelUnloadTimeout::Min15, t(lang, "15m", "15м")),
                                (ModelUnloadTimeout::Hour1, t(lang, "1h", "1ч")),
                            ],
                            settings.model_unload_timeout,
                            move |v, _, _| {
                                ctrl_unload.update_settings(|s| s.model_unload_timeout = v)
                            },
                        ),
                    ))
                    .child(divider(p))
                    .child(setting_row(
                        p,
                        t(lang, "History limit", "Лимит истории"),
                        t(
                            lang,
                            "Maximum unsaved transcriptions kept on disk",
                            "Максимум несохранённых записей на диске",
                        ),
                        segmented_pill(
                            "adv-hist-limit",
                            p,
                            &[
                                (25usize, "25"),
                                (50usize, "50"),
                                (200usize, "200"),
                                (0usize, t(lang, "All", "Все")),
                            ],
                            settings.history_limit,
                            move |v, _, _| ctrl_hist.update_settings(|s| s.history_limit = v),
                        ),
                    ))
                    .child(divider(p))
                    .child(setting_row(
                        p,
                        t(lang, "Start hidden in menu bar", "Запускать свёрнутым в трей"),
                        t(
                            lang,
                            "Launch directly into the macOS menu bar without opening this window",
                            "Запускаться в строке меню macOS без открытия главного окна",
                        ),
                        glass_switch(
                            "adv-start-hidden",
                            p,
                            settings.start_hidden,
                            move |_, _, _| {
                                ctrl_hidden.update_settings(|s| s.start_hidden = !s.start_hidden);
                            },
                        ),
                    ))
                    .child(divider(p))
                    .child(setting_row(
                        p,
                        t(lang, "Show menu bar icon", "Иконка в строке меню"),
                        t(
                            lang,
                            "Keep Handy accessible from the macOS menu bar",
                            "Показывать Handy в верхней строке меню macOS",
                        ),
                        glass_switch("adv-tray", p, settings.show_tray_icon, move |_, _, _| {
                            ctrl_tray.update_settings(|s| s.show_tray_icon = !s.show_tray_icon);
                        }),
                    ))
                    .child(divider(p))
                    .child(setting_row(
                        p,
                        t(lang, "App data folder", "Папка данных"),
                        app_data_dir().display().to_string(),
                        glass_button(
                            "adv-open-data",
                            p,
                            t(lang, "Open in Finder", "Открыть в Finder"),
                            false,
                            |_, _, _| {
                                let _ = open::that(app_data_dir());
                            },
                        ),
                    )),
            ),
    );

    // About card
    root = root.child(
        glass_card(p)
            .px(px(18.0))
            .py(px(14.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(14.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.5))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text_primary)
                            .child(format!("Handy GPUI v{}", env!("CARGO_PKG_VERSION"))),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(p.text_secondary)
                            .child(
                            "macOS Metal GPUI + Liquid Glass · TinyASR INT4 (38) + transcribe.cpp",
                        ),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(glass_button(
                        "about-mic-perm",
                        p,
                        t(lang, "Mic Privacy", "Микрофон"),
                        false,
                        |_, _, _| {
                            macos_glass::open_microphone_settings();
                        },
                    ))
                    .child(glass_button(
                        "about-ax-perm",
                        p,
                        t(lang, "Accessibility", "Унив. доступ"),
                        false,
                        |_, _, _| {
                            macos_glass::open_accessibility_settings();
                        },
                    )),
            ),
    );

    root
}
