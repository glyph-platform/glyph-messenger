use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use crate::call_window::{CallViewModel, open_call_window};
use glyph_core::{
    AppCommand, AppEvent, CallPhase, ChatId, ChatKind, ChatRecord, ContactRecord, EndpointId,
    InviteTicket, MessageRecord, MessageStatus, PresenceStatus, Profile, Session,
    downloads_glyph_dir, is_image_attachment,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::attachment::{
    Attachment, AttachmentContent, AttachmentDescription, AttachmentMedia, AttachmentTitle,
};
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::badge::Badge;
use gpui_kit::component::bubble::{Bubble, BubbleVariant};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
use gpui_kit::component::empty::{
    Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle,
};
use gpui_kit::component::form::Field;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::message::{
    Message, MessageAlignment, MessageContent, MessageFooter, MessageHeader,
};
use gpui_kit::component::searchable_list::SearchableListItem;
use gpui_kit::component::select::{SearchableVec, Select, SelectState};
use gpui_kit::component::sidebar::{
    Sidebar, SidebarFooter, SidebarGroup, SidebarHeader, SidebarMenu, SidebarMenuItem,
};
use gpui_kit::component::{
    ActiveTheme, Icon, IndexPath, Placement, Root, Side, Sizable, StyledExt, TitleBar, WindowExt,
    h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, Bounds, ClipboardItem, Context, Entity, Hsla,
    InteractiveElement, IntoElement, KeyBinding, ParentElement, Render, RenderOnce, SharedString,
    Styled, Subscription, Window, WindowBounds, WindowOptions, actions, div, img, prelude::*, px,
};
use tokio::sync::mpsc;
use tray_item::{IconSource, TrayItem};

actions!(
    glyph,
    [Quit, NewContact, CopyTicket, OpenProfile, OpenSettings, AttachFile, StartCall, NewGroup]
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserStatus {
    Busy,
    Online,
    Offline,
}

impl UserStatus {
    pub const ALL: [UserStatus; 3] = [UserStatus::Online, UserStatus::Busy, UserStatus::Offline];

    pub fn as_str(&self) -> &'static str {
        match self {
            UserStatus::Busy => "Занят",
            UserStatus::Online => "Онлайн",
            UserStatus::Offline => "Не в сети",
        }
    }

    pub fn color(&self, cx: &App) -> Hsla {
        match self {
            UserStatus::Busy => cx.theme().danger,
            UserStatus::Online => cx.theme().chart_bullish,
            UserStatus::Offline => cx.theme().muted_foreground,
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "занят" | "busy" => UserStatus::Busy,
            "не в сети" | "offline" => UserStatus::Offline,
            _ => UserStatus::Online,
        }
    }
}

#[derive(IntoElement)]
pub struct StatusDisplay(pub UserStatus);

impl RenderOnce for StatusDisplay {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        h_flex()
            .gap_2()
            .items_center()
            .child(div().size(px(8.)).rounded_full().bg(self.0.color(cx)))
            .child(self.0.as_str())
    }
}

impl SearchableListItem for UserStatus {
    type Value = Self;

    fn title(&self) -> SharedString {
        self.as_str().into()
    }

    fn display_title(&self) -> Option<AnyElement> {
        Some(StatusDisplay(*self).into_any_element())
    }

    fn render(&self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        StatusDisplay(*self)
    }

    fn value(&self) -> &Self::Value {
        self
    }
}

pub enum TrayAction {
    Show,
    Quit,
}

pub fn start(cx: &mut App, session: Session) {
    cx.bind_keys([
        KeyBinding::new("ctrl-q", Quit, None),
        KeyBinding::new("ctrl-n", NewContact, None),
        KeyBinding::new("ctrl-shift-c", CopyTicket, None),
        KeyBinding::new("ctrl-comma", OpenProfile, None),
        KeyBinding::new("ctrl-shift-comma", OpenSettings, None),
        KeyBinding::new("ctrl-u", AttachFile, None),
        KeyBinding::new("ctrl-shift-e", StartCall, None),
        KeyBinding::new("ctrl-g", NewGroup, None),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());

    let (tray_tx, tray_rx) = async_channel::unbounded::<TrayAction>();
    let mut tray = TrayItem::new("Glyph", IconSource::Resource("applications-internet")).ok();
    if let Some(t) = tray.as_mut() {
        let _ = t.add_label("Glyph");
        let tx_show = tray_tx.clone();
        let _ = t.add_menu_item("Show Glyph", move || {
            let _ = tx_show.try_send(TrayAction::Show);
        });
        let tx_quit = tray_tx.clone();
        let _ = t.add_menu_item("Quit", move || {
            let _ = tx_quit.try_send(TrayAction::Quit);
        });
    }

    let bounds = Bounds::centered(None, gpui_kit::size(px(1100.), px(720.)), cx);
    let events = session.events.clone();
    let commands = session.commands();
    let window_handle = cx
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..TitleBar::window_options()
            },
            |window, cx| {
                window.on_window_should_close(cx, |window, _| {
                    window.minimize_window();
                    false
                });
                let view = cx.new(|cx| {
                    crate::prefs::Preferences::global(cx).clone().apply(Some(window), cx);
                    let mut app = GlyphApp::new(commands, window, cx);
                    app.subscribe_events(events, cx);
                    app._tray = tray;
                    if crate::prefs::Preferences::global(cx).check_updates_on_startup {
                        crate::updater::trigger_check(window, cx);
                    }
                    window.activate_window();
                    app
                });
                cx.new(|cx| Root::new(view, window, cx))
            },
        )
        .unwrap();

    let any_window: AnyWindowHandle = window_handle.into();
    cx.spawn(async move |cx| {
        while let Ok(action) = tray_rx.recv().await {
            match action {
                TrayAction::Show => {
                    let _ = cx.update(|cx| {
                        let _ = any_window.update(cx, |_view, window, _| {
                            window.activate_window();
                        });
                        cx.activate(true);
                    });
                }
                TrayAction::Quit => {
                    let _ = cx.update(|cx| {
                        cx.quit();
                    });
                }
            }
        }
    })
    .detach();

    cx.activate(true);
}

