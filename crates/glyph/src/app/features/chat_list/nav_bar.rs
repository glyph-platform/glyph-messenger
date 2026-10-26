use super::{SidebarFeature, SidebarTab};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, div};
use lawn_ui::{TabsList, TabsTrigger};
impl SidebarFeature {
    pub fn render_sidebar_nav_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let contacts = self.state.active_tab == SidebarTab::Contacts;
        let filtered = if contacts { self.online_only } else { self.unread_only };
        let all = TabsTrigger::new(
            "collection-filter-all",
            if contacts { "Все контакты" } else { "Все чаты" },
        )
        .active(!filtered)
        .w_full()
        .on_click(cx.listener(move |this, _, _, cx| {
            if contacts {
                this.online_only = false;
            } else {
                this.unread_only = false;
            }
            cx.notify();
        }));
        let subset = TabsTrigger::new(
            "collection-filter-subset",
            if contacts { "В сети" } else { "Непрочитанные" },
        )
        .active(filtered)
        .w_full()
        .on_click(cx.listener(move |this, _, _, cx| {
            if contacts {
                this.online_only = true;
            } else {
                this.unread_only = true;
            }
            cx.notify();
        }));
        TabsList::new()
            .w_full()
            .child(div().flex_1().min_w_0().h_full().child(all))
            .child(div().flex_1().min_w_0().h_full().child(subset))
            .into_any_element()
    }
}
