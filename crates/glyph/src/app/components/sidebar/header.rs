use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, Styled, div};

use super::{SidebarFeature, SidebarOutput, SidebarTab};

impl SidebarFeature {
    pub fn render_sidebar_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let is_contacts = self.state.active_tab == SidebarTab::Contacts;
        let title = if is_contacts { "Контакты" } else { "Чаты" };

        let action_buttons = if is_contacts {
            h_flex()
                .gap_1()
                .items_center()
                .child(
                    Button::new("add-contact-btn")
                        .ghost()
                        .xsmall()
                        .icon(IconName::UserPlus)
                        .tooltip("Добавить контакт (Ctrl+N)")
                        .on_click(cx.listener(|_this, _, _, cx| {
                            cx.emit(SidebarOutput::OpenAddContact);
                        })),
                )
                .child(
                    Button::new("open-settings-btn")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Settings)
                        .tooltip("Настройки (Ctrl+,)")
                        .on_click(cx.listener(|_this, _, _, cx| {
                            cx.emit(SidebarOutput::OpenSettings);
                        })),
                )
        } else {
            h_flex()
                .gap_1()
                .items_center()
                .child(
                    Button::new("add-chat-btn")
                        .ghost()
                        .xsmall()
                        .icon(IconName::UserPlus)
                        .tooltip("Новый диалог (Ctrl+N)")
                        .on_click(cx.listener(|_this, _, _, cx| {
                            cx.emit(SidebarOutput::OpenAddContact);
                        })),
                )
                .child(
                    Button::new("new-group-btn")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Users)
                        .tooltip("Новая группа (Ctrl+G)")
                        .on_click(cx.listener(|_this, _, _, cx| {
                            cx.emit(SidebarOutput::OpenNewGroup);
                        })),
                )
                .child(
                    Button::new("open-settings-btn")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Settings)
                        .tooltip("Настройки (Ctrl+,)")
                        .on_click(cx.listener(|_this, _, _, cx| {
                            cx.emit(SidebarOutput::OpenSettings);
                        })),
                )
        };

        let nav_bar = self.render_sidebar_nav_bar(cx);

        v_flex()
            .w_full()
            .px_3()
            .py_2p5()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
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
                            .child(title),
                    )
                    .child(action_buttons),
            )
            .child(nav_bar)
            .child(Input::new(&self.search).small().cleanable(true).prefix(
                Icon::new(IconName::Search).small().text_color(cx.theme().muted_foreground),
            ))
            .into_any_element()
    }
}
