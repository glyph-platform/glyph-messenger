use std::ops::{Deref, DerefMut};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use glyph_core::{AppCommand, AppEvent, CallPhase, ChatId, ChatRecord, ContactRecord, EndpointId};
use glyph_ui::Side;
use glyph_ui::WindowExt;
use glyph_ui::input::{InputEvent, InputState, TextareaState};
use glyph_ui::message_scroller::MessageScrollerState;
use gpui::{App, ClipboardItem, Context, Focusable, Pixels, RenderImage, Window, prelude::*, px};
use image::{Frame, RgbaImage};
use tokio::sync::mpsc;

use crate::app::components::sidebar::SidebarTab;
use crate::app::mvi::{AppState, DialogKind, Effect, Intent, Store};
use crate::app::status::UserStatus;
use crate::call_window::{CallViewModel, open_call_window};
use gpui_transit::MviComponent;

/// GlyphApp is the root GPUI view that hosts the MVI Store and renders the top-level application.
pub struct GlyphApp {
    pub(crate) store: Store,
    pub(crate) workspace_sidebar_open: bool,
    pub(crate) workspace_inspector_sheet: Option<(gpui::EntityId, gpui::FocusHandle)>,
    shared_media_player: Option<([u8; 32], glyph_media::SharedMediaPlayer)>,
    shared_media_load_generation: u64,
    shared_media_loading_hash: Option<[u8; 32]>,
    pending_shared_media_sync: Option<glyph_protocol::CallMediaSync>,
}

impl Deref for GlyphApp {
    type Target = AppState;

    fn deref(&self) -> &Self::Target {
        &self.store.state
    }
}

impl DerefMut for GlyphApp {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.store.state
    }
}

