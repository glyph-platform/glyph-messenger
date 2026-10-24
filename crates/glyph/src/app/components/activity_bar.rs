use glyph_ui::IconName;
use glyph_ui::badge::Badge;
use glyph_ui::button::Button;
use glyph_ui::{ActiveTheme, StyledExt, v_flex};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div, img,
};

use crate::app::pages::AppPage;
use crate::app::state::GlyphApp;

impl GlyphApp {
    /// Renders the persistent desktop Activity Bar (Navigation Rail) on the left side of the window.
    pub fn render_activity_bar(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let current_page = self.current_page;
        let total_unread: u32 = self.chats.iter().map(|c| c.unread).sum();
        let online_count = self.online.len();

        let avatar_path =
            self.profile.avatar_hash.as_ref().and_then(|h| self.media.get(&h.0).cloned());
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
            .w(gpui::rems(40. / 14.))
            .h(gpui::rems(40. / 14.))
            .selected(is_chats)
            .icon(IconName::MessagesSquare)
            .tooltip("Чаты")
            .on_click(cx.listener(|this, _, window, cx| {
                if this.current_page == AppPage::Chats
                    && crate::app::components::layout::workspace_is_narrow(window)
                {
                    this.toggle_workspace_sidebar(window, cx);
                } else {
                    this.switch_page(AppPage::Chats, window, cx);
                }
            }));
        if total_unread > 0 {
            chats_btn = chats_btn.child(
                div()
                    .absolute()
                    .top_0p5()
                    .right_0p5()
                    .child(Badge::new().count(total_unread as usize)),
            );
        }

        let is_network = current_page == AppPage::Network;
        let mut network_btn = Button::new("activity-bar-network")
            .ghost()
            .w(gpui::rems(40. / 14.))
            .h(gpui::rems(40. / 14.))
            .selected(is_network)
            .icon(IconName::Globe)
            .tooltip("Сеть · подключения и пиры")
            .on_click(cx.listener(|this, _, window, cx| {
                this.switch_page(AppPage::Network, window, cx);
            }));
        if online_count > 0 {
            network_btn = network_btn.child(
                div()
                    .absolute()
                    .bottom_1()
                    .right_1()
                    .size_1p5()
                    .rounded_full()
                    .bg(cx.theme().chart_bullish),
            );
        }

        let is_vault = current_page == AppPage::Vault;
        let vault_btn = Button::new("activity-bar-vault")
            .ghost()
            .w(gpui::rems(40. / 14.))
            .h(gpui::rems(40. / 14.))
            .selected(is_vault)
            .icon(IconName::Folder)
            .tooltip("Медиатека · файлы и вложения")
            .on_click(cx.listener(|this, _, window, cx| {
                this.switch_page(AppPage::Vault, window, cx);
            }));

        let is_calls = current_page == AppPage::Calls;
        let calls_btn = Button::new("activity-bar-calls")
            .ghost()
            .w(gpui::rems(40. / 14.))
            .h(gpui::rems(40. / 14.))
            .selected(is_calls)
            .icon(IconName::Phone)
            .tooltip("Звонки")
            .on_click(cx.listener(|this, _, window, cx| {
                this.switch_page(AppPage::Calls, window, cx);
            }));

        let is_settings = current_page == AppPage::Settings;
        let settings_btn = Button::new("activity-bar-settings")
            .ghost()
            .w(gpui::rems(40. / 14.))
            .h(gpui::rems(40. / 14.))
            .selected(is_settings)
            .icon(IconName::Settings)
            .tooltip("Настройки (Ctrl+,)")
            .on_click(cx.listener(|this, _, window, cx| {
                this.switch_page(AppPage::Settings, window, cx);
            }));

        // Avatar element
        let avatar_el = if let Some(src) = avatar_path {
            img(src)
                .size(gpui::rems(32. / 14.))
                .rounded_full()
                .border_2()
                .border_color(status_color)
                .into_any_element()
        } else {
            let initial = display_name.chars().next().unwrap_or('?').to_uppercase().to_string();
            div()
                .size(gpui::rems(32. / 14.))
                .rounded_full()
                .bg(cx.theme().muted)
                .border_2()
                .border_color(status_color)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div().text_sm().font_medium().text_color(cx.theme().foreground).child(initial),
                )
                .into_any_element()
        };

        let profile_btn = Button::new("activity-bar-profile")
            .ghost()
            .w(gpui::rems(40. / 14.))
            .h(gpui::rems(40. / 14.))
            .tooltip("Профиль и приглашение…")
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_profile(window, cx);
            }))
            .child(avatar_el);

        v_flex()
            .id("activity-bar")
            .w(gpui::rems(64. / 14.))
            .h_full()
            .py_3()
            .px_3()
            .items_center()
            .justify_between()
            .bg(cx.theme().tokens.sidebar)
            .flex_shrink_0()
            .child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .items_center()
                    .child(
                        div()
                            .size(gpui::rems(32. / 14.))
                            .mb_3()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(cx.theme().radius)
                            .bg(cx.theme().primary)
                            .text_color(cx.theme().primary_foreground)
                            .text_base()
                            .font_semibold()
                            .child("G"),
                    )
                    .child(chats_btn)
                    .child(network_btn)
                    .child(vault_btn)
                    .child(calls_btn),
            )
            .child(v_flex().w_full().gap_3().items_center().child(settings_btn).child(profile_btn))
            .into_any_element()
    }
}
