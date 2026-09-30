use glyph_core::{ChatKind, PresenceStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::badge::Badge;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::sidebar::{
    Sidebar, SidebarFooter, SidebarGroup, SidebarHeader, SidebarMenu, SidebarMenuItem,
};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::{
    ClipboardItem, Context, IntoElement, ParentElement, Styled,
    div, prelude::*, px,
};

use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let chats = self.filtered_chats(cx);
        let active = self.active;
        let mut menu = SidebarMenu::new();

        let app_view = cx.entity().clone();

        if chats.is_empty() {
            menu = menu.child(
                SidebarMenuItem::new("Начать новый чат").icon(IconName::UserPlus).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.open_add_contact(window, cx);
                    }),
                ),
            );
        } else {
            for chat in chats {
                let id = chat.id;
                let selected = Some(id) == active;
                let is_direct = chat.kind == ChatKind::Direct;
                let (presence_dot_color, is_present) = if is_direct {
                    let peer_id = chat.peer.or_else(|| {
                        chat.members.iter().copied().find(|m| Some(*m) != self.endpoint_id)
                    });
                    let is_online = peer_id.map(|p| self.online.contains(&p)).unwrap_or(false);
                    let presence = if is_online {
                        peer_id
                            .and_then(|p| self.contacts.iter().find(|c| c.endpoint_id == p).map(|c| c.presence))
                            .unwrap_or(PresenceStatus::Online)
                    } else {
                        PresenceStatus::Offline
                    };
                    let color = match presence {
                        PresenceStatus::Online => cx.theme().chart_bullish,
                        PresenceStatus::Busy => cx.theme().danger,
                        PresenceStatus::Away => cx.theme().warning,
                        PresenceStatus::Offline => cx.theme().muted_foreground,
                    };
                    (color, is_online && presence != PresenceStatus::Offline)
                } else {
                    (cx.theme().muted_foreground, false)
                };
                let unread = chat.unread;
                let is_secret = chat.chat_type == glyph_core::ChatType::P2PSecret;
                let icon_name = if is_secret {
                    IconName::Lock
                } else {
                    match chat.kind {
                        ChatKind::Direct => IconName::User,
                        ChatKind::Group => IconName::Users,
                    }
                };
                let app = app_view.clone();
                let maybe_peer = chat.peer;
                menu = menu.child(
                    SidebarMenuItem::new(chat.title.clone())
                        .active(selected)
                        .icon(icon_name)
                        .on_click(cx.listener(move |this, _, window, cx| this.select_chat(id, window, cx)))
                        .context_menu(move |menu, _, _| {
                            let app = app.clone();
                            let del_app = app.clone();
                            let mut m = menu;
                            if let Some(peer) = maybe_peer
                                && !is_secret
                            {
                                m = m.item(
                                    PopupMenuItem::new("Секретный P2P чат")
                                        .icon(IconName::Lock)
                                        .on_click(move |_, _, cx| {
                                            app.update(cx, |this, _| {
                                                let _ = this.commands.try_send(glyph_core::AppCommand::StartSecretChat { peer });
                                            });
                                        }),
                                );
                            }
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
                        .suffix(move |_, cx| {
                            h_flex()
                                .gap_1()
                                .items_center()
                                .when(is_secret, |el| {
                                    el.child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(cx.theme().primary)
                                            .child("P2P"),
                                    )
                                })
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

        let sidebar_side = self.sidebar_side(cx);

        Sidebar::new("chats")
            .side(sidebar_side)
            .collapsible(false)
            .w_full()
            .border_0()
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
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("ЧАТЫ"),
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
                                                .tooltip("Настройки (Ctrl+,)")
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
            .child(SidebarGroup::new("Диалоги").child(menu))
            .footer(
                SidebarFooter::new().child(
                    h_flex()
                        .w_full()
                        .gap_1()
                        .items_center()
                        .justify_between()
                        .child(
                            h_flex()
                                .id("user-nav-card")
                                .gap_2()
                                .items_center()
                                .min_w_0()
                                .flex_1()
                                .p_1_5()
                                .rounded(cx.theme().radius)
                                .hover(|s| s.bg(cx.theme().sidebar_accent.opacity(0.8)))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_profile(window, cx)
                                }))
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
                                            h_flex()
                                                .gap_1()
                                                .items_center()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .truncate()
                                                        .child(format!("id {}", self.endpoint_short)),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .child("·"),
                                                )
                                                .child(
                                                    h_flex()
                                                        .id("sidebar-status-pill")
                                                        .gap_1()
                                                        .items_center()
                                                        .px_1()
                                                        .rounded(cx.theme().radius)
                                                        .hover(|s| s.bg(cx.theme().muted.opacity(0.5)))
                                                        .cursor_pointer()
                                                        .tooltip(|window, cx| {
                                                            Tooltip::new("Быстрая смена статуса").build(window, cx)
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
                                                                .font_medium()
                                                                .text_color(self.user_status.color(cx))
                                                                .child(self.user_status.as_str()),
                                                        ),
                                                ),
                                        ),
                                ),
                        )
                        .child(
                            Button::new("copy-ticket")
                                .ghost()
                                .xsmall()
                                .icon(IconName::Copy)
                                .tooltip("Скопировать пригласительный билет")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        this.ticket.clone(),
                                    ));
                                    window.push_notification("Пригласительный билет скопирован", cx);
                                    this.status = "Билет скопирован".into();
                                    cx.notify();
                                })),
                        ),
                ),
            )
    }
}
