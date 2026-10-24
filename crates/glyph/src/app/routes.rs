use glyph_core::{ChatId, EndpointId};
use gpui_transit::NavRoute;

/// Top-level app section / page navigation route.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, NavRoute)]
pub enum AppPage {
    #[default]
    Chats,
    Network,
    Vault,
    Calls,
    Settings,
}

impl AppPage {
    #[allow(dead_code)]
    pub fn title(&self) -> &'static str {
        match self {
            Self::Chats => "Чаты",
            Self::Network => "P2P Сеть",
            Self::Vault => "Медиатека",
            Self::Calls => "Звонки",
            Self::Settings => "Настройки",
        }
    }
}

#[allow(dead_code)]
pub type AppSectionRoute = AppPage;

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
