use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use chrono::{DateTime, Datelike, Local};
use glyph_core::{
    AppCommand, ChatId, ChatKind, ChatRecord, ChatType, ContactRecord, EndpointId, MessageRecord,
    PresenceStatus, SyncState, is_image_attachment,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::empty::{
    Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle,
};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement,
    ParentElement, Render, SharedString, StyleRefinement, Styled, Subscription, Window, div, img,
    prelude::*, px,
};
use gpui_mvi_nav::{MviComponent, MviContextExt, NavFocusable};
use tokio::sync::mpsc;

use super::message_item::{format_size, render_message_row};
use crate::app::state::{format_date_separator, format_last_seen};

#[derive(Clone, Debug)]
pub struct ChatRoomState {
    pub chat: ChatRecord,
    pub messages: Vec<MessageRecord>,
    pub pending_attachment: Option<PathBuf>,
    pub contacts: Vec<ContactRecord>,
    pub media: HashMap<[u8; 32], PathBuf>,
    pub my_id: Option<EndpointId>,
    pub online: HashSet<EndpointId>,
    pub typing: Option<String>,
    pub sync_status: SyncState,
    pub has_p2p_chat: bool,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub enum ChatRoomIntent {
    AppendMessage(MessageRecord),
    SetMessages(Vec<MessageRecord>),
    UpdateChat(ChatRecord),
    UpdateContacts(Vec<ContactRecord>),
    UpdateOnline(HashSet<EndpointId>),
    UpdateTyping(Option<String>),
    UpdateSyncStatus(SyncState),
    UpdateHasP2pChat(bool),
    UpdateMedia(HashMap<[u8; 32], PathBuf>),
    SetPendingAttachment(Option<PathBuf>),
    MessageDeliveryFailed(glyph_core::MessageId),
    MediaReady { hash: [u8; 32], path: PathBuf },
    ScrollToEnd,
    SendMessage,
    PickMedia,
    StartCall { video: bool },
    OpenPeerProfile,
    OpenGroupInfo,
    DeleteChat,
}

#[derive(Clone, Debug)]
pub enum ChatRoomOutput {
    SendMessage { chat_id: ChatId, text: String, attachment: Option<PathBuf> },
    PickMedia,
    StartCall { video: bool },
    StartSecretChat(EndpointId),
    OpenPeerProfile(EndpointId),
    OpenGroupInfo(ChatId),
    DeleteChat(ChatId),
}

/// Feature slice for a single chat room, instantiated and cached by `SlotNavigator`.
pub struct ChatRoomFeature {
    pub state: ChatRoomState,
    pub scroller: Entity<MessageScrollerState>,
    pub composer: Entity<TextareaState>,
    #[allow(dead_code)]
    pub focus_handle: FocusHandle,
    pub commands: mpsc::Sender<AppCommand>,
    _subscriptions: Vec<Subscription>,
}

impl ChatRoomFeature {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        chat: ChatRecord,
        messages: Vec<MessageRecord>,
        contacts: Vec<ContactRecord>,
        media: HashMap<[u8; 32], PathBuf>,
        my_id: Option<EndpointId>,
        online: HashSet<EndpointId>,
        sync_status: SyncState,
        has_p2p_chat: bool,
        commands: mpsc::Sender<AppCommand>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let msg_count = messages.len();
        let scroller = cx.new(|cx| MessageScrollerState::new(msg_count, cx));
        let placeholder = if chat.chat_type == ChatType::P2PSecret {
            "Секретный P2P чат (сообщения не сохраняются на сервере)…"
        } else {
            "Напишите сообщение… (Enter — отправить, Shift+Enter — новая строка)"
        };
        let composer = cx.new(|cx| TextareaState::new(window, cx).placeholder(placeholder));

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.observe(&scroller, |_this, _state, cx| cx.notify()));
        subscriptions.push(cx.subscribe_in(
            &composer,
            window,
            |this, _state, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { secondary: false, shift: false }) {
                    this.dispatch(ChatRoomIntent::SendMessage, window, cx);
                }
            },
        ));

        let state = ChatRoomState {
            chat,
            messages,
            pending_attachment: None,
            contacts,
            media,
            my_id,
            online,
            typing: None,
            sync_status,
            has_p2p_chat,
        };

        Self {
            state,
            scroller,
            composer,
            focus_handle: cx.focus_handle(),
            commands,
            _subscriptions: subscriptions,
        }
    }

    #[allow(dead_code)]
    pub fn chat_id(&self) -> ChatId {
        self.state.chat.id
    }
}

