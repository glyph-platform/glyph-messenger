pub mod calls;
pub mod network;
pub mod settings;
pub mod vault;

use gpui_transit::NavRoute;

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
