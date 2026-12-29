//! macOS 26 Tahoe Liquid Glass design system & reusable UI primitives for GPUI.

use crate::catalog::GradeKind;
use crate::settings::Theme;
use gpui::prelude::FluentBuilder;
use gpui::*;

#[derive(Clone, Copy)]
pub struct GlassPalette {
    pub is_dark: bool,
    pub window_tint: Rgba,
    pub sidebar_bg: Rgba,
    pub card_bg: Rgba,
    pub card_hover_bg: Rgba,
    pub card_active_bg: Rgba,
    pub pill_bg: Rgba,
    pub input_bg: Rgba,
    pub border_subtle: Rgba,
    pub border_rim: Rgba,
    pub border_active: Rgba,
    pub specular_top: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub accent: Rgba,
    pub accent_soft: Rgba,
    pub accent_text: Rgba,
    pub accent_glow: Rgba,
    pub success: Rgba,
    pub success_soft: Rgba,
    pub warning: Rgba,
    pub warning_soft: Rgba,
    pub danger: Rgba,
    pub danger_soft: Rgba,
    pub overlay_bg: Rgba,
    pub overlay_rim: Rgba,
}

impl GlassPalette {
    pub fn resolve(pref: Theme, window: &Window) -> Self {
        let dark = match pref {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::System => matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        if dark {
            Self::dark()
        } else {
            Self::light()
        }
    }

    pub fn dark() -> Self {
        Self {
            is_dark: true,
            // Airy translucent veil so macOS 26 NSGlassEffectView refracts cleanly behind the UI.
            window_tint: rgba(0x0b0e164a),
            sidebar_bg: rgba(0xffffff0b),
            card_bg: rgba(0xffffff0e),
            card_hover_bg: rgba(0xffffff17),
            card_active_bg: rgba(0x4ea1ff24),
            pill_bg: rgba(0xffffff14),
            input_bg: rgba(0x070a1266),
            border_subtle: rgba(0xffffff14),
            border_rim: rgba(0xffffff24),
            border_active: rgba(0x7cc0ff82),
            specular_top: rgba(0xffffff28),
            text_primary: rgba(0xf6f8fcff),
            text_secondary: rgba(0xd8e2f4ba),
            text_muted: rgba(0xbac8e47a),
            accent: rgba(0x3b96ffff),
            accent_soft: rgba(0x3b96ff26),
            accent_text: rgba(0x8ec8ffff),
            accent_glow: rgba(0x3b96ff48),
            success: rgba(0x34d399ff),
            success_soft: rgba(0x34d39924),
            warning: rgba(0xfbbf24ff),
            warning_soft: rgba(0xfbbf2424),
            danger: rgba(0xff5277ff),
            danger_soft: rgba(0xff527728),
            overlay_bg: rgba(0x0b0f199c),
            overlay_rim: rgba(0xffffff38),
        }
    }

    pub fn light() -> Self {
        Self {
            is_dark: false,
            // Bright airy frosted pearl glass that stays luminous even over dark windows behind it.
            window_tint: rgba(0xf1f5fbc8),
            sidebar_bg: rgba(0xffffffb8),
            card_bg: rgba(0xffffffdc),
            card_hover_bg: rgba(0x0f172a12),
            card_active_bg: rgba(0x0a7aff1c),
            pill_bg: rgba(0x0f172a0f),
            input_bg: rgba(0x0f172a0d),
            border_subtle: rgba(0x0f172a18),
            border_rim: rgba(0x0f172a20),
            border_active: rgba(0x0a7aff78),
            specular_top: rgba(0xffffffff),
            text_primary: rgba(0x0f172aff),
            text_secondary: rgba(0x334155e6),
            text_muted: rgba(0x475569cc),
            accent: rgba(0x0a7affff),
            accent_soft: rgba(0x0a7aff1e),
            accent_text: rgba(0x0058c4ff),
            accent_glow: rgba(0x0a7aff34),
            success: rgba(0x047857ff),
            success_soft: rgba(0x0596691e),
            warning: rgba(0xb45309ff),
            warning_soft: rgba(0xf59e0b22),
            danger: rgba(0xe11d48ff),
            danger_soft: rgba(0xe11d481e),
            overlay_bg: rgba(0xf8fafce6),
            overlay_rim: rgba(0x0f172a24),
        }
    }

    pub fn grade_colors(&self, kind: GradeKind) -> (Rgba, Rgba) {
        match kind {
            GradeKind::A => (self.success_soft, self.success),
            GradeKind::B => (self.accent_soft, self.accent_text),
            GradeKind::C => (self.warning_soft, self.warning),
            GradeKind::D | GradeKind::F => (self.danger_soft, self.danger),
            GradeKind::Unknown | GradeKind::Unsupported => (self.pill_bg, self.text_muted),
        }
    }
}

/// Elevated frosted Liquid Glass card with top specular highlight & ambient depth shadow.
pub fn glass_card(p: &GlassPalette) -> Div {
    div()
        .bg(p.card_bg)
        .border_1()
        .border_color(p.border_rim)
        .rounded(px(18.0))
        .shadow(vec![
            BoxShadow {
                color: if p.is_dark {
                    rgba(0x00000038).into()
                } else {
                    rgba(0x0f172a0e).into()
                },
                offset: point(px(0.0), px(6.0)),
                blur_radius: px(20.0),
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
}

/// Geometric Liquid Glass Handy voice-wave brand mark.
pub fn handy_logo_mark(p: &GlassPalette) -> Div {
    let bars = [7.0f32, 13.0, 16.0, 10.0];
    let mut wave = div().flex().items_center().gap(px(2.0));
    for h in bars {
        wave = wave.child(
            div()
                .w(px(2.5))
                .h(px(h))
                .rounded_full()
                .bg(rgba(0xffffffff)),
        );
    }
    div()
        .size(px(28.0))
        .rounded(px(9.0))
        .bg(p.accent)
        .border_1()
        .border_color(p.border_active)
        .shadow(vec![
            BoxShadow {
                color: p.accent_glow.into(),
                offset: point(px(0.0), px(3.0)),
                blur_radius: px(12.0),
                spread_radius: px(0.0),
                inset: false,
            },
            BoxShadow {
                color: rgba(0xffffff55).into(),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(0.0),
                spread_radius: px(0.0),
                inset: true,
            },
        ])
        .flex()
        .items_center()
        .justify_center()
        .child(wave)
}

/// Physical macOS glass keycap row for a shortcut binding (e.g. "option+space" -> ⌥ Space).
pub fn keycap_row(p: &GlassPalette, raw_binding: &str) -> Div {
    let mut row = div().flex().items_center().gap(px(4.0));
    for part in raw_binding.split('+') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let label = match trimmed.to_ascii_lowercase().as_str() {
            "option" | "alt" => "⌥".to_string(),
            "command" | "cmd" | "super" | "meta" => "⌘".to_string(),
            "shift" => "⇧".to_string(),
            "control" | "ctrl" => "⌃".to_string(),
            "space" => "Space".to_string(),
            "escape" | "esc" => "Esc".to_string(),
            "return" | "enter" => "↩".to_string(),
            _ => trimmed.to_uppercase(),
        };
        row = row.child(
            div()
                .px(px(7.0))
                .py(px(2.0))
                .rounded(px(6.0))
                .bg(p.pill_bg)
                .border_1()
                .border_color(p.border_rim)
                .shadow(vec![BoxShadow {
                    color: p.specular_top.into(),
                    offset: point(px(0.0), px(1.0)),
                    blur_radius: px(0.0),
                    spread_radius: px(0.0),
                    inset: true,
                }])
                .text_size(px(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text_primary)
                .child(label),
        );
    }
    row
}

/// Section header uppercase caption.
pub fn section_label(p: &GlassPalette, text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.text_muted)
        .px(px(6.0))
        .mb(px(7.0))
        .child(text.into())
}

/// Compact glass badge pill (e.g. "Live Stream", "TinyASR INT4", "RU").
pub fn badge(bg: Rgba, fg: Rgba, label: impl Into<SharedString>) -> Div {
    div()
        .px(px(8.5))
        .py(px(2.5))
        .rounded_full()
        .bg(bg)
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .whitespace_nowrap()
        .child(label.into())
}

/// Interactive macOS 26 Liquid Glass toggle switch.
pub fn glass_switch(
    id: impl Into<ElementId>,
    p: &GlassPalette,
    checked: bool,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let track_bg = if checked { p.accent } else { p.pill_bg };
    let border = if checked {
        p.border_active
    } else {
        p.border_rim
    };
    div()
        .id(id)
        .cursor_pointer()
        .w(px(42.0))
        .h(px(24.0))
        .rounded_full()
        .bg(track_bg)
        .border_1()
        .border_color(border)
        .px(px(2.0))
        .flex()
        .items_center()
        .when(checked, |d| d.justify_end())
        .when(!checked, |d| d.justify_start())
        .on_click(on_toggle)
        .child(
            div()
                .size(px(18.0))
                .rounded_full()
                .bg(rgba(0xffffffff))
                .shadow(vec![BoxShadow {
                    color: rgba(0x00000038).into(),
                    offset: point(px(0.0), px(1.5)),
                    blur_radius: px(4.0),
                    spread_radius: px(0.0),
                    inset: false,
                }]),
        )
}

/// Glass pill button with specular top rim (primary luminous lens or frosted secondary).
pub fn glass_button(
    id: impl Into<ElementId>,
    p: &GlassPalette,
    label: impl Into<SharedString>,
    primary: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (bg, fg, border, hover_bg) = if primary {
        (p.accent, rgba(0xffffffff), p.border_active, p.accent)
    } else {
        (p.pill_bg, p.text_primary, p.border_rim, p.card_hover_bg)
    };
    let mut shadows = vec![BoxShadow {
        color: if primary {
            rgba(0xffffff4a).into()
        } else {
            p.specular_top.into()
        },
        offset: point(px(0.0), px(1.0)),
        blur_radius: px(0.0),
        spread_radius: px(0.0),
        inset: true,
    }];
    if primary {
        shadows.push(BoxShadow {
            color: p.accent_glow.into(),
            offset: point(px(0.0), px(4.0)),
            blur_radius: px(14.0),
            spread_radius: px(0.0),
            inset: false,
        });
    }
    div()
        .id(id)
        .cursor_pointer()
        .px(px(14.0))
        .py(px(7.0))
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border)
        .shadow(shadows)
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .hover(move |s| s.bg(hover_bg).opacity(0.92))
        .flex()
        .items_center()
        .justify_center()
        .whitespace_nowrap()
        .on_click(on_click)
        .child(label.into())
}

/// Segmented Liquid Glass pill control with elevated glass lens thumb.
pub fn segmented_pill<T: Copy + PartialEq + 'static>(
    id_prefix: &'static str,
    p: &GlassPalette,
    options: &[(T, &'static str)],
    selected: T,
    on_select: impl Fn(T, &mut Window, &mut App) + 'static + Clone,
) -> Div {
    let mut row = div()
        .flex()
        .items_center()
        .gap(px(3.0))
        .p(px(3.0))
        .rounded_full()
        .bg(p.input_bg)
        .border_1()
        .border_color(p.border_subtle);
    for (idx, &(val, label)) in options.iter().enumerate() {
        let active = val == selected;
        let cb = on_select.clone();
        let bg = if active {
            if p.is_dark {
                rgba(0xffffff22)
            } else {
                rgba(0xffffffe8)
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
            .id((id_prefix, idx))
            .cursor_pointer()
            .px(px(12.0))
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
            .hover(move |s| if active { s } else { s.bg(hover_bg) })
            .on_click(move |_, w, cx| cb(val, w, cx))
            .child(label);
        if active {
            item = item.shadow(vec![
                BoxShadow {
                    color: if p.is_dark {
                        rgba(0x0000002e).into()
                    } else {
                        rgba(0x0f172a12).into()
                    },
                    offset: point(px(0.0), px(2.0)),
                    blur_radius: px(6.0),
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
        row = row.child(item);
    }
    row
}

/// Standard settings row inside a `glass_card`: title + subtitle on left, control on right.
pub fn setting_row(
    p: &GlassPalette,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    control: impl IntoElement,
) -> Div {
    div()
        .w_full()
        .px(px(18.0))
        .py(px(13.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.0))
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
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_primary)
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.text_secondary)
                        .child(subtitle.into()),
                ),
        )
        .child(div().flex_shrink_0().child(control))
}

/// Hairline horizontal divider inside a `glass_card`.
pub fn divider(p: &GlassPalette) -> Div {
    div().w_full().h(px(1.0)).bg(p.border_subtle)
}

/// 4-bar speed indicator matching Handy's catalog rubric.
pub fn speed_bars(p: &GlassPalette, filled: u8) -> Div {
    let mut row = div().flex().items_end().gap(px(2.5)).h(px(13.0));
    for i in 1..=4 {
        let h = 4.0 + (i as f32) * 2.2;
        let active = i <= filled;
        row = row.child(div().w(px(3.0)).h(px(h)).rounded_full().bg(if active {
            p.accent
        } else {
            p.pill_bg
        }));
    }
    row
}
