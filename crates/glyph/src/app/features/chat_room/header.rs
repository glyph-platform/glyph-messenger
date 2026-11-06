use glyph_core::{ChatKind, ChatType, PresenceStatus};
use gpui::{
    AnyElement, ClipboardItem, Context, IntoElement, ParentElement, Styled, div, prelude::*, px,
};
use gpui_transit::MviContextExt;
use lawn_ui::IconName;
use lawn_ui::avatar::Avatar;
use lawn_ui::button::Button;
use lawn_ui::menu::PopupMenuItem;
use lawn_ui::tooltip::Tooltip;
use lawn_ui::{ActiveTheme, Icon, StyledExt, WindowExt, h_flex, v_flex};

use super::room::{ChatRoomFeature, ChatRoomIntent, ChatRoomOutput};
use crate::app::state::format_last_seen;

impl ChatRoomFeature {
    /// Keeps the conversation identity and its frequent commands on one surface.
    pub fn render_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().clone();
        let active_chat = &self.state.chat;
        let raw_title = &active_chat.title;
        let title = raw_title.strip_prefix("🔒 ").unwrap_or(raw_title).to_string();
        let is_direct = active_chat.kind == ChatKind::Direct;
        let is_secret = active_chat.chat_type == ChatType::P2PSecret;
        let member_count = active_chat.members.len().max(1);

        let (peer_dot_color, peer_status_text, peer_avatar) = if is_direct {
            let peer_id = active_chat.peer.or_else(|| {
                active_chat.members.iter().copied().find(|m| Some(*m) != self.state.my_id)
            });
            let is_online = peer_id.map(|p| self.state.online.contains(&p)).unwrap_or(false);
            let contact =
                peer_id.and_then(|p| self.state.contacts.iter().find(|c| c.endpoint_id == p));
            let presence = if is_online {
                contact.map(|c| c.presence).unwrap_or(PresenceStatus::Online)
            } else {
                PresenceStatus::Offline
            };
            let avatar = contact
                .and_then(|c| c.avatar_hash.and_then(|h| self.state.media.get(&h.0).cloned()));
            let (color, text) = match presence {
                PresenceStatus::Online => (cx.theme().chart_bullish, "В сети".to_string()),
                PresenceStatus::Busy => (cx.theme().danger, "Занят".to_string()),
                PresenceStatus::Away => (cx.theme().warning, "Отошёл".to_string()),
                PresenceStatus::Offline => {
                    let last_seen_ms = contact.map(|c| c.last_seen_ms).unwrap_or(0);
                    (cx.theme().muted_foreground, format_last_seen(last_seen_ms))
                }
            };
            (color, text, avatar)
        } else {
            (cx.theme().muted_foreground, "".to_string(), None)
        };

