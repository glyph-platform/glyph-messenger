pub mod capsule;
pub mod nav_controls;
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
        let active_title = match self.current_page {
            crate::app::pages::AppPage::Settings => Some("Настройки".to_string()),
            crate::app::pages::AppPage::FfmpegFilters => Some("FFmpeg Фильтры".to_string()),
            crate::app::pages::AppPage::Chats => self
                .active_chat()
                .map(|c| c.title.strip_prefix("🔒 ").unwrap_or(&c.title).to_string()),
        };
        let is_windows = cfg!(target_os = "windows");

        // 1. Sync Status Capsule
        let sync_capsule = self.render_sync_capsule(cx);

        // 2. Updater badge
        let update_badge = self.render_updater_badge(cx);

        // 3. Navigation capsule
        let nav_capsule = self.render_nav_capsule(window, cx);

        // 4. Window controls capsule on the right
        let window_controls_capsule = self.render_window_controls(window, cx);

        // 5. Brand & Title element
        let brand_element = h_flex()
            .id("titlebar-brand")
            .gap_1_5()
            .items_center()
            .child(Icon::new(IconName::Shield).small().text_color(cx.theme().primary))
            .child(div().text_xs().font_semibold().text_color(cx.theme().foreground).child("Glyph"))
            .when_some(active_title, |el, title| {
                el.child(
                    div().text_xs().text_color(cx.theme().muted_foreground.opacity(0.6)).child("·"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .truncate()
                        .max_w(px(260.))
                        .child(title),
                )
            });

        // 6. Left Area & Center Drag Area
        let left_area = h_flex()
            .id("titlebar-left-area")
            .flex_shrink_0()
            .h_full()
            .items_center()
            .pl_3()
            .gap_2()
            .on_double_click(|_, window, _| {
                window.zoom_window();
            })
            .when(is_windows, |this| this.window_control_area(WindowControlArea::Drag))
            .child(brand_element);

        let center_drag_area = h_flex()
            .id("titlebar-center-area")
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .on_double_click(|_, window, _| {
                window.zoom_window();
            })
            .when(is_windows, |this| this.window_control_area(WindowControlArea::Drag));

        let right_area = h_flex()
            .id("titlebar-right-area")
            .flex_shrink_0()
            .h_full()
            .items_center()
            .pr_3()
            .gap_2()
            .child(sync_capsule)
            .child(update_badge)
            .child(nav_capsule)
            .child(window_controls_capsule);

        // Top title bar container
        h_flex()
            .id("app-title-bar")
            .w_full()
            .h(px(40.))
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(cx.theme().border.opacity(0.3))
            .bg(cx.theme().background)
            .child(left_area)
            .child(center_drag_area)
            .child(right_area)
    }
}
