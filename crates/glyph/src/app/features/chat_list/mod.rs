pub mod app_ext;
pub mod chat_item;
pub mod contact_item;
pub mod contacts;
pub mod header;
pub mod nav_bar;
pub mod user_card;

pub use app_ext::*;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use glyph_core::{ChatId, ChatRecord, ContactRecord, EndpointId};
use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, Subscription, Window, div, prelude::*,
};
use gpui_transit::{MviComponent, NavFocusable};
use lawn_ui::IconName;
use lawn_ui::button::Button;
use lawn_ui::empty::{
    Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle,
};
use lawn_ui::input::InputState;
use lawn_ui::{ActiveTheme, Icon, v_flex};

use crate::app::status::UserStatus;

#[allow(dead_code)]
pub type ChatListTab = SidebarTab;
#[allow(dead_code)]
pub type ChatListState = SidebarState;
#[allow(dead_code)]
pub type ChatListIntent = SidebarIntent;
#[allow(dead_code)]
pub type ChatListOutput = SidebarOutput;
#[allow(dead_code)]
pub type ChatListFeature = SidebarFeature;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarTab {
    #[default]
    Chats,
    Contacts,
}

#[derive(Clone, Debug, Default)]
pub struct SidebarState {
    pub active_tab: SidebarTab,
    pub chats: Vec<ChatRecord>,
    pub contacts: Vec<ContactRecord>,
    pub online: HashSet<EndpointId>,
    pub media: HashMap<[u8; 32], PathBuf>,
    pub selected_contact: Option<EndpointId>,
    pub active_chat_id: Option<ChatId>,
    pub display_name: String,
    pub user_status: UserStatus,
    pub endpoint_short: String,
    pub avatar_path: Option<PathBuf>,
    pub ticket: String,
    pub my_id: Option<EndpointId>,
    pub typing: Option<String>,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub enum SidebarIntent {
    SetTab(SidebarTab),
    SelectChat(ChatId),
    OpenAddContact,
    OpenNewGroup,
    OpenSettings,
    OpenProfile,
    SetUserStatus(UserStatus),
    CycleStatus,
    CopyTicket,
    DeleteChat(ChatId),
    DeleteContact(EndpointId),
    StartDirectChat(EndpointId),
    StartSecretChat(EndpointId),
}

#[derive(Clone, Debug)]
pub enum SidebarOutput {
    ContactSelected(EndpointId),
    ShowInvitation,
    TabChanged(SidebarTab),
    ChatSelected(ChatId),
    StartDirectChat(EndpointId),
    StartSecretChat(EndpointId),
    OpenAddContact,
    OpenNewGroup,
    OpenSettings,
    OpenProfile,
    SetUserStatus(UserStatus),
    CycleStatus,
    CopyTicket,
    DeleteChat(ChatId),
    DeleteContact(EndpointId),
}

/// Feature slice for the sidebar column (search, tabs, chat/contact lists, and user status).
pub struct SidebarFeature {
    pub state: SidebarState,
    pub search: Entity<InputState>,
    #[allow(dead_code)]
    pub focus_handle: FocusHandle,
    pub(super) unread_only: bool,
    pub(super) online_only: bool,
    _subscriptions: Vec<Subscription>,
}

impl SidebarFeature {
    pub fn new(state: SidebarState, search: Entity<InputState>, cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![cx.observe(&search, |_this, _input, cx| cx.notify())];

        Self {
            state,
            search,
            focus_handle: cx.focus_handle(),
            unread_only: false,
            online_only: false,
            _subscriptions: subscriptions,
        }
    }

    pub fn filtered_chats(&self, cx: &App) -> Vec<ChatRecord> {
        let q = self.search.read(cx).value().trim().to_lowercase();

        self.state
            .chats
            .iter()
            .filter(|c| {
                (!self.unread_only || c.unread > 0)
                    && (c.title.to_lowercase().contains(&q)
                        || c.last_preview.to_lowercase().contains(&q))
            })
            .cloned()
            .collect()
    }

