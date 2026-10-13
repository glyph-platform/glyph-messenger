use std::ops::{Deref, DerefMut};
use std::path::PathBuf;
use std::time::Duration;

use glyph_core::{AppCommand, AppEvent, CallPhase, ChatId, ChatRecord, ContactRecord, EndpointId};
use gpui_kit::component::Side;
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::message_scroller::MessageScrollerState;
use gpui_kit::{App, ClipboardItem, Context, Focusable, Pixels, Window, prelude::*, px};
use tokio::sync::mpsc;

use crate::app::components::sidebar::SidebarTab;
use crate::app::mvi::{AppState, DialogKind, Effect, Intent, Store};
use crate::app::status::UserStatus;
use crate::call_window::{CallViewModel, open_call_window};

/// GlyphApp is the root GPUI view that hosts the MVI Store and renders the top-level application.
pub struct GlyphApp {
    pub(crate) store: Store,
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
                    this.dispatch(Intent::SendMessage { text: String::new() }, window, cx);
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
        let _ = commands.try_send(AppCommand::SetAudioDevices { input: in_dev, output: out_dev });
        let _ = commands.try_send(AppCommand::SetMediaConfig(prefs.media_config()));

        let state = AppState { sidebar_width, ..Default::default() };

        let store = Store::new(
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
            subscriptions,
        );

        Self { store }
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
                        if let Some(active_peer) = this.store.state.call.peer()
                            && active_peer == latest.peer
                        {
                            this.store.call_model.update(cx, |m, cx| {
                                m.update_remote_frame(latest.width, latest.height, latest.rgba);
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

        let effects = self.store.process_intent(intent);
        self.execute_effects(effects, Some(window), cx);
        cx.notify();
    }

    /// Dispatches an Intent when a window reference is not available (e.g. background channel task).
    pub fn dispatch_no_win(&mut self, intent: Intent, cx: &mut Context<Self>) {
        if let Intent::CoreEvent(ref ev) = intent {
            self.handle_special_core_event(ev, cx);
        }

        let effects = self.store.process_intent(intent);
        self.execute_effects(effects, None, cx);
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
            AppEvent::VideoFrame { peer, width, height, rgba } => {
                if let Some(active_peer) = self.store.state.call.peer()
                    && active_peer == *peer
                {
                    let (w, h, bytes) = (*width, *height, rgba.clone());
                    self.store.call_model.update(cx, |m, cx| {
                        m.update_remote_frame(w, h, bytes);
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
            _ => {}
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
                    crate::prefs::AudioTestState::global_mut(cx).is_call_active = is_active;
                    if let Some(peer) = phase.peer() {
                        let (peer_name, peer_short, peer_avatar) =
                            self.store.state.resolve_peer_info(peer);
                        self.store.call_model.update(cx, |m, cx| {
                            m.phase = phase.clone();
                            m.peer_name = peer_name;
                            m.peer_short = peer_short;
                            m.peer_avatar = peer_avatar;
                            m.ended_message = None;
                            if matches!(phase, CallPhase::Active { .. }) {
                                m.elapsed_seconds = 0;
                                m.remote_video = None;
                            }
                            cx.notify();
                        });
                    } else {
                        self.store.call_model.update(cx, |m, cx| {
                            m.ended_message = Some("Звонок завершён".into());
                            m.phase = CallPhase::Idle;
                            m.elapsed_seconds = 0;
                            m.remote_video = None;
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

    pub fn open_clear_data(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let commands = self.store.commands.clone();
        crate::app::dialogs::clear_data::open_clear_data_dialog(window, cx, commands);
    }

    pub fn open_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let commands = self.store.commands.clone();
        crate::app::dialogs::backup::open_backup_dialog(window, cx, commands);
    }

    #[allow(dead_code)]
    pub fn commands(&self) -> &mpsc::Sender<AppCommand> {
        &self.store.commands
    }

    // --- Query Selectors ---

    pub fn search_query(&self, cx: &App) -> String {
        self.store.search.read(cx).value().to_string()
    }

    pub fn filtered_chats(&self, cx: &App) -> Vec<ChatRecord> {
        let q = self.search_query(cx);
        self.store.state.filtered_chats(&q)
    }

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
        let entity = cx.entity().clone();
        let prompt_title = if is_group {
            format!("Удалить группу «{title}»?")
        } else {
            format!("Удалить диалог с {title}?")
        };

        window.open_dialog(cx, move |dialog, _, _cx| {
            let app = entity.clone();
            dialog
                .child(
                    DialogHeader::new()
                        .child(DialogTitle::new().child(prompt_title.clone()))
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
                                        this.dispatch(Intent::DeleteChat(chat_id), window, cx);
                                    });
                                }),
                        ),
                )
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
        self.dispatch(Intent::FocusSearch, window, cx);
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
