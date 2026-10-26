use super::geometry::{navigation_is_expanded, navigation_width};
use crate::app::features::chat_list::SidebarTab;
use crate::app::routes::AppPage;
use crate::app::state::GlyphApp;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
    prelude::*,
};
use lawn_ui::badge::Badge;
use lawn_ui::{ActiveTheme, Avatar, Button, Icon, IconName, StyledExt, h_flex, v_flex};

impl GlyphApp {
    fn toggle_navigation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.navigation_expanded = Some(!navigation_is_expanded(window, self.navigation_expanded));
        cx.notify();
    }

    /// Collapse labels as a unit, preserving commands and stable control identities.
    pub fn render_navigation_rail(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let expanded = navigation_is_expanded(window, self.navigation_expanded);
        let page = self.state().current_page;
        let tab = self.state().sidebar_tab;
        let unread: usize = self.state().chats.iter().map(|chat| chat.unread as usize).sum();
        let nav = |id: &'static str, label: &'static str, icon, selected| {
            Button::new(id)
                .ghost()
                .icon(icon)
                .selected(selected)
                .accessibility_label(label)
                .tooltip(label)
                .w_full()
                .large()
                .when(expanded, |button| button.label(label).justify_start())
        };
        let chats = nav(
            "navigation-rail-chats",
            "Чаты",
            IconName::MessagesSquare,
            page == AppPage::Chats && tab == SidebarTab::Chats,
        )
        .when(unread > 0 && expanded, |button| button.child(Badge::new().count(unread)))
        .on_click(cx.listener(|this, _, window, cx| {
            this.open_communication_collection(SidebarTab::Chats, window, cx)
        }));
        let contacts = nav(
            "navigation-rail-contacts",
            "Контакты",
            IconName::Users,
            page == AppPage::Chats && tab == SidebarTab::Contacts,
        )
        .on_click(cx.listener(|this, _, window, cx| {
            this.open_communication_collection(SidebarTab::Contacts, window, cx)
        }));
        let calls = nav("navigation-rail-calls", "Звонки", IconName::Phone, page == AppPage::Calls)
            .on_click(
                cx.listener(|this, _, window, cx| this.switch_page(AppPage::Calls, window, cx)),
            );
        let files = nav("navigation-rail-vault", "Файлы", IconName::Folder, page == AppPage::Vault)
            .on_click(
                cx.listener(|this, _, window, cx| this.switch_page(AppPage::Vault, window, cx)),
            );
        let settings = nav(
            "navigation-rail-settings",
            "Настройки",
            IconName::Settings,
            page == AppPage::Settings,
        )
        .tooltip("Настройки (Ctrl+,)")
        .on_click(
            cx.listener(|this, _, window, cx| this.switch_page(AppPage::Settings, window, cx)),
        );
        let status = match self.state().sync_status {
            glyph_core::SyncState::Connected => "На связи",
            glyph_core::SyncState::Syncing { .. } => "Синхронизация",
            glyph_core::SyncState::Reconnecting => "Подключение",
            glyph_core::SyncState::Offline => "Не в сети",
        };
        let network =
            nav("navigation-rail-network", status, IconName::Globe, page == AppPage::Network)
                .tooltip("Сеть · состояние сервера и P2P")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.switch_page(AppPage::Network, window, cx)
                }));
        let name = if self.state().profile.display_name.trim().is_empty() {
            "Мой профиль".to_string()
        } else {
            self.state().profile.display_name.clone()
        };
        let avatar_path = self
            .state()
            .profile
            .avatar_hash
            .and_then(|hash| self.state().media.get(&hash.0).cloned());
        let avatar = Avatar::new()
            .name(name.clone())
            .status_color(self.state().user_status.color(cx))
            .when_some(avatar_path, |avatar, path| avatar.image(path));
        let profile = Button::new("navigation-rail-profile")
            .ghost()
            .w_full()
            .h_auto()
            .py_2()
            .accessibility_label("Мой профиль…")
            .tooltip("Профиль и приглашение…")
            .child(avatar)
            .when(expanded, |button| {
                button.justify_start().child(
                    v_flex().min_w_0().gap_1().child(div().truncate().child(name)).child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Мой профиль"),
                    ),
                )
            })
            .on_click(cx.listener(|this, _, window, cx| this.open_profile(window, cx)));
        v_flex()
            .id("navigation-rail")
            .w(navigation_width(window, self.navigation_expanded))
            .h_full()
            .flex_shrink_0()
            .px_3()
            .py_4()
            .gap_4()
            .bg(cx.theme().tokens.sidebar)
            .border_r_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .h_10()
                    .gap_2()
                    .when(expanded, |row| {
                        row.child(Avatar::new().fallback("G").sm()).child(
                            div().flex_1().min_w_0().text_lg().font_semibold().child("Glyph"),
                        )
                    })
                    .child(
                        div().group("navigation-brand").child(
                            Button::new("navigation-toggle")
                                .ghost()
                                .large()
                                .rounded_full()
                                .accessibility_label(if expanded {
                                    "Свернуть боковую панель"
                                } else {
                                    "Открыть боковую панель"
                                })
                                .tooltip(if expanded {
                                    "Свернуть боковую панель"
                                } else {
                                    "Открыть боковую панель"
                                })
                                .child(
                                    div()
                                        .relative()
                                        .size_5()
                                        .when(!expanded, |content| {
                                            content.child(
                                                div()
                                                    .size_full()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .group_hover("navigation-brand", |style| {
                                                        style.opacity(0.)
                                                    })
                                                    .child("G"),
                                            )
                                        })
                                        .child(
                                            div()
                                                .absolute()
                                                .inset_0()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .when(!expanded, |icon| {
                                                    icon.opacity(0.)
                                                        .group_hover("navigation-brand", |style| {
                                                            style.opacity(1.)
                                                        })
                                                })
                                                .child(Icon::new(IconName::PanelLeft)),
                                        ),
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.toggle_navigation(window, cx)
                                })),
                        ),
                    )
                    .when(!expanded, |row| row.justify_center()),
            )
            .child(v_flex().gap_2().child(chats).child(contacts).child(calls).child(files))
            .child(div().flex_1())
            .child(v_flex().gap_2().child(network).child(settings).child(profile))
            .into_any_element()
    }

    fn open_communication_collection(
        &mut self,
        tab: SidebarTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same = self.state().current_page == AppPage::Chats && self.state().sidebar_tab == tab;
        self.switch_page(AppPage::Chats, window, cx);
        self.set_sidebar_tab(tab, cx);
        if super::layout::workspace_is_narrow(window) {
            if same && self.workspace_sidebar_open {
                self.dismiss_workspace_sidebar(window, cx);
            } else if !self.workspace_sidebar_open {
                self.toggle_workspace_sidebar(window, cx);
            }
        } else if self.state().sidebar_collapsed {
            self.toggle_sidebar(cx);
        }
    }
}
