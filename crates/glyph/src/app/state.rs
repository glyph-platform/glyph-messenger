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
use gpui_kit::component::message_scroller::MessageScrollerState;
use gpui_kit::{
    AnyWindowHandle, App, Context, Entity, Focusable, Pixels, SharedString, Subscription, Window,
    prelude::*, px,
};
use tokio::sync::mpsc;
use tray_item::TrayItem;

use crate::app::components::sidebar::SidebarTab;
use crate::app::pages::AppPage;
use crate::app::status::UserStatus;
use crate::call_window::{CallViewModel, open_call_window};

pub struct GlyphApp {
    pub(crate) commands: mpsc::Sender<AppCommand>,
    pub(crate) current_page: AppPage,
    pub(crate) sidebar_tab: SidebarTab,
    pub(crate) previous_page: Option<AppPage>,
    pub(crate) ticket: String,
    pub(crate) display_name: String,
    pub(crate) endpoint_short: String,
    pub(crate) endpoint_id: Option<EndpointId>,
    pub(crate) chats: Vec<ChatRecord>,
    pub(crate) contacts: Vec<ContactRecord>,
    pub(crate) messages: Vec<MessageRecord>,
    pub(crate) messages_scroller: Entity<MessageScrollerState>,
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
    pub(crate) pending_attachment: Option<PathBuf>,
    pub(crate) sidebar_width: Pixels,
    pub(crate) sidebar_collapsed: bool,
    pub(crate) navigation_history: Vec<ChatId>,
    pub(crate) navigation_index: usize,
    pub(crate) call: CallPhase,
    pub(crate) call_model: Entity<CallViewModel>,
    pub(crate) call_window: Option<AnyWindowHandle>,
    pub(crate) sync_status: glyph_core::SyncState,
    pub settings_selected_page: usize,
    pub settings_nav_token: usize,
    pub(crate) _tray: Option<TrayItem>,
    pub(crate) _subscriptions: Vec<Subscription>,
}

