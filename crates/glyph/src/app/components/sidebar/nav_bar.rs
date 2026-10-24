use glyph_ui::badge::Badge;
use glyph_ui::{TabsList, TabsTrigger};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, div};
use gpui_transit::MviComponent;

use super::{SidebarFeature, SidebarIntent, SidebarTab};

impl SidebarFeature {
    /// A single neutral segmented control for the two communication collections.
    pub fn render_sidebar_nav_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let total_unread: u32 = self.state.chats.iter().map(|chat| chat.unread).sum();
        let mut chats = TabsTrigger::new("nav-tab-chats", "Чаты")
            .active(self.state.active_tab == SidebarTab::Chats)
            .w_full()
            .text_base()
            .on_click(cx.listener(|this, _, window, cx| {
                this.dispatch(SidebarIntent::SetTab(SidebarTab::Chats), window, cx);
            }));
        if total_unread > 0 {
            chats = chats.child(Badge::new().count(total_unread as usize));
        }
        let contacts = TabsTrigger::new("nav-tab-contacts", "Контакты")
            .active(self.state.active_tab == SidebarTab::Contacts)
            .w_full()
            .text_base()
            .on_click(cx.listener(|this, _, window, cx| {
                this.dispatch(SidebarIntent::SetTab(SidebarTab::Contacts), window, cx);
            }));
        TabsList::new()
            .w_full()
            .child(div().flex_1().min_w_0().h_full().child(chats))
            .child(div().flex_1().min_w_0().h_full().child(contacts))
            .into_any_element()
    }
}
