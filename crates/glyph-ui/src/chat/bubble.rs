use gpui::prelude::*;
use gpui::{AnyElement, IntoElement, ParentElement, RenderOnce, Styled, div, px};

use crate::theme::ActiveTheme;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BubbleVariant {
    #[default]
    Default,
    Secondary,
    Tinted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MessageAlignment {
    #[default]
    Start,
    End,
}

#[derive(IntoElement, Default)]
pub struct Bubble {
    alignment: MessageAlignment,
    variant: BubbleVariant,
    children: Vec<AnyElement>,
}

impl Bubble {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn alignment(mut self, alignment: MessageAlignment) -> Self {
        self.alignment = alignment;
        self
    }

    pub fn with_variant(mut self, variant: BubbleVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }
}

impl RenderOnce for Bubble {
    fn render(self, _window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let theme = cx.theme();
        let is_end = matches!(self.alignment, MessageAlignment::End);

        let bg_color = match self.variant {
            BubbleVariant::Tinted => theme.primary.opacity(0.15),
            BubbleVariant::Secondary => theme.muted,
            BubbleVariant::Default => theme.card,
        };

        div()
            .flex()
            .w_full()
            .when(is_end, |this| this.justify_end())
            .when(!is_end, |this| this.justify_start())
            .child(
                div()
                    .max_w(px(540.))
                    .px_3p5()
                    .py_2p5()
                    .rounded_2xl()
                    .when(is_end, |this| this.rounded_br(px(4.)))
                    .when(!is_end, |this| this.rounded_bl(px(4.)))
                    .bg(bg_color)
                    .border_1()
                    .border_color(theme.border.opacity(0.6))
                    .text_sm()
                    .text_color(theme.foreground)
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .children(self.children),
            )
    }
}
