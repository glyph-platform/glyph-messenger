use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, StyledExt, h_flex};
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StyleRefinement, Styled, Window, prelude::*,
};

/// A styled capsule container for the window title bar.
///
/// Provides the rounded pill shape, theme-aware sidebar token background,
/// border, subtle shadow, and centered flex layout.
#[derive(IntoElement)]
pub struct TitleBarCapsule {
    id: ElementId,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    tooltip: Option<SharedString>,
    cursor_pointer: bool,
}

impl TitleBarCapsule {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            style: StyleRefinement::default(),
            children: Vec::new(),
            tooltip: None,
            cursor_pointer: false,
        }
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn cursor_pointer(mut self) -> Self {
        self.cursor_pointer = true;
        self
    }
}

impl Styled for TitleBarCapsule {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for TitleBarCapsule {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for TitleBarCapsule {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        h_flex()
            .id(self.id)
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .px_2p5()
            .py_1()
            .rounded(cx.theme().radius)
            .bg(cx.theme().tokens.sidebar.opacity(0.85))
            .border_1()
            .border_color(cx.theme().border.opacity(0.45))
            .when(self.cursor_pointer, |this| {
                this.cursor_pointer().hover(|s| s.bg(cx.theme().secondary_hover))
            })
            .when_some(self.tooltip, |this, tooltip| {
                this.tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            })
            .refine_style(&self.style)
            .children(self.children)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn test_title_bar_capsule_construction() {
        let capsule = TitleBarCapsule::new("test-capsule").cursor_pointer().tooltip("Test Tooltip");
        assert_eq!(capsule.tooltip, Some(SharedString::from("Test Tooltip")));
        assert!(capsule.cursor_pointer);
    }
}
