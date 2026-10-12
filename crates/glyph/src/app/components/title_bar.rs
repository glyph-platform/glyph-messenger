use gpui_kit::assets::IconName;
use gpui_kit::base::InteractiveElementExt;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, StyledExt, h_flex};
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, WindowControlArea,
    div, prelude::*, px,
};

use crate::app::state::GlyphApp;
use crate::prefs::Preferences;

impl GlyphApp {
    pub fn render_title_bar(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_title =
            self.active_chat().map(|c| c.title.strip_prefix("🔒 ").unwrap_or(&c.title).to_string());
        let prefs = Preferences::global(cx);
        let is_macos_style = prefs.window_controls_style.is_macos();
        let is_windows = cfg!(target_os = "windows");
        let is_maximized = window.is_maximized();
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

        // 3. Updater badge
        let update_badge = h_flex().id("titlebar-update-area").items_center().gap_2().when(
            matches!(
                crate::updater::UpdaterState::global(cx).status,
                crate::updater::UpdateStatus::Available { .. }
                    | crate::updater::UpdateStatus::ReadyToRestart { .. }
            ),
            |el| {
                let status = crate::updater::UpdaterState::global(cx).status.clone();
                let (label, is_restart) = match status {
                    crate::updater::UpdateStatus::Available { target_version, .. } => {
                        let clean_version = target_version.trim_start_matches(['v', 'V']);
                        (format!("Доступно v{clean_version}"), false)
                    }
                    crate::updater::UpdateStatus::ReadyToRestart { .. } => {
                        ("Перезапустить".to_string(), true)
                    }
                    _ => ("".to_string(), false),
                };
                el.child(
                    h_flex()
                        .id("titlebar-update-chip")
                        .gap_1_5()
                        .items_center()
                        .px_2()
                        .py_0p5()
                        .rounded(cx.theme().radius)
                        .bg(if is_restart {
                            cx.theme().chart_bullish.opacity(0.15)
                        } else {
                            cx.theme().primary.opacity(0.15)
                        })
                        .hover(|s| s.opacity(0.85))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if is_restart {
                                let _ = crate::updater::restart_application();
                            } else {
                                this.open_settings(window, cx);
                            }
                        }))
                        .child(div().size(px(6.)).rounded_full().bg(if is_restart {
                            cx.theme().chart_bullish
                        } else {
                            cx.theme().primary
                        }))
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(if is_restart {
                                    cx.theme().chart_bullish
                                } else {
                                    cx.theme().primary
                                })
                                .child(label),
                        ),
                )
            },
        );

        // 4. Brand & Title element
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

        // 5. Navigation & Sidebar capsule on the right
        let nav_capsule = h_flex()
            .id("capsule-toolbar-nav")
            .items_center()
            .gap_1()
            .px_2p5()
            .py_1()
            .rounded_full()
            .bg(cx.theme().tokens.sidebar.opacity(0.85))
            .border_1()
            .border_color(cx.theme().border.opacity(0.45))
            .shadow_sm()
            .child(nav_buttons)
            .child(
                div()
                    .mx_0p5()
                    .w(px(1.))
                    .h(px(14.))
                    .bg(cx.theme().border.opacity(0.4)),
            )
            .child(toggle_sidebar_btn);

        // 6. Window controls capsule on the right
        let window_controls_capsule = if is_macos_style {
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

            h_flex()
                .id("capsule-window-controls")
                .items_center()
                .gap_2()
                .px_3()
                .py_1p5()
                .rounded_full()
                .bg(cx.theme().tokens.sidebar.opacity(0.85))
                .border_1()
                .border_color(cx.theme().border.opacity(0.45))
                .shadow_sm()
                .child(close_btn)
                .child(min_btn)
                .child(zoom_btn)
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

            h_flex()
                .id("capsule-window-controls")
                .items_center()
                .gap_1()
                .px_2p5()
                .py_1()
                .rounded_full()
                .bg(cx.theme().tokens.sidebar.opacity(0.85))
                .border_1()
                .border_color(cx.theme().border.opacity(0.45))
                .shadow_sm()
                .child(min_btn)
                .child(max_btn)
                .child(close_btn)
        };

        // 7. Left Area & Center Drag Area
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
