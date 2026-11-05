use super::model::FileEntry;
use gpui::{App, AppContext, ParentElement, Styled, Window, div};
use lawn_ui::{ActiveTheme, Button, IconName, WindowExt, h_flex, v_flex};

pub(super) fn open_file_details(file: FileEntry, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, cx| {
        let save = file.clone();
        let source =
            file.source.clone().unwrap_or_else(|| "Локальный файл; беседа ещё не загружена".into());
        let size = file
            .size
            .map(crate::app::features::chat_room::message_item::format_size)
            .unwrap_or_else(|| "Размер не указан".into());
        dialog.title(file.name.clone()).child(
            v_flex()
                .gap_4()
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("{size} · На этом устройстве")),
                )
                .child(v_flex().gap_1().child("Источник").child(div().text_sm().child(source)))
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("file-detail-close")
                                .outline()
                                .label("Закрыть")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("file-detail-save")
                                .primary()
                                .icon(IconName::Download)
                                .label("Сохранить как…")
                                .on_click(move |_, window, cx| {
                                    save_file(save.name.clone(), save.path.clone(), window, cx)
                                }),
                        ),
                ),
        )
    });
}

pub(crate) fn save_file(name: String, path: std::path::PathBuf, window: &mut Window, cx: &mut App) {
    // The system dialog owns overwrite confirmation. Copying stays off the UI thread.
    window.spawn(cx, async move |cx| {
        let result = cx.background_spawn(async move {
            let name = std::path::Path::new(&name).file_name().unwrap_or_default().to_string_lossy();
            let destination = rfd::FileDialog::new().set_file_name(name).save_file()?;
            if destination == path || std::fs::canonicalize(&path).ok().is_some_and(|source| std::fs::canonicalize(&destination).ok().as_ref() == Some(&source)) { return Some(Ok(())); }
            Some(std::fs::copy(&path, destination).map(|_| ()))
        }).await;
        if let Some(result) = result {
            let _ = cx.update(|window, cx| match result {
                Ok(()) => window.push_notification("Файл сохранён", cx),
                Err(error) => { tracing::warn!(%error, "save file copy"); window.push_notification("Не удалось сохранить файл. Проверьте доступ к папке и повторите попытку.", cx); }
            });
        }
    }).detach();
}
