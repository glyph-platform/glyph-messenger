use glyph_core::AppCommand;
use gpui::{
    App, Context, EventEmitter, FocusHandle, IntoElement, ParentElement, Render, Styled, Window,
    div, prelude::*, rems,
};
use gpui_transit::NavFocusable;
use lawn_ui::button::Button;
use lawn_ui::checkbox::Checkbox;
use lawn_ui::dialog::Dialog;
use lawn_ui::{ActiveTheme, IconName, StyledExt, h_flex, v_flex};
use tokio::sync::mpsc;

use super::host::DialogOutput;

pub struct ClearDataModal {
    commands: mpsc::Sender<AppCommand>,
    acknowledged: bool,
    focus_handle: FocusHandle,
}

impl ClearDataModal {
    pub fn new(commands: mpsc::Sender<AppCommand>, cx: &mut Context<Self>) -> Self {
        Self { commands, acknowledged: false, focus_handle: cx.focus_handle() }
    }

    fn close(&mut self, _: &gpui::ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(DialogOutput::Close);
    }

    fn reset(&mut self, _: &gpui::ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.acknowledged {
            let _ = self.commands.try_send(AppCommand::Shutdown);
            schedule_wipe_and_restart(&glyph_core::data_dir(), true);
            cx.quit();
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let body = v_flex()
            .w_full().gap_8()
            .child(v_flex().gap_4().p_5().min_h(rems(156. / 14.)).rounded_lg()
                    .bg(theme.danger.opacity(0.08)).text_color(theme.danger)
                    .child(div().font_semibold().child("Будут удалены"))
                    .child(div().text_sm().child("• Локальный профиль и ключи идентичности\n• История переписок и загруженные файлы\n• Контакты и настройки приложения")))
            .child(div().text_sm().text_color(theme.muted_foreground)
                .child("У собеседников их данные сохранятся.\nДля возврата к этому профилю потребуется резервная копия."))
            .child(Checkbox::new("reset-acknowledgement")
                .label("У меня есть копия или я понимаю последствия сброса")
                .checked(self.acknowledged)
                .on_change(cx.listener(|this, checked, _, cx| {
                    this.acknowledged = *checked;
                    cx.notify();
                })));
        Dialog::new()
            .w(rems(620. / 14.))
            .h(rems(584. / 14.))
            .max_w(window.viewport_size().width - window.rem_size() * 2.)
            .max_h(window.viewport_size().height - window.rem_size() * 2.)
            .p(rems(28. / 14.))
            .rounded_xl()
            .gap_8()
            .child(
                h_flex()
                    .items_start()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(rems(24. / 14.))
                                    .font_semibold()
                                    .child("Сбросить данные Glyph?"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .child("Действие затронет только это устройство."),
                            ),
                    )
                    .child(
                        Button::new("reset-close")
                            .outline()
                            .icon(IconName::Close)
                            .accessibility_label("Закрыть")
                            .on_click(cx.listener(Self::close)),
                    ),
            )
            .child(
                div()
                    .track_focus(&self.focus_handle)
                    .id("reset-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .justify_end()
                    .gap_4()
                    .pt_8()
                    .pb_4()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        Button::new("reset-cancel")
                            .outline()
                            .large()
                            .w(rems(143. / 14.))
                            .label("Отмена")
                            .on_click(cx.listener(Self::close)),
                    )
                    .child(
                        Button::new("reset-confirm")
                            .danger()
                            .large()
                            .w(rems(197. / 14.))
                            .icon(IconName::Trash)
                            .label("Сбросить данные")
                            .disabled(!self.acknowledged)
                            .on_click(cx.listener(Self::reset)),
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