    pub fn filtered_contacts(&self, cx: &App) -> Vec<ContactRecord> {
        let q = self.search.read(cx).value().trim().to_lowercase();

        self.state
            .contacts
            .iter()
            .filter(|c| {
                (!self.online_only || self.state.online.contains(&c.endpoint_id))
                    && (c.display_name.to_lowercase().contains(&q)
                        || c.endpoint_id.fmt_short().to_lowercase().contains(&q))
            })
            .cloned()
            .collect()
    }
}

impl EventEmitter<SidebarOutput> for SidebarFeature {}

impl NavFocusable for SidebarFeature {
    fn focus_handle(&self, cx: &App) -> Option<FocusHandle> {
        Some(self.search.read(cx).focus_handle(cx))
    }
}

impl MviComponent for SidebarFeature {
    type State = SidebarState;
    type Intent = SidebarIntent;
    type Output = SidebarOutput;

    fn state(&self) -> &Self::State {
        &self.state
    }

    fn dispatch(&mut self, intent: Self::Intent, _window: &mut Window, cx: &mut Context<Self>) {
        match intent {
            SidebarIntent::SetTab(tab) => {
                self.state.active_tab = tab;
                cx.emit(SidebarOutput::TabChanged(tab));
                cx.notify();
            }
            SidebarIntent::SelectChat(id) => {
                self.state.active_chat_id = Some(id);
                cx.emit(SidebarOutput::ChatSelected(id));
            }
            SidebarIntent::OpenAddContact => {
                cx.emit(SidebarOutput::OpenAddContact);
            }
            SidebarIntent::OpenNewGroup => {
                cx.emit(SidebarOutput::OpenNewGroup);
            }
            SidebarIntent::OpenSettings => {
                cx.emit(SidebarOutput::OpenSettings);
            }
            SidebarIntent::OpenProfile => {
                cx.emit(SidebarOutput::OpenProfile);
            }
            SidebarIntent::SetUserStatus(status) => {
                self.state.user_status = status;
                cx.emit(SidebarOutput::SetUserStatus(status));
            }
            SidebarIntent::CycleStatus => {
                cx.emit(SidebarOutput::CycleStatus);
            }
            SidebarIntent::CopyTicket => {
                cx.emit(SidebarOutput::CopyTicket);
            }
            SidebarIntent::DeleteChat(chat_id) => {
                cx.emit(SidebarOutput::DeleteChat(chat_id));
            }
            SidebarIntent::DeleteContact(peer) => {
                cx.emit(SidebarOutput::DeleteContact(peer));
            }
            SidebarIntent::StartDirectChat(peer) => {
                cx.emit(SidebarOutput::StartDirectChat(peer));
            }
            SidebarIntent::StartSecretChat(peer) => {
                cx.emit(SidebarOutput::StartSecretChat(peer));
            }
        }
    }
}

impl Render for SidebarFeature {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active_tab = self.state.active_tab;
        let search_val = self.search.read(cx).value().to_string();
        let is_searching = !search_val.trim().is_empty();

        let header = self.render_sidebar_header(cx);

