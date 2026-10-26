use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use chrono::{DateTime, Datelike, Local};
use glyph_core::{
    AppCommand, ChatId, ChatKind, ChatRecord, ChatType, ContactRecord, EndpointId, MessageRecord,
    SyncState,
};
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement,
    ParentElement, Render, SharedString, StyleRefinement, Styled, Subscription, Window, div,
    prelude::*,
};
use gpui_transit::{MviComponent, NavFocusable, NavLifecycle, ScreenLifecycle};
use lawn_ui::IconName;
use lawn_ui::button::Button;
use lawn_ui::empty::{
    Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle,
};
use lawn_ui::input::{InputEvent, InputState, TextareaState};
use lawn_ui::message_scroller::{MessageScroller, MessageScrollerState};
use lawn_ui::{ActiveTheme, Icon, StyledExt, h_flex, v_flex};
use tokio::sync::mpsc;

use super::message_item::render_message_row;
use crate::app::state::format_date_separator;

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
    SendAccepted { chat_id: ChatId, text: String, attachment: Option<PathBuf> },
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
    OpenSharedMedia(ChatId),
    DeleteChat(ChatId),
}

/// Feature slice for a single chat room, instantiated and cached by `SlotNavigator`.
pub struct ChatRoomFeature {
    pub state: ChatRoomState,
    pub scroller: Entity<MessageScrollerState>,
    pub composer: Entity<TextareaState>,
    pub(crate) message_search: Entity<InputState>,
    pub(super) search_open: bool,
    pub(super) search_scroller: Entity<MessageScrollerState>,
    pub(super) search_matches: Vec<usize>,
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
            "Напишите сообщение…"
        };
        let composer = cx.new(|cx| TextareaState::new(window, cx).placeholder(placeholder));

        let message_search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Поиск в переписке…"));
        let search_scroller = cx.new(|cx| MessageScrollerState::new(0, cx));
        let mut subscriptions = Vec::new();
        subscriptions
            .push(cx.observe(&message_search, |this, _, cx| this.refresh_message_search(cx)));
        subscriptions.push(cx.observe(&search_scroller, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&scroller, |_this, _state, cx| cx.notify()));
        subscriptions.push(cx.observe(&composer, |_this, _state, cx| cx.notify()));
        let composer_focus = composer.read(cx).focus_handle(cx);
        subscriptions
            .push(cx.on_focus_in(&composer_focus, window, |_this, _window, cx| cx.notify()));
        subscriptions.push(cx.on_focus_out(
            &composer_focus,
            window,
            |_this, _event, _window, cx| cx.notify(),
        ));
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
            message_search,
            search_open: false,
            search_scroller,
            search_matches: Vec::new(),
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

impl NavLifecycle for ChatRoomFeature {
    fn on_lifecycle_change(&mut self, state: ScreenLifecycle, cx: &mut Context<Self>) {
        match state {
            ScreenLifecycle::Resumed => {
                tracing::debug!(chat_id = ?self.state.chat.id, "ChatRoom resumed");
                cx.notify();
            }
            ScreenLifecycle::Paused => {
                tracing::debug!(chat_id = ?self.state.chat.id, "ChatRoom paused in LRU slot cache");
                self.state.typing = None;
            }
            ScreenLifecycle::Destroyed => {
                tracing::debug!(chat_id = ?self.state.chat.id, "ChatRoom evicted from slot cache / destroyed");
                self._subscriptions.clear();
            }
        }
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
        let refresh_search = matches!(
            &intent,
            ChatRoomIntent::AppendMessage(_)
                | ChatRoomIntent::SetMessages(_)
                | ChatRoomIntent::MessageDeliveryFailed(_)
                | ChatRoomIntent::MediaReady { .. }
        );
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
                let text = self.composer.read(cx).value().to_string();
                let attachment = self.state.pending_attachment.clone();
                if !text.trim().is_empty() || attachment.is_some() {
                    let chat_id = self.state.chat.id;
                    cx.emit(ChatRoomOutput::SendMessage { chat_id, text, attachment });
                }
            }
            ChatRoomIntent::SendAccepted { chat_id, text, attachment } => {
                if self.state.chat.id == chat_id {
                    if self.composer.read(cx).value().as_ref() == text.as_str() {
                        self.composer.update(cx, |c, cx| {
                            c.set_value("", _window, cx);
                        });
                    }
                    if self.state.pending_attachment == attachment {
                        self.state.pending_attachment = None;
                    }
                    self.scroller.update(cx, |s, cx| s.scroll_to_end(cx));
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
        if refresh_search && self.search_open {
            self.refresh_message_search(cx);
        }
    }
}

impl Render for ChatRoomFeature {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_empty = if self.search_open {
            self.search_matches.is_empty()
        } else {
            self.state.messages.is_empty()
        };
        let is_cloud = self.state.chat.chat_type.is_cloud();
        let is_server_disconnected = !matches!(self.state.sync_status, SyncState::Connected);
        let show_server_banner = is_cloud && is_server_disconnected;
        let header = self.render_header(cx);
        let composer = self.render_composer(window, cx);

        let messages = Rc::new(if self.search_open {
            self.search_matches.iter().map(|ix| self.state.messages[*ix].clone()).collect()
        } else {
            self.state.messages.clone()
        });
        let contacts = Rc::new(self.state.contacts.clone());
        let media = Rc::new(self.state.media.clone());
        let commands = self.commands.clone();

        let scroller = MessageScroller::new(
            format!("room-scroller-{}", self.state.chat.id),
            if self.search_open { self.search_scroller.clone() } else { self.scroller.clone() },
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
                    .when(self.search_open, |column| column.key_context("GlyphMessageSearch")
                        .on_action(cx.listener(|this, _: &crate::app::actions::CloseMessageSearch, window, cx| this.close_message_search(window, cx)))
                        .child(self.render_message_search(cx)))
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
                                            .title(EmptyTitle::new().child(if self.search_open { "Совпадений нет" } else { "Сообщений пока нет" }))
                                            .description(EmptyDescription::new().child(
                                                if self.search_open { "Попробуйте другое слово. Поиск выполняется в загруженной истории." } else { "Отправьте первое сообщение или прикрепите файл." },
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
                    .child(
                        Icon::new(IconName::CircleAlert)
                            .small()
                            .text_color(cx.theme().warning_text),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(cx.theme().warning_text)
                            .child("Нет соединения с сервером"),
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
}
