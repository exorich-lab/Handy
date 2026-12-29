//! AI Post-Processing settings: enable toggle, provider selection, API key,
//! model & base URL inputs, and prompt library editor.

use crate::controller::AppController;
use crate::i18n::{resolve_lang, t};
use crate::settings::LLMPrompt;
use crate::ui::input::GlassTextInput;
use crate::ui::theme::{
    divider, glass_button, glass_card, glass_switch, section_label, setting_row, GlassPalette,
};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::sync::Arc;

#[allow(clippy::too_many_arguments)]
pub fn render_post_process(
    ctrl: &Arc<AppController>,
    p: &GlassPalette,
    api_key_input: &Entity<GlassTextInput>,
    model_input: &Entity<GlassTextInput>,
    base_url_input: &Entity<GlassTextInput>,
    prompt_name_input: &Entity<GlassTextInput>,
    prompt_body_input: &Entity<GlassTextInput>,
    on_provider_switched: impl Fn(String, &mut Window, &mut App) + 'static + Clone,
    on_prompt_switched: impl Fn(String, &mut Window, &mut App) + 'static + Clone,
) -> Div {
    let settings = ctrl.settings.lock().unwrap().clone();
    let lang = resolve_lang(settings.ui_language);
    let active_provider = settings.active_provider().cloned();
    let active_prompt = settings.active_prompt().cloned();
    let ctrl_en = Arc::clone(ctrl);

    let mut root = div().flex().flex_col().gap(px(18.0)).w_full();

    // Master Enable Toggle
    root = root.child(
        glass_card(p).child(setting_row(
            p,
            t(lang, "AI Post-Processing", "ИИ-обработка текста"),
            t(
                lang,
                "Automatically polish transcripts with an LLM (or trigger on demand with Option+Shift+Space)",
                "Автоматически улучшать расшифровку через LLM (или по горячей клавише Option+Shift+Space)",
            ),
            glass_switch("sw-pp-enabled", p, settings.post_process_enabled, move |_, _, _| {
                ctrl_en.update_settings(|s| s.post_process_enabled = !s.post_process_enabled);
            }),
        )),
    );

    // Provider Selection + Credentials
    let mut provider_pills = div().flex().flex_wrap().gap(px(6.0));
    for (idx, prov) in settings.post_process_providers.iter().enumerate() {
        let active = active_provider.as_ref().is_some_and(|a| a.id == prov.id);
        let id = prov.id.clone();
        let cb = on_provider_switched.clone();
        provider_pills = provider_pills.child(
            div()
                .id(("pp-prov", idx))
                .cursor_pointer()
                .px(px(11.0))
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
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if active {
                    p.text_primary
                } else {
                    p.text_secondary
                })
                .on_click(move |_, w, cx| cb(id.clone(), w, cx))
                .child(prov.label.clone()),
        );
    }

    let allow_url_edit = active_provider
        .as_ref()
        .is_some_and(|a| a.allow_base_url_edit);

    let mut api_card = glass_card(p)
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
                        .child(t(lang, "Provider", "Провайдер")),
                )
                .child(provider_pills),
        )
        .child(divider(p))
        .child(
            div()
                .px(px(16.0))
                .py(px(12.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(5.0))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.text_secondary)
                                        .child(t(lang, "API Key", "API-ключ")),
                                )
                                .child(api_key_input.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(5.0))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.text_secondary)
                                        .child(t(lang, "Model", "Модель")),
                                )
                                .child(model_input.clone()),
                        ),
                ),
        );

    if allow_url_edit {
        api_card = api_card.child(divider(p)).child(
            div()
                .px(px(16.0))
                .py(px(12.0))
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_secondary)
                        .child("Base URL"),
                )
                .child(base_url_input.clone()),
        );
    }

    root = root.child(
        div()
            .flex()
            .flex_col()
            .child(section_label(
                p,
                t(lang, "PROVIDER & MODEL", "ПРОВАЙДЕР И МОДЕЛЬ"),
            ))
            .child(api_card),
    );

    // Prompts Library
    let mut prompt_pills = div().flex().flex_wrap().items_center().gap(px(6.0));
    for (idx, pr) in settings.post_process_prompts.iter().enumerate() {
        let active = active_prompt.as_ref().is_some_and(|a| a.id == pr.id);
        let pid = pr.id.clone();
        let cb = on_prompt_switched.clone();
        prompt_pills = prompt_pills.child(
            div()
                .id(("pp-prompt", idx))
                .cursor_pointer()
                .px(px(11.0))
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
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if active {
                    p.text_primary
                } else {
                    p.text_secondary
                })
                .on_click(move |_, w, cx| cb(pid.clone(), w, cx))
                .child(pr.name.clone()),
        );
    }
    let ctrl_add = Arc::clone(ctrl);
    let cb_new = on_prompt_switched.clone();
    prompt_pills = prompt_pills.child(glass_button(
        "pp-add-prompt",
        p,
        t(lang, "+ New Prompt", "+ Новый промпт"),
        false,
        move |_, w, cx| {
            let id = format!("prompt_{}", chrono::Utc::now().timestamp_millis());
            ctrl_add.update_settings(|s| {
                s.post_process_prompts.push(LLMPrompt {
                    id: id.clone(),
                    name: t(lang, "Custom Prompt", "Свой промпт").into(),
                    prompt: "Improve this transcript:\n\n${output}".into(),
                });
                s.post_process_selected_prompt_id = Some(id.clone());
            });
            cb_new(id, w, cx);
        },
    ));

    let can_delete = settings.post_process_prompts.len() > 1;
    let ctrl_del = Arc::clone(ctrl);
    let del_id = active_prompt.as_ref().map(|a| a.id.clone());
    let cb_after_del = on_prompt_switched;

    root = root.child(
        div()
            .flex()
            .flex_col()
            .child(section_label(p, t(lang, "PROMPTS", "ПРОМПТЫ")))
            .child(
                glass_card(p)
                    .p(px(16.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(prompt_pills)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(div().flex_1().child(prompt_name_input.clone()))
                            .when(can_delete, |d| {
                                d.child(glass_button(
                                    "pp-del-prompt",
                                    p,
                                    t(lang, "Delete Prompt", "Удалить промпт"),
                                    false,
                                    move |_, w, cx| {
                                        if let Some(id) = del_id.clone() {
                                            let mut next_id = String::new();
                                            ctrl_del.update_settings(|s| {
                                                s.post_process_prompts.retain(|x| x.id != id);
                                                if let Some(first) = s.post_process_prompts.first()
                                                {
                                                    next_id = first.id.clone();
                                                    s.post_process_selected_prompt_id =
                                                        Some(next_id.clone());
                                                }
                                            });
                                            if !next_id.is_empty() {
                                                cb_after_del(next_id, w, cx);
                                            }
                                        }
                                    },
                                ))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .child(div().text_size(px(11.5)).text_color(p.text_muted).child(t(
                                lang,
                                "Use ${output} where the transcript should be inserted.",
                                "Используйте ${output} в месте подстановки расшифровки.",
                            )))
                            .child(prompt_body_input.clone()),
                    ),
            ),
    );

    root
}
