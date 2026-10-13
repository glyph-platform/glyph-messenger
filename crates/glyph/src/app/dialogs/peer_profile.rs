use glyph_core::{AppCommand, PresenceStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::{ClipboardItem, Context, ParentElement, Styled, Window, div, prelude::*, px};

use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn open_peer_profile_by_id(
        &mut self,
        peer_id: glyph_core::EndpointId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let contact = self.contacts.iter().find(|c| c.endpoint_id == peer_id).cloned();
        let display_name = contact
            .as_ref()
            .map(|c| c.display_name.clone())
            .or_else(|| {
                self.chats
                    .iter()
                    .find(|c| c.peer == Some(peer_id))
                    .map(|c| c.title.clone())
            })
            .unwrap_or_else(|| peer_id.fmt_short());
        let bio = contact.as_ref().map(|c| c.bio.clone()).unwrap_or_default();
        let custom_status = contact.as_ref().map(|c| c.status.clone()).unwrap_or_default();
        let relay_url = contact.as_ref().and_then(|c| c.relay_url.clone());
        let is_online = self.online.contains(&peer_id);
        let presence = if is_online {
            contact.as_ref().map(|c| c.presence).unwrap_or(PresenceStatus::Online)
        } else {
            PresenceStatus::Offline
        };
        let last_seen_ms = contact.as_ref().map(|c| c.last_seen_ms).unwrap_or(0);
        let show_custom_status = !custom_status.trim().is_empty()
            && !crate::app::status::UserStatus::is_generic(&custom_status);
        let endpoint_full = peer_id.to_string();
        let has_contact = contact.is_some();
        let commands = self.store.commands.clone();

        window.open_dialog(cx, move |dialog, _, cx| {
            let (presence_color, presence_text) = match presence {
                PresenceStatus::Online => (cx.theme().chart_bullish, "В сети".to_string()),
                PresenceStatus::Busy => (cx.theme().danger, "Занят".to_string()),
                PresenceStatus::Away => (cx.theme().warning, "Отошёл".to_string()),
                PresenceStatus::Offline => {
                    (cx.theme().muted_foreground, crate::app::state::format_last_seen(last_seen_ms))
                }
            };
            let endpoint_full_clone = endpoint_full.clone();
            let commands_del = commands.clone();
            dialog
                .child(
                    DialogHeader::new()
                        .child(DialogTitle::new().child("Профиль собеседника"))
                        .child(
                            DialogDescription::new()
                                .child("Информация о контакте и параметрах MLS P2P соединения."),
                        ),
                )
                .child(
                    v_flex()
                        .gap_3()
                        .items_center()
                        .child(Avatar::new().name(display_name.clone()).small())
                        .child(
                            v_flex()
                                .items_center()
                                .gap_1()
                                .child(div().text_base().font_bold().child(display_name.clone()))
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .child(div().size(px(7.)).rounded_full().bg(presence_color))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(presence_color)
                                                .child(presence_text),
                                        ),
                                )
                                .when(show_custom_status, |el| {
                                    el.child(
                                        div()
                                            .text_xs()
                                            .italic()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(custom_status.clone()),
                                    )
                                }),
                        )
                        .child(
                            v_flex()
                                .w_full()
                                .gap_2()
                                .mt_2()
                                .when(!bio.is_empty(), |el| {
                                    el.child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_semibold()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("О себе"),
                                            )
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .p_2()
                                                    .rounded(cx.theme().radius)
                                                    .bg(cx.theme().muted.opacity(0.3))
                                                    .child(bio.clone()),
                                            ),
                                    )
                                })
                                .child(
                                    v_flex()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(cx.theme().muted_foreground)
                                                .child("Endpoint ID"),
                                        )
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .justify_between()
                                                .p_2()
                                                .rounded(cx.theme().radius)
                                                .bg(cx.theme().muted.opacity(0.3))
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .overflow_hidden()
                                                        .text_ellipsis()
                                                        .child(endpoint_full.clone()),
                                                )
                                                .child(
                                                    Button::new("copy-peer-endpoint")
                                                        .ghost()
                                                        .xsmall()
                                                        .icon(IconName::Copy)
                                                        .tooltip("Скопировать Endpoint ID")
                                                        .on_click(move |_, window, cx| {
                                                            cx.write_to_clipboard(
                                                                ClipboardItem::new_string(
                                                                    endpoint_full_clone.clone(),
                                                                ),
                                                            );
                                                            window.push_notification(
                                                                "Endpoint ID скопирован",
                                                                cx,
                                                            );
                                                        }),
                                                ),
                                        ),
                                )
                                .when_some(relay_url.clone(), |el, url| {
                                    el.child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_semibold()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("Relay"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .p_2()
                                                    .rounded(cx.theme().radius)
                                                    .bg(cx.theme().muted.opacity(0.3))
                                                    .child(url),
                                            ),
                                    )
                                }),
                        ),
                )
                .footer(
                    DialogFooter::new()
                        .when(has_contact, |footer| {
                            footer.child(
                                Button::new("delete-peer-contact")
                                    .danger()
                                    .outline()
                                    .label("Удалить контакт")
                                    .on_click(move |_, window, cx| {
                                        let _ = commands_del
                                            .try_send(AppCommand::DeleteContact(peer_id));
                                        window.close_dialog(cx);
                                        window.push_notification("Контакт удален", cx);
                                    }),
                            )
                        })
                        .child(
                            Button::new("peer-close")
                                .primary()
                                .label("Закрыть")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        ),
                )
        });
    }

    pub fn open_peer_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat_id) = self.active else { return };
        let Some(active_chat) = self.chats.iter().find(|c| c.id == chat_id) else { return };

        let peer_id = match active_chat.peer {
            Some(peer) => peer,
            None => {
                if let Some(p) =
                    active_chat.members.iter().copied().find(|m| Some(*m) != self.endpoint_id)
                {
                    p
                } else if let Some(p) = active_chat.members.first().copied() {
                    p
                } else {
                    return;
                }
            }
        };

        self.open_peer_profile_by_id(peer_id, window, cx);
    }
}
