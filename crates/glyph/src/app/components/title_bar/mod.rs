pub mod capsule;
pub mod sync_status;
pub mod updater_badge;
pub mod window_controls;

pub use capsule::TitleBarCapsule;

use gpui_kit::assets::IconName;
use gpui_kit::base::InteractiveElementExt;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, StyledExt, h_flex};
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, WindowControlArea,
    div, prelude::*, px,
};

use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn render_title_bar(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let prefs = crate::prefs::Preferences::global(cx);
        let is_macos_style = prefs.window_controls_style.is_macos();
        let is_windows = cfg!(target_os = "windows");

        let active_title = match self.current_page {
            crate::app::pages::AppPage::Chats => self
                .active_chat()
                .map(|c| c.title.strip_prefix("🔒 ").unwrap_or(&c.title).to_string()),
            crate::app::pages::AppPage::Network => Some("P2P Сеть".to_string()),
            crate::app::pages::AppPage::Vault => Some("Медиатека".to_string()),
            crate::app::pages::AppPage::Calls => Some("Звонки".to_string()),
            crate::app::pages::AppPage::Settings => Some("Настройки".to_string()),
        };

        // 1. Navigation controls (Back, Forward, Toggle Sidebar)
        let nav_controls = self.render_nav_controls(cx);

        // 2. Sync Status Capsule
        let sync_capsule = self.render_sync_capsule(cx);

        // 3. Updater badge
        let update_badge = self.render_updater_badge(cx);

        // 4. Brand element
        let brand_element = h_flex()
            .id("titlebar-brand")
            .gap_1_5()
            .items_center()
            .child(Icon::new(IconName::Shield).small().text_color(cx.theme().primary))
            .child(
                div().text_xs().font_semibold().text_color(cx.theme().foreground).child("Glyph"),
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
                .child(gpui_kit::component::separator::Separator::vertical().h(px(14.)))
                .child(brand_element)
                .child(nav_controls);
        } else {
            left_area = left_area.child(brand_element).child(nav_controls);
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
                        .text_xs()
                        .font_medium()
                        .text_color(cx.theme().muted_foreground)
                        .truncate()
                        .max_w(px(320.))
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
            .child(sync_capsule)
            .child(update_badge);

        if !is_macos_style {
            let window_controls = self.render_window_controls(window, cx);
            right_area = right_area.child(window_controls);
        }

        // Top title bar container
        h_flex()
            .id("app-title-bar")
            .w_full()
            .h(px(40.))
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
