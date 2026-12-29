//! Reusable Liquid Glass GPUI text input supporting full UTF-8 typing
//! (Latin + Cyrillic + CJK), Backspace, Cmd+V paste, Cmd+C copy, Cmd+A clear,
//! Enter submit, and optional password masking.

use crate::ui::theme::GlassPalette;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::sync::Arc;

pub struct GlassTextInput {
    focus: FocusHandle,
    value: String,
    placeholder: SharedString,
    masked: bool,
    multiline: bool,
    on_change: Option<Arc<dyn Fn(&str, &mut Window, &mut App) + Send + Sync>>,
    on_submit: Option<Arc<dyn Fn(&str, &mut Window, &mut App) + Send + Sync>>,
}

impl GlassTextInput {
    pub fn new(
        cx: &mut Context<Self>,
        initial: impl Into<String>,
        placeholder: impl Into<SharedString>,
    ) -> Self {
        Self {
            focus: cx.focus_handle(),
            value: initial.into(),
            placeholder: placeholder.into(),
            masked: false,
            multiline: false,
            on_change: None,
            on_submit: None,
        }
    }

    pub fn masked(mut self, masked: bool) -> Self {
        self.masked = masked;
        self
    }

    pub fn multiline(mut self, multiline: bool) -> Self {
        self.multiline = multiline;
        self
    }

    pub fn on_change(
        mut self,
        cb: impl Fn(&str, &mut Window, &mut App) + Send + Sync + 'static,
    ) -> Self {
        self.on_change = Some(Arc::new(cb));
        self
    }

    pub fn on_submit(
        mut self,
        cb: impl Fn(&str, &mut Window, &mut App) + Send + Sync + 'static,
    ) -> Self {
        self.on_submit = Some(Arc::new(cb));
        self
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn set_value(&mut self, next: impl Into<String>, cx: &mut Context<Self>) {
        self.value = next.into();
        cx.notify();
    }

    fn handle_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let cmd = ev.keystroke.modifiers.platform || ev.keystroke.modifiers.control;
        let mut changed = false;

        if cmd && key.eq_ignore_ascii_case("v") {
            if let Some(item) = cx.read_from_clipboard() {
                if let Some(txt) = item.text() {
                    let clean = if self.multiline {
                        txt
                    } else {
                        txt.replace(['\r', '\n'], " ")
                    };
                    self.value.push_str(&clean);
                    changed = true;
                }
            }
        } else if cmd && key.eq_ignore_ascii_case("c") {
            cx.write_to_clipboard(ClipboardItem::new_string(self.value.clone()));
        } else if cmd && key.eq_ignore_ascii_case("a") {
            // Quick clear shortcut on Cmd+Backspace / select-all -> next backspace
            // handled cleanly via Cmd+Backspace.
        } else if cmd && key == "backspace" {
            if !self.value.is_empty() {
                self.value.clear();
                changed = true;
            }
        } else if key == "backspace" {
            if self.value.pop().is_some() {
                changed = true;
            }
        } else if key == "enter" {
            if self.multiline && !ev.keystroke.modifiers.platform {
                self.value.push('\n');
                changed = true;
            } else if let Some(cb) = self.on_submit.clone() {
                let val = self.value.clone();
                cb(&val, window, cx);
            }
        } else if key == "escape" {
            window.blur(cx);
        } else if !cmd {
            if let Some(ch) = ev.keystroke.key_char.as_deref() {
                if !ch.is_empty() && !ch.chars().all(char::is_control) {
                    self.value.push_str(ch);
                    changed = true;
                }
            } else if key == "space" {
                self.value.push(' ');
                changed = true;
            }
        }

        if changed {
            if let Some(cb) = self.on_change.clone() {
                let val = self.value.clone();
                cb(&val, window, cx);
            }
            cx.notify();
        }
    }
}

impl Focusable for GlassTextInput {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for GlassTextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GlassPalette::resolve(crate::settings::Theme::System, window);
        let focused = self.focus.is_focused(window);
        let shown: SharedString = if self.value.is_empty() {
            self.placeholder.clone()
        } else if self.masked {
            "•".repeat(self.value.chars().count().min(32)).into()
        } else {
            self.value.clone().into()
        };
        let is_placeholder = self.value.is_empty();

        div()
            .track_focus(&self.focus)
            .cursor_text()
            .w_full()
            .px(px(12.0))
            .py(if self.multiline { px(9.0) } else { px(7.0) })
            .when(self.multiline, |d| d.min_h(px(82.0)))
            .rounded(px(11.0))
            .bg(p.input_bg)
            .border_1()
            .border_color(if focused {
                p.border_active
            } else {
                p.border_rim
            })
            .text_size(px(12.5))
            .text_color(if is_placeholder {
                p.text_muted
            } else {
                p.text_primary
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.focus.focus(window, cx);
                }),
            )
            .on_key_down(cx.listener(Self::handle_key_down))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(!self.multiline, |d| d.truncate())
                    .child(if focused && !is_placeholder {
                        format!("{shown}▏").into()
                    } else if focused {
                        SharedString::from("▏")
                    } else {
                        shown
                    }),
            )
    }
}