impl EventEmitter<ChatRoomOutput> for ChatRoomFeature {}

impl NavFocusable for ChatRoomFeature {
    fn focus_handle(&self, cx: &App) -> Option<FocusHandle> {
        Some(self.composer.read(cx).focus_handle(cx))
    }
}

impl MviComponent for ChatRoomFeature {
    type State = ChatRoomState;
    type Intent = ChatRoomIntent;
    type Output = ChatRoomOutput;

    fn state(&self) -> &Self::State {
        &self.state
    }

    fn dispatch(&mut self, intent: Self::Intent, _window: &mut Window, cx: &mut Context<Self>) {
        match intent {
            ChatRoomIntent::AppendMessage(msg) => {
                if !self.state.messages.iter().any(|m| m.id == msg.id) {
                    self.state.messages.push(msg);
                    self.scroller.update(cx, |s, cx| {
                        let _ = s.append(1, cx);
                    });
                    cx.notify();
                }
            }
            ChatRoomIntent::SetMessages(messages) => {
                let count = messages.len();
                self.state.messages = messages;
                self.scroller.update(cx, |s, cx| {
                    s.reset(count, cx);
                });
                cx.notify();
            }
            ChatRoomIntent::UpdateChat(chat) => {
                self.state.chat = chat;
                cx.notify();
            }
            ChatRoomIntent::UpdateContacts(contacts) => {
                self.state.contacts = contacts;
                cx.notify();
            }
            ChatRoomIntent::UpdateOnline(online) => {
                self.state.online = online;
                cx.notify();
            }
            ChatRoomIntent::UpdateTyping(typing) => {
                self.state.typing = typing;
                cx.notify();
            }
            ChatRoomIntent::UpdateSyncStatus(status) => {
                self.state.sync_status = status;
                cx.notify();
            }
            ChatRoomIntent::UpdateHasP2pChat(has) => {
                self.state.has_p2p_chat = has;
                cx.notify();
            }
            ChatRoomIntent::UpdateMedia(media) => {
                self.state.media = media;
                cx.notify();
            }
            ChatRoomIntent::SetPendingAttachment(att) => {
                self.state.pending_attachment = att;
                cx.notify();
            }
            ChatRoomIntent::MessageDeliveryFailed(message_id) => {
                if let Some(pos) = self.state.messages.iter().position(|m| m.id == message_id) {
                    self.state.messages[pos].status = glyph_core::MessageStatus::Failed;
                    self.scroller.update(cx, |s, cx| {
                        let _ = s.remeasure_items(pos..pos + 1, cx);
                    });
                    cx.notify();
                }
            }
            ChatRoomIntent::MediaReady { hash, path } => {
                self.state.media.insert(hash, path);
                for (idx, msg) in self.state.messages.iter().enumerate() {
                    if msg.attachments.iter().any(|a| a.blob_hash.0 == hash) {
                        self.scroller.update(cx, |s, cx| {
                            let _ = s.remeasure_items(idx..idx + 1, cx);
                        });
                    }
                }
                cx.notify();
            }
            ChatRoomIntent::ScrollToEnd => {
                self.scroller.update(cx, |s, cx| {
                    s.scroll_to_end(cx);
                });
            }
            ChatRoomIntent::SendMessage => {
                let text = self.composer.read(cx).value().trim().to_string();
                let attachment = self.state.pending_attachment.take();
                if !text.is_empty() || attachment.is_some() {
                    let chat_id = self.state.chat.id;
                    self.composer.update(cx, |c, cx| {
                        c.set_value("", _window, cx);
                    });
                    cx.emit(ChatRoomOutput::SendMessage { chat_id, text, attachment });
                    cx.notify();
                }
            }
            ChatRoomIntent::PickMedia => {
                cx.emit(ChatRoomOutput::PickMedia);
            }
            ChatRoomIntent::StartCall { video } => {
                cx.emit(ChatRoomOutput::StartCall { video });
            }
            ChatRoomIntent::OpenPeerProfile => {
                let peer_id = self.state.chat.peer.or_else(|| {
                    self.state.chat.members.iter().copied().find(|m| Some(*m) != self.state.my_id)
                });
                if let Some(peer) = peer_id {
                    cx.emit(ChatRoomOutput::OpenPeerProfile(peer));
                }
            }
            ChatRoomIntent::OpenGroupInfo => {
                cx.emit(ChatRoomOutput::OpenGroupInfo(self.state.chat.id));
            }
            ChatRoomIntent::DeleteChat => {
                cx.emit(ChatRoomOutput::DeleteChat(self.state.chat.id));
            }
        }
    }
}