pub struct GlyphApp {
    commands: mpsc::Sender<AppCommand>,
    ticket: String,
    display_name: String,
    endpoint_short: String,
    endpoint_id: Option<EndpointId>,
    chats: Vec<ChatRecord>,
    contacts: Vec<ContactRecord>,
    messages: Vec<MessageRecord>,
    active: Option<ChatId>,
    search: Entity<InputState>,
    composer: Entity<TextareaState>,
    ticket_input: Entity<InputState>,
    profile_name: Entity<InputState>,
    profile_bio: Entity<InputState>,
    group_title: Entity<InputState>,
    group_selected: HashSet<EndpointId>,
    status: SharedString,
    user_status: UserStatus,
    typing: Option<String>,
    online: HashSet<EndpointId>,
    profile: Profile,
    data_dir: PathBuf,
    media: HashMap<[u8; 32], PathBuf>,
    call: CallPhase,
    call_model: Entity<CallViewModel>,
    call_window: Option<AnyWindowHandle>,
    _tray: Option<TrayItem>,
    _subscriptions: Vec<Subscription>,
}

impl GlyphApp {
    fn new(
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
        subscriptions.push(cx.subscribe_in(&search, window, |this, state, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                let query = state.read(cx).value();
                this.status = if query.is_empty() {
                    "online · p2p".into()
                } else {
                    format!("фильтр · {query}").into()
                };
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
        });

        Self {
            commands,
            ticket: String::new(),
            display_name: "anon".into(),
            endpoint_short: String::new(),
            endpoint_id: None,
            chats: Vec::new(),
            contacts: Vec::new(),
            messages: Vec::new(),
            active: None,
            search,
            composer,
            ticket_input,
            profile_name,
            profile_bio,
            group_title,
            group_selected: HashSet::new(),
            status: "connecting…".into(),
            user_status: UserStatus::Online,
            typing: None,
            online: HashSet::new(),
            profile: Profile::default(),
            data_dir: PathBuf::new(),
            media: HashMap::new(),
            call: CallPhase::Idle,
            call_model,
            call_window: None,
            _tray: None,
            _subscriptions: subscriptions,
        }
    }

