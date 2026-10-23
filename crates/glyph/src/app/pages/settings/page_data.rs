use glyph_core::AppCommand;
use glyph_ui::IconName;
use glyph_ui::button::Button;
use glyph_ui::setting::{SettingField, SettingGroup, SettingItem, SettingPage};
use glyph_ui::{ActiveTheme, WindowExt, h_flex};
use gpui::{App, ClipboardItem, ParentElement, Styled, div};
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
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(path.clone()),
                                )
                                .child(
                                    Button::new("copy-data-dir")
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Copy)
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
                                        .tooltip("Открыть папку в проводнике")
                                        .on_click(move |_, window, cx| {
                                            let _ = open::that(&path_for_open);
                                            window.push_notification("Папка открыта", cx);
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
                                .label("Очистить кэш…")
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
                                    .primary()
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
