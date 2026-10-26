use gpui::{App, ParentElement, Styled, div};
use lawn_ui::ActiveTheme;

use super::capsule::TitleBarCapsule;
use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn render_sync_capsule(&self, cx: &App) -> TitleBarCapsule {
        let (sync_color, sync_tooltip, sync_label): (gpui::Hsla, String, &'static str) = match self
            .state()
            .sync_status
        {
            glyph_core::SyncState::Connected => {
                (cx.theme().chart_bullish, "Синхронизация: Онлайн".to_string(), "Онлайн")
            }
            glyph_core::SyncState::Syncing { progress } => (
                cx.theme().primary,
                if progress > 0 {
                    format!("Синхронизация: {progress}%")
                } else {
                    "Синхронизация сообщений…".to_string()
                },
                "Синхронизация…",
            ),
            glyph_core::SyncState::Reconnecting => {
                (cx.theme().warning, "Повторное подключение к сети…".to_string(), "Подключение…")
            }
            glyph_core::SyncState::Offline => {
                (cx.theme().muted_foreground, "Синхронизация: Офлайн".to_string(), "Офлайн")
            }
        };

        TitleBarCapsule::new("titlebar-sync-capsule")
            .gap_1_5()
            .px_2()
            .py_1()
            .tooltip(sync_tooltip)
            .child(div().size_1p5().rounded_full().bg(sync_color))
            .child(div().text_sm().text_color(cx.theme().muted_foreground).child(sync_label))
    }
}
