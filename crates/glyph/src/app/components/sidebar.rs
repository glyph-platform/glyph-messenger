use glyph_core::{ChatKind, PresenceStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::badge::Badge;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::sidebar::{
    Sidebar, SidebarFooter, SidebarGroup, SidebarHeader, SidebarMenu, SidebarMenuItem,
};
use gpui_kit::component::{ActiveTheme, Icon, Side, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::{ClipboardItem, Context, IntoElement, ParentElement, Styled, div, prelude::*, px};

use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let chats = self.filtered_chats(cx);
        let active = self.active;
        let mut menu = SidebarMenu::new();

        if chats.is_empty() {
            menu = menu.child(
                SidebarMenuItem::new("Нет чатов").icon(IconName::MessagesSquare).disable(true),
            );
        } else {
            for chat in chats {
                let id = chat.id;
                let selected = Some(id) == active;
                let is_direct = chat.kind == ChatKind::Direct;
                let (presence_dot_color, is_present) = if is_direct {
                    let presence = chat
                        .members
                        .iter()
                        .find_map(|m| {
                            self.contacts.iter().find(|c| &c.endpoint_id == m).map(|c| c.presence)
                        })
                        .unwrap_or(PresenceStatus::Offline);
                    let color = match presence {
                        PresenceStatus::Online => cx.theme().chart_bullish,
                        PresenceStatus::Busy => cx.theme().danger,
                        PresenceStatus::Away => cx.theme().warning,
                        PresenceStatus::Offline => cx.theme().muted_foreground,
                    };
                    (color, true)
                } else {
                    (cx.theme().muted_foreground, false)
                };
                let unread = chat.unread;
                let icon_name = match chat.kind {
                    ChatKind::Direct => IconName::User,
                    ChatKind::Group => IconName::Users,
                };
                menu = menu.child(
                    SidebarMenuItem::new(chat.title.clone())
                        .active(selected)
                        .icon(icon_name)
                        .on_click(cx.listener(move |this, _, _, cx| this.select_chat(id, cx)))
                        .suffix(move |_, _| {
                            h_flex()
                                .gap_1()
                                .items_center()
                                .when(is_present, |el| {
                                    el.child(
                                        div().size(px(6.)).rounded_full().bg(presence_dot_color),
                                    )
                                })
                                .when(unread > 0, |el| {
                                    el.child(Badge::new().count(unread as usize))
                                })
                                .into_any_element()
                        }),
                );
            }
        }

        Sidebar::new("chats")
            .side(Side::Left)
            .collapsible(false)
            .w(px(280.))
            .header(
                SidebarHeader::new().child(
                    v_flex()
                        .gap_3()
                        .w_full()
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_bold()
                                                .text_color(cx.theme().primary)
                                                .child("GLYPH"),
                                        )
                                        .child(
                                            div()
                                                .size(px(7.))
                                                .rounded_full()
                                                .bg(self.user_status.color(cx)),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .child(
                                            Button::new("add")
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::UserPlus)
                                                .tooltip("Новый чат")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.open_add_contact(window, cx)
                                                })),
                                        )
                                        .child(
                                            Button::new("grp")
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::Users)
                                                .tooltip("Новая группа")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.open_new_group(window, cx)
                                                })),
                                        )
                                        .when(
                                            matches!(
                                                crate::updater::UpdaterState::global(cx).status,
                                                crate::updater::UpdateStatus::Available { .. }
                                                    | crate::updater::UpdateStatus::ReadyToRestart { .. }
                                            ),
                                            |el| {
                                                el.child(
                                                    Button::new("btn-update-available")
                                                        .ghost()
                                                        .xsmall()
                                                        .icon(IconName::RotateCw)
                                                        .tooltip("Доступно обновление Glyph!")
                                                        .on_click(cx.listener(|this, _, window, cx| {
                                                            this.open_settings(window, cx);
                                                        })),
                                                )
                                            },
                                        )
                                        .child(
                                            Button::new("settings")
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::Settings)
                                                .tooltip("Настройки")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.open_settings(window, cx)
                                                })),
                                        ),
                                )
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
                ),
            )
            .child(SidebarGroup::new("Чаты").child(menu))
            .footer(
                SidebarFooter::new().child(
                    h_flex()
                        .id("user-nav-card")
                        .w_full()
                        .p_2()
                        .items_center()
                        .justify_between()
                        .rounded(cx.theme().radius)
                        .hover(|s| s.bg(cx.theme().sidebar_accent.opacity(0.8)))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_profile(window, cx)
                        }))
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .min_w_0()
                                .flex_1()
                                .child(Avatar::new().name(self.display_name.clone()).small())
                                .child(
                                    v_flex()
                                        .min_w_0()
                                        .flex_1()
                                        .child(
                                            h_flex()
                                                .gap_1_5()
                                                .items_center()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_medium()
                                                        .truncate()
                                                        .child(self.display_name.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .size(px(6.))
                                                        .rounded_full()
                                                        .bg(self.user_status.color(cx)),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .truncate()
                                                .child(format!(
                                                    "id {} · {}",
                                                    self.endpoint_short,
                                                    self.user_status.as_str()
                                                )),
                                        ),
                                ),
                        )
                        .child(
                            Button::new("copy-ticket")
                                .ghost()
                                .xsmall()
                                .icon(IconName::Copy)
                                .tooltip("Скопировать билет")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        this.ticket.clone(),
                                    ));
                                    window.push_notification("Пригласительный билет скопирован", cx);
                                    this.status = "билет скопирован".into();
                                    cx.notify();
                                })),
                        ),
                ),
            )
    }
}
