use glyph_core::AppCommand;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
use gpui_kit::component::form::Field;
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, WindowExt, h_flex, v_flex};
use gpui_kit::{Context, ParentElement, Styled, Window, prelude::*, px};

use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn open_new_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.group_selected.clear();
        self.group_title.update(cx, |s, cx| s.set_value("", window, cx));
        let title = self.group_title.clone();
        let contacts = self.contacts.clone();
        let entity = cx.entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let title = title.clone();
            let entity = entity.clone();
            dialog
                .child(DialogHeader::new().child(DialogTitle::new().child("Создать группу")).child(
                    DialogDescription::new().child(
                        "Создайте защищенный групповой чат со сквозным шифрованием MLS (RFC 9420).",
                    ),
                ))
                .child(
                    v_flex()
                        .gap_3()
                        .child(
                            Field::new()
                                .label("Название группы")
                                .child(Input::new(&title).cleanable(true)),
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
                                            let entity = entity.clone();
                                            let checked =
                                                entity.read(cx).group_selected.contains(&id);
                                            h_flex()
                                                .gap_2()
                                                .items_center()
                                                .p_1()
                                                .rounded(cx.theme().radius)
                                                .hover(|s| s.bg(cx.theme().muted.opacity(0.5)))
                                                .child(
                                                    Checkbox::new(format!("m-{}", id.fmt_short()))
                                                        .label(name.clone())
                                                        .checked(checked)
                                                        .on_click(move |checked, _, cx| {
                                                            entity.update(cx, |this, cx| {
                                                                if *checked {
                                                                    this.group_selected.insert(id);
                                                                } else {
                                                                    this.group_selected.remove(&id);
                                                                }
                                                                cx.notify();
                                                            });
                                                        }),
                                                )
                                        })),
                                ),
                        ),
                )
                .footer({
                    let title = title.clone();
                    let entity = entity.clone();
                    DialogFooter::new()
                        .child(
                            Button::new("group-cancel")
                                .outline()
                                .label("Отмена")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(Button::new("group-ok").primary().label("Создать группу").on_click(
                            move |_, window, cx| {
                                let name = title.read(cx).value().to_string();
                                entity.update(cx, |this, cx| {
                                    let title = if name.trim().is_empty() {
                                        "Группа".into()
                                    } else {
                                        name.clone()
                                    };
                                    let members: Vec<_> =
                                        this.group_selected.iter().copied().collect();
                                    let _ = this
                                        .commands
                                        .try_send(AppCommand::CreateGroup { title, members });
                                    cx.notify();
                                });
                                window.close_dialog(cx);
                            },
                        ))
                })
        });
    }
}
