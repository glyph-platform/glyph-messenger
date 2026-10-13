use glyph_core::AppCommand;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::{AnyElement, App, IntoElement, ParentElement, Styled, Window, div, prelude::*, px};
use tokio::sync::mpsc;

use crate::prefs::Preferences;

pub(crate) fn render_ffmpeg_controls_field(
    commands: mpsc::Sender<AppCommand>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.theme();
    let prefs = Preferences::global(cx);
    let pipeline = prefs.ffmpeg_filters.clone();
    let enabled = pipeline.enabled;
    let is_ref = pipeline.is_reference();

    v_flex()
        .w_full()
        .gap_2_5()
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .child(
                            Switch::new("switch-ffmpeg-master-toggle")
                                .checked(enabled)
                                .on_click({
                                    let commands = commands.clone();
                                    move |checked, _, cx| {
                                        Preferences::update(cx, |p| {
                                            p.ffmpeg_filters.enabled = *checked;
                                        });
                                        let cfg = Preferences::global(cx).media_config();
                                        let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                    }
                                }),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .text_color(theme.foreground)
                                .child(if enabled {
                                    "Фильтры активны"
                                } else {
                                    "Фильтры отключены (Bypass)"
                                }),
                        ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            Button::new("btn-open-ffmpeg-filters-tab")
                                .outline()
                                .small()
                                .icon(IconName::SlidersHorizontal)
                                .label("Настройка фильтров в отдельной вкладке →")
                                .tooltip("Перейти в отдельную вкладку настройки цепочки фильтров FFmpeg")
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(
                                        Box::new(crate::app::actions::OpenFfmpegFilters),
                                        cx,
                                    );
                                }),
                        )
                        .child(
                            Button::new("btn-reset-filters-quick")
                                .ghost()
                                .small()
                                .icon(IconName::RotateCw)
                                .label("Сбросить к эталону")
                                .tooltip("Восстановить эталонный вариант обработки (Шумоподавление → HighPass → Компрессор → Лимитер)")
                                .on_click({
                                    let commands = commands.clone();
                                    move |_, window, cx| {
                                        Preferences::update(cx, |p| {
                                            p.ffmpeg_filters.reset_to_reference();
                                        });
                                        let cfg = Preferences::global(cx).media_config();
                                        let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                        window.push_notification("Фильтры сброшены к эталонной калибровке", cx);
                                    }
                                }),
                        ),
                ),
        )
        .child(
            h_flex()
                .gap_1_5()
                .items_center()
                .flex_wrap()
                .children(pipeline.filters.iter().map(|f| {
                    let active = enabled && f.enabled;
                    h_flex()
                        .gap_1()
                        .items_center()
                        .child(
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded(theme.radius)
                                .border_1()
                                .border_color(if active { theme.primary.opacity(0.4) } else { theme.border })
                                .bg(if active { theme.primary.opacity(0.10) } else { theme.muted.opacity(0.25) })
                                .text_xs()
                                .font_medium()
                                .text_color(if active { theme.foreground } else { theme.muted_foreground })
                                .child(format!("{} ({}%)", f.name, (f.intensity * 100.0).round() as u32)),
                        )
                }))
                .child(
                    if is_ref {
                        div()
                            .text_xs()
                            .text_color(theme.chart_bullish)
                            .child("· Эталонный вариант")
                    } else {
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("· Пользовательская настройка")
                    },
                ),
        )
        .into_any_element()
}

