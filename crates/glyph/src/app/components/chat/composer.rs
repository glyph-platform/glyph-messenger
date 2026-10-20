use glyph_core::is_image_attachment;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, Styled, div, prelude::*, px};
use gpui_transit::MviContextExt;

use super::message_item::format_size;
use super::room::{ChatRoomFeature, ChatRoomIntent};

impl ChatRoomFeature {
    /// Renders an ergonomic, unified composer surface pinned at the bottom of the chat room.
    pub fn render_composer(&self, cx: &mut Context<Self>) -> AnyElement {
        let has_text = !self.composer.read(cx).value().trim().is_empty();
        let has_attachment = self.state.pending_attachment.is_some();
        let can_send = has_text || has_attachment;

        let dispatcher = cx.dispatcher();

        v_flex()
            .w_full()
            .flex_shrink_0()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .px_4()
            .py_3()
            .child(
                // Unified composer card surface
                v_flex()
                    .w_full()
                    .p_2()
                    .gap_2()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().tokens.sidebar_accent.opacity(0.35))
                    .border_1()
                    .border_color(cx.theme().border)
                    .hover(|s| s.border_color(cx.theme().border))
                    // Draft attachment tray
                    .when_some(self.state.pending_attachment.clone(), |this, path| {
                        let file_name = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("Файл")
                            .to_string();
                        let is_img = is_image_attachment(Some(&file_name), None);
                        let size_str = std::fs::metadata(&path)
                            .map(|m| format_size(m.len()))
                            .unwrap_or_default();

                        this.child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .px_2p5()
                                .py_1()
                                .rounded(cx.theme().radius)
                                .bg(cx.theme().background)
                                .border_1()
                                .border_color(cx.theme().border.opacity(0.6))
                                .child(
                                    Icon::new(if is_img {
                                        IconName::Image
                                    } else {
                                        IconName::FileText
                                    })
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
                                        .min_w_0()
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
                                            this.state.pending_attachment = None;
                                            cx.notify();
                                        })),
                                ),
                        )
                    })
                    // Bottom interaction row: Attach Button + Expanding Textarea + Send Button
                    .child(
                        h_flex()
                            .w_full()
                            .items_end()
                            .gap_2()
                            .child(
                                Button::new("btn-attach-file")
                                    .ghost()
                                    .small()
                                    .icon(IconName::Paperclip)
                                    .tooltip("Прикрепить файл (Ctrl+U)")
                                    .on_click(dispatcher.on_click(ChatRoomIntent::PickMedia)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .py_0p5()
                                    .child(Textarea::new(&self.composer).appearance(false)),
                            )
                            .child(
                                Button::new("btn-send-message")
                                    .when(can_send, |b| b.primary())
                                    .when(!can_send, |b| b.ghost().disabled(true))
                                    .small()
                                    .icon(IconName::Send)
                                    .tooltip(if can_send {
                                        "Отправить (Enter)"
                                    } else {
                                        "Напишите сообщение…"
                                    })
                                    .on_click(dispatcher.on_click(ChatRoomIntent::SendMessage)),
                            ),
                    ),
            )
            .into_any_element()
    }
}
