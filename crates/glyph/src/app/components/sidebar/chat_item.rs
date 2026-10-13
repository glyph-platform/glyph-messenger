use glyph_core::{ChatKind, ChatRecord, PresenceStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::badge::Badge;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div,
    img, prelude::*, px, relative,
};

use crate::app::state::{GlyphApp, format_chat_list_time};

impl GlyphApp {
    pub fn render_chat_item(
        &self,
        chat: &ChatRecord,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = chat.id;
        let is_direct = chat.kind == ChatKind::Direct;
        let is_secret = chat.chat_type == glyph_core::ChatType::P2PSecret;
        let clean_title =
            chat.title.strip_prefix("🔒 ").unwrap_or(&chat.title).to_string();

        // Resolve peer info for presence & avatar
        let (presence_dot_color, is_present, peer_avatar) = if is_direct {
            let peer_id = chat.peer.or_else(|| {
                chat.members.iter().copied().find(|m| Some(*m) != self.endpoint_id)
            });
            let is_online = peer_id.map(|p| self.online.contains(&p)).unwrap_or(false);
            let contact =
                peer_id.and_then(|p| self.contacts.iter().find(|c| c.endpoint_id == p));
            let presence = if is_online {
                contact.map(|c| c.presence).unwrap_or(PresenceStatus::Online)
            } else {
                PresenceStatus::Offline
            };
            let avatar = contact.and_then(|c| {
                c.avatar_hash.and_then(|h| self.media.get(&h.0).cloned())
            });
            let color = match presence {
                PresenceStatus::Online => cx.theme().chart_bullish,
                PresenceStatus::Busy => cx.theme().danger,
                PresenceStatus::Away => cx.theme().warning,
                PresenceStatus::Offline => cx.theme().muted_foreground,
            };
            (color, is_online && presence != PresenceStatus::Offline, avatar)
        } else {
            (cx.theme().muted_foreground, false, None)
        };

        let unread = chat.unread;
        let time_str = format_chat_list_time(chat.last_message_ms);
        let is_typing_here = selected && self.typing.is_some();

        let (preview_text, is_preview_typing) = if is_typing_here {
            ("печатает…".to_string(), true)
        } else if !chat.last_preview.is_empty() {
            let raw = &chat.last_preview;
            if raw.starts_with("202") && raw.contains('T') && raw.ends_with('Z') {
                ("Нет сообщений".to_string(), false)
            } else {
                (chat.last_preview.clone(), false)
            }
        } else {
            ("Нет сообщений".to_string(), false)
        };

        let app_view = cx.entity().clone();
        let app = app_view.clone();
        let del_app = app_view.clone();
        let info_app = app_view.clone();
        let maybe_peer = chat.peer;

        div()
            .w_full()
            .context_menu(move |menu, _, _| {
                let app = app.clone();
                let del_app = del_app.clone();
                let info_app = info_app.clone();
                let mut m = menu;

                if let Some(peer) = maybe_peer
                    && !is_secret
                {
                    m = m.item(
                        PopupMenuItem::new("Секретный P2P чат")
                            .icon(IconName::Lock)
                            .on_click(move |_, _, cx| {
                                app.update(cx, |this, cx| {
                                    this.dispatch_no_win(
                                        crate::app::mvi::Intent::StartSecretChatWithContact(peer),
                                        cx,
                                    );
                                });
                            }),
                    );
                }

                if is_direct {
                    m = m.item(
                        PopupMenuItem::new("Профиль собеседника")
                            .icon(IconName::User)
                            .on_click(move |_, window, cx| {
                                info_app.update(cx, |this, cx| {
                                    if let Some(peer) = maybe_peer {
                                        this.dispatch(crate::app::mvi::Intent::OpenPeerProfile(peer), window, cx);
                                    } else {
                                        this.open_peer_profile(window, cx);
                                    }
                                });
                            }),
                    );
                } else {
                    m = m.item(
                        PopupMenuItem::new("Информация о группе")
                            .icon(IconName::Users)
                            .on_click(move |_, window, cx| {
                                info_app.update(cx, |this, cx| {
                                    this.dispatch(crate::app::mvi::Intent::OpenGroupInfo(id), window, cx);
                                });
                            }),
                    );
                }

                m = m.item(PopupMenuItem::separator());

                m.item(
                    PopupMenuItem::new("Удалить чат").icon(IconName::Trash).on_click(
                        move |_, window, cx| {
                            del_app.update(cx, |this, cx| {
                                this.dispatch(crate::app::mvi::Intent::ConfirmDeleteChat(id), window, cx);
                            });
                        },
                    ),
                )
            })
            .child(
                h_flex()
                    .id(format!("chat-card-{}", id))
                    .w_full()
                    .gap_3()
                    .p_2()
                    .rounded(cx.theme().radius)
                    .cursor_pointer()
                    .when(selected, |s| s.bg(cx.theme().sidebar_accent))
                    .when(!selected, |s| {
                        s.hover(|h| h.bg(cx.theme().sidebar_accent.opacity(0.5)))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.dispatch(crate::app::mvi::Intent::SelectChat(id), window, cx);
                    }))
                    // Avatar column with presence dot
                    .child(
                        div()
                            .relative()
                            .size(px(40.))
                            .child({
                                if let Some(src) = peer_avatar.clone() {
                                    img(src)
                                        .size(px(40.))
                                        .rounded_full()
                                        .flex_shrink_0()
                                        .into_any_element()
                                } else {
                                    let initial = clean_title
                                        .chars()
                                        .next()
                                        .unwrap_or('?')
                                        .to_uppercase()
                                        .to_string();
                                    div()
                                        .size(px(40.))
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
                                }
                            })
                            .when(is_direct && is_present, |el| {
                                el.child(
                                    div()
                                        .absolute()
                                        .bottom(px(0.))
                                        .right(px(0.))
                                        .size(px(10.))
                                        .rounded_full()
                                        .bg(presence_dot_color)
                                        .border_2()
                                        .border_color(cx.theme().tokens.sidebar),
                                )
                            }),
                    )
                    // Content column (title + last message)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .text_color(if selected {
                                                cx.theme().foreground
                                            } else {
                                                cx.theme().foreground.opacity(0.9)
                                            })
                                            .truncate()
                                            .flex_1()
                                            .child(clean_title),
                                    )
                                    .when(!time_str.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .text_xs()
                                                .text_color(
                                                    cx.theme().muted_foreground,
                                                )
                                                .child(time_str.clone()),
                                        )
                                    }),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .truncate()
                                            .flex_1()
                                            .when(is_preview_typing, |s| {
                                                s.text_color(cx.theme().primary)
                                                    .font_medium()
                                            })
                                            .when(!is_preview_typing, |s| {
                                                s.text_color(
                                                    cx.theme().muted_foreground,
                                                )
                                            })
                                            .child(preview_text),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_1()
                                            .items_center()
                                            .when(is_secret, |el| {
                                                el.child(
                                                    Icon::new(IconName::Lock)
                                                        .xsmall()
                                                        .text_color(
                                                            cx.theme().primary,
                                                        ),
                                                )
                                            })
                                            .when(unread > 0, |el| {
                                                el.child(
                                                    Badge::new().count(unread as usize),
                                                )
                                            }),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}
