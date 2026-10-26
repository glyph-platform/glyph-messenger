use glyph_core::{ChatRecord, EndpointId};
use gpui::{AppContext, Context, Window};

use crate::app::dialogs::*;
use crate::app::mvi::DialogKind;
use crate::app::routes::DialogRoute;
use crate::app::state::GlyphApp;

impl GlyphApp {
    pub(crate) fn open_dialog_by_kind(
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
        route: DialogRoute,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let contacts = self.store.state.contacts.clone();
        let commands = self.store.commands.clone();
        let online_set = self.store.state.online.clone();
        let my_id = self.store.state.endpoint_id;
        let profile = self.store.state.profile.clone();
        let avatar =
            profile.avatar_hash.as_ref().and_then(|h| self.store.state.media.get(&h.0).cloned());
        let chats = self.store.state.chats.clone();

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

    pub fn handle_dialog_output(&mut self, output: &DialogOutput, cx: &mut Context<Self>) {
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
        self.open_dialog_route(DialogRoute::AddContact, window, cx);
    }

    pub fn open_new_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_dialog_route(DialogRoute::NewGroup, window, cx);
    }

    pub fn open_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_dialog_route(DialogRoute::UserProfile, window, cx);
    }

    pub fn open_peer_profile_by_id(
        &mut self,
        peer_id: EndpointId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_dialog_route(DialogRoute::PeerProfile(peer_id), window, cx);
    }

    #[allow(dead_code)]
    pub fn open_peer_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat_id) = self.store.state.active else { return };
        let Some(active_chat) = self.store.state.chats.iter().find(|c| c.id == chat_id) else {
            return;
        };
        let peer_id = match active_chat.peer {
            Some(peer) => peer,
            None => {
                if let Some(p) = active_chat
                    .members
                    .iter()
                    .copied()
                    .find(|m| Some(*m) != self.store.state.endpoint_id)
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
        self.open_dialog_route(DialogRoute::GroupInfo(chat.id), window, cx);
    }

    pub fn open_clear_data(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_dialog_route(DialogRoute::ClearData, window, cx);
    }

    pub fn open_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_dialog_route(DialogRoute::Backup, window, cx);
    }
}
