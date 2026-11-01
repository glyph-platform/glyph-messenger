pub mod capsule;
pub mod sync_status;
pub mod updater_badge;
pub mod window_controls;

#[allow(unused_imports)]
pub use capsule::TitleBarCapsule;

use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, WindowControlArea,
    div, prelude::*,
};
use lawn_ui::base::InteractiveElementExt;
use lawn_ui::{ActiveTheme, StyledExt, h_flex};

use crate::root_layout::RootLayout;

impl RootLayout {
    pub fn render_title_bar(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let prefs = crate::prefs::Preferences::global(cx);
        let is_macos_style = prefs.window_controls_style.is_macos();
        let is_windows = cfg!(target_os = "windows");

        let home = self.home(cx);
        let active_title = home.as_ref().and_then(|home| {
            let app = home.read(cx);
            match app.state().current_page {
                crate::app::routes::AppPage::Chats => app
                    .active_chat()
                    .map(|c| c.title.strip_prefix("🔒 ").unwrap_or(&c.title).to_string()),
                crate::app::routes::AppPage::Network => Some("P2P Сеть".to_string()),
                crate::app::routes::AppPage::Vault => Some("Медиатека".to_string()),
                crate::app::routes::AppPage::Calls => Some("Звонки".to_string()),
                crate::app::routes::AppPage::Settings => Some("Настройки".to_string()),
            }
        });
        let nav_controls = home
            .as_ref()
            .map(|home| home.update(cx, |app, cx| app.render_nav_controls(window, cx)));
        let sync_capsule = home.as_ref().map(|home| home.read(cx).render_sync_capsule(cx));
        let update_badge =
            home.as_ref().map(|home| home.update(cx, |app, cx| app.render_updater_badge(cx)));

        // 4. Brand element
        let brand_element =
            h_flex().id("titlebar-brand").gap_1_5().items_center().child(
                div().text_sm().font_medium().text_color(cx.theme().foreground).child("Glyph"),
            );

        // Left area:
        // In macOS style: Window controls (traffic lights) on far left, then brand, then nav controls
        // In Windows/System style: Brand, then nav controls
        let mut left_area = h_flex()
            .id("titlebar-left-area")
            .flex_shrink_0()
            .h_full()
            .items_center()
            .pl_3()
            .gap_2_5();

        if is_macos_style {
            let window_controls = self.render_window_controls(window, cx);
            left_area = left_area
                .child(window_controls)
                .child(lawn_ui::separator::Separator::vertical().h_3())
                .child(brand_element)
                .children(nav_controls);
        } else {
            left_area = left_area.child(brand_element).children(nav_controls);
        }

        // Center area: window drag region + centered active title
        let center_drag_area = h_flex()
            .id("titlebar-center-area")
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .justify_center()
            .on_double_click(|_, window, _| {
                window.zoom_window();
            })
            .when(is_windows, |this| this.window_control_area(WindowControlArea::Drag))
            .when_some(active_title, |el, title| {
                el.child(
                    div()
                        .text_sm()
                        .font_medium()
                        .text_color(cx.theme().muted_foreground)
                        .truncate()
                        .max_w_80()
                        .child(title),
                )
            });

        // Right area:
        // In macOS style: Sync capsule + Updater badge
        // In Windows style: Sync capsule + Updater badge + Window controls
        let mut right_area = h_flex()
            .id("titlebar-right-area")
            .flex_shrink_0()
            .h_full()
            .items_center()
            .pr_3()
            .gap_2()
            .children(sync_capsule)
            .children(update_badge);

        if !is_macos_style {
            let window_controls = self.render_window_controls(window, cx);
            right_area = right_area.child(window_controls);
        }

        // Top title bar container
        h_flex()
            .id("app-title-bar")
            .debug_selector(|| "app-title-bar".into())
            .flex_shrink_0()
            .w_full()
            .h(gpui::rems(32. / 14.))
            .items_center()
            .justify_between()
            .bg(cx.theme().tokens.sidebar)
            .border_b_1()
            .border_color(cx.theme().border)
            .child(left_area)
            .child(center_drag_area)
            .child(right_area)
    }
}
