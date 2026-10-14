use glyph_core::{ChatId, EndpointId};

/// Route configuration for the central conversation panel (`SlotNavigator`).
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct ChatRoomRoute(pub ChatId);

/// Route configuration for the right-hand inspector panel (`StackNavigator`).
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum InspectorRoute {
    PeerProfile(EndpointId),
    GroupInfo(ChatId),
    SharedMedia(ChatId),
}

/// Route configuration for modal dialog overlays (`OverlayNavigator`).
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum DialogRoute {
    AddContact,
    NewGroup,
    UserProfile,
    PeerProfile(EndpointId),
    GroupInfo(ChatId),
    Backup,
    ClearData,
    ConfirmDeleteChat {
        chat_id: ChatId,
        title: String,
        is_group: bool,
    },
}
