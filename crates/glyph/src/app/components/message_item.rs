use glyph_core::{
    AppCommand, MessageRecord, MessageStatus, downloads_glyph_dir, is_image_attachment,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::attachment::{
    Attachment, AttachmentContent, AttachmentDescription, AttachmentMedia, AttachmentTitle,
};
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::bubble::{Bubble, BubbleVariant};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::message::{
    Message, MessageAlignment, MessageContent, MessageFooter, MessageHeader,
};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex};
use gpui_kit::{
    Context, IntoElement, ParentElement, SharedString, Styled, div, img, px,
};

use crate::app::state::GlyphApp;

pub fn format_size(n: u64) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    }
}

impl GlyphApp {
    pub fn render_message_item(&self, msg: &MessageRecord, cx: &Context<Self>) -> impl IntoElement {
        let mine = msg.outgoing;
        let sender = if mine {
            "вы".to_string()
        } else {
            self.contacts
                .iter()
                .find(|c| c.endpoint_id == msg.sender)
                .map(|c| c.display_name.clone())
                .unwrap_or_else(|| msg.sender.fmt_short())
        };
        let mut bubble = Bubble::new().with_variant(if mine {
            BubbleVariant::Filled
        } else {
            BubbleVariant::Secondary
        });
        if !msg.body.is_empty() {
            bubble = bubble.child(div().text_sm().child(msg.body.clone()));
        }
        for att in &msg.attachments {
            let path = self.media.get(&att.blob_hash.0).cloned().or_else(|| {
                let dl_dir = downloads_glyph_dir();
                let candidate = dl_dir.join(&att.name);
                if candidate.exists() { Some(candidate) } else { None }
            });
            let is_image = att.mime.starts_with("image/")
                || is_image_attachment(Some(&att.name), Some(&att.mime));
            if is_image {
                if let Some(path) = path {
                    bubble = bubble.child(
                        img(path)
                            .w(px(260.))
                            .max_h(px(200.))
                            .rounded_lg()
                            .border_1()
                            .border_color(cx.theme().border),
                    );
                } else {
                    bubble = bubble.child(
                        Attachment::new()
                            .small()
                            .media(
                                AttachmentMedia::new().child(
                                    Icon::new(IconName::Image)
                                        .small()
                                        .text_color(cx.theme().primary),
                                ),
                            )
                            .content(
                                AttachmentContent::new()
                                    .title(AttachmentTitle::new(att.name.clone()))
                                    .description(AttachmentDescription::new(format_size(att.size))),
                            ),
                    );
                }
            } else {
                bubble = bubble.child(
                    Attachment::new()
                        .small()
                        .media(
                            AttachmentMedia::new().child(
                                Icon::new(IconName::FileText)
                                    .small()
                                    .text_color(cx.theme().primary),
                            ),
                        )
                        .content(
                            AttachmentContent::new()
                                .title(AttachmentTitle::new(att.name.clone()))
                                .description(AttachmentDescription::new(format_size(att.size))),
                        ),
                );
            }
        }
        let mut msg_el = Message::new()
            .alignment(if mine {
                MessageAlignment::End
            } else {
                MessageAlignment::Start
            })
            .avatar(Avatar::new().name(sender.clone()).small())
            .header(MessageHeader::new().child(sender))
            .content(MessageContent::new().bubble(bubble));

        if mine {
            let chat_id = msg.chat_id;
            let message_id = msg.id;
            let footer_el = match msg.status {
                MessageStatus::Pending => h_flex()
                    .gap_1()
                    .items_center()
                    .text_color(cx.theme().muted_foreground)
                    .child(Icon::new(IconName::Clock).small())
                    .child(div().text_xs().child("Отправка…"))
                    .into_any_element(),
                MessageStatus::Sent => h_flex()
                    .gap_1()
                    .items_center()
                    .text_color(cx.theme().muted_foreground)
                    .child(Icon::new(IconName::Check).small())
                    .child(div().text_xs().child("Отправлено"))
                    .into_any_element(),
                MessageStatus::Delivered => h_flex()
                    .gap_1()
                    .items_center()
                    .text_color(cx.theme().muted_foreground)
                    .child(Icon::new(IconName::CheckCheck).small())
                    .child(div().text_xs().child("Доставлено"))
                    .into_any_element(),
                MessageStatus::Read => h_flex()
                    .gap_1()
                    .items_center()
                    .text_color(cx.theme().primary)
                    .child(Icon::new(IconName::CheckCheck).small())
                    .child(div().text_xs().child("Прочитано"))
                    .into_any_element(),
                MessageStatus::Failed => h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .text_color(cx.theme().danger)
                            .child(Icon::new(IconName::CircleAlert).small())
                            .child(div().text_xs().child("Не доставлено")),
                    )
                    .child(
                        Button::new(SharedString::from(format!("retry-{}", message_id)))
                            .danger()
                            .xsmall()
                            .icon(IconName::RefreshCw)
                            .label("Отправить снова")
                            .on_click(cx.listener(move |this, _, _, _| {
                                let _ = this.commands.try_send(AppCommand::RetryMessage {
                                    chat_id,
                                    message_id,
                                });
                            })),
                    )
                    .into_any_element(),
            };
            msg_el = msg_el.footer(MessageFooter::new().child(footer_el));
        }
        msg_el
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_size() {
        assert_eq!(format_size(500), "500 B");
        assert_eq!(format_size(1024), "1.0 KB");
        assert_eq!(format_size(2048), "2.0 KB");
        assert_eq!(format_size(1024 * 1024), "1.0 MB");
        assert_eq!(format_size(5 * 1024 * 1024), "5.0 MB");
    }
}
