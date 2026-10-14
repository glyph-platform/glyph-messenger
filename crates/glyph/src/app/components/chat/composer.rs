use glyph_core::is_image_attachment;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, Styled, div, prelude::*, px};

use super::message_item::format_size;
use crate::app::state::GlyphApp;

impl GlyphApp {
    #[allow(dead_code)]
    pub fn render_composer(&self, cx: &mut Context<Self>) -> AnyElement {
        let has_text = !self.store.composer.read(cx).value().trim().is_empty();
        let has_attachment = self.pending_attachment.is_some();
        let can_send = has_text || has_attachment;

        v_flex()
            .w_full()
            .flex_shrink_0()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .px_3()
            .py_2()
            .gap_1_5()
            // Draft Tray (if an attachment is selected)
            .when_some(self.pending_attachment.clone(), |this, path| {
                let file_name =
                    path.file_name().and_then(|n| n.to_str()).unwrap_or("Файл").to_string();
                let is_img = is_image_attachment(Some(&file_name), None);
                let size_str =
                    std::fs::metadata(&path).map(|m| format_size(m.len())).unwrap_or_default();

                this.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .px_2p5()
                        .py_1()
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().muted.opacity(0.5))
                        .child(
                            Icon::new(if is_img { IconName::Image } else { IconName::FileText })
                                .small()
                                .text_color(cx.theme().primary),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(cx.theme().foreground)
                                .max_w(px(260.))
                                .truncate()
                                .child(file_name),
                        )
                        .when(!size_str.is_empty(), |el| {
                            el.child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("({size_str})")),
                            )
                        })
                        .child(
                            Button::new("btn-remove-attachment")
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .tooltip("Удалить вложение")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dispatch_no_win(
                                        crate::app::mvi::Intent::ClearPendingAttachment,
                                        cx,
                                    );
                                })),
                        ),
                )
            })
            // Composer input row
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_end()
                    .child(
                        Button::new("attach")
                            .ghost()
                            .icon(IconName::Paperclip)
                            .tooltip("Прикрепить файл (Ctrl+U)")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.dispatch_no_win(crate::app::mvi::Intent::PickMedia, cx);
                            })),
                    )
                    .child(div().flex_1().min_w_0().child(Textarea::new(&self.store.composer)))
                    .child(
                        Button::new("send")
                            .when(can_send, |b| b.primary())
                            .when(!can_send, |b| b.ghost())
                            .icon(IconName::Send)
                            .tooltip(if can_send {
                                "Отправить (Enter)"
                            } else {
                                "Напишите сообщение…"
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.dispatch(
                                    crate::app::mvi::Intent::SendMessage { text: String::new() },
                                    window,
                                    cx,
                                );
                            })),
                    ),
            )
            .into_any_element()
    }
}
