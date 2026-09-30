use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use glyph_core::{
    AppCommand, AppEvent, CallPhase, ChatId, ChatRecord, ContactRecord, EndpointId, MessageRecord,
    PresenceStatus, Profile,
};
use gpui_kit::component::Side;
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::{
    AnyWindowHandle, App, Context, Entity, Pixels, ScrollHandle, SharedString, Subscription, Window,
    prelude::*, px,
};
use tokio::sync::mpsc;
use tray_item::TrayItem;

use crate::app::pages::AppPage;
use crate::app::status::UserStatus;
use crate::call_window::{CallViewModel, open_call_window};

pub struct GlyphApp {
    pub(crate) commands: mpsc::Sender<AppCommand>,
    pub(crate) current_page: AppPage,
    pub(crate) ticket: String,
    pub(crate) display_name: String,
    pub(crate) endpoint_short: String,
    pub(crate) endpoint_id: Option<EndpointId>,
    pub(crate) chats: Vec<ChatRecord>,
    pub(crate) contacts: Vec<ContactRecord>,
    pub(crate) messages: Vec<MessageRecord>,
    pub(crate) messages_scroll: ScrollHandle,
    pub(crate) active: Option<ChatId>,
    pub(crate) search: Entity<InputState>,
    pub(crate) composer: Entity<TextareaState>,
    pub(crate) ticket_input: Entity<InputState>,
    pub(crate) profile_name: Entity<InputState>,
    pub(crate) profile_bio: Entity<InputState>,
    pub(crate) group_title: Entity<InputState>,
    pub(crate) status: SharedString,
    pub(crate) user_status: UserStatus,
    pub(crate) typing: Option<String>,
    pub(crate) online: HashSet<EndpointId>,
    pub(crate) profile: Profile,
    pub(crate) data_dir: PathBuf,
    pub(crate) media: HashMap<[u8; 32], PathBuf>,
    pub(crate) sidebar_width: Pixels,
    pub(crate) call: CallPhase,
    pub(crate) call_model: Entity<CallViewModel>,
    pub(crate) call_window: Option<AnyWindowHandle>,
    pub(crate) sync_status: glyph_core::SyncState,
    pub(crate) _tray: Option<TrayItem>,
    pub(crate) _subscriptions: Vec<Subscription>,
}

