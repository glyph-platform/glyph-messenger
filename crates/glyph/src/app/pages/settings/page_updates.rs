use glyph_ui::IconName;
use glyph_ui::button::Button;
use glyph_ui::setting::{SettingField, SettingGroup, SettingItem, SettingPage};
use glyph_ui::{StyledExt, h_flex};
use gpui::{App, ParentElement, Styled, div};

use crate::app::pages::settings::updater_field::render_updater_field;
use crate::prefs::Preferences;
use crate::updater;

pub fn updates_page(_cx: &App) -> SettingPage {
    SettingPage::new("Обновления")
        .icon(IconName::RotateCw)
        .description("Проверка и установка обновлений Glyph из GitHub.")
        .group(
            SettingGroup::new().title("Версия и обновления").item(
                SettingItem::new(
                    "Текущая версия",
                    SettingField::render(|_, _, _cx| {
                        let cur_ver = updater::current_version();
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().text_sm().font_medium().child(cur_ver.display()))
                            .child(
                                Button::new("btn-open-repo")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Github)
                                    .tooltip("Репозиторий релизов на GitHub")
                                    .on_click(|_, _, _| {
                                        let _ = open::that(updater::REPO_URL);
                                    }),
                            )
                    }),
                )
                .description("Официальный репозиторий: glyph-messenger/glyph-release")
                .keywords(["version", "версия", "релиз", "github"]),
            ),
        )
        .group(
            SettingGroup::new()
                .title("Состояние обновления")
                .description("Проверка наличия новых сборок и автоматическая установка.")
                .item(SettingItem::render(|_, _, cx| render_updater_field(cx)).keywords([
                    "update",
                    "обновление",
                    "проверка",
                ])),
        )
        .group(
            SettingGroup::new()
                .title("Параметры проверки")
                .item(
                    SettingItem::new(
                        "Автопроверка при запуске",
                        SettingField::switch(
                            |cx| Preferences::global(cx).check_updates_on_startup,
                            |value, cx| {
                                Preferences::update(cx, |prefs| {
                                    prefs.check_updates_on_startup = value;
                                });
                            },
                        )
                        .default_value(true),
                    )
                    .description("Автоматически проверять наличие обновлений при старте Glyph.")
                    .keywords(["auto", "startup", "автопроверка", "запуск"]),
                )
                .item(
                    SettingItem::new(
                        "Предварительные версии",
                        SettingField::switch(
                            |cx| Preferences::global(cx).include_prereleases,
                            |value, cx| {
                                Preferences::update(cx, |prefs| {
                                    prefs.include_prereleases = value;
                                });
                            },
                        )
                        .default_value(true),
                    )
                    .description("Учитывать сборки предварительного тестирования (pre-release).")
                    .keywords(["prerelease", "pre", "бета", "тест"]),
                ),
        )
}
