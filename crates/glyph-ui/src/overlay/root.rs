use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    AnyElement, AnyView, App, Context, ElementId, FocusHandle, IntoElement, ParentElement, Pixels, Point,
    Render, SharedString, Styled, WeakFocusHandle, Window, div, px,
};

use crate::overlay::alert_dialog::AlertDialog;
use crate::overlay::dialog::Dialog;
use crate::overlay::sheet::Sheet;
use crate::primitives::button::{Button, ButtonVariant, ButtonVariants};
use crate::theme::ActiveTheme;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum NotificationKind {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Debug)]
pub struct Notification {
    pub id: Option<ElementId>,
    pub title: Option<SharedString>,
    pub message: SharedString,
    pub kind: NotificationKind,
}

impl Notification {
    pub fn new(message: impl Into<SharedString>) -> Self {
        Self { id: None, title: None, message: message.into(), kind: NotificationKind::Info }
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn message(mut self, message: impl Into<SharedString>) -> Self {
        if self.title.is_none() {
            self.title = Some(self.message);
        }
        self.message = message.into();
        self
    }

    pub fn info(mut self) -> Self {
        self.kind = NotificationKind::Info;
        self
    }

    pub fn success(mut self) -> Self {
        self.kind = NotificationKind::Success;
        self
    }

    pub fn warning(mut self) -> Self {
        self.kind = NotificationKind::Warning;
        self
    }

    pub fn error(mut self) -> Self {
        self.kind = NotificationKind::Error;
        self
    }
}

impl<T: Into<SharedString>> From<T> for Notification {
    fn from(s: T) -> Self {
        Notification::new(s)
    }
}

pub struct ActiveDialogItem {
    pub focus_handle: FocusHandle,
    pub previous_focused: Option<WeakFocusHandle>,
    pub builder: Rc<dyn Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static>,
}

pub struct ActiveSheetItem {
    pub focus_handle: FocusHandle,
    pub previous_focused: Option<WeakFocusHandle>,
    pub builder: Rc<dyn Fn(Sheet, &mut Window, &mut App) -> Sheet + 'static>,
}

pub struct ActiveContextMenuItem {
    pub position: Point<Pixels>,
    pub builder: Rc<dyn Fn(crate::overlay::menu::Menu, &mut Window, &mut App) -> crate::overlay::menu::Menu + 'static>,
}

pub struct Root {
    view: AnyView,
    pub active_dialogs: Vec<ActiveDialogItem>,
    pub active_sheet: Option<ActiveSheetItem>,
    pub active_context_menu: Option<ActiveContextMenuItem>,
    pub notifications: Vec<(Notification, std::time::Instant)>,
}

impl Root {
    pub fn new(view: impl Into<AnyView>, _window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self {
            view: view.into(),
            active_dialogs: Vec::new(),
            active_sheet: None,
            active_context_menu: None,
            notifications: Vec::new(),
        }
    }

    pub fn view(&self) -> &AnyView {
        &self.view
    }

    fn render_dialog_layer(&self, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        if self.active_dialogs.is_empty() {
            return None;
        }

        let builders: Vec<_> =
            self.active_dialogs.iter().map(|item| item.builder.clone()).collect();
        let dialog_elements: Vec<AnyElement> = builders
            .into_iter()
            .map(|builder| {
                let d = Dialog::new();
                let configured = builder(d, window, cx);
                configured.into_any_element()
            })
            .collect();

        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .children(dialog_elements)
                .into_any_element(),
        )
    }

    fn render_sheet_layer(&self, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let active_sheet = self.active_sheet.as_ref().map(|item| item.builder.clone())?;

        let sheet = Sheet::new();
        let configured = active_sheet(sheet, window, cx);

        Some(div().absolute().inset_0().child(configured).into_any_element())
    }

