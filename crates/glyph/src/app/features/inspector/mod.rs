pub mod app_ext;
mod file_actions;
pub mod group_info;
pub mod peer_profile;
pub mod shared_media;

use glyph_core::{ChatId, EndpointId};
use gpui_transit::define_route_host;

pub use group_info::GroupInfoView;
pub use peer_profile::PeerProfileView;
pub use shared_media::SharedMediaView;

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub enum InspectorOutput {
    OpenPeerProfile(EndpointId),
    OpenGroupInfo(ChatId),
    OpenSharedMedia(ChatId),
    StartDirectChat(EndpointId),
    StartSecretChat(EndpointId),
    DeleteContact(EndpointId),
    Close,
}

define_route_host! {
    pub enum InspectorHost, InspectorOutput {
        PeerProfile: peer_profile(PeerProfileView, InspectorOutput => |o| o),
        GroupInfo: group_info(GroupInfoView, InspectorOutput => |o| o),
        SharedMedia: shared_media(SharedMediaView, InspectorOutput => |o| o),
    }
}

impl InspectorHost {
    pub fn title(&self) -> &'static str {
        match self {
            Self::PeerProfile { .. } => "Информация о контакте",
            Self::GroupInfo { .. } => "Информация о группе",
            Self::SharedMedia { .. } => "Совместный просмотр",
        }
    }
}
