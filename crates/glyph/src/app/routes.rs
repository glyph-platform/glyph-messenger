use glyph_core::{ChatId, EndpointId};
use gpui_transit::NavRoute;

#[allow(unused_imports)]
pub use crate::app::pages::AppPage as AppSectionRoute;

/// Route configuration for the central conversation panel (`SlotNavigator`).
#[derive(Clone, PartialEq, Eq, Hash, Debug, NavRoute)]
pub struct ChatRoomRoute(pub ChatId);

/// Route configuration for the right-hand inspector panel (`StackNavigator`).
#[derive(Clone, PartialEq, Eq, Hash, Debug, NavRoute)]
pub enum InspectorRoute {
    PeerProfile(EndpointId),
    GroupInfo(ChatId),
    SharedMedia(ChatId),
}

/// Route configuration for modal dialog overlays (`OverlayNavigator`).
#[derive(Clone, PartialEq, Eq, Hash, Debug, NavRoute)]
pub enum DialogRoute {
    AddContact,
    NewGroup,
    UserProfile,
    PeerProfile(EndpointId),
    GroupInfo(ChatId),
    Backup,
    ClearData,
}
