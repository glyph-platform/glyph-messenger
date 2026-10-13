use glyph_core::{ChatKind, PresenceStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::{
    AnyElement, ClipboardItem, Context, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div, img, prelude::*, px, relative,
};

use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn render_chat_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(active_chat) = self.active_chat() else {
            return div().into_any_element();
        };

        let raw_title = &active_chat.title;
        let title = raw_title.strip_prefix("🔒 ").unwrap_or(raw_title).to_string();
        let is_direct = active_chat.kind == ChatKind::Direct;
        let is_secret = active_chat.chat_type == glyph_core::ChatType::P2PSecret;
        let chat_id = active_chat.id;
        let chat_clone = active_chat.clone();

        let (peer_dot_color, peer_status_text, peer_avatar) = if is_direct {
            let peer_id = active_chat.peer.or_else(|| {
                active_chat.members.iter().copied().find(|m| Some(*m) != self.endpoint_id)
            });
            let is_online = peer_id.map(|p| self.online.contains(&p)).unwrap_or(false);
            let contact = peer_id.and_then(|p| self.contacts.iter().find(|c| c.endpoint_id == p));
            let presence = if is_online {
                contact.map(|c| c.presence).unwrap_or(PresenceStatus::Online)
            } else {
                PresenceStatus::Offline
            };
            let avatar = contact.and_then(|c| {
                c.avatar_hash.and_then(|h| self.media.get(&h.0).cloned())
            });
            let (color, text) = match presence {
                PresenceStatus::Online => (cx.theme().chart_bullish, "В сети".to_string()),
                PresenceStatus::Busy => (cx.theme().danger, "Занят".to_string()),
                PresenceStatus::Away => (cx.theme().warning, "Отошёл".to_string()),
                PresenceStatus::Offline => {
                    let last_seen_ms = contact.map(|c| c.last_seen_ms).unwrap_or(0);
                    (
                        cx.theme().muted_foreground,
                        crate::app::state::format_last_seen(last_seen_ms),
                    )
                }
            };
            (color, text, avatar)
        } else {
            (cx.theme().muted_foreground, "".to_string(), None)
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
                .gap_1_5()
                .items_center()
                .child(
                    div()
                        .size(px(6.))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(peer_dot_color),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(peer_dot_color)
                        .child(peer_status_text),
                )
                .into_any_element()
        } else {
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(format!("{member_count} участников"))
                .into_any_element()
        };

        let security_badge = if is_secret {
            h_flex()
                .id("security-badge-p2p")
                .flex_shrink_0()
                .gap_1()
                .items_center()
                .px_2()
                .py_0p5()
                .rounded(cx.theme().radius)
                .bg(cx.theme().primary.opacity(0.12))
                .tooltip(|window, cx| {
                    Tooltip::new("Секретный P2P чат (сообщения не сохраняются на сервере)").build(window, cx)
                })
                .child(Icon::new(IconName::Lock).xsmall().text_color(cx.theme().primary))
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(cx.theme().primary)
                        .child("P2P"),
                )
        } else {
            h_flex()
                .id("security-badge-mls")
                .flex_shrink_0()
                .gap_1()
                .items_center()
                .px_2()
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
                        .child("MLS E2EE"),
                )
        };

        let app_view = cx.entity().clone();
        let maybe_peer = active_chat.peer;

        let avatar_el = if let Some(src) = peer_avatar.clone() {
            img(src)
                .size(px(38.))
                .rounded_full()
                .flex_shrink_0()
                .into_any_element()
        } else {
            let initial = title
                .chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string();
            div()
                .size(px(38.))
                .flex_shrink_0()
                .rounded_full()
                .bg(cx.theme().primary.opacity(0.15))
                .border_1()
                .border_color(cx.theme().border)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .text_color(cx.theme().primary)
                        .line_height(relative(1.0))
                        .child(initial),
                )
                .into_any_element()
        };

        h_flex()
            .w_full()
            .min_w_0()
            .h(px(56.))
            .px_4()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                h_flex()
                    .id("chat-header-user-clickable")
                    .min_w_0()
                    .gap_3()
                    .items_center()
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.85))
                    .on_click(cx.listener({
                        let chat = chat_clone.clone();
                        move |this, _, window, cx| {
                            if is_direct {
                                this.open_peer_profile(window, cx);
                            } else {
                                this.open_group_info(chat.clone(), window, cx);
                            }
                        }
                    }))
                    .child(avatar_el)
                    .child(
                        v_flex()
                            .min_w_0()
                            .items_start()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .min_w_0()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .truncate()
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
                    .gap_1_5()
                    .items_center()
                    .pr(px(16.))
                    .when(is_direct, |el| {
                        el.child(
                            Button::new("header-call-btn")
                                .ghost()
                                .small()
                                .icon(IconName::Phone)
                                .tooltip(if self.call.is_idle() {
                                    "Голосовой звонок (Ctrl+Shift+E)"
                                } else {
                                    "Показать окно звонка"
                                } )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dispatch_no_win(crate::app::mvi::Intent::StartCall { video: false }, cx);
                                })),
                        )
                        .child(
                            Button::new("header-video-btn")
                                .ghost()
                                .small()
                                .icon(IconName::Video)
                                .tooltip(if self.call.is_idle() {
                                    "Видеозвонок"
                                } else {
                                    "Показать окно звонка"
                                } )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dispatch_no_win(crate::app::mvi::Intent::StartCall { video: true }, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new("header-more-menu-btn")
                            .ghost()
                            .small()
                            .icon(IconName::Ellipsis)
                            .tooltip("Действия с чатом")
                            .dropdown_menu({
                                let app = app_view.clone();
                                move |menu, _, _| {
                                    let app = app.clone();
                                    let mut m = menu;

                                    if let Some(peer) = maybe_peer
                                        && !is_secret
                                    {
                                        let app_sec = app.clone();
                                        m = m.item(
                                            PopupMenuItem::new("Секретный P2P чат")
                                                .icon(IconName::Lock)
                                                .on_click(move |_, _, cx| {
                                                    app_sec.update(cx, |this, cx| {
                                                        this.dispatch_no_win(
                                                            crate::app::mvi::Intent::StartSecretChatWithContact(peer),
                                                            cx,
                                                        );
                                                    });
                                                }),
                                        );
                                    }

                                    if is_direct {
                                        let app_p = app.clone();
                                        let direct_peer = maybe_peer;
                                        m = m.item(
                                            PopupMenuItem::new("Профиль собеседника")
                                                .icon(IconName::User)
                                                .on_click(move |_, window, cx| {
                                                    app_p.update(cx, |this, cx| {
                                                        if let Some(peer) = direct_peer {
                                                            this.dispatch(crate::app::mvi::Intent::OpenPeerProfile(peer), window, cx);
                                                        } else {
                                                            this.open_peer_profile(window, cx);
                                                        }
                                                    });
                                                }),
                                        );
                                    } else {
                                        let app_g = app.clone();
                                        m = m.item(
                                            PopupMenuItem::new("Информация о группе")
                                                .icon(IconName::Users)
                                                .on_click(move |_, window, cx| {
                                                    app_g.update(cx, |this, cx| {
                                                        this.dispatch(crate::app::mvi::Intent::OpenGroupInfo(chat_id), window, cx);
                                                    });
                                                }),
                                        );
                                    }

                                    let cid_str = chat_id.to_string();
                                    m = m.item(
                                        PopupMenuItem::new("Скопировать ID чата")
                                            .icon(IconName::Copy)
                                            .on_click(move |_, window, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(cid_str.clone()));
                                                window.push_notification("ID чата скопирован", cx);
                                            }),
                                    );

                                    m = m.item(PopupMenuItem::separator());

                                    let app_d = app.clone();
                                    m.item(
                                        PopupMenuItem::new("Удалить чат…")
                                            .icon(IconName::Trash)
                                            .on_click(move |_, window, cx| {
                                                app_d.update(cx, |this, cx| {
                                                    this.dispatch(crate::app::mvi::Intent::ConfirmDeleteChat(chat_id), window, cx);
                                                });
                                            }),
                                    )
                                }
                            }),
                    ),
            )
            .into_any_element()
    }
}
