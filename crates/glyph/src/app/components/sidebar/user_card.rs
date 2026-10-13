use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::{
    Anchor, AnyElement, ClipboardItem, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, img, px, relative,
};

use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn render_user_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let app_view = cx.entity().clone();

        // Shadcn-style NavUser profile card & dropdown menu
        let user_avatar =
            self.profile.avatar_hash.as_ref().and_then(|h| self.media.get(&h.0).cloned());
        let user_display_name = if self.display_name.trim().is_empty() {
            "Пользователь".to_string()
        } else {
            self.display_name.clone()
        };
        let user_subtitle = match self.user_status {
            crate::app::status::UserStatus::Online => "В сети".to_string(),
            crate::app::status::UserStatus::Busy => "Занят".to_string(),
            crate::app::status::UserStatus::Offline => {
                if !self.endpoint_short.is_empty() {
                    format!("ID: {}", self.endpoint_short)
                } else {
                    "Не в сети".to_string()
                }
            }
        };
        let status_color = self.user_status.color(cx);
        let ticket_str = self.ticket.clone();
        let profile_app = app_view.clone();

        let avatar_el = if let Some(src) = user_avatar.clone() {
            img(src)
                .size(px(34.))
                .rounded_full()
                .border_2()
                .border_color(status_color)
                .flex_shrink_0()
                .into_any_element()
        } else {
            let initial =
                user_display_name.chars().next().unwrap_or('?').to_uppercase().to_string();
            div()
                .size(px(34.))
                .flex_shrink_0()
                .rounded_full()
                .bg(cx.theme().primary.opacity(0.15))
                .border_2()
                .border_color(status_color)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().primary)
                        .line_height(relative(1.0))
                        .child(initial),
                )
                .into_any_element()
        };

        h_flex()
            .id("user-nav-card")
            .w_full()
            .items_center()
            .gap_2()
            .px_2()
            .py_1p5()
            .rounded(cx.theme().radius)
            .hover(|s| s.bg(cx.theme().tokens.sidebar_accent))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_profile(window, cx);
            }))
            .child(avatar_el)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .items_start()
                    .gap_0p5()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .truncate()
                            .child(user_display_name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(status_color)
                            .truncate()
                            .child(user_subtitle.clone()),
                    ),
            )
            .child(
                Button::new("sidebar-profile-menu-button")
                    .ghost()
                    .xsmall()
                    .icon(IconName::ChevronsUpDown)
                    .ml_auto()
                    .dropdown_menu_with_anchor(Anchor::BottomLeft, {
                        let app = profile_app.clone();
                        let avatar = user_avatar.clone();
                        let name = user_display_name.clone();
                        let sub = user_subtitle.clone();
                        let ticket = ticket_str.clone();
                        move |menu, _window, _cx| {
                            let app_profile = app.clone();
                            let app_settings = app.clone();
                            let header_avatar = avatar.clone();
                            let header_name = name.clone();
                            let header_sub = sub.clone();
                            let ticket_for_copy = ticket.clone();

                            menu.min_w(px(250.))
                                // 1. Header item (Avatar + Name + Subtitle/ID) matching Shadcn NavUser
                                .item(PopupMenuItem::element(move |_, cx| {
                                    let header_avatar_el = if let Some(src) = header_avatar.clone()
                                    {
                                        img(src)
                                            .size(px(36.))
                                            .rounded_full()
                                            .border_2()
                                            .border_color(status_color)
                                            .flex_shrink_0()
                                            .into_any_element()
                                    } else {
                                        let initial = header_name
                                            .chars()
                                            .next()
                                            .unwrap_or('?')
                                            .to_uppercase()
                                            .to_string();
                                        div()
                                            .size(px(36.))
                                            .flex_shrink_0()
                                            .rounded_full()
                                            .bg(cx.theme().primary.opacity(0.15))
                                            .border_2()
                                            .border_color(status_color)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .text_color(cx.theme().primary)
                                                    .line_height(relative(1.0))
                                                    .child(initial),
                                            )
                                            .into_any_element()
                                    };
                                    h_flex()
                                        .w_full()
                                        .px_2()
                                        .py_1p5()
                                        .gap_2_5()
                                        .items_center()
                                        .child(header_avatar_el)
                                        .child(
                                            v_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .items_start()
                                                .gap_0p5()
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .font_semibold()
                                                        .text_color(cx.theme().foreground)
                                                        .truncate()
                                                        .child(header_name.clone()),
                                                )
                                                .child(
                                                    div()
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
                                    move |_, window, cx| {
                                        app_profile.update(cx, |this, cx| {
                                            this.open_profile(window, cx);
                                        });
                                    },
                                ))
                                .item(
                                    PopupMenuItem::new("Настройки")
                                        .icon(IconName::Settings)
                                        .on_click(move |_, window, cx| {
                                            app_settings.update(cx, |this, cx| {
                                                this.open_settings(window, cx);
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
