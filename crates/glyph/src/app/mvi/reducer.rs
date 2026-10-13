use glyph_core::{AppCommand, AppEvent, ChatId, PresenceStatus};
use gpui_kit::px;

use crate::app::actions::TrayAction;
use crate::app::components::sidebar::SidebarTab;
use crate::app::mvi::effect::{DialogKind, Effect};
use crate::app::mvi::intent::Intent;
use crate::app::mvi::model::AppState;
use crate::app::pages::AppPage;
use crate::app::status::UserStatus;

/// Pure reducer function mapping `(state, intent)` to a new state and a list of side effects.
pub fn reduce(state: &mut AppState, intent: Intent) -> Vec<Effect> {
    let mut effects = Vec::new();

    match intent {
        // --- Navigation ---
        Intent::NavigateBack => {
            if state.current_page == AppPage::FfmpegFilters {
                state.current_page = state.previous_page.take().unwrap_or(AppPage::Chats);
            } else if state.current_page == AppPage::Settings {
                state.current_page = AppPage::Chats;
                effects.push(Effect::StopAudioTests);
            } else if state.navigation_index > 0 {
                state.navigation_index -= 1;
                let id = state.navigation_history[state.navigation_index];
                select_chat_internal(state, id, false, &mut effects);
            }
        }
        Intent::NavigateForward => {
            if state.current_page != AppPage::Settings
                && state.current_page != AppPage::FfmpegFilters
                && state.navigation_index + 1 < state.navigation_history.len()
            {
                state.navigation_index += 1;
                let id = state.navigation_history[state.navigation_index];
                select_chat_internal(state, id, false, &mut effects);
            }
        }
        Intent::SwitchPage(page) => {
            state.previous_page = Some(state.current_page);
            state.current_page = page;
        }
        Intent::OpenSettings => {
            effects.extend(reduce(state, Intent::OpenSettingsPage(0)));
        }
        Intent::CloseSettings => {
            if state.current_page == AppPage::Settings {
                effects.push(Effect::StopAudioTests);
                state.current_page = AppPage::Chats;
            }
        }
        Intent::ToggleSettings => {
            if state.current_page == AppPage::Settings {
                effects.extend(reduce(state, Intent::CloseSettings));
            } else {
                effects.extend(reduce(state, Intent::OpenSettings));
            }
        }
        Intent::OpenSettingsPage(page_ix) => {
            effects.push(Effect::EnsureAudioDevicesLoaded);
            if page_ix != crate::app::pages::settings::PAGE_AUDIO {
                effects.push(Effect::StopAudioTests);
            }
            state.settings_selected_page = page_ix;
            state.settings_nav_token = state.settings_nav_token.wrapping_add(1);
            state.current_page = AppPage::Settings;
        }
        Intent::OpenFfmpegFilters => {
            effects.extend(reduce(
                state,
                Intent::OpenSettingsPage(crate::app::pages::settings::PAGE_FFMPEG),
            ));
        }
        Intent::CloseFfmpegFilters => {
            if state.current_page == AppPage::FfmpegFilters {
                state.current_page = state.previous_page.take().unwrap_or(AppPage::Chats);
            }
        }
        Intent::CloseActiveOverlayOrPage => {
            if state.current_page == AppPage::FfmpegFilters {
                effects.extend(reduce(state, Intent::CloseFfmpegFilters));
            } else if state.current_page == AppPage::Settings {
                effects.extend(reduce(state, Intent::CloseSettings));
            }
        }

        // --- Sidebar & Layout ---
        Intent::SetSidebarTab(tab) => {
            state.sidebar_tab = tab;
        }
        Intent::ToggleSidebar => {
            state.sidebar_collapsed = !state.sidebar_collapsed;
        }
        Intent::SetSidebarWidth(width) => {
            let clamped = width.clamp(px(220.), px(600.));
            if (state.sidebar_width.as_f32() - clamped.as_f32()).abs() > 0.5 {
                state.sidebar_width = clamped;
                effects.push(Effect::UpdateSidebarWidthPref(clamped.as_f32()));
            }
        }

        // --- Chat & Messaging ---
        Intent::SelectChat(id) => {
            select_chat_internal(state, id, true, &mut effects);
        }
        Intent::SendMessage { text } => {
            let text = text.trim().to_string();
            let has_text = !text.is_empty();
            let has_attachment = state.pending_attachment.is_some();

            if (has_text || has_attachment) && let Some(chat_id) = state.active {
                if let Some(path) = state.pending_attachment.take() {
                    effects.push(Effect::SendCommand(AppCommand::SendMedia { chat_id, path }));
                }
                if has_text {
                    effects.push(Effect::SendCommand(AppCommand::SendText {
                        chat_id,
                        body: text,
                    }));
                    effects.push(Effect::ClearComposer);
                }
                effects.push(Effect::ScrollMessagesToEnd);
            }
        }
        Intent::PickMedia => {
            if state.active.is_some() {
                effects.push(Effect::PickMediaFileDialog);
            }
        }
        Intent::MediaPicked(path) => {
            state.pending_attachment = Some(path);
        }
        Intent::ClearPendingAttachment => {
            state.pending_attachment = None;
        }
        Intent::StartChatWithContact(peer) => {
            effects.push(Effect::SendCommand(AppCommand::StartDirectChat { peer }));
            state.sidebar_tab = SidebarTab::Chats;
        }
        Intent::StartSecretChatWithContact(peer) => {
            effects.push(Effect::SendCommand(AppCommand::StartSecretChat { peer }));
            state.sidebar_tab = SidebarTab::Chats;
        }
        Intent::ConfirmDeleteChat(chat_id) => {
            let chat = state.chats.iter().find(|c| c.id == chat_id);
            let title = chat
                .map(|c| c.title.clone())
                .unwrap_or_else(|| "чат".to_string());
            let is_group = chat
                .map(|c| c.kind == glyph_core::ChatKind::Group)
                .unwrap_or(false);
            effects.push(Effect::OpenDialog(DialogKind::ConfirmDeleteChat {
                chat_id,
                title,
                is_group,
            }));
        }
        Intent::DeleteChat(chat_id) => {
            effects.push(Effect::SendCommand(AppCommand::DeleteChat(chat_id)));
            state.chats.retain(|c| c.id != chat_id);
            if state.active == Some(chat_id) {
                state.active = state.chats.first().map(|c| c.id);
                state.messages.clear();
                effects.push(Effect::ResetMessageScroller(0));
                if let Some(new_id) = state.active {
                    effects.push(Effect::SendCommand(AppCommand::OpenChat(new_id)));
                }
            }
            effects.push(Effect::CloseDialog);
            effects.push(Effect::PushNotification("Чат удален".into()));
        }
        Intent::DeleteContact(peer) => {
            effects.push(Effect::SendCommand(AppCommand::DeleteContact(peer)));
            state.contacts.retain(|c| c.endpoint_id != peer);
            state.online.remove(&peer);
            effects.push(Effect::PushNotification("Контакт удален".into()));
        }

        // --- User & Status ---
        Intent::SetUserStatus(status) => {
            state.user_status = status;
            state.profile.status = status.as_str().to_string();
            let presence = match status {
                UserStatus::Online => PresenceStatus::Online,
                UserStatus::Busy => PresenceStatus::Busy,
                UserStatus::Offline => PresenceStatus::Offline,
            };
            effects.push(Effect::SendCommand(AppCommand::SetPresence(presence)));
            effects.push(Effect::PushNotification(
                format!("Статус: {}", status.as_str()).into(),
            ));
        }
        Intent::CycleStatus => {
            let next = match state.user_status {
                UserStatus::Online => UserStatus::Busy,
                UserStatus::Busy => UserStatus::Offline,
                UserStatus::Offline => UserStatus::Online,
            };
            effects.extend(reduce(state, Intent::SetUserStatus(next)));
        }
        Intent::CopyTicket => {
            effects.push(Effect::WriteClipboard(state.ticket.clone()));
            effects.push(Effect::PushNotification(
                "Пригласительный билет скопирован".into(),
            ));
        }

        // --- Calls ---
        Intent::StartCall { video } => {
            if !state.call.is_idle() {
                effects.push(Effect::FocusCallWindow);
            } else if let Some(chat_id) = state.active {
                effects.push(Effect::SendCommand(AppCommand::StartCall { chat_id, video }));
            }
        }
        Intent::FocusCallWindow => {
            effects.push(Effect::FocusCallWindow);
        }
        Intent::HangupCall => {
            effects.push(Effect::SendCommand(AppCommand::HangupCall));
        }
        Intent::HandleCallPhase(phase) => {
            let is_now_active = !phase.is_idle();
            state.call = phase.clone();
            if is_now_active {
                effects.push(Effect::StopAudioTests);
                effects.push(Effect::UpdateCallPhase(phase));
                effects.push(Effect::OpenCallWindow);
            } else {
                effects.push(Effect::UpdateCallPhase(phase));
                effects.push(Effect::CloseCallWindow);
            }
        }
        Intent::UpdateMediaConfig(cfg) => {
            effects.push(Effect::SendCommand(AppCommand::SetMediaConfig(cfg)));
        }

        // --- Dialogs ---
        Intent::OpenAddContact => {
            effects.push(Effect::OpenDialog(DialogKind::AddContact));
        }
        Intent::OpenNewGroup => {
            effects.push(Effect::OpenDialog(DialogKind::NewGroup));
        }
        Intent::OpenProfile => {
            effects.push(Effect::OpenDialog(DialogKind::Profile));
        }
        Intent::OpenPeerProfile(peer) => {
            effects.push(Effect::OpenDialog(DialogKind::PeerProfile(peer)));
        }
        Intent::OpenGroupInfo(chat_id) => {
            effects.push(Effect::OpenDialog(DialogKind::GroupInfo(chat_id)));
        }
        Intent::OpenClearData => {
            effects.push(Effect::OpenDialog(DialogKind::ClearData));
        }
        Intent::OpenBackup => {
            effects.push(Effect::OpenDialog(DialogKind::Backup));
        }
        Intent::FocusSearch => {
            effects.push(Effect::FocusSearch);
        }

        // --- Core Events ---
        Intent::CoreEvent(event) => match event {
            AppEvent::Ready {
                ticket,
                profile,
                endpoint_id,
                data_dir,
            } => {
                state.ticket = ticket.to_string();
                state.display_name = profile.display_name.clone();
                state.user_status = UserStatus::from_str(&profile.status);
                state.profile = profile;
                state.endpoint_short = endpoint_id.fmt_short();
                state.endpoint_id = Some(endpoint_id);
                state.data_dir = data_dir;
                state.status = "В сети · P2P".into();
            }
            AppEvent::Chats(chats) => {
                state.chats = chats;
                if let Some(active_id) = state.active {
                    if !state.chats.iter().any(|c| c.id == active_id) {
                        state.active = state.chats.first().map(|c| c.id);
                        state.messages.clear();
                        effects.push(Effect::ResetMessageScroller(0));
                        if let Some(new_id) = state.active {
                            effects.push(Effect::SendCommand(AppCommand::OpenChat(new_id)));
                        }
                    }
                } else if let Some(first) = state.chats.first() {
                    state.active = Some(first.id);
                    if state.navigation_history.is_empty() {
                        state.navigation_history.push(first.id);
                        state.navigation_index = 0;
                    }
                    effects.push(Effect::SendCommand(AppCommand::OpenChat(first.id)));
                }
            }
            AppEvent::Contacts(contacts) => {
                state.contacts = contacts;
                state.online = state
                    .contacts
                    .iter()
                    .filter(|c| {
                        Some(c.endpoint_id) != state.endpoint_id
                            && (c.presence == PresenceStatus::Online
                                || c.presence == PresenceStatus::Busy)
                    })
                    .map(|c| c.endpoint_id)
                    .collect();
            }
            AppEvent::Messages { chat_id, messages } => {
                if state.active == Some(chat_id) {
                    let count = messages.len();
                    state.messages = messages;
                    effects.push(Effect::ResetMessageScroller(count));
                }
            }
            AppEvent::IncomingMessage { chat_id, message } => {
                if state.active == Some(chat_id) {
                    state.messages.push(message);
                    effects.push(Effect::AppendMessageScroller(1));
                }
            }
            AppEvent::MessageDeliveryFailed { chat_id, message_id } => {
                if state.active == Some(chat_id)
                    && let Some(pos) = state.messages.iter().position(|m| m.id == message_id)
                {
                    state.messages[pos].status = glyph_core::MessageStatus::Failed;
                    effects.push(Effect::RemeasureMessageScroller(pos..pos + 1));
                }
                state.status = "Сообщение не доставлено · Нажмите «Отправить снова»".into();
            }
            AppEvent::PeerOnline {
                endpoint_id,
                display_name,
            } => {
                if Some(endpoint_id) != state.endpoint_id {
                    state.online.insert(endpoint_id);
                }
                if let Some(c) = state
                    .contacts
                    .iter_mut()
                    .find(|c| c.endpoint_id == endpoint_id)
                {
                    c.presence = PresenceStatus::Online;
                }
                state.status = format!("{display_name} в сети").into();
            }
            AppEvent::PeerOffline { endpoint_id } => {
                state.online.remove(&endpoint_id);
                if let Some(c) = state
                    .contacts
                    .iter_mut()
                    .find(|c| c.endpoint_id == endpoint_id)
                {
                    c.presence = PresenceStatus::Offline;
                }
            }
            AppEvent::Typing { is_typing, .. } => {
                state.typing = if is_typing {
                    Some("печатает…".into())
                } else {
                    None
                };
            }
            AppEvent::SyncStatus(status) => {
                state.sync_status = status;
            }
            AppEvent::Error(msg) => {
                state.status = msg.into();
            }
            AppEvent::Profile(profile) => {
                state.display_name = profile.display_name.clone();
                state.user_status = UserStatus::from_str(&profile.status);
                state.profile = profile;
            }
            AppEvent::MediaReady { hash, path } => {
                state.media.insert(hash, path);
                for (idx, msg) in state.messages.iter().enumerate() {
                    if msg.attachments.iter().any(|a| a.blob_hash.0 == hash) {
                        effects.push(Effect::RemeasureMessageScroller(idx..idx + 1));
                    }
                }
            }
            AppEvent::Call(phase) => {
                effects.extend(reduce(state, Intent::HandleCallPhase(phase)));
            }
            AppEvent::ChatOpened(chat_id) => {
                state.active = Some(chat_id);
                state.messages.clear();
                effects.push(Effect::ResetMessageScroller(0));
            }
            AppEvent::CallStats { .. } | AppEvent::VideoFrame { .. } => {
                // Video & stats handled directly by CallViewModel
            }
        },

        // --- System Tray ---
        Intent::TrayAction(action) => match action {
            TrayAction::Show => {
                effects.push(Effect::RestoreWindow);
            }
            TrayAction::Quit => {
                effects.push(Effect::QuitApp);
            }
        },
    }

    effects
}

