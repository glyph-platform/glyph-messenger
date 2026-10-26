use gpui::{
    Anchor, AnyElement, ClipboardItem, Context, InteractiveElement, IntoElement, ParentElement,
    Styled, div, prelude::FluentBuilder, rems,
};
use lawn_ui::IconName;
use lawn_ui::avatar::{Avatar, PresenceStatus};
use lawn_ui::button::Button;
use lawn_ui::menu::PopupMenuItem;
use lawn_ui::{ActiveTheme, StyledExt, WindowExt, h_flex, v_flex};

use super::{SidebarFeature, SidebarOutput};

impl SidebarFeature {
    #[allow(dead_code)]
    pub fn render_user_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let app_view = cx.entity().clone();

        let user_avatar = self.state.avatar_path.clone();
        let user_display_name = if self.state.display_name.trim().is_empty() {
            "Пользователь".to_string()
        } else {
            self.state.display_name.clone()
        };
        let user_subtitle = match self.state.user_status {
            crate::app::status::UserStatus::Online => "В сети".to_string(),
            crate::app::status::UserStatus::Busy => "Занят".to_string(),
            crate::app::status::UserStatus::Offline => {
                if !self.state.endpoint_short.is_empty() {
                    format!("ID: {}", self.state.endpoint_short)
                } else {
                    "Не в сети".to_string()
                }
            }
        };
        let presence = match self.state.user_status {
            crate::app::status::UserStatus::Online => PresenceStatus::Online,
            crate::app::status::UserStatus::Busy => PresenceStatus::Busy,
            crate::app::status::UserStatus::Offline => PresenceStatus::Offline,
        };
        let ticket_str = self.state.ticket.clone();
        let profile_app = app_view.clone();

        let avatar_el = Avatar::new()
            .name(user_display_name.clone())
            .md()
            .presence(Some(presence))
            .when_some(user_avatar.clone(), |avatar, source| avatar.image(source));

        h_flex()
            .id("sidebar-user-card")
            .w_full()
            .min_w_0()
            .items_center()
            .gap_2()
            .px_1()
            .py_2()
            .rounded(cx.theme().radius)
            .child(avatar_el)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_size(rems(13. / 14.))
                            .font_medium()
                            .text_color(cx.theme().foreground)
                            .truncate()
                            .child(user_display_name.clone()),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .truncate()
                            .child(user_subtitle.clone()),
                    ),
            )
            .child(
                Button::new("sidebar-profile-menu-button")
                    .ghost()
                    .xsmall()
                    .icon(IconName::ChevronsUpDown)
                    .accessibility_label("Меню профиля")
                    .tooltip("Профиль и приглашение…")
                    .flex_shrink_0()
                    .dropdown_menu_with_anchor(Anchor::BottomLeft, {
                        let app = profile_app.clone();
                        let avatar = user_avatar.clone();
                        let name = user_display_name.clone();
                        let sub = user_subtitle.clone();
                        let ticket = ticket_str.clone();
                        move |menu, window, _cx| {
                            let app_profile = app.clone();
                            let app_settings = app.clone();
                            let header_avatar = avatar.clone();
                            let header_name = name.clone();
                            let header_sub = sub.clone();
                            let ticket_for_copy = ticket.clone();

                            menu.min_w(window.rem_size() * (250. / 14.))
                                .item(PopupMenuItem::element(move |_, cx| {
                                    let header_avatar_el = Avatar::new()
                                        .name(header_name.clone())
                                        .md()
                                        .presence(Some(presence))
                                        .when_some(header_avatar.clone(), |avatar, source| {
                                            avatar.image(source)
                                        });
                                    h_flex()
                                        .w_full()
                                        .min_w_0()
                                        .px_2()
                                        .py_1p5()
                                        .gap_2_5()
                                        .items_center()
                                        .child(header_avatar_el)
                                        .child(
                                            v_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .gap_0p5()
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .min_w_0()
                                                        .text_sm()
                                                        .font_semibold()
                                                        .text_color(cx.theme().foreground)
                                                        .truncate()
                                                        .child(header_name.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .min_w_0()
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .truncate()
                                                        .child(header_sub.clone()),
                                                ),
                                        )
                                }))
                                .separator()
                                // 2. Featured item (Upgrade to Pro style in shadcn)
                                .item(
                                    PopupMenuItem::new("Скопировать билет")
                                        .icon(IconName::Sparkles)
                                        .on_click(move |_, window, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                ticket_for_copy.clone(),
                                            ));
                                            window.push_notification(
                                                "Пригласительный билет скопирован",
                                                cx,
                                            );
                                        }),
                                )
                                .separator()
                                // 3. Main navigation actions
                                .item(PopupMenuItem::new("Профиль").icon(IconName::User).on_click(
                                    move |_, _window, cx| {
                                        app_profile.update(cx, |_this, cx| {
                                            cx.emit(SidebarOutput::OpenProfile);
                                        });
                                    },
                                ))
                                .item(
                                    PopupMenuItem::new("Настройки")
                                        .icon(IconName::Settings)
                                        .on_click(move |_, _window, cx| {
                                            app_settings.update(cx, |_this, cx| {
                                                cx.emit(SidebarOutput::OpenSettings);
                                            });
                                        }),
                                )
                                .item(
                                    PopupMenuItem::new("Уведомления")
                                        .icon(IconName::Bell)
                                        .on_click(move |_, window, cx| {
                                            window.push_notification("Уведомления активны", cx);
                                        }),
                                )
                                .separator()
                                // 4. Logout / Quit
                                .item(PopupMenuItem::new("Выйти").icon(IconName::LogOut).on_click(
                                    move |_, _, cx| {
                                        if cx.has_global::<crate::app::actions::SessionCommands>() {
                                            let _ = cx
                                                .global::<crate::app::actions::SessionCommands>()
                                                .0
                                                .try_send(glyph_core::AppCommand::Shutdown);
                                        }
                                        cx.quit();
                                    },
                                ))
                        }
                    }),
            )
            .into_any_element()
    }
}
