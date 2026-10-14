use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Selectable, Sizable, h_flex};
use gpui_kit::{AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, div};

use gpui_mvi_nav::MviComponent;
use super::{SidebarFeature, SidebarIntent, SidebarTab};

impl SidebarFeature {
    pub fn render_sidebar_nav_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let is_chats = self.state.active_tab == SidebarTab::Chats;
        let is_contacts = self.state.active_tab == SidebarTab::Contacts;

        let chats_btn = Button::new("nav-tab-chats")
            .ghost()
            .small()
            .selected(is_chats)
            .icon(IconName::MessagesSquare)
            .label("Чаты")
            .w_full()
            .on_click(cx.listener(|this, _, window, cx| {
                this.dispatch(SidebarIntent::SetTab(SidebarTab::Chats), window, cx);
            }));

        let contacts_btn = Button::new("nav-tab-contacts")
            .ghost()
            .small()
            .selected(is_contacts)
            .icon(IconName::Contact)
            .label("Контакты")
            .w_full()
            .on_click(cx.listener(|this, _, window, cx| {
                this.dispatch(SidebarIntent::SetTab(SidebarTab::Contacts), window, cx);
            }));

        h_flex()
            .id("sidebar-nav-bar")
            .w_full()
            .items_center()
            .gap_1p5()
            .child(div().flex_1().child(chats_btn))
            .child(div().flex_1().child(contacts_btn))
            .into_any_element()
    }
}
