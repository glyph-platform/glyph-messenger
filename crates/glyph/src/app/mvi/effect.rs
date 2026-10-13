use std::ops::Range;

use glyph_core::{AppCommand, CallPhase, ChatId, EndpointId};
use gpui_kit::SharedString;

/// Dialog variants that can be opened as side effects.
#[derive(Debug, Clone)]
pub enum DialogKind {
    AddContact,
    NewGroup,
    Profile,
    PeerProfile(EndpointId),
    GroupInfo(ChatId),
    ClearData,
    Backup,
    ConfirmDeleteChat {
        chat_id: ChatId,
        title: String,
        is_group: bool,
    },
}

/// Declarative side effects returned by the reducer.
///
/// Effects represent asynchronous operations, I/O, OS interactions, or GPUI window manipulations
/// that should be performed in response to an intent without polluting the pure state reducer.
pub enum Effect {
    // --- Commands to glyph-core ---
    SendCommand(AppCommand),

    // --- System & Window Notifications ---
    PushNotification(SharedString),
    WriteClipboard(String),
    RestoreWindow,
    QuitApp,

    // --- Dialogs ---
    OpenDialog(DialogKind),
    CloseDialog,

    // --- Inputs & Focus ---
    FocusSearch,
    SyncComposerPlaceholder(&'static str),
    ClearComposer,

    // --- Scroller Management ---
    ResetMessageScroller(usize),
    AppendMessageScroller(usize),
    RemeasureMessageScroller(Range<usize>),
    ScrollMessagesToEnd,

    // --- File Dialog ---
    PickMediaFileDialog,

    // --- Call Window ---
    OpenCallWindow,
    FocusCallWindow,
    CloseCallWindow,
    UpdateCallPhase(CallPhase),

    // --- Audio & Settings ---
    EnsureAudioDevicesLoaded,
    StopAudioTests,
    UpdateSidebarWidthPref(f32),
}
