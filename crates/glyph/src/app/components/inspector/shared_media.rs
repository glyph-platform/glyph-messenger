use std::path::PathBuf;

use glyph_core::ChatId;
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme, Icon, v_flex};
use gpui_kit::{App, Context, EventEmitter, FocusHandle, InteractiveElement, IntoElement, ParentElement, Render, Styled, Window, div, img, px};
use gpui_mvi_nav::NavFocusable;

use super::InspectorOutput;

pub struct SharedMediaView {
    #[allow(dead_code)]
    pub chat_id: ChatId,
    pub media_items: Vec<PathBuf>,
    pub focus_handle: FocusHandle,
}

impl SharedMediaView {
    pub fn new(chat_id: ChatId, media_items: Vec<PathBuf>, cx: &mut Context<Self>) -> Self {
        Self {
            chat_id,
            media_items,
            focus_handle: cx.focus_handle(),
        }
    }
}

impl EventEmitter<InspectorOutput> for SharedMediaView {}

impl NavFocusable for SharedMediaView {
    fn focus_handle(&self, _cx: &App) -> Option<FocusHandle> {
        Some(self.focus_handle.clone())
    }
}

impl Render for SharedMediaView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.media_items.is_empty() {
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .p_6()
                .gap_2()
                .child(
                    Icon::new(IconName::Image)
                        .size_8()
                        .text_color(cx.theme().muted_foreground),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("Нет общих медиафайлов"),
                )
        } else {
            v_flex()
                .w_full()
                .p_4()
                .gap_2()
                .children(self.media_items.iter().map(|path| {
                    let file_name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("файл")
                        .to_string();

                    div()
                        .w_full()
                        .p_2()
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().muted.opacity(0.3))
                        .hover(|s| s.bg(cx.theme().muted.opacity(0.5)))
                        .child(
                            v_flex()
                                .gap_1()
                                .child(
                                    img(path.clone())
                                        .w_full()
                                        .max_h(px(160.))
                                        .rounded(cx.theme().radius),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().foreground)
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .child(file_name),
                                ),
                        )
                }))
        }
    }
}
