use std::path::PathBuf;

use glyph_core::{AppEvent, CallPhase, ChatId, EndpointId};
use gpui::Pixels;

use crate::app::actions::TrayAction;
use crate::app::features::chat_list::SidebarTab;
use crate::app::routes::AppPage;
use crate::app::status::UserStatus;

/// All user intentions and external stimuli that can drive state transitions in Glyph.
#[derive(Debug, Clone)]
#[allow(dead_code, clippy::large_enum_variant)]
pub enum Intent {
    // --- Navigation ---
    NavigateBack,
    NavigateForward,
    SwitchPage(AppPage),
    OpenSettings,
    CloseSettings,
    ToggleSettings,
    OpenSettingsPage(usize),
    OpenFfmpegFilters,
    CloseActiveOverlayOrPage,

    // --- Sidebar & Layout ---
    SetSidebarTab(SidebarTab),
    ToggleSidebar,
    SetSidebarWidth(Pixels),

    // --- Chat & Messaging ---
    SelectChat(ChatId),
    SendMessage { text: String },
    PickMedia,
    MediaPicked(PathBuf),
    ClearPendingAttachment,
    StartChatWithContact(EndpointId),
    StartSecretChatWithContact(EndpointId),
    ConfirmDeleteChat(ChatId),
    DeleteChat(ChatId),
    DeleteContact(EndpointId),

    // --- User & Status ---
    SetUserStatus(UserStatus),
    CycleStatus,
    CopyTicket,

    // --- Calls ---
    StartCall { video: bool },
    CallContact { peer: glyph_core::EndpointId, video: bool },
    AcceptCall,
    RejectCall,
    FocusCallWindow,
    HangupCall,
    SetScreenShare { enabled: bool },
    HandleCallPhase(CallPhase),

    // --- Media & Config ---
    UpdateMediaConfig(glyph_protocol::MediaConfig),

    // --- Dialogs & Overlays ---
    OpenAddContact,
    OpenNewGroup,
    OpenProfile,
    OpenPeerProfile(EndpointId),
    OpenGroupInfo(ChatId),
    OpenClearData,
    OpenBackup,
    FocusSearch,

    // --- External & System ---
    CoreEvent(AppEvent),
    TrayAction(TrayAction),
}