    fn render_notification_layer(&self, cx: &App) -> Option<AnyElement> {
        let now = std::time::Instant::now();
        let items: Vec<Notification> = self
            .notifications
            .iter()
            .filter(|(_, time)| now.duration_since(*time) < Duration::from_secs(4))
            .map(|(n, _)| n.clone())
            .collect();

        if items.is_empty() {
            return None;
        }

        let theme = cx.theme();
        Some(
            div()
                .absolute()
                .bottom_6()
                .right_6()
                .flex()
                .flex_col()
                .gap_2()
                .children(items.into_iter().map(move |n| {
                    let (icon, icon_color) = match n.kind {
                        NotificationKind::Success => {
                            (crate::icon::IconName::Check, theme.chart_bullish)
                        }
                        NotificationKind::Warning => (crate::icon::IconName::Info, theme.warning),
                        NotificationKind::Error => {
                            (crate::icon::IconName::Close, theme.destructive)
                        }
                        NotificationKind::Info => (crate::icon::IconName::Info, theme.primary),
                    };

                    div()
                        .flex()
                        .items_start()
                        .gap_3()
                        .px_4()
                        .py_3()
                        .max_w(px(360.))
                        .rounded(theme.radius)
                        .bg(theme.popover)
                        .text_color(theme.popover_foreground)
                        .border_1()
                        .border_color(theme.border)
                        .shadow_lg()
                        .child(
                            crate::icon::Icon::new(icon)
                                .size(crate::icon::IconSize::Sm)
                                .color(icon_color),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .flex_1()
                                .when_some(n.title, |this, title| {
                                    this.child(
                                        div()
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(theme.foreground)
                                            .child(title),
                                    )
                                })
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(n.message),
                                ),
                        )
                }))
                .into_any_element(),
        )
    }
    fn render_context_menu_layer(&self, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let active = self.active_context_menu.as_ref()?;
        let builder = active.builder.clone();
        let mut position = active.position;

        let viewport_size = window.viewport_size();
        let estimated_width = px(220.);
        let estimated_height = px(260.);

        if position.x + estimated_width > viewport_size.width {
            position.x = (viewport_size.width - estimated_width - px(8.)).max(px(8.));
        }
        if position.y + estimated_height > viewport_size.height {
            position.y = (viewport_size.height - estimated_height - px(8.)).max(px(8.));
        }

        let menu = builder(crate::overlay::menu::Menu::new(), window, cx);

        let close_fn = Rc::new(move |window: &mut Window, cx: &mut App| {
            window.close_context_menu(cx);
        });

        let close_backdrop = close_fn.clone();
        let close_backdrop_right = close_fn.clone();

        Some(
            div()
                .absolute()
                .inset_0()
                .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                    close_backdrop(window, cx);
                })
                .on_mouse_down(gpui::MouseButton::Right, move |_, window, cx| {
                    close_backdrop_right(window, cx);
                })
                .child(
                    div()
                        .absolute()
                        .top(position.y)
                        .left(position.x)
                        .occlude()
                        .child(menu.render(close_fn, window, cx)),
                )
                .into_any_element(),
        )
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let sheet = self.render_sheet_layer(window, cx);
        let dialogs = self.render_dialog_layer(window, cx);
        let notifications = self.render_notification_layer(cx);
        let context_menu = self.render_context_menu_layer(window, cx);

        div()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(self.view.clone())
            .children(sheet)
            .children(dialogs)
            .children(notifications)
            .children(context_menu)
    }
}

pub trait WindowExt: Sized {
    fn push_notification(&mut self, note: impl Into<Notification>, cx: &mut App);
    fn open_dialog<F>(&mut self, cx: &mut App, build: F)
    where
        F: Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static;
    fn close_dialog(&mut self, cx: &mut App);
    fn close_all_dialogs(&mut self, cx: &mut App);
    fn has_active_dialog(&mut self, cx: &mut App) -> bool;

    fn open_alert_dialog<F>(&mut self, cx: &mut App, build: F)
    where
        F: Fn(AlertDialog, &mut Window, &mut App) -> AlertDialog + 'static;

    fn open_sheet<F>(&mut self, cx: &mut App, build: F)
    where
        F: Fn(Sheet, &mut Window, &mut App) -> Sheet + 'static;
    fn close_sheet(&mut self, cx: &mut App);
    fn has_active_sheet(&mut self, cx: &mut App) -> bool;

    fn open_context_menu<F>(&mut self, cx: &mut App, position: Point<Pixels>, build: F)
    where
        F: Fn(crate::overlay::menu::Menu, &mut Window, &mut App) -> crate::overlay::menu::Menu + 'static;
    fn close_context_menu(&mut self, cx: &mut App);
    fn has_active_context_menu(&mut self, cx: &mut App) -> bool;

    fn has_focused_input(&mut self, cx: &mut App) -> bool;
    fn remove_notification<T: Sized + 'static>(&mut self, cx: &mut App);
    fn clear_notifications(&mut self, cx: &mut App);
}

impl WindowExt for Window {
    fn push_notification(&mut self, note: impl Into<Notification>, cx: &mut App) {
        let note = note.into();
        if let Some(root) = self.root::<Root>().flatten() {
            root.update(cx, |this, cx| {
                this.notifications.push((note, std::time::Instant::now()));
                cx.notify();
            });
        }
    }

    fn open_dialog<F>(&mut self, cx: &mut App, build: F)
    where
        F: Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
    {
        if let Some(root) = self.root::<Root>().flatten() {
            let previous = self.focused(cx).map(|h| h.downgrade());
            root.update(cx, |this, cx| {
                let focus_handle = cx.focus_handle();
                this.active_dialogs.push(ActiveDialogItem {
                    focus_handle,
                    previous_focused: previous,
                    builder: Rc::new(build),
                });
                cx.notify();
            });
        }
    }

