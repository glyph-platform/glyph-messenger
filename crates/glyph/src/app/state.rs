use glyph_core::{AppCommand, AppEvent, CallPhase};
use gpui::{ClipboardItem, Context, Focusable, Window, prelude::*, px};
use lawn_ui::WindowExt;
use lawn_ui::input::InputState;
use tokio::sync::mpsc;

pub use crate::app::features::chat_list::{format_chat_list_time, format_last_seen};
pub use crate::app::features::chat_room::{format_date_separator, format_message_time};

use crate::app::mvi::{AppState, Effect, Intent, Store};
use crate::app::status::UserStatus;
use crate::call_window::CallViewModel;

/// GlyphApp is the root GPUI view that hosts the MVI Store and renders the top-level application.
pub struct GlyphApp {
    pub(crate) store: Store,
    pub(crate) vault: gpui::Entity<crate::app::features::vault::VaultFeature>,
    pub(crate) contacts_panel: crate::app::features::chat_list::contacts::ContactsPanel,
    pub(crate) workspace_sidebar_open: bool,
    pub(crate) navigation_expanded: Option<bool>,
    pub(crate) workspace_inspector_sheet: Option<(gpui::EntityId, gpui::FocusHandle)>,
    pub(crate) shared_media_player: Option<([u8; 32], glyph_media::SharedMediaPlayer)>,
    pub(crate) shared_media_load_generation: u64,
    pub(crate) shared_media_loading_hash: Option<[u8; 32]>,
    pub(crate) pending_shared_media_sync: Option<glyph_protocol::CallMediaSync>,
}

// Deref/DerefMut anti-pattern removed. Access `self.store.state` explicitly.

impl GlyphApp {
    #[inline]
    pub fn state(&self) -> &AppState {
        &self.store.state
    }

    pub fn new(
        commands: mpsc::Sender<AppCommand>,
        queries: glyph_core::ReadModel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Поиск…"));

        let chats = queries.chats().unwrap_or_default();
        let contacts = queries.contacts().unwrap_or_default();
        let profile = queries.profile().unwrap_or_default();
        let active = chats.first().map(|c| c.id);
        let messages = if let Some(first_id) = active {
            queries.messages(first_id, 100).unwrap_or_default()
        } else {
            Vec::new()
        };

        let mut subscriptions = Vec::new();

        let sidebar = cx.new(|cx| {
            crate::app::features::chat_list::SidebarFeature::new(
                crate::app::features::chat_list::SidebarState {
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
            |this, _child, output: &crate::app::features::chat_list::SidebarOutput, window, cx| {
                this.handle_sidebar_output(output, window, cx);
            },
        ));

        let call_model = cx.new(|_| CallViewModel {
            phase: CallPhase::Idle,
            verification: None,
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

        let store =
            Store::new(queries, state, commands, search, call_model, sidebar, subscriptions);

        let vault = cx.new(|cx| crate::app::features::vault::VaultFeature::new(window, cx));
        let mut app = Self {
            store,
            vault,
            contacts_panel: crate::app::features::chat_list::contacts::ContactsPanel::new(
                window, cx,
            ),
            workspace_sidebar_open: false,
            navigation_expanded: None,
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

    /// Dispatches an Intent into the MVI Store, processes pure state transitions in the reducer,
    /// executes all produced side effects, and notifies GPUI to rerender.
    pub fn dispatch(&mut self, intent: Intent, window: &mut Window, cx: &mut Context<Self>) {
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
            self.sync_shared_media_inspector(&ev, cx);
        }

        self.sync_sidebar_state(cx);
        self.sync_vault(cx);

        cx.notify();
    }

    /// Dispatches an Intent when a window reference is not available (e.g. background channel task).
    pub fn dispatch_no_win(&mut self, intent: Intent, cx: &mut Context<Self>) {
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
            self.sync_shared_media_inspector(&ev, cx);
        }

        self.sync_sidebar_state(cx);
        self.sync_vault(cx);

        cx.notify();
    }

    fn handle_special_core_event(&mut self, event: &AppEvent, cx: &mut Context<Self>) {
        self.handle_call_core_event(event, cx);
        if let AppEvent::Store(store_ev) = event {
            self.handle_store_event(store_ev);
        }
    }

    fn handle_store_event(&mut self, store_ev: &glyph_core::StoreEvent) {
        match store_ev {
            glyph_core::StoreEvent::MessagesChanged { chat_id } => {
                if self.store.state.active == Some(*chat_id)
                    && let Ok(messages) = self.store.queries.messages(*chat_id, 100)
                {
                    self.store.state.messages = messages;
                }
                if let Ok(chats) = self.store.queries.chats() {
                    self.store.state.chats = chats;
                }
            }
            glyph_core::StoreEvent::ChatsChanged => {
                if let Ok(chats) = self.store.queries.chats() {
                    self.store.state.chats = chats;
                }
            }
            glyph_core::StoreEvent::ContactChanged { .. } => {
                if let Ok(contacts) = self.store.queries.contacts() {
                    self.store.state.contacts = contacts;
                }
            }
            glyph_core::StoreEvent::ProfileChanged => {
                if let Ok(profile) = self.store.queries.profile() {
                    self.store.state.display_name = profile.display_name.clone();
                    self.store.state.user_status = UserStatus::from_str(&profile.status);
                    self.store.state.profile = profile;
                }
            }
            glyph_core::StoreEvent::OutboxChanged => {}
        }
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
                Effect::CallContact { me, peer, video } => {
                    if let Err(error) = crate::app::features::calls::commands::enqueue_contact_call(
                        &self.store.commands,
                        me,
                        peer,
                        video,
                    ) {
                        tracing::warn!(%error, "enqueue contact call");
                        if let Some(window) = window.as_deref_mut() {
                            window.push_notification(
                                "Не удалось начать звонок. Повторите попытку.",
                                cx,
                            );
                        }
                    }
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
                    self.open_call_window_effect(cx);
                }
                Effect::FocusCallWindow => {
                    self.focus_call_window_effect(cx);
                }
                Effect::CloseCallWindow => {
                    self.close_call_window_effect(cx);
                }
                Effect::UpdateCallPhase(phase) => {
                    self.update_call_phase_effect(phase, cx);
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

    pub fn switch_page(
        &mut self,
        page: crate::app::routes::AppPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch(crate::app::mvi::Intent::SwitchPage(page), window, cx);
    }

    #[allow(dead_code)]
    pub fn commands(&self) -> &mpsc::Sender<AppCommand> {
        &self.store.commands
    }

    pub fn can_navigate_back(&self) -> bool {
        self.store.state.can_navigate_back()
    }

    pub fn can_navigate_forward(&self) -> bool {
        self.store.state.can_navigate_forward()
    }

    #[allow(dead_code)]
    pub fn navigate_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(Intent::NavigateBack, window, cx);
    }

    #[allow(dead_code)]
    pub fn navigate_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(Intent::NavigateForward, window, cx);
    }
}
