use std::path::PathBuf;

use glyph_core::{AppCommand, DataDirStats, clear_cache, format_bytes, inspect_data_dir};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::{App, Context, IntoElement, ParentElement, Render, Styled, Window, div, prelude::*};
use tokio::sync::mpsc;

use crate::app::dialogs::backup::open_backup_dialog;

pub struct ClearDataDialogView {
    pub data_dir: PathBuf,
    pub stats: DataDirStats,
    pub commands: mpsc::Sender<AppCommand>,
}

impl ClearDataDialogView {
    pub fn new(data_dir: PathBuf, commands: mpsc::Sender<AppCommand>) -> Self {
        let stats = inspect_data_dir(&data_dir);
        Self { data_dir, stats, commands }
    }

    pub fn refresh_stats(&mut self) {
        self.stats = inspect_data_dir(&self.data_dir);
    }
}

impl Render for ClearDataDialogView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let path_str = self.data_dir.display().to_string();
        let cache_bytes = self.stats.cache_bytes();
        let cache_files = self.stats.cache_files();
        let total_size = format_bytes(self.stats.total_bytes);
        let cache_size_str = format_bytes(cache_bytes);
        let db_size_str = format_bytes(self.stats.database_bytes);
        let keys_size_str = format_bytes(self.stats.identity_bytes + self.stats.mls_bytes);

        v_flex()
            .gap_3()
            .w_full()
            // 1. Directory info banner
            .child(
                v_flex()
                    .gap_1_5()
                    .p_3()
                    .rounded(theme.radius)
                    .bg(theme.muted.opacity(0.4))
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                h_flex()
                                    .gap_1_5()
                                    .items_center()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_medium()
                                            .text_color(theme.muted_foreground)
                                            .child("Путь:"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.foreground)
                                            .child(path_str.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(theme.primary)
                                    .child(format!("Всего: {total_size}")),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_4()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(format!("Кэш и медиа: {cache_size_str}")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(format!("База сообщений: {db_size_str}")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(format!("Ключи и сессии: {keys_size_str}")),
                            ),
                    ),
            )
            // 2. Safe action: Clear cache
            .child(
                v_flex()
                    .gap_2()
                    .p_3()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.background)
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_medium()
                                                    .child("Очистить кэш и медиафайлы"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .px_1_5()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(theme.chart_bullish.opacity(0.12))
                                                    .text_color(theme.chart_bullish)
                                                    .font_medium()
                                                    .child("Безопасно"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(format!(
                                                "Удалит загруженные медиавложения и обновления ({cache_size_str}, {cache_files} файлов). История сообщений и ключи сохранятся."
                                            )),
                                    ),
                            )
                            .child(
                                Button::new("btn-do-clear-cache")
                                    .outline()
                                    .small()
                                    .label("Очистить кэш")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let report = clear_cache(&this.data_dir);
                                        let freed_str = format_bytes(report.freed_bytes);
                                        this.refresh_stats();
                                        window.push_notification(
                                            format!(
                                                "Кэш очищен: освобождено {freed_str} ({} файлов)",
                                                report.deleted_files
                                            ),
                                            cx,
                                        );
                                        window.close_dialog(cx);
                                    })),
                            ),
                    ),
            )
            // 3. Destructive action: Full wipe / reset
            .child(
                v_flex()
                    .gap_2_5()
                    .p_3()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.danger.opacity(0.35))
                    .bg(theme.danger.opacity(0.04))
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(theme.danger)
                                    .child("Полная очистка папки (Сброс приложения)"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .px_1_5()
                                    .py_0p5()
                                    .rounded_sm()
                                    .bg(theme.danger.opacity(0.15))
                                    .text_color(theme.danger)
                                    .font_medium()
                                    .child("Необратимо"),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(
                                "Полностью удаляет все файлы в папке appdata/glyph: базу сообщений, ключи шифрования, вложения и настройки. Все контакты и переписка будут стёрты, а Glyph вернётся к состоянию первого запуска.",
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .justify_end()
                            .items_center()
                            .pt_1()
                            .child(
                                Button::new("btn-backup-before-wipe")
                                    .ghost()
                                    .small()
                                    .label("Создать копию…")
                                    .on_click({
                                        let commands = self.commands.clone();
                                        move |_, window, cx| {
                                            open_backup_dialog(window, cx, commands.clone());
                                        }
                                    }),
                            )
                            .child(
                                Button::new("btn-wipe-and-restart")
                                    .danger()
                                    .small()
                                    .icon(IconName::Trash)
                                    .label("Очистить всё и перезапустить")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let data_dir = this.data_dir.clone();
                                        let _ = this.commands.try_send(AppCommand::Shutdown);
                                        schedule_wipe_and_restart(&data_dir, true);
                                        window.close_dialog(cx);
                                        cx.quit();
                                    })),
                            ),
                    ),
            )
    }
}

