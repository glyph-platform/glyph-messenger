use glyph_core::AppCommand;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::{Context, IntoElement, ParentElement, Styled, Window, div, prelude::*, px};

use crate::app::pages::AppPage;
use crate::app::state::GlyphApp;
use crate::prefs::Preferences;

impl GlyphApp {
    pub fn open_ffmpeg_filters(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.current_page != AppPage::FfmpegFilters {
            self.previous_page = Some(self.current_page);
        }
        self.current_page = AppPage::FfmpegFilters;
        cx.notify();
    }

    pub fn close_ffmpeg_filters(&mut self, cx: &mut Context<Self>) {
        if self.current_page == AppPage::FfmpegFilters {
            self.current_page = self.previous_page.take().unwrap_or(AppPage::Chats);
            cx.notify();
        }
    }

    pub fn render_ffmpeg_filters_page(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (is_card, shadow) = {
            let prefs = Preferences::global(cx);
            (prefs.layout_style.is_card(), prefs.shadow)
        };

        let back_label = match self.previous_page {
            Some(AppPage::Settings) => "К настройкам",
            _ => "К чатам",
        };

        let header = h_flex()
            .id("filters-page-header")
            .h(px(56.))
            .px_4()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        Button::new("btn-filters-back")
                            .ghost()
                            .small()
                            .icon(IconName::ArrowLeft)
                            .label(back_label)
                            .tooltip("Вернуться назад (Esc)")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close_ffmpeg_filters(cx);
                            })),
                    )
                    .child(
                        div()
                            .h(px(16.))
                            .w(px(1.))
                            .bg(cx.theme().border),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child("Настройка фильтров FFmpeg"),
                    ),
            )
            .child(
                Button::new("btn-filters-close")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Close)
                    .tooltip("Закрыть (Esc)")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_ffmpeg_filters(cx);
                    })),
            );

        let body = div()
            .id("filters-page-body")
            .size_full()
            .flex_1()
            .overflow_y_scroll()
            .p_4()
            .child(self.render_filters_page_content(cx));

        let content = v_flex()
            .size_full()
            .flex_1()
            .bg(cx.theme().background)
            .child(header)
            .child(body);

        let outer = div().flex_1().size_full();
        if is_card {
            outer.px_2().pb_2().child(
                div()
                    .id("filters-page-card")
                    .size_full()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().background)
                    .overflow_hidden()
                    .when(shadow, |this| this.shadow_sm())
                    .child(content),
            )
        } else {
            outer.child(content)
        }
    }

    pub(crate) fn render_filters_page_content(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let prefs = Preferences::global(cx);
        let pipeline = prefs.ffmpeg_filters.clone();
        let is_ref = pipeline.is_reference();
        let pipeline_enabled = pipeline.enabled;
        let filters_len = pipeline.filters.len();

        // 1. Pipeline flow diagram
        let flow_diagram = h_flex()
            .id("filter-flow-diagram")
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
            .id("filter-control-bar")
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
                        Switch::new("master-switch-page")
                            .checked(pipeline_enabled)
                            .on_click(cx.listener(|this, checked, _, cx| {
                                Preferences::update(cx, |p| {
                                    p.ffmpeg_filters.enabled = *checked;
                                });
                                let cfg = Preferences::global(cx).media_config();
                                let _ = this.commands.try_send(AppCommand::SetMediaConfig(cfg));
                                cx.notify();
                            })),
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
                Button::new("btn-reset-to-ref-page")
                    .outline()
                    .small()
                    .icon(IconName::RotateCw)
                    .label("Сбросить к эталону")
                    .tooltip("Восстановить эталонный тракт обработки сигналов")
                    .on_click(cx.listener(|this, _, window, cx| {
                        Preferences::update(cx, |p| {
                            p.ffmpeg_filters.reset_to_reference();
                        });
                        let cfg = Preferences::global(cx).media_config();
                        let _ = this.commands.try_send(AppCommand::SetMediaConfig(cfg));
                        window.push_notification("Тракт фильтров сброшен к эталонной калибровке", cx);
                        cx.notify();
                    })),
            );

        // 3. Filter cards list
        let filters_list = v_flex()
            .id("filter-cards-list")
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
                    .id(format!("page-filter-card-{}", ix))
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
                                        Button::new(format!("btn-up-{}", ix))
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::ChevronUp)
                                            .tooltip("Переместить выше в тракте обработки")
                                            .disabled(ix == 0)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                Preferences::update(cx, |p| {
                                                    p.ffmpeg_filters.move_up(ix);
                                                });
                                                let cfg = Preferences::global(cx).media_config();
                                                let _ = this.commands.try_send(AppCommand::SetMediaConfig(cfg));
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new(format!("btn-down-{}", ix))
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::ChevronDown)
                                            .tooltip("Переместить ниже в тракте обработки")
                                            .disabled(ix + 1 >= filters_len)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                Preferences::update(cx, |p| {
                                                    p.ffmpeg_filters.move_down(ix);
                                                });
                                                let cfg = Preferences::global(cx).media_config();
                                                let _ = this.commands.try_send(AppCommand::SetMediaConfig(cfg));
                                                cx.notify();
                                            })),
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
                                                Button::new(format!("btn-sub10-{}", ix))
                                                    .ghost()
                                                    .xsmall()
                                                    .label("-10%")
                                                    .disabled(!f_enabled)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        Preferences::update(cx, |p| {
                                                            if let Some(f) = p.ffmpeg_filters.filters.get_mut(ix) {
                                                                f.intensity = (f.intensity - 0.1).clamp(0.05, 1.0);
                                                            }
                                                        });
                                                        let cfg = Preferences::global(cx).media_config();
                                                        let _ = this.commands.try_send(AppCommand::SetMediaConfig(cfg));
                                                        cx.notify();
                                                    })),
                                            )
                                            .child(
                                                Button::new(format!("btn-add10-{}", ix))
                                                    .ghost()
                                                    .xsmall()
                                                    .label("+10%")
                                                    .disabled(!f_enabled)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        Preferences::update(cx, |p| {
                                                            if let Some(f) = p.ffmpeg_filters.filters.get_mut(ix) {
                                                                f.intensity = (f.intensity + 0.1).clamp(0.05, 1.0);
                                                            }
                                                        });
                                                        let cfg = Preferences::global(cx).media_config();
                                                        let _ = this.commands.try_send(AppCommand::SetMediaConfig(cfg));
                                                        cx.notify();
                                                    })),
                                            )
                                            .child(
                                                Button::new(format!("btn-set50-{}", ix))
                                                    .ghost()
                                                    .xsmall()
                                                    .label("50%")
                                                    .disabled(!f_enabled)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        Preferences::update(cx, |p| {
                                                            if let Some(f) = p.ffmpeg_filters.filters.get_mut(ix) {
                                                                f.intensity = 0.5;
                                                            }
                                                        });
                                                        let cfg = Preferences::global(cx).media_config();
                                                        let _ = this.commands.try_send(AppCommand::SetMediaConfig(cfg));
                                                        cx.notify();
                                                    })),
                                            )
                                            .child(
                                                Button::new(format!("btn-set75-{}", ix))
                                                    .ghost()
                                                    .xsmall()
                                                    .label("75%")
                                                    .disabled(!f_enabled)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        Preferences::update(cx, |p| {
                                                            if let Some(f) = p.ffmpeg_filters.filters.get_mut(ix) {
                                                                f.intensity = 0.75;
                                                            }
                                                        });
                                                        let cfg = Preferences::global(cx).media_config();
                                                        let _ = this.commands.try_send(AppCommand::SetMediaConfig(cfg));
                                                        cx.notify();
                                                    })),
                                            ),
                                    ),
                            )
                            .child(
                                Switch::new(format!("switch-filter-{}", ix))
                                    .checked(f_enabled)
                                    .on_click(cx.listener(move |this, checked, _, cx| {
                                        Preferences::update(cx, |p| {
                                            if let Some(f) = p.ffmpeg_filters.filters.get_mut(ix) {
                                                f.enabled = *checked;
                                            }
                                        });
                                        let cfg = Preferences::global(cx).media_config();
                                        let _ = this.commands.try_send(AppCommand::SetMediaConfig(cfg));
                                        cx.notify();
                                    })),
                            ),
                    )
            }));

        // 4. Formula preview bar
        let formula_desc = pipeline.to_filtergraph_desc();
        let formula_bar = h_flex()
            .id("filter-formula-bar")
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
                Button::new("btn-copy-formula")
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
            .size_full()
            .gap_3p5()
            .child(flow_diagram)
            .child(control_bar)
            .child(filters_list)
            .child(formula_bar)
    }
}
