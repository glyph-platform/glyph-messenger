use std::path::PathBuf;

use glyph_core::{AppCommand, AppEvent, ChatId, ChatRecord};
use gpui::{AppContext, Context, Window};
use gpui_transit::MviComponent;
use lawn_ui::WindowExt;
use tokio::sync::mpsc;

use crate::app::mvi::Intent;
use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn activate_chat_room(
        &mut self,
        chat_id: ChatId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chat) = self.store.state.chats.iter().find(|c| c.id == chat_id).cloned() else {
            return;
        };
        let messages = self.store.db.messages(chat_id, 100).unwrap_or_default();
        self.store.state.messages = messages.clone();
        let contacts = self.store.state.contacts.clone();
        let media = self.store.state.media.clone();
        let my_id = self.store.state.endpoint_id;
        let online = self.store.state.online.clone();
        let sync_status = self.store.state.sync_status;
        let peer = chat.peer.or_else(|| chat.members.iter().copied().find(|m| Some(*m) != my_id));
        let has_p2p_chat = match (my_id, peer) {
            (Some(me), Some(p)) => {
                let secret_id = ChatId::secret(me, p);
                self.store.state.chats.iter().any(|c| c.id == secret_id)
            }
            _ => false,
        };
        let commands = self.store.commands.clone();

        self.store.chat_slot.activate_and_focus_in(
            crate::app::routes::ChatRoomRoute(chat_id),
            window,
            cx,
            move |_route, window, cx| {
                crate::app::features::chat_room::ChatRoomFeature::new(
                    chat,
                    messages,
                    contacts,
                    media,
                    my_id,
                    online,
                    sync_status,
                    has_p2p_chat,
                    commands,
                    window,
                    cx,
                )
            },
            |this, child, output, window, cx| {
                this.handle_chat_room_output(&child, output, window, cx);
            },
        );
    }

    pub fn handle_chat_room_output(
        &mut self,
        source: &gpui::Entity<crate::app::features::chat_room::ChatRoomFeature>,
        output: &crate::app::features::chat_room::ChatRoomOutput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::app::features::chat_room::{ChatRoomIntent, ChatRoomOutput};
        match output {
            ChatRoomOutput::SendMessage { chat_id, text, attachment } => {
                if let Err(error) = enqueue_chat_message(
                    &self.store.commands,
                    *chat_id,
                    text,
                    attachment.as_ref(),
                ) {
                    tracing::warn!(?error, "Could not enqueue chat message");
                    window.push_notification(
                        "Не удалось отправить. Текст и вложение остались в поле ввода. Повторите попытку.",
                        cx,
                    );
                    return;
                }
                source.update(cx, |room, cx| {
                    room.dispatch(
                        ChatRoomIntent::SendAccepted {
                            chat_id: *chat_id,
                            text: text.clone(),
                            attachment: attachment.clone(),
                        },
                        window,
                        cx,
                    );
                });
            }
            ChatRoomOutput::PickMedia => {
                let target_room = source.downgrade();
                cx.spawn(async move |this, cx| {
                    let path = cx
                        .background_spawn(async {
                            rfd::FileDialog::new()
                                .add_filter(
                                    "media",
                                    &[
                                        "png", "jpg", "jpeg", "gif", "webp", "mp4", "webm", "mp3",
                                        "wav", "pdf", "zip", "txt", "tar", "gz",
                                    ],
                                )
                                .pick_file()
                        })
                        .await;
                    if let Some(path) = path {
                        let _ = this.update(cx, |_this, cx| {
                            if let Some(room) = target_room.upgrade() {
                                room.update(cx, |f, cx| {
                                    f.state.pending_attachment = Some(path);
                                    cx.notify();
                                });
                            }
                        });
                    }
                })
                .detach();
            }
            ChatRoomOutput::StartCall { video } => {
                self.dispatch(Intent::StartCall { video: *video }, window, cx);
            }
            ChatRoomOutput::StartSecretChat(peer) => {
                self.dispatch(Intent::StartSecretChatWithContact(*peer), window, cx);
            }
            ChatRoomOutput::OpenPeerProfile(peer) => {
                self.open_inspector_route(
                    crate::app::routes::InspectorRoute::PeerProfile(*peer),
                    window,
                    cx,
                );
            }
            ChatRoomOutput::OpenGroupInfo(chat_id) => {
                self.open_inspector_route(
                    crate::app::routes::InspectorRoute::GroupInfo(*chat_id),
                    window,
                    cx,
                );
            }
            ChatRoomOutput::OpenSharedMedia(chat_id) => {
                self.open_inspector_route(
                    crate::app::routes::InspectorRoute::SharedMedia(*chat_id),
                    window,
                    cx,
                );
            }
            ChatRoomOutput::DeleteChat(chat_id) => {
                self.dispatch(Intent::ConfirmDeleteChat(*chat_id), window, cx);
            }
        }
    }

    pub fn sync_chat_room_event(&mut self, event: &AppEvent, cx: &mut Context<Self>) {
        let Some(active_entity) = self.store.chat_slot.active_entity().cloned() else {
            return;
        };
        let active_id = self.store.chat_slot.active_config().map(|r| r.0);

        match event {
            AppEvent::Chats(chats) => {
                let chats = chats.clone();
                active_entity.update(cx, |room, cx| {
                    let peer = room.state.chat.peer.or_else(|| {
                        room.state
                            .chat
                            .members
                            .iter()
                            .copied()
                            .find(|m| Some(*m) != room.state.my_id)
                    });
                    if let (Some(me), Some(p)) = (room.state.my_id, peer) {
                        let secret_id = ChatId::secret(me, p);
                        room.state.has_p2p_chat = chats.iter().any(|c| c.id == secret_id);
                        cx.notify();
                    }
                });
            }
            AppEvent::Messages { chat_id, messages } => {
                if active_id == Some(*chat_id) {
                    let messages = messages.clone();
                    active_entity.update(cx, |room, cx| {
                        room.state.messages = messages.clone();
                        let count = messages.len();
                        room.scroller.update(cx, |s, cx| {
                            s.reset(count, cx);
                        });
                        cx.notify();
                    });
                }
            }
            AppEvent::IncomingMessage { chat_id, message } => {
                if active_id == Some(*chat_id) {
                    let message = message.clone();
                    active_entity.update(cx, |room, cx| {
                        if !room.state.messages.iter().any(|m| m.id == message.id) {
                            room.state.messages.push(message);
                            room.scroller.update(cx, |s, cx| {
                                let _ = s.append(1, cx);
                            });
                            cx.notify();
                        }
                    });
                }
            }
            AppEvent::MessageDeliveryFailed { chat_id, message_id } => {
                if active_id == Some(*chat_id) {
                    let message_id = *message_id;
                    active_entity.update(cx, |room, cx| {
                        if let Some(pos) =
                            room.state.messages.iter().position(|m| m.id == message_id)
                        {
                            room.state.messages[pos].status = glyph_core::MessageStatus::Failed;
                            room.scroller.update(cx, |s, cx| {
                                let _ = s.remeasure_items(pos..pos + 1, cx);
                            });
                            cx.notify();
                        }
                    });
                }
            }
            AppEvent::MediaReady { hash, path } => {
                let (hash, path) = (*hash, path.clone());
                active_entity.update(cx, |room, cx| {
                    room.state.media.insert(hash, path);
                    for (idx, msg) in room.state.messages.iter().enumerate() {
                        if msg.attachments.iter().any(|a| a.blob_hash.0 == hash) {
                            room.scroller.update(cx, |s, cx| {
                                let _ = s.remeasure_items(idx..idx + 1, cx);
                            });
                        }
                    }
                    cx.notify();
                });
            }
            AppEvent::Typing { chat_id, is_typing, .. } => {
                if active_id == Some(*chat_id) {
                    let typing = if *is_typing { Some("печатает…".into()) } else { None };
                    active_entity.update(cx, |room, cx| {
                        room.state.typing = typing;
                        cx.notify();
                    });
                }
            }
            AppEvent::Contacts(contacts) => {
                let contacts = contacts.clone();
                let online = self.store.state.online.clone();
                active_entity.update(cx, |room, cx| {
                    room.state.contacts = contacts;
                    room.state.online = online;
                    cx.notify();
                });
            }
            AppEvent::PeerOnline { .. } | AppEvent::PeerOffline { .. } => {
                let online = self.store.state.online.clone();
                active_entity.update(cx, |room, cx| {
                    room.state.online = online;
                    cx.notify();
                });
            }
            AppEvent::SyncStatus(status) => {
                let status = *status;
                active_entity.update(cx, |room, cx| {
                    room.state.sync_status = status;
                    cx.notify();
                });
            }
            AppEvent::Store(store_ev) => match store_ev {
                glyph_core::StoreEvent::MessagesChanged { chat_id } => {
                    if active_id == Some(*chat_id)
                        && let Ok(messages) = self.store.db.messages(*chat_id, 100)
                    {
                        self.store.state.messages = messages.clone();
                        active_entity.update(cx, |room, cx| {
                            room.state.messages = messages;
                            let count = room.state.messages.len();
                            room.scroller.update(cx, |s, cx| {
                                s.reset(count, cx);
                            });
                            cx.notify();
                        });
                    }
                }
                glyph_core::StoreEvent::ChatsChanged => {
                    if let Ok(chats) = self.store.db.chats() {
                        let chats_clone = chats.clone();
                        active_entity.update(cx, |room, cx| {
                            let peer = room.state.chat.peer.or_else(|| {
                                room.state
                                    .chat
                                    .members
                                    .iter()
                                    .copied()
                                    .find(|m| Some(*m) != room.state.my_id)
                            });
                            if let (Some(me), Some(p)) = (room.state.my_id, peer) {
                                let secret_id = ChatId::secret(me, p);
                                room.state.has_p2p_chat =
                                    chats_clone.iter().any(|c| c.id == secret_id);
                                cx.notify();
                            }
                        });
                    }
                }
                glyph_core::StoreEvent::ContactChanged { .. } => {
                    if let Ok(contacts) = self.store.db.contacts() {
                        let online = self.store.state.online.clone();
                        active_entity.update(cx, |room, cx| {
                            room.state.contacts = contacts;
                            room.state.online = online;
                            cx.notify();
                        });
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    pub fn active_chat(&self) -> Option<&ChatRecord> {
        self.store.state.active_chat()
    }

    #[allow(dead_code)]
    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(Intent::SendMessage { text: String::new() }, window, cx);
    }

    #[allow(dead_code)]
    pub fn pick_media(&mut self, cx: &mut Context<Self>) {
        self.dispatch_no_win(Intent::PickMedia, cx);
    }

    #[allow(dead_code)]
    pub fn clear_pending_attachment(&mut self, cx: &mut Context<Self>) {
        self.dispatch_no_win(Intent::ClearPendingAttachment, cx);
    }
}

pub fn enqueue_chat_message(
    commands: &mpsc::Sender<AppCommand>,
    chat_id: ChatId,
    text: &str,
    attachment: Option<&PathBuf>,
) -> Result<(), mpsc::error::TrySendError<()>> {
    let body = text.trim();
    let mut pending = Vec::with_capacity(2);
    if let Some(path) = attachment {
        pending.push(AppCommand::SendMedia { chat_id, path: path.clone() });
    }
    if !body.is_empty() {
        pending.push(AppCommand::SendText { chat_id, body: body.to_string() });
    }

    // Reserve the complete submission so a full queue cannot send only the file.
    let permits = commands.try_reserve_many(pending.len())?;
    for (permit, command) in permits.zip(pending) {
        permit.send(command);
    }
    Ok(())
}

pub fn format_message_time(ms: u64) -> String {
    use chrono::{DateTime, Local};
    if ms == 0 {
        return String::new();
    }
    let dt = match DateTime::from_timestamp_millis(ms as i64) {
        Some(d) => d.with_timezone(&Local),
        None => return String::new(),
    };
    dt.format("%H:%M").to_string()
}

pub fn format_date_separator(ms: u64) -> String {
    use chrono::{DateTime, Datelike, Local};
    if ms == 0 {
        return String::new();
    }
    let dt = match DateTime::from_timestamp_millis(ms as i64) {
        Some(d) => d.with_timezone(&Local),
        None => return String::new(),
    };
    let now = Local::now();
    let today = now.date_naive();
    let msg_date = dt.date_naive();

    if msg_date == today {
        "Сегодня".to_string()
    } else if msg_date == today.pred_opt().unwrap_or(today) {
        "Вчера".to_string()
    } else {
        let month_str = match msg_date.month() {
            1 => "января",
            2 => "февраля",
            3 => "марта",
            4 => "апреля",
            5 => "мая",
            6 => "июня",
            7 => "июля",
            8 => "августа",
            9 => "сентября",
            10 => "октября",
            11 => "ноября",
            12 => "декабря",
            _ => "",
        };
        if msg_date.year() == today.year() {
            format!("{} {}", msg_date.day(), month_str)
        } else {
            format!("{} {} {}", msg_date.day(), month_str, msg_date.year())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_send_reserves_text_and_attachment_together() {
        let (commands, mut receiver) = mpsc::channel(1);
        let chat_id = ChatId::random();
        let attachment = PathBuf::from("message.pdf");

        let result = enqueue_chat_message(&commands, chat_id, "Message", Some(&attachment));

        assert!(matches!(result, Err(mpsc::error::TrySendError::Full(()))));
        assert!(matches!(receiver.try_recv(), Err(mpsc::error::TryRecvError::Empty)));
        assert_eq!(commands.capacity(), 1);
    }

    #[test]
    fn chat_send_enqueues_both_commands_for_the_submitted_chat() {
        let (commands, mut receiver) = mpsc::channel(2);
        let chat_id = ChatId::random();
        let attachment = PathBuf::from("message.pdf");

        enqueue_chat_message(&commands, chat_id, "  Message  ", Some(&attachment)).unwrap();

        assert!(matches!(
            receiver.try_recv(),
            Ok(AppCommand::SendMedia { chat_id: sent_chat, path })
                if sent_chat == chat_id && path == attachment
        ));
        assert!(matches!(
            receiver.try_recv(),
            Ok(AppCommand::SendText { chat_id: sent_chat, body })
                if sent_chat == chat_id && body == "Message"
        ));
        assert!(matches!(receiver.try_recv(), Err(mpsc::error::TryRecvError::Empty)));
    }

    #[test]
    fn chat_send_reports_a_closed_queue() {
        let (commands, receiver) = mpsc::channel(2);
        drop(receiver);

        let result = enqueue_chat_message(&commands, ChatId::random(), "Message", None);

        assert!(matches!(result, Err(mpsc::error::TrySendError::Closed(()))));
    }
}
