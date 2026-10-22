use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    Anchor, AnyElement, App, ClickEvent, ElementId, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::icon::{Icon, IconName};
use crate::theme::ActiveTheme;

#[derive(Clone)]
pub enum PopupMenuItemKind {
    Item {
        label: SharedString,
        icon: Option<IconName>,
        checked: Option<bool>,
        on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
    },
    Separator,
    Custom(Rc<dyn Fn(&mut Window, &mut App) -> AnyElement + 'static>),
}

#[derive(Clone)]
pub struct PopupMenuItem {
    pub(crate) kind: PopupMenuItemKind,
}

impl PopupMenuItem {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            kind: PopupMenuItemKind::Item {
                label: label.into(),
                icon: None,
                checked: None,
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

    pub fn checked(mut self, checked: bool) -> Self {
        if let PopupMenuItemKind::Item { checked: ref mut c, .. } = self.kind {
            *c = Some(checked);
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
        Self { kind: PopupMenuItemKind::Separator }
    }

    pub fn element<F, E>(f: F) -> Self
    where
        E: IntoElement,
        F: Fn(&mut Window, &mut App) -> E + 'static,
    {
        Self { kind: PopupMenuItemKind::Custom(Rc::new(move |w, cx| f(w, cx).into_any_element())) }
    }
}

pub struct Menu {
    items: Vec<PopupMenuItem>,
    min_w: Option<Pixels>,
    scrollable: bool,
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
            scrollable: false,
        }
    }

    pub fn min_w(mut self, min_w: Pixels) -> Self {
        self.min_w = Some(min_w);
        self
    }

    pub fn scrollable(mut self, scrollable: bool) -> Self {
        self.scrollable = scrollable;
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

    pub fn render(
        self,
        close_fn: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let min_w = self.min_w.unwrap_or(px(180.));
        let scrollable = self.scrollable;

        let items = self.render_items_internal(Some(close_fn), window, cx);
        let theme = cx.theme();

        let mut el = div()
            .id("menu-dropdown-content")
            .flex()
            .flex_col()
            .p_1()
            .gap_0p5()
            .min_w(min_w)
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .shadow_md();

        if scrollable {
            el = el.max_h(px(280.)).overflow_y_scroll();
        }

        el.children(items).into_any_element()
    }

    pub fn render_items(self, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        self.render_items_internal(None, window, cx)
    }

    fn render_items_internal(
        self,
        close_fn: Option<Rc<dyn Fn(&mut Window, &mut App) + 'static>>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let (border, popover_foreground, accent, accent_foreground, muted_foreground, primary, radius) = {
            let t = cx.theme();
            (
                t.border,
                t.popover_foreground,
                t.accent,
                t.accent_foreground,
                t.muted_foreground,
                t.primary,
                t.radius_sm,
            )
        };
        self.items
            .into_iter()
            .map(|item| match item.kind {
                PopupMenuItemKind::Separator => {
                    div().h(px(1.)).my_1().bg(border).into_any_element()
                }
                PopupMenuItemKind::Custom(f) => f(window, cx),
                PopupMenuItemKind::Item { label, icon, checked, on_click } => {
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

                    if let Some(is_checked) = checked {
                        if is_checked {
                            el = el.child(
                                Icon::new(IconName::Check)
                                    .xsmall()
                                    .text_color(primary),
                            );
                        } else {
                            el = el.child(div().size(px(14.)));
                        }
                    }

                    if let Some(i) = icon {
                        el = el.child(Icon::new(i).xsmall().text_color(muted_foreground));
                    }

                    el = el.child(div().flex_1().child(label));

                    let close = close_fn.clone();
                    if let Some(cb) = on_click {
                        el = el.on_click(move |ev, window, cx| {
                            cb(ev, window, cx);
                            if let Some(close) = close.as_ref() {
                                close(window, cx);
                            }
                        });
                    } else if let Some(close) = close {
                        el = el.on_click(move |_ev, window, cx| {
                            close(window, cx);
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
    anchor: Anchor,
    trigger: Option<AnyElement>,
    items: Vec<PopupMenuItem>,
    min_w: Option<Pixels>,
    scrollable: bool,
    builder: Option<Rc<dyn Fn(Menu, &mut Window, &mut App) -> Menu + 'static>>,
}

impl DropdownMenu {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            anchor: Anchor::TopLeft,
            trigger: None,
            items: Vec::new(),
            min_w: None,
            scrollable: false,
            builder: None,
        }
    }

    pub fn anchor(mut self, anchor: impl Into<Anchor>) -> Self {
        self.anchor = anchor.into();
        self
    }

    pub fn trigger(mut self, trigger: impl IntoElement) -> Self {
        self.trigger = Some(trigger.into_any_element());
        self
    }

    pub fn min_w(mut self, min_w: Pixels) -> Self {
        self.min_w = Some(min_w);
        self
    }

    pub fn scrollable(mut self, scrollable: bool) -> Self {
        self.scrollable = scrollable;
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

    pub fn menu<F>(mut self, builder: F) -> Self
    where
        F: Fn(Menu, &mut Window, &mut App) -> Menu + 'static,
    {
        self.builder = Some(Rc::new(builder));
        self
    }
}

impl RenderOnce for DropdownMenu {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let trigger = self.trigger.unwrap_or_else(|| div().into_any_element());
        let items = self.items;
        let min_w = self.min_w;
        let scrollable = self.scrollable;
        let builder = self.builder;

        gpui_base::Popover::new(self.id)
            .anchor(self.anchor)
            .offset(px(4.))
            .trigger_with(move |_is_open, _window, _cx| trigger)
            .content(move |_state, window, cx| {
                let popover_entity = cx.entity().downgrade();
                let close_fn = Rc::new(move |window: &mut Window, cx: &mut App| {
                    if let Some(popover) = popover_entity.upgrade() {
                        popover.update(cx, |state, cx| {
                            state.dismiss(window, cx);
                        });
                    }
                });

                let mut menu = Menu::new();
                if let Some(w) = min_w {
                    menu = menu.min_w(w);
                }
                if scrollable {
                    menu = menu.scrollable(true);
                }
                for item in items {
                    menu = menu.item(item);
                }
                if let Some(b) = builder {
                    menu = b(menu, window, cx);
                }
                menu.render(close_fn, window, cx)
            })
    }
}

pub trait ContextMenuExt: Sized {
    fn context_menu<F>(self, builder: F) -> Self
    where
        F: Fn(Menu, &mut Window, &mut App) -> Menu + 'static;
}

impl<T: gpui::InteractiveElement + Sized> ContextMenuExt for T {
    fn context_menu<F>(self, builder: F) -> Self
    where
        F: Fn(Menu, &mut Window, &mut App) -> Menu + 'static,
    {
        let builder = Rc::new(builder);
        self.on_mouse_down(gpui::MouseButton::Right, move |event, window, cx| {
            cx.stop_propagation();
            use crate::overlay::root::WindowExt;
            window.open_context_menu(cx, event.position, {
                let builder = builder.clone();
                move |m, w, cx| builder(m, w, cx)
            });
        })
    }
}
