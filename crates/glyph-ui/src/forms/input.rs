use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Entity, Focusable, InteractiveElement, IntoElement, ParentElement, Refineable,
    RenderOnce, SharedString, StatefulInteractiveElement, StyleRefinement, Styled, Window, div, px,
};
pub use gpui_base::input::{InputEvent, InputState};

use crate::primitives::traits::Disableable;
use crate::theme::ActiveTheme;

/// Modern Shadcn/UI Single-Line Input
#[derive(IntoElement)]
pub struct Input {
    state: Entity<InputState>,
    prefix: Option<AnyElement>,
    suffix: Option<AnyElement>,
    disabled: bool,
    cleanable: bool,
    is_small: bool,
    accessibility_label: Option<SharedString>,
    style: StyleRefinement,
}

impl Input {
    pub fn new(state: &Entity<InputState>) -> Self {
        Self {
            state: state.clone(),
            prefix: None,
            suffix: None,
            disabled: false,
            cleanable: false,
            is_small: false,
            accessibility_label: None,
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

    pub fn cleanable(mut self, cleanable: bool) -> Self {
        self.cleanable = cleanable;
        self
    }

    pub fn small(mut self) -> Self {
        self.is_small = true;
        self
    }

    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }
}

impl Disableable for Input {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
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
        self.state.update(cx, |state, cx| {
            if state.presentation().is_disabled() != self.disabled {
                state.set_disabled(self.disabled, cx);
            }
        });
        let theme = cx.theme();
        let is_focused = self.state.read(cx).focus_handle(cx).is_focused(window);

        let (h, px_padding, text_size) = if self.is_small {
            (px(28.), px(8.), gpui::rems(0.75))
        } else {
            (px(36.), px(12.), gpui::rems(0.875))
        };

        let mut el = div()
            .flex()
            .items_center()
            .w_full()
            .h(h)
            .px(px_padding)
            .gap_2()
            .rounded(theme.radius)
            .border_1()
            .bg(theme.background)
            .text_color(theme.foreground)
            .text_size(text_size);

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

        el = el.child(
            div()
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .child(gpui_base::input::Input::new(&self.state)),
        );

        let is_empty = self.state.read(cx).value().is_empty();
        if self.cleanable && !is_empty && !self.disabled {
            let state = self.state.clone();
            el = el.child(
                div()
                    .id("input-clear-btn")
                    .cursor_pointer()
                    .text_color(theme.muted_foreground)
                    .hover(|s| s.text_color(theme.foreground))
                    .on_click(move |_, window, cx| {
                        state.update(cx, |s, cx| {
                            s.set_value("", window, cx);
                        });
                    })
                    .child(
                        crate::icon::Icon::new(crate::icon::IconName::Close)
                            .size(crate::icon::IconSize::Xs),
                    ),
            );
        }

        if let Some(suffix) = self.suffix {
            el = el.child(suffix);
        }

        let el = el.map(|mut el| {
            el.style().refine(&self.style);
            el
        });

        let mut control = gpui_base::input::InputBase::new(("glyph-input", self.state.entity_id()))
            .track_focus(&self.state.read(cx).focus_handle(cx))
            .disabled(self.disabled)
            .child(el);
        if let Some(label) = self.accessibility_label {
            control = control.accessibility_label(label);
        }
        control
    }
}
