use glyph_ui::IconName;
use glyph_ui::button::Button;
use glyph_ui::setting::{SettingField, SettingGroup, SettingItem, SettingPage};
use glyph_ui::{ActiveTheme, StyledExt, WindowExt, h_flex, v_flex};
use gpui::{App, IntoElement, ParentElement, SharedString, Styled, div};

use crate::app::pages::settings::relay_table::render_relay_servers_table;
use crate::prefs::Preferences;

pub fn server_page(_cx: &App) -> SettingPage {
    SettingPage::new("Сервер и сеть")
        .icon(IconName::Globe)
        .description("Настройка облачного сервера Glyph, синхронизации чатов и P2P соединений.")
        .group(
            SettingGroup::new()
                .title("Облачный сервер")
                .item(
                    SettingItem::new(
                        "Тикет / ID сервера",
                        SettingField::input(
                            |cx| Preferences::global(cx).server_ticket.clone().into(),
                            |value, cx| {
                                Preferences::update(cx, |prefs| {
                                    prefs.server_ticket = value.to_string();
                                });
                            },
                        )
                        .default_value(SharedString::from("")),
                    )
                    .description("Инвайт-тикет (glyph1:...) или Endpoint ID сервера Glyph для синхронизации и доставки через iroh.")
                    .keywords([
                        "сервер",
                        "облако",
                        "тикет",
                        "ticket",
                        "server",
                        "sync",
                        "cloud",
                        "iroh",
                    ]),
                )
                .item(
                    SettingItem::render(|_, _, cx| {
                        let prefs = Preferences::global(cx);
                        let needs_restart = prefs.server_ticket != prefs.startup_server_ticket;
                        if needs_restart {
                            h_flex()
                                .w_full()
                                .gap_2()
                                .items_center()
                                .p_2p5()
                                .rounded(cx.theme().radius)
                                .bg(cx.theme().warning.opacity(0.12))
                                .border_1()
                                .border_color(cx.theme().warning.opacity(0.35))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(cx.theme().warning)
                                        .child("Новый тикет сохранён. Перезапустите Glyph, чтобы подключиться к этому серверу."),
                                )
                                .into_any_element()
                        } else {
                            div().into_any_element()
                        }
                    }),
                )
                .item(
                    SettingItem::new(
                        "Проверка связи",
                        SettingField::render(|_, _, _cx| {
                            Button::new("btn-check-server-conn")
                                .outline()
                                .icon(IconName::Globe)
                                .label("Проверить сервер")
                                .on_click(|_, window, cx| {
                                    let ticket = Preferences::global(cx).server_ticket.clone();
                                    if ticket.trim().is_empty() {
                                        window.push_notification("Укажите тикет или ID сервера", cx);
                                        return;
                                    }
                                    window.push_notification("Проверка соединения с сервером через iroh…", cx);
                                    let handle = crate::updater::tokio_handle();
                                    window
                                        .spawn(cx, async move |cx| {
                                            let (tx, rx) = tokio::sync::oneshot::channel();
                                            handle.spawn(async move {
                                                let ok = match glyph_sync::parse_server_addr(&ticket) {
                                                    Ok(addr) => {
                                                        match iroh::Endpoint::builder(iroh::endpoint::presets::N0).bind().await {
                                                            Ok(ep) => {
                                                                match tokio::time::timeout(
                                                                    std::time::Duration::from_secs(5),
                                                                    ep.connect(addr, glyph_protocol::SYNC_ALPN),
                                                                ).await {
                                                                    Ok(Ok(conn)) => {
                                                                        conn.close(0u32.into(), b"ping");
                                                                        true
                                                                    }
                                                                    _ => false,
                                                                }
                                                            }
                                                            Err(_) => false,
                                                        }
                                                    }
                                                    Err(_) => false,
                                                };
                                                let _ = tx.send(ok);
                                            });

                                            let ok = rx.await.unwrap_or(false);
                                            let _ = cx.update(|window, cx| {
                                                if ok {
                                                    window.push_notification("Сервер доступен и отвечает по iroh (QUIC OK)", cx);
                                                } else {
                                                    window.push_notification("Не удалось подключиться к серверу по iroh", cx);
                                                }
                                            });
                                        })
                                        .detach();
                                })
                        }),
                    )
                    .description("Тестирование доступности сервера Glyph через iroh.")
                    .keywords(["пинг", "проверка", "тест", "ping", "test", "health", "iroh"]),
                ),
        )
        .group(
            SettingGroup::new()
                .title("P2P relay-сервера")
                .item(
                    SettingItem::render(|_options, window, cx| {
                        render_relay_servers_table(window, cx)
                    })
                    .keywords([
                        "relay",
                        "релей",
                        "ретранслятор",
                        "мснжер",
                        "p2p",
                        "nat",
                        "приоритет",
                        "сервер",
                        "таблица",
                        "перетаскивание",
                        "drag",
                    ]),
                )
                .item(
                    SettingItem::new(
                        "Отказоустойчивость (Failover)",
                        SettingField::render(|_, _, cx| {
                            let theme = cx.theme();
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(
                                    div()
                                        .size_2()
                                        .rounded_full()
                                        .bg(theme.success),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child("Автоматический надзор и переключение активны. При сбое активного relay связь мгновенно переключается на следующий доступный сервер по приоритету в таблице."),
                                )
                                .into_any_element()
                        }),
                    )
                    .description("При потере пакетов, сбросе соединения или пинг-таймауте происходит мгновенная смена home relay на следующий по приоритету сервер.")
                    .keywords(["failover", "отказоустойчивость", "статус"]),
                ),
        )
        .group(
            SettingGroup::new()
                .title("Архитектура доставки")
                .item(
                    SettingItem::new(
                        "Модель сети",
                        SettingField::render(|_, _, cx| {
                            let theme = cx.theme();
                            v_flex()
                                .gap_1()
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(theme.chart_bullish)
                                                .child("Гибридная (Облако + P2P)"),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child("E2EE чаты синхронизируются через сервер; голосовые звонки и секретные чаты — прямой P2P."),
                                )
                        }),
                    )
                    .description("Обычные чаты шифруются MLS и хранятся на сервере для доставки на все ваши устройства. Звонки и секретные чаты не проходят через сервер.")
                    .keywords(["p2p", "mls", "гибрид", "сеть", "e2ee", "network", "hybrid"]),
                ),
        )
}
