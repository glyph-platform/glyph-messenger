use gpui_kit::assets::IconName;
use gpui_kit::component::badge::Badge;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Selectable, StyledExt, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
    img, px,
};

use crate::app::pages::AppPage;
use crate::app::state::GlyphApp;

impl GlyphApp {
    /// Renders the persistent desktop Activity Bar (Navigation Rail) on the left side of the window.
    pub fn render_activity_bar(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current_page = self.current_page;
        let total_unread: u32 = self.chats.iter().map(|c| c.unread).sum();
        let online_count = self.online.len();

        let avatar_path = self
            .profile
            .avatar_hash
            .as_ref()
            .and_then(|h| self.media.get(&h.0).cloned());
        let display_name = if self.profile.display_name.trim().is_empty() {
            "Вы".to_string()
        } else {
            self.profile.display_name.clone()
        };
        let status_color = self.user_status.color(cx);

        // Top navigation items
        let is_chats = current_page == AppPage::Chats;
        let mut chats_btn = Button::new("activity-bar-chats")
            .ghost()
            .selected(is_chats)
            .icon(IconName::MessagesSquare)
            .tooltip("Чаты")
            .on_click(cx.listener(|this, _, window, cx| {
                this.switch_page(AppPage::Chats, window, cx);
            }));
        if total_unread > 0 {
            chats_btn = chats_btn.child(
                div()
                    .absolute()
                    .top(px(2.))
                    .right(px(2.))
                    .child(Badge::new().count(total_unread as usize)),
            );
        }

        let is_network = current_page == AppPage::Network;
        let mut network_btn = Button::new("activity-bar-network")
            .ghost()
            .selected(is_network)
            .icon(IconName::Globe)
            .tooltip("P2P Сеть и пиры")
            .on_click(cx.listener(|this, _, window, cx| {
                this.switch_page(AppPage::Network, window, cx);
            }));
        if online_count > 0 {
            network_btn = network_btn.child(
                div()
                    .absolute()
                    .bottom(px(4.))
                    .right(px(4.))
                    .size(px(7.))
                    .rounded_full()
                    .bg(cx.theme().chart_bullish),
            );
        }

        let is_vault = current_page == AppPage::Vault;
        let vault_btn = Button::new("activity-bar-vault")
            .ghost()
            .selected(is_vault)
            .icon(IconName::Folder)
            .tooltip("Медиатека и файлы")
            .on_click(cx.listener(|this, _, window, cx| {
                this.switch_page(AppPage::Vault, window, cx);
            }));

        let is_calls = current_page == AppPage::Calls;
        let calls_btn = Button::new("activity-bar-calls")
            .ghost()
            .selected(is_calls)
            .icon(IconName::Phone)
            .tooltip("Звонки")
            .on_click(cx.listener(|this, _, window, cx| {
                this.switch_page(AppPage::Calls, window, cx);
            }));

        let is_settings = current_page == AppPage::Settings;
        let settings_btn = Button::new("activity-bar-settings")
            .ghost()
            .selected(is_settings)
            .icon(IconName::Settings)
            .tooltip("Настройки")
            .on_click(cx.listener(|this, _, window, cx| {
                this.switch_page(AppPage::Settings, window, cx);
            }));

        // Avatar element
        let avatar_el = if let Some(src) = avatar_path {
            img(src)
                .size(px(32.))
                .rounded_full()
                .border_2()
                .border_color(status_color)
                .into_any_element()
        } else {
            let initial = display_name
                .chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string();
            div()
                .size(px(32.))
                .rounded_full()
                .bg(cx.theme().primary.opacity(0.15))
                .border_2()
                .border_color(status_color)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_xs()
                        .font_bold()
                        .text_color(cx.theme().primary)
                        .child(initial),
                )
                .into_any_element()
        };

        let profile_btn = Button::new("activity-bar-profile")
            .ghost()
            .tooltip("Профиль пользователя")
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_profile(window, cx);
            }))
            .child(avatar_el);

        v_flex()
            .id("activity-bar")
            .w(px(54.))
            .h_full()
            .py_3()
            .px_1p5()
            .items_center()
            .justify_between()
            .bg(cx.theme().tokens.sidebar)
            .border_r_1()
            .border_color(cx.theme().border)
            .flex_shrink_0()
            .child(
                v_flex()
                    .w_full()
                    .gap_2p5()
                    .items_center()
                    .child(chats_btn)
                    .child(network_btn)
                    .child(vault_btn)
                    .child(calls_btn),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap_2p5()
                    .items_center()
                    .child(settings_btn)
                    .child(profile_btn),
            )
            .into_any_element()
    }
}
