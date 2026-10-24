use glyph_ui::IconName;
use glyph_ui::button::Button;
use glyph_ui::input::Input;
use glyph_ui::menu::PopupMenuItem;
use glyph_ui::{ActiveTheme, Icon, Sizable, StyledExt, h_flex, v_flex};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, div};

use super::{SidebarFeature, SidebarOutput, SidebarTab};

impl SidebarFeature {
    pub fn render_sidebar_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let is_contacts = self.state.active_tab == SidebarTab::Contacts;
        let app = cx.entity().clone();
        let add_button = Button::new("sidebar-add")
            .outline()
            .small()
            .pill()
            .icon(IconName::Plus)
            .tooltip(if is_contacts {
                "Добавить контакт…"
            } else {
                "Новая беседа…"
            })
            .dropdown_menu(move |menu, _, _| {
                let contact_app = app.clone();
                let group_app = app.clone();
                menu.item(
                    PopupMenuItem::new("Добавить контакт…").icon(IconName::UserPlus).on_click(
                        move |_, _, cx| {
                            contact_app.update(cx, |_, cx| cx.emit(SidebarOutput::OpenAddContact));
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
            });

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
                            .child("Общение"),
                    )
                    .child(add_button),
            )
            .child(nav_bar)
            .child(
                Input::new(&self.search)
                    .small()
                    .cleanable(true)
                    .accessibility_label(if is_contacts {
                        "Найти контакт"
                    } else {
                        "Найти чат"
                    })
                    .bg(cx.theme().muted)
                    .border_0()
                    .rounded_full()
                    .prefix(
                        Icon::new(IconName::Search).small().text_color(cx.theme().muted_foreground),
                    ),
            )
            .into_any_element()
    }
}
