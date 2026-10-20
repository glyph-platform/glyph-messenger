use gpui::prelude::FluentBuilder;
use gpui::{
    App, Entity, Focusable, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    StyleRefinement, Styled, Window, div, px,
};
pub use gpui_base::input::TextareaState;

use crate::theme::ActiveTheme;

/// Modern Shadcn/UI Multi-Line Textarea
#[derive(IntoElement)]
pub struct Textarea {
    state: Entity<TextareaState>,
    disabled: bool,
    style: StyleRefinement,
}

impl Textarea {
    pub fn new(state: &Entity<TextareaState>) -> Self {
        Self {
            state: state.clone(),
            disabled: false,
            style: StyleRefinement::default(),
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn appearance(self, _appearance: bool) -> Self {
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
            el = el
                .border_color(theme.border)
                .hover(|s| s.border_color(theme.ring));
        }

        if self.disabled {
            el = el.opacity(0.5).cursor_not_allowed();
        }

        el = el.child(gpui_base::input::Textarea::new(&self.state));

        el.map(|mut el| {
            *el.style() = self.style;
            el
        })
    }
}
