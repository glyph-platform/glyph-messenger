use glyph_core::{ChatKind, PresenceStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::{Context, IntoElement, ParentElement, Styled, div, prelude::*, px};

use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn render_chat_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(active_chat) = self.active_chat() else {
            return div().into_any_element();
        };

        let title = active_chat.title.clone();
        let is_direct = active_chat.kind == ChatKind::Direct;
        let chat_mode_tag = match active_chat.chat_type {
            glyph_core::ChatType::CloudDirect => "Облако · MLS",
            glyph_core::ChatType::CloudGroup => "Облако · MLS",
            glyph_core::ChatType::P2PSecret => "Секретный P2P",
        };

        let (peer_dot_color, peer_status_text) = if is_direct {
            let peer_id = active_chat.peer.or_else(|| {
                active_chat.members.iter().copied().find(|m| Some(*m) != self.endpoint_id)
            });
            let is_online = peer_id.map(|p| self.online.contains(&p)).unwrap_or(false);
            let presence = if is_online {
                peer_id
                    .and_then(|p| self.contacts.iter().find(|c| c.endpoint_id == p).map(|c| c.presence))
                    .unwrap_or(PresenceStatus::Online)
            } else {
                PresenceStatus::Offline
            };
            match presence {
                PresenceStatus::Online => (cx.theme().chart_bullish, format!("В сети · {chat_mode_tag}")),
                PresenceStatus::Busy => (cx.theme().danger, format!("Занят · {chat_mode_tag}")),
                PresenceStatus::Away => (cx.theme().warning, format!("Отошёл · {chat_mode_tag}")),
                PresenceStatus::Offline => (cx.theme().muted_foreground, format!("Не в сети · {chat_mode_tag}")),
            }
        } else {
            (cx.theme().muted_foreground, "".to_string())
        };
        let member_count = active_chat.members.len().max(1);

        let subtitle_el = if let Some(typing) = &self.typing {
            div()
                .text_xs()
                .text_color(cx.theme().primary)
                .font_medium()
                .child(typing.clone())
                .into_any_element()
        } else if is_direct {
            h_flex()
                .gap_1()
                .items_center()
                .child(div().size(px(6.)).rounded_full().bg(peer_dot_color))
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child(peer_status_text))
                .into_any_element()
        } else {
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(format!("{member_count} участников · {chat_mode_tag}"))
                .into_any_element()
        };

        let chat_id = active_chat.id;

        h_flex()
            .h(px(56.))
            .px_4()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                h_flex()
                    .id("chat-header-user")
                    .gap_3()
                    .items_center()
                    .when(is_direct, |this_el| {
                        this_el.hover(|s| s.opacity(0.8)).on_click(cx.listener(
                            |this, _, window, cx| {
                                this.open_peer_profile(window, cx);
                            },
                        ))
                    })
                    .child(Avatar::new().name(title.clone()).small())
                    .child(
                        v_flex()
                            .child(div().text_sm().font_semibold().child(title))
                            .child(subtitle_el),
                    ),
            )
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .when(is_direct, |el| {
                        el.child(
                            Button::new("call")
                                .ghost()
                                .small()
                                .icon(IconName::Phone)
                                .tooltip(if self.call.is_idle() {
                                    "Голосовой звонок (Ctrl+Shift+E)"
                                } else {
                                    "Показать окно звонка"
                                })
                                .on_click(cx.listener(|this, _, _, cx| this.start_call(false, cx))),
                        )
                        .child(
                            Button::new("video")
                                .ghost()
                                .small()
                                .icon(IconName::Video)
                                .tooltip(if self.call.is_idle() {
                                    "Видеозвонок"
                                } else {
                                    "Показать окно звонка"
                                })
                                .on_click(cx.listener(|this, _, _, cx| this.start_call(true, cx))),
                        )
                    })
                    .child(
                        Button::new("delete-chat")
                            .ghost()
                            .small()
                            .icon(IconName::Trash)
                            .tooltip(if is_direct {
                                "Удалить диалог"
                            } else {
                                "Удалить группу"
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.confirm_delete_chat(chat_id, window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}
