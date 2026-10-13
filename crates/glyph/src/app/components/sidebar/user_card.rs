use gpui_kit::assets::IconName;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::{
    Anchor, AnyElement, ClipboardItem, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::*, px,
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
        let user_subtitle = if !self.endpoint_short.is_empty() {
            format!("ID: {}", self.endpoint_short)
        } else {
            self.user_status.as_str().to_string()
        };
        let status_color = self.user_status.color(cx);
        let ticket_str = self.ticket.clone();
        let profile_app = app_view.clone();

        h_flex()
            .id("user-nav-card")
            .w_full()
            .items_center()
            .gap_1_5()
            .p_1_5()
            .rounded(cx.theme().radius)
            .hover(|s| s.bg(cx.theme().tokens.sidebar_accent))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_profile(window, cx);
            }))
            .child(
                Avatar::new()
                    .name(user_display_name.clone())
                    .with_size(px(32.))
                    .border_2()
                    .border_color(status_color)
                    .when_some(user_avatar.clone(), |a, p| a.src(p)),
            )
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
                                    h_flex()
                                        .w_full()
                                        .px_2()
                                        .py_1p5()
                                        .gap_2_5()
                                        .items_center()
                                        .child(
                                            Avatar::new()
                                                .name(header_name.clone())
                                                .with_size(px(36.))
                                                .border_2()
                                                .border_color(status_color)
                                                .when_some(header_avatar.clone(), |a, p| a.src(p)),
                                        )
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
                                        cx.quit();
                                    },
                                ))
                        }
                    }),
            )
            .into_any_element()
    }
}
