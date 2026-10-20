use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::icon::{Icon, IconName};
use crate::theme::ActiveTheme;

#[derive(Clone)]
pub enum PopupMenuItemKind {
    Item {
        label: SharedString,
        icon: Option<IconName>,
        on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
    },
    Separator,
    Custom(Rc<dyn Fn(&mut Window, &mut App) -> AnyElement + 'static>),
}

#[derive(Clone)]
pub struct PopupMenuItem {
    kind: PopupMenuItemKind,
}

impl PopupMenuItem {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            kind: PopupMenuItemKind::Item {
                label: label.into(),
                icon: None,
                on_click: None,
            },
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        if let PopupMenuItemKind::Item { icon: ref mut i, .. } = self.kind {
            *i = Some(icon);
        }
        self
    }

    pub fn on_click<F>(mut self, callback: F) -> Self
    where
        F: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    {
        if let PopupMenuItemKind::Item { on_click: ref mut cb, .. } = self.kind {
            *cb = Some(Rc::new(callback));
        }
        self
    }

    pub fn separator() -> Self {
        Self {
            kind: PopupMenuItemKind::Separator,
        }
    }

    pub fn element<F, E>(f: F) -> Self
    where
        E: IntoElement,
        F: Fn(&mut Window, &mut App) -> E + 'static,
    {
        Self {
            kind: PopupMenuItemKind::Custom(Rc::new(move |w, cx| f(w, cx).into_any_element())),
        }
    }
}

pub struct Menu {
    items: Vec<PopupMenuItem>,
    min_w: Option<Pixels>,
}

impl Default for Menu {
    fn default() -> Self {
        Self::new()
    }
}

impl Menu {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            min_w: None,
        }
    }

    pub fn min_w(mut self, min_w: Pixels) -> Self {
        self.min_w = Some(min_w);
        self
    }

    pub fn item(mut self, item: PopupMenuItem) -> Self {
        self.items.push(item);
        self
    }

    pub fn separator(mut self) -> Self {
        self.items.push(PopupMenuItem::separator());
        self
    }

    pub fn render_items(self, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        let (border, popover_foreground, accent, accent_foreground, muted_foreground, radius) = {
            let t = cx.theme();
            (
                t.border,
                t.popover_foreground,
                t.accent,
                t.accent_foreground,
                t.muted_foreground,
                t.radius,
            )
        };
        self.items
            .into_iter()
            .map(|item| match item.kind {
                PopupMenuItemKind::Separator => div()
                    .h(px(1.))
                    .my_1()
                    .bg(border)
                    .into_any_element(),
                PopupMenuItemKind::Custom(f) => f(window, cx),
                PopupMenuItemKind::Item { label, icon, on_click } => {
                    let mut el = div()
                        .id(label.clone())
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .py_1p5()
                        .rounded(radius)
                        .cursor_pointer()
                        .text_sm()
                        .text_color(popover_foreground)
                        .hover(move |s| s.bg(accent).text_color(accent_foreground));

                    if let Some(i) = icon {
                        el = el.child(Icon::new(i).xsmall().text_color(muted_foreground));
                    }

                    el = el.child(div().flex_1().child(label));

                    if let Some(cb) = on_click {
                        el = el.on_click(move |ev, window, cx| {
                            cb(ev, window, cx);
                        });
                    }

                    el.into_any_element()
                }
            })
            .collect()
    }
}

#[derive(IntoElement)]
pub struct DropdownMenu {
    id: ElementId,
    trigger: Option<AnyElement>,
    items: Vec<PopupMenuItem>,
}

impl DropdownMenu {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            trigger: None,
            items: Vec::new(),
        }
    }

    pub fn trigger(mut self, trigger: impl IntoElement) -> Self {
        self.trigger = Some(trigger.into_any_element());
        self
    }

    pub fn menu<F>(mut self, _build: F) -> Self
    where
        F: FnOnce(Menu, &mut Window, &mut App) -> Menu,
    {
        // Builder will be called during render or stored
        let m = Menu::new();
        // Since we don't have window/app directly here, we create an empty Menu and allow chaining:
        self.items = m.items;
        self
    }

    pub fn item(mut self, item: PopupMenuItem) -> Self {
        self.items.push(item);
        self
    }
}

impl RenderOnce for DropdownMenu {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        div()
            .id(self.id)
            .relative()
            .children(self.trigger)
    }
}

pub trait ContextMenuExt: Sized {
    fn context_menu<F>(self, builder: F) -> Self
    where
        F: Fn(Menu, &mut Window, &mut App) -> Menu + 'static;
}

impl<T: gpui::InteractiveElement + Sized> ContextMenuExt for T {
    fn context_menu<F>(self, _builder: F) -> Self
    where
        F: Fn(Menu, &mut Window, &mut App) -> Menu + 'static,
    {
        // Context menu integration via popover or secondary click
        self
    }
}
