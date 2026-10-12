use gpui_kit::{App, KeyBinding, actions};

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
        CloseFfmpegFilters,
        AttachFile,
        StartCall,
        NewGroup,
        FocusSearch,
        ToggleSidebar,
        NavigateBack,
        NavigateForward
    ]
);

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
        KeyBinding::new("ctrl-b", ToggleSidebar, None),
        KeyBinding::new("alt-left", NavigateBack, None),
        KeyBinding::new("alt-right", NavigateForward, None),
        KeyBinding::new("ctrl-shift-c", CopyTicket, None),
        KeyBinding::new("ctrl-comma", OpenSettings, None),
        KeyBinding::new("escape", CloseSettings, None),
        KeyBinding::new("ctrl-shift-p", OpenProfile, None),
        KeyBinding::new("ctrl-u", AttachFile, None),
        KeyBinding::new("ctrl-shift-e", StartCall, None),
        KeyBinding::new("ctrl-g", NewGroup, None),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());
}