fn select_chat_internal(
    state: &mut AppState,
    id: ChatId,
    push_history: bool,
    effects: &mut Vec<Effect>,
) {
    if state.current_page != AppPage::Chats {
        if state.current_page == AppPage::FfmpegFilters {
            state.current_page = state.previous_page.take().unwrap_or(AppPage::Chats);
        } else {
            state.current_page = AppPage::Chats;
            effects.push(Effect::StopAudioTests);
        }
    }
    if push_history && state.active != Some(id) {
        if !state.navigation_history.is_empty() {
            state.navigation_history.truncate(state.navigation_index + 1);
        }
        state.navigation_history.push(id);
        state.navigation_index = state.navigation_history.len().saturating_sub(1);
    }
    state.active = Some(id);
    state.messages.clear();
    effects.push(Effect::ResetMessageScroller(0));
    effects.push(Effect::SendCommand(AppCommand::OpenChat(id)));

    let placeholder = if let Some(chat) = state.chats.iter().find(|c| c.id == id) {
        if chat.chat_type == glyph_core::ChatType::P2PSecret {
            "Секретный P2P чат (сообщения не сохраняются на сервере)…"
        } else {
            "Напишите сообщение… (Enter — отправить, Shift+Enter — новая строка)"
        }
    } else {
        "Напишите сообщение… (Enter — отправить, Shift+Enter — новая строка)"
    };
    effects.push(Effect::SyncComposerPlaceholder(placeholder));
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyph_core::{ChatKind, ChatType};

    #[test]
    fn test_select_chat_updates_state_and_emits_effects() {
        let mut state = AppState::default();
        let chat_id = ChatId::random();
        let effects = reduce(&mut state, Intent::SelectChat(chat_id));

        assert_eq!(state.active, Some(chat_id));
        assert_eq!(state.navigation_history, vec![chat_id]);
        assert_eq!(state.navigation_index, 0);

        // Check effects: ResetMessageScroller, OpenChat command, SyncComposerPlaceholder
        assert!(effects.iter().any(|e| matches!(e, Effect::ResetMessageScroller(0))));
        assert!(effects.iter().any(|e| matches!(e, Effect::SendCommand(AppCommand::OpenChat(id)) if *id == chat_id)));
        assert!(effects.iter().any(|e| matches!(e, Effect::SyncComposerPlaceholder(_))));
    }

    #[test]
    fn test_navigation_history_back_forward() {
        let mut state = AppState::default();
        let c1 = ChatId::random();
        let c2 = ChatId::random();
        let c3 = ChatId::random();

        reduce(&mut state, Intent::SelectChat(c1));
        reduce(&mut state, Intent::SelectChat(c2));
        reduce(&mut state, Intent::SelectChat(c3));

        assert_eq!(state.active, Some(c3));
        assert_eq!(state.navigation_index, 2);
        assert!(state.can_navigate_back());
        assert!(!state.can_navigate_forward());

        reduce(&mut state, Intent::NavigateBack);
        assert_eq!(state.active, Some(c2));
        assert_eq!(state.navigation_index, 1);
        assert!(state.can_navigate_back());
        assert!(state.can_navigate_forward());

        reduce(&mut state, Intent::NavigateForward);
        assert_eq!(state.active, Some(c3));
        assert_eq!(state.navigation_index, 2);
    }

    #[test]
    fn test_send_message_effects() {
        let mut state = AppState::default();
        let chat_id = ChatId::random();
        state.active = Some(chat_id);

        let effects = reduce(
            &mut state,
            Intent::SendMessage {
                text: "Привет, мир!".to_string(),
            },
        );

        assert!(effects.iter().any(|e| matches!(e, Effect::SendCommand(AppCommand::SendText { body, .. }) if body == "Привет, мир!")));
        assert!(effects.iter().any(|e| matches!(e, Effect::ClearComposer)));
        assert!(effects.iter().any(|e| matches!(e, Effect::ScrollMessagesToEnd)));
    }

    #[test]
    fn test_delete_chat_retains_and_updates_active() {
        let mut state = AppState::default();
        let c1 = ChatId::random();
        let c2 = ChatId::random();
        state.chats = vec![
            glyph_core::ChatRecord {
                id: c1,
                title: "Чат 1".into(),
                kind: ChatKind::Direct,
                chat_type: ChatType::CloudDirect,
                peer: None,
                members: vec![],
                created_ms: 0,
                last_message_ms: 0,
                last_preview: String::new(),
                unread: 0,
                last_seq_id: 0,
            },
            glyph_core::ChatRecord {
                id: c2,
                title: "Чат 2".into(),
                kind: ChatKind::Direct,
                chat_type: ChatType::CloudDirect,
                peer: None,
                members: vec![],
                created_ms: 0,
                last_message_ms: 0,
                last_preview: String::new(),
                unread: 0,
                last_seq_id: 0,
            },
        ];
        state.active = Some(c1);

        let effects = reduce(&mut state, Intent::DeleteChat(c1));

        assert_eq!(state.chats.len(), 1);
        assert_eq!(state.chats[0].id, c2);
        assert_eq!(state.active, Some(c2));
        assert!(effects.iter().any(|e| matches!(e, Effect::CloseDialog)));
        assert!(effects.iter().any(|e| matches!(e, Effect::PushNotification(_))));
    }

    #[test]
    fn test_cycle_status() {
        let mut state = AppState::default();
        assert_eq!(state.user_status, UserStatus::Online);

        reduce(&mut state, Intent::CycleStatus);
        assert_eq!(state.user_status, UserStatus::Busy);

        reduce(&mut state, Intent::CycleStatus);
        assert_eq!(state.user_status, UserStatus::Offline);

        reduce(&mut state, Intent::CycleStatus);
        assert_eq!(state.user_status, UserStatus::Online);
    }
}
