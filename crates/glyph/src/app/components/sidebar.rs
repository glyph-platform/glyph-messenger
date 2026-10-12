use glyph_core::{ChatKind, PresenceStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::badge::Badge;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::empty::{
    Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle,
};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::{
    ClipboardItem, Context, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div,
    img, prelude::*, px,
};

use crate::app::state::{GlyphApp, format_chat_list_time};

impl GlyphApp {
    pub fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let chats = self.filtered_chats(cx);
        let active = self.active;
        let search_val = self.search_query(cx);
        let is_searching = !search_val.trim().is_empty();

        let app_view = cx.entity().clone();

        let chat_list_content = if chats.is_empty() {
            if is_searching {
                v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .p_6()
                    .child(
                        Empty::new().header(
                            EmptyHeader::new()
                                .media(
                                    EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(
                                        Icon::new(IconName::Search)
                                            .small()
                                            .text_color(cx.theme().muted_foreground),
                                    ),
                                )
                                .title(EmptyTitle::new().child("Ничего не найдено"))
                                .description(EmptyDescription::new().child(
                                    "Попробуйте изменить поисковый запрос.",
                                )),
                        ),
                    )
                    .into_any_element()
            } else {
                v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .p_6()
                    .child(
                        Empty::new()
                            .header(
                                EmptyHeader::new()
                                    .media(
                                        EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(
                                            Icon::new(IconName::MessageSquare)
                                                .small()
                                                .text_color(cx.theme().muted_foreground),
                                        ),
                                    )
                                    .title(EmptyTitle::new().child("Нет диалогов"))
                                    .description(EmptyDescription::new().child(
                                        "Создайте новый чат или вставьте билет собеседника.",
                                    )),
                            )
                            .child(
                                Button::new("start-first-chat")
                                    .primary()
                                    .small()
                                    .icon(IconName::UserPlus)
                                    .label("Новый диалог")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_add_contact(window, cx);
                                    })),
                            ),
                    )
                    .into_any_element()
            }
        } else {
            let cx_ref = &*cx;
            v_flex()
                .gap_1()
                .children(chats.into_iter().map(|chat| {
                    let id = chat.id;
                    let selected = Some(id) == active;
                    let is_direct = chat.kind == ChatKind::Direct;
                    let is_secret = chat.chat_type == glyph_core::ChatType::P2PSecret;
                    let clean_title = chat.title.strip_prefix("🔒 ").unwrap_or(&chat.title).to_string();

                    // Resolve peer info for presence & avatar
                    let (presence_dot_color, is_present, peer_avatar) = if is_direct {
                        let peer_id = chat.peer.or_else(|| {
                            chat.members.iter().copied().find(|m| Some(*m) != self.endpoint_id)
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
                        let color = match presence {
                            PresenceStatus::Online => cx_ref.theme().chart_bullish,
                            PresenceStatus::Busy => cx_ref.theme().danger,
                            PresenceStatus::Away => cx_ref.theme().warning,
                            PresenceStatus::Offline => cx_ref.theme().muted_foreground,
                        };
                        (color, is_online && presence != PresenceStatus::Offline, avatar)
                    } else {
                        (cx_ref.theme().muted_foreground, false, None)
                    };

                    let unread = chat.unread;
                    let time_str = format_chat_list_time(chat.last_message_ms);
                    let is_typing_here = selected && self.typing.is_some();

                    let (preview_text, is_preview_typing) = if is_typing_here {
                        ("печатает…".to_string(), true)
                    } else if !chat.last_preview.is_empty() {
                        (chat.last_preview.clone(), false)
                    } else {
                        ("Нет сообщений".to_string(), false)
                    };

                    let app = app_view.clone();
                    let del_app = app_view.clone();
                    let info_app = app_view.clone();
                    let chat_clone = chat.clone();
                    let maybe_peer = chat.peer;

                    div()
                        .w_full()
                        .context_menu(move |menu, _, _| {
                            let app = app.clone();
                            let del_app = del_app.clone();
                            let info_app = info_app.clone();
                            let chat_for_info = chat_clone.clone();
                            let mut m = menu;

                            if let Some(peer) = maybe_peer
                                && !is_secret
                            {
                                m = m.item(
                                    PopupMenuItem::new("Секретный P2P чат")
                                        .icon(IconName::Lock)
                                        .on_click(move |_, _, cx| {
                                            app.update(cx, |this, _| {
                                                let _ = this
                                                    .commands
                                                    .try_send(glyph_core::AppCommand::StartSecretChat { peer });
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
                                                this.open_peer_profile(window, cx);
                                            });
                                        }),
                                );
                            } else {
                                m = m.item(
                                    PopupMenuItem::new("Информация о группе")
                                        .icon(IconName::Users)
                                        .on_click(move |_, window, cx| {
                                            info_app.update(cx, |this, cx| {
                                                this.open_group_info(chat_for_info.clone(), window, cx);
                                            });
                                        }),
                                );
                            }

                            m = m.item(PopupMenuItem::separator());

                            m.item(
                                PopupMenuItem::new("Удалить чат")
                                    .icon(IconName::Trash)
                                    .on_click(move |_, window, cx| {
                                        del_app.update(cx, |this, cx| {
                                            this.confirm_delete_chat(id, window, cx);
                                        });
                                    }),
                            )
                        })
                        .child(
                            h_flex()
                                .id(format!("chat-card-{}", id))
                                .w_full()
                                .gap_3()
                                .p_2()
                                .rounded(cx_ref.theme().radius)
                                .cursor_pointer()
                                .when(selected, |s| s.bg(cx_ref.theme().sidebar_accent))
                                .when(!selected, |s| {
                                    s.hover(|h| h.bg(cx_ref.theme().sidebar_accent.opacity(0.5)))
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.select_chat(id, window, cx);
                                }))
                                // Avatar column with presence dot
                                .child(
                                    div()
                                        .relative()
                                        .size(px(40.))
                                        .child(if let Some(path) = peer_avatar {
                                            div()
                                                .size_full()
                                                .rounded_full()
                                                .overflow_hidden()
                                                .border_1()
                                                .border_color(cx_ref.theme().border)
                                                .child(img(path).size_full())
                                                .into_any_element()
                                        } else {
                                            Avatar::new().name(clean_title.clone()).size(px(40.)).into_any_element()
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
                                                    .border_color(cx_ref.theme().tokens.sidebar),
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
                                                            cx_ref.theme().foreground
                                                        } else {
                                                            cx_ref.theme().foreground.opacity(0.9)
                                                        })
                                                        .truncate()
                                                        .flex_1()
                                                        .child(clean_title),
                                                )
                                                .when(!time_str.is_empty(), |el| {
                                                    el.child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(cx_ref.theme().muted_foreground)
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
                                                            s.text_color(cx_ref.theme().primary).font_medium()
                                                        })
                                                        .when(!is_preview_typing, |s| {
                                                            s.text_color(cx_ref.theme().muted_foreground)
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
                                                                    .text_color(cx_ref.theme().primary),
                                                            )
                                                        })
                                                        .when(unread > 0, |el| {
                                                            el.child(Badge::new().count(unread as usize))
                                                        }),
                                                ),
                                        ),
                                ),
                        )
                }))
                .into_any_element()
        };

        // Sync status info
        let (sync_color, sync_tooltip) = match self.sync_status {
            glyph_core::SyncState::Connected => {
                (cx.theme().chart_bullish, "Синхронизация: Онлайн")
            }
            glyph_core::SyncState::Syncing { .. } => {
                (cx.theme().primary, "Синхронизация сообщений…")
            }
            glyph_core::SyncState::Reconnecting => {
                (cx.theme().warning, "Повторное подключение…")
            }
            glyph_core::SyncState::Offline => {
                (cx.theme().muted_foreground, "Синхронизация: Офлайн")
            }
        };

        v_flex()
            .id("chats-sidebar")
            .size_full()
            .bg(cx.theme().tokens.sidebar)
            .text_color(cx.theme().foreground)
            .child(
                // Header
                v_flex()
                    .w_full()
                    .p_3()
                    .gap_2_5()
                    .border_b_1()
                    .border_color(cx.theme().border.opacity(0.5))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(cx.theme().foreground)
                                    .child("Чаты"),
                            )
                            .child(
                                h_flex()
                                    .gap_1()
                                    .items_center()
                                    .child(
                                        Button::new("add-chat-btn")
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::UserPlus)
                                            .tooltip("Новый диалог (Ctrl+N)")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_add_contact(window, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("new-group-btn")
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::Users)
                                            .tooltip("Новая группа (Ctrl+G)")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_new_group(window, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("open-settings-btn")
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::Settings)
                                            .tooltip("Настройки (Ctrl+,)")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_settings(window, cx);
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        Input::new(&self.search)
                            .small()
                            .cleanable(true)
                            .prefix(
                                Icon::new(IconName::Search)
                                    .small()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    ),
            )
            .child(
                div()
                    .id("chats-scroll-list")
                    .flex_1()
                    .overflow_y_scroll()
                    .px_2()
                    .py_1p5()
                    .child(chat_list_content),
            )
            .child(
                div()
                    .w_full()
                    .p_2p5()
                    .border_t_1()
                    .border_color(cx.theme().border.opacity(0.5))
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .items_center()
                            .justify_between()
                            // User Profile Card
                            .child(
                                h_flex()
                                    .id("user-nav-card")
                                    .gap_2_5()
                                    .items_center()
                                    .min_w_0()
                                    .flex_1()
                                    .p_1_5()
                                    .rounded(cx.theme().radius)
                                    .hover(|s| s.bg(cx.theme().sidebar_accent.opacity(0.8)))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_profile(window, cx);
                                    }))
                                    .child(
                                        Avatar::new()
                                            .name(self.display_name.clone())
                                            .size(px(34.)),
                                    )
                                    .child(
                                        v_flex()
                                            .min_w_0()
                                            .flex_1()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_medium()
                                                    .text_color(cx.theme().foreground)
                                                    .truncate()
                                                    .child(self.display_name.clone()),
                                            )
                                            .child(
                                                h_flex()
                                                    .id("sidebar-status-pill")
                                                    .gap_1_5()
                                                    .items_center()
                                                    .px_1()
                                                    .py_0p5()
                                                    .rounded(cx.theme().radius)
                                                    .hover(|s| s.bg(cx.theme().muted.opacity(0.5)))
                                                    .cursor_pointer()
                                                    .tooltip(|window, cx| {
                                                        Tooltip::new("Сменить статус (Онлайн / Занят / Не в сети)").build(window, cx)
                                                    })
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        cx.stop_propagation();
                                                        this.cycle_status(window, cx);
                                                    }))
                                                    .child(
                                                        div()
                                                            .size(px(6.))
                                                            .rounded_full()
                                                            .bg(self.user_status.color(cx)),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(self.user_status.color(cx))
                                                            .child(self.user_status.as_str()),
                                                    ),
                                            ),
                                    ),
                            )
                            // Right utility buttons
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .gap_1()
                                    .items_center()
                                    .child(
                                        h_flex()
                                            .id("sync-status-indicator")
                                            .p_1()
                                            .rounded(cx.theme().radius)
                                            .hover(|s| s.bg(cx.theme().muted.opacity(0.5)))
                                            .tooltip(move |window, cx| {
                                                Tooltip::new(sync_tooltip).build(window, cx)
                                            })
                                            .child(
                                                div()
                                                    .size(px(8.))
                                                    .rounded_full()
                                                    .bg(sync_color),
                                            ),
                                    )
                                    .child(
                                        Button::new("copy-ticket-btn")
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::Copy)
                                            .tooltip("Скопировать билет (Ctrl+Shift+C)")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    this.ticket.clone(),
                                                ));
                                                window.push_notification(
                                                    "Пригласительный билет скопирован",
                                                    cx,
                                                );
                                            })),
                                    ),
                            ),
                    ),
            )
    }
}
