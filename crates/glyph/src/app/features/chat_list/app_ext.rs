use glyph_core::{ChatId, ChatRecord, ContactRecord, EndpointId};
use gpui::{App, Context, Pixels, Window};
use lawn_ui::{Side, WindowExt};

use crate::app::features::chat_list::{SidebarOutput, SidebarTab};
use crate::app::mvi::Intent;
use crate::app::state::GlyphApp;
use crate::app::status::UserStatus;

impl GlyphApp {
    pub fn handle_sidebar_output(
        &mut self,
        output: &SidebarOutput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match output {
            SidebarOutput::ContactSelected(_) | SidebarOutput::ShowInvitation => {
                let peer = match output {
                    SidebarOutput::ContactSelected(id) => Some(*id),
                    _ => None,
                };
                self.contacts_panel.show_invitation = peer.is_none();
                self.store.sidebar.update(cx, |sidebar, cx| {
                    sidebar.state.selected_contact = peer;
                    cx.notify();
                });
                self.workspace_sidebar_open = false;
                cx.notify();
            }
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
    pub fn select_chat(&mut self, id: ChatId, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(Intent::SelectChat(id), window, cx);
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

    pub fn show_confirm_delete_chat_dialog(
        &mut self,
        chat_id: glyph_core::ChatId,
        title: String,
        is_group: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use lawn_ui::button::ButtonVariant;
        use lawn_ui::dialog::DialogButtonProps;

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
                    let entity = entity.clone();
                    // Dialog callbacks can run while Root is leased. Defer effects
                    // that access overlays, and let DeleteChat close the dialog once.
                    window.defer(cx, move |window, cx| {
                        entity.update(cx, |app, cx| {
                            app.dispatch(Intent::DeleteChat(chat_id), window, cx);
                        });
                    });
                    false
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
    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.store.state.current_page != crate::app::routes::AppPage::Chats {
            self.switch_page(crate::app::routes::AppPage::Chats, window, cx);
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