impl GlyphApp {
    pub fn new(
        commands: mpsc::Sender<AppCommand>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Поиск…"));
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Напишите сообщение… (Enter — отправить, Shift+Enter — новая строка)")
        });
        let ticket_input = cx.new(|cx| InputState::new(window, cx).placeholder("glyph1:…"));
        let profile_name = cx.new(|cx| InputState::new(window, cx).placeholder("Ваше имя"));
        let profile_bio = cx.new(|cx| InputState::new(window, cx).placeholder("О себе"));
        let group_title = cx.new(|cx| InputState::new(window, cx).placeholder("Название группы"));
        let messages_scroller = cx.new(|cx| MessageScrollerState::new(0, cx));

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.observe(&messages_scroller, |_this, _state, cx| cx.notify()));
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
            stats: None,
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
        let _ = commands.try_send(AppCommand::SetMediaConfig(prefs.media_config()));

        Self {
            commands,
            current_page: AppPage::Chats,
            sidebar_tab: SidebarTab::Chats,
            previous_page: None,
            ticket: String::new(),
            display_name: "anon".into(),
            endpoint_short: String::new(),
            endpoint_id: None,
            chats: Vec::new(),
            contacts: Vec::new(),
            messages: Vec::new(),
            messages_scroller,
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
            pending_attachment: None,
            sidebar_width,
            sidebar_collapsed: false,
            navigation_history: Vec::new(),
            navigation_index: 0,
            call: CallPhase::Idle,
            call_model,
            call_window: None,
            sync_status: glyph_core::SyncState::Offline,
            settings_selected_page: 0,
            settings_nav_token: 0,
            _tray: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn has_tray(&self) -> bool {
        self._tray.is_some()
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
                        self.messages_scroller.update(cx, |state, cx| {
                            state.reset(0, cx);
                        });
                        if let Some(new_id) = self.active {
                            let _ = self.commands.try_send(AppCommand::OpenChat(new_id));
                        }
                    }
                } else if let Some(first) = self.chats.first() {
                    self.active = Some(first.id);
                    if self.navigation_history.is_empty() {
                        self.navigation_history.push(first.id);
                        self.navigation_index = 0;
                    }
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
                    let count = messages.len();
                    self.messages = messages;
                    self.messages_scroller.update(cx, |state, cx| {
                        state.reset(count, cx);
                    });
                }
            }
            AppEvent::IncomingMessage { chat_id, message } => {
                if self.active == Some(chat_id) {
                    self.messages.push(message);
                    self.messages_scroller.update(cx, |state, cx| {
                        let _ = state.append(1, cx);
                    });
                }
            }
            AppEvent::MessageDeliveryFailed { chat_id, message_id } => {
                if self.active == Some(chat_id) {
                    if let Some(pos) = self.messages.iter().position(|m| m.id == message_id) {
                        self.messages[pos].status = glyph_core::MessageStatus::Failed;
                        self.messages_scroller.update(cx, |state, cx| {
                            let _ = state.remeasure_items(pos..pos + 1, cx);
                        });
                    }
                }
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
                for (idx, msg) in self.messages.iter().enumerate() {
                    if msg.attachments.iter().any(|a| a.blob_hash.0 == hash) {
                        self.messages_scroller.update(cx, |state, cx| {
                            let _ = state.remeasure_items(idx..idx + 1, cx);
                        });
                    }
                }
            }
            AppEvent::Call(phase) => {
                self.handle_call_phase(phase, cx);
            }
            AppEvent::CallStats { peer, stats } => {
                if let Some(active_peer) = self.call.peer()
                    && active_peer == peer
                {
                    self.call_model.update(cx, |m, cx| {
                        m.stats = Some(stats);
                        cx.notify();
                    });
                }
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
                self.messages_scroller.update(cx, |state, cx| {
                    state.reset(0, cx);
                });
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
        let has_text = !body.is_empty();
        let has_attachment = self.pending_attachment.is_some();
        if !has_text && !has_attachment {
            return;
        }
        let Some(chat_id) = self.active else { return };
        if let Some(path) = self.pending_attachment.take() {
            let _ = self.commands.try_send(AppCommand::SendMedia { chat_id, path });
        }
        if has_text {
            let _ = self.commands.try_send(AppCommand::SendText { chat_id, body });
            self.composer.update(cx, |state, cx| {
                state.set_value("", window, cx);
            });
        }
        self.messages_scroller.update(cx, |state, cx| {
            state.scroll_to_end(cx);
        });
        cx.notify();
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_collapsed = !self.sidebar_collapsed;
        cx.notify();
    }

    pub fn can_navigate_back(&self) -> bool {
        self.current_page == AppPage::Settings
            || self.current_page == AppPage::FfmpegFilters
            || self.navigation_index > 0
    }

    pub fn can_navigate_forward(&self) -> bool {
        self.current_page != AppPage::Settings
            && self.current_page != AppPage::FfmpegFilters
            && self.navigation_index + 1 < self.navigation_history.len()
    }

    pub fn navigate_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.current_page == AppPage::FfmpegFilters {
            self.close_ffmpeg_filters(cx);
            return;
        }
        if self.current_page == AppPage::Settings {
            self.close_settings(cx);
            return;
        }
        if self.navigation_index > 0 {
            self.navigation_index -= 1;
            let id = self.navigation_history[self.navigation_index];
            self.select_chat_internal(id, false, window, cx);
        }
    }

    pub fn navigate_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.current_page != AppPage::Settings
            && self.current_page != AppPage::FfmpegFilters
            && self.navigation_index + 1 < self.navigation_history.len()
        {
            self.navigation_index += 1;
            let id = self.navigation_history[self.navigation_index];
            self.select_chat_internal(id, false, window, cx);
        }
    }

    pub fn select_chat(&mut self, id: ChatId, window: &mut Window, cx: &mut Context<Self>) {
        self.select_chat_internal(id, true, window, cx);
    }

    fn select_chat_internal(
        &mut self,
        id: ChatId,
        push_history: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.current_page != AppPage::Chats {
            if self.current_page == AppPage::FfmpegFilters {
                self.close_ffmpeg_filters(cx);
            } else {
                self.close_settings(cx);
            }
        }
        if push_history && self.active != Some(id) {
            if !self.navigation_history.is_empty() {
                self.navigation_history.truncate(self.navigation_index + 1);
            }
            self.navigation_history.push(id);
            self.navigation_index = self.navigation_history.len().saturating_sub(1);
        }
        self.active = Some(id);
        self.messages.clear();
        self.messages_scroller.update(cx, |state, cx| {
            state.reset(0, cx);
        });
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
        if self.active.is_none() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let path = cx
                .background_spawn(async {
                    rfd::FileDialog::new()
                        .add_filter(
                            "media",
                            &[
                                "png", "jpg", "jpeg", "gif", "webp", "mp4", "webm", "mp3", "wav",
                                "pdf", "zip", "txt", "tar", "gz",
                            ],
                        )
                        .pick_file()
                })
                .await;
            if let Some(path) = path {
                let _ = this.update(cx, |this, cx| {
                    this.pending_attachment = Some(path);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn clear_pending_attachment(&mut self, cx: &mut Context<Self>) {
        self.pending_attachment = None;
        cx.notify();
    }

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.search.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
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
        let is_now_active = !phase.is_idle();
        crate::prefs::AudioTestState::global_mut(cx).is_call_active = is_now_active;
        if is_now_active {
            crate::prefs::stop_all_audio_tests(cx);
        }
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

    pub fn filtered_contacts(&self, cx: &App) -> Vec<ContactRecord> {
        let q = self.search_query(cx).to_lowercase();
        self.contacts
            .iter()
            .filter(|c| {
                q.is_empty()
                    || c.display_name.to_lowercase().contains(&q)
                    || c.status.to_lowercase().contains(&q)
                    || c.bio.to_lowercase().contains(&q)
                    || c.endpoint_id.fmt_short().to_lowercase().contains(&q)
            })
            .cloned()
            .collect()
    }

    pub fn set_sidebar_tab(&mut self, tab: SidebarTab, cx: &mut Context<Self>) {
        self.sidebar_tab = tab;
        cx.notify();
    }

    pub fn start_chat_with_contact(&mut self, peer: EndpointId, cx: &mut Context<Self>) {
        let _ = self.commands.try_send(AppCommand::StartDirectChat { peer });
        self.sidebar_tab = SidebarTab::Chats;
        cx.notify();
    }

    pub fn start_secret_chat_with_contact(&mut self, peer: EndpointId, cx: &mut Context<Self>) {
        let _ = self.commands.try_send(AppCommand::StartSecretChat { peer });
        self.sidebar_tab = SidebarTab::Chats;
        cx.notify();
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

    #[allow(dead_code)]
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
            self.messages_scroller.update(cx, |state, cx| {
                state.reset(0, cx);
            });
            if let Some(new_id) = self.active {
                let _ = self.commands.try_send(glyph_core::AppCommand::OpenChat(new_id));
            }
        }
        window.close_dialog(cx);
        window.push_notification("Чат удален", cx);
        cx.notify();
    }

    #[allow(dead_code)]
    pub fn cycle_status(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = match self.user_status {
            UserStatus::Online => UserStatus::Busy,
            UserStatus::Busy => UserStatus::Offline,
            UserStatus::Offline => UserStatus::Online,
        };
        self.set_user_status(next, window, cx);
    }

    #[allow(dead_code)]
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

pub fn format_chat_list_time(ms: u64) -> String {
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
        dt.format("%H:%M").to_string()
    } else if msg_date == today.pred_opt().unwrap_or(today) {
        "Вчера".to_string()
    } else if msg_date.year() == today.year() {
        match msg_date.month() {
            1 => format!("{} янв", msg_date.day()),
            2 => format!("{} фев", msg_date.day()),
            3 => format!("{} мар", msg_date.day()),
            4 => format!("{} апр", msg_date.day()),
            5 => format!("{} мая", msg_date.day()),
            6 => format!("{} июн", msg_date.day()),
            7 => format!("{} июл", msg_date.day()),
            8 => format!("{} авг", msg_date.day()),
            9 => format!("{} сен", msg_date.day()),
            10 => format!("{} окт", msg_date.day()),
            11 => format!("{} ноя", msg_date.day()),
            12 => format!("{} дек", msg_date.day()),
            _ => format!("{}.{:02}", msg_date.day(), msg_date.month()),
        }
    } else {
        format!("{}.{:02}.{}", msg_date.day(), msg_date.month(), msg_date.year())
    }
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

pub fn format_last_seen(ms: u64) -> String {
    use chrono::{DateTime, Local};
    if ms == 0 {
        return "Не в сети".to_string();
    }
    let dt = match DateTime::from_timestamp_millis(ms as i64) {
        Some(d) => d.with_timezone(&Local),
        None => return "Не в сети".to_string(),
    };
    let now = Local::now();
    let diff = now.signed_duration_since(dt);
    if diff.num_seconds() <= 60 {
        "Был(а) только что".to_string()
    } else if diff.num_minutes() < 60 {
        format!("Был(а) {} мин. назад", diff.num_minutes())
    } else if dt.date_naive() == now.date_naive() {
        format!("Был(а) в сети в {}", dt.format("%H:%M"))
    } else if dt.date_naive() == now.date_naive().pred_opt().unwrap_or(now.date_naive()) {
        format!("Был(а) вчера в {}", dt.format("%H:%M"))
    } else {
        "Не в сети".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_last_seen() {
        assert_eq!(format_last_seen(0), "Не в сети");

        let now_ms = chrono::Local::now().timestamp_millis() as u64;
        assert_eq!(format_last_seen(now_ms), "Был(а) только что");

        let five_min_ago = now_ms - (5 * 60 * 1000);
        assert_eq!(format_last_seen(five_min_ago), "Был(а) 5 мин. назад");

        let old_ms = 1_000_000_000_000; // Year 2001
        assert_eq!(format_last_seen(old_ms), "Не в сети");
    }
}