    fn subscribe_events(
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

    fn apply(&mut self, event: AppEvent, cx: &mut Context<Self>) {
        match event {
            AppEvent::Ready { ticket, profile, endpoint_id, data_dir } => {
                self.ticket = ticket.to_string();
                self.display_name = profile.display_name.clone();
                self.user_status = UserStatus::from_str(&profile.status);
                self.profile = profile;
                self.endpoint_short = endpoint_id.fmt_short();
                self.endpoint_id = Some(endpoint_id);
                self.data_dir = data_dir;
                self.status = "online · p2p".into();
            }
            AppEvent::Chats(chats) => {
                self.chats = chats;
                if self.active.is_none() {
                    if let Some(first) = self.chats.first() {
                        self.active = Some(first.id);
                        let _ = self.commands.try_send(AppCommand::OpenChat(first.id));
                    }
                }
            }
            AppEvent::Contacts(contacts) => {
                self.contacts = contacts;
                self.online = self
                    .contacts
                    .iter()
                    .filter(|c| {
                        c.presence == PresenceStatus::Online || c.presence == PresenceStatus::Busy
                    })
                    .map(|c| c.endpoint_id)
                    .collect();
            }
            AppEvent::Messages { chat_id, messages } => {
                if self.active == Some(chat_id) {
                    self.messages = messages;
                }
            }
            AppEvent::IncomingMessage { chat_id, message } => {
                if self.active == Some(chat_id) {
                    self.messages.push(message);
                }
            }
            AppEvent::MessageDeliveryFailed { .. } => {
                self.status = "Сообщение не доставлено · Нажмите «Отправить снова»".into();
            }
            AppEvent::PeerOnline { display_name, .. } => {
                self.status = format!("{display_name} в сети").into();
            }
            AppEvent::PeerOffline { .. } => {}
            AppEvent::Typing { is_typing, .. } => {
                self.typing = if is_typing { Some("печатает…".into()) } else { None };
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
            AppEvent::ChatOpened(chat_id) => {
                self.active = Some(chat_id);
                self.messages.clear();
                let _ = self.commands.try_send(AppCommand::OpenChat(chat_id));
            }
        }
        cx.notify();
    }

    fn search_query(&self, cx: &App) -> String {
        self.search.read(cx).value().to_string()
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        cx.notify();
    }

    fn select_chat(&mut self, id: ChatId, cx: &mut Context<Self>) {
        self.active = Some(id);
        self.messages.clear();
        let _ = self.commands.try_send(AppCommand::OpenChat(id));
        cx.notify();
    }

    fn open_add_contact(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.ticket_input.clone();
        let commands = self.commands.clone();
        let contacts = self.contacts.clone();
        input.update(cx, |s, cx| s.set_value("", window, cx));
        window.open_dialog(cx, move |dialog, _, cx| {
            let input = input.clone();
            let commands = commands.clone();
            let contacts = contacts.clone();
            dialog
                .child(
                    DialogHeader::new()
                        .child(DialogTitle::new().child("Новый чат"))
                        .child(DialogDescription::new().child(
                            "Выберите контакт для начала диалога или вставьте пригласительный билет нового собеседника."
                        )),
                )
                .child(
                    v_flex()
                        .gap_3()
                        .when(!contacts.is_empty(), |el| {
                            el.child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("Ваши контакты"),
                                    )
                                    .child(
                                        v_flex()
                                            .id("contacts-list")
                                            .gap_1()
                                            .max_h(px(160.))
                                            .overflow_y_scroll()
                                            .children(contacts.iter().map(|c| {
                                                let peer = c.endpoint_id;
                                                let name = c.display_name.clone();
                                                let cmd1 = commands.clone();
                                                let cmd2 = commands.clone();
                                                h_flex()
                                                    .id(format!("contact-{}", peer.fmt_short()))
                                                    .gap_2()
                                                    .items_center()
                                                    .justify_between()
                                                    .p_2()
                                                    .rounded(cx.theme().radius)
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(cx.theme().muted.opacity(0.5)))
                                                    .on_click(move |_, window, cx| {
                                                        let _ = cmd1.try_send(AppCommand::StartDirectChat { peer });
                                                        window.close_dialog(cx);
                                                    })
                                                    .child(
                                                        h_flex()
                                                            .gap_2()
                                                            .items_center()
                                                            .child(Avatar::new().name(name.clone()).small())
                                                            .child(div().text_sm().font_medium().child(name)),
                                                    )
                                                    .child(
                                                        Button::new(format!("btn-chat-{}", peer.fmt_short()))
                                                            .ghost()
                                                            .small()
                                                            .icon(IconName::MessageSquare)
                                                            .label("Написать")
                                                            .on_click(move |_, window, cx| {
                                                                let _ = cmd2.try_send(AppCommand::StartDirectChat { peer });
                                                                window.close_dialog(cx);
                                                            }),
                                                    )
                                            })),
                                    ),
                            )
                        })
                        .child(
                            Field::new()
                                .label(if contacts.is_empty() {
                                    "Пригласительный билет"
                                } else {
                                    "Или вставьте пригласительный билет нового контакта"
                                })
                                .child(Input::new(&input).cleanable(true)),
                        ),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("add-cancel")
                                .outline()
                                .label("Отмена")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("add-ok")
                                .primary()
                                .label("Добавить")
                                .on_click({
                                    let input = input.clone();
                                    let commands = commands.clone();
                                    move |_, window, cx| {
                                        let raw = input.read(cx).value().trim().to_string();
                                        if raw.is_empty() {
                                            window.push_notification("Введите пригласительный билет", cx);
                                            return;
                                        }
                                        match raw.parse::<InviteTicket>() {
                                            Ok(ticket) => {
                                                let _ = commands.try_send(AppCommand::AddContact(ticket));
                                                window.close_dialog(cx);
                                            }
                                            Err(err) => {
                                                window.push_notification(format!("Неверный билет: {err}"), cx);
                                            }
                                        }
                                    }
                                }),
                        ),
                )
        });
    }

    fn open_peer_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

        let contact = self.contacts.iter().find(|c| c.endpoint_id == peer_id).cloned();
        let display_name = contact
            .as_ref()
            .map(|c| c.display_name.clone())
            .unwrap_or_else(|| active_chat.title.clone());
        let bio = contact.as_ref().map(|c| c.bio.clone()).unwrap_or_default();
        let custom_status = contact.as_ref().map(|c| c.status.clone()).unwrap_or_default();
        let relay_url = contact.as_ref().and_then(|c| c.relay_url.clone());
        let is_online = self.online.contains(&peer_id)
            || contact
                .as_ref()
                .map(|c| c.presence == PresenceStatus::Online || c.presence == PresenceStatus::Busy)
                .unwrap_or(false);
        let endpoint_full = peer_id.to_string();

        window.open_dialog(cx, move |dialog, _, cx| {
            let endpoint_full_clone = endpoint_full.clone();
            dialog
                .child(
                    DialogHeader::new()
                        .child(DialogTitle::new().child("Профиль собеседника"))
                        .child(
                            DialogDescription::new()
                                .child("Информация о контакте и параметрах MLS P2P соединения."),
                        ),
                )
                .child(
                    v_flex()
                        .gap_3()
                        .items_center()
                        .child(Avatar::new().name(display_name.clone()).small())
                        .child(
                            v_flex()
                                .items_center()
                                .gap_1()
                                .child(div().text_base().font_bold().child(display_name.clone()))
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .child(div().size(px(7.)).rounded_full().bg(if is_online {
                                            cx.theme().chart_bullish
                                        } else {
                                            cx.theme().muted_foreground
                                        }))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(if is_online {
                                                    cx.theme().chart_bullish
                                                } else {
                                                    cx.theme().muted_foreground
                                                })
                                                .child(if is_online {
                                                    "В сети"
                                                } else {
                                                    "Не в сети"
                                                }),
                                        ),
                                )
                                .when(!custom_status.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .text_xs()
                                            .italic()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(custom_status.clone()),
                                    )
                                }),
                        )
                        .child(
                            v_flex()
                                .w_full()
                                .gap_2()
                                .mt_2()
                                .when(!bio.is_empty(), |el| {
                                    el.child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_semibold()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("О себе"),
                                            )
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .p_2()
                                                    .rounded(cx.theme().radius)
                                                    .bg(cx.theme().muted.opacity(0.3))
                                                    .child(bio.clone()),
                                            ),
                                    )
                                })
                                .child(
                                    v_flex()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(cx.theme().muted_foreground)
                                                .child("Endpoint ID"),
                                        )
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .justify_between()
                                                .p_2()
                                                .rounded(cx.theme().radius)
                                                .bg(cx.theme().muted.opacity(0.3))
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .overflow_hidden()
                                                        .text_ellipsis()
                                                        .child(endpoint_full.clone()),
                                                )
                                                .child(
                                                    Button::new("copy-peer-endpoint")
                                                        .ghost()
                                                        .xsmall()
                                                        .icon(IconName::Copy)
                                                        .tooltip("Скопировать Endpoint ID")
                                                        .on_click(move |_, window, cx| {
                                                            cx.write_to_clipboard(
                                                                ClipboardItem::new_string(
                                                                    endpoint_full_clone.clone(),
                                                                ),
                                                            );
                                                            window.push_notification(
                                                                "Endpoint ID скопирован",
                                                                cx,
                                                            );
                                                        }),
                                                ),
                                        ),
                                )
                                .when_some(relay_url.clone(), |el, url| {
                                    el.child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_semibold()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("Relay"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .p_2()
                                                    .rounded(cx.theme().radius)
                                                    .bg(cx.theme().muted.opacity(0.3))
                                                    .child(url),
                                            ),
                                    )
                                }),
                        ),
                )
                .footer(
                    DialogFooter::new().child(
                        Button::new("peer-close")
                            .primary()
                            .label("Закрыть")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
                )
        });
    }

    fn open_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.profile.display_name.clone();
        let bio = self.profile.bio.clone();
        let current_status = UserStatus::from_str(&self.profile.status);
        self.profile_name.update(cx, |s, cx| s.set_value(&name, window, cx));
        self.profile_bio.update(cx, |s, cx| s.set_value(&bio, window, cx));
        let selected_idx = UserStatus::ALL.iter().position(|&s| s == current_status).unwrap_or(0);
        let status_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(UserStatus::ALL.to_vec()),
                Some(IndexPath::new(selected_idx)),
                window,
                cx,
            )
        });
        let name_in = self.profile_name.clone();
        let bio_in = self.profile_bio.clone();
        let status_select_in = status_select.clone();
        let commands = self.commands.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            let name_in = name_in.clone();
            let bio_in = bio_in.clone();
            let status_select_in = status_select_in.clone();
            let commands = commands.clone();
            dialog
                .child(
                    DialogHeader::new().child(DialogTitle::new().child("Ваш профиль")).child(
                        DialogDescription::new().child(
                            "Настройте имя пользователя, информацию о себе и сетевой статус.",
                        ),
                    ),
                )
                .child(
                    v_flex()
                        .gap_3()
                        .child(
                            Field::new()
                                .label("Имя пользователя")
                                .child(Input::new(&name_in).cleanable(true)),
                        )
                        .child(
                            Field::new()
                                .label("О себе")
                                .description("Краткая информация")
                                .child(Input::new(&bio_in).cleanable(true)),
                        )
                        .child(
                            Field::new()
                                .label("Статус")
                                .description("Выберите текущий статус в сети")
                                .child(
                                    Select::new(&status_select_in)
                                        .id("profile-status-select")
                                        .w_full(),
                                ),
                        )
                        .child(
                            Field::new().label("Аватар").child(
                                Button::new("profile-avatar")
                                    .outline()
                                    .icon(IconName::Image)
                                    .label("Выбрать изображение…")
                                    .on_click({
                                        let commands = commands.clone();
                                        let name_in = name_in.clone();
                                        let bio_in = bio_in.clone();
                                        let status_select_in = status_select_in.clone();
                                        move |_, window, cx| {
                                            let commands = commands.clone();
                                            let name = name_in.read(cx).value().to_string();
                                            let bio = bio_in.read(cx).value().to_string();
                                            let status = status_select_in
                                                .read(cx)
                                                .selected_value()
                                                .copied()
                                                .unwrap_or(UserStatus::Online)
                                                .as_str()
                                                .to_string();
                                            window.close_dialog(cx);
                                            cx.spawn(async move |cx| {
                                                let path = cx
                                                    .background_spawn(async {
                                                        rfd::FileDialog::new()
                                                            .add_filter(
                                                                "image",
                                                                &[
                                                                    "png", "jpg", "jpeg", "webp",
                                                                    "gif",
                                                                ],
                                                            )
                                                            .pick_file()
                                                    })
                                                    .await;
                                                if let Some(path) = path {
                                                    let _ = commands.try_send(
                                                        AppCommand::UpdateProfile {
                                                            display_name: name,
                                                            bio,
                                                            status,
                                                            avatar_path: Some(path),
                                                        },
                                                    );
                                                }
                                            })
                                            .detach();
                                        }
                                    }),
                            ),
                        ),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("profile-cancel")
                                .outline()
                                .label("Отмена")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(Button::new("profile-save").primary().label("Сохранить").on_click(
                            {
                                let name_in = name_in.clone();
                                let bio_in = bio_in.clone();
                                let status_select_in = status_select_in.clone();
                                let commands = commands.clone();
                                move |_, window, cx| {
                                    let status = status_select_in
                                        .read(cx)
                                        .selected_value()
                                        .copied()
                                        .unwrap_or(UserStatus::Online)
                                        .as_str()
                                        .to_string();
                                    let _ = commands.try_send(AppCommand::UpdateProfile {
                                        display_name: name_in.read(cx).value().to_string(),
                                        bio: bio_in.read(cx).value().to_string(),
                                        status,
                                        avatar_path: None,
                                    });
                                    window.close_dialog(cx);
                                }
                            },
                        )),
                )
        });
    }

    fn open_new_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.group_selected.clear();
        self.group_title.update(cx, |s, cx| s.set_value("", window, cx));
        let title = self.group_title.clone();
        let contacts = self.contacts.clone();
        let entity = cx.entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let title = title.clone();
            let entity = entity.clone();
            dialog
                .child(DialogHeader::new().child(DialogTitle::new().child("Создать группу")).child(
                    DialogDescription::new().child(
                        "Создайте защищенный групповой чат со сквозным шифрованием MLS (RFC 9420).",
                    ),
                ))
                .child(
                    v_flex()
                        .gap_3()
                        .child(
                            Field::new()
                                .label("Название группы")
                                .child(Input::new(&title).cleanable(true)),
                        )
                        .child(
                            Field::new()
                                .label("Участники")
                                .description(if contacts.is_empty() {
                                    "Контакты отсутствуют. Сначала добавьте контакт."
                                } else {
                                    "Выберите участников для включения в группу."
                                })
                                .child(
                                    v_flex()
                                        .id("group-members-list")
                                        .gap_1()
                                        .max_h(px(200.))
                                        .overflow_y_scroll()
                                        .children(contacts.iter().map(|c| {
                                            let id = c.endpoint_id;
                                            let name = c.display_name.clone();
                                            let entity = entity.clone();
                                            let checked =
                                                entity.read(cx).group_selected.contains(&id);
                                            h_flex()
                                                .gap_2()
                                                .items_center()
                                                .p_1()
                                                .rounded(cx.theme().radius)
                                                .hover(|s| s.bg(cx.theme().muted.opacity(0.5)))
                                                .child(
                                                    Checkbox::new(format!("m-{}", id.fmt_short()))
                                                        .label(name.clone())
                                                        .checked(checked)
                                                        .on_click(move |checked, _, cx| {
                                                            entity.update(cx, |this, cx| {
                                                                if *checked {
                                                                    this.group_selected.insert(id);
                                                                } else {
                                                                    this.group_selected.remove(&id);
                                                                }
                                                                cx.notify();
                                                            });
                                                        }),
                                                )
                                        })),
                                ),
                        ),
                )
                .footer({
                    let title = title.clone();
                    let entity = entity.clone();
                    DialogFooter::new()
                        .child(
                            Button::new("group-cancel")
                                .outline()
                                .label("Отмена")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(Button::new("group-ok").primary().label("Создать группу").on_click(
                            move |_, window, cx| {
                                let name = title.read(cx).value().to_string();
                                entity.update(cx, |this, cx| {
                                    let title = if name.trim().is_empty() {
                                        "Группа".into()
                                    } else {
                                        name.clone()
                                    };
                                    let members: Vec<_> =
                                        this.group_selected.iter().copied().collect();
                                    let _ = this
                                        .commands
                                        .try_send(AppCommand::CreateGroup { title, members });
                                    cx.notify();
                                });
                                window.close_dialog(cx);
                            },
                        ))
                })
        });
    }

    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let commands = self.commands.clone();
        window.open_sheet_at(Placement::Right, cx, move |sheet, _, _| {
            sheet.title("Настройки").size(px(780.)).child(
                div()
                    .id("settings-root")
                    .size_full()
                    .flex_1()
                    .child(crate::prefs::settings_ui(commands.clone())),
            )
        });
    }

    fn pick_media(&mut self, cx: &mut Context<Self>) {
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

    fn resolve_peer_info(&self, peer: EndpointId) -> (String, String, Option<PathBuf>) {
        let contact = self.contacts.iter().find(|c| c.endpoint_id == peer);
        let name = contact.map(|c| c.display_name.clone()).unwrap_or_else(|| peer.fmt_short());
        let short = peer.fmt_short();
        let avatar =
            contact.and_then(|c| c.avatar_hash.and_then(|hash| self.media.get(&hash.0).cloned()));
        (name, short, avatar)
    }

    fn focus_call_window(&mut self, cx: &mut Context<Self>) {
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

    fn handle_call_phase(&mut self, phase: CallPhase, cx: &mut Context<Self>) {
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
                }
                cx.notify();
            });

            let mut is_open = false;
            if let Some(handle) = self.call_window {
                if handle
                    .update(cx, |_, window, _| {
                        window.activate_window();
                    })
                    .is_ok()
                {
                    is_open = true;
                }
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
                cx.notify();
            });

            if let Some(handle) = self.call_window.take() {
                cx.spawn(async move |_this, cx| {
                    cx.background_executor().timer(Duration::from_millis(1000)).await;
                    let _ = cx.update(|cx| {
                        let _ = handle.update(cx, |_, window, _| {
                            window.remove_window();
                        });
                    });
                })
                .detach();
            }
        }
    }

    fn start_call(&mut self, video: bool, cx: &mut Context<Self>) {
        if !self.call.is_idle() {
            self.focus_call_window(cx);
            return;
        }
        let Some(chat_id) = self.active else { return };
        let _ = self.commands.try_send(AppCommand::StartCall { chat_id, video });
        cx.notify();
    }

    fn filtered_chats(&self, cx: &App) -> Vec<ChatRecord> {
        let q = self.search_query(cx).to_lowercase();
        self.chats
            .iter()
            .filter(|c| q.is_empty() || c.title.to_lowercase().contains(&q))
            .cloned()
            .collect()
    }

    fn active_chat(&self) -> Option<&ChatRecord> {
        let id = self.active?;
        self.chats.iter().find(|c| c.id == id)
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let chats = self.filtered_chats(cx);
        let active = self.active;
        let mut menu = SidebarMenu::new();

        if chats.is_empty() {
            menu = menu.child(
                SidebarMenuItem::new("Нет чатов").icon(IconName::MessagesSquare).disable(true),
            );
        } else {
            for chat in chats {
                let id = chat.id;
                let selected = Some(id) == active;
                let is_direct = chat.kind == ChatKind::Direct;
                let (presence_dot_color, is_present) = if is_direct {
                    let presence = chat
                        .members
                        .iter()
                        .find_map(|m| {
                            self.contacts.iter().find(|c| &c.endpoint_id == m).map(|c| c.presence)
                        })
                        .unwrap_or(PresenceStatus::Offline);
                    let color = match presence {
                        PresenceStatus::Online => cx.theme().chart_bullish,
                        PresenceStatus::Busy => cx.theme().danger,
                        PresenceStatus::Away => cx.theme().warning,
                        PresenceStatus::Offline => cx.theme().muted_foreground,
                    };
                    (color, true)
                } else {
                    (cx.theme().muted_foreground, false)
                };
                let unread = chat.unread;
                let icon_name = match chat.kind {
                    ChatKind::Direct => IconName::User,
                    ChatKind::Group => IconName::Users,
                };
                menu = menu.child(
                    SidebarMenuItem::new(chat.title.clone())
                        .active(selected)
                        .icon(icon_name)
                        .on_click(cx.listener(move |this, _, _, cx| this.select_chat(id, cx)))
                        .suffix(move |_, _| {
                            h_flex()
                                .gap_1()
                                .items_center()
                                .when(is_present, |el| {
                                    el.child(
                                        div().size(px(6.)).rounded_full().bg(presence_dot_color),
                                    )
                                })
                                .when(unread > 0, |el| {
                                    el.child(Badge::new().count(unread as usize))
                                })
                                .into_any_element()
                        }),
                );
            }
        }

        Sidebar::new("chats")
            .side(Side::Left)
            .collapsible(false)
            .w(px(280.))
            .header(
                SidebarHeader::new().child(
                    v_flex()
                        .gap_3()
                        .w_full()
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_bold()
                                                .text_color(cx.theme().primary)
                                                .child("GLYPH"),
                                        )
                                        .child(
                                            div()
                                                .size(px(7.))
                                                .rounded_full()
                                                .bg(self.user_status.color(cx)),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .child(
                                            Button::new("add")
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::UserPlus)
                                                .tooltip("Новый чат")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.open_add_contact(window, cx)
                                                })),
                                        )
                                        .child(
                                            Button::new("grp")
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::Users)
                                                .tooltip("Новая группа")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.open_new_group(window, cx)
                                                })),
                                        )
                                        .when(
                                            matches!(
                                                crate::updater::UpdaterState::global(cx).status,
                                                crate::updater::UpdateStatus::Available { .. }
                                                    | crate::updater::UpdateStatus::ReadyToRestart { .. }
                                            ),
                                            |el| {
                                                el.child(
                                                    Button::new("btn-update-available")
                                                        .ghost()
                                                        .xsmall()
                                                        .icon(IconName::RotateCw)
                                                        .tooltip("Доступно обновление Glyph!")
                                                        .on_click(cx.listener(|this, _, window, cx| {
                                                            this.open_settings(window, cx);
                                                        })),
                                                )
                                            },
                                        )
                                        .child(
                                            Button::new("settings")
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::Settings)
                                                .tooltip("Настройки")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.open_settings(window, cx)
                                                })),
                                        ),
                                ),
                        )
                        .child(
                            Input::new(&self.search)
                                .small()
                                .cleanable(true)
                                .prefix(
                                    Icon::new(IconName::Search)
                                        .small()
                                        .text_color(cx.theme().muted_foreground),
                                 ),
                        ),
                ),
            )
            .child(SidebarGroup::new("Чаты").child(menu))
            .footer(
                SidebarFooter::new().child(
                    h_flex()
                        .id("user-nav-card")
                        .w_full()
                        .p_2()
                        .items_center()
                        .justify_between()
                        .rounded(cx.theme().radius)
                        .hover(|s| s.bg(cx.theme().sidebar_accent.opacity(0.8)))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_profile(window, cx)
                        }))
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .min_w_0()
                                .flex_1()
                                .child(Avatar::new().name(self.display_name.clone()).small())
                                .child(
                                    v_flex()
                                        .min_w_0()
                                        .flex_1()
                                        .child(
                                            h_flex()
                                                .gap_1_5()
                                                .items_center()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_medium()
                                                        .truncate()
                                                        .child(self.display_name.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .size(px(6.))
                                                        .rounded_full()
                                                        .bg(self.user_status.color(cx)),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .truncate()
                                                .child(format!(
                                                    "id {} · {}",
                                                    self.endpoint_short,
                                                    self.user_status.as_str()
                                                )),
                                        ),
                                ),
                        )
                        .child(
                            Button::new("copy-ticket")
                                .ghost()
                                .xsmall()
                                .icon(IconName::Copy)
                                .tooltip("Скопировать билет")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        this.ticket.clone(),
                                    ));
                                    window.push_notification("Пригласительный билет скопирован", cx);
                                    this.status = "билет скопирован".into();
                                    cx.notify();
                                })),
                        ),
                ),
            )
    }

    fn conversation(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = window;
        let Some(active_chat) = self.active_chat() else {
            return v_flex()
                .flex_1()
                .h_full()
                .bg(cx.theme().background)
                .items_center()
                .justify_center()
                .p_8()
                .child(
                    Empty::new()
                        .header(
                            EmptyHeader::new()
                                .media(
                                    EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(
                                        Icon::new(IconName::MessageSquare)
                                            .small()
                                            .text_color(cx.theme().muted_foreground),
                                    ),
                                )
                                .title(EmptyTitle::new().child("Чат не выбран"))
                                .description(EmptyDescription::new().child(
                                    "Выберите диалог в боковой панели или начните новое общение.",
                                )),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(
                                    Button::new("empty-add")
                                        .primary()
                                        .small()
                                        .icon(IconName::UserPlus)
                                        .label("Создать чат")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_add_contact(window, cx)
                                        })),
                                )
                                .child(
                                    Button::new("empty-grp")
                                        .outline()
                                        .small()
                                        .icon(IconName::Users)
                                        .label("Создать группу")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_new_group(window, cx)
                                        })),
                                ),
                        ),
                )
                .into_any_element();
        };

        let title = active_chat.title.clone();
        let is_direct = active_chat.kind == ChatKind::Direct;
        let is_peer_online = if is_direct {
            active_chat.members.iter().any(|m| self.online.contains(m))
        } else {
            false
        };
        let member_count = active_chat.members.len().max(1);

        let subtitle_el = if let Some(typing) = &self.typing {
            div()
                .text_xs()
                .text_color(cx.theme().primary)
                .font_medium()
                .child(typing.clone())
                .into_any_element()
        } else if is_direct {
            h_flex()
                .gap_1()
                .items_center()
                .child(div().size(px(6.)).rounded_full().bg(if is_peer_online {
                    cx.theme().chart_bullish
                } else {
                    cx.theme().muted_foreground
                }))
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child(
                    if is_peer_online { "В сети · MLS" } else { "Не в сети · MLS" },
                ))
                .into_any_element()
        } else {
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(format!("{member_count} участников · MLS"))
                .into_any_element()
        };

        let messages = self.messages.clone();

        v_flex()
            .flex_1()
            .h_full()
            .bg(cx.theme().background)
            .child(
                h_flex()
                    .h(px(56.))
                    .px_4()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().background)
                    .child(
                        h_flex()
                            .id("chat-header-user")
                            .gap_3()
                            .items_center()
                            .when(is_direct, |this_el| {
                                this_el.cursor_pointer().hover(|s| s.opacity(0.8)).on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.open_peer_profile(window, cx);
                                    }),
                                )
                            })
                            .child(Avatar::new().name(title.clone()).small())
                            .child(
                                v_flex()
                                    .child(div().text_sm().font_semibold().child(title))
                                    .child(subtitle_el),
                            ),
                    )
                    .when(is_direct, |el| {
                        el.child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .child(
                                    Button::new("peer-profile")
                                        .ghost()
                                        .small()
                                        .icon(IconName::User)
                                        .tooltip("Профиль собеседника")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_peer_profile(window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("call")
                                        .ghost()
                                        .small()
                                        .icon(IconName::Phone)
                                        .tooltip(if self.call.is_idle() {
                                            "Голосовой звонок (Ctrl+Shift+E)"
                                        } else {
                                            "Показать окно звонка"
                                        })
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.start_call(false, cx)
                                            }),
                                        ),
                                )
                                .child(
                                    Button::new("video")
                                        .ghost()
                                        .small()
                                        .icon(IconName::Video)
                                        .tooltip(if self.call.is_idle() {
                                            "Видеозвонок"
                                        } else {
                                            "Показать окно звонка"
                                        })
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.start_call(true, cx)),
                                        ),
                                ),
                        )
                    }),
            )
            .child(div().id("messages").flex_1().overflow_y_scroll().p_4().child(
                if messages.is_empty() {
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
                                                    .text_color(cx.theme().muted_foreground),
                                            ),
                                    )
                                    .title(EmptyTitle::new().child("Сообщений пока нет"))
                                    .description(
                                        EmptyDescription::new().child(
                                            "Отправьте первое сообщение или прикрепите файл.",
                                        ),
                                    ),
                            ),
                        )
                        .into_any_element()
                } else {
                    v_flex()
                        .gap_3()
                        .children(messages.into_iter().map(|msg| {
                            let mine = msg.outgoing;
                            let sender = if mine {
                                "вы".to_string()
                            } else {
                                self.contacts
                                    .iter()
                                    .find(|c| c.endpoint_id == msg.sender)
                                    .map(|c| c.display_name.clone())
                                    .unwrap_or_else(|| msg.sender.fmt_short())
                            };
                            let mut bubble = Bubble::new().with_variant(if mine {
                                BubbleVariant::Filled
                            } else {
                                BubbleVariant::Secondary
                            });
                            if !msg.body.is_empty() {
                                bubble = bubble.child(div().text_sm().child(msg.body.clone()));
                            }
                            for att in &msg.attachments {
                                let path =
                                    self.media.get(&att.blob_hash.0).cloned().or_else(|| {
                                        let dl_dir = downloads_glyph_dir();
                                        let candidate = dl_dir.join(&att.name);
                                        if candidate.exists() { Some(candidate) } else { None }
                                    });
                                let is_image = att.mime.starts_with("image/")
                                    || is_image_attachment(Some(&att.name), Some(&att.mime));
                                if is_image {
                                    if let Some(path) = path {
                                        bubble = bubble.child(
                                            img(path)
                                                .w(px(260.))
                                                .max_h(px(200.))
                                                .rounded_lg()
                                                .border_1()
                                                .border_color(cx.theme().border),
                                        );
                                    } else {
                                        bubble = bubble.child(
                                            Attachment::new()
                                                .small()
                                                .media(
                                                    AttachmentMedia::new().child(
                                                        Icon::new(IconName::Image)
                                                            .small()
                                                            .text_color(cx.theme().primary),
                                                    ),
                                                )
                                                .content(
                                                    AttachmentContent::new()
                                                        .title(AttachmentTitle::new(
                                                            att.name.clone(),
                                                        ))
                                                        .description(AttachmentDescription::new(
                                                            format_size(att.size),
                                                        )),
                                                ),
                                        );
                                    }
                                } else {
                                    bubble = bubble.child(
                                        Attachment::new()
                                            .small()
                                            .media(
                                                AttachmentMedia::new().child(
                                                    Icon::new(IconName::FileText)
                                                        .small()
                                                        .text_color(cx.theme().primary),
                                                ),
                                            )
                                            .content(
                                                AttachmentContent::new()
                                                    .title(AttachmentTitle::new(att.name.clone()))
                                                    .description(AttachmentDescription::new(
                                                        format_size(att.size),
                                                    )),
                                            ),
                                    );
                                }
                            }
                            let mut msg_el = Message::new()
                                .alignment(if mine {
                                    MessageAlignment::End
                                } else {
                                    MessageAlignment::Start
                                })
                                .avatar(Avatar::new().name(sender.clone()).small())
                                .header(MessageHeader::new().child(sender))
                                .content(MessageContent::new().bubble(bubble));

                            if mine {
                                let chat_id = msg.chat_id;
                                let message_id = msg.id;
                                let footer_el = match msg.status {
                                    MessageStatus::Pending => h_flex()
                                        .gap_1()
                                        .items_center()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(Icon::new(IconName::Clock).small())
                                        .child(div().text_xs().child("Отправка…"))
                                        .into_any_element(),
                                    MessageStatus::Sent => h_flex()
                                        .gap_1()
                                        .items_center()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(Icon::new(IconName::Check).small())
                                        .child(div().text_xs().child("Отправлено"))
                                        .into_any_element(),
                                    MessageStatus::Delivered => h_flex()
                                        .gap_1()
                                        .items_center()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(Icon::new(IconName::CheckCheck).small())
                                        .child(div().text_xs().child("Доставлено"))
                                        .into_any_element(),
                                    MessageStatus::Read => h_flex()
                                        .gap_1()
                                        .items_center()
                                        .text_color(cx.theme().primary)
                                        .child(Icon::new(IconName::CheckCheck).small())
                                        .child(div().text_xs().child("Прочитано"))
                                        .into_any_element(),
                                    MessageStatus::Failed => h_flex()
                                        .gap_2()
                                        .items_center()
                                        .child(
                                            h_flex()
                                                .gap_1()
                                                .items_center()
                                                .text_color(cx.theme().danger)
                                                .child(Icon::new(IconName::CircleAlert).small())
                                                .child(div().text_xs().child("Не доставлено")),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "retry-{}",
                                                message_id
                                            )))
                                            .danger()
                                            .xsmall()
                                            .icon(IconName::RefreshCw)
                                            .label("Отправить снова")
                                            .on_click(cx.listener(move |this, _, _, _| {
                                                let _ = this.commands.try_send(
                                                    AppCommand::RetryMessage {
                                                        chat_id,
                                                        message_id,
                                                    },
                                                );
                                            })),
                                        )
                                        .into_any_element(),
                                };
                                msg_el = msg_el.footer(MessageFooter::new().child(footer_el));
                            }
                            msg_el
                        }))
                        .into_any_element()
                },
            ))
            .child(
                h_flex()
                    .p_3()
                    .gap_2()
                    .items_end()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().background)
                    .child(
                        Button::new("attach")
                            .ghost()
                            .icon(IconName::Paperclip)
                            .tooltip("Прикрепить файл")
                            .on_click(cx.listener(|this, _, _, cx| this.pick_media(cx))),
                    )
                    .child(div().flex_1().child(Textarea::new(&self.composer)))
                    .child(
                        Button::new("send")
                            .primary()
                            .icon(IconName::Send)
                            .tooltip("Отправить (Enter)")
                            .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
                    ),
            )
            .into_any_element()
    }

    fn call_indicator(&self, cx: &mut Context<Self>) -> impl IntoElement {
        if self.call.is_idle() {
            return div().into_any_element();
        }
        let peer_name = self
            .call
            .peer()
            .map(|peer| {
                self.contacts
                    .iter()
                    .find(|c| c.endpoint_id == peer)
                    .map(|c| c.display_name.clone())
                    .unwrap_or_else(|| peer.fmt_short())
            })
            .unwrap_or_default();

        let is_video = self.call.is_video();
        let is_active = matches!(self.call, CallPhase::Active { .. });
        let is_incoming = matches!(self.call, CallPhase::Incoming { .. });

        let status_desc = if is_incoming {
            format!("Входящий звонок от {peer_name}")
        } else if is_active {
            format!("Разговор с {peer_name}")
        } else {
            format!("Вызов {peer_name}…")
        };

        div()
            .absolute()
            .top(px(12.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                h_flex()
                    .gap_3()
                    .px_4()
                    .py_2()
                    .items_center()
                    .rounded_xl()
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().popover)
                    .text_color(cx.theme().popover_foreground)
                    .shadow_lg()
                    .child(
                        Icon::new(if is_video { IconName::Video } else { IconName::Phone })
                            .small()
                            .text_color(cx.theme().primary),
                    )
                    .child(div().text_sm().font_medium().child(status_desc))
                    .child(
                        Button::new("focus_call_btn")
                            .primary()
                            .small()
                            .label("Окно звонка")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.focus_call_window(cx);
                            })),
                    )
                    .child(
                        Button::new("hangup_quick_btn")
                            .danger()
                            .small()
                            .icon(IconName::PhoneOff)
                            .label("Завершить")
                            .on_click(cx.listener(|this, _, _, _| {
                                let _ = this.commands.try_send(AppCommand::HangupCall);
                            })),
                    ),
            )
            .into_any_element()
    }
}

