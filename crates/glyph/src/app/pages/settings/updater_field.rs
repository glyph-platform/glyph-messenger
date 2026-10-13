use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::{AnyElement, App, IntoElement, ParentElement, Styled, div, prelude::*, px};

use crate::updater::{self, UpdateStatus, UpdaterState};

pub(crate) fn render_updater_field(cx: &App) -> AnyElement {
    let state = UpdaterState::global(cx).clone();
    let theme = cx.theme();

    match state.status {
        UpdateStatus::Idle => h_flex()
            .gap_2()
            .items_center()
            .child(
                Button::new("btn-check-updates")
                    .primary()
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
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("Проверка обновлений на GitHub..."),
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
                        .child(div().size(px(8.)).rounded_full().bg(theme.chart_bullish))
                        .child(
                            div().text_sm().font_medium().text_color(theme.chart_bullish).child(
                                format!("У вас установлена последняя версия ({latest_version})"),
                            ),
                        ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .text_xs()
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
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.primary.opacity(0.3))
                .bg(theme.primary.opacity(0.05))
                .child(
                    h_flex().justify_between().items_center().child(
                        v_flex()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(theme.primary)
                                    .child(format!("Доступно обновление: {target_version}")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(format!("Текущая версия: {current_version}")),
                            ),
                    ),
                )
                .child(
                    div()
                        .id("update-release-notes")
                        .text_xs()
                        .text_color(theme.foreground)
                        .max_h(px(150.))
                        .overflow_y_scroll()
                        .p_2()
                        .rounded(theme.radius)
                        .bg(theme.muted.opacity(0.3))
                        .child(notes.to_string()),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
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
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.border)
                .child(div().text_sm().font_medium().child(format!("Загрузка {target_version}…")))
                .child(div().text_xs().text_color(theme.muted_foreground).child(total_str))
                .into_any_element()
        }
        UpdateStatus::Extracting { ref target_version } => v_flex()
            .gap_2()
            .w_full()
            .p_3()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .child(div().text_sm().font_medium().child(format!("Установка {target_version}…")))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("Распаковка и подготовка новой версии..."),
            )
            .into_any_element(),
        UpdateStatus::ReadyToRestart { ref target_version } => v_flex()
            .gap_3()
            .w_full()
            .p_3()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.chart_bullish.opacity(0.3))
            .bg(theme.chart_bullish.opacity(0.08))
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(theme.chart_bullish)
                    .child(format!("Обновление {target_version} успешно установлено!")),
            )
            .child(
                div()
                    .text_xs()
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
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.danger.opacity(0.3))
                .bg(theme.danger.opacity(0.08))
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(theme.danger)
                        .child("Ошибка обновления"),
                )
                .child(div().text_xs().text_color(theme.muted_foreground).child(msg))
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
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
