use gpui::{AnyElement, App, IntoElement, ParentElement, Styled, div, prelude::*, rems};
use lawn_ui::IconName;
use lawn_ui::button::Button;
use lawn_ui::{ActiveTheme, StyledExt, h_flex, v_flex};

use crate::updater::{self, UpdateStatus, UpdaterState};

pub(crate) fn render_updater_field(cx: &App) -> AnyElement {
    let state = UpdaterState::global(cx).clone();
    let theme = cx.theme();

    match state.status {
        UpdateStatus::Idle => h_flex()
            .gap_2()
            .items_center()
            .flex_wrap()
            .child(
                Button::new("btn-check-updates")
                    .outline()
                    .icon(IconName::RotateCw)
                    .label("Проверить сейчас")
                    .on_click(|_, window, cx| {
                        updater::trigger_check(window, cx);
                    }),
            )
            .into_any_element(),
        UpdateStatus::Checking => h_flex()
            .gap_2()
            .items_center()
            .flex_wrap()
            .child(
                div()
                    .text_base()
                    .text_color(theme.muted_foreground)
                    .child("Проверка обновлений на GitHub…"),
            )
            .into_any_element(),
        UpdateStatus::UpToDate { ref latest_version, checked_at, .. } => {
            let checked_str = if checked_at > 0 { "только что" } else { "" };
            v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .flex_wrap()
                        .child(div().size(rems(8. / 14.)).rounded_full().bg(theme.success))
                        .child(div().text_base().font_medium().text_color(theme.success).child(
                            format!("У вас установлена последняя версия ({latest_version})"),
                        )),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .flex_wrap()
                        .child(
                            div()
                                .text_size(gpui::rems(12. / 14.))
                                .text_color(theme.muted_foreground)
                                .child(format!("Проверено: {checked_str}")),
                        )
                        .child(
                            Button::new("btn-recheck-updates")
                                .ghost()
                                .xsmall()
                                .icon(IconName::RotateCw)
                                .tooltip("Проверить снова")
                                .on_click(|_, window, cx| {
                                    updater::trigger_check(window, cx);
                                }),
                        ),
                )
                .into_any_element()
        }
        UpdateStatus::Available { ref current_version, ref target_version, ref release } => {
            let release_clone = release.clone();
            let release_url = release.html_url.clone();
            let notes = release.body.as_deref().unwrap_or("Нет описания изменений.");

            v_flex()
                .gap_3()
                .w_full()
                .p_3()
                .rounded(theme.radius_2xl)
                .border_1()
                .border_color(theme.primary.opacity(0.3))
                .bg(theme.primary.opacity(0.05))
                .child(
                    h_flex().justify_between().items_center().flex_wrap().child(
                        v_flex()
                            .child(
                                div()
                                    .text_base()
                                    .font_semibold()
                                    .text_color(theme.primary)
                                    .child(format!("Доступно обновление: {target_version}")),
                            )
                            .child(
                                div()
                                    .text_size(gpui::rems(12. / 14.))
                                    .text_color(theme.muted_foreground)
                                    .child(format!("Текущая версия: {current_version}")),
                            ),
                    ),
                )
                .child(
                    div()
                        .id("update-release-notes")
                        .text_size(gpui::rems(12. / 14.))
                        .text_color(theme.foreground)
                        .max_h(rems(150. / 14.))
                        .overflow_y_scroll()
                        .p_2()
                        .rounded(theme.radius_2xl)
                        .bg(theme.muted.opacity(0.3))
                        .child(notes.to_string()),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .flex_wrap()
                        .child(
                            Button::new("btn-install-update")
                                .primary()
                                .label("Обновить сейчас")
                                .on_click(move |_, window, cx| {
                                    updater::trigger_install(window, cx, release_clone.clone());
                                }),
                        )
                        .child(
                            Button::new("btn-open-github")
                                .outline()
                                .label("Открыть на GitHub")
                                .icon(IconName::ExternalLink)
                                .on_click(move |_, _, _| {
                                    let _ = open::that(&release_url);
                                }),
                        ),
                )
                .into_any_element()
        }
        UpdateStatus::Downloading { ref target_version, downloaded, total, percent } => {
            let dl_mb = downloaded as f64 / (1024.0 * 1024.0);
            let total_str = if let Some(tot) = total {
                let tot_mb = tot as f64 / (1024.0 * 1024.0);
                format!("{dl_mb:.1} МБ / {tot_mb:.1} МБ ({percent:.0}%)")
            } else {
                format!("{dl_mb:.1} МБ")
            };

            v_flex()
                .gap_2()
                .w_full()
                .p_3()
                .rounded(theme.radius_2xl)
                .border_1()
                .border_color(theme.card_outline)
                .child(div().text_base().font_medium().child(format!("Загрузка {target_version}…")))
                .child(
                    div()
                        .text_size(gpui::rems(12. / 14.))
                        .text_color(theme.muted_foreground)
                        .child(total_str),
                )
                .into_any_element()
        }
        UpdateStatus::Extracting { ref target_version } => v_flex()
            .gap_2()
            .w_full()
            .p_3()
            .rounded(theme.radius_2xl)
            .border_1()
            .border_color(theme.card_outline)
            .child(div().text_base().font_medium().child(format!("Установка {target_version}…")))
            .child(
                div()
                    .text_size(gpui::rems(12. / 14.))
                    .text_color(theme.muted_foreground)
                    .child("Распаковка и подготовка новой версии…"),
            )
            .into_any_element(),
        UpdateStatus::ReadyToRestart { ref target_version } => v_flex()
            .gap_3()
            .w_full()
            .p_3()
            .rounded(theme.radius_2xl)
            .border_1()
            .border_color(theme.success.opacity(0.3))
            .bg(theme.success.opacity(0.08))
            .child(
                div()
                    .text_base()
                    .font_semibold()
                    .text_color(theme.success)
                    .child(format!("Обновление {target_version} готово к запуску")),
            )
            .child(
                div()
                    .text_size(gpui::rems(12. / 14.))
                    .text_color(theme.foreground)
                    .child("Для применения обновления необходимо перезапустить мессенджер."),
            )
            .child(Button::new("btn-restart-app").primary().label("Перезапустить сейчас").on_click(
                |_, _, _| {
                    let _ = updater::restart_application();
                },
            ))
            .into_any_element(),
        UpdateStatus::Error { ref message } => {
            let msg = message.clone();
            v_flex()
                .gap_2()
                .w_full()
                .p_3()
                .rounded(theme.radius_2xl)
                .border_1()
                .border_color(theme.danger.opacity(0.3))
                .bg(theme.danger.opacity(0.08))
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .text_color(theme.danger)
                        .child("Ошибка обновления"),
                )
                .child(
                    div()
                        .text_size(gpui::rems(12. / 14.))
                        .text_color(theme.muted_foreground)
                        .child(msg),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .flex_wrap()
                        .child(
                            Button::new("btn-retry-check").primary().label("Повторить").on_click(
                                |_, window, cx| {
                                    updater::trigger_check(window, cx);
                                },
                            ),
                        )
                        .child(
                            Button::new("btn-open-repo")
                                .outline()
                                .label("Скачать с GitHub")
                                .icon(IconName::ExternalLink)
                                .on_click(|_, _, _| {
                                    let _ = open::that(updater::REPO_URL);
                                }),
                        ),
                )
                .into_any_element()
        }
    }
}
