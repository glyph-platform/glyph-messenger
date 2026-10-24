use glyph_ui::Button;
use glyph_ui::IconName;
use glyph_ui::separator::Separator;
use glyph_ui::tooltip::Tooltip;
use glyph_ui::{ActiveTheme, Icon, Sizable};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, WindowControlArea, div, prelude::*, px,
};

use super::capsule::TitleBarCapsule;
use crate::app::state::GlyphApp;
use crate::prefs::Preferences;

impl GlyphApp {
    /// Renders the app navigation controls (Back, Forward, Toggle Sidebar)
    /// cleanly separated on the leading (left) side of the title bar.
    pub fn render_nav_controls(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let prefs = Preferences::global(cx);
        let is_sidebar_right = prefs.sidebar_side.is_right();
        let sidebar_open = self.workspace_sidebar_is_open(window, cx);
        let sidebar_icon =
            if is_sidebar_right { IconName::PanelRight } else { IconName::PanelLeft };

        let can_back = self.can_navigate_back();
        let btn_back = Button::new("btn-nav-back")
            .ghost()
            .xsmall()
            .disabled(!can_back)
            .icon(IconName::ArrowLeft)
            .tooltip("Назад (Alt+Left)")
            .on_click(cx.listener(|this, _, window, cx| this.navigate_back(window, cx)));

        let can_forward = self.can_navigate_forward();
        let btn_forward = Button::new("btn-nav-forward")
            .ghost()
            .xsmall()
            .disabled(!can_forward)
            .icon(IconName::ArrowRight)
            .tooltip("Вперёд (Alt+Right)")
            .on_click(cx.listener(|this, _, window, cx| this.navigate_forward(window, cx)));

        let toggle_sidebar_btn = Button::new("btn-toggle-sidebar")
            .ghost()
            .xsmall()
            .selected(sidebar_open)
            .icon(sidebar_icon)
            .tooltip(if sidebar_open {
                "Скрыть список (Ctrl+B)"
            } else {
                "Показать список (Ctrl+B)"
            })
            .on_click(cx.listener(|this, _, window, cx| this.toggle_workspace_sidebar(window, cx)));

        TitleBarCapsule::new("capsule-nav-controls")
            .gap_0p5()
            .px_1p5()
            .py_0p5()
            .child(btn_back)
            .child(btn_forward)
            .child(Separator::vertical().h_3())
            .child(toggle_sidebar_btn)
            .into_any_element()
    }

    /// Renders standard OS window controls (Min, Max, Close / macOS traffic lights),
    /// strictly isolated from application navigation.
    pub fn render_window_controls(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let prefs = Preferences::global(cx);
        let is_macos_style = prefs.window_controls_style.is_macos();
        let is_windows = cfg!(target_os = "windows");
        let is_maximized = window.is_maximized();

        if is_macos_style {
            let close_btn = div()
                .id("traffic-btn-close")
                .size(px(12.))
                .rounded_full()
                .bg(cx.theme().danger)
                .border_1()
                .border_color(cx.theme().border)
                .cursor_default()
                .hover(|s| s.opacity(0.8))
                .tooltip(|window, cx| Tooltip::new("Закрыть").build(window, cx))
                .on_click(cx.listener(|this, _, window, _| {
                    if this.has_tray() {
                        crate::app::hide_window(window);
                    } else {
                        window.minimize_window();
                    }
                }));

            let min_btn = div()
                .id("traffic-btn-minimize")
                .size(px(12.))
                .rounded_full()
                .bg(cx.theme().warning)
                .border_1()
                .border_color(cx.theme().border)
                .cursor_default()
                .hover(|s| s.opacity(0.8))
                .tooltip(|window, cx| Tooltip::new("Свернуть").build(window, cx))
                .on_click(cx.listener(|_, _, window, _| {
                    window.minimize_window();
                }));

            let zoom_btn = div()
                .id("traffic-btn-zoom")
                .size(px(12.))
                .rounded_full()
                .bg(cx.theme().chart_bullish)
                .border_1()
                .border_color(cx.theme().border)
                .cursor_default()
                .hover(|s| s.opacity(0.8))
                .tooltip(move |window, cx| {
                    Tooltip::new(if is_maximized {
                        "Восстановить"
                    } else {
                        "Развернуть"
                    })
                    .build(window, cx)
                })
                .on_click(cx.listener(|_, _, window, _| {
                    window.zoom_window();
                }));

            TitleBarCapsule::new("capsule-window-controls")
                .gap_2()
                .px_2p5()
                .py_1()
                .child(close_btn)
                .child(min_btn)
                .child(zoom_btn)
                .into_any_element()
        } else {
            let min_btn = div()
                .id("win-btn-minimize")
                .size(px(24.))
                .rounded(px(4.))
                .flex()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .cursor_default()
                .hover(|s| s.bg(cx.theme().secondary_hover).text_color(cx.theme().foreground))
                .tooltip(|window, cx| Tooltip::new("Свернуть").build(window, cx))
                .when(is_windows, |this| this.window_control_area(WindowControlArea::Min))
                .on_click(cx.listener(|_, _, window, _| {
                    window.minimize_window();
                }))
                .child(Icon::new(IconName::WindowMinimize).xsmall());

            let max_btn = div()
                .id("win-btn-maximize")
                .size(px(24.))
                .rounded(px(4.))
                .flex()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .cursor_default()
                .hover(|s| s.bg(cx.theme().secondary_hover).text_color(cx.theme().foreground))
                .tooltip(move |window, cx| {
                    Tooltip::new(if is_maximized {
                        "Восстановить"
                    } else {
                        "Развернуть"
                    })
                    .build(window, cx)
                })
                .when(is_windows, |this| this.window_control_area(WindowControlArea::Max))
                .on_click(cx.listener(|_, _, window, _| {
                    window.zoom_window();
                }))
                .child(
                    Icon::new(if is_maximized {
                        IconName::WindowRestore
                    } else {
                        IconName::WindowMaximize
                    })
                    .xsmall(),
                );

            let close_btn = div()
                .id("win-btn-close")
                .size(px(24.))
                .rounded(px(4.))
                .flex()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .cursor_default()
                .hover(|s| s.bg(cx.theme().danger).text_color(cx.theme().danger_foreground))
                .active(|s| s.bg(cx.theme().danger_active))
                .tooltip(|window, cx| Tooltip::new("Закрыть").build(window, cx))
                .when(is_windows, |this| this.window_control_area(WindowControlArea::Close))
                .on_click(cx.listener(|this, _, window, _| {
                    if this.has_tray() {
                        crate::app::hide_window(window);
                    } else {
                        window.minimize_window();
                    }
                }))
                .child(Icon::new(IconName::WindowClose).xsmall());

            TitleBarCapsule::new("capsule-window-controls")
                .gap_1()
                .px_2()
                .py_0p5()
                .child(min_btn)
                .child(max_btn)
                .child(close_btn)
                .into_any_element()
        }
    }
}
