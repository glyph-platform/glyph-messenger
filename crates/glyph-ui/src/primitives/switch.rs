use gpui::prelude::FluentBuilder;
use gpui::{
    App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement, Refineable,
    RenderOnce, StatefulInteractiveElement, StyleRefinement, Styled, Window, div, px,
};
use std::rc::Rc;

use crate::primitives::traits::Disableable;
use crate::theme::ActiveTheme;

/// Modern Shadcn Switch
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    checked: bool,
    disabled: bool,
    style: StyleRefinement,
    on_click: Option<Rc<dyn Fn(&bool, &mut Window, &mut App) + 'static>>,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            checked: false,
            disabled: false,
            style: StyleRefinement::default(),
            on_click: None,
        }
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    pub fn on_change(self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_click(handler)
    }
}

impl Disableable for Switch {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Styled for Switch {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Switch {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();

        let thumb = div().size(px(16.)).rounded_full().bg(theme.background);

        let mut el = div()
            .id(self.id)
            .w(px(36.))
            .h(px(20.))
            .rounded_full()
            .flex()
            .items_center()
            .px(px(2.))
            .cursor_pointer()
            .flex_shrink_0();

        if self.checked {
            el = el.bg(theme.primary).justify_end();
        } else {
            el = el.bg(theme.input).justify_start();
        }

        if self.disabled {
            el = el.opacity(0.5).cursor_not_allowed();
        } else if let Some(on_click) = self.on_click {
            let next_state = !self.checked;
            el = el.on_click(move |_event: &ClickEvent, window, cx| {
                (on_click)(&next_state, window, cx);
            });
        }

        el.child(thumb).map(|mut el| {
            el.style().refine(&self.style);
            el
        })
    }
}