impl GlyphApp {
    pub fn new(
        commands: mpsc::Sender<AppCommand>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Поиск чатов…"));
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Напишите сообщение… (Enter — отправить, Shift+Enter — новая строка)")
        });
        let ticket_input = cx.new(|cx| InputState::new(window, cx).placeholder("glyph1:…"));
        let profile_name = cx.new(|cx| InputState::new(window, cx).placeholder("Ваше имя"));
        let profile_bio = cx.new(|cx| InputState::new(window, cx).placeholder("О себе"));
        let group_title = cx.new(|cx| InputState::new(window, cx).placeholder("Название группы"));

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe_in(&search, window, |_this, _state, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        }));
        subscriptions.push(cx.subscribe_in(
            &composer,
            window,
            |this, _state, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { secondary: false, shift: false }) {
                    this.send(window, cx);
                }
            },
        ));

        let call_model = cx.new(|_| CallViewModel {
            phase: CallPhase::Idle,
            peer_name: String::new(),
            peer_short: String::new(),
            peer_avatar: None,
            elapsed_seconds: 0,
            local_camera_enabled: true,
            ended_message: None,
            commands: commands.clone(),
            remote_video: None,
        });

        let prefs = crate::prefs::Preferences::global(cx);
        let sidebar_width = px(prefs.sidebar_width);

        let in_dev = if prefs.audio_input_device == "default" {
            None
        } else {
            Some(prefs.audio_input_device.clone())
        };
        let out_dev = if prefs.audio_output_device == "default" {
            None
        } else {
            Some(prefs.audio_output_device.clone())
        };
        let _ = commands.try_send(AppCommand::SetAudioDevices {
            input: in_dev,
            output: out_dev,
        });

        Self {
            commands,
            current_page: AppPage::Chats,
            ticket: String::new(),
            display_name: "anon".into(),
            endpoint_short: String::new(),
            endpoint_id: None,
            chats: Vec::new(),
            contacts: Vec::new(),
            messages: Vec::new(),
            messages_scroll: ScrollHandle::new(),
            active: None,
            search,
            composer,
            ticket_input,
            profile_name,
            profile_bio,
            group_title,
            status: "Подключение…".into(),
            user_status: UserStatus::Online,
            typing: None,
            online: HashSet::new(),
            profile: Profile::default(),
            data_dir: PathBuf::new(),
            media: HashMap::new(),
            sidebar_width,
            call: CallPhase::Idle,
            call_model,
            call_window: None,
            sync_status: glyph_core::SyncState::Offline,
            _tray: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn subscribe_events(
        &mut self,
        events: async_channel::Receiver<AppEvent>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let ok = this.update(cx, |this, cx| this.apply(event, cx)).is_ok();
                if !ok {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn apply(&mut self, event: AppEvent, cx: &mut Context<Self>) {
        match event {
            AppEvent::Ready { ticket, profile, endpoint_id, data_dir } => {
                self.ticket = ticket.to_string();
                self.display_name = profile.display_name.clone();
                self.user_status = UserStatus::from_str(&profile.status);
                self.profile = profile;
                self.endpoint_short = endpoint_id.fmt_short();
                self.endpoint_id = Some(endpoint_id);
                self.data_dir = data_dir;
                self.status = "В сети · P2P".into();
            }
            AppEvent::Chats(chats) => {
                self.chats = chats;
                if let Some(active_id) = self.active {
                    if !self.chats.iter().any(|c| c.id == active_id) {
                        self.active = self.chats.first().map(|c| c.id);
                        self.messages.clear();
                        if let Some(new_id) = self.active {
                            let _ = self.commands.try_send(AppCommand::OpenChat(new_id));
                        }
                    }
                } else if let Some(first) = self.chats.first() {
                    self.active = Some(first.id);
                    let _ = self.commands.try_send(AppCommand::OpenChat(first.id));
                }
            }
            AppEvent::Contacts(contacts) => {
                self.contacts = contacts;
                self.online = self
                    .contacts
                    .iter()
                    .filter(|c| {
                        Some(c.endpoint_id) != self.endpoint_id
                            && (c.presence == PresenceStatus::Online || c.presence == PresenceStatus::Busy)
                    })
                    .map(|c| c.endpoint_id)
                    .collect();
            }
            AppEvent::Messages { chat_id, messages } => {
                if self.active == Some(chat_id) {
                    self.messages = messages;
                    if !self.messages.is_empty() {
                        self.messages_scroll.scroll_to_item(self.messages.len().saturating_sub(1));
                    }
                }
            }
            AppEvent::IncomingMessage { chat_id, message } => {
                if self.active == Some(chat_id) {
                    self.messages.push(message);
                    self.messages_scroll.scroll_to_item(self.messages.len().saturating_sub(1));
                }
            }
            AppEvent::MessageDeliveryFailed { .. } => {
                self.status = "Сообщение не доставлено · Нажмите «Отправить снова»".into();
            }
            AppEvent::PeerOnline { endpoint_id, display_name } => {
                if Some(endpoint_id) != self.endpoint_id {
                    self.online.insert(endpoint_id);
                }
                if let Some(c) = self.contacts.iter_mut().find(|c| c.endpoint_id == endpoint_id) {
                    c.presence = PresenceStatus::Online;
                }
                self.status = format!("{display_name} в сети").into();
            }
            AppEvent::PeerOffline { endpoint_id } => {
                self.online.remove(&endpoint_id);
                if let Some(c) = self.contacts.iter_mut().find(|c| c.endpoint_id == endpoint_id) {
                    c.presence = PresenceStatus::Offline;
                }
            }
            AppEvent::Typing { is_typing, .. } => {
                self.typing = if is_typing { Some("печатает…".into()) } else { None };
            }
            AppEvent::SyncStatus(status) => {
                self.sync_status = status;
            }
            AppEvent::Error(msg) => {
                self.status = msg.into();
            }
            AppEvent::Profile(profile) => {
                self.display_name = profile.display_name.clone();
                self.user_status = UserStatus::from_str(&profile.status);
                self.profile = profile;
            }
            AppEvent::MediaReady { hash, path } => {
                self.media.insert(hash, path.clone());
                if let Some(peer) = self.call.peer() {
                    let (_, _, avatar) = self.resolve_peer_info(peer);
                    self.call_model.update(cx, |m, cx| {
                        m.peer_avatar = avatar;
                        cx.notify();
                    });
                }
            }
            AppEvent::Call(phase) => {
                self.handle_call_phase(phase, cx);
            }
            AppEvent::VideoFrame { peer, width, height, rgba } => {
                if let Some(active_peer) = self.call.peer()
                    && active_peer == peer
                {
                    self.call_model.update(cx, |m, cx| {
                        m.update_remote_frame(width, height, rgba);
                        cx.notify();
                    });
                }
            }
            AppEvent::ChatOpened(chat_id) => {
                self.active = Some(chat_id);
                self.messages.clear();
            }
        }
        cx.notify();
    }

    pub fn search_query(&self, cx: &App) -> String {
        self.search.read(cx).value().to_string()
    }

    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let body = self.composer.read(cx).value().to_string();
        let body = body.trim().to_string();
        if body.is_empty() {
            return;
        }
        let Some(chat_id) = self.active else { return };
        let _ = self.commands.try_send(AppCommand::SendText { chat_id, body });
        self.composer.update(cx, |state, cx| {
            state.set_value("", window, cx);
        });
        if !self.messages.is_empty() {
            self.messages_scroll.scroll_to_item(self.messages.len().saturating_sub(1));
        }
        cx.notify();
    }

    pub fn select_chat(&mut self, id: ChatId, window: &mut Window, cx: &mut Context<Self>) {
        if self.current_page != AppPage::Chats {
            self.close_settings(cx);
        }
        self.active = Some(id);
        self.messages.clear();
        let _ = self.commands.try_send(AppCommand::OpenChat(id));
        if let Some(chat) = self.chats.iter().find(|c| c.id == id) {
            let placeholder = if chat.chat_type == glyph_core::ChatType::P2PSecret {
                "Секретный P2P чат (сообщения не сохраняются на сервере)…"
            } else {
                "Напишите сообщение… (Enter — отправить, Shift+Enter — новая строка)"
            };
            self.composer.update(cx, |comp, cx| {
                comp.set_placeholder(placeholder, window, cx);
            });
        }
        cx.notify();
    }

    pub fn pick_media(&mut self, cx: &mut Context<Self>) {
        let Some(chat_id) = self.active else { return };
        let commands = self.commands.clone();
        cx.spawn(async move |_, cx| {
            let path = cx
                .background_spawn(async {
                    rfd::FileDialog::new()
                        .add_filter(
                            "media",
                            &[
                                "png", "jpg", "jpeg", "gif", "webp", "mp4", "webm", "mp3", "wav",
                                "pdf",
                            ],
                        )
                        .pick_file()
                })
                .await;
            if let Some(path) = path {
                let _ = commands.try_send(AppCommand::SendMedia { chat_id, path });
            }
        })
        .detach();
    }

    pub fn resolve_peer_info(&self, peer: EndpointId) -> (String, String, Option<PathBuf>) {
        let contact = self.contacts.iter().find(|c| c.endpoint_id == peer);
        let name = contact.map(|c| c.display_name.clone()).unwrap_or_else(|| peer.fmt_short());
        let short = peer.fmt_short();
        let avatar =
            contact.and_then(|c| c.avatar_hash.and_then(|hash| self.media.get(&hash.0).cloned()));
        (name, short, avatar)
    }

    pub fn focus_call_window(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.call_window {
            let ok = handle
                .update(cx, |_, window, _| {
                    window.activate_window();
                })
                .is_ok();
            if ok {
                return;
            }
        }
        if !self.call.is_idle() {
            let model = self.call_model.clone();
            if let Ok(handle) = open_call_window(cx, model) {
                self.call_window = Some(handle.into());
            }
        }
    }

    pub fn handle_call_phase(&mut self, phase: CallPhase, cx: &mut Context<Self>) {
        let was_active = matches!(self.call, CallPhase::Active { .. });
        self.call = phase.clone();

        if let Some(peer) = phase.peer() {
            let (peer_name, peer_short, peer_avatar) = self.resolve_peer_info(peer);
            self.call_model.update(cx, |m, cx| {
                m.phase = phase.clone();
                m.peer_name = peer_name;
                m.peer_short = peer_short;
                m.peer_avatar = peer_avatar;
                m.ended_message = None;
                if !was_active && matches!(phase, CallPhase::Active { .. }) {
                    m.elapsed_seconds = 0;
                    m.remote_video = None;
                }
                cx.notify();
            });

            let mut is_open = false;
            if let Some(handle) = self.call_window
                && handle
                    .update(cx, |_, window, _| {
                        window.activate_window();
                    })
                    .is_ok()
            {
                is_open = true;
            }

            if !is_open {
                let model = self.call_model.clone();
                if let Ok(handle) = open_call_window(cx, model) {
                    self.call_window = Some(handle.into());
                }
            }
        } else {
            self.call_model.update(cx, |m, cx| {
                m.ended_message = Some("Звонок завершён".into());
                m.phase = CallPhase::Idle;
                m.elapsed_seconds = 0;
                m.remote_video = None;
                cx.notify();
            });

            if let Some(handle) = self.call_window.take() {
                cx.spawn(async move |_this, cx| {
                    cx.background_executor().timer(Duration::from_millis(1000)).await;
                    cx.update(|cx| {
                        let _ = handle.update(cx, |_, window, _| {
                            window.remove_window();
                        });
                    });
                })
                .detach();
            }
        }
    }

    pub fn start_call(&mut self, video: bool, cx: &mut Context<Self>) {
        if !self.call.is_idle() {
            self.focus_call_window(cx);
            return;
        }
        let Some(chat_id) = self.active else { return };
        let _ = self.commands.try_send(AppCommand::StartCall { chat_id, video });
        cx.notify();
    }

    pub fn filtered_chats(&self, cx: &App) -> Vec<ChatRecord> {
        let q = self.search_query(cx).to_lowercase();
        self.chats
            .iter()
            .filter(|c| q.is_empty() || c.title.to_lowercase().contains(&q))
            .cloned()
            .collect()
    }

    pub fn active_chat(&self) -> Option<&ChatRecord> {
        let id = self.active?;
        self.chats.iter().find(|c| c.id == id)
    }

    pub fn set_sidebar_width(&mut self, width: Pixels, cx: &mut Context<Self>) {
        let clamped = width.clamp(px(220.), px(600.));
        if (self.sidebar_width.as_f32() - clamped.as_f32()).abs() > 0.5 {
            self.sidebar_width = clamped;
            crate::prefs::Preferences::update(cx, |prefs| {
                prefs.sidebar_width = clamped.as_f32();
            });
            cx.notify();
        }
    }

    pub fn sidebar_side(&self, cx: &App) -> Side {
        crate::prefs::Preferences::global(cx).sidebar_side
    }

    #[allow(dead_code)]
    pub fn layout_style(&self, cx: &App) -> crate::prefs::LayoutStyle {
        crate::prefs::Preferences::global(cx).layout_style
    }

    pub fn confirm_delete_chat(
        &mut self,
        chat_id: glyph_core::ChatId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chat = self.chats.iter().find(|c| c.id == chat_id).cloned();
        let title = chat
            .as_ref()
            .map(|c| c.title.clone())
            .unwrap_or_else(|| "чат".to_string());
        let is_group = chat
            .as_ref()
            .map(|c| c.kind == glyph_core::ChatKind::Group)
            .unwrap_or(false);

        let entity = cx.entity().clone();

        window.open_dialog(cx, move |dialog, _, _cx| {
            let app = entity.clone();
            let prompt_title = if is_group {
                format!("Удалить группу «{title}»?")
            } else {
                format!("Удалить диалог с {title}?")
            };

            dialog
                .child(
                    DialogHeader::new()
                        .child(DialogTitle::new().child(prompt_title))
                        .child(
                            DialogDescription::new().child(
                                "История сообщений и все вложения этого чата будут безвозвратно удалены с вашего устройства.",
                            ),
                        ),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("cancel-delete")
                                .outline()
                                .label("Отмена")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("confirm-delete")
                                .danger()
                                .label("Удалить")
                                .on_click(move |_, window, cx| {
                                    app.update(cx, |this, cx| {
                                        this.delete_chat(chat_id, window, cx);
                                    });
                                }),
                        ),
                )
        });
    }

    pub fn delete_chat(
        &mut self,
        chat_id: glyph_core::ChatId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = self.commands.try_send(glyph_core::AppCommand::DeleteChat(chat_id));
        self.chats.retain(|c| c.id != chat_id);
        if self.active == Some(chat_id) {
            self.active = self.chats.first().map(|c| c.id);
            self.messages.clear();
            if let Some(new_id) = self.active {
                let _ = self.commands.try_send(glyph_core::AppCommand::OpenChat(new_id));
            }
        }
        window.close_dialog(cx);
        window.push_notification("Чат удален", cx);
        cx.notify();
    }

    pub fn cycle_status(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = match self.user_status {
            UserStatus::Online => UserStatus::Busy,
            UserStatus::Busy => UserStatus::Offline,
            UserStatus::Offline => UserStatus::Online,
        };
        self.set_user_status(next, window, cx);
    }

    pub fn set_user_status(
        &mut self,
        status: UserStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_status = status;
        self.profile.status = status.as_str().to_string();
        let presence = match status {
            UserStatus::Online => glyph_core::PresenceStatus::Online,
            UserStatus::Busy => glyph_core::PresenceStatus::Busy,
            UserStatus::Offline => glyph_core::PresenceStatus::Offline,
        };
        let _ = self.commands.try_send(glyph_core::AppCommand::SetPresence(presence));
        window.push_notification(format!("Статус: {}", status.as_str()), cx);
        cx.notify();
    }
}