impl Render for ChatRoomFeature {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_empty = self.state.messages.is_empty();
        let is_cloud = self.state.chat.chat_type.is_cloud();
        let is_server_disconnected = !matches!(self.state.sync_status, SyncState::Connected);
        let has_failed_message = self
            .state
            .messages
            .iter()
            .any(|m| m.outgoing && m.status == glyph_core::MessageStatus::Failed);
        let show_server_banner = is_cloud && (is_server_disconnected || has_failed_message);
        let header = self.render_header(cx);
        let composer = self.render_composer(cx);

        let messages = Rc::new(self.state.messages.clone());
        let contacts = Rc::new(self.state.contacts.clone());
        let media = Rc::new(self.state.media.clone());
        let commands = self.commands.clone();

        let scroller = MessageScroller::new(
            format!("room-scroller-{}", self.state.chat.id),
            self.scroller.clone(),
            move |index, _window, cx| {
                let Some(msg) = messages.get(index) else {
                    return div().into_any_element();
                };

                let current_day = if msg.timestamp_ms > 0 {
                    DateTime::from_timestamp_millis(msg.timestamp_ms as i64)
                        .map(|d| d.with_timezone(&Local).ordinal())
                } else {
                    None
                };

                let prev_msg = if index > 0 { messages.get(index - 1) } else { None };
                let prev_day = prev_msg.and_then(|prev| {
                    if prev.timestamp_ms > 0 {
                        DateTime::from_timestamp_millis(prev.timestamp_ms as i64)
                            .map(|d| d.with_timezone(&Local).ordinal())
                    } else {
                        None
                    }
                });

                let is_new_day = (index == 0 && msg.timestamp_ms > 0)
                    || (current_day.is_some() && current_day != prev_day);

                let show_header = if let Some(prev) = prev_msg {
                    is_new_day
                        || prev.sender != msg.sender
                        || msg.timestamp_ms.saturating_sub(prev.timestamp_ms) >= 300_000
                } else {
                    true
                };

                let message_item =
                    render_message_row(msg, show_header, &contacts, &media, &commands, cx);

                if is_new_day {
                    let date_str = format_date_separator(msg.timestamp_ms);
                    v_flex()
                        .id(SharedString::from(format!("date-msg-row-{}", msg.id)))
                        .w_full()
                        .min_w_0()
                        .gap_2()
                        .child(
                            div().w_full().flex().justify_center().py_2().child(
                                div()
                                    .px_3()
                                    .py_1()
                                    .rounded_full()
                                    .bg(cx.theme().muted.opacity(0.4))
                                    .text_xs()
                                    .font_medium()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(date_str),
                            ),
                        )
                        .child(message_item)
                        .into_any_element()
                } else {
                    div()
                        .id(SharedString::from(format!("msg-row-{}", msg.id)))
                        .w_full()
                        .min_w_0()
                        .child(message_item)
                        .into_any_element()
                }
            },
        )
        .size_full()
        .with_jump_button_label("К последним сообщениям")
        .with_row_style(StyleRefinement::default().px_4().pb_2())
        .with_bottom_fade(cx.theme().background);

        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                v_flex()
                    .size_full()
                    .min_w_0()
                    .bg(cx.theme().background)
                    .child(header)
                    .when(show_server_banner, |el| el.child(self.render_server_banner(cx)))
                    .child(div().id("messages-container").flex_1().min_h_0().size_full().child(
                        if is_empty {
                            v_flex()
                                .size_full()
                                .items_center()
                                .justify_center()
                                .py_12()
                                .child(
                                    Empty::new().header(
                                        EmptyHeader::new()
                                            .media(
                                                EmptyMedia::new()
                                                    .with_variant(EmptyMediaVariant::Icon)
                                                    .child(
                                                        Icon::new(IconName::MessagesSquare)
                                                            .small()
                                                            .text_color(
                                                                cx.theme().muted_foreground,
                                                            ),
                                                    ),
                                            )
                                            .title(EmptyTitle::new().child("Сообщений пока нет"))
                                            .description(EmptyDescription::new().child(
                                                "Отправьте первое сообщение или прикрепите файл.",
                                            )),
                                    ),
                                )
                                .into_any_element()
                        } else {
                            scroller.into_any_element()
                        },
                    ))
                    .child(composer),
            )
            .into_any_element()
    }
}

