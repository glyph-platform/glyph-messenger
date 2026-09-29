use glyph_core::{ChatKind, PresenceStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::badge::Badge;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::sidebar::{
    Sidebar, SidebarFooter, SidebarGroup, SidebarHeader, SidebarMenu, SidebarMenuItem,
};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::{
    App, ClipboardItem, Context, IntoElement, ParentElement, Render, SharedString, Styled, Window,
    div, prelude::*, px,
};

use crate::app::state::GlyphApp;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DragSidebar;

pub struct DragSidebarPreview {
    text: SharedString,
}

impl DragSidebarPreview {
    pub fn new(_cx: &mut App) -> Self {
        Self {
            text: "Панель чатов (перетащите в противоположный блок)".into(),
        }
    }
}

impl Render for DragSidebarPreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .px_3()
            .py_1_5()
            .gap_2()
            .items_center()
            .rounded(cx.theme().radius)
            .bg(cx.theme().background)
            .border_1()
            .border_color(cx.theme().primary)
            .shadow_md()
            .child(
                Icon::new(IconName::Columns2)
                    .small()
                    .text_color(cx.theme().primary),
            )
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(cx.theme().foreground)
                    .child(self.text.clone()),
            )
    }
}

impl GlyphApp {
    pub fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let chats = self.filtered_chats(cx);
        let active = self.active;
        let mut menu = SidebarMenu::new();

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
            .side(self.sidebar_side)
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
                                    h_flex()
                                        .gap_1_5()
                                        .items_center()
                                        .child(
                                            div()
                                                .id("sidebar-drag-handle")
                                                .cursor_grab()
                                                .active(|s| s.cursor_grabbing())
                                                .tooltip(|window, cx| {
                                                    Tooltip::new("Перетащите на другую сторону для перемещения")
                                                        .build(window, cx)
                                                })
                                                .on_drag(DragSidebar, |_, _, _, cx| {
                                                    cx.new(|cx| DragSidebarPreview::new(cx))
                                                })
                                                .child(
                                                    Icon::new(IconName::GripVertical)
                                                        .xsmall()
                                                        .text_color(cx.theme().muted_foreground),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(cx.theme().muted_foreground)
                                                .child("ЧАТЫ"),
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
                                            Button::new("toggle-sidebar-side")
                                                .ghost()
                                                .xsmall()
                                                .icon(if self.sidebar_side.is_left() {
                                                    IconName::PanelRight
                                                } else {
                                                    IconName::PanelLeft
                                                })
                                                .tooltip(if self.sidebar_side.is_left() {
                                                    "Переместить панель вправо"
                                                } else {
                                                    "Переместить панель влево"
                                                })
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.toggle_sidebar_side(window, cx);
                                                })),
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
