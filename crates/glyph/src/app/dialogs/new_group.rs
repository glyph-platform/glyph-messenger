use std::collections::HashSet;

use glyph_core::{ContactRecord, EndpointId};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
use gpui_kit::component::form::Field;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, WindowExt, h_flex, v_flex};
use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, IntoElement, ParentElement, Render, Styled,
    Window, prelude::*, px,
};
use gpui_mvi_nav::NavFocusable;

use super::host::DialogOutput;
use super::modal_card::modal_card;

pub struct NewGroupModal {
    pub title: Entity<InputState>,
    pub contacts: Vec<ContactRecord>,
    pub selected: HashSet<EndpointId>,
    pub focus_handle: FocusHandle,
}

impl NewGroupModal {
    pub fn new(
        window: &mut Window,
        contacts: Vec<ContactRecord>,
        cx: &mut Context<Self>,
    ) -> Self {
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("Название группы…"));
        Self {
            title,
            contacts,
            selected: HashSet::new(),
            focus_handle: cx.focus_handle(),
        }
    }
}

impl EventEmitter<DialogOutput> for NewGroupModal {}

impl NavFocusable for NewGroupModal {
    fn focus_handle(&self, _cx: &App) -> Option<FocusHandle> {
        Some(self.focus_handle.clone())
    }
}

impl Render for NewGroupModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let contacts = &self.contacts;
        let selected = &self.selected;

        modal_card(cx)
            .child(
                DialogHeader::new()
                    .child(DialogTitle::new().child("Создать группу"))
                    .child(DialogDescription::new().child(
                        "Создайте защищенный групповой чат со сквозным шифрованием MLS (RFC 9420).",
                    )),
            )
            .child(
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
                    ),
            )
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("group-cancel")
                            .outline()
                            .label("Отмена")
                            .on_click(cx.listener(|_this, _, _, cx| {
                                cx.emit(DialogOutput::Close);
                            })),
                    )
                    .child(
                        Button::new("group-ok")
                            .primary()
                            .label("Создать группу")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let name = this.title.read(cx).value().trim().to_string();
                                if name.is_empty() {
                                    window.push_notification("Введите название группы", cx);
                                    return;
                                }
                                let members: Vec<_> = this.selected.iter().copied().collect();
                                if members.is_empty() {
                                    window.push_notification(
                                        "Выберите хотя бы одного участника группы",
                                        cx,
                                    );
                                    return;
                                }
                                cx.emit(DialogOutput::CreateGroup {
                                    title: name,
                                    members,
                                });
                            })),
                    ),
            )
    }
}
