//! Floating macOS 26 Tahoe Liquid Glass recording & live-streaming preview capsule.
//!
//! Renders as a non-activating NSPanel floating over all Spaces and fullscreen
//! windows. Smoothly morphs between:
//! - Expanding multi-line live Liquid Glass card (`544px` wide, grows upward from
//!   `92px` up to active screen height as you dictate so the entire transcript stays
//!   cleanly readable!) with committed + accented tentative inline wrapping,
//!   detected language chip, live spectrum, and quick Stop / Cancel actions
//! - Compact waveform pill (`248 × 50`, full capsule) for non-streaming models
//! - Calm animated Transcribing / AI Polishing / Error pills.

use crate::controller::{AppController, OverlayPhase};
use crate::i18n::{resolve_lang, t};
use crate::macos_glass;
use crate::settings::{OverlayPosition, OverlayStyle, Theme};
use crate::ui::theme::{badge, GlassPalette};
use gpui::*;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

pub const COMPACT_W: f64 = 248.0;
pub const COMPACT_H: f64 = 50.0;
pub const STREAM_W: f64 = 544.0;
pub const STREAM_MIN_H: f64 = 84.0;
const STREAM_TEXT_PAD_X: f64 = 18.0;
const LINE_H_PX: f64 = 22.0;
const STREAM_CHROME_H: f64 = 58.0; // py(12)*2 + header(24) + gap(8) + border(2)

pub struct OverlayView {
    ctrl: Arc<AppController>,
    last_revision: u64,
    last_visible: bool,
    last_streaming_size: bool,
    last_target_h: f64,
    last_theme: Option<Theme>,
    pulse_tick: u64,
}