fn format_size(n: u64) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    }
}

impl Render for GlyphApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(
                cx.listener(|this, _: &NewContact, window, cx| this.open_add_contact(window, cx)),
            )
            .on_action(cx.listener(|this, _: &CopyTicket, window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(this.ticket.clone()));
                window.push_notification("Пригласительный билет скопирован", cx);
            }))
            .on_action(
                cx.listener(|this, _: &OpenProfile, window, cx| this.open_profile(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &OpenSettings, window, cx| this.open_settings(window, cx)),
            )
            .on_action(cx.listener(|this, _: &AttachFile, _, cx| this.pick_media(cx)))
            .on_action(cx.listener(|this, _: &StartCall, _, cx| this.start_call(false, cx)))
            .on_action(
                cx.listener(|this, _: &NewGroup, window, cx| this.open_new_group(window, cx)),
            )
            .child(
                TitleBar::new()
                    .on_close_window(|_, window, _| {
                        window.minimize_window();
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .h_full()
                            .items_center()
                            .px_2()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().primary)
                                    .child("GLYPH"),
                            )
                            .child(div().size(px(6.)).rounded_full().bg(self.user_status.color(cx)))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(self.user_status.as_str()),
                            )
                            .child(
                                div().text_xs().text_color(cx.theme().muted_foreground).child("·"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(self.status.clone()),
                            )
                            .when(
                                matches!(
                                    crate::updater::UpdaterState::global(cx).status,
                                    crate::updater::UpdateStatus::Available { .. }
                                        | crate::updater::UpdateStatus::ReadyToRestart { .. }
                                ),
                                |el| {
                                    let status =
                                        crate::updater::UpdaterState::global(cx).status.clone();
                                    let (label, is_restart) = match status {
                                        crate::updater::UpdateStatus::Available {
                                            target_version,
                                            ..
                                        } => (format!("Доступно {target_version}"), false),
                                        crate::updater::UpdateStatus::ReadyToRestart { .. } => {
                                            ("Перезапустить для обновления".to_string(), true)
                                        }
                                        _ => ("".to_string(), false),
                                    };
                                    el.child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("·"),
                                    )
                                    .child(
                                        h_flex()
                                            .id("update-status-chip")
                                            .gap_1()
                                            .items_center()
                                            .px_1_5()
                                            .py_0p5()
                                            .rounded(cx.theme().radius)
                                            .bg(if is_restart {
                                                cx.theme().chart_bullish.opacity(0.15)
                                            } else {
                                                cx.theme().primary.opacity(0.15)
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                if is_restart {
                                                    let _ = crate::updater::restart_application();
                                                } else {
                                                    this.open_settings(window, cx);
                                                }
                                            }))
                                            .child(div().size(px(6.)).rounded_full().bg(
                                                if is_restart {
                                                    cx.theme().chart_bullish
                                                } else {
                                                    cx.theme().primary
                                                },
                                            ))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_medium()
                                                    .text_color(if is_restart {
                                                        cx.theme().chart_bullish
                                                    } else {
                                                        cx.theme().primary
                                                    })
                                                    .child(label),
                                            ),
                                    )
                                },
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .size_full()
                    .child(self.sidebar(cx))
                    .child(self.conversation(window, cx)),
            )
            .child(self.call_indicator(cx))
            .children(Root::render_sheet_layer(window, cx))
            .children(Root::render_dialog_layer(window, cx))
            .children(Root::render_notification_layer(window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_user_status_all_and_from_str() {
        assert_eq!(UserStatus::ALL.len(), 3);
        assert_eq!(UserStatus::ALL[0], UserStatus::Online);
        assert_eq!(UserStatus::ALL[1], UserStatus::Busy);
        assert_eq!(UserStatus::ALL[2], UserStatus::Offline);

        assert_eq!(UserStatus::from_str("Онлайн"), UserStatus::Online);
        assert_eq!(UserStatus::from_str("online"), UserStatus::Online);
        assert_eq!(UserStatus::from_str("Занят"), UserStatus::Busy);
        assert_eq!(UserStatus::from_str("busy"), UserStatus::Busy);
        assert_eq!(UserStatus::from_str("Не в сети"), UserStatus::Offline);
        assert_eq!(UserStatus::from_str("offline"), UserStatus::Offline);
        assert_eq!(UserStatus::from_str("unknown"), UserStatus::Online);
    }

    #[test]
    fn test_user_status_searchable_list_item() {
        let online = UserStatus::Online;
        let busy = UserStatus::Busy;
        let offline = UserStatus::Offline;

        assert_eq!(online.title(), "Онлайн");
        assert_eq!(busy.title(), "Занят");
        assert_eq!(offline.title(), "Не в сети");

        assert_eq!(*online.value(), UserStatus::Online);
        assert_eq!(*busy.value(), UserStatus::Busy);
        assert_eq!(*offline.value(), UserStatus::Offline);

        assert!(online.matches("он"));
        assert!(busy.matches("ЗАН"));
        assert!(!offline.matches("привет"));
    }
}
