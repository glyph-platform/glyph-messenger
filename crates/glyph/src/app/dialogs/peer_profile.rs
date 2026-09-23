use glyph_core::PresenceStatus;
use gpui_kit::assets::IconName;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::{ClipboardItem, Context, ParentElement, Styled, Window, div, prelude::*, px};

use crate::app::state::GlyphApp;

impl GlyphApp {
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

        let contact = self.contacts.iter().find(|c| c.endpoint_id == peer_id).cloned();
        let display_name = contact
            .as_ref()
            .map(|c| c.display_name.clone())
            .unwrap_or_else(|| active_chat.title.clone());
        let bio = contact.as_ref().map(|c| c.bio.clone()).unwrap_or_default();
        let custom_status = contact.as_ref().map(|c| c.status.clone()).unwrap_or_default();
        let relay_url = contact.as_ref().and_then(|c| c.relay_url.clone());
        let is_online = self.online.contains(&peer_id)
            || contact
                .as_ref()
                .map(|c| c.presence == PresenceStatus::Online || c.presence == PresenceStatus::Busy)
                .unwrap_or(false);
        let endpoint_full = peer_id.to_string();

        window.open_dialog(cx, move |dialog, _, cx| {
            let endpoint_full_clone = endpoint_full.clone();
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
                                        .child(div().size(px(7.)).rounded_full().bg(if is_online {
                                            cx.theme().chart_bullish
                                        } else {
                                            cx.theme().muted_foreground
                                        }))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(if is_online {
                                                    cx.theme().chart_bullish
                                                } else {
                                                    cx.theme().muted_foreground
                                                })
                                                .child(if is_online {
                                                    "В сети"
                                                } else {
                                                    "Не в сети"
                                                }),
                                        ),
                                )
                                .when(!custom_status.is_empty(), |el| {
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
                    DialogFooter::new().child(
                        Button::new("peer-close")
                            .primary()
                            .label("Закрыть")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
                )
        });
    }
}