        let subtitle_el = if let Some(typing) = &self.state.typing {
            div()
                .text_xs()
                .text_color(cx.theme().primary)
                .font_medium()
                .truncate()
                .min_w_0()
                .child(format!("{typing} печатает…"))
                .into_any_element()
        } else if is_direct {
            h_flex()
                .gap_1_5()
                .items_center()
                .min_w_0()
                .child(div().size(px(6.)).rounded_full().flex_shrink_0().bg(peer_dot_color))
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .truncate()
                        .min_w_0()
                        .child(peer_status_text),
                )
                .into_any_element()
        } else {
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .truncate()
                .min_w_0()
                .child(format!("{member_count} участников"))
                .into_any_element()
        };

        let security_badge = if is_secret {
            h_flex()
                .id("security-badge-p2p")
                .flex_shrink_0()
                .gap_1()
                .items_center()
                .px_1p5()
                .py_0p5()
                .rounded(cx.theme().radius)
                .bg(cx.theme().primary.opacity(0.12))
                .tooltip(|window, cx| {
                    Tooltip::new("Секретный P2P чат (сообщения не сохраняются на сервере)")
                        .build(window, cx)
                })
                .child(Icon::new(IconName::Lock).xsmall().text_color(cx.theme().primary))
                .child(div().text_xs().font_medium().text_color(cx.theme().primary).child("P2P"))
        } else {
            h_flex()
                .id("security-badge-mls")
                .flex_shrink_0()
                .gap_1()
                .items_center()
                .px_1p5()
                .py_0p5()
                .rounded(cx.theme().radius)
                .bg(cx.theme().muted.opacity(0.5))
                .tooltip(|window, cx| {
                    Tooltip::new("Сквозное шифрование MLS (RFC 9420)").build(window, cx)
                })
                .child(Icon::new(IconName::Shield).xsmall().text_color(cx.theme().chart_bullish))
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(cx.theme().muted_foreground)
                        .child("MLS"),
                )
        };

        let dispatcher = cx.dispatcher();

        let avatar_el = Avatar::new()
            .name(title.clone())
            .lg()
            .when_some(peer_avatar, |avatar, path| avatar.image(path))
            .when(is_direct, |avatar| avatar.status_color(peer_dot_color));

        h_flex()
            .w_full()
            .flex_shrink_0()
            .min_h(gpui::rems(80. / 14.))
            .py_3()
            .px_4()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                Button::new("chat-room-header-clickable")
                    .ghost()
                    .text_left()
                    .accessibility_label(format!("Информация: {title}"))
                    .h_auto()
                    .px_0()
                    .py_0()
                    .justify_start()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .items_center()
                    .cursor_default()
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.state.chat.kind == ChatKind::Direct {
                            let peer = this.state.chat.peer.or_else(|| {
                                this.state
                                    .chat
                                    .members
                                    .iter()
                                    .copied()
                                    .find(|m| Some(*m) != this.state.my_id)
                            });
                            if let Some(p) = peer {
                                cx.emit(ChatRoomOutput::OpenPeerProfile(p));
                            }
                        } else {
                            cx.emit(ChatRoomOutput::OpenGroupInfo(this.state.chat.id));
                        }
                    }))
                    .child(avatar_el)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .gap_1_5()
                                    .items_center()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_size(gpui::rems(18. / 14.))
                                            .font_semibold()
                                            .text_color(cx.theme().foreground)
                                            .truncate()
                                            .min_w_0()
                                            .child(title),
                                    )
                                    .child(security_badge),
                            )
                            .child(subtitle_el),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_1()
                    .items_center()
                    .when(is_direct || active_chat.kind == ChatKind::Group, |el| {
                        let disp_call = dispatcher.clone();
                        let disp_menu = dispatcher.clone();
                        el.child(
                            h_flex()
                                .id("btn-call-split")
                                .items_center()
                                .rounded_full()
                                .border_1()
                                .border_color(cx.theme().border)
                                .bg(cx.theme().background)
                                .overflow_hidden()
                                .child(
                                    Button::new("btn-call-audio")
                                        .ghost()
                                        .h(gpui::rems(36. / 14.))
                                        .px_3()
                                        .rounded_none()
                                        .icon(IconName::Phone)
                                        .label("Звонок")
                                        .tooltip("Аудиозвонок (Ctrl+Shift+E)")
                                        .on_click(
                                            disp_call.on_click(ChatRoomIntent::StartCall {
                                                video: false,
                                            }),
                                        ),
                                )
                                .child(
                                    div()
                                        .w(px(1.))
                                        .h(gpui::rems(18. / 14.))
                                        .bg(cx.theme().border)
                                        .flex_shrink_0(),
                                )
                                .child(
                                    Button::new("btn-call-dropdown")
                                        .ghost()
                                        .h(gpui::rems(36. / 14.))
                                        .px_2()
                                        .rounded_none()
                                        .icon(IconName::ChevronDown)
                                        .tooltip("Параметры звонка")
                                        .dropdown_menu({
                                            let disp = disp_menu.clone();
                                            move |menu, _, _| {
                                                let d_video = disp.clone();
                                                let d_audio = disp.clone();
                                                menu.item(
                                                    PopupMenuItem::new("Видеозвонок")
                                                        .icon(IconName::Video)
                                                        .on_click(d_video.on_click(
                                                            ChatRoomIntent::StartCall {
                                                                video: true,
                                                            },
                                                        )),
                                                )
                                                .item(
                                                    PopupMenuItem::new("Аудиозвонок")
                                                        .icon(IconName::Phone)
                                                        .on_click(d_audio.on_click(
                                                            ChatRoomIntent::StartCall {
                                                                video: false,
                                                            },
                                                        )),
                                                )
                                            }
                                        }),
                                ),
                        )
                    })
                    .child(
                        Button::new("btn-search-conversation")
                            .ghost()
                            .icon(IconName::Search)
                            .accessibility_label("Поиск в переписке")
                            .tooltip("Поиск в переписке (Ctrl+Shift+F)")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_message_search(window, cx)
                            })),
                    )
                    .child(
                        Button::new("btn-chat-media")
                            .outline()
                            .pill()
                            .label("Смотреть вместе")
                            .accessibility_label("Совместный просмотр")
                            .tooltip("Совместный просмотр")
                            .on_click({
                                let view = view.clone();
                                move |_, _, cx| {
                                    view.update(cx, |this, cx| {
                                        cx.emit(ChatRoomOutput::OpenSharedMedia(
                                            this.state.chat.id,
                                        ));
                                    });
                                }
                            }),
                    )
                    .child(
                        Button::new("btn-chat-options")
                            .ghost()
                            .small()
                            .icon(IconName::Ellipsis)
                            .tooltip("Меню чата")
                            .dropdown_menu({
                                let view = view.clone();
                                let chat_id = active_chat.id;
                                move |menu, _, _| {
                                    let mut m = menu;
                                    let v_info = view.clone();
                                    m =
                                        m.item(
                                            PopupMenuItem::new(if is_direct {
                                                "Профиль собеседника"
                                            } else {
                                                "Информация о группе"
                                            })
                                            .icon(IconName::Info)
                                            .on_click(move |_, _, cx| {
                                                v_info.update(cx, |this, cx| {
                                                    if this.state.chat.kind == ChatKind::Direct {
                                                        let peer =
                                                            this.state.chat.peer.or_else(|| {
                                                                this.state
                                                                    .chat
                                                                    .members
                                                                    .iter()
                                                                    .copied()
                                                                    .find(|m| {
                                                                        Some(*m) != this.state.my_id
                                                                    })
                                                            });
                                                        if let Some(p) = peer {
                                                            cx.emit(
                                                                ChatRoomOutput::OpenPeerProfile(p),
                                                            );
                                                        }
                                                    } else {
                                                        cx.emit(ChatRoomOutput::OpenGroupInfo(
                                                            this.state.chat.id,
                                                        ));
                                                    }
                                                });
                                            }),
                                        );

                                    let cid_str = chat_id.to_string();
                                    m = m.item(
                                        PopupMenuItem::new("Скопировать ID чата")
                                            .icon(IconName::Copy)
                                            .on_click(move |_, window, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    cid_str.clone(),
                                                ));
                                                window.push_notification("ID чата скопирован", cx);
                                            }),
                                    );

                                    let v_media = view.clone();
                                    m = m.item(
                                        PopupMenuItem::new("Совместный просмотр")
                                            .icon(IconName::Image)
                                            .on_click(move |_, _, cx| {
                                                v_media.update(cx, |this, cx| {
                                                    cx.emit(ChatRoomOutput::OpenSharedMedia(
                                                        this.state.chat.id,
                                                    ));
                                                });
                                            }),
                                    );

                                    m = m.separator();

                                    let v_del = view.clone();
                                    m.item(
                                        PopupMenuItem::new(if is_direct {
                                            "Удалить чат…"
                                        } else {
                                            "Покинуть группу…"
                                        })
                                        .icon(IconName::Trash)
                                        .on_click(
                                            move |_, _, cx| {
                                                v_del.update(cx, |this, cx| {
                                                    cx.emit(ChatRoomOutput::DeleteChat(
                                                        this.state.chat.id,
                                                    ));
                                                });
                                            },
                                        ),
                                    )
                                }
                            }),
                    ),
            )
            .into_any_element()
    }
}