pub(crate) fn render_ffmpeg_full_settings_panel(
    commands: mpsc::Sender<AppCommand>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.theme();
    let prefs = Preferences::global(cx);
    let pipeline = prefs.ffmpeg_filters.clone();
    let is_ref = pipeline.is_reference();
    let pipeline_enabled = pipeline.enabled;
    let filters_len = pipeline.filters.len();

    // 1. Pipeline flow diagram
    let flow_diagram = h_flex()
        .id("settings-filter-flow-diagram")
        .w_full()
        .px_4()
        .py_3()
        .rounded(theme.radius)
        .bg(theme.muted.opacity(0.35))
        .border_1()
        .border_color(theme.border)
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .flex_wrap()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(theme.muted_foreground)
                        .child("Микрофон"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("➔"),
                )
                .children(pipeline.filters.iter().enumerate().map(|(ix, f)| {
                    let active = pipeline_enabled && f.enabled;
                    h_flex()
                        .gap_1_5()
                        .items_center()
                        .child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .px_2()
                                .py_0p5()
                                .rounded(theme.radius)
                                .bg(if active {
                                    theme.primary.opacity(0.18)
                                } else {
                                    theme.muted.opacity(0.4)
                                })
                                .border_1()
                                .border_color(if active {
                                    theme.primary.opacity(0.5)
                                } else {
                                    theme.border
                                })
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(if active {
                                            theme.primary
                                        } else {
                                            theme.muted_foreground
                                        })
                                        .child(format!("{}. {}", ix + 1, f.ffmpeg_name)),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("➔"),
                        )
                }))
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(theme.muted_foreground)
                        .child("Opus-кодек"),
                ),
        )
        .child(
            h_flex()
                .gap_1_5()
                .items_center()
                .px_2()
                .py_0p5()
                .rounded(theme.radius)
                .bg(if is_ref {
                    theme.chart_bullish.opacity(0.15)
                } else {
                    theme.muted.opacity(0.4)
                })
                .border_1()
                .border_color(if is_ref {
                    theme.chart_bullish.opacity(0.4)
                } else {
                    theme.border
                })
                .child(
                    div().size(px(6.)).rounded_full().bg(if is_ref {
                        theme.chart_bullish
                    } else {
                        theme.muted_foreground
                    }),
                )
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(if is_ref {
                            theme.chart_bullish
                        } else {
                            theme.muted_foreground
                        })
                        .child(if is_ref {
                            "Эталонный вариант"
                        } else {
                            "Пользовательская конфигурация"
                        }),
                ),
        );

    // 2. Control bar
    let control_bar = h_flex()
        .id("settings-filter-control-bar")
        .w_full()
        .p_3()
        .rounded(theme.radius)
        .bg(theme.background)
        .border_1()
        .border_color(theme.border)
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            h_flex()
                .gap_3()
                .items_center()
                .child(
                    Switch::new("master-switch-settings")
                        .checked(pipeline_enabled)
                        .on_click({
                            let commands = commands.clone();
                            move |checked, _, cx| {
                                Preferences::update(cx, |p| {
                                    p.ffmpeg_filters.enabled = *checked;
                                });
                                let cfg = Preferences::global(cx).media_config();
                                let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                            }
                        }),
                )
                .child(
                    v_flex()
                        .gap_0p5()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .text_color(theme.foreground)
                                .child("Главный переключатель FFmpeg обработки"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(if pipeline_enabled {
                                    "Аудио-тракт активен: фильтрация и нормализация применяются к микрофону"
                                } else {
                                    "Фильтрация отключена: микрофон передаётся без постобработки (Bypass)"
                                }),
                        ),
                ),
        )
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    Button::new("btn-open-full-filter-page")
                        .outline()
                        .small()
                        .icon(IconName::SlidersHorizontal)
                        .label("Открыть в отдельной вкладке")
                        .tooltip("Перейти в полноэкранный режим настройки фильтров")
                        .on_click(|_, window, cx| {
                            window.dispatch_action(
                                Box::new(crate::app::actions::OpenFfmpegFilters),
                                cx,
                            );
                        }),
                )
                .child(
                    Button::new("btn-reset-to-ref-settings")
                        .ghost()
                        .small()
                        .icon(IconName::RotateCw)
                        .label("Сбросить к эталону")
                        .tooltip("Восстановить эталонный тракт обработки сигналов")
                        .on_click({
                            let commands = commands.clone();
                            move |_, window, cx| {
                                Preferences::update(cx, |p| {
                                    p.ffmpeg_filters.reset_to_reference();
                                });
                                let cfg = Preferences::global(cx).media_config();
                                let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                window.push_notification("Тракт фильтров сброшен к эталонной калибровке", cx);
                            }
                        }),
                ),
        );

    // 3. Filter cards list
    let filters_list = v_flex()
        .id("settings-filter-cards-list")
        .w_full()
        .gap_2p5()
        .children(pipeline.filters.iter().enumerate().map(|(ix, filter)| {
            let f_enabled = filter.enabled;
            let active = pipeline_enabled && f_enabled;
            let tag = filter.ffmpeg_name.clone();
            let title = filter.name.clone();
            let desc = filter.description.clone();
            let pct = (filter.intensity * 100.0).round() as u32;

            h_flex()
                .id(format!("settings-filter-card-{}", ix))
                .w_full()
                .p_3()
                .rounded(theme.radius)
                .bg(if active {
                    theme.background
                } else {
                    theme.muted.opacity(0.2)
                })
                .border_1()
                .border_color(if active {
                    theme.border
                } else {
                    theme.border.opacity(0.5)
                })
                .items_center()
                .justify_between()
                .gap_3()
                // Left reorder tools
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .text_color(theme.muted_foreground)
                                .cursor_grab()
                                .child(IconName::GripVertical),
                        )
                        .child(
                            div()
                                .w(px(22.))
                                .text_center()
                                .text_xs()
                                .font_bold()
                                .text_color(theme.muted_foreground)
                                .child(format!("#{}", ix + 1)),
                        )
                        .child(
                            v_flex()
                                .gap_0p5()
                                .child(
                                    Button::new(format!("btn-up-settings-{}", ix))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::ChevronUp)
                                        .tooltip("Переместить выше в тракте обработки")
                                        .disabled(ix == 0)
                                        .on_click({
                                            let commands = commands.clone();
                                            move |_, _, cx| {
                                                Preferences::update(cx, |p| {
                                                    p.ffmpeg_filters.move_up(ix);
                                                });
                                                let cfg = Preferences::global(cx).media_config();
                                                let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                            }
                                        }),
                                )
                                .child(
                                    Button::new(format!("btn-down-settings-{}", ix))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::ChevronDown)
                                        .tooltip("Переместить ниже в тракте обработки")
                                        .disabled(ix + 1 >= filters_len)
                                        .on_click({
                                            let commands = commands.clone();
                                            move |_, _, cx| {
                                                Preferences::update(cx, |p| {
                                                    p.ffmpeg_filters.move_down(ix);
                                                });
                                                let cfg = Preferences::global(cx).media_config();
                                                let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                            }
                                        }),
                                ),
                        ),
                )
                // Center description
                .child(
                    v_flex()
                        .flex_1()
                        .gap_1()
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .text_color(if active {
                                            theme.foreground
                                        } else {
                                            theme.muted_foreground
                                        })
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .px_1_5()
                                        .py_0p5()
                                        .rounded(theme.radius)
                                        .bg(theme.muted.opacity(0.6))
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(tag),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(desc),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground.opacity(0.8))
                                .child(match filter.kind {
                                    glyph_protocol::FilterKind::NoiseReduction => {
                                        format!("Шумоподавление: {} dB · Порог: -50 dB", (filter.intensity * 20.0).round() as u32)
                                    }
                                    glyph_protocol::FilterKind::HighPass => {
                                        format!("Частота среза: {} Гц (Roll-off: 12 dB/oct)", (filter.intensity * 160.0).round() as u32)
                                    }
                                    glyph_protocol::FilterKind::Compressor => {
                                        format!("Сжатие динамики: Ratio {}:1 · Attack: 20ms · Release: 250ms", (2.0 + filter.intensity * 6.0).round() as u32)
                                    }
                                    glyph_protocol::FilterKind::Limiter => {
                                        format!("Ограничение пиков: Threshold {:.2} · Out 0.95", 0.8 + filter.intensity * 0.19)
                                    }
                                }),
                        ),
                )
                // Right controls
                .child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .child(
                            v_flex()
                                .gap_1()
                                .items_end()
                                .child(
                                    h_flex()
                                        .gap_1_5()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .child("Сила:"),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_bold()
                                                .text_color(if active {
                                                    theme.foreground
                                                } else {
                                                    theme.muted_foreground
                                                })
                                                .child(format!("{}%", pct)),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .child(
                                            Button::new(format!("btn-sub10-settings-{}", ix))
                                                .ghost()
                                                .xsmall()
                                                .label("-10%")
                                                .disabled(!f_enabled)
                                                .on_click({
                                                    let commands = commands.clone();
                                                    move |_, _, cx| {
                                                        Preferences::update(cx, |p| {
                                                            if let Some(f) = p.ffmpeg_filters.filters.get_mut(ix) {
                                                                f.intensity = (f.intensity - 0.1).clamp(0.05, 1.0);
                                                            }
                                                        });
                                                        let cfg = Preferences::global(cx).media_config();
                                                        let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                                    }
                                                }),
                                        )
                                        .child(
                                            Button::new(format!("btn-add10-settings-{}", ix))
                                                .ghost()
                                                .xsmall()
                                                .label("+10%")
                                                .disabled(!f_enabled)
                                                .on_click({
                                                    let commands = commands.clone();
                                                    move |_, _, cx| {
                                                        Preferences::update(cx, |p| {
                                                            if let Some(f) = p.ffmpeg_filters.filters.get_mut(ix) {
                                                                f.intensity = (f.intensity + 0.1).clamp(0.05, 1.0);
                                                            }
                                                        });
                                                        let cfg = Preferences::global(cx).media_config();
                                                        let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                                    }
                                                }),
                                        )
                                        .child(
                                            Button::new(format!("btn-set50-settings-{}", ix))
                                                .ghost()
                                                .xsmall()
                                                .label("50%")
                                                .disabled(!f_enabled)
                                                .on_click({
                                                    let commands = commands.clone();
                                                    move |_, _, cx| {
                                                        Preferences::update(cx, |p| {
                                                            if let Some(f) = p.ffmpeg_filters.filters.get_mut(ix) {
                                                                f.intensity = 0.5;
                                                            }
                                                        });
                                                        let cfg = Preferences::global(cx).media_config();
                                                        let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                                    }
                                                }),
                                        )
                                        .child(
                                            Button::new(format!("btn-set75-settings-{}", ix))
                                                .ghost()
                                                .xsmall()
                                                .label("75%")
                                                .disabled(!f_enabled)
                                                .on_click({
                                                    let commands = commands.clone();
                                                    move |_, _, cx| {
                                                        Preferences::update(cx, |p| {
                                                            if let Some(f) = p.ffmpeg_filters.filters.get_mut(ix) {
                                                                f.intensity = 0.75;
                                                            }
                                                        });
                                                        let cfg = Preferences::global(cx).media_config();
                                                        let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                                    }
                                                }),
                                        ),
                                ),
                        )
                        .child(
                            Switch::new(format!("switch-filter-settings-{}", ix))
                                .checked(f_enabled)
                                .on_click({
                                    let commands = commands.clone();
                                    move |checked, _, cx| {
                                        Preferences::update(cx, |p| {
                                            if let Some(f) = p.ffmpeg_filters.filters.get_mut(ix) {
                                                f.enabled = *checked;
                                            }
                                        });
                                        let cfg = Preferences::global(cx).media_config();
                                        let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                    }
                                }),
                        ),
                )
        }));

    // 4. Formula preview bar
    let formula_desc = pipeline.to_filtergraph_desc();
    let formula_bar = h_flex()
        .id("settings-filter-formula-bar")
        .w_full()
        .px_3()
        .py_2()
        .rounded(theme.radius)
        .bg(theme.muted.opacity(0.3))
        .border_1()
        .border_color(theme.border)
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(theme.muted_foreground)
                        .child("Filtergraph:"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.foreground)
                        .child(if formula_desc.is_empty() {
                            "anull (bypass)".to_string()
                        } else {
                            formula_desc.clone()
                        }),
                ),
        )
        .child(
            Button::new("btn-copy-formula-settings")
                .ghost()
                .xsmall()
                .icon(IconName::Copy)
                .label("Копировать")
                .tooltip("Скопировать строку filtergraph в буфер обмена")
                .on_click(move |_, window, cx| {
                    let text = if formula_desc.is_empty() {
                        "anull".to_string()
                    } else {
                        formula_desc.clone()
                    };
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
                    window.push_notification("Строка filtergraph скопирована", cx);
                }),
        );

    v_flex()
        .w_full()
        .gap_3p5()
        .child(flow_diagram)
        .child(control_bar)
        .child(filters_list)
        .child(formula_bar)
        .into_any_element()
}
