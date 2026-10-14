use glyph_core::{ChatId, EndpointId, InviteTicket};
use gpui_mvi_nav::define_route_host;

use super::add_contact::AddContactModal;
use super::backup::BackupModal;
use super::clear_data::ClearDataModal;
use super::confirm_delete::ConfirmDeleteModal;
use super::group_info::GroupInfoModal;
use super::new_group::NewGroupModal;
use super::peer_profile::PeerProfileModal;
use super::user_profile::UserProfileModal;

#[derive(Clone, Debug)]
pub enum DialogOutput {
    Close,
    AddContact(InviteTicket),
    CreateGroup {
        title: String,
        members: Vec<EndpointId>,
    },
    UpdateProfile {
        display_name: String,
        bio: String,
        status: String,
        avatar_path: Option<std::path::PathBuf>,
    },
    DeleteContact(EndpointId),
    DeleteChat(ChatId),
    StartDirectChat {
        peer: EndpointId,
    },
    StartSecretChat {
        peer: EndpointId,
    },
}

define_route_host! {
    pub enum DialogHost, DialogOutput {
        AddContact: add_contact(AddContactModal, DialogOutput => |o: DialogOutput| o),
        NewGroup: new_group(NewGroupModal, DialogOutput => |o: DialogOutput| o),
        UserProfile: user_profile(UserProfileModal, DialogOutput => |o: DialogOutput| o),
        PeerProfile: peer_profile(PeerProfileModal, DialogOutput => |o: DialogOutput| o),
        GroupInfo: group_info(GroupInfoModal, DialogOutput => |o: DialogOutput| o),
        Backup: backup(BackupModal, DialogOutput => |o: DialogOutput| o),
        ClearData: clear_data(ClearDataModal, DialogOutput => |o: DialogOutput| o),
        ConfirmDelete: confirm_delete(ConfirmDeleteModal, DialogOutput => |o: DialogOutput| o),
    }
}
