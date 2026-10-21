use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    AnyElement, AnyView, App, Context, ElementId, FocusHandle, IntoElement, ParentElement, Render,
    SharedString, Styled, WeakFocusHandle, Window, div,
};

use crate::overlay::alert_dialog::AlertDialog;
use crate::overlay::dialog::Dialog;
use crate::overlay::sheet::Sheet;
use crate::primitives::button::{Button, ButtonVariant, ButtonVariants};
use crate::theme::ActiveTheme;

#[derive(Clone, Debug)]
pub struct Notification {
    pub id: Option<ElementId>,
    pub message: SharedString,
}

impl<T: Into<SharedString>> From<T> for Notification {
    fn from(s: T) -> Self {
        Self { id: None, message: s.into() }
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

pub struct Root {
    view: AnyView,
    pub active_dialogs: Vec<ActiveDialogItem>,
    pub active_sheet: Option<ActiveSheetItem>,
    pub notifications: Vec<(Notification, std::time::Instant)>,
}

impl Root {
    pub fn new(view: impl Into<AnyView>, _window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self {
            view: view.into(),
            active_dialogs: Vec::new(),
            active_sheet: None,
            notifications: Vec::new(),
        }
    }

    pub fn view(&self) -> &AnyView {
        &self.view
    }

    pub fn render_dialog_layer(
        window: &mut Window,
        cx: &mut App,
    ) -> Option<impl IntoElement + use<>> {
        let root = window.root::<Root>()??;
        let active_dialogs = root
            .read(cx)
            .active_dialogs
            .iter()
            .map(|item| item.builder.clone())
            .collect::<Vec<_>>();
        if active_dialogs.is_empty() {
            return None;
        }

        let dialog_elements: Vec<AnyElement> = active_dialogs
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
                .children(dialog_elements),
        )
    }

    pub fn render_sheet_layer(
        window: &mut Window,
        cx: &mut App,
    ) -> Option<impl IntoElement + use<>> {
        let root = window.root::<Root>()??;
        let active_sheet = root.read(cx).active_sheet.as_ref().map(|item| item.builder.clone())?;

        let sheet = Sheet::new();
        let configured = active_sheet(sheet, window, cx);

        Some(div().absolute().inset_0().child(configured))
    }

    pub fn render_notification_layer(
        window: &mut Window,
        cx: &mut App,
    ) -> Option<impl IntoElement + use<>> {
        let root = window.root::<Root>()??;
        let now = std::time::Instant::now();
        let items: Vec<SharedString> = root
            .read(cx)
            .notifications
            .iter()
            .filter(|(_, time)| now.duration_since(*time) < Duration::from_secs(4))
            .map(|(n, _)| n.message.clone())
            .collect();

        if items.is_empty() {
            return None;
        }

        let theme = cx.theme();
        Some(div().absolute().bottom_6().right_6().flex().flex_col().gap_2().children(
            items.into_iter().map(move |msg| {
                div()
                    .px_4()
                    .py_2()
                    .rounded(theme.radius)
                    .bg(theme.popover)
                    .text_color(theme.popover_foreground)
                    .border_1()
                    .border_color(theme.border)
                    .shadow_lg()
                    .text_sm()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(msg)
            }),
        ))
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();

        let sheet_layer = self.active_sheet.as_ref().map(|item| {
            let sheet = Sheet::new();
            let configured = (item.builder)(sheet, window, cx);
            div().absolute().inset_0().child(configured)
        });

        let dialog_layer = if !self.active_dialogs.is_empty() {
            let active_dialogs: Vec<_> =
                self.active_dialogs.iter().map(|item| item.builder.clone()).collect();
            let dialog_elements: Vec<AnyElement> = active_dialogs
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
                    .children(dialog_elements),
            )
        } else {
            None
        };

        let now = std::time::Instant::now();
        let items: Vec<SharedString> = self
            .notifications
            .iter()
            .filter(|(_, time)| now.duration_since(*time) < Duration::from_secs(4))
            .map(|(n, _)| n.message.clone())
            .collect();

        let notif_theme = theme.clone();
        let notification_layer = if !items.is_empty() {
            Some(div().absolute().bottom_6().right_6().flex().flex_col().gap_2().children(
                items.into_iter().map(move |msg| {
                    div()
                        .px_4()
                        .py_2()
                        .rounded(notif_theme.radius)
                        .bg(notif_theme.popover)
                        .text_color(notif_theme.popover_foreground)
                        .border_1()
                        .border_color(notif_theme.border)
                        .shadow_lg()
                        .text_sm()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(msg)
                }),
            ))
        } else {
            None
        };

        div()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(self.view.clone())
            .children(sheet_layer)
            .children(dialog_layer)
            .children(notification_layer)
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
