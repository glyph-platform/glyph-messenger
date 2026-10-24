use glyph_core::is_image_attachment;
use glyph_ui::IconName;
use glyph_ui::button::Button;
use glyph_ui::input::Textarea;
use glyph_ui::{ActiveTheme, Disableable, Icon, Sizable, StyledExt, h_flex, v_flex};
use gpui::{
    AnyElement, Context, Focusable, IntoElement, ParentElement, Styled, Window, div, prelude::*,
};
use gpui_transit::MviContextExt;

use super::room::{ChatRoomFeature, ChatRoomIntent};

impl ChatRoomFeature {
    /// Keeps the message, attachment and send action within one composer surface.
    pub fn render_composer(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let has_text = !self.composer.read(cx).value().trim().is_empty();
        let has_attachment = self.state.pending_attachment.is_some();
        let can_send = has_text || has_attachment;
        let focused = self.composer.read(cx).focus_handle(cx).is_focused(window);

        let dispatcher = cx.dispatcher();

        v_flex()
            .w_full()
            .flex_shrink_0()
            .bg(cx.theme().background)
            .px_4()
            .pt_2()
            .pb_4()
            .child(
                v_flex()
                    .w_full()
                    .p_3()
                    .gap_3()
                    .rounded(cx.theme().radius_xl)
                    .bg(cx.theme().background)
                    .border_1()
                    .border_color(cx.theme().border)
                    .when(focused, |surface| {
                        surface.border_color(cx.theme().ring).shadow(vec![
                            gpui::BoxShadow::new(
                                gpui::px(0.),
                                gpui::px(0.),
                                cx.theme().ring.opacity(0.24),
                            )
                            .spread_radius(window.rem_size() * (2. / 14.)),
                        ])
                    })
                    .when_some(self.state.pending_attachment.clone(), |this, path| {
                        let file_name =
                            path.file_name().and_then(|n| n.to_str()).unwrap_or("Файл").to_string();
                        let is_img = is_image_attachment(Some(&file_name), None);

                        this.child(
                            h_flex()
                                .gap_2()
                                .min_w_0()
                                .items_center()
                                .p_2()
                                .rounded(cx.theme().radius_md)
                                .bg(cx.theme().muted)
                                .child(
                                    Icon::new(if is_img {
                                        IconName::Image
                                    } else {
                                        IconName::FileText
                                    })
                                    .small()
                                    .text_color(cx.theme().muted_foreground),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_sm()
                                        .font_medium()
                                        .text_color(cx.theme().foreground)
                                        .truncate()
                                        .child(file_name),
                                )
                                .child(
                                    Button::new("btn-remove-attachment")
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Close)
                                        .tooltip("Убрать вложение")
                                        .on_click(
                                            dispatcher.on_click(
                                                ChatRoomIntent::SetPendingAttachment(None),
                                            ),
                                        ),
                                ),
                        )
                    })
                    .child(
                        Textarea::new(&self.composer)
                            .accessibility_label("Сообщение")
                            .appearance(false)
                            .min_h_16(),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("btn-attach-file")
                                    .outline()
                                    .icon(IconName::Paperclip)
                                    .label("Файл…")
                                    .tooltip("Прикрепить файл (Ctrl+U)")
                                    .on_click(dispatcher.on_click(ChatRoomIntent::PickMedia)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Enter — отправить · Shift+Enter — новая строка"),
                            )
                            .child(
                                Button::new("btn-send-message")
                                    .primary()
                                    .disabled(!can_send)
                                    .label("Отправить")
                                    .tooltip("Отправить (Enter)")
                                    .on_click(dispatcher.on_click(ChatRoomIntent::SendMessage)),
                            ),
                    ),
            )
            .into_any_element()
    }
}
