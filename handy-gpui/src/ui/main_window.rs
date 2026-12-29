//! Main Liquid Glass application window: frosted translucent sidebar, smooth
//! Metal-rendered views, floating toast banner, and live dictation footer.

use crate::controller::{AppController, ModelLoadStatus};
use crate::i18n::{resolve_lang, t, UiLang};
use crate::macos_glass;
use crate::settings::Theme;
use crate::tray::{TrayAction, TrayController, TrayStatus};
use crate::ui::input::GlassTextInput;
use crate::ui::theme::{glass_card, handy_logo_mark, keycap_row, segmented_pill, GlassPalette};
use crate::ui::views::advanced::render_advanced;
use crate::ui::views::general::render_general;
use crate::ui::views::history::{render_history, HistoryFilter};
use crate::ui::views::models::{render_models, ModelFilter};
use crate::ui::views::post_process::render_post_process;
use crate::ui::views::shortcuts::render_shortcuts;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavTab {
    General,
    Models,
    History,
    PostProcessing,
    Shortcuts,
    Advanced,
}

impl NavTab {
    const ALL: &'static [Self] = &[
        Self::General,
        Self::Models,
        Self::History,
        Self::PostProcessing,
        Self::Shortcuts,
        Self::Advanced,
    ];

    fn nav_label(self, lang: UiLang) -> &'static str {
        match self {
            Self::General => t(lang, "General", "Общие"),
            Self::Models => t(lang, "Models", "Модели"),
            Self::History => t(lang, "History", "История"),
            Self::PostProcessing => t(lang, "AI Polish", "ИИ-обработка"),
            Self::Shortcuts => t(lang, "Shortcuts", "Клавиши"),
            Self::Advanced => t(lang, "Advanced", "Дополнительно"),
        }
    }

    fn title(self, lang: UiLang) -> &'static str {
        match self {
            Self::General => t(lang, "General", "Общие"),
            Self::Models => t(lang, "Models", "Модели"),
            Self::History => t(lang, "History", "История"),
            Self::PostProcessing => t(lang, "AI Post-Processing", "ИИ-обработка текста"),
            Self::Shortcuts => t(lang, "Shortcuts", "Горячие клавиши"),
            Self::Advanced => t(lang, "Advanced", "Дополнительно"),
        }
    }

    fn subtitle(self, lang: UiLang) -> &'static str {
        match self {
            Self::General => t(
                lang,
                "Dictation, languages & audio",
                "Диктовка, языки и звук",
            ),
            Self::Models => t(
                lang,
                "TinyASR INT4 & Whisper / Parakeet",
                "TinyASR INT4, Whisper и Parakeet",
            ),
            Self::History => t(
                lang,
                "Recordings, playback & files",
                "Записи, воспроизведение и файлы",
            ),
            Self::PostProcessing => t(
                lang,
                "LLM cleanup & prompts",
                "Редактура через LLM и промпты",
            ),
            Self::Shortcuts => t(lang, "Global hotkeys & modes", "Глобальные хоткеи и режимы"),
            Self::Advanced => t(
                lang,
                "Pasting, custom words & system",
                "Вставка, словарь и система",
            ),
        }
    }
}

pub struct MainWindow {
    ctrl: Arc<AppController>,
    tray: TrayController,
    tab: NavTab,
    last_revision: u64,
    last_tray_status: TrayStatus,
    last_theme: Option<Theme>,
    model_filter: ModelFilter,
    history_filter: HistoryFilter,
    model_search: Entity<GlassTextInput>,
    history_search: Entity<GlassTextInput>,
    custom_word_input: Entity<GlassTextInput>,
    api_key_input: Entity<GlassTextInput>,
    llm_model_input: Entity<GlassTextInput>,
    base_url_input: Entity<GlassTextInput>,
    prompt_name_input: Entity<GlassTextInput>,
    prompt_body_input: Entity<GlassTextInput>,
    content_scroll: ScrollHandle,
}

