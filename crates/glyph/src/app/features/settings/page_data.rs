use glyph_core::AppCommand;
use gpui::{
    App, ClipboardItem, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div,
    rems,
};
use lawn_ui::IconName;
use lawn_ui::button::Button;
use lawn_ui::setting::{SettingField, SettingGroup, SettingItem, SettingPage};
use lawn_ui::{ActiveTheme, WindowExt, h_flex};
use tokio::sync::mpsc;

use crate::app::dialogs::backup::{do_restore, open_backup_dialog};
use crate::app::dialogs::clear_data::open_clear_data_dialog;

pub fn data_page(commands: mpsc::Sender<AppCommand>, _cx: &App) -> SettingPage {
    SettingPage::new("Данные")
        .icon(IconName::Folder)
        .description("Локальные файлы хранилища и резервное копирование.")
        .group(
            SettingGroup::new()
                .title("Хранилище")
                .item(
                    SettingItem::new(
                        "Папка данных",
                        SettingField::render(|_, _, cx| {
                            let path = glyph_core::data_dir().display().to_string();
                            let path_for_open = path.clone();
                            let path_for_tooltip = path.clone();
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .gap_2()
                                .items_center()
                                .child(
                                    div()
                                        .id("settings-data-directory-path")
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_base()
                                        .text_color(cx.theme().muted_foreground)
                                        .tooltip(move |window, cx| {
                                            lawn_ui::Tooltip::new(path_for_tooltip.clone())
                                                .max_w(rems(520. / 14.))
                                                .h_auto()
                                                .py_2()
                                                .build(window, cx)
                                        })
                                        .child(path.clone()),
                                )
                                .child(
                                    Button::new("copy-data-dir")
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Copy)
                                        .accessibility_label("Скопировать путь к папке данных")
                                        .tooltip("Скопировать путь")
                                        .on_click(move |_, window, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                path.clone(),
                                            ));
                                            window.push_notification("Путь скопирован", cx);
                                        }),
                                )
                                .child(
                                    Button::new("open-data-dir")
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Folder)
                                        .accessibility_label("Открыть папку данных в проводнике")
                                        .tooltip("Открыть папку в проводнике")
                                        .on_click(move |_, window, cx| {
                                            match open::that(&path_for_open) {
                                                Ok(()) => window.push_notification("Папка открыта", cx),
                                                Err(error) => {
                                                    tracing::warn!(%error, "failed to open data directory");
                                                    window.push_notification(
                                                        "Не удалось открыть папку. Скопируйте путь и откройте его в проводнике.",
                                                        cx,
                                                    );
                                                }
                                            }
                                        }),
                                )
                        }),
                    )
                    .description(
                        "Здесь хранятся ключи идентификации, история чатов, медиа и настройки.",
                    )
                    .keywords([
                        "папка",
                        "путь",
                        "директория",
                        "хранилище",
                        "folder",
                        "path",
                        "appdata",
                    ]),
                )
                .item(
                    SettingItem::new(
                        "Очистить кэш",
                        SettingField::render(|_, _, _| {
                            Button::new("btn-quick-clear-cache")
                                .outline()
                                .label("Очистить кэш")
                                .on_click(|_, window, cx| {
                                    let dir = glyph_core::data_dir();
                                    let report = glyph_core::clear_cache(&dir);
                                    let freed_str = glyph_core::format_bytes(report.freed_bytes);
                                    window.push_notification(
                                        format!(
                                            "Кэш очищен: освобождено {freed_str} ({} файлов)",
                                            report.deleted_files
                                        ),
                                        cx,
                                    );
                                })
                        }),
                    )
                    .description(
                        "Удаляет загруженные медиавложения и обновления. Ваши переписки, контакты и аккаунт сохраняются.",
                    )
                    .keywords([
                        "кэш",
                        "очистка",
                        "медиа",
                        "память",
                        "вложения",
                        "cache",
                        "clean",
                        "clear",
                    ]),
                )
                .item(
                    SettingItem::new(
                        "Очистить папку данных",
                        SettingField::render({
                            let commands = commands.clone();
                            move |_, _, _| {
                                let commands = commands.clone();
                                Button::new("btn-open-clear-data-dialog")
                                    .danger()
                                    .label("Очистить данные…")
                                    .icon(IconName::Trash)
                                    .on_click(move |_, window, cx| {
                                        open_clear_data_dialog(window, cx, commands.clone());
                                    })
                            }
                        }),
                    )
                    .description(
                        "Очистка папки appdata/glyph или полный сброс аккаунта, истории сообщений и настроек.",
                    )
                    .keywords([
                        "очистка",
                        "сброс",
                        "удалить",
                        "данные",
                        "appdata",
                        "glyph",
                        "reset",
                        "clear",
                        "wipe",
                    ]),
                ),
        )
        .group(
            SettingGroup::new()
                .title("Резервное копирование")
                .item(
                    SettingItem::new(
                        "Экспорт копии",
                        SettingField::render({
                            let commands = commands.clone();
                            move |_, _, _| {
                                let commands = commands.clone();
                                Button::new("backup-settings")
                                    .outline()
                                    .label("Создать копию…")
                                    .on_click(move |_, window, cx| {
                                        open_backup_dialog(window, cx, commands.clone());
                                    })
                            }
                        }),
                    )
                    .description(
                        "Сохраните профиль, историю чатов или настройки оформления в JSON.",
                    )
                    .keywords([
                        "бекап",
                        "экспорт",
                        "копия",
                        "сохранить",
                        "json",
                        "backup",
                    ]),
                )
                .item(
                    SettingItem::new(
                        "Импорт копии",
                        SettingField::render({
                            let commands = commands.clone();
                            move |_, _, _| {
                                let commands = commands.clone();
                                Button::new("restore-settings")
                                    .label("Восстановить…")
                                    .on_click(move |_, window, cx| {
                                        do_restore(window, cx, commands.clone());
                                    })
                            }
                        }),
                    )
                    .description(
                        "Восстановите профиль, чаты или настройки из резервной копии.",
                    )
                    .keywords([
                        "восстановление",
                        "импорт",
                        "копия",
                        "restore",
                        "backup",
                    ]),
                ),
        )
}
