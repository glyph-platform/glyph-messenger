use glyph_core::AppCommand;
use gpui::{App, Window};
use lawn_ui::ActiveTheme;
use lawn_ui::setting::{SelectIndex, Settings};
use tokio::sync::mpsc;

use crate::app::features::settings::page_appearance::appearance_page;
use crate::app::features::settings::page_audio::audio_page;
use crate::app::features::settings::page_data::data_page;
use crate::app::features::settings::page_ffmpeg::ffmpeg_page;
use crate::app::features::settings::page_server::server_page;
use crate::app::features::settings::page_updates::updates_page;

/// Builds the interactive Settings page navigation tree for Glyph.
pub fn settings_ui<F>(
    commands: mpsc::Sender<AppCommand>,
    selected_page: usize,
    _nav_token: usize,
    on_select_page: F,
    on_reset: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Settings
where
    F: Fn(usize, &mut Window, &mut App) + 'static,
{
    Settings::new("glyph-settings")
        .sidebar_width(cx.theme().font_size * (240. / 14.))
        .default_selected_index(SelectIndex { page_ix: selected_page, group_ix: None })
        .on_select_page(on_select_page)
        .page(appearance_page(cx))
        .page(audio_page(commands.clone(), cx))
        .page(ffmpeg_page(commands.clone()))
        .page(server_page(cx))
        .page(data_page(commands, on_reset))
        .page(updates_page(cx))
}
