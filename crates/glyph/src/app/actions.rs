use gpui::{App, KeyBinding, actions};
#[allow(unused_imports)]
pub use gpui_transit::{DismissOverlay, NavigateBack, NavigateForward, NavigateHome};

actions!(
    glyph,
    [
        Quit,
        NewContact,
        CopyTicket,
        OpenProfile,
        OpenSettings,
        CloseSettings,
        OpenFfmpegFilters,
        AttachFile,
        StartCall,
        NewGroup,
        FocusSearch,
        FindInConversation,
        CloseMessageSearch,
        ToggleSidebar
    ]
);

#[derive(Clone)]
pub struct SessionCommands(pub tokio::sync::mpsc::Sender<glyph_core::AppCommand>);

impl gpui::Global for SessionCommands {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Show,
    Quit,
}

pub fn register_keybindings(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-q", Quit, None),
        KeyBinding::new("ctrl-n", NewContact, None),
        KeyBinding::new("ctrl-f", FocusSearch, None),
        KeyBinding::new("ctrl-shift-f", FindInConversation, None),
        KeyBinding::new("ctrl-b", ToggleSidebar, None),
        KeyBinding::new("alt-left", NavigateBack, None),
        KeyBinding::new("alt-right", NavigateForward, None),
        KeyBinding::new("ctrl-shift-c", CopyTicket, None),
        KeyBinding::new("ctrl-comma", OpenSettings, None),
        KeyBinding::new("escape", DismissOverlay, None),
        KeyBinding::new("ctrl-shift-p", OpenProfile, None),
        KeyBinding::new("ctrl-u", AttachFile, None),
        KeyBinding::new("ctrl-shift-e", StartCall, None),
        KeyBinding::new("ctrl-g", NewGroup, None),
        KeyBinding::new("escape", CloseMessageSearch, Some("GlyphMessageSearch")),
        KeyBinding::new("escape", CloseMessageSearch, Some("GlyphMessageSearch > Input")),
    ]);
    cx.on_action(|_: &Quit, cx| {
        if cx.has_global::<SessionCommands>() {
            let _ = cx.global::<SessionCommands>().0.try_send(glyph_core::AppCommand::Shutdown);
        }
        cx.quit();
    });
}
