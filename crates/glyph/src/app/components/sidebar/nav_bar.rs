use gpui_kit::assets::IconName;
use gpui_kit::component::badge::Badge;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Selectable, Sizable, h_flex};
use gpui_kit::{AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, div};

use super::{SidebarFeature, SidebarIntent, SidebarTab};
use gpui_mvi_nav::MviComponent;

impl SidebarFeature {
    /// Renders an ergonomic segmented tab bar for switching between Chats and Contacts,
    /// complete with unread count badges.
    pub fn render_sidebar_nav_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let is_chats = self.state.active_tab == SidebarTab::Chats;
        let is_contacts = self.state.active_tab == SidebarTab::Contacts;

        let total_unread: u32 = self.state.chats.iter().map(|c| c.unread).sum();
        let contacts_count = self.state.contacts.len();

        let mut chats_btn = Button::new("nav-tab-chats")
            .ghost()
            .small()
            .selected(is_chats)
            .icon(IconName::MessagesSquare)
            .label("Чаты")
            .w_full()
            .on_click(cx.listener(|this, _, window, cx| {
                this.dispatch(SidebarIntent::SetTab(SidebarTab::Chats), window, cx);
            }));

        if total_unread > 0 {
            chats_btn = chats_btn.child(Badge::new().count(total_unread as usize));
        }

        let contacts_label = if contacts_count > 0 {
            format!("Контакты ({contacts_count})")
        } else {
            "Контакты".to_string()
        };

        let contacts_btn = Button::new("nav-tab-contacts")
            .ghost()
            .small()
            .selected(is_contacts)
            .icon(IconName::Contact)
            .label(contacts_label)
            .w_full()
            .on_click(cx.listener(|this, _, window, cx| {
                this.dispatch(SidebarIntent::SetTab(SidebarTab::Contacts), window, cx);
            }));

        h_flex()
            .id("sidebar-nav-bar")
            .w_full()
            .p_0p5()
            .gap_1()
            .items_center()
            .rounded(cx.theme().radius)
            .bg(cx.theme().tokens.sidebar_accent.opacity(0.4))
            .border_1()
            .border_color(cx.theme().border.opacity(0.5))
            .child(div().flex_1().min_w_0().child(chats_btn))
            .child(div().flex_1().min_w_0().child(contacts_btn))
            .into_any_element()
    }
}

