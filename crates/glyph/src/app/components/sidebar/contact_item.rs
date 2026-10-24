use glyph_core::{ContactRecord, PresenceStatus};
use glyph_ui::IconName;
use glyph_ui::button::Button;
use glyph_ui::menu::{ContextMenuExt, PopupMenuItem};
use glyph_ui::{ActiveTheme, StyledExt, v_flex};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, Styled, div, img, prelude::*, relative,
};

use super::{SidebarFeature, SidebarOutput};

impl SidebarFeature {
    pub fn render_contact_item(
        &self,
        contact: &ContactRecord,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let peer = contact.endpoint_id;
        let is_online = self.state.online.contains(&peer);
        let presence = if is_online { contact.presence } else { PresenceStatus::Offline };
        let (presence_dot_color, is_present) = match presence {
            PresenceStatus::Online => (cx.theme().chart_bullish, true),
            PresenceStatus::Busy => (cx.theme().danger, true),
            PresenceStatus::Away => (cx.theme().warning, true),
            PresenceStatus::Offline => (cx.theme().muted_foreground, false),
        };
        let avatar = contact.avatar_hash.and_then(|h| self.state.media.get(&h.0).cloned());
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
        let app_del = app_view.clone();

        div()
            .w_full()
            .context_menu(move |menu, _, _| {
                let app_direct = app_direct.clone();
                let app_secret = app_secret.clone();
                let app_del = app_del.clone();

                menu.item(
                    PopupMenuItem::new("Написать сообщение")
                        .icon(IconName::MessageSquare)
                        .on_click(move |_, _, cx| {
                            app_direct.update(cx, |_this, cx| {
                                cx.emit(SidebarOutput::StartDirectChat(peer));
                            });
                        }),
                )
                .item(PopupMenuItem::new("Секретный P2P чат").icon(IconName::Lock).on_click(
                    move |_, _, cx| {
                        app_secret.update(cx, |_this, cx| {
                            cx.emit(SidebarOutput::StartSecretChat(peer));
                        });
                    },
                ))
                .separator()
                .item(
                    PopupMenuItem::new("Удалить контакт").icon(IconName::Trash).on_click(
                        move |_, _window, cx| {
                            app_del.update(cx, |_this, cx| {
                                cx.emit(SidebarOutput::DeleteContact(peer));
                            });
                        },
                    ),
                )
            })
            .child(
                Button::new(format!("contact-card-{}", peer))
                    .ghost()
                    .accessibility_label(name.clone())
                    .w_full()
                    .h_auto()
                    .min_h(gpui::rems(64. / 14.))
                    .justify_start()
                    .gap_3()
                    .px_3()
                    .py_3()
                    .rounded(cx.theme().radius_lg)
                    .on_click(cx.listener(move |_this, _, _, cx| {
                        cx.emit(SidebarOutput::StartDirectChat(peer));
                    }))
                    // Avatar with presence indicator
                    .child(
                        div()
                            .relative()
                            .size(gpui::rems(32. / 14.))
                            .flex_shrink_0()
                            .child({
                                if let Some(src) = avatar.clone() {
                                    img(src)
                                        .size(gpui::rems(32. / 14.))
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
                                        .size(gpui::rems(32. / 14.))
                                        .flex_shrink_0()
                                        .rounded_full()
                                        .bg(cx.theme().muted)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            div()
                                                .text_base()
                                                .font_medium()
                                                .text_color(cx.theme().foreground)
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
                                        .bottom_0()
                                        .right_0()
                                        .size_2()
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
                                    .text_base()
                                    .font_medium()
                                    .text_color(cx.theme().foreground)
                                    .truncate()
                                    .min_w_0()
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .min_w_0()
                                    .child(subtitle),
                            ),
                    ),
            )
            .into_any_element()
    }
}
