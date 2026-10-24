use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use glyph_core::{
    ChatId, ChatRecord, ContactRecord, EndpointId, MessageRecord, Profile, SyncState,
};
use gpui::{Pixels, SharedString, px};

use crate::app::features::chat_list::SidebarTab;
use crate::app::routes::AppPage;
use crate::app::status::UserStatus;

/// Pure application model holding all domain and UI presentation state.
///
/// In the MVI architecture, this is the single source of truth for the entire application.
/// It contains no GPUI window, context, or I/O handles, making it fully deterministic and testable.
#[derive(Debug, Clone)]
pub struct AppState {
    // --- Navigation ---
    pub current_page: AppPage,
    pub previous_page: Option<AppPage>,
    pub sidebar_tab: SidebarTab,
    pub navigation_history: Vec<ChatId>,
    pub navigation_index: usize,
    pub settings_selected_page: usize,
    pub settings_nav_token: usize,

    // --- Identity & User ---
    pub ticket: String,
    pub display_name: String,
    pub endpoint_short: String,
    pub endpoint_id: Option<EndpointId>,
    pub profile: Profile,
    pub user_status: UserStatus,

    // --- Domain Entities ---
    pub chats: Vec<ChatRecord>,
    pub contacts: Vec<ContactRecord>,
    pub messages: Vec<MessageRecord>,
    pub active: Option<ChatId>,

    // --- Presence & Realtime ---
    pub online: HashSet<EndpointId>,
    pub typing: Option<String>,
    pub status: SharedString,
    pub sync_status: SyncState,

    // --- Media & Storage ---
    pub data_dir: PathBuf,
    pub media: HashMap<[u8; 32], PathBuf>,
    pub pending_attachment: Option<PathBuf>,

    // --- Layout ---
    pub sidebar_width: Pixels,
    pub sidebar_collapsed: bool,

    // --- Calls ---
    pub call: glyph_core::CallPhase,
    pub shared_media_session: glyph_core::SharedMediaPhase,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            current_page: AppPage::Chats,
            previous_page: None,
            sidebar_tab: SidebarTab::Chats,
            navigation_history: Vec::new(),
            navigation_index: 0,
            settings_selected_page: 0,
            settings_nav_token: 0,
            ticket: String::new(),
            display_name: "anon".into(),
            endpoint_short: String::new(),
            endpoint_id: None,
            profile: Profile::default(),
            user_status: UserStatus::Online,
            chats: Vec::new(),
            contacts: Vec::new(),
            messages: Vec::new(),
            active: None,
            online: HashSet::new(),
            typing: None,
            status: "Подключение…".into(),
            sync_status: SyncState::Offline,
            data_dir: PathBuf::new(),
            media: HashMap::new(),
            pending_attachment: None,
            sidebar_width: px(300.),
            sidebar_collapsed: false,
            call: glyph_core::CallPhase::Idle,
            shared_media_session: glyph_core::SharedMediaPhase::Idle,
        }
    }
}

impl AppState {
    /// Returns filtered chats according to search query.
    #[allow(dead_code)]
    pub fn filtered_chats(&self, query: &str) -> Vec<ChatRecord> {
        let q = query.trim().to_lowercase();
        self.chats
            .iter()
            .filter(|c| q.is_empty() || c.title.to_lowercase().contains(&q))
            .cloned()
            .collect()
    }

    /// Returns filtered contacts according to search query.
    #[allow(dead_code)]
    pub fn filtered_contacts(&self, query: &str) -> Vec<ContactRecord> {
        let q = query.trim().to_lowercase();
        self.contacts
            .iter()
            .filter(|c| {
                q.is_empty()
                    || c.display_name.to_lowercase().contains(&q)
                    || c.status.to_lowercase().contains(&q)
                    || c.bio.to_lowercase().contains(&q)
                    || c.endpoint_id.fmt_short().to_lowercase().contains(&q)
            })
            .cloned()
            .collect()
    }

    /// Returns reference to currently active chat record if any.
    pub fn active_chat(&self) -> Option<&ChatRecord> {
        let id = self.active?;
        self.chats.iter().find(|c| c.id == id)
    }

    /// Whether back navigation is currently available.
    pub fn can_navigate_back(&self) -> bool {
        self.current_page != AppPage::Chats || self.navigation_index > 0
    }

    /// Whether forward navigation is currently available.
    pub fn can_navigate_forward(&self) -> bool {
        self.current_page == AppPage::Chats
            && self.navigation_index + 1 < self.navigation_history.len()
    }

    /// Resolves peer display name, short ID, and avatar path if available.
    pub fn resolve_peer_info(&self, peer: EndpointId) -> (String, String, Option<PathBuf>) {
        let contact = self.contacts.iter().find(|c| c.endpoint_id == peer);
        let name = contact.map(|c| c.display_name.clone()).unwrap_or_else(|| peer.fmt_short());
        let short = peer.fmt_short();
        let avatar =
            contact.and_then(|c| c.avatar_hash.and_then(|hash| self.media.get(&hash.0).cloned()));
        (name, short, avatar)
    }
}
