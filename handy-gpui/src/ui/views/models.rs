//! Models Catalog & Manager: live search, filter chips (All / TinyASR /
//! Installed / Streaming), per-language A+/A/B grades, speed bars, size,
//! Liquid Glass download progress bars, 1-click activate, and delete.

use crate::catalog::{self, language_display_name, CatalogEntry};
use crate::controller::{AppController, ModelLoadStatus};
use crate::i18n::{resolve_lang, t, UiLang};
use crate::models::DownloadState;
use crate::ui::input::GlassTextInput;
use crate::ui::theme::{
    badge, glass_button, glass_card, section_label, segmented_pill, speed_bars, GlassPalette,
};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelFilter {
    All,
    TinyAsr,
    Installed,
    Streaming,
}

pub fn render_models(
    ctrl: &Arc<AppController>,
    p: &GlassPalette,
    search_input: &Entity<GlassTextInput>,
    query: &str,
    filter: ModelFilter,
    on_filter: impl Fn(ModelFilter, &mut Window, &mut App) + 'static + Clone,
) -> Div {
    let settings = ctrl.settings.lock().unwrap().clone();
    let lang = resolve_lang(settings.ui_language);
    let downloaded = ctrl.downloaded_ids.lock().unwrap().clone();
    let downloads = ctrl.downloads.lock().unwrap().clone();
    let model_status = ctrl.model_status.lock().unwrap().clone();
    let spoken = settings.spoken_languages.clone();
    let q = query.trim().to_lowercase();

    let matches = |m: &CatalogEntry| -> bool {
        match filter {
            ModelFilter::All => {}
            ModelFilter::TinyAsr if !m.is_tinyasr => return false,
            ModelFilter::Installed if !downloaded.contains(&m.id) => return false,
            ModelFilter::Streaming if !m.supports_streaming => return false,
            _ => {}
        }
        if q.is_empty() {
            return true;
        }
        m.name.to_lowercase().contains(&q)
            || m.description.to_lowercase().contains(&q)
            || m.family.to_lowercase().contains(&q)
            || m.languages.iter().any(|l| {
                l.to_lowercase().contains(&q)
                    || language_display_name(l).to_lowercase().contains(&q)
            })
    };

    let mut installed_list: Vec<&'static CatalogEntry> = Vec::new();
    let mut fits_list: Vec<&'static CatalogEntry> = Vec::new();
    let mut other_list: Vec<&'static CatalogEntry> = Vec::new();

    for m in catalog::ALL_MODELS.iter() {
        if !matches(m) {
            continue;
        }
        if !m.curated && !downloaded.contains(&m.id) && q.is_empty() {
            continue;
        }
        if downloaded.contains(&m.id) {
            installed_list.push(m);
        } else if !spoken.is_empty() && spoken.iter().all(|l| m.supports_language(l)) {
            fits_list.push(m);
        } else {
            other_list.push(m);
        }
    }

    // Sort installed: active first, then TinyASR, then name.
    installed_list.sort_by(|a, b| {
        (b.id == settings.selected_model)
            .cmp(&(a.id == settings.selected_model))
            .then(b.is_tinyasr.cmp(&a.is_tinyasr))
            .then(a.name.cmp(&b.name))
    });
    // Sort fits: lowest error across spoken languages first.
    fits_list.sort_by(|a, b| {
        let ea = a.error_for_languages(&spoken).unwrap_or(99.0);
        let eb = b.error_for_languages(&spoken).unwrap_or(99.0);
        ea.total_cmp(&eb).then(a.size_bytes.cmp(&b.size_bytes))
    });
    // Sort other: most matching spoken languages first, then TinyASR, then name.
    other_list.sort_by(|a, b| {
        let ma = spoken.iter().filter(|l| a.supports_language(l)).count();
        let mb = spoken.iter().filter(|l| b.supports_language(l)).count();
        mb.cmp(&ma)
            .then(b.is_tinyasr.cmp(&a.is_tinyasr))
            .then(a.name.cmp(&b.name))
    });

    let ctrl_rescan = Arc::clone(ctrl);
    let mut root = div().flex().flex_col().gap(px(16.0)).w_full();

    // Header + Search + Filters
    root = root.child(
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(div().flex_1().child(search_input.clone()))
                    .child(glass_button(
                        "models-rescan",
                        p,
                        t(lang, "Rescan", "Обновить"),
                        false,
                        move |_, _, _| {
                            ctrl_rescan.rescan_models();
                            ctrl_rescan.notify(
                                t(lang, "Rescanned local models", "Локальные модели обновлены"),
                                false,
                            );
                        },
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(segmented_pill(
                        "model-filter",
                        p,
                        &[
                            (ModelFilter::All, t(lang, "All", "Все")),
                            (ModelFilter::TinyAsr, "TinyASR (38)"),
                            (ModelFilter::Installed, t(lang, "Installed", "Установлены")),
                            (ModelFilter::Streaming, t(lang, "Live Stream", "Поток")),
                        ],
                        filter,
                        on_filter,
                    ))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(p.text_muted)
                            .child(format!(
                                "{}: {}",
                                t(lang, "Graded for", "Оценка для"),
                                spoken
                                    .iter()
                                    .take(3)
                                    .map(|l| l.to_uppercase())
                                    .collect::<Vec<_>>()
                                    .join(" · ")
                            )),
                    ),
            ),
    );

    let render_section =
        |title: &str, items: &[&'static CatalogEntry], key_prefix: &'static str| {
            let mut container = div().flex().flex_col().gap(px(8.0));
            container = container.child(section_label(p, title.to_string()));
            for (idx, &entry) in items.iter().enumerate() {
                let is_active = settings.selected_model == entry.id;
                let is_installed = downloaded.contains(&entry.id);
                let dl = downloads.get(&entry.id).cloned();
                let is_loading =
                    matches!(&model_status, ModelLoadStatus::Loading(id) if id == &entry.id);
                container = container.child(render_model_row(
                    ctrl,
                    p,
                    lang,
                    entry,
                    &spoken,
                    is_active,
                    is_installed,
                    is_loading,
                    dl,
                    key_prefix,
                    idx,
                ));
            }
            container
        };

    if !installed_list.is_empty() {
        root = root.child(render_section(
            t(lang, "INSTALLED", "УСТАНОВЛЕННЫЕ"),
            &installed_list,
            "inst",
        ));
    }
    if !fits_list.is_empty() {
        root = root.child(render_section(
            t(
                lang,
                "RECOMMENDED FOR YOUR LANGUAGES",
                "РЕКОМЕНДУЕМЫЕ ДЛЯ ВАШИХ ЯЗЫКОВ",
            ),
            &fits_list,
            "fits",
        ));
    }
    if !other_list.is_empty() {
        let shown: Vec<&'static CatalogEntry> = other_list.into_iter().take(48).collect();
        root = root.child(render_section(
            t(lang, "MORE MODELS", "ДРУГИЕ МОДЕЛИ"),
            &shown,
            "more",
        ));
    }
    if installed_list.is_empty() && fits_list.is_empty() {
        root = root.child(
            glass_card(p)
                .p(px(20.0))
                .text_size(px(13.0))
                .text_color(p.text_secondary)
                .child(t(
                    lang,
                    "No models match your search. Try searching by language name (e.g. Russian, English, TinyASR).",
                    "Ничего не найдено. Попробуйте искать по языку (например, Русский, English, TinyASR).",
                )),
        );
    }

    root
}

#[allow(clippy::too_many_arguments)]
fn render_model_row(
    ctrl: &Arc<AppController>,
    p: &GlassPalette,
    lang: UiLang,
    entry: &'static CatalogEntry,
    spoken: &[String],
    is_active: bool,
    is_installed: bool,
    is_loading: bool,
    download: Option<DownloadState>,
    prefix: &'static str,
    idx: usize,
) -> Div {
    let mut grades = div().flex().items_center().gap(px(4.0));
    for lang in spoken.iter().take(3) {
        let (letter, kind) = entry.grade_for(lang);
        let (bg, fg) = p.grade_colors(kind);
        grades = grades.child(
            div()
                .px(px(6.5))
                .py(px(2.5))
                .rounded(px(7.0))
                .bg(bg)
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .child(format!("{} {}", lang.to_uppercase(), letter)),
        );
    }

    let action_area = if download.is_some() {
        let ctrl_c = Arc::clone(ctrl);
        let id = entry.id.clone();
        glass_button(
            (prefix, idx * 4 + 3),
            p,
            t(lang, "Cancel", "Отмена"),
            false,
            move |_, _, _| {
                ctrl_c.cancel_download(&id);
            },
        )
        .into_any_element()
    } else if is_installed {
        let ctrl_use = Arc::clone(ctrl);
        let ctrl_del = Arc::clone(ctrl);
        let id = entry.id.clone();
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(if is_active {
                badge(
                    p.accent_soft,
                    p.accent_text,
                    if is_loading {
                        t(lang, "Loading…", "Загрузка…")
                    } else {
                        t(lang, "Active", "Активна")
                    },
                )
                .into_any_element()
            } else {
                glass_button(
                    (prefix, idx * 4 + 1),
                    p,
                    t(lang, "Use", "Выбрать"),
                    true,
                    move |_, _, _| {
                        ctrl_use.select_and_load_model(id.clone());
                    },
                )
                .into_any_element()
            })
            .child(
                div()
                    .id((prefix, idx * 4 + 2))
                    .cursor_pointer()
                    .px(px(9.0))
                    .py(px(5.5))
                    .rounded_full()
                    .bg(p.pill_bg)
                    .border_1()
                    .border_color(p.border_subtle)
                    .text_size(px(11.5))
                    .text_color(p.text_muted)
                    .hover(|s| s.bg(p.danger_soft).text_color(p.danger))
                    .on_click(move |_, _, _| ctrl_del.delete_model(entry))
                    .child(t(lang, "Delete", "Удалить")),
            )
            .into_any_element()
    } else {
        let ctrl_dl = Arc::clone(ctrl);
        glass_button(
            (prefix, idx * 4),
            p,
            format!(
                "{} · {} MB",
                t(lang, "Download", "Скачать"),
                entry.size_mb()
            ),
            entry.is_tinyasr,
            move |_, _, _| ctrl_dl.download_model(entry),
        )
        .into_any_element()
    };

    let mut card = glass_card(p)
        .px(px(15.0))
        .py(px(12.0))
        .when(is_active, |d| {
            d.bg(p.card_active_bg).border_color(p.border_active)
        })
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.text_primary)
                                        .child(entry.name.clone()),
                                )
                                .when(entry.is_tinyasr, |d| {
                                    d.child(badge(p.accent_soft, p.accent_text, "TinyASR"))
                                })
                                .when(entry.supports_streaming, |d| {
                                    d.child(badge(p.success_soft, p.success, "Stream"))
                                })
                                .when(entry.supports_language_detection, |d| {
                                    d.child(badge(p.pill_bg, p.text_secondary, "Auto LID"))
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(p.text_secondary)
                                .truncate()
                                .child(entry.description.clone()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .flex_shrink_0()
                        .child(grades)
                        .child(speed_bars(p, entry.speed_bars()))
                        .child(
                            div()
                                .w(px(54.0))
                                .text_right()
                                .text_size(px(11.5))
                                .text_color(p.text_muted)
                                .child(format!("{} MB", entry.size_mb())),
                        )
                        .child(action_area),
                ),
        );

    if let Some(dl) = download {
        let pct = (dl.fraction() * 100.0).round() as u32;
        let speed_mb = dl.speed_bps / (1024.0 * 1024.0);
        let meta = if speed_mb >= 0.1 {
            format!("{} · {pct}% · {:.1} MB/s", dl.stage, speed_mb)
        } else {
            format!("{} · {pct}%", dl.stage)
        };
        card = card.child(
            div()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(
                    div()
                        .h(px(6.0))
                        .w_full()
                        .rounded_full()
                        .bg(p.input_bg)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(relative(dl.fraction()))
                                .rounded_full()
                                .bg(p.accent),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(p.text_muted)
                        .child(meta),
                ),
        );
    }

    card
}
