use std::collections::HashMap;
use std::path::PathBuf;
use tokio::sync::mpsc;

use glyph_core::{
    AppCommand, ContactRecord, MessageRecord, MessageStatus, downloads_glyph_dir,
    is_image_attachment,
};
use lawn_ui::IconName;
use lawn_ui::attachment::{
    Attachment, AttachmentContent, AttachmentDescription, AttachmentMedia, AttachmentTitle,
};
use lawn_ui::bubble::{Bubble, BubbleVariant};
use lawn_ui::button::Button;
use lawn_ui::menu::{ContextMenuExt, PopupMenuItem};
use lawn_ui::message::{Message, MessageAlignment, MessageContent, MessageFooter, MessageHeader};
use lawn_ui::{ActiveTheme, Icon, Sizable, StyledExt, WindowExt, h_flex};
use gpui::{
    AnyElement, App, ClipboardItem, Context, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, div, img, prelude::*, relative,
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
    let mut bubble = Bubble::new().alignment(alignment).with_variant(if mine {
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
    let metadata_color =
        if mine { cx.theme().primary_foreground.opacity(0.8) } else { cx.theme().muted_foreground };

    let status_widget = |mine: bool, status: MessageStatus| {
        if !mine {
            return None;
        }
        let (status_icon, status_label) = match status {
            MessageStatus::Pending => (IconName::Clock, "В очереди"),
            MessageStatus::Sent => (IconName::Check, "Отправлено"),
            MessageStatus::Delivered => (IconName::CheckCheck, "Доставлено"),
            MessageStatus::Read => (IconName::CheckCheck, "Прочитано"),
            MessageStatus::Failed => (IconName::CircleAlert, "Не доставлено"),
        };
        Some(
            h_flex()
                .gap_1()
                .text_color(metadata_color)
                .child(Icon::new(status_icon).xsmall())
                .child(div().text_xs().child(status_label)),
        )
    };

    if is_short_text {
        // Render short single-line text with inline timestamp to avoid square bubbles
        let mut time_chip = h_flex()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .child(div().text_xs().text_color(metadata_color).child(time_str.clone()));
        if let Some(icon) = status_widget(mine, msg.status) {
            time_chip = time_chip.child(icon);
        }

        bubble = bubble.child(
            h_flex()
                .items_end()
                .gap_2p5()
                .child(div().min_w_0().text_base().child(msg.body.clone()))
                .child(time_chip),
        );
    } else {
        // Render multi-line or long message text
        if !msg.body.is_empty() {
            let body = &msg.body;
            let finder = linkify::LinkFinder::new();
            let spans: Vec<_> = finder.spans(body).collect();
            let has_url = spans.iter().any(|s| s.kind() == Some(&linkify::LinkKind::Url));

            if has_url {
                let mut parts_flex = h_flex().flex_wrap().gap_x_1();
                for span in spans {
                    match span.kind() {
                        Some(linkify::LinkKind::Url) => {
                            let clean_url = span.as_str().to_string();
                            if first_url.is_none() {
                                first_url = Some(clean_url.clone());
                            }

                            let url_to_open = clean_url.clone();
                            let link_el = div()
                                .id(SharedString::from(format!(
                                    "url-link-{}-{}",
                                    msg.id, clean_url
                                )))
                                .text_base()
                                .text_color(if mine {
                                    cx.theme().primary_foreground
                                } else {
                                    cx.theme().primary
                                })
                                .underline()
                                .cursor_pointer()
                                .hover(|s| s.opacity(0.8))
                                .on_click(move |_, _, _| {
                                    let _ = open::that(&url_to_open);
                                })
                                .child(clean_url);

                            parts_flex = parts_flex.child(link_el);
                        }
                        _ => {
                            let text = span.as_str();
                            if !text.is_empty() {
                                parts_flex =
                                    parts_flex.child(div().text_base().child(text.to_string()));
                            }
                        }
                    }
                }
                bubble = bubble.child(parts_flex);
            } else {
                bubble = bubble.child(div().text_base().child(msg.body.clone()));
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
                            .id(format!("msg-img-{}-{:?}", msg.id, att.blob_hash.0))
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.9))
                            .on_click(move |_, _, _| {
                                let _ = open::that(&path_for_open);
                            })
                            .child(
                                img(path)
                                    .w_64()
                                    .max_h_56()
                                    .rounded(cx.theme().radius_lg)
                                    .border_1()
                                    .border_color(cx.theme().border),
                            ),
                    );
                } else {
                    bubble = bubble.child(
                        Attachment::new()
                            .small()
                            .media(AttachmentMedia::new().child(
                                Icon::new(IconName::Image).small().text_color(cx.theme().primary),
                            ))
                            .content(
                                AttachmentContent::new()
                                    .title(AttachmentTitle::new(att.name.clone()))
                                    .description(AttachmentDescription::new(format_size(att.size))),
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
                            .id(format!("msg-file-{}-{:?}", msg.id, att.blob_hash.0))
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
            .child(div().text_xs().text_color(metadata_color).child(time_str));
        if let Some(icon) = status_widget(mine, msg.status) {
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
                m = m.item(PopupMenuItem::new("Копировать текст").icon(IconName::Copy).on_click(
                    move |_, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(body_c.clone()));
                        window.push_notification("Текст сообщения скопирован", cx);
                    },
                ));
            }
            if let Some(url) = first_url.clone() {
                m = m.item(PopupMenuItem::new("Копировать ссылку").icon(IconName::Copy).on_click(
                    move |_, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                        window.push_notification("Ссылка скопирована", cx);
                    },
                ));
            }
            if is_failed {
                let cmd = commands_for_menu.clone();
                m = m.item(
                    PopupMenuItem::new("Повторить отправку").icon(IconName::RefreshCw).on_click(
                        move |_, _, _| {
                            let _ = cmd.try_send(AppCommand::RetryMessage { chat_id, message_id });
                        },
                    ),
                );
            }
            m
        })
        .child(bubble);

    let mut msg_el = Message::new()
        .alignment(alignment)
        .gap_2()
        .content(MessageContent::new().child(bubble_container));

    if show_header && !mine {
        let peer_avatar = contacts
            .iter()
            .find(|c| c.endpoint_id == msg.sender)
            .and_then(|c| c.avatar_hash.and_then(|h| media.get(&h.0).cloned()));

        let avatar_el: AnyElement = if let Some(src) = peer_avatar {
            img(src).size_6().rounded_full().flex_shrink_0().into_any_element()
        } else {
            let initial = sender.chars().next().unwrap_or('?').to_uppercase().to_string();
            div()
                .size_6()
                .rounded_full()
                .bg(cx.theme().muted)
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .line_height(relative(1.0))
                        .text_color(cx.theme().muted_foreground)
                        .child(initial),
                )
                .into_any_element()
        };

        msg_el = msg_el.avatar(avatar_el).header(MessageHeader::new().child(
            div().text_xs().font_medium().text_color(cx.theme().muted_foreground).child(sender),
        ));
    }

    if mine && is_failed {
        let cmd = commands.clone();
        let failed_footer = h_flex()
            .gap_2()
            .items_center()
            .justify_end()
            .child(div().text_xs().text_color(cx.theme().danger).child("Не доставлено"))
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
        msg_el = msg_el.footer(MessageFooter::new().content_inset(false).child(failed_footer));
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
        render_message_row(msg, show_header, &self.state().contacts, &self.state().media, &self.store.commands, cx)
    }
}
