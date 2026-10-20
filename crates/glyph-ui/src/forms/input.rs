use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Entity, Focusable, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    StyleRefinement, Styled, Window, div, px,
};
pub use gpui_base::input::{InputEvent, InputState};

use crate::theme::ActiveTheme;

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
            el = el
                .border_color(theme.border)
                .hover(|s| s.border_color(theme.ring));
        }

        if self.disabled {
            el = el.opacity(0.5).cursor_not_allowed();
        }

        if let Some(prefix) = self.prefix {
            el = el.child(prefix);
        }

        el = el.child(
            div()
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .child(gpui_base::input::Input::new(&self.state)),
        );

        if let Some(suffix) = self.suffix {
            el = el.child(suffix);
        }

        el.map(|mut el| {
            *el.style() = self.style;
            el
        })
    }
}
