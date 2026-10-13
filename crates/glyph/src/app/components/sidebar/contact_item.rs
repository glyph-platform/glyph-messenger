use glyph_core::{ContactRecord, PresenceStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div, img,
    prelude::*, px, relative,
};

use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn render_contact_item(
        &self,
        contact: &ContactRecord,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let peer = contact.endpoint_id;
        let is_online = self.online.contains(&peer);
        let presence = if is_online { contact.presence } else { PresenceStatus::Offline };
        let (presence_dot_color, is_present) = match presence {
            PresenceStatus::Online => (cx.theme().chart_bullish, true),
            PresenceStatus::Busy => (cx.theme().danger, true),
            PresenceStatus::Away => (cx.theme().warning, true),
            PresenceStatus::Offline => (cx.theme().muted_foreground, false),
        };
        let avatar = contact.avatar_hash.and_then(|h| self.media.get(&h.0).cloned());
        let name = if contact.display_name.trim().is_empty() {
            peer.fmt_short()
        } else {
            contact.display_name.clone()
        };
        let subtitle = if is_present {
            if !contact.status.trim().is_empty()
                && !crate::app::status::UserStatus::is_generic(&contact.status)
            {
                contact.status.clone()
            } else if !contact.bio.trim().is_empty() {
                contact.bio.clone()
            } else {
                match presence {
                    PresenceStatus::Online => "В сети".to_string(),
                    PresenceStatus::Busy => "Занят".to_string(),
                    PresenceStatus::Away => "Отошёл".to_string(),
                    PresenceStatus::Offline => "Не в сети".to_string(),
                }
            }
        } else {
            crate::app::state::format_last_seen(contact.last_seen_ms)
        };

        let app_view = cx.entity().clone();
        let app_direct = app_view.clone();
        let app_secret = app_view.clone();
        let app_profile = app_view.clone();
        let app_del = app_view.clone();

        div()
            .w_full()
            .context_menu(move |menu, _, _| {
                let app_direct = app_direct.clone();
                let app_secret = app_secret.clone();
                let app_profile = app_profile.clone();
                let app_del = app_del.clone();

                menu.item(
                    PopupMenuItem::new("Написать сообщение")
                        .icon(IconName::MessageSquare)
                        .on_click(move |_, _, cx| {
                            app_direct.update(cx, |this, cx| {
                                this.dispatch_no_win(
                                    crate::app::mvi::Intent::StartChatWithContact(peer),
                                    cx,
                                );
                            });
                        }),
                )
                .item(PopupMenuItem::new("Секретный P2P чат").icon(IconName::Lock).on_click(
                    move |_, _, cx| {
                        app_secret.update(cx, |this, cx| {
                            this.dispatch_no_win(
                                crate::app::mvi::Intent::StartSecretChatWithContact(peer),
                                cx,
                            );
                        });
                    },
                ))
                .item(PopupMenuItem::new("Профиль контакта").icon(IconName::User).on_click(
                    move |_, window, cx| {
                        app_profile.update(cx, |this, cx| {
                            this.dispatch(
                                crate::app::mvi::Intent::OpenPeerProfile(peer),
                                window,
                                cx,
                            );
                        });
                    },
                ))
                .separator()
                .item(
                    PopupMenuItem::new("Удалить контакт").icon(IconName::Trash).on_click(
                        move |_, window, cx| {
                            app_del.update(cx, |this, cx| {
                                this.dispatch(
                                    crate::app::mvi::Intent::DeleteContact(peer),
                                    window,
                                    cx,
                                );
                            });
                        },
                    ),
                )
            })
            .child(
                h_flex()
                    .id(format!("contact-card-{}", peer.fmt_short()))
                    .w_full()
                    .gap_3()
                    .p_2()
                    .rounded(cx.theme().radius)
                    .cursor_pointer()
                    .hover(|h| h.bg(cx.theme().tokens.sidebar_accent))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.dispatch_no_win(
                            crate::app::mvi::Intent::StartChatWithContact(peer),
                            cx,
                        );
                    }))
                    // Avatar with presence indicator
                    .child(
                        div()
                            .relative()
                            .size(px(40.))
                            .child({
                                if let Some(src) = avatar.clone() {
                                    img(src)
                                        .size(px(40.))
                                        .rounded_full()
                                        .flex_shrink_0()
                                        .into_any_element()
                                } else {
                                    let initial = name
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
                            .when(is_present, |el| {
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
                    // Contact name & status
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .text_color(cx.theme().foreground)
                                    .truncate()
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(subtitle),
                            ),
                    )
                    // Quick chat button on trailing side
                    .child(
                        Button::new(format!("contact-chat-btn-{}", peer.fmt_short()))
                            .ghost()
                            .xsmall()
                            .icon(IconName::MessageSquare)
                            .tooltip("Открыть чат")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.dispatch_no_win(
                                    crate::app::mvi::Intent::StartChatWithContact(peer),
                                    cx,
                                );
                            })),
                    ),
            )
            .into_any_element()
    }
}