impl OverlayView {
    pub fn new(ctrl: Arc<AppController>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        macos_glass::apply_overlay_panel_glass(window, 25.0);
        macos_glass::set_window_visible_no_activate(window, false);

        // Adaptive poll loop: 60fps while dictating/transcribing, low-power 120ms while idle.
        let ctrl_poll = Arc::clone(&ctrl);
        cx.spawn_in(window, async move |this, cx| loop {
            let delay = if ctrl_poll.is_busy() {
                Duration::from_millis(16)
            } else {
                Duration::from_millis(120)
            };
            cx.background_executor().timer(delay).await;
            let keep = this.update_in(cx, |view, window, cx| {
                let rev = view.ctrl.revision.load(Ordering::Acquire);
                let busy = view.ctrl.is_busy();
                if rev != view.last_revision || busy {
                    view.last_revision = rev;
                    view.pulse_tick = view.pulse_tick.wrapping_add(1);
                    view.sync_window_geometry(window);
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
            last_revision: 0,
            last_visible: false,
            last_streaming_size: false,
            last_target_h: COMPACT_H,
            last_theme: None,
            pulse_tick: 0,
        }
    }

    fn sync_window_geometry(&mut self, window: &Window) {
        let settings = self.ctrl.settings.lock().unwrap().clone();
        let (phase, committed, tentative) = {
            let ov = self.ctrl.overlay.lock().unwrap();
            (ov.phase.clone(), ov.committed.clone(), ov.tentative.clone())
        };
        let should_show = phase != OverlayPhase::Hidden
            && settings.overlay_style != OverlayStyle::None
            && settings.overlay_position != OverlayPosition::None;

        let want_large = matches!(phase, OverlayPhase::Recording { streaming: true })
            && settings.overlay_style == OverlayStyle::Live;

        if should_show {
            let (w, h, r) = if want_large {
                let max_h = (macos_glass::active_screen_visible_height() - 56.0).max(240.0);
                let full_text = format!("{committed}{tentative}");
                let trimmed = full_text.trim();
                let text_w = (STREAM_W - STREAM_TEXT_PAD_X * 2.0 - 2.0) as f32;
                let text_h = measure_wrapped_text_height(window, trimmed, text_w);
                let desired = (STREAM_CHROME_H + text_h).clamp(STREAM_MIN_H, max_h);
                (STREAM_W, desired, 24.0)
            } else {
                (COMPACT_W, COMPACT_H, COMPACT_H / 2.0)
            };

            let needs_resize = !self.last_visible
                || self.last_streaming_size != want_large
                || (h - self.last_target_h).abs() >= 1.0;

            if needs_resize {
                let top = settings.overlay_position == OverlayPosition::Top;
                macos_glass::position_overlay_on_active_screen(window, w, h, top, r);
                if !self.last_visible {
                    macos_glass::set_window_visible_no_activate(window, true);
                }
                self.last_visible = true;
                self.last_streaming_size = want_large;
                self.last_target_h = h;
            }
        } else if self.last_visible {
            macos_glass::set_window_visible_no_activate(window, false);
            self.last_visible = false;
            self.last_target_h = COMPACT_H;
        }
    }
}

impl Render for OverlayView {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let (theme_pref, style, ui_lang_pref) = {
            let s = self.ctrl.settings.lock().unwrap();
            (s.theme, s.overlay_style, s.ui_language)
        };
        if self.last_theme != Some(theme_pref) {
            self.last_theme = Some(theme_pref);
            macos_glass::set_window_appearance(window, theme_pref);
        }
        let lang = resolve_lang(ui_lang_pref);
        let p = GlassPalette::resolve(theme_pref, window);
        let ov = self.ctrl.overlay.lock().unwrap().clone();

        if ov.phase == OverlayPhase::Hidden {
            return div().size_full().into_any_element();
        }

        let ctrl_cancel = Arc::clone(&self.ctrl);
        let ctrl_stop = Arc::clone(&self.ctrl);
        let phase_rad = self.pulse_tick as f32 * 0.14;
        let pulse = (phase_rad.sin() * 0.28 + 0.72).clamp(0.42, 1.0);
        let halo_opacity = (phase_rad.sin() * 0.16 + 0.24).clamp(0.08, 0.42);

        let specular_inset = vec![BoxShadow {
            color: p.specular_top.into(),
            offset: point(px(0.0), px(1.0)),
            blur_radius: px(0.0),
            spread_radius: px(0.0),
            inset: true,
        }];

        match ov.phase {
            OverlayPhase::Recording { streaming } if streaming && style == OverlayStyle::Live => {
                let full_raw = format!("{}{}", ov.committed, ov.tentative);
                let trimmed_end = full_raw.trim_end();
                let has_text = !trimmed_end.trim().is_empty();
                let lang_badge_label = ov
                    .detected_language
                    .as_deref()
                    .map(|l| l.to_uppercase())
                    .unwrap_or_else(|| t(lang, "AUTO", "АВТО").into());

                let text_w = (STREAM_W - STREAM_TEXT_PAD_X * 2.0 - 2.0) as f32;
                let max_text_h =
                    (macos_glass::active_screen_visible_height() - 56.0 - STREAM_CHROME_H)
                        .max(120.0);
                let measured_text_h = if has_text {
                    measure_wrapped_text_height(window, trimmed_end, text_w)
                } else {
                    LINE_H_PX
                };
                let overflows_screen = measured_text_h > max_text_h;

                let transcript_el = if !has_text {
                    div()
                        .text_size(px(14.5))
                        .line_height(px(LINE_H_PX as f32))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_muted)
                        .opacity(pulse)
                        .child(t(lang, "Listening…", "Слушаю…"))
                        .into_any_element()
                } else {
                    // Combine committed + tentative into one inline-wrapping StyledText
                    // so multi-line text flows naturally and grows upward seamlessly.
                    let display_text = trimmed_end.to_string();
                    let split_byte = ov.committed.len().min(display_text.len());
                    let total_byte = display_text.len();
                    let mut styled = StyledText::new(display_text);
                    if split_byte < total_byte {
                        styled = styled.with_highlights([(
                            split_byte..total_byte,
                            HighlightStyle {
                                color: Some(p.accent_text.into()),
                                ..Default::default()
                            },
                        )]);
                    }
                    div()
                        .w_full()
                        .text_size(px(15.0))
                        .line_height(px(LINE_H_PX as f32))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_primary)
                        .child(styled)
                        .into_any_element()
                };

                div()
                    .size_full()
                    .rounded(px(24.0))
                    .bg(p.overlay_bg)
                    .border_1()
                    .border_color(p.overlay_rim)
                    .shadow(specular_inset)
                    .font_family(".AppleSystemUIFont")
                    .px(px(STREAM_TEXT_PAD_X as f32))
                    .py(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        // Top bar: pulsing live indicator + model & detected language + spectrum + actions
                        div()
                            .flex_shrink_0()
                            .h(px(24.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .min_w_0()
                                    .child(live_pulse_dot(p.danger, pulse, halo_opacity))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.text_secondary)
                                            .truncate()
                                            .child(if ov.model_name.is_empty() {
                                                SharedString::from(t(
                                                    lang,
                                                    "Live Dictation",
                                                    "Живая диктовка",
                                                ))
                                            } else {
                                                ov.model_name.into()
                                            }),
                                    )
                                    .child(badge(p.accent_soft, p.accent_text, lang_badge_label)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .flex_shrink_0()
                                    .child(waveform_bars(&ov.levels[2..14], 15.0, p.accent))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .child(
                                                div()
                                                    .id("overlay-stop-live")
                                                    .cursor_pointer()
                                                    .size(px(22.0))
                                                    .rounded_full()
                                                    .bg(p.accent_soft)
                                                    .border_1()
                                                    .border_color(p.border_active)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .hover(|s| s.opacity(0.85))
                                                    .on_click(move |_, _, _| {
                                                        ctrl_stop.stop_dictation()
                                                    })
                                                    .child(
                                                        div()
                                                            .size(px(7.0))
                                                            .rounded(px(2.0))
                                                            .bg(p.accent),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("overlay-cancel-live")
                                                    .cursor_pointer()
                                                    .size(px(22.0))
                                                    .rounded_full()
                                                    .bg(p.pill_bg)
                                                    .border_1()
                                                    .border_color(p.border_subtle)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_size(px(12.0))
                                                    .text_color(p.text_secondary)
                                                    .hover(|s| {
                                                        s.bg(p.danger_soft).text_color(p.danger)
                                                    })
                                                    .on_click(move |_, _, _| {
                                                        ctrl_cancel.cancel_dictation()
                                                    })
                                                    .child("×"),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        // Expanding multi-line transcript viewport (pins top normally, anchors bottom only when exceeding screen height)
                        {
                            let mut box_el = div()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .overflow_hidden()
                                .flex()
                                .flex_col();
                            box_el = if overflows_screen {
                                box_el.justify_end()
                            } else {
                                box_el.justify_start()
                            };
                            box_el.child(transcript_el)
                        },
                    )
                    .into_any_element()
            }
            OverlayPhase::Recording { .. } => {
                // Sleek compact Liquid Glass capsule with 16-bar live waveform
                div()
                    .size_full()
                    .rounded_full()
                    .bg(p.overlay_bg)
                    .border_1()
                    .border_color(p.overlay_rim)
                    .shadow(specular_inset)
                    .font_family(".AppleSystemUIFont")
                    .px(px(14.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(live_pulse_dot(p.danger, pulse, halo_opacity))
                    .child(waveform_bars(&ov.levels, 24.0, p.accent))
                    .child(
                        div()
                            .id("overlay-cancel-compact")
                            .cursor_pointer()
                            .size(px(24.0))
                            .rounded_full()
                            .bg(p.pill_bg)
                            .border_1()
                            .border_color(p.border_subtle)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.0))
                            .text_color(p.text_secondary)
                            .hover(|s| s.bg(p.danger_soft).text_color(p.danger))
                            .on_click(move |_, _, _| ctrl_cancel.cancel_dictation())
                            .child("×"),
                    )
                    .into_any_element()
            }
            OverlayPhase::Transcribing | OverlayPhase::Polishing => {
                let label = if ov.phase == OverlayPhase::Polishing {
                    t(lang, "Polishing with AI…", "Обработка ИИ…")
                } else {
                    t(lang, "Transcribing…", "Расшифровка…")
                };
                let dot_color = if ov.phase == OverlayPhase::Polishing {
                    rgba(0xa78bfaff)
                } else {
                    p.accent
                };
                let mut dots = div().flex().items_center().gap(px(4.0));
                for i in 0..3 {
                    let op = (((self.pulse_tick as f32 * 0.22) - i as f32 * 0.85).sin() * 0.4
                        + 0.6)
                        .clamp(0.22, 1.0);
                    dots = dots.child(div().size(px(6.0)).rounded_full().bg(dot_color).opacity(op));
                }
                div()
                    .size_full()
                    .rounded_full()
                    .bg(p.overlay_bg)
                    .border_1()
                    .border_color(p.border_active)
                    .shadow(specular_inset)
                    .font_family(".AppleSystemUIFont")
                    .px(px(18.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(10.0))
                    .child(dots)
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.text_primary)
                            .child(label),
                    )
                    .into_any_element()
            }
            OverlayPhase::Error(msg) => div()
                .size_full()
                .rounded_full()
                .bg(p.overlay_bg)
                .border_1()
                .border_color(p.danger)
                .shadow(specular_inset)
                .font_family(".AppleSystemUIFont")
                .px(px(16.0))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .child(div().size(px(8.0)).rounded_full().bg(p.danger))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.danger)
                        .truncate()
                        .child(msg),
                )
                .into_any_element(),
            OverlayPhase::Hidden => div().size_full().into_any_element(),
        }
    }
}

fn live_pulse_dot(color: Rgba, core_opacity: f32, halo_opacity: f32) -> Div {
    div()
        .size(px(16.0))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .relative()
        .child(
            div()
                .absolute()
                .size(px(16.0))
                .rounded_full()
                .bg(color)
                .opacity(halo_opacity),
        )
        .child(
            div()
                .size(px(8.0))
                .rounded_full()
                .bg(color)
                .opacity(core_opacity),
        )
}

pub fn waveform_bars(levels: &[f32], max_h: f32, color: Rgba) -> Div {
    let mut row = div()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(3.0))
        .h(px(max_h));
    for &lvl in levels {
        let h = (lvl.clamp(0.08, 1.0) * max_h).max(3.5);
        row = row.child(
            div()
                .w(px(3.0))
                .h(px(h))
                .rounded_full()
                .bg(color)
                .opacity((0.42 + lvl * 0.58).clamp(0.42, 1.0)),
        );
    }
    row
}

