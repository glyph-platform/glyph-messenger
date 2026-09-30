use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, StyledExt, TitleBar, h_flex};
use gpui_kit::{Context, IntoElement, ParentElement, Styled, div, prelude::*, px};

use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        TitleBar::new()
            .on_close_window(|_, window, _| {
                window.minimize_window();
            })
            .child(
                h_flex()
                    .w_full()
                    .h_full()
                    .items_center()
                    .px_2()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().primary)
                            .child("GLYPH"),
                    )
                    .child(
                        h_flex()
                            .id("titlebar-status-chip")
                            .gap_1_5()
                            .items_center()
                            .px_1_5()
                            .py_0p5()
                            .rounded(cx.theme().radius)
                            .hover(|s| s.bg(cx.theme().muted.opacity(0.5)))
                            .cursor_pointer()
                            .tooltip(|window, cx| {
                                Tooltip::new("Сменить статус (Онлайн / Занят / Не в сети)").build(window, cx)
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.cycle_status(window, cx);
                            }))
                            .child(div().size(px(6.)).rounded_full().bg(self.user_status.color(cx)))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(self.user_status.as_str()),
                            ),
                    )
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child("·"))
                    .child({
                        let (sync_label, sync_color, sync_tooltip) = match self.sync_status {
                            glyph_core::SyncState::Connected => (
                                "Облако: Онлайн",
                                cx.theme().chart_bullish,
                                "Подключено к серверу синхронизации",
                            ),
                            glyph_core::SyncState::Syncing { .. } => (
                                "Синхронизация…",
                                cx.theme().primary,
                                "Загрузка сообщений с сервера",
                            ),
                            glyph_core::SyncState::Reconnecting => (
                                "Подключение…",
                                cx.theme().warning,
                                "Повторное подключение к серверу",
                            ),
                            glyph_core::SyncState::Offline => (
                                "Облако: Офлайн",
                                cx.theme().muted_foreground,
                                "Сервер недоступен (сообщения сохраняются в локальный outbox)",
                            ),
                        };
                        h_flex()
                            .id("titlebar-sync-chip")
                            .gap_1_5()
                            .items_center()
                            .px_1_5()
                            .py_0p5()
                            .rounded(cx.theme().radius)
                            .hover(|s| s.bg(cx.theme().muted.opacity(0.5)))
                            .tooltip(move |window, cx| {
                                Tooltip::new(sync_tooltip).build(window, cx)
                            })
                            .child(div().size(px(6.)).rounded_full().bg(sync_color))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(sync_label),
                            )
                    })
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child("·"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(self.status.clone()),
                    )
                    .when(
                        matches!(
                            crate::updater::UpdaterState::global(cx).status,
                            crate::updater::UpdateStatus::Available { .. }
                                | crate::updater::UpdateStatus::ReadyToRestart { .. }
                        ),
                        |el| {
                            let status = crate::updater::UpdaterState::global(cx).status.clone();
                            let (label, is_restart) = match status {
                                crate::updater::UpdateStatus::Available {
                                    target_version, ..
                                } => (format!("Доступно {target_version}"), false),
                                crate::updater::UpdateStatus::ReadyToRestart { .. } => {
                                    ("Перезапустить для обновления".to_string(), true)
                                }
                                _ => ("".to_string(), false),
                            };
                            el.child(
                                div().text_xs().text_color(cx.theme().muted_foreground).child("·"),
                            )
                            .child(
                                h_flex()
                                    .id("update-status-chip")
                                    .gap_1()
                                    .items_center()
                                    .px_1_5()
                                    .py_0p5()
                                    .rounded(cx.theme().radius)
                                    .bg(if is_restart {
                                        cx.theme().chart_bullish.opacity(0.15)
                                    } else {
                                        cx.theme().primary.opacity(0.15)
                                    })
                                    .hover(|s| s.opacity(0.85))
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
                    ),
            )
    }
}
