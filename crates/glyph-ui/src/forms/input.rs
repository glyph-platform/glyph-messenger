use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement,
    KeyDownEvent, ParentElement, Render, RenderOnce, SharedString, StyleRefinement, Styled,
    Window, div, px,
};

use crate::theme::ActiveTheme;

#[derive(Clone, Debug)]
pub enum InputEvent {
    Change(SharedString),
    PressEnter { secondary: bool, shift: bool },
    Focus,
    Blur,
}

pub struct InputState {
    value: String,
    placeholder: SharedString,
    focus_handle: FocusHandle,
    cursor: usize,
}

impl InputState {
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

impl EventEmitter<InputEvent> for InputState {}

impl Focusable for InputState {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for InputState {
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
            .key_context("Input")
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                let key = event.keystroke.key.as_str();
                if key == "enter" {
                    cx.emit(InputEvent::PressEnter {
                        secondary: event.keystroke.modifiers.control
                            || event.keystroke.modifiers.platform,
                        shift: event.keystroke.modifiers.shift,
                    });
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
            .items_center()
            .text_color(text_color)
            .child(display_text)
            .when(is_focused, |this| {
                this.child(div().w(px(1.5)).h(px(14.)).bg(theme.primary))
            })
    }
}

/// Modern Shadcn/UI Single-Line Input
#[derive(IntoElement)]
pub struct Input {
    state: Entity<InputState>,
    prefix: Option<AnyElement>,
    suffix: Option<AnyElement>,
    disabled: bool,
    style: StyleRefinement,
}

impl Input {
    pub fn new(state: &Entity<InputState>) -> Self {
        Self {
            state: state.clone(),
            prefix: None,
            suffix: None,
            disabled: false,
            style: StyleRefinement::default(),
        }
    }

    pub fn prefix(mut self, prefix: impl IntoElement) -> Self {
        self.prefix = Some(prefix.into_any_element());
        self
    }

    pub fn suffix(mut self, suffix: impl IntoElement) -> Self {
        self.suffix = Some(suffix.into_any_element());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn cleanable(self, _cleanable: bool) -> Self {
        self
    }

    pub fn small(self) -> Self {
        self
    }
}

impl Styled for Input {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Input {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let is_focused = self.state.read(cx).focus_handle(cx).is_focused(window);

        let mut el = div()
            .flex()
            .items_center()
            .w_full()
            .h(px(36.))
            .px_3()
            .gap_2()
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

        if let Some(prefix) = self.prefix {
            el = el.child(prefix);
        }

        el = el.child(div().flex_1().h_full().flex().items_center().child(self.state.clone()));

        if let Some(suffix) = self.suffix {
            el = el.child(suffix);
        }

        el.map(|mut el| {
            *el.style() = self.style;
            el
        })
    }
}
