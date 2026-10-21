use gpui::prelude::FluentBuilder;
use gpui::{
    App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement, Refineable,
    RenderOnce, SharedString, StatefulInteractiveElement, StyleRefinement, Styled, Window, div, px,
};
use std::rc::Rc;

use crate::icon::{Icon, IconName, IconSize};
use crate::primitives::traits::Disableable;
use crate::theme::ActiveTheme;

/// Modern Shadcn Checkbox
#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    checked: bool,
    disabled: bool,
    label: Option<SharedString>,
    description: Option<SharedString>,
    style: StyleRefinement,
    on_click: Option<Rc<dyn Fn(&bool, &mut Window, &mut App) + 'static>>,
}

impl Checkbox {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            checked: false,
            disabled: false,
            label: None,
            description: None,
            style: StyleRefinement::default(),
            on_click: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn description(mut self, desc: impl Into<SharedString>) -> Self {
        self.description = Some(desc.into());
        self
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

impl Disableable for Checkbox {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Styled for Checkbox {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Checkbox {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();

        let mut el = div()
            .id(self.id)
            .size(px(16.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.radius_sm)
            .border_1()
            .flex_shrink_0()
            .cursor_pointer();

        if self.checked {
            el = el.bg(theme.primary).border_color(theme.primary).child(
                Icon::new(IconName::Check).size(IconSize::Xs).color(theme.primary_foreground),
            );
        } else {
            el = el
                .bg(theme.background)
                .border_color(theme.border)
                .hover(|s| s.border_color(theme.ring));
        }

        if self.disabled {
            el = el.opacity(0.5).cursor_not_allowed();
        } else if let Some(on_click) = self.on_click {
            let next_state = !self.checked;
            el = el.on_click(move |_event: &ClickEvent, window, cx| {
                (on_click)(&next_state, window, cx);
            });
        }

        let box_el = el.map(|mut el| {
            el.style().refine(&self.style);
            el
        });

        if let Some(label) = self.label {
            let label_col = div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(div().text_sm().text_color(theme.foreground).child(label))
                .when_some(self.description, |this, desc| {
                    this.child(div().text_xs().text_color(theme.muted_foreground).child(desc))
                });

            div()
                .flex()
                .items_start()
                .gap_2()
                .cursor_pointer()
                .child(box_el)
                .child(label_col)
                .into_any_element()
        } else {
            box_el.into_any_element()
        }
    }
}
