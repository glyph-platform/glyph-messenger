use gpui_kit::component::{ActiveTheme, StyledExt, h_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, div, prelude::*,
    px,
};

use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn render_updater_badge(&self, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .id("titlebar-update-area")
            .items_center()
            .gap_2()
            .when(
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
                            .flex_shrink_0()
                            .gap_1_5()
                            .items_center()
                            .px_2p5()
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
                                    this.open_settings_page(
                                        crate::app::pages::settings::PAGE_UPDATES,
                                        window,
                                        cx,
                                    );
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
            )
            .into_any_element()
    }
}