/// Measure exact wrapped pixel height using GPUI's CoreText shaper at the exact
/// overlay font & width so the Liquid Glass capsule matches text height with zero empty glass.
fn measure_wrapped_text_height(window: &Window, text: &str, wrap_width_px: f32) -> f64 {
    if text.is_empty() {
        return LINE_H_PX;
    }
    let font = Font {
        family: ".AppleSystemUIFont".into(),
        weight: FontWeight::MEDIUM,
        ..Default::default()
    };
    let run = TextRun {
        len: text.len(),
        font,
        color: Hsla::white(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    if let Ok(lines) = window.text_system().shape_text(
        SharedString::from(text.to_string()),
        px(15.0),
        &[run],
        Some(px(wrap_width_px)),
        None,
    ) {
        let visual_lines: usize = lines
            .iter()
            .map(|l| l.wrap_boundaries().len() + 1)
            .sum::<usize>()
            .max(1);
        return visual_lines as f64 * LINE_H_PX;
    }
    estimate_wrapped_lines(text, 64) as f64 * LINE_H_PX
}

/// Fallback wrapped visual line estimator (used in unit tests / if text shaping fails).
fn estimate_wrapped_lines(text: &str, max_chars_per_line: usize) -> usize {
    if text.trim().is_empty() {
        return 1;
    }
    let cap = max_chars_per_line.max(12);
    let mut total = 0usize;
    for paragraph in text.split('\n') {
        let trimmed = paragraph.trim();
        if trimmed.is_empty() {
            total += 1;
            continue;
        }
        let mut line_len = 0usize;
        let mut para_lines = 1usize;
        for word in trimmed.split_whitespace() {
            let wlen = word.chars().count();
            if line_len == 0 {
                if wlen > cap {
                    para_lines += (wlen - 1) / cap;
                    line_len = ((wlen - 1) % cap) + 1;
                } else {
                    line_len = wlen;
                }
            } else if line_len + 1 + wlen <= cap {
                line_len += 1 + wlen;
            } else {
                para_lines += 1;
                if wlen > cap {
                    para_lines += (wlen - 1) / cap;
                    line_len = ((wlen - 1) % cap) + 1;
                } else {
                    line_len = wlen;
                }
            }
        }
        total += para_lines;
    }
    total.max(1)
}

#[cfg(test)]
mod tests {
    use super::estimate_wrapped_lines;

    #[::core::prelude::v1::test]
    fn wrapped_line_estimator_grows_with_long_text() {
        assert_eq!(estimate_wrapped_lines("", 44), 1);
        assert_eq!(estimate_wrapped_lines("Привет мир", 44), 1);
        let long = "Это длинный тест диктовки чтобы окошко плавно росло вверх и показывало весь текст целиком без обрезки.";
        assert!(estimate_wrapped_lines(long, 44) >= 3);
        assert_eq!(
            estimate_wrapped_lines("Первая строка\n\nВторая строка", 44),
            3
        );
    }
}
