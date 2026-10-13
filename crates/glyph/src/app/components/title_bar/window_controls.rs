use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, WindowControlArea, div, prelude::*, px,
};

use super::capsule::TitleBarCapsule;
use crate::app::state::GlyphApp;
use crate::prefs::Preferences;

impl GlyphApp {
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
                .bg(gpui_kit::rgb(0xFF5F56))
                .border_1()
                .border_color(gpui_kit::rgba(0x00000022))
                .cursor_pointer()
                .hover(|s| s.opacity(0.82))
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
                .bg(gpui_kit::rgb(0xFFBD2E))
                .border_1()
                .border_color(gpui_kit::rgba(0x00000022))
                .cursor_pointer()
                .hover(|s| s.opacity(0.82))
                .tooltip(|window, cx| Tooltip::new("Свернуть").build(window, cx))
                .on_click(cx.listener(|_, _, window, _| {
                    window.minimize_window();
                }));

            let zoom_btn = div()
                .id("traffic-btn-zoom")
                .size(px(12.))
                .rounded_full()
                .bg(gpui_kit::rgb(0x27C93F))
                .border_1()
                .border_color(gpui_kit::rgba(0x00000022))
                .cursor_pointer()
                .hover(|s| s.opacity(0.82))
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
                .px_3()
                .py_1p5()
                .child(close_btn)
                .child(min_btn)
                .child(zoom_btn)
                .into_any_element()
        } else {
            let min_btn = div()
                .id("win-btn-minimize")
                .size(px(22.))
                .rounded(px(5.))
                .flex()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .cursor_pointer()
                .hover(|s| s.bg(cx.theme().secondary_hover).text_color(cx.theme().foreground))
                .tooltip(|window, cx| Tooltip::new("Свернуть").build(window, cx))
                .when(is_windows, |this| this.window_control_area(WindowControlArea::Min))
                .on_click(cx.listener(|_, _, window, _| {
                    window.minimize_window();
                }))
                .child(Icon::new(IconName::WindowMinimize).xsmall());

            let max_btn = div()
                .id("win-btn-maximize")
                .size(px(22.))
                .rounded(px(5.))
                .flex()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .cursor_pointer()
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
                .size(px(22.))
                .rounded(px(5.))
                .flex()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .cursor_pointer()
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
                .px_2p5()
                .py_1()
                .child(min_btn)
                .child(max_btn)
                .child(close_btn)
                .into_any_element()
        }
    }
}