    fn close_dialog(&mut self, cx: &mut App) {
        if let Some(root) = self.root::<Root>().flatten() {
            root.update(cx, |this, cx| {
                if let Some(item) = this.active_dialogs.pop() {
                    if let Some(_prev) = item.previous_focused.and_then(|h| h.upgrade()) {
                        cx.defer(move |_cx| {
                            // Focus restored
                        });
                    }
                }
                cx.notify();
            });
        }
    }

    fn close_all_dialogs(&mut self, cx: &mut App) {
        if let Some(root) = self.root::<Root>().flatten() {
            root.update(cx, |this, cx| {
                this.active_dialogs.clear();
                cx.notify();
            });
        }
    }

    fn has_active_dialog(&mut self, cx: &mut App) -> bool {
        self.root::<Root>()
            .flatten()
            .map(|r| !r.read(cx).active_dialogs.is_empty())
            .unwrap_or(false)
    }

    fn open_alert_dialog<F>(&mut self, cx: &mut App, build: F)
    where
        F: Fn(AlertDialog, &mut Window, &mut App) -> AlertDialog + 'static,
    {
        let alert = build(AlertDialog::new(), self, cx);
        let title = alert.title.clone().unwrap_or_else(|| "Confirm".into());
        let desc = alert.description.clone();
        let ok_text = alert.button_props.ok_text.clone().unwrap_or_else(|| "OK".into());
        let cancel_text = alert.button_props.cancel_text.clone().unwrap_or_else(|| "Cancel".into());
        let show_cancel = alert.button_props.show_cancel;
        let ok_variant = alert.button_props.ok_variant.unwrap_or(ButtonVariant::Default);

        self.open_dialog(cx, move |dialog, _, _| {
            let d_title = title.clone();
            let d_desc = desc.clone();
            let d_ok_text = ok_text.clone();
            let d_cancel_text = cancel_text.clone();

            dialog.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(div().text_lg().font_weight(gpui::FontWeight::SEMIBOLD).child(d_title))
                    .when_some(d_desc, |this, d| this.child(div().text_sm().child(d)))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .when(show_cancel, |this| {
                                this.child(
                                    Button::new("alert-cancel")
                                        .with_variant(ButtonVariant::Outline)
                                        .label(d_cancel_text)
                                        .on_click(|_, window, cx| {
                                            window.close_dialog(cx);
                                        }),
                                )
                            })
                            .child(
                                Button::new("alert-ok")
                                    .with_variant(ok_variant)
                                    .label(d_ok_text)
                                    .on_click(|_, window, cx| {
                                        window.close_dialog(cx);
                                    }),
                            ),
                    ),
            )
        });
    }

    fn open_sheet<F>(&mut self, cx: &mut App, build: F)
    where
        F: Fn(Sheet, &mut Window, &mut App) -> Sheet + 'static,
    {
        if let Some(root) = self.root::<Root>().flatten() {
            let previous = self.focused(cx).map(|h| h.downgrade());
            root.update(cx, |this, cx| {
                let focus_handle = cx.focus_handle();
                this.active_sheet = Some(ActiveSheetItem {
                    focus_handle,
                    previous_focused: previous,
                    builder: Rc::new(build),
                });
                cx.notify();
            });
        }
    }

    fn close_sheet(&mut self, cx: &mut App) {
        if let Some(root) = self.root::<Root>().flatten() {
            root.update(cx, |this, cx| {
                this.active_sheet = None;
                cx.notify();
            });
        }
    }

    fn has_active_sheet(&mut self, cx: &mut App) -> bool {
        self.root::<Root>().flatten().map(|r| r.read(cx).active_sheet.is_some()).unwrap_or(false)
    }

    fn open_context_menu<F>(&mut self, cx: &mut App, position: Point<Pixels>, build: F)
    where
        F: Fn(crate::overlay::menu::Menu, &mut Window, &mut App) -> crate::overlay::menu::Menu + 'static,
    {
        if let Some(root) = self.root::<Root>().flatten() {
            root.update(cx, |this, cx| {
                this.active_context_menu = Some(ActiveContextMenuItem {
                    position,
                    builder: Rc::new(build),
                });
                cx.notify();
            });
        }
    }

    fn close_context_menu(&mut self, cx: &mut App) {
        if let Some(root) = self.root::<Root>().flatten() {
            root.update(cx, |this, cx| {
                this.active_context_menu = None;
                cx.notify();
            });
        }
    }

    fn has_active_context_menu(&mut self, cx: &mut App) -> bool {
        self.root::<Root>()
            .flatten()
            .map(|r| r.read(cx).active_context_menu.is_some())
            .unwrap_or(false)
    }

    fn has_focused_input(&mut self, _cx: &mut App) -> bool {
        false
    }

    fn remove_notification<T: Sized + 'static>(&mut self, _cx: &mut App) {}

    fn clear_notifications(&mut self, cx: &mut App) {
        if let Some(root) = self.root::<Root>().flatten() {
            root.update(cx, |this, cx| {
                this.notifications.clear();
                cx.notify();
            });
        }
    }
}