impl GlyphApp {
    pub fn new(
        commands: mpsc::Sender<AppCommand>,
        db: glyph_core::Store,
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

        let chats = db.chats().unwrap_or_default();
        let contacts = db.contacts().unwrap_or_default();
        let profile = db.profile().unwrap_or_default();
        let active = chats.first().map(|c| c.id);
        let messages = if let Some(first_id) = active {
            db.messages(first_id, 100).unwrap_or_default()
        } else {
            Vec::new()
        };
        let messages_count = messages.len();
        let messages_scroller = cx.new(|cx| MessageScrollerState::new(messages_count, cx));

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.observe(&messages_scroller, |_this, _state, cx| cx.notify()));
        subscriptions.push(cx.subscribe_in(
            &composer,
            window,
            |this, _state, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { secondary: false, shift: false }) {
                    this.dispatch(Intent::SendMessage { text: String::new() }, window, cx);
                }
            },
        ));

        let sidebar = cx.new(|cx| {
            crate::app::components::sidebar::SidebarFeature::new(
                crate::app::components::sidebar::SidebarState {
                    chats: chats.clone(),
                    contacts: contacts.clone(),
                    display_name: profile.display_name.clone(),
                    user_status: UserStatus::from_str(&profile.status),
                    ..Default::default()
                },
                search.clone(),
                cx,
            )
        });
        subscriptions.push(cx.subscribe_in(
            &sidebar,
            window,
            |this, _child, output: &crate::app::components::sidebar::SidebarOutput, window, cx| {
                this.handle_sidebar_output(output, window, cx);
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
            remote_videos: Default::default(),
            shared_media_video: None,
            shared_media_error: None,
            stats: None,
            shared_media: None,
            is_screen_sharing: false,
            system_audio_share_enabled: false,
            remote_is_screen_sharing: false,
            screen_camera_overlay_enabled: false,
            screen_camera_position: glyph_net::media::ScreenCameraPosition::default(),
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
        let _ = commands.try_send(AppCommand::SetAudioDevices { input: in_dev, output: out_dev });
        let _ = commands.try_send(AppCommand::SetMediaConfig(prefs.media_config()));

        let state = AppState {
            sidebar_width,
            chats,
            contacts,
            profile: profile.clone(),
            display_name: profile.display_name.clone(),
            user_status: UserStatus::from_str(&profile.status),
            active,
            messages,
            ..Default::default()
        };

        let store = Store::new(
            db,
            state,
            commands,
            search,
            composer,
            messages_scroller,
            ticket_input,
            profile_name,
            profile_bio,
            group_title,
            call_model,
            sidebar,
            subscriptions,
        );

        let mut app = Self {
            store,
            workspace_sidebar_open: false,
            workspace_inspector_sheet: None,
            shared_media_player: None,
            shared_media_load_generation: 0,
            shared_media_loading_hash: None,
            pending_shared_media_sync: None,
        };
        app.sync_sidebar_state(cx);
        app
    }

    pub fn has_tray(&self) -> bool {
        self.store._tray.is_some()
    }

    pub fn set_tray(&mut self, tray: Option<tray_item::TrayItem>) {
        self.store._tray = tray;
    }

    pub fn subscribe_events(
        &mut self,
        events: async_channel::Receiver<AppEvent>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let ok = this
                    .update(cx, |this, cx| {
                        this.dispatch_no_win(Intent::CoreEvent(event), cx);
                    })
                    .is_ok();
                if !ok {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn subscribe_video_frames(
        &mut self,
        video_frames: async_channel::Receiver<glyph_core::VideoFrame>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            while let Ok(frame) = video_frames.recv().await {
                let mut latest = frame;
                while let Ok(f) = video_frames.try_recv() {
                    latest = f;
                }
                let ok = this
                    .update(cx, |this, cx| {
                        let phase = this.store.state.call.clone();
                        if phase.peer() == Some(latest.peer)
                            || phase.participants().contains(&latest.peer)
                        {
                            this.store.call_model.update(cx, |m, cx| {
                                m.update_remote_frame(
                                    latest.peer,
                                    latest.width,
                                    latest.height,
                                    latest.rgba,
                                );
                                cx.notify();
                            });
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !ok {
                    break;
                }
            }
        })
        .detach();
    }

    /// Dispatches an Intent into the MVI Store, processes pure state transitions in the reducer,
    /// executes all produced side effects, and notifies GPUI to rerender.
    pub fn dispatch(&mut self, intent: Intent, window: &mut Window, cx: &mut Context<Self>) {
        let intent = match intent {
            Intent::SendMessage { text } if text.is_empty() => {
                let current_text = self.store.composer.read(cx).value().to_string();
                Intent::SendMessage { text: current_text }
            }
            other => other,
        };

        // Handle specialized call media frame events directly
        if let Intent::CoreEvent(ref ev) = intent {
            self.handle_special_core_event(ev, cx);
        }

        let selected_chat = if let Intent::SelectChat(id) = intent { Some(id) } else { None };

        let is_core_event =
            if let Intent::CoreEvent(ref ev) = intent { Some(ev.clone()) } else { None };

        let effects = self.store.process_intent(intent);
        self.execute_effects(effects, Some(window), cx);

        if let Some(ev) = is_core_event.as_ref() {
            self.handle_shared_media_event(ev, cx);
        }

        if let Some(chat_id) = selected_chat {
            self.activate_chat_room(chat_id, window, cx);
        }
        if let Some(ev) = is_core_event {
            self.sync_chat_room_event(&ev, cx);
        }

        self.sync_sidebar_state(cx);

        cx.notify();
    }

    /// Dispatches an Intent when a window reference is not available (e.g. background channel task).
    pub fn dispatch_no_win(&mut self, intent: Intent, cx: &mut Context<Self>) {
        let intent = match intent {
            Intent::SendMessage { text } if text.is_empty() => {
                let current_text = self.store.composer.read(cx).value().to_string();
                Intent::SendMessage { text: current_text }
            }
            other => other,
        };

        if let Intent::CoreEvent(ref ev) = intent {
            self.handle_special_core_event(ev, cx);
        }

        let is_core_event =
            if let Intent::CoreEvent(ref ev) = intent { Some(ev.clone()) } else { None };

        let effects = self.store.process_intent(intent);
        self.execute_effects(effects, None, cx);

        if let Some(ev) = is_core_event.as_ref() {
            self.handle_shared_media_event(ev, cx);
        }

        if let Some(ev) = is_core_event {
            self.sync_chat_room_event(&ev, cx);
        }

        self.sync_sidebar_state(cx);

        cx.notify();
    }

    fn handle_special_core_event(&mut self, event: &AppEvent, cx: &mut Context<Self>) {
        match event {
            AppEvent::CallStats { peer, stats } => {
                if let Some(active_peer) = self.store.state.call.peer()
                    && active_peer == *peer
                {
                    let stats = stats.clone();
                    self.store.call_model.update(cx, |m, cx| {
                        m.stats = Some(stats);
                        cx.notify();
                    });
                }
            }
            AppEvent::CallMediaSync { sync, .. } => {
                let sync = sync.clone();
                self.store.call_model.update(cx, |m, cx| {
                    m.shared_media = Some(sync);
                    m.shared_media_error = None;
                    cx.notify();
                });
            }
            AppEvent::ScreenShareChanged { peer, active } => {
                if let Some(active_peer) = self.store.state.call.peer()
                    && active_peer == *peer
                {
                    let is_active = *active;
                    self.store.call_model.update(cx, |m, cx| {
                        m.remote_is_screen_sharing = is_active;
                        if !is_active && !m.phase.is_video() && !m.is_screen_sharing {
                            m.remote_video = None;
                            m.remote_videos.clear();
                        }
                        cx.notify();
                    });
                }
            }
            AppEvent::VideoFrame { peer, width, height, rgba } => {
                let phase = self.store.state.call.clone();
                if phase.peer() == Some(*peer) || phase.participants().contains(peer) {
                    let (w, h, bytes) = (*width, *height, rgba.clone());
                    self.store.call_model.update(cx, |m, cx| {
                        m.update_remote_frame(*peer, w, h, bytes);
                        cx.notify();
                    });
                }
            }
            AppEvent::MediaReady { .. } => {
                if let Some(peer) = self.store.state.call.peer() {
                    let (_, _, avatar) = self.store.state.resolve_peer_info(peer);
                    self.store.call_model.update(cx, |m, cx| {
                        m.peer_avatar = avatar;
                        cx.notify();
                    });
                }
            }
            AppEvent::Store(store_ev) => match store_ev {
                glyph_core::StoreEvent::MessagesChanged { chat_id } => {
                    if self.store.state.active == Some(*chat_id)
                        && let Ok(messages) = self.store.db.messages(*chat_id, 100)
                    {
                        self.store.state.messages = messages;
                    }
                    if let Ok(chats) = self.store.db.chats() {
                        self.store.state.chats = chats;
                    }
                }
                glyph_core::StoreEvent::ChatsChanged => {
                    if let Ok(chats) = self.store.db.chats() {
                        self.store.state.chats = chats;
                    }
                }
                glyph_core::StoreEvent::ContactChanged { .. } => {
                    if let Ok(contacts) = self.store.db.contacts() {
                        self.store.state.contacts = contacts;
                    }
                }
                glyph_core::StoreEvent::ProfileChanged => {
                    if let Ok(profile) = self.store.db.profile() {
                        self.store.state.display_name = profile.display_name.clone();
                        self.store.state.user_status = UserStatus::from_str(&profile.status);
                        self.store.state.profile = profile;
                    }
                }
                glyph_core::StoreEvent::OutboxChanged => {}
            },
            _ => {}
        }
    }

    fn handle_shared_media_event(&mut self, event: &AppEvent, cx: &mut Context<Self>) {
        match event {
            AppEvent::CallMediaSync { sync, .. } => {
                self.pending_shared_media_sync = Some(sync.clone());
                if sync.action == glyph_protocol::CallMediaAction::Stop {
                    self.pending_shared_media_sync = None;
                    self.shared_media_load_generation =
                        self.shared_media_load_generation.wrapping_add(1);
                    self.shared_media_loading_hash = None;
                    self.shared_media_player = None;
                    self.store.call_model.update(cx, |model, cx| {
                        model.shared_media_video = None;
                        model.shared_media_error = None;
                        cx.notify();
                    });
                } else {
                    self.open_or_control_shared_media(sync.clone(), cx);
                }
            }
            AppEvent::MediaReady { hash, .. } => {
                if let Some(sync) = self.pending_shared_media_sync.clone()
                    && sync.blob_hash.0 == *hash
                {
                    self.open_or_control_shared_media(sync, cx);
                }
            }
            AppEvent::Call(phase)
                if phase.is_idle() && self.store.state.shared_media_session.is_idle() =>
            {
                self.shared_media_load_generation =
                    self.shared_media_load_generation.wrapping_add(1);
                self.shared_media_loading_hash = None;
                self.pending_shared_media_sync = None;
                self.shared_media_player = None;
                self.store.call_model.update(cx, |model, cx| {
                    model.shared_media_video = None;
                    model.shared_media = None;
                    model.shared_media_error = None;
                    cx.notify();
                });
            }
            AppEvent::SharedMedia(phase) if phase.is_idle() && self.store.state.call.is_idle() => {
                self.shared_media_load_generation =
                    self.shared_media_load_generation.wrapping_add(1);
                self.shared_media_loading_hash = None;
                self.pending_shared_media_sync = None;
                self.shared_media_player = None;
                self.store.call_model.update(cx, |model, cx| {
                    model.shared_media_video = None;
                    model.shared_media = None;
                    model.shared_media_error = None;
                    cx.notify();
                });
            }
            _ => {}
        }
    }

    fn open_or_control_shared_media(
        &mut self,
        sync: glyph_protocol::CallMediaSync,
        cx: &mut Context<Self>,
    ) {
        let hash = sync.blob_hash.0;
        if let Some((loaded_hash, player)) = self.shared_media_player.as_ref()
            && *loaded_hash == hash
        {
            player.apply(sync.action, sync.starts_at_ms, sync.position_ms);
            return;
        }
        if self.shared_media_loading_hash == Some(hash) {
            return;
        }
        let Some(path) = self.store.state.media.get(&hash).cloned() else {
            return;
        };

        self.shared_media_load_generation = self.shared_media_load_generation.wrapping_add(1);
        let generation = self.shared_media_load_generation;
        self.shared_media_loading_hash = Some(hash);
        let output_device = crate::prefs::Preferences::global(cx).audio_output_device.clone();
        cx.spawn(async move |this, cx| {
            let opened = cx
                .background_executor()
                .spawn(
                    async move { glyph_media::SharedMediaPlayer::open(path, Some(output_device)) },
                )
                .await;
            let player = match opened {
                Ok(player) => player,
                Err(err) => {
                    let _ = this.update(cx, |this, cx| {
                        if this.shared_media_load_generation == generation {
                            this.shared_media_loading_hash = None;
                            this.store.call_model.update(cx, |model, cx| {
                                model.shared_media_error = Some(err.to_string());
                                cx.notify();
                            });
                        }
                    });
                    return;
                }
            };
            let mut video_frames = player.subscribe_video_frames();
            let installed = this.update(cx, |this, cx| {
                if this.shared_media_load_generation != generation {
                    return false;
                }
                this.shared_media_loading_hash = None;
                let pending = this
                    .pending_shared_media_sync
                    .as_ref()
                    .filter(|pending| pending.blob_hash.0 == hash)
                    .cloned();
                if let Some(sync) = pending {
                    player.apply(sync.action, sync.starts_at_ms, sync.position_ms);
                }
                this.shared_media_player = Some((hash, player));
                this.store.call_model.update(cx, |model, cx| {
                    model.shared_media_video = None;
                    model.shared_media_error = None;
                    cx.notify();
                });
                true
            });
            if !installed.unwrap_or(false) {
                return;
            }

            loop {
                let frame = match video_frames.recv().await {
                    Ok(frame) => frame,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                };
                let Some(img) = RgbaImage::from_raw(frame.width, frame.height, frame.rgba) else {
                    continue;
                };
                let image = Arc::new(RenderImage::new(vec![Frame::new(img)]));
                let current = this.update(cx, |this, cx| {
                    let current = this
                        .store
                        .call_model
                        .read(cx)
                        .shared_media
                        .as_ref()
                        .is_some_and(|sync| sync.blob_hash.0 == hash);
                    if current {
                        this.store.call_model.update(cx, |model, cx| {
                            model.shared_media_video = Some(image);
                            cx.notify();
                        });
                    }
                    current
                });
                if !current.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    fn execute_effects(
        &mut self,
        effects: Vec<Effect>,
        mut window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        for effect in effects {
            match effect {
                Effect::SendCommand(cmd) => {
                    let _ = self.store.commands.try_send(cmd);
                }
                Effect::PushNotification(msg) => {
                    if let Some(w) = window.as_deref_mut() {
                        w.push_notification(msg, cx);
                    }
                }
                Effect::WriteClipboard(text) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
                Effect::RestoreWindow => {
                    if let Some(w) = window.as_deref_mut() {
                        crate::app::restore_window(w);
                    }
                    cx.activate(true);
                }
                Effect::QuitApp => {
                    let _ = self.store.commands.try_send(glyph_core::AppCommand::Shutdown);
                    cx.quit();
                }
                Effect::OpenDialog(kind) => {
                    if let Some(w) = window.as_deref_mut() {
                        self.open_dialog_by_kind(kind, w, cx);
                    }
                }
                Effect::CloseDialog => {
                    if let Some(w) = window.as_deref_mut() {
                        w.close_dialog(cx);
                    }
                }
                Effect::FocusSearch => {
                    if let Some(w) = window.as_deref_mut() {
                        let handle = self.store.search.read(cx).focus_handle(cx);
                        w.focus(&handle, cx);
                    }
                }
                Effect::SyncComposerPlaceholder(placeholder) => {
                    if let Some(w) = window.as_deref_mut() {
                        self.store.composer.update(cx, |comp, cx| {
                            comp.set_placeholder(placeholder, w, cx);
                        });
                    }
                }
                Effect::ClearComposer => {
                    if let Some(w) = window.as_deref_mut() {
                        self.store.composer.update(cx, |state, cx| {
                            state.set_value("", w, cx);
                        });
                    }
                }
                Effect::ResetMessageScroller(len) => {
                    self.store.messages_scroller.update(cx, |state, cx| {
                        state.reset(len, cx);
                    });
                }
                Effect::AppendMessageScroller(count) => {
                    self.store.messages_scroller.update(cx, |state, cx| {
                        let _ = state.append(count, cx);
                    });
                }
                Effect::RemeasureMessageScroller(range) => {
                    self.store.messages_scroller.update(cx, |state, cx| {
                        let _ = state.remeasure_items(range, cx);
                    });
                }
                Effect::ScrollMessagesToEnd => {
                    self.store.messages_scroller.update(cx, |state, cx| {
                        state.scroll_to_end(cx);
                    });
                }
                Effect::PickMediaFileDialog => {
                    cx.spawn(async move |this, cx| {
                        let path = cx
                            .background_spawn(async {
                                rfd::FileDialog::new()
                                    .add_filter(
                                        "media",
                                        &[
                                            "png", "jpg", "jpeg", "gif", "webp", "mp4", "webm",
                                            "mp3", "wav", "pdf", "zip", "txt", "tar", "gz",
                                        ],
                                    )
                                    .pick_file()
                            })
                            .await;
                        if let Some(path) = path {
                            let _ = this.update(cx, |this, cx| {
                                this.dispatch_no_win(Intent::MediaPicked(path), cx);
                            });
                        }
                    })
                    .detach();
                }
                Effect::OpenCallWindow => {
                    let mut is_open = false;
                    if let Some(handle) = self.store.call_window
                        && handle
                            .update(cx, |_, window, _| {
                                window.activate_window();
                            })
                            .is_ok()
                    {
                        is_open = true;
                    }

                    if !is_open {
                        let model = self.store.call_model.clone();
                        if let Ok(handle) = open_call_window(cx, model) {
                            self.store.call_window = Some(handle.into());
                        }
                    }
                }
                Effect::FocusCallWindow => {
                    if let Some(handle) = self.store.call_window {
                        let ok = handle
                            .update(cx, |_, window, _| {
                                window.activate_window();
                            })
                            .is_ok();
                        if ok {
                            continue;
                        }
                    }
                    if !self.store.state.call.is_idle() {
                        let model = self.store.call_model.clone();
                        if let Ok(handle) = open_call_window(cx, model) {
                            self.store.call_window = Some(handle.into());
                        }
                    }
                }
                Effect::CloseCallWindow => {
                    if let Some(handle) = self.store.call_window.take() {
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
                Effect::UpdateCallPhase(phase) => {
                    let is_active = !phase.is_idle();
                    let preserve_shared_media = !self.store.state.shared_media_session.is_idle();
                    crate::prefs::AudioTestState::global_mut(cx).is_call_active = is_active;
                    if let Some(peer) = phase.peer() {
                        let (peer_name, peer_short, peer_avatar) =
                            self.store.state.resolve_peer_info(peer);
                        self.store.call_model.update(cx, |m, cx| {
                            let was_active = matches!(m.phase, CallPhase::Active { .. });
                            m.phase = phase.clone();
                            m.peer_name = peer_name;
                            m.peer_short = peer_short;
                            m.peer_avatar = peer_avatar;
                            m.ended_message = None;
                            if !matches!(phase, CallPhase::Active { .. }) {
                                m.is_screen_sharing = false;
                                m.system_audio_share_enabled = false;
                                m.remote_is_screen_sharing = false;
                                if phase.is_idle() && !preserve_shared_media {
                                    m.shared_media = None;
                                }
                            } else if !was_active {
                                m.elapsed_seconds = 0;
                                m.remote_video = None;
                                m.remote_videos.clear();
                                m.is_screen_sharing = false;
                                m.system_audio_share_enabled = false;
                                m.remote_is_screen_sharing = false;
                            }
                            cx.notify();
                        });
                    } else {
                        self.store.call_model.update(cx, |m, cx| {
                            m.ended_message = Some("Звонок завершён".into());
                            m.phase = CallPhase::Idle;
                            m.elapsed_seconds = 0;
                            m.remote_video = None;
                            m.remote_videos.clear();
                            m.is_screen_sharing = false;
                            m.system_audio_share_enabled = false;
                            m.remote_is_screen_sharing = false;
                            if !preserve_shared_media {
                                m.shared_media = None;
                            }
                            cx.notify();
                        });
                    }
                }
                Effect::EnsureAudioDevicesLoaded => {
                    if let Some(w) = window.as_deref_mut() {
                        crate::prefs::ensure_audio_devices_loaded(w, cx);
                    }
                }
                Effect::StopAudioTests => {
                    crate::prefs::stop_all_audio_tests(cx);
                }
                Effect::UpdateSidebarWidthPref(w) => {
                    crate::prefs::Preferences::update(cx, |prefs| {
                        prefs.sidebar_width = w;
                    });
                }
            }
        }
    }

    fn open_dialog_by_kind(
        &mut self,
        kind: DialogKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match kind {
            DialogKind::AddContact => self.open_add_contact(window, cx),
            DialogKind::NewGroup => self.open_new_group(window, cx),
            DialogKind::Profile => self.open_profile(window, cx),
            DialogKind::PeerProfile(peer) => self.open_peer_profile_by_id(peer, window, cx),
            DialogKind::GroupInfo(chat_id) => {
                if let Some(chat) = self.store.state.chats.iter().find(|c| c.id == chat_id).cloned()
                {
                    self.open_group_info(chat, window, cx);
                }
            }
            DialogKind::ClearData => self.open_clear_data(window, cx),
            DialogKind::Backup => self.open_backup(window, cx),
            DialogKind::ConfirmDeleteChat { chat_id, title, is_group } => {
                self.show_confirm_delete_chat_dialog(chat_id, title, is_group, window, cx);
            }
        }
    }

    pub fn open_dialog_route(
        &mut self,
        route: crate::app::routes::DialogRoute,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::app::dialogs::*;
        use crate::app::routes::DialogRoute;

        let contacts = self.contacts.clone();
        let commands = self.store.commands.clone();
        let online_set = self.online.clone();
        let my_id = self.endpoint_id;
        let profile = self.profile.clone();
        let avatar = profile.avatar_hash.as_ref().and_then(|h| self.media.get(&h.0).cloned());
        let chats = self.chats.clone();

        self.store.overlay.present_and_focus_in(
            route,
            window,
            cx,
            move |route, window, cx| match route {
                DialogRoute::AddContact => {
                    let child = cx.new(|cx| AddContactModal::new(window, contacts, cx));
                    DialogHost::add_contact(child, cx)
                }
                DialogRoute::NewGroup => {
                    let child = cx.new(|cx| NewGroupModal::new(window, contacts, cx));
                    DialogHost::new_group(child, cx)
                }
                DialogRoute::UserProfile => {
                    let status = crate::app::status::UserStatus::from_str(&profile.status);
                    let child = cx.new(|cx| {
                        UserProfileModal::new(
                            &profile.display_name,
                            &profile.bio,
                            status,
                            avatar,
                            window,
                            cx,
                        )
                    });
                    DialogHost::user_profile(child, cx)
                }
                DialogRoute::PeerProfile(peer) => {
                    let contact = contacts.iter().find(|c| &c.endpoint_id == peer).cloned();
                    let is_online = online_set.contains(peer);
                    let child = cx.new(|cx| PeerProfileModal::new(*peer, contact, is_online, cx));
                    DialogHost::peer_profile(child, cx)
                }
                DialogRoute::GroupInfo(chat_id) => {
                    let chat =
                        chats.iter().find(|c| &c.id == chat_id).cloned().unwrap_or_else(|| {
                            glyph_core::ChatRecord {
                                id: *chat_id,
                                title: "Группа".into(),
                                chat_type: glyph_core::ChatType::P2PGroup,
                                kind: glyph_core::ChatKind::Group,
                                peer: None,
                                members: vec![],
                                created_ms: 0,
                                last_message_ms: 0,
                                last_preview: String::new(),
                                unread: 0,
                                last_seq_id: 0,
                            }
                        });
                    let child =
                        cx.new(|cx| GroupInfoModal::new(chat, contacts, online_set, my_id, cx));
                    DialogHost::group_info(child, cx)
                }
                DialogRoute::Backup => {
                    let child = cx.new(|cx| BackupModal::new(commands, cx));
                    DialogHost::backup(child, cx)
                }
                DialogRoute::ClearData => {
                    let child = cx.new(|cx| ClearDataModal::new(commands, cx));
                    DialogHost::clear_data(child, cx)
                }
            },
            |this, _child, output, cx| {
                this.handle_dialog_output(output, cx);
            },
        );
    }

    pub fn handle_dialog_output(
        &mut self,
        output: &crate::app::dialogs::DialogOutput,
        cx: &mut Context<Self>,
    ) {
        use crate::app::dialogs::DialogOutput;
        match output {
            DialogOutput::Close => {
                self.store.overlay.dismiss_top(cx);
            }
            DialogOutput::AddContact(ticket) => {
                let _ = self
                    .store
                    .commands
                    .try_send(glyph_core::AppCommand::AddContact(ticket.clone()));
                self.store.overlay.dismiss_top(cx);
            }
            DialogOutput::CreateGroup { title, members } => {
                let _ = self.store.commands.try_send(glyph_core::AppCommand::CreateGroup {
                    title: title.clone(),
                    members: members.clone(),
                });
                self.store.overlay.dismiss_top(cx);
            }
            DialogOutput::UpdateProfile { display_name, bio, status, avatar_path } => {
                let _ = self.store.commands.try_send(glyph_core::AppCommand::UpdateProfile {
                    display_name: display_name.clone(),
                    bio: bio.clone(),
                    status: status.clone(),
                    avatar_path: avatar_path.clone(),
                });
                self.store.overlay.dismiss_top(cx);
            }
            DialogOutput::DeleteContact(peer) => {
                let _ = self.store.commands.try_send(glyph_core::AppCommand::DeleteContact(*peer));
                self.store.overlay.dismiss_top(cx);
            }
            DialogOutput::StartDirectChat { peer } => {
                let _ = self
                    .store
                    .commands
                    .try_send(glyph_core::AppCommand::StartDirectChat { peer: *peer });
                self.store.overlay.dismiss_top(cx);
            }
            DialogOutput::StartSecretChat { peer } => {
                let _ = self
                    .store
                    .commands
                    .try_send(glyph_core::AppCommand::StartSecretChat { peer: *peer });
                self.store.overlay.dismiss_top(cx);
            }
        }
    }

    pub fn open_add_contact(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_dialog_route(crate::app::routes::DialogRoute::AddContact, window, cx);
    }

    pub fn open_new_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_dialog_route(crate::app::routes::DialogRoute::NewGroup, window, cx);
    }

    pub fn open_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_dialog_route(crate::app::routes::DialogRoute::UserProfile, window, cx);
    }

    pub fn open_peer_profile_by_id(
        &mut self,
        peer_id: EndpointId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_dialog_route(crate::app::routes::DialogRoute::PeerProfile(peer_id), window, cx);
    }

    #[allow(dead_code)]
    pub fn open_peer_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat_id) = self.active else { return };
        let Some(active_chat) = self.chats.iter().find(|c| c.id == chat_id) else { return };
        let peer_id = match active_chat.peer {
            Some(peer) => peer,
            None => {
                if let Some(p) =
                    active_chat.members.iter().copied().find(|m| Some(*m) != self.endpoint_id)
                {
                    p
                } else if let Some(p) = active_chat.members.first().copied() {
                    p
                } else {
                    return;
                }
            }
        };
        self.open_peer_profile_by_id(peer_id, window, cx);
    }

    pub fn open_group_info(
        &mut self,
        chat: ChatRecord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_dialog_route(crate::app::routes::DialogRoute::GroupInfo(chat.id), window, cx);
    }

    pub fn open_clear_data(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_dialog_route(crate::app::routes::DialogRoute::ClearData, window, cx);
    }

    pub fn switch_page(
        &mut self,
        page: crate::app::pages::AppPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch(crate::app::mvi::Intent::SwitchPage(page), window, cx);
    }

    pub fn open_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_dialog_route(crate::app::routes::DialogRoute::Backup, window, cx);
    }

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
                crate::app::components::chat::ChatRoomFeature::new(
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
        source: &gpui::Entity<crate::app::components::chat::ChatRoomFeature>,
        output: &crate::app::components::chat::ChatRoomOutput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::app::components::chat::{ChatRoomIntent, ChatRoomOutput};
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

    pub fn handle_sidebar_output(
        &mut self,
        output: &crate::app::components::sidebar::SidebarOutput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::app::components::sidebar::SidebarOutput;
        match output {
            SidebarOutput::TabChanged(tab) => {
                self.dispatch(Intent::SetSidebarTab(*tab), window, cx);
            }
            SidebarOutput::ChatSelected(chat_id) => {
                self.dispatch(Intent::SelectChat(*chat_id), window, cx);
                self.dismiss_workspace_sidebar(window, cx);
            }
            SidebarOutput::StartDirectChat(peer) => {
                self.dispatch(Intent::StartChatWithContact(*peer), window, cx);
                self.dismiss_workspace_sidebar(window, cx);
            }
            SidebarOutput::StartSecretChat(peer) => {
                self.dispatch(Intent::StartSecretChatWithContact(*peer), window, cx);
                self.dismiss_workspace_sidebar(window, cx);
            }
            SidebarOutput::OpenAddContact => {
                self.open_add_contact(window, cx);
            }
            SidebarOutput::OpenNewGroup => {
                self.open_new_group(window, cx);
            }
            SidebarOutput::OpenSettings => {
                self.dispatch(Intent::OpenSettings, window, cx);
            }
            SidebarOutput::OpenProfile => {
                self.open_profile(window, cx);
            }
            SidebarOutput::SetUserStatus(status) => {
                self.dispatch(Intent::SetUserStatus(*status), window, cx);
            }
            SidebarOutput::CycleStatus => {
                self.dispatch(Intent::CycleStatus, window, cx);
            }
            SidebarOutput::CopyTicket => {
                self.dispatch(Intent::CopyTicket, window, cx);
            }
            SidebarOutput::DeleteChat(chat_id) => {
                self.dispatch(Intent::ConfirmDeleteChat(*chat_id), window, cx);
            }
            SidebarOutput::DeleteContact(peer) => {
                self.dispatch(Intent::DeleteContact(*peer), window, cx);
            }
        }
    }

    pub fn sync_sidebar_state(&mut self, cx: &mut Context<Self>) {
        let app_state = &self.store.state;
        let active_tab = app_state.sidebar_tab;
        let chats = app_state.chats.clone();
        let contacts = app_state.contacts.clone();
        let online = app_state.online.clone();
        let media = app_state.media.clone();
        let active_chat_id = app_state.active;
        let display_name = app_state.display_name.clone();
        let user_status = app_state.user_status;
        let endpoint_short = app_state.endpoint_short.clone();
        let avatar_path = app_state.profile.avatar_hash.and_then(|h| media.get(&h.0).cloned());
        let ticket = app_state.ticket.clone();
        let my_id = app_state.endpoint_id;
        let typing = app_state.typing.clone();

        self.store.sidebar.update(cx, |sidebar, cx| {
            sidebar.state.active_tab = active_tab;
            sidebar.state.chats = chats;
            sidebar.state.contacts = contacts;
            sidebar.state.online = online;
            sidebar.state.media = media;
            sidebar.state.active_chat_id = active_chat_id;
            sidebar.state.display_name = display_name;
            sidebar.state.user_status = user_status;
            sidebar.state.endpoint_short = endpoint_short;
            sidebar.state.avatar_path = avatar_path;
            sidebar.state.ticket = ticket;
            sidebar.state.my_id = my_id;
            sidebar.state.typing = typing;
            cx.notify();
        });
    }

    pub fn open_inspector_route(
        &mut self,
        route: crate::app::routes::InspectorRoute,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::app::components::inspector::shared_media::SharedMediaItem;
        use crate::app::components::inspector::{
            GroupInfoView, InspectorHost, PeerProfileView, SharedMediaView,
        };
        use crate::app::routes::InspectorRoute;

        let contacts = self.store.state.contacts.clone();
        let chats = self.store.state.chats.clone();
        let online_set = self.store.state.online.clone();
        let my_id = self.store.state.endpoint_id;
        let media_map = self.store.state.media.clone();
        let shared_media_call_chat = match &self.store.state.call {
            CallPhase::Active { chat_id, .. } => Some(*chat_id),
            _ => None,
        };
        let shared_media_session_chat = match &self.store.state.shared_media_session {
            glyph_core::SharedMediaPhase::Active { chat_id, .. } => Some(*chat_id),
            _ => None,
        };
        let shared_media_invite_allowed =
            self.store.state.call.is_idle() && self.store.state.shared_media_session.is_idle();
        let shared_media_items = match &route {
            InspectorRoute::SharedMedia(chat_id) => self
                .store
                .db
                .messages(*chat_id, 500)
                .unwrap_or_default()
                .into_iter()
                .flat_map(|message| message.attachments)
                .filter_map(|attachment| {
                    media_map.get(&attachment.blob_hash.0).cloned().map(|path| SharedMediaItem {
                        hash: attachment.blob_hash.0,
                        name: attachment.name,
                        mime: attachment.mime,
                        path,
                    })
                })
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        };
        let shared_media_commands = self.store.commands.clone();

        self.store.inspector_stack.push_and_focus_in(
            route,
            window,
            cx,
            move |route, _window, cx| match route {
                InspectorRoute::PeerProfile(peer) => {
                    let contact = contacts.iter().find(|c| c.endpoint_id == *peer).cloned();
                    let is_online = online_set.contains(peer);
                    let child = cx.new(|cx| PeerProfileView::new(*peer, contact, is_online, cx));
                    InspectorHost::peer_profile(child, cx)
                }
                InspectorRoute::GroupInfo(chat_id) => {
                    let chat =
                        chats.iter().find(|c| c.id == *chat_id).cloned().unwrap_or_else(|| {
                            glyph_core::ChatRecord {
                                id: *chat_id,
                                title: "Группа".into(),
                                chat_type: glyph_core::ChatType::P2PGroup,
                                kind: glyph_core::ChatKind::Group,
                                peer: None,
                                members: vec![],
                                created_ms: 0,
                                last_message_ms: 0,
                                last_preview: String::new(),
                                unread: 0,
                                last_seq_id: 0,
                            }
                        });
                    let child =
                        cx.new(|cx| GroupInfoView::new(chat, contacts, online_set, my_id, cx));
                    InspectorHost::group_info(child, cx)
                }
                InspectorRoute::SharedMedia(chat_id) => {
                    let chat_is_direct = chats.iter().any(|chat| {
                        chat.id == *chat_id && chat.kind == glyph_core::ChatKind::Direct
                    });
                    let child = cx.new(|cx| {
                        SharedMediaView::new(
                            *chat_id,
                            shared_media_call_chat == Some(*chat_id)
                                || shared_media_session_chat == Some(*chat_id),
                            shared_media_invite_allowed && chat_is_direct,
                            shared_media_items,
                            shared_media_commands,
                            cx,
                        )
                    });
                    InspectorHost::shared_media(child, cx)
                }
            },
            |this, _child, output, window, cx| {
                this.handle_inspector_output(output, window, cx);
            },
        );
    }

    pub fn handle_inspector_output(
        &mut self,
        output: &crate::app::components::inspector::InspectorOutput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::app::components::inspector::InspectorOutput;
        use crate::app::routes::InspectorRoute;
        match output {
            InspectorOutput::Close => {
                self.store.inspector_stack.clear(cx);
            }
            InspectorOutput::OpenPeerProfile(peer) => {
                self.open_inspector_route(InspectorRoute::PeerProfile(*peer), window, cx);
            }
            InspectorOutput::OpenGroupInfo(chat_id) => {
                self.open_inspector_route(InspectorRoute::GroupInfo(*chat_id), window, cx);
            }
            InspectorOutput::OpenSharedMedia(chat_id) => {
                self.open_inspector_route(InspectorRoute::SharedMedia(*chat_id), window, cx);
            }
            InspectorOutput::StartDirectChat(peer) => {
                self.dispatch(Intent::StartChatWithContact(*peer), window, cx);
            }
            InspectorOutput::StartSecretChat(peer) => {
                self.dispatch(Intent::StartSecretChatWithContact(*peer), window, cx);
            }
            InspectorOutput::DeleteContact(peer) => {
                self.dispatch(Intent::DeleteContact(*peer), window, cx);
                self.store.inspector_stack.clear(cx);
            }
        }
    }

    pub fn render_inspector(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        use glyph_ui::IconName;
        use glyph_ui::button::{Button, ButtonVariants};
        use glyph_ui::{ActiveTheme, Sizable, StyledExt, h_flex, v_flex};
        use gpui::{IntoElement, ParentElement, Styled, div, px};

        let title = self
            .store
            .inspector_stack
            .active_entity()
            .map(|e| e.read(cx).title())
            .unwrap_or("Инспектор");
        let can_go_back = self.store.inspector_stack.can_go_back();

        v_flex()
            .id("inspector-panel")
            .size_full()
            .bg(cx.theme().background)
            .child(
                h_flex()
                    .h(px(52.))
                    .px_4()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .when(can_go_back, |h| {
                                h.child(
                                    Button::new("inspector-back")
                                        .ghost()
                                        .small()
                                        .icon(IconName::ArrowLeft)
                                        .tooltip("Назад")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.store.inspector_stack.pop_and_focus(window, cx);
                                        })),
                                )
                            })
                            .child(
                                div()
                                    .font_semibold()
                                    .text_sm()
                                    .text_color(cx.theme().foreground)
                                    .child(title),
                            ),
                    )
                    .child(
                        Button::new("inspector-close")
                            .ghost()
                            .small()
                            .icon(IconName::Close)
                            .tooltip("Закрыть")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.store.inspector_stack.clear(cx);
                                this.focus_workspace_conversation(window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .id("inspector-content-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(self.store.inspector_stack.render_active()),
            )
            .into_any_element()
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

    #[allow(dead_code)]
    pub fn commands(&self) -> &mpsc::Sender<AppCommand> {
        &self.store.commands
    }

    // --- Query Selectors ---

    #[allow(dead_code)]
    pub fn search_query(&self, cx: &App) -> String {
        self.store.search.read(cx).value().to_string()
    }

    #[allow(dead_code)]
    pub fn filtered_chats(&self, cx: &App) -> Vec<ChatRecord> {
        let q = self.search_query(cx);
        self.store.state.filtered_chats(&q)
    }

    #[allow(dead_code)]
    pub fn filtered_contacts(&self, cx: &App) -> Vec<ContactRecord> {
        let q = self.search_query(cx);
        self.store.state.filtered_contacts(&q)
    }

    pub fn active_chat(&self) -> Option<&ChatRecord> {
        self.store.state.active_chat()
    }

    pub fn can_navigate_back(&self) -> bool {
        self.store.state.can_navigate_back()
    }

    pub fn can_navigate_forward(&self) -> bool {
        self.store.state.can_navigate_forward()
    }

    #[allow(dead_code)]
    pub fn resolve_peer_info(&self, peer: EndpointId) -> (String, String, Option<PathBuf>) {
        self.store.state.resolve_peer_info(peer)
    }

    // --- Legacy / Transitional UI Actions (Forwarding to MVI Intent) ---

    #[allow(dead_code)]
    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(Intent::SendMessage { text: String::new() }, window, cx);
    }

    #[allow(dead_code)]
    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.dispatch_no_win(Intent::ToggleSidebar, cx);
    }

    #[allow(dead_code)]
    pub fn set_sidebar_tab(&mut self, tab: SidebarTab, cx: &mut Context<Self>) {
        self.dispatch_no_win(Intent::SetSidebarTab(tab), cx);
    }

    #[allow(dead_code)]
    pub fn set_sidebar_width(&mut self, width: Pixels, cx: &mut Context<Self>) {
        self.dispatch_no_win(Intent::SetSidebarWidth(width), cx);
    }

    #[allow(dead_code)]
    pub fn navigate_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(Intent::NavigateBack, window, cx);
    }

    #[allow(dead_code)]
    pub fn navigate_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(Intent::NavigateForward, window, cx);
    }

    #[allow(dead_code)]
    pub fn select_chat(&mut self, id: ChatId, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(Intent::SelectChat(id), window, cx);
    }

    #[allow(dead_code)]
    pub fn pick_media(&mut self, cx: &mut Context<Self>) {
        self.dispatch_no_win(Intent::PickMedia, cx);
    }

    #[allow(dead_code)]
    pub fn clear_pending_attachment(&mut self, cx: &mut Context<Self>) {
        self.dispatch_no_win(Intent::ClearPendingAttachment, cx);
    }

    #[allow(dead_code)]
    pub fn start_chat_with_contact(&mut self, peer: EndpointId, cx: &mut Context<Self>) {
        self.dispatch_no_win(Intent::StartChatWithContact(peer), cx);
    }

    #[allow(dead_code)]
    pub fn start_secret_chat_with_contact(&mut self, peer: EndpointId, cx: &mut Context<Self>) {
        self.dispatch_no_win(Intent::StartSecretChatWithContact(peer), cx);
    }

    #[allow(dead_code)]
    pub fn delete_chat(
        &mut self,
        chat_id: glyph_core::ChatId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch(Intent::DeleteChat(chat_id), window, cx);
    }

    fn show_confirm_delete_chat_dialog(
        &mut self,
        chat_id: glyph_core::ChatId,
        title: String,
        is_group: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use glyph_ui::button::ButtonVariant;
        use glyph_ui::dialog::DialogButtonProps;

        let (prompt_title, prompt_desc, ok_text) = if is_group {
            (
                format!("Покинуть группу «{title}»?"),
                "Вы больше не будете получать сообщения из этой группы. История сообщений будет удалена с вашего устройства.",
                "Покинуть",
            )
        } else {
            (
                format!("Удалить диалог с {title}?"),
                "История сообщений и все вложения этого чата будут безвозвратно удалены с вашего устройства.",
                "Удалить",
            )
        };

        let entity = cx.entity().clone();
        window.open_alert_dialog(cx, move |alert, _window, _cx| {
            let entity = entity.clone();
            alert
                .title(prompt_title.clone())
                .description(prompt_desc)
                .button_props(
                    DialogButtonProps::default()
                        .show_cancel(true)
                        .ok_text(ok_text)
                        .ok_variant(ButtonVariant::Danger)
                        .cancel_text("Отмена"),
                )
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    entity.update(cx, |app, cx| {
                        app.dispatch(Intent::DeleteChat(chat_id), window, cx);
                    });
                    true
                })
        });
    }

    #[allow(dead_code)]
    pub fn confirm_delete_chat(
        &mut self,
        chat_id: glyph_core::ChatId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch(Intent::ConfirmDeleteChat(chat_id), window, cx);
    }

    #[allow(dead_code)]
    pub fn start_call(&mut self, video: bool, cx: &mut Context<Self>) {
        self.dispatch_no_win(Intent::StartCall { video }, cx);
    }

    #[allow(dead_code)]
    pub fn focus_call_window(&mut self, cx: &mut Context<Self>) {
        self.dispatch_no_win(Intent::FocusCallWindow, cx);
    }

    #[allow(dead_code)]
    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.current_page != crate::app::pages::AppPage::Chats {
            self.switch_page(crate::app::pages::AppPage::Chats, window, cx);
        }
        if !self.workspace_sidebar_is_open(window, cx) {
            self.toggle_workspace_sidebar(window, cx);
        }
        cx.on_next_frame(window, |this, window, cx| {
            this.dispatch(Intent::FocusSearch, window, cx);
        });
    }

    #[allow(dead_code)]
    pub fn cycle_status(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(Intent::CycleStatus, window, cx);
    }

    #[allow(dead_code)]
    pub fn set_user_status(
        &mut self,
        status: UserStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch(Intent::SetUserStatus(status), window, cx);
    }

    #[allow(dead_code)]
    pub fn sidebar_side(&self, cx: &App) -> Side {
        crate::prefs::Preferences::global(cx).sidebar_side
    }

    #[allow(dead_code)]
    pub fn layout_style(&self, cx: &App) -> crate::prefs::LayoutStyle {
        crate::prefs::Preferences::global(cx).layout_style
    }
}

fn enqueue_chat_message(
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
