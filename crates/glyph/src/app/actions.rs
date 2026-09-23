use gpui_kit::{actions, App, KeyBinding};

actions!(
    glyph,
    [Quit, NewContact, CopyTicket, OpenProfile, OpenSettings, AttachFile, StartCall, NewGroup]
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
        KeyBinding::new("ctrl-shift-c", CopyTicket, None),
        KeyBinding::new("ctrl-comma", OpenProfile, None),
        KeyBinding::new("ctrl-shift-comma", OpenSettings, None),
        KeyBinding::new("ctrl-u", AttachFile, None),
        KeyBinding::new("ctrl-shift-e", StartCall, None),
        KeyBinding::new("ctrl-g", NewGroup, None),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());
}
