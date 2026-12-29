//! History view: search, saved filter, audio file transcription picker,
//! WAV playback, copy, star, re-transcribe, and delete.

use crate::controller::AppController;
use crate::i18n::{resolve_lang, t};
use crate::paste::copy_to_clipboard;
use crate::ui::input::GlassTextInput;
use crate::ui::theme::{badge, glass_button, glass_card, segmented_pill, GlassPalette};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryFilter {
    All,
    Saved,
}

pub fn render_history(
    ctrl: &Arc<AppController>,
    p: &GlassPalette,
    search_input: &Entity<GlassTextInput>,
    query: &str,
    filter: HistoryFilter,
    on_filter: impl Fn(HistoryFilter, &mut Window, &mut App) + 'static + Clone,
) -> Div {
    let lang = resolve_lang(ctrl.settings.lock().unwrap().ui_language);
    let entries = ctrl.history_entries.lock().unwrap().clone();
    let playing_id = ctrl.player.playing_id();
    let q = query.trim().to_lowercase();

    let filtered: Vec<_> = entries
        .into_iter()
        .filter(|e| {
            if filter == HistoryFilter::Saved && !e.saved {
                return false;
            }
            if q.is_empty() {
                return true;
            }
            e.display_text().to_lowercase().contains(&q)
                || e.transcription_text.to_lowercase().contains(&q)
                || e.title.to_lowercase().contains(&q)
        })
        .collect();

    let ctrl_file = Arc::clone(ctrl);
    let mut root = div().flex().flex_col().gap(px(14.0)).w_full();

    root = root.child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(div().flex_1().child(search_input.clone()))
            .child(segmented_pill(
                "hist-filter",
                p,
                &[
                    (HistoryFilter::All, t(lang, "All", "Все")),
                    (HistoryFilter::Saved, t(lang, "Saved", "Сохранённые")),
                ],
                filter,
                on_filter,
            ))
            .child(glass_button(
                "hist-transcribe-file",
                p,
                t(lang, "Transcribe File…", "Расшифровать файл…"),
                true,
                move |_, _, _| {
                    let c = Arc::clone(&ctrl_file);
                    std::thread::spawn(move || {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter(
                                "Audio",
                                &["wav", "mp3", "m4a", "flac", "ogg", "aac", "aiff"],
                            )
                            .pick_file()
                        {
                            c.transcribe_external_file(path);
                        }
                    });
                },
            )),
    );

    if filtered.is_empty() {
        root = root.child(
            glass_card(p)
                .p(px(28.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_primary)
                        .child(t(lang, "No transcriptions yet", "Пока нет записей")),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.text_secondary)
                        .child(t(
                            lang,
                            "Press your dictation hotkey or drop an audio file above to see entries here.",
                            "Нажмите клавишу диктовки или выберите аудиофайл выше — расшифровки появятся здесь.",
                        )),
                ),
        );
        return root;
    }

    for (idx, entry) in filtered.into_iter().enumerate() {
        let is_playing = playing_id == Some(entry.id);
        let has_audio = entry.audio_path().is_file();
        let text = entry.display_text().to_string();
        let time_str = entry.formatted_time();
        let entry_id = entry.id;
        let is_saved = entry.saved;
        let is_polished = entry.post_processed_text.is_some();
        let entry_lang = entry.language.clone();

        let ctrl_play = Arc::clone(ctrl);
        let audio_path = entry.audio_path();
        let ctrl_copy = Arc::clone(ctrl);
        let text_copy = text.clone();
        let ctrl_save = Arc::clone(ctrl);
        let ctrl_re = Arc::clone(ctrl);
        let entry_re = entry.clone();
        let ctrl_del = Arc::clone(ctrl);

        root = root.child(
            glass_card(p)
                .p(px(15.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.text_muted)
                                        .child(time_str),
                                )
                                .when_some(entry_lang, |d, l| {
                                    d.child(badge(p.pill_bg, p.text_secondary, l.to_uppercase()))
                                })
                                .when(is_polished, |d| {
                                    d.child(badge(
                                        p.accent_soft,
                                        p.accent_text,
                                        t(lang, "AI Polished", "Обработано ИИ"),
                                    ))
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .when(has_audio, |d| {
                                    d.child(glass_button(
                                        ("h-play", idx),
                                        p,
                                        if is_playing {
                                            t(lang, "Stop", "Стоп")
                                        } else {
                                            t(lang, "Play", "Слушать")
                                        },
                                        is_playing,
                                        move |_, _, _| {
                                            let c_done = Arc::clone(&ctrl_play);
                                            ctrl_play.player.toggle(
                                                entry_id,
                                                &audio_path,
                                                Arc::new(move || c_done.bump()),
                                            );
                                            ctrl_play.bump();
                                        },
                                    ))
                                })
                                .child(glass_button(
                                    ("h-copy", idx),
                                    p,
                                    t(lang, "Copy", "Копировать"),
                                    false,
                                    move |_, _, _| {
                                        let _ = copy_to_clipboard(&text_copy);
                                        ctrl_copy.notify(
                                            t(lang, "Copied to clipboard", "Скопировано в буфер"),
                                            false,
                                        );
                                    },
                                ))
                                .child(glass_button(
                                    ("h-save", idx),
                                    p,
                                    if is_saved {
                                        t(lang, "Saved ★", "Сохранено ★")
                                    } else {
                                        t(lang, "Save", "Сохранить")
                                    },
                                    is_saved,
                                    move |_, _, _| {
                                        let _ = ctrl_save.history.toggle_saved(entry_id);
                                        ctrl_save.refresh_history();
                                    },
                                ))
                                .when(has_audio, |d| {
                                    d.child(glass_button(
                                        ("h-re", idx),
                                        p,
                                        t(lang, "Re-run", "Повторить"),
                                        false,
                                        move |_, _, _| {
                                            ctrl_re.retranscribe_history_entry(entry_re.clone());
                                        },
                                    ))
                                })
                                .child(
                                    div()
                                        .id(("h-del", idx))
                                        .cursor_pointer()
                                        .px(px(8.0))
                                        .py(px(5.5))
                                        .rounded_full()
                                        .bg(p.pill_bg)
                                        .text_size(px(11.5))
                                        .text_color(p.text_muted)
                                        .hover(|s| s.bg(p.danger_soft).text_color(p.danger))
                                        .on_click(move |_, _, _| {
                                            let _ = ctrl_del.history.delete(entry_id);
                                            ctrl_del.refresh_history();
                                        })
                                        .child("×"),
                                ),
                        ),
                )
                .child(
                    div()
                        .text_size(px(13.5))
                        .text_color(p.text_primary)
                        .child(text),
                ),
        );
    }

    root
}