impl ChatRoomFeature {
    fn render_server_banner(&self, cx: &mut Context<Self>) -> AnyElement {
        let peer = self.state.chat.peer.or_else(|| {
            self.state.chat.members.iter().copied().find(|m| Some(*m) != self.state.my_id)
        });
        let is_direct = self.state.chat.kind == ChatKind::Direct && peer.is_some();

        h_flex()
            .w_full()
            .px_4()
            .py_2()
            .gap_3()
            .items_center()
            .justify_between()
            .bg(cx.theme().warning.opacity(0.12))
            .border_b_1()
            .border_color(cx.theme().warning.opacity(0.35))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .min_w_0()
                    .child(Icon::new(IconName::CircleAlert).small().text_color(cx.theme().warning))
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(cx.theme().warning)
                            .child("Сервер отключен — доставить сообщение невозможно."),
                    ),
            )
            .when(is_direct, |el| {
                let peer = peer.unwrap();
                let label = if self.state.has_p2p_chat {
                    "Перейти в P2P чат"
                } else {
                    "Создать P2P чат"
                };
                el.child(
                    Button::new("btn-switch-to-p2p")
                        .outline()
                        .xsmall()
                        .icon(IconName::Lock)
                        .label(label)
                        .on_click(cx.listener(move |_this, _, _, cx| {
                            cx.emit(ChatRoomOutput::StartSecretChat(peer));
                        })),
                )
            })
            .into_any_element()
    }

    fn render_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().clone();
        let active_chat = &self.state.chat;
        let raw_title = &active_chat.title;
        let title = raw_title.strip_prefix("🔒 ").unwrap_or(raw_title).to_string();
        let is_direct = active_chat.kind == ChatKind::Direct;
        let is_secret = active_chat.chat_type == ChatType::P2PSecret;
        let member_count = active_chat.members.len().max(1);

        let (peer_dot_color, peer_status_text, peer_avatar) = if is_direct {
            let peer_id = active_chat.peer.or_else(|| {
                active_chat.members.iter().copied().find(|m| Some(*m) != self.state.my_id)
            });
            let is_online = peer_id.map(|p| self.state.online.contains(&p)).unwrap_or(false);
            let contact =
                peer_id.and_then(|p| self.state.contacts.iter().find(|c| c.endpoint_id == p));
            let presence = if is_online {
                contact.map(|c| c.presence).unwrap_or(PresenceStatus::Online)
            } else {
                PresenceStatus::Offline
            };
            let avatar = contact
                .and_then(|c| c.avatar_hash.and_then(|h| self.state.media.get(&h.0).cloned()));
            let (color, text) = match presence {
                PresenceStatus::Online => (cx.theme().chart_bullish, "В сети".to_string()),
                PresenceStatus::Busy => (cx.theme().danger, "Занят".to_string()),
                PresenceStatus::Away => (cx.theme().warning, "Отошёл".to_string()),
                PresenceStatus::Offline => {
                    let last_seen_ms = contact.map(|c| c.last_seen_ms).unwrap_or(0);
                    (cx.theme().muted_foreground, format_last_seen(last_seen_ms))
                }
            };
            (color, text, avatar)
        } else {
            (cx.theme().muted_foreground, "".to_string(), None)
        };

        let subtitle_el = if let Some(typing) = &self.state.typing {
            div()
                .text_xs()
                .text_color(cx.theme().primary)
                .font_medium()
                .child(format!("{typing} печатает…"))
                .into_any_element()
        } else if is_direct {
            h_flex()
                .gap_1_5()
                .items_center()
                .child(div().size(px(6.)).rounded_full().bg(peer_dot_color))
                .child(
                    div().text_xs().text_color(cx.theme().muted_foreground).child(peer_status_text),
                )
                .into_any_element()
        } else {
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(format!("{member_count} участников"))
                .into_any_element()
        };

        let dispatcher = cx.dispatcher();

        h_flex()
            .w_full()
            .flex_shrink_0()
            .h(px(56.))
            .px_4()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                h_flex()
                    .id("chat-room-header-clickable")
                    .gap_3()
                    .items_center()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.state.chat.kind == ChatKind::Direct {
                            let peer = this.state.chat.peer.or_else(|| {
                                this.state
                                    .chat
                                    .members
                                    .iter()
                                    .copied()
                                    .find(|m| Some(*m) != this.state.my_id)
                            });
                            if let Some(p) = peer {
                                cx.emit(ChatRoomOutput::OpenPeerProfile(p));
                            }
                        } else {
                            cx.emit(ChatRoomOutput::OpenGroupInfo(this.state.chat.id));
                        }
                    }))
                    .child(
                        div()
                            .relative()
                            .child(if let Some(path) = peer_avatar {
                                div()
                                    .size(px(36.))
                                    .rounded_full()
                                    .overflow_hidden()
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .child(img(path).size_full())
                                    .into_any_element()
                            } else {
                                div()
                                    .size(px(36.))
                                    .child(Avatar::new().name(title.clone()).size(px(36.)))
                                    .into_any_element()
                            })
                            .when(is_direct, |el| {
                                el.child(
                                    div()
                                        .absolute()
                                        .bottom_0()
                                        .right_0()
                                        .size(px(10.))
                                        .rounded_full()
                                        .border_2()
                                        .border_color(cx.theme().background)
                                        .bg(peer_dot_color),
                                )
                            }),
                    )
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .gap_1_5()
                                    .items_center()
                                    .when(is_secret, |el| {
                                        el.child(
                                            Icon::new(IconName::Lock)
                                                .small()
                                                .text_color(cx.theme().primary),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(cx.theme().foreground)
                                            .child(title),
                                    ),
                            )
                            .child(subtitle_el),
                    ),
            )
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .when(is_direct, |el| {
                        let disp_call = dispatcher.clone();
                        let disp_video = dispatcher.clone();
                        el.child(
                            Button::new("btn-call-audio")
                                .ghost()
                                .small()
                                .icon(IconName::Phone)
                                .tooltip("Аудиозвонок")
                                .on_click(
                                    disp_call.on_click(ChatRoomIntent::StartCall { video: false }),
                                ),
                        )
                        .child(
                            Button::new("btn-call-video")
                                .ghost()
                                .small()
                                .icon(IconName::Video)
                                .tooltip("Видеозвонок")
                                .on_click(
                                    disp_video.on_click(ChatRoomIntent::StartCall { video: true }),
                                ),
                        )
                    })
                    .child(
                        Button::new("btn-chat-options")
                            .ghost()
                            .small()
                            .icon(IconName::Ellipsis)
                            .tooltip("Меню чата")
                            .dropdown_menu({
                                let view = view.clone();
                                move |menu, _, _| {
                                    let mut m = menu;
                                    let v_info = view.clone();
                                    m =
                                        m.item(
                                            PopupMenuItem::new(if is_direct {
                                                "Профиль собеседника"
                                            } else {
                                                "Информация о группе"
                                            })
                                            .icon(IconName::Info)
                                            .on_click(move |_, _, cx| {
                                                v_info.update(cx, |this, cx| {
                                                    if this.state.chat.kind == ChatKind::Direct {
                                                        let peer =
                                                            this.state.chat.peer.or_else(|| {
                                                                this.state
                                                                    .chat
                                                                    .members
                                                                    .iter()
                                                                    .copied()
                                                                    .find(|m| {
                                                                        Some(*m) != this.state.my_id
                                                                    })
                                                            });
                                                        if let Some(p) = peer {
                                                            cx.emit(
                                                                ChatRoomOutput::OpenPeerProfile(p),
                                                            );
                                                        }
                                                    } else {
                                                        cx.emit(ChatRoomOutput::OpenGroupInfo(
                                                            this.state.chat.id,
                                                        ));
                                                    }
                                                });
                                            }),
                                        );
                                    let v_del = view.clone();
                                    m =
                                        m.item(
                                            PopupMenuItem::new(if is_direct {
                                                "Удалить чат"
                                            } else {
                                                "Покинуть группу"
                                            })
                                            .icon(IconName::Trash)
                                            .on_click(move |_, _, cx| {
                                                v_del.update(cx, |this, cx| {
                                                    cx.emit(ChatRoomOutput::DeleteChat(
                                                        this.state.chat.id,
                                                    ));
                                                });
                                            }),
                                        );
                                    m
                                }
                            }),
                    ),
            )
            .into_any_element()
    }

    fn render_composer(&self, cx: &mut Context<Self>) -> AnyElement {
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
            .px_3()
            .py_2()
            .gap_1_5()
            .when_some(self.state.pending_attachment.clone(), |this, path| {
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
                                    this.state.pending_attachment = None;
                                    cx.notify();
                                })),
                        ),
                )
            })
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
                            .tooltip("Прикрепить файл")
                            .on_click(dispatcher.on_click(ChatRoomIntent::PickMedia)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Textarea::new(&self.composer).appearance(false)),
                    )
                    .child(
                        Button::new("btn-send-message")
                            .primary()
                            .small()
                            .icon(IconName::Send)
                            .disabled(!can_send)
                            .tooltip("Отправить (Enter)")
                            .on_click(dispatcher.on_click(ChatRoomIntent::SendMessage)),
                    ),
            )
            .into_any_element()
    }
}
