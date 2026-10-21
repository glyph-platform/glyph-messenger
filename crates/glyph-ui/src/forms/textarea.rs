use gpui::prelude::*;
use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, KeyDownEvent,
    ParentElement, Render, RenderOnce, SharedString, StyleRefinement, Styled, Window, div, px,
};

use crate::forms::input::InputEvent;
use crate::theme::ActiveTheme;

pub struct TextareaState {
    value: String,
    placeholder: SharedString,
    focus_handle: FocusHandle,
    cursor: usize,
}

impl TextareaState {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            value: String::new(),
            placeholder: SharedString::default(),
            focus_handle: cx.focus_handle(),
            cursor: 0,
        }
    }

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.placeholder = placeholder.into();
        cx.notify();
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn set_value(
        &mut self,
        val: impl Into<String>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.value = val.into();
        self.cursor = self.value.len();
        cx.notify();
    }

    pub fn focus_handle(&self, _cx: &App) -> &FocusHandle {
        &self.focus_handle
    }

    pub fn focus(&self, window: &mut Window, _cx: &mut App) {
        window.focus(&self.focus_handle);
    }
}

impl EventEmitter<InputEvent> for TextareaState {}

impl Focusable for TextareaState {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TextareaState {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_focused = self.focus_handle.is_focused(window);
        let theme = cx.theme();
        let display_text = if self.value.is_empty() {
            self.placeholder.clone()
        } else {
            SharedString::from(self.value.clone())
        };
        let text_color = if self.value.is_empty() {
            theme.muted_foreground
        } else {
            theme.foreground
        };

        div()
            .track_focus(&self.focus_handle)
            .key_context("Textarea")
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                let key = event.keystroke.key.as_str();
                if key == "enter" {
                    if event.keystroke.modifiers.shift {
                        this.value.insert(this.cursor, '\n');
                        this.cursor += 1;
                        cx.emit(InputEvent::Change(this.value.clone().into()));
                        cx.notify();
                    } else {
                        cx.emit(InputEvent::PressEnter {
                            secondary: event.keystroke.modifiers.control
                                || event.keystroke.modifiers.platform,
                            shift: false,
                        });
                    }
                } else if key == "backspace" {
                    if this.cursor > 0 && this.cursor <= this.value.len() {
                        this.value.remove(this.cursor - 1);
                        this.cursor -= 1;
                        cx.emit(InputEvent::Change(this.value.clone().into()));
                        cx.notify();
                    }
                } else if let Some(key_char) = &event.keystroke.key_char {
                    this.value.insert_str(this.cursor, key_char);
                    this.cursor += key_char.len();
                    cx.emit(InputEvent::Change(this.value.clone().into()));
                    cx.notify();
                } else if key.chars().count() == 1
                    && !event.keystroke.modifiers.control
                    && !event.keystroke.modifiers.platform
                {
                    let ch = key.chars().next().unwrap();
                    this.value.insert(this.cursor, ch);
                    this.cursor += ch.len_utf8();
                    cx.emit(InputEvent::Change(this.value.clone().into()));
                    cx.notify();
                }
            }))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.focus(&this.focus_handle);
                    cx.notify();
                }),
            )
            .size_full()
            .flex()
            .items_start()
            .text_color(text_color)
            .child(display_text)
            .when(is_focused, |this| {
                this.child(div().w(px(1.5)).h(px(14.)).bg(theme.primary))
            })
    }
}

/// Modern Shadcn/UI Multi-Line Textarea
#[derive(IntoElement)]
pub struct Textarea {
    state: Entity<TextareaState>,
    disabled: bool,
    appearance: bool,
    style: StyleRefinement,
}

impl Textarea {
    pub fn new(state: &Entity<TextareaState>) -> Self {
        Self {
            state: state.clone(),
            disabled: false,
            appearance: true,
            style: StyleRefinement::default(),
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn appearance(mut self, appearance: bool) -> Self {
        self.appearance = appearance;
        self
    }
}

impl Styled for Textarea {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Textarea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let is_focused = self.state.read(cx).focus_handle(cx).is_focused(window);

        if !self.appearance {
            return div().w_full().child(self.state.clone());
        }

        let mut el = div()
            .flex()
            .flex_col()
            .w_full()
            .min_h(px(64.))
            .p_2()
            .rounded(theme.radius)
            .border_1()
            .bg(theme.background)
            .text_color(theme.foreground)
            .text_sm();

        if is_focused {
            el = el.border_color(theme.ring);
        } else {
            el = el.border_color(theme.border).hover(|s| s.border_color(theme.ring));
        }

        if self.disabled {
            el = el.opacity(0.5).cursor_not_allowed();
        }

        el = el.child(self.state.clone());

        el.map(|mut el| {
            *el.style() = self.style;
            el
        })
    }
}
