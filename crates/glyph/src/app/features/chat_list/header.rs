use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, div};
use lawn_ui::IconName;
use lawn_ui::button::Button;
use lawn_ui::input::Input;
use lawn_ui::menu::PopupMenuItem;
use lawn_ui::{ActiveTheme, Icon, StyledExt, h_flex, v_flex};

use super::{SidebarFeature, SidebarOutput, SidebarTab};

impl SidebarFeature {
    pub fn render_sidebar_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let is_contacts = self.state.active_tab == SidebarTab::Contacts;
        let app = cx.entity().clone();
        let add_button = if is_contacts {
            Button::new("sidebar-add")
                .outline()
                .small()
                .pill()
                .icon(IconName::Plus)
                .tooltip("Приглашения")
                .accessibility_label("Приглашения")
                .on_click(cx.listener(|_, _, _, cx| cx.emit(SidebarOutput::ShowInvitation)))
        } else {
            Button::new("sidebar-add")
                .outline()
                .small()
                .pill()
                .icon(IconName::Plus)
                .tooltip("Новая беседа…")
                .dropdown_menu(move |menu, _, _| {
                    let contact_app = app.clone();
                    let group_app = app.clone();
                    menu.item(
                        PopupMenuItem::new("Добавить контакт…").icon(IconName::UserPlus).on_click(
                            move |_, _, cx| {
                                contact_app
                                    .update(cx, |_, cx| cx.emit(SidebarOutput::OpenAddContact));
                            },
                        ),
                    )
                    .item(
                        PopupMenuItem::new("Создать группу…").icon(IconName::Users).on_click(
                            move |_, _, cx| {
                                group_app.update(cx, |_, cx| cx.emit(SidebarOutput::OpenNewGroup));
                            },
                        ),
                    )
                })
        };

        let nav_bar = self.render_sidebar_nav_bar(cx);

        v_flex()
            .w_full()
            .px_4()
            .pt_5()
            .pb_3()
            .gap_4()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(gpui::rems(20. / 14.))
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child(if is_contacts {
                                "Контакты"
                            } else {
                                "Сообщения"
                            }),
                    )
                    .child(add_button),
            )
            .child(
                Input::new(&self.search)
                    .cleanable(true)
                    .accessibility_label(if is_contacts {
                        "Найти контакт"
                    } else {
                        "Найти чат"
                    })
                    .bg(cx.theme().muted)
                    .border_0()
                    .prefix(
                        Icon::new(IconName::Search).small().text_color(cx.theme().muted_foreground),
                    ),
            )
            .child(nav_bar)
            .into_any_element()
    }
}
