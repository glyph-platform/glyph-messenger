use glyph_core::{AppCommand, InviteTicket};
use gpui_kit::assets::IconName;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
use gpui_kit::component::form::Field;
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::{Context, ParentElement, Styled, Window, div, prelude::*, px};

use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn open_add_contact(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.store.ticket_input.clone();
        let commands = self.store.commands.clone();
        let contacts = self.contacts.clone();
        input.update(cx, |s, cx| s.set_value("", window, cx));
        window.open_dialog(cx, move |dialog, _, cx| {
            let input = input.clone();
            let commands = commands.clone();
            let contacts = contacts.clone();
            dialog
                .child(
                    DialogHeader::new()
                        .child(DialogTitle::new().child("Новый чат"))
                        .child(DialogDescription::new().child(
                            "Выберите контакт для начала диалога или вставьте пригласительный билет нового собеседника."
                        )),
                )
                .child(
                    v_flex()
                        .gap_3()
                        .when(!contacts.is_empty(), |el| {
                            el.child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("Ваши контакты"),
                                    )
                                    .child(
                                        v_flex()
                                            .id("contacts-list")
                                            .gap_1()
                                            .max_h(px(160.))
                                            .overflow_y_scroll()
                                            .children(contacts.iter().map(|c| {
                                                let peer = c.endpoint_id;
                                                let name = c.display_name.clone();
                                                let cmd = commands.clone();
                                                h_flex()
                                                    .id(format!("contact-{}", peer.fmt_short()))
                                                    .gap_2()
                                                    .items_center()
                                                    .justify_between()
                                                    .p_2()
                                                    .rounded(cx.theme().radius)
                                                    .hover(|s| s.bg(cx.theme().muted.opacity(0.5)))
                                                    .child(
                                                        h_flex()
                                                            .gap_2()
                                                            .items_center()
                                                            .child(Avatar::new().name(name.clone()).small())
                                                            .child(div().text_sm().font_medium().child(name)),
                                                    )
                                                    .child(
                                                        h_flex()
                                                            .gap_1()
                                                            .items_center()
                                                            .child({
                                                                let cmd = cmd.clone();
                                                                Button::new(format!("cloud-{}", peer.fmt_short()))
                                                                    .ghost()
                                                                    .small()
                                                                    .icon(IconName::MessageSquare)
                                                                    .tooltip("Облачный чат (E2EE)")
                                                                    .on_click(move |_, window, cx| {
                                                                        let _ = cmd.try_send(AppCommand::StartDirectChat { peer });
                                                                        window.close_dialog(cx);
                                                                    })
                                                            })
                                                            .child({
                                                                let cmd = cmd.clone();
                                                                Button::new(format!("secret-{}", peer.fmt_short()))
                                                                    .ghost()
                                                                    .small()
                                                                    .icon(IconName::Lock)
                                                                    .tooltip("Секретный P2P чат")
                                                                    .on_click(move |_, window, cx| {
                                                                        let _ = cmd.try_send(AppCommand::StartSecretChat { peer });
                                                                        window.close_dialog(cx);
                                                                    })
                                                            }),
                                                    )
                                            })),
                                    ),
                            )
                        })
                        .child(
                            Field::new()
                                .label(if contacts.is_empty() {
                                    "Пригласительный билет"
                                } else {
                                    "Или вставьте пригласительный билет нового контакта"
                                })
                                .child(Input::new(&input).cleanable(true)),
                        ),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("add-cancel")
                                .outline()
                                .label("Отмена")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("add-ok")
                                .primary()
                                .label("Добавить")
                                .on_click({
                                    let input = input.clone();
                                    let commands = commands.clone();
                                    move |_, window, cx| {
                                        let raw = input.read(cx).value().trim().to_string();
                                        if raw.is_empty() {
                                            window.push_notification("Введите пригласительный билет", cx);
                                            return;
                                        }
                                        match raw.parse::<InviteTicket>() {
                                            Ok(ticket) => {
                                                let _ = commands.try_send(AppCommand::AddContact(ticket));
                                                window.close_dialog(cx);
                                            }
                                            Err(err) => {
                                                window.push_notification(format!("Неверный билет: {err}"), cx);
                                            }
                                        }
                                    }
                                }),
                        ),
                )
        });
    }
}
