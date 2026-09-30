use gpui_kit::component::{Placement, WindowExt};
use gpui_kit::{Context, ParentElement, Styled, Window, div, prelude::*, px};

use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let commands = self.commands.clone();
        crate::prefs::ensure_audio_devices_loaded(window, cx);
        window.open_sheet_at(Placement::Right, cx, move |sheet, _, cx| {
            sheet
                .title("Настройки")
                .size(px(540.))
                .on_close(|_, _, cx| {
                    crate::prefs::stop_all_audio_tests(cx);
                })
                .child(
                    div()
                        .id("settings-root")
                        .size_full()
                        .flex_1()
                        .child(crate::prefs::settings_ui(commands.clone(), cx)),
                )
        });
    }
}
