use std::collections::HashSet;

use glyph_core::{AppCommand, ContactRecord, EndpointId};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
use gpui_kit::component::form::Field;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, WindowExt, h_flex, v_flex};
use gpui_kit::{Context, Entity, ParentElement, Styled, Window, prelude::*, px};

use crate::app::state::GlyphApp;

pub struct NewGroupDialogView {
    title: Entity<InputState>,
    contacts: Vec<ContactRecord>,
    selected: HashSet<EndpointId>,
}

impl Render for NewGroupDialogView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let contacts = &self.contacts;
        let selected = &self.selected;

        v_flex()
            .gap_3()
            .child(
                Field::new()
                    .label("Название группы")
                    .child(Input::new(&self.title).cleanable(true)),
            )
            .child(
                Field::new()
                    .label("Участники")
                    .description(if contacts.is_empty() {
                        "Контакты отсутствуют. Сначала добавьте контакт."
                    } else {
                        "Выберите участников для включения в группу."
                    })
                    .child(
                        v_flex()
                            .id("group-members-list")
                            .gap_1()
                            .max_h(px(200.))
                            .overflow_y_scroll()
                            .children(contacts.iter().map(|c| {
                                let id = c.endpoint_id;
                                let name = c.display_name.clone();
                                let checked = selected.contains(&id);
                                h_flex()
                                    .id(format!("m-row-{}", id.fmt_short()))
                                    .gap_2()
                                    .items_center()
                                    .p_1_5()
                                    .rounded(cx.theme().radius)
                                    .hover(|s| s.bg(cx.theme().muted.opacity(0.5)))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.selected.contains(&id) {
                                            this.selected.remove(&id);
                                        } else {
                                            this.selected.insert(id);
                                        }
                                        cx.notify();
                                    }))
                                    .child(
                                        Checkbox::new(format!("m-{}", id.fmt_short()))
                                            .label(name)
                                            .checked(checked),
                                    )
                            })),
                    ),
            )
    }
}

impl GlyphApp {
    pub fn open_new_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.store.group_title.update(cx, |s, cx| s.set_value("", window, cx));
        let title = self.store.group_title.clone();
        let contacts = self.contacts.clone();
        let commands = self.store.commands.clone();
        let group_view =
            cx.new(|_| NewGroupDialogView { title, contacts, selected: HashSet::new() });

        window.open_dialog(cx, move |dialog, _, _| {
            let group_view = group_view.clone();
            let commands = commands.clone();
            dialog
                .child(DialogHeader::new().child(DialogTitle::new().child("Создать группу")).child(
                    DialogDescription::new().child(
                        "Создайте защищенный групповой чат со сквозным шифрованием MLS (RFC 9420).",
                    ),
                ))
                .child(group_view.clone())
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("group-cancel")
                                .outline()
                                .label("Отмена")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(Button::new("group-ok").primary().label("Создать группу").on_click(
                            move |_, window, cx| {
                                let view = group_view.read(cx);
                                let name = view.title.read(cx).value().trim().to_string();
                                if name.is_empty() {
                                    window.push_notification("Введите название группы", cx);
                                    return;
                                }
                                let members: Vec<_> = view.selected.iter().copied().collect();
                                if members.is_empty() {
                                    window.push_notification(
                                        "Выберите хотя бы одного участника группы",
                                        cx,
                                    );
                                    return;
                                }
                                let _ = commands
                                    .try_send(AppCommand::CreateGroup { title: name, members });
                                window.close_dialog(cx);
                            },
                        )),
                )
        });
    }
}
