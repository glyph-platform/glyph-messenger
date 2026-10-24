use glyph_core::AppCommand;
use lawn_ui::IconName;
use lawn_ui::setting::{SettingGroup, SettingItem, SettingPage};
use tokio::sync::mpsc;

use crate::app::features::settings::ffmpeg_panel::render_ffmpeg_full_settings_panel;

pub fn ffmpeg_page(commands: mpsc::Sender<AppCommand>) -> SettingPage {
    SettingPage::new("Фильтры FFmpeg")
        .icon(IconName::SlidersHorizontal)
        .description("Цепочка обработки звука FFmpeg, порядок звеньев и эталонная калибровка.")
        .group(
            SettingGroup::new()
                .title("Управление цепочкой фильтрации")
                .description("Интерактивная настройка порядка фильтров, параметров и эталона.")
                .item(
                    SettingItem::render({
                        let commands = commands.clone();
                        move |_, window, cx| {
                            render_ffmpeg_full_settings_panel(commands.clone(), window, cx)
                        }
                    })
                    .keywords([
                        "фильтры",
                        "ffmpeg",
                        "шумоподавление",
                        "компрессор",
                        "лимитер",
                        "эталон",
                        "afftdn",
                        "highpass",
                        "filters",
                    ]),
                ),
        )
}
