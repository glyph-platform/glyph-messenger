use std::collections::HashMap;
use std::path::PathBuf;
use tokio::sync::mpsc;

use glyph_core::{
    AppCommand, ContactRecord, MessageRecord, MessageStatus, downloads_glyph_dir,
    is_image_attachment,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::attachment::{
    Attachment, AttachmentContent, AttachmentDescription, AttachmentMedia, AttachmentTitle,
};
use gpui_kit::component::bubble::{Bubble, BubbleVariant};
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::message::{
    Message, MessageAlignment, MessageContent, MessageFooter, MessageHeader,
};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, StyledExt, WindowExt, h_flex};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, div, img, prelude::*, px, relative,
};

use crate::app::state::{GlyphApp, format_message_time};

pub fn format_size(n: u64) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    }
}

pub fn split_url_punctuation(word: &str) -> (&str, &str) {
    let trimmed = word.trim_end_matches(&[',', '.', '!', '?', ';', ':', ')', ']', '}'][..]);
    let suffix = &word[trimmed.len()..];
    (trimmed, suffix)
}

pub fn render_message_row(
    msg: &MessageRecord,
    show_header: bool,
    contacts: &[ContactRecord],
    media: &HashMap<[u8; 32], PathBuf>,
    commands: &mpsc::Sender<AppCommand>,
    cx: &App,
) -> AnyElement {
    let mine = msg.outgoing;
    let sender = if mine {
        "Вы".to_string()
    } else {
        contacts
            .iter()
            .find(|c| c.endpoint_id == msg.sender)
            .map(|c| c.display_name.clone())
            .unwrap_or_else(|| msg.sender.fmt_short())
    };

    let alignment = if mine { MessageAlignment::End } else { MessageAlignment::Start };
    let mut bubble = Bubble::new()
        .alignment(alignment)
        .with_variant(if mine {
            BubbleVariant::Tinted
        } else {
            BubbleVariant::Secondary
        });

        let mut first_url = None;
        let is_short_text = msg.attachments.is_empty()
            && !msg.body.contains('\n')
            && !msg.body.contains("http://")
            && !msg.body.contains("https://")
            && msg.body.chars().count() <= 40
            && !msg.body.is_empty();

        let time_str = format_message_time(msg.timestamp_ms);

        let status_icon_widget = |mine: bool, status: MessageStatus, cx: &App| {
            if !mine {
                return None;
            }
            let (status_icon, status_color) = match status {
                MessageStatus::Pending => {
                    (IconName::Clock, cx.theme().muted_foreground.opacity(0.7))
                }
                MessageStatus::Sent => (IconName::Check, cx.theme().muted_foreground),
                MessageStatus::Delivered => {
                    (IconName::CheckCheck, cx.theme().muted_foreground)
                }
                MessageStatus::Read => (IconName::CheckCheck, cx.theme().primary),
                MessageStatus::Failed => (IconName::CircleAlert, cx.theme().danger),
            };
            Some(Icon::new(status_icon).xsmall().text_color(status_color))
        };

        if is_short_text {
            // Render short single-line text with inline timestamp to avoid square bubbles
            let mut time_chip = h_flex()
                .items_center()
                .gap_1()
                .flex_shrink_0()
                .pr(px(6.))
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(time_str.clone()),
                );
            if let Some(icon) = status_icon_widget(mine, msg.status, cx) {
                time_chip = time_chip.child(icon);
            }

            bubble = bubble.child(
                h_flex()
                    .items_end()
                    .gap_2p5()
                    .child(div().text_sm().child(msg.body.clone()))
                    .child(time_chip),
            );
        } else {
            // Render multi-line or long message text
            if !msg.body.is_empty() {
                let body = &msg.body;
                let has_url = body.contains("http://") || body.contains("https://");
                if has_url {
                    let mut parts_flex = h_flex().flex_wrap().gap_x_1();
                    for word in body.split_whitespace() {
                        if word.starts_with("http://") || word.starts_with("https://") {
                            let (url_part, punct_part) = split_url_punctuation(word);
                            let clean_url = url_part.to_string();
                            if first_url.is_none() {
                                first_url = Some(clean_url.clone());
                            }

                            let link_el = div()
                                .id(SharedString::from(format!("url-link-{}", clean_url)))
                                .text_sm()
                                .text_color(cx.theme().primary)
                                .underline()
                                .cursor_pointer()
                                .hover(|s| s.opacity(0.8))
                                .on_click(move |_, _, _| {
                                    let _ = open::that(&clean_url);
                                })
                                .child(url_part.to_string());

                            parts_flex = parts_flex.child(link_el);
                            if !punct_part.is_empty() {
                                parts_flex =
                                    parts_flex.child(div().text_sm().child(punct_part.to_string()));
                            }
                        } else {
                            parts_flex = parts_flex.child(div().text_sm().child(word.to_string()));
                        }
                    }
                    bubble = bubble.child(parts_flex);
                } else {
                    bubble = bubble.child(div().text_sm().child(msg.body.clone()));
                }
            }

            // Render attachments
            for att in &msg.attachments {
                let path = media.get(&att.blob_hash.0).cloned().or_else(|| {
                    let dl_dir = downloads_glyph_dir();
                    let candidate = dl_dir.join(&att.name);
                    if candidate.exists() { Some(candidate) } else { None }
                });
                let is_image = att.mime.starts_with("image/")
                    || is_image_attachment(Some(&att.name), Some(&att.mime));

                if is_image {
                    if let Some(path) = path.clone() {
                        let path_for_open = path.clone();
                        bubble = bubble.child(
                            div()
                                .id(format!("msg-img-{}", att.name))
                                .cursor_pointer()
                                .hover(|s| s.opacity(0.9))
                                .on_click(move |_, _, _| {
                                    let _ = open::that(&path_for_open);
                                })
                                .child(
                                    img(path)
                                        .w(px(280.))
                                        .max_h(px(220.))
                                        .rounded_lg()
                                        .border_1()
                                        .border_color(cx.theme().border),
                                ),
                        );
                    } else {
                        bubble = bubble.child(
                            Attachment::new()
                                .small()
                                .media(AttachmentMedia::new().child(
                                    Icon::new(IconName::Image)
                                        .small()
                                        .text_color(cx.theme().primary),
                                 ))
                                .content(
                                    AttachmentContent::new()
                                        .title(AttachmentTitle::new(att.name.clone()))
                                        .description(AttachmentDescription::new(format_size(
                                            att.size,
                                        ))),
                                ),
                        );
                    }
                } else {
                    let path_for_open = path.clone();
                    let att_card = Attachment::new()
                        .small()
                        .media(AttachmentMedia::new().child(
                            Icon::new(IconName::FileText).small().text_color(cx.theme().primary),
                        ))
                        .content(
                            AttachmentContent::new()
                                .title(AttachmentTitle::new(att.name.clone()))
                                .description(AttachmentDescription::new(format_size(att.size))),
                        );

                    if let Some(p) = path_for_open {
                        bubble = bubble.child(
                            div()
                                .id(format!("msg-file-{}", att.name))
                                .cursor_pointer()
                                .on_click(move |_, _, _| {
                                    let _ = open::that(&p);
                                })
                                .child(att_card),
                        );
                    } else {
                        bubble = bubble.child(att_card);
                    }
                }
            }

            // Timestamp row below multi-line or attached message
            let mut time_meta_row = h_flex()
                .w_full()
                .justify_end()
                .items_center()
                .gap_1()
                .pt_1()
                .pr(px(4.))
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(time_str),
                );
            if let Some(icon) = status_icon_widget(mine, msg.status, cx) {
                time_meta_row = time_meta_row.child(icon);
            }
            bubble = bubble.child(time_meta_row);
        }

        let chat_id = msg.chat_id;
        let message_id = msg.id;
        let body_for_copy = msg.body.clone();
        let commands_for_menu = commands.clone();
        let is_failed = msg.status == MessageStatus::Failed;

        let bubble_container = div()
            .map(|this| match alignment {
                MessageAlignment::Start => this.flex().items_start(),
                MessageAlignment::End => this.flex().items_end(),
            })
            .context_menu(move |menu, _, _| {
                let mut m = menu;
                let body_c = body_for_copy.clone();
                if !body_c.is_empty() {
                    m = m.item(
                        PopupMenuItem::new("Копировать текст")
                            .icon(IconName::Copy)
                            .on_click(move |_, window, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(body_c.clone()));
                                window.push_notification("Текст сообщения скопирован", cx);
                            }),
                    );
                }
                if let Some(url) = first_url.clone() {
                    m = m.item(
                        PopupMenuItem::new("Копировать ссылку")
                            .icon(IconName::Copy)
                            .on_click(move |_, window, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                                window.push_notification("Ссылка скопирована", cx);
                            }),
                    );
                }
                if is_failed {
                    let cmd = commands_for_menu.clone();
                    m = m.item(
                        PopupMenuItem::new("Повторить отправку")
                            .icon(IconName::RefreshCw)
                            .on_click(move |_, _, _| {
                                let _ =
                                    cmd.try_send(AppCommand::RetryMessage { chat_id, message_id });
                            }),
                    );
                }
                m
            })
            .child(bubble);

        let mut msg_el = Message::new()
            .alignment(alignment)
            .gap_1()
            .content(MessageContent::new().child(bubble_container));

        if show_header && !mine {
            let peer_avatar = contacts
                .iter()
                .find(|c| c.endpoint_id == msg.sender)
                .and_then(|c| c.avatar_hash.and_then(|h| media.get(&h.0).cloned()));

            let avatar_el: AnyElement = if let Some(src) = peer_avatar {
                img(src)
                    .size(px(24.))
                    .rounded_full()
                    .flex_shrink_0()
                    .into_any_element()
            } else {
                let initial = sender.chars().next().unwrap_or('?').to_uppercase().to_string();
                div()
                    .size(px(24.))
                    .rounded_full()
                    .bg(cx.theme().primary.opacity(0.15))
                    .border_1()
                    .border_color(cx.theme().border.opacity(0.4))
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .line_height(relative(1.0))
                            .text_color(cx.theme().primary)
                            .child(initial),
                    )
                    .into_any_element()
            };

            msg_el = msg_el
                .avatar(avatar_el)
                .header(
                    MessageHeader::new().child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(cx.theme().muted_foreground)
                            .child(sender),
                    ),
                );
        }

        if mine && is_failed {
            let cmd = commands.clone();
            let failed_footer = h_flex()
                .gap_2()
                .items_center()
                .justify_end()
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().danger)
                        .child("Не доставлено"),
                )
                .child(
                    Button::new(format!("btn-retry-{}", message_id))
                        .outline()
                        .xsmall()
                        .icon(IconName::RefreshCw)
                        .label("Повторить")
                        .on_click(move |_, _, _| {
                            let _ = cmd.try_send(AppCommand::RetryMessage { chat_id, message_id });
                        }),
                );
            msg_el = msg_el.footer(
                MessageFooter::new()
                    .content_inset(false)
                    .child(failed_footer),
            );
        }

        msg_el.into_any_element()
}

impl GlyphApp {
    #[allow(dead_code)]
    pub fn render_message_item(
        &self,
        msg: &MessageRecord,
        show_header: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        render_message_row(
            msg,
            show_header,
            &self.contacts,
            &self.media,
            &self.store.commands,
            cx,
        )
    }
}
