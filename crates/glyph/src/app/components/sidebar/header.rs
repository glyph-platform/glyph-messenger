use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, Styled, div};

use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn render_sidebar_header(&self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .w_full()
            .p_3()
            .gap_2_5()
            .border_b_1()
            .border_color(cx.theme().border.opacity(0.5))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child("Чаты"),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(
                                Button::new("add-chat-btn")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::UserPlus)
                                    .tooltip("Новый диалог (Ctrl+N)")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_add_contact(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("new-group-btn")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Users)
                                    .tooltip("Новая группа (Ctrl+G)")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_new_group(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("open-settings-btn")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Settings)
                                    .tooltip("Настройки (Ctrl+,)")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_settings(window, cx);
                                    })),
                            ),
                    ),
            )
            .child(
                Input::new(&self.search).small().cleanable(true).prefix(
                    Icon::new(IconName::Search).small().text_color(cx.theme().muted_foreground),
                ),
            )
            .into_any_element()
    }
}