        let list_content = match active_tab {
            SidebarTab::Chats => {
                let chats = self.filtered_chats(cx);
                let active = self.state.active_chat_id;
                if chats.is_empty() {
                    if is_searching || self.unread_only {
                        v_flex()
                            .size_full()
                            .items_center()
                            .justify_center()
                            .p_6()
                            .child(
                                Empty::new().header(
                                    EmptyHeader::new()
                                        .media(
                                            EmptyMedia::new()
                                                .with_variant(EmptyMediaVariant::Icon)
                                                .child(
                                                    Icon::new(IconName::Search)
                                                        .small()
                                                        .text_color(cx.theme().muted_foreground),
                                                ),
                                        )
                                        .title(EmptyTitle::new().child(
                                            if self.unread_only && !is_searching {
                                                "Всё прочитано"
                                            } else {
                                                "Ничего не найдено"
                                            },
                                        ))
                                        .description(
                                            EmptyDescription::new()
                                                .child("Попробуйте изменить поисковый запрос."),
                                        ),
                                ),
                            )
                            .into_any_element()
                    } else {
                        v_flex()
                            .size_full()
                            .items_center()
                            .justify_center()
                            .p_6()
                            .child(
                                Empty::new()
                                    .header(
                                        EmptyHeader::new()
                                            .media(
                                                EmptyMedia::new()
                                                    .with_variant(EmptyMediaVariant::Icon)
                                                    .child(
                                                        Icon::new(IconName::MessageSquare)
                                                            .small()
                                                            .text_color(cx.theme().muted_foreground),
                                                    ),
                                            )
                                            .title(EmptyTitle::new().child("Нет диалогов"))
                                            .description(EmptyDescription::new().child(
                                                "Создайте новый чат или вставьте билет собеседника.",
                                            )),
                                    )
                                    .child(
                                        Button::new("start-first-chat")
                                            .primary()
                                            .small()
                                            .icon(IconName::UserPlus)
                                            .label("Новый диалог")
                                            .on_click(cx.listener(|_this, _, _, cx| {
                                                cx.emit(SidebarOutput::OpenAddContact);
                                            })),
                                    ),
                            )
                            .into_any_element()
                    }
                } else {
                    let mut items = Vec::new();
                    for chat in &chats {
                        let selected = Some(chat.id) == active;
                        items.push(self.render_chat_item(chat, selected, cx));
                    }
                    v_flex().gap_1().children(items).into_any_element()
                }
            }
            SidebarTab::Contacts => {
                let contacts = self.filtered_contacts(cx);
                if contacts.is_empty() {
                    if is_searching || self.online_only {
                        v_flex()
                            .size_full()
                            .items_center()
                            .justify_center()
                            .p_6()
                            .child(
                                Empty::new().header(
                                    EmptyHeader::new()
                                        .media(
                                            EmptyMedia::new()
                                                .with_variant(EmptyMediaVariant::Icon)
                                                .child(
                                                    Icon::new(IconName::Search)
                                                        .small()
                                                        .text_color(cx.theme().muted_foreground),
                                                ),
                                        )
                                        .title(EmptyTitle::new().child("Ничего не найдено"))
                                        .description(
                                            EmptyDescription::new().child(
                                                "Измените запрос или выберите все контакты.",
                                            ),
                                        ),
                                ),
                            )
                            .into_any_element()
                    } else {
                        v_flex()
                            .size_full()
                            .items_center()
                            .justify_center()
                            .p_6()
                            .child(
                                Empty::new()
                                    .header(
                                        EmptyHeader::new()
                                            .media(
                                                EmptyMedia::new()
                                                    .with_variant(EmptyMediaVariant::Icon)
                                                    .child(
                                                        Icon::new(IconName::Contact)
                                                            .small()
                                                            .text_color(cx.theme().muted_foreground),
                                                    ),
                                            )
                                            .title(EmptyTitle::new().child("Нет контактов"))
                                            .description(EmptyDescription::new().child(
                                                "Добавьте контакт или вставьте пригласительный билет.",
                                            )),
                                    )
                                    .child(
                                        Button::new("add-first-contact")
                                            .primary()
                                            .small()
                                            .icon(IconName::UserPlus)
                                            .label("Добавить контакт")
                                            .on_click(cx.listener(|_this, _, _, cx| {
                                                cx.emit(SidebarOutput::ShowInvitation);
                                            })),
                                    ),
                            )
                            .into_any_element()
                    }
                } else {
                    let mut items = Vec::new();
                    for contact in &contacts {
                        items.push(self.render_contact_item(contact, cx));
                    }
                    v_flex().gap_1().children(items).into_any_element()
                }
            }
        };

        v_flex()
            .id("chats-sidebar")
            .size_full()
            .bg(cx.theme().tokens.sidebar)
            .text_color(cx.theme().foreground)
            .child(header)
            .child(
                div()
                    .id("sidebar-scroll-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_2()
                    .py_1p5()
                    .child(list_content),
            )
            .into_any_element()
    }
}
