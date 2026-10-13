use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

use super::capsule::TitleBarCapsule;
use crate::app::state::GlyphApp;
use crate::prefs::Preferences;

impl GlyphApp {
    /// Renders the titlebar navigation capsule containing back/forward arrows
    /// and the sidebar collapse toggle button.
    pub fn render_nav_capsule(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let prefs = Preferences::global(cx);
        let sidebar_collapsed = self.sidebar_collapsed;
        let is_sidebar_right = prefs.sidebar_side.is_right();
        let sidebar_icon =
            if is_sidebar_right { IconName::PanelRight } else { IconName::PanelLeft };

        // 1. Sidebar Toggle Icon Button (Styled as rounded panel icon matching the reference)
        let toggle_sidebar_btn = div()
            .id("btn-toggle-sidebar")
            .size(px(22.))
            .rounded(px(5.))
            .border_1()
            .border_color(if sidebar_collapsed {
                cx.theme().border.opacity(0.6)
            } else {
                cx.theme().border.opacity(0.35)
            })
            .bg(if sidebar_collapsed {
                cx.theme().secondary.opacity(0.5)
            } else {
                cx.theme().background.opacity(0.3)
            })
            .flex()
            .items_center()
            .justify_center()
            .text_color(if sidebar_collapsed {
                cx.theme().primary
            } else {
                cx.theme().muted_foreground
            })
            .cursor_pointer()
            .hover(|s| {
                s.bg(cx.theme().secondary_hover)
                    .text_color(cx.theme().foreground)
                    .border_color(cx.theme().border.opacity(0.6))
            })
            .tooltip(move |window, cx| {
                Tooltip::new(if sidebar_collapsed {
                    "Показать боковую панель (Ctrl+B)"
                } else {
                    "Скрыть боковую панель (Ctrl+B)"
                })
                .build(window, cx)
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.toggle_sidebar(cx);
            }))
            .child(Icon::new(sidebar_icon).xsmall());

        // 2. Navigation Buttons (Back & Forward arrows)
        let can_back = self.can_navigate_back();
        let btn_back = div()
            .id("btn-nav-back")
            .size(px(22.))
            .rounded(px(4.))
            .flex()
            .items_center()
            .justify_center()
            .when(can_back, |s| {
                s.cursor_pointer()
                    .text_color(cx.theme().foreground)
                    .hover(|h| h.bg(cx.theme().secondary_hover).text_color(cx.theme().foreground))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.navigate_back(window, cx);
                    }))
            })
            .when(!can_back, |s| s.text_color(cx.theme().muted_foreground.opacity(0.35)))
            .tooltip(|window, cx| Tooltip::new("Назад (Alt+Left)").build(window, cx))
            .child(Icon::new(IconName::ArrowLeft).small());

        let can_forward = self.can_navigate_forward();
        let btn_forward = div()
            .id("btn-nav-forward")
            .size(px(22.))
            .rounded(px(4.))
            .flex()
            .items_center()
            .justify_center()
            .when(can_forward, |s| {
                s.cursor_pointer()
                    .text_color(cx.theme().foreground)
                    .hover(|h| h.bg(cx.theme().secondary_hover).text_color(cx.theme().foreground))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.navigate_forward(window, cx);
                    }))
            })
            .when(!can_forward, |s| s.text_color(cx.theme().muted_foreground.opacity(0.35)))
            .tooltip(|window, cx| Tooltip::new("Вперёд (Alt+Right)").build(window, cx))
            .child(Icon::new(IconName::ArrowRight).small());

        let nav_buttons = h_flex()
            .id("capsule-nav-buttons")
            .gap_1()
            .items_center()
            .child(btn_back)
            .child(btn_forward);

        TitleBarCapsule::new("capsule-toolbar-nav")
            .gap_1()
            .px_2p5()
            .py_1()
            .child(nav_buttons)
            .child(div().mx_0p5().w(px(1.)).h(px(14.)).bg(cx.theme().border.opacity(0.4)))
            .child(toggle_sidebar_btn)
            .into_any_element()
    }
}