impl MainWindow {
    pub fn new(ctrl: Arc<AppController>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        macos_glass::apply_main_window_glass(window);
        let settings = ctrl.settings.lock().unwrap().clone();
        let init_lang = resolve_lang(settings.ui_language);
        let tray = TrayController::new(settings.show_tray_icon, init_lang);
        if settings.start_hidden {
            macos_glass::set_window_visible_no_activate(window, false);
        } else {
            macos_glass::show_and_focus_main_window(window);
        }

        // Hide to menu bar tray instead of quitting when the tray icon is enabled.
        let ctrl_close = Arc::clone(&ctrl);
        window.on_window_should_close(cx, move |window, cx| {
            let tray_on = ctrl_close.settings.lock().unwrap().show_tray_icon;
            if tray_on {
                macos_glass::set_window_visible_no_activate(window, false);
                false
            } else {
                cx.quit();
                true
            }
        });

        let ctrl_model_s = Arc::clone(&ctrl);
        let model_search = cx.new(|cx| {
            GlassTextInput::new(
                cx,
                "",
                t(
                    init_lang,
                    "Search 60+ models or languages (e.g. TinyASR, Russian, English)…",
                    "Поиск среди 60+ моделей и языков (например, TinyASR, Русский)…",
                ),
            )
            .on_change(move |_, _, _| ctrl_model_s.bump())
        });
        let ctrl_hist_s = Arc::clone(&ctrl);
        let history_search = cx.new(|cx| {
            GlassTextInput::new(
                cx,
                "",
                t(init_lang, "Search transcriptions…", "Поиск по истории…"),
            )
            .on_change(move |_, _, _| ctrl_hist_s.bump())
        });
        let ctrl_cw = Arc::clone(&ctrl);
        let custom_word_input = cx.new(|cx| {
            GlassTextInput::new(
                cx,
                "",
                t(
                    init_lang,
                    "Add name or term (Enter to add)…",
                    "Имя или термин (Enter чтобы добавить)…",
                ),
            )
            .on_submit(move |val, _, _| {
                let w = val.trim().to_string();
                if !w.is_empty() {
                    ctrl_cw.update_settings(|s| {
                        if !s.custom_words.contains(&w) {
                            s.custom_words.push(w);
                        }
                    });
                }
            })
        });

        let active_prov_id = settings.post_process_provider_id.clone();
        let init_key = settings
            .post_process_api_keys
            .get(&active_prov_id)
            .cloned()
            .unwrap_or_default();
        let init_llm_model = settings
            .post_process_models
            .get(&active_prov_id)
            .cloned()
            .unwrap_or_default();
        let init_url = settings
            .active_provider()
            .map(|p| p.base_url.clone())
            .unwrap_or_default();
        let init_pname = settings
            .active_prompt()
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let init_pbody = settings
            .active_prompt()
            .map(|p| p.prompt.clone())
            .unwrap_or_default();

        let ctrl_ak = Arc::clone(&ctrl);
        let api_key_input = cx.new(|cx| {
            GlassTextInput::new(cx, init_key, "sk-…")
                .masked(true)
                .on_change(move |val, _, _| {
                    let v = val.to_string();
                    ctrl_ak.update_settings(|s| {
                        let pid = s.post_process_provider_id.clone();
                        s.post_process_api_keys.insert(pid, v);
                    });
                })
        });
        let ctrl_lm = Arc::clone(&ctrl);
        let llm_model_input = cx.new(|cx| {
            GlassTextInput::new(cx, init_llm_model, "gpt-4o-mini").on_change(move |val, _, _| {
                let v = val.to_string();
                ctrl_lm.update_settings(|s| {
                    let pid = s.post_process_provider_id.clone();
                    s.post_process_models.insert(pid, v);
                });
            })
        });
        let ctrl_bu = Arc::clone(&ctrl);
        let base_url_input = cx.new(|cx| {
            GlassTextInput::new(cx, init_url, "http://localhost:11434/v1").on_change(
                move |val, _, _| {
                    let v = val.to_string();
                    ctrl_bu.update_settings(|s| {
                        let pid = s.post_process_provider_id.clone();
                        if let Some(prov) =
                            s.post_process_providers.iter_mut().find(|p| p.id == pid)
                        {
                            prov.base_url = v;
                        }
                    });
                },
            )
        });
        let ctrl_pn = Arc::clone(&ctrl);
        let prompt_name_input = cx.new(|cx| {
            GlassTextInput::new(cx, init_pname, "Prompt name").on_change(move |val, _, _| {
                let v = val.to_string();
                ctrl_pn.update_settings(|s| {
                    let pid = s.post_process_selected_prompt_id.clone();
                    if let Some(pr) = s
                        .post_process_prompts
                        .iter_mut()
                        .find(|p| Some(&p.id) == pid.as_ref())
                    {
                        pr.name = v;
                    }
                });
            })
        });
        let ctrl_pb = Arc::clone(&ctrl);
        let prompt_body_input = cx.new(|cx| {
            GlassTextInput::new(cx, init_pbody, "Prompt instructions with ${output}")
                .multiline(true)
                .on_change(move |val, _, _| {
                    let v = val.to_string();
                    ctrl_pb.update_settings(|s| {
                        let pid = s.post_process_selected_prompt_id.clone();
                        if let Some(pr) = s
                            .post_process_prompts
                            .iter_mut()
                            .find(|p| Some(&p.id) == pid.as_ref())
                        {
                            pr.prompt = v;
                        }
                    });
                })
        });

        // Reactive poll loop for background controller events & macOS menu bar tray actions.
        cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;
            let keep = this.update_in(cx, |view, window, cx| {
                // Poll macOS menu bar tray events.
                for action in view.tray.poll_actions() {
                    match action {
                        TrayAction::OpenWindow => {
                            macos_glass::show_and_focus_main_window(window);
                        }
                        TrayAction::ToggleRecording => {
                            view.ctrl.toggle_dictation(false);
                        }
                        TrayAction::CancelRecording => {
                            view.ctrl.cancel_dictation();
                        }
                        TrayAction::Quit => {
                            cx.quit();
                        }
                    }
                }
                if view.ctrl.open_main_requested.swap(false, Ordering::AcqRel) {
                    macos_glass::show_and_focus_main_window(window);
                }
                if view.ctrl.quit_requested.load(Ordering::Acquire) {
                    cx.quit();
                }

                let tray_status = if view.ctrl.is_recording() {
                    TrayStatus::Recording
                } else if view.ctrl.is_busy() {
                    TrayStatus::Transcribing
                } else {
                    TrayStatus::Idle
                };
                let rev = view.ctrl.revision.load(Ordering::Acquire);
                if rev != view.last_revision || tray_status != view.last_tray_status {
                    view.last_revision = rev;
                    view.last_tray_status = tray_status;
                    let model_name = view.ctrl.active_model_display_name();
                    view.tray.set_status(tray_status, &model_name);
                    cx.notify();
                }
            });
            if keep.is_err() {
                break;
            }
        })
        .detach();

        Self {
            ctrl,
            tray,
            tab: NavTab::General,
            last_revision: 0,
            last_tray_status: TrayStatus::Idle,
            last_theme: None,
            model_filter: ModelFilter::All,
            history_filter: HistoryFilter::All,
            model_search,
            history_search,
            custom_word_input,
            api_key_input,
            llm_model_input,
            base_url_input,
            prompt_name_input,
            prompt_body_input,
            content_scroll: ScrollHandle::new(),
        }
    }
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (theme_pref, ui_lang_pref) = {
            let s = self.ctrl.settings.lock().unwrap();
            (s.theme, s.ui_language)
        };
        if self.last_theme != Some(theme_pref) {
            self.last_theme = Some(theme_pref);
            macos_glass::set_window_appearance(window, theme_pref);
        }
        let lang = resolve_lang(ui_lang_pref);
        let p = GlassPalette::resolve(theme_pref, window);
        let is_recording = self.ctrl.is_recording();
        let active_model_name = self.ctrl.active_model_display_name();
        let model_status = self.ctrl.model_status.lock().unwrap().clone();
        let toast = self.ctrl.active_toast();

        let (dot_color, status_short) = match &model_status {
            ModelLoadStatus::Loaded(i) => (p.success, i.arch.clone()),
            ModelLoadStatus::Loading(_) => (p.accent, t(lang, "loading…", "загрузка…").into()),
            ModelLoadStatus::Error(_) => (p.danger, t(lang, "error", "ошибка").into()),
            ModelLoadStatus::Unloaded => (p.text_muted, t(lang, "idle", "ожидание").into()),
        };

        // Sidebar navigation items (Tahoe Liquid Glass capsules)
        let mut nav_list = div().flex().flex_col().gap(px(3.0)).px(px(10.0));
        for &tab in NavTab::ALL {
            let label = tab.nav_label(lang);
            let active = self.tab == tab;
            let bg = if active {
                if p.is_dark {
                    rgba(0xffffff1c)
                } else {
                    rgba(0xffffffe0)
                }
            } else {
                rgba(0x00000000)
            };
            let border = if active {
                p.border_rim
            } else {
                rgba(0x00000000)
            };
            let fg = if active {
                p.text_primary
            } else {
                p.text_secondary
            };
            let hover_bg = p.card_hover_bg;

            let mut item = div()
                .id(("nav", tab as usize))
                .cursor_pointer()
                .px(px(12.0))
                .py(px(8.5))
                .rounded(px(12.0))
                .bg(bg)
                .border_1()
                .border_color(border)
                .flex()
                .items_center()
                .gap(px(10.0))
                .text_size(px(13.0))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(fg)
                .hover(move |s| if active { s } else { s.bg(hover_bg) })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tab = tab;
                    cx.notify();
                }))
                .child(
                    div()
                        .size(px(6.5))
                        .rounded_full()
                        .bg(if active { p.accent } else { p.text_muted })
                        .opacity(if active { 1.0 } else { 0.45 }),
                )
                .child(label);

            if active {
                item = item.shadow(vec![
                    BoxShadow {
                        color: if p.is_dark {
                            rgba(0x00000028).into()
                        } else {
                            rgba(0x0f172a10).into()
                        },
                        offset: point(px(0.0), px(2.0)),
                        blur_radius: px(8.0),
                        spread_radius: px(0.0),
                        inset: false,
                    },
                    BoxShadow {
                        color: p.specular_top.into(),
                        offset: point(px(0.0), px(1.0)),
                        blur_radius: px(0.0),
                        spread_radius: px(0.0),
                        inset: true,
                    },
                ]);
            }
            nav_list = nav_list.child(item);
        }

        // Main screen body
        let page_content = match self.tab {
            NavTab::General => {
                let on_models = cx.listener(|this, _, _, cx| {
                    this.tab = NavTab::Models;
                    cx.notify();
                });
                render_general(&self.ctrl, &p, on_models)
            }
            NavTab::Models => {
                let q = self.model_search.read(cx).value().to_string();
                let entity = cx.entity().clone();
                render_models(
                    &self.ctrl,
                    &p,
                    &self.model_search,
                    &q,
                    self.model_filter,
                    move |f, _, cx| {
                        entity.update(cx, |this, cx| {
                            this.model_filter = f;
                            cx.notify();
                        });
                    },
                )
            }
            NavTab::History => {
                let q = self.history_search.read(cx).value().to_string();
                let entity = cx.entity().clone();
                render_history(
                    &self.ctrl,
                    &p,
                    &self.history_search,
                    &q,
                    self.history_filter,
                    move |f, _, cx| {
                        entity.update(cx, |this, cx| {
                            this.history_filter = f;
                            cx.notify();
                        });
                    },
                )
            }
            NavTab::PostProcessing => {
                let entity_p = cx.entity().clone();
                let entity_pr = cx.entity().clone();
                render_post_process(
                    &self.ctrl,
                    &p,
                    &self.api_key_input,
                    &self.llm_model_input,
                    &self.base_url_input,
                    &self.prompt_name_input,
                    &self.prompt_body_input,
                    move |prov_id, _, cx| {
                        entity_p.update(cx, |this, cx| {
                            this.ctrl
                                .update_settings(|s| s.post_process_provider_id = prov_id.clone());
                            let s = this.ctrl.settings.lock().unwrap().clone();
                            let key = s
                                .post_process_api_keys
                                .get(&prov_id)
                                .cloned()
                                .unwrap_or_default();
                            let model = s
                                .post_process_models
                                .get(&prov_id)
                                .cloned()
                                .unwrap_or_default();
                            let url = s
                                .active_provider()
                                .map(|pr| pr.base_url.clone())
                                .unwrap_or_default();
                            this.api_key_input.update(cx, |i, cx| i.set_value(key, cx));
                            this.llm_model_input
                                .update(cx, |i, cx| i.set_value(model, cx));
                            this.base_url_input.update(cx, |i, cx| i.set_value(url, cx));
                            cx.notify();
                        });
                    },
                    move |prompt_id, _, cx| {
                        entity_pr.update(cx, |this, cx| {
                            this.ctrl.update_settings(|s| {
                                s.post_process_selected_prompt_id = Some(prompt_id.clone())
                            });
                            let s = this.ctrl.settings.lock().unwrap().clone();
                            let name = s
                                .active_prompt()
                                .map(|pr| pr.name.clone())
                                .unwrap_or_default();
                            let body = s
                                .active_prompt()
                                .map(|pr| pr.prompt.clone())
                                .unwrap_or_default();
                            this.prompt_name_input
                                .update(cx, |i, cx| i.set_value(name, cx));
                            this.prompt_body_input
                                .update(cx, |i, cx| i.set_value(body, cx));
                            cx.notify();
                        });
                    },
                )
            }
            NavTab::Shortcuts => render_shortcuts(&self.ctrl, &p),
            NavTab::Advanced => {
                let on_add_word = cx.listener(|this, _, _, cx| {
                    let word = this.custom_word_input.read(cx).value().trim().to_string();
                    if !word.is_empty() {
                        this.ctrl.update_settings(|s| {
                            if !s.custom_words.contains(&word) {
                                s.custom_words.push(word);
                            }
                        });
                        this.custom_word_input
                            .update(cx, |i, cx| i.set_value("", cx));
                    }
                });
                render_advanced(&self.ctrl, &p, &self.custom_word_input, on_add_word)
            }
        };

        let ctrl_quick = Arc::clone(&self.ctrl);
        let ctrl_theme = Arc::clone(&self.ctrl);
        let (transcribe_binding, lang_summary) = {
            let s = self.ctrl.settings.lock().unwrap();
            let b = s
                .bindings
                .get("transcribe")
                .map(|x| x.current_binding.clone())
                .unwrap_or_else(|| "option+space".into());
            let langs = if s.selected_language == "auto" {
                format!(
                    "{} ({})",
                    t(lang, "Auto", "Авто"),
                    s.spoken_languages
                        .iter()
                        .map(|l| l.to_uppercase())
                        .collect::<Vec<_>>()
                        .join(" · ")
                )
            } else {
                s.selected_language.to_uppercase()
            };
            (b, langs)
        };

        div()
            .size_full()
            .relative()
            .bg(p.window_tint)
            .font_family(".AppleSystemUIFont")
            .flex()
            .overflow_hidden()
            // Floating Inset Liquid Glass Sidebar (macOS 26 Tahoe style)
            .child(
                div()
                    .w(px(236.0))
                    .h_full()
                    .flex_shrink_0()
                    .p(px(10.0))
                    .child(
                        div()
                            .size_full()
                            .rounded(px(20.0))
                            .bg(p.sidebar_bg)
                            .border_1()
                            .border_color(p.border_rim)
                            .shadow(vec![
                                BoxShadow {
                                    color: if p.is_dark {
                                        rgba(0x00000034).into()
                                    } else {
                                        rgba(0x0f172a10).into()
                                    },
                                    offset: point(px(0.0), px(6.0)),
                                    blur_radius: px(22.0),
                                    spread_radius: px(0.0),
                                    inset: false,
                                },
                                BoxShadow {
                                    color: p.specular_top.into(),
                                    offset: point(px(0.0), px(1.0)),
                                    blur_radius: px(0.0),
                                    spread_radius: px(0.0),
                                    inset: true,
                                },
                            ])
                            .flex()
                            .flex_col()
                            .justify_between()
                            .pb(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(14.0))
                                    .child(
                                        // Top traffic-light drag strip
                                        div().h(px(30.0)).w_full().on_mouse_down(
                                            MouseButton::Left,
                                            |_, window, _| {
                                                window.start_window_move();
                                            },
                                        ),
                                    )
                                    .child(
                                        // Brand header
                                        div()
                                            .px(px(16.0))
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                                window.start_window_move();
                                            })
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(10.0))
                                                    .child(handy_logo_mark(&p))
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .flex_col()
                                                            .child(
                                                                div()
                                                                    .text_size(px(15.5))
                                                                    .font_weight(FontWeight::BOLD)
                                                                    .text_color(p.text_primary)
                                                                    .child("Handy"),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_size(px(10.5))
                                                                    .text_color(p.text_muted)
                                                                    .child(t(
                                                                        lang,
                                                                        "Voice Studio",
                                                                        "Голосовая студия",
                                                                    )),
                                                            ),
                                                    ),
                                            ),
                                    )
                                    .child(nav_list),
                            )
                            .child(
                                // Sidebar bottom status deck + quick dictate
                                div()
                                    .px(px(10.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.0))
                                    .child(
                                        glass_card(&p)
                                            .id("sidebar-model-pill")
                                            .cursor_pointer()
                                            .rounded(px(14.0))
                                            .px(px(12.0))
                                            .py(px(10.0))
                                            .flex()
                                            .flex_col()
                                            .gap(px(4.0))
                                            .hover(|s| s.opacity(0.92))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.tab = NavTab::Models;
                                                cx.notify();
                                            }))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(6.0))
                                                            .child(
                                                                div()
                                                                    .size(px(7.0))
                                                                    .rounded_full()
                                                                    .bg(dot_color),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_size(px(10.5))
                                                                    .font_weight(
                                                                        FontWeight::SEMIBOLD,
                                                                    )
                                                                    .text_color(p.text_muted)
                                                                    .child(status_short),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(10.0))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(p.accent_text)
                                                            .child(lang_summary),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.text_primary)
                                                    .truncate()
                                                    .child(active_model_name),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("sidebar-rec-btn")
                                            .cursor_pointer()
                                            .w_full()
                                            .px(px(12.0))
                                            .py(px(9.5))
                                            .rounded(px(14.0))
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
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .gap(px(7.0))
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgba(0xffffffff))
                                            .hover(|s| s.opacity(0.92))
                                            .on_click(move |_, _, _| {
                                                ctrl_quick.toggle_dictation(false)
                                            })
                                            .child(
                                                div()
                                                    .size(px(7.0))
                                                    .rounded_full()
                                                    .bg(rgba(0xffffffff)),
                                            )
                                            .child(if is_recording {
                                                t(lang, "Stop Dictation", "Остановить")
                                            } else {
                                                t(lang, "Start Dictation", "Начать диктовку")
                                            }),
                                    ),
                            ),
                    ),
            )
            // Scrollable Content Viewport
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(
                        // Glass Top Header Bar (draggable area + quick controls)
                        div()
                            .h(px(62.0))
                            .px(px(28.0))
                            .flex_shrink_0()
                            .border_b_1()
                            .border_color(p.border_subtle)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(16.0))
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.start_window_move();
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(1.0))
                                    .child(
                                        div()
                                            .text_size(px(18.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(p.text_primary)
                                            .child(self.tab.title(lang)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(p.text_muted)
                                            .child(self.tab.subtitle(lang)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(keycap_row(&p, &transcribe_binding))
                                    .child(segmented_pill(
                                        "header-theme",
                                        &p,
                                        &[
                                            (Theme::System, t(lang, "Auto", "Авто")),
                                            (Theme::Dark, t(lang, "Dark", "Тёмная")),
                                            (Theme::Light, t(lang, "Light", "Светлая")),
                                        ],
                                        theme_pref,
                                        move |val, _, _| {
                                            ctrl_theme.update_settings(|s| s.theme = val);
                                        },
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .id("main-scroll-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.content_scroll)
                            .px(px(28.0))
                            .py(px(22.0))
                            .child(
                                div()
                                    .max_w(px(760.0))
                                    .w_full()
                                    .mx_auto()
                                    .child(page_content),
                            ),
                    ),
            )
            // Floating Liquid Glass Toast
            .when_some(toast, |d, (msg, is_err)| {
                d.child(
                    div()
                        .absolute()
                        .bottom(px(18.0))
                        .right(px(20.0))
                        .px(px(14.0))
                        .py(px(9.0))
                        .rounded_full()
                        .bg(if is_err { p.danger_soft } else { p.overlay_bg })
                        .border_1()
                        .border_color(if is_err { p.danger } else { p.border_active })
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if is_err { p.danger } else { p.text_primary })
                        .child(msg),
                )
            })
    }
}
