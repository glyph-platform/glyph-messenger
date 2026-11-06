use gpui::{App, AppContext, Window};
use lawn_ui::WindowExt;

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