pub fn open_clear_data_dialog(
    window: &mut Window,
    cx: &mut App,
    commands: mpsc::Sender<AppCommand>,
) {
    let data_dir = glyph_core::data_dir();
    let view = cx.new(|_| ClearDataDialogView::new(data_dir, commands));

    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .child(
                DialogHeader::new()
                    .child(DialogTitle::new().child("Очистка папки данных Glyph"))
                    .child(
                        DialogDescription::new().child(
                            "Управление файлами хранилища в папке appdata/glyph. Вы можете безопасно очистить кэш или выполнить полный сброс.",
                        ),
                    ),
            )
            .child(view.clone())
            .footer(
                DialogFooter::new().child(
                    Button::new("clear-data-cancel")
                        .outline()
                        .label("Закрыть")
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
    });
}

use super::host::DialogOutput;
use super::modal_card::modal_card_wide;
use gpui_kit::{Entity, EventEmitter, FocusHandle};
use gpui_mvi_nav::NavFocusable;

pub struct ClearDataModal {
    pub view: Entity<ClearDataDialogView>,
    pub focus_handle: FocusHandle,
}

impl ClearDataModal {
    pub fn new(commands: mpsc::Sender<AppCommand>, cx: &mut Context<Self>) -> Self {
        let data_dir = glyph_core::data_dir();
        let view = cx.new(|_| ClearDataDialogView::new(data_dir, commands));
        Self {
            view,
            focus_handle: cx.focus_handle(),
        }
    }
}

impl EventEmitter<DialogOutput> for ClearDataModal {}

impl NavFocusable for ClearDataModal {
    fn focus_handle(&self, _cx: &App) -> Option<FocusHandle> {
        Some(self.focus_handle.clone())
    }
}

impl Render for ClearDataModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        modal_card_wide(cx)
            .child(
                DialogHeader::new()
                    .child(DialogTitle::new().child("Очистка папки данных Glyph"))
                    .child(
                        DialogDescription::new().child(
                            "Управление файлами хранилища в папке appdata/glyph. Вы можете безопасно очистить кэш или выполнить полный сброс.",
                        ),
                    ),
            )
            .child(self.view.clone())
            .child(
                DialogFooter::new().child(
                    Button::new("clear-data-cancel")
                        .outline()
                        .label("Закрыть")
                        .on_click(cx.listener(|_this, _, _, cx| {
                            cx.emit(DialogOutput::Close);
                        })),
                ),
            )
    }
}

/// Schedules a background command to purge the data directory and optionally restart Glyph.
///
/// On Windows, open database handles are locked while the process runs.
/// Spawning a detached command ensures that once Glyph exits, the remaining
/// locked files are completely wiped from disk.
pub fn schedule_wipe_and_restart(data_dir: &std::path::Path, restart: bool) {
    let current_exe = std::env::current_exe().ok();
    let path_str = data_dir.to_string_lossy().to_string();

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let script = if restart {
            if let Some(exe) = current_exe {
                let exe_str = exe.to_string_lossy().to_string();
                format!(
                    "Start-Sleep -Milliseconds 600; Remove-Item -LiteralPath '{}' -Recurse -Force -ErrorAction SilentlyContinue; Start-Process '{}'",
                    path_str, exe_str
                )
            } else {
                format!(
                    "Start-Sleep -Milliseconds 600; Remove-Item -LiteralPath '{}' -Recurse -Force -ErrorAction SilentlyContinue",
                    path_str
                )
            }
        } else {
            format!(
                "Start-Sleep -Milliseconds 600; Remove-Item -LiteralPath '{}' -Recurse -Force -ErrorAction SilentlyContinue",
                path_str
            )
        };

        let _ = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }

    #[cfg(not(target_os = "windows"))]
    {
        let script = if restart {
            if let Some(exe) = current_exe {
                let exe_str = exe.to_string_lossy().to_string();
                format!("sleep 0.6; rm -rf '{}'; '{}' &", path_str, exe_str)
            } else {
                format!("sleep 0.6; rm -rf '{}'", path_str)
            }
        } else {
            format!("sleep 0.6; rm -rf '{}'", path_str)
        };

        let _ = std::process::Command::new("sh").args(["-c", &script]).spawn();
    }
}
