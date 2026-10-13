use glyph_core::AppCommand;
use glyph_protocol::FfmpegFilterPipeline;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme, Disableable, Sizable, StyledExt, WindowExt, h_flex, v_flex,
};
use gpui_kit::{Context, ParentElement, Render, Styled, Window, div, prelude::*, px};
use tokio::sync::mpsc;

use crate::prefs::Preferences;

pub struct FfmpegFiltersDialogView {
    pub pipeline: FfmpegFilterPipeline,
    pub commands: mpsc::Sender<AppCommand>,
}

impl FfmpegFiltersDialogView {
    pub fn new(commands: mpsc::Sender<AppCommand>, cx: &gpui_kit::App) -> Self {
        let pipeline = Preferences::global(cx).ffmpeg_filters.clone();
        Self { pipeline, commands }
    }

    fn persist_and_sync(&mut self, cx: &mut Context<Self>) {
        let pipeline_clone = self.pipeline.clone();
        let commands = self.commands.clone();
        Preferences::update(cx, |prefs| {
            prefs.ffmpeg_filters = pipeline_clone;
        });
        let media_cfg = Preferences::global(cx).media_config();
        let _ = commands.try_send(AppCommand::SetMediaConfig(media_cfg));
        cx.notify();
    }

    pub fn toggle_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.pipeline.enabled = enabled;
        self.persist_and_sync(cx);
    }

    pub fn reset_to_reference(&mut self, cx: &mut Context<Self>) {
        self.pipeline.reset_to_reference();
        self.persist_and_sync(cx);
    }

    pub fn toggle_filter(&mut self, index: usize, enabled: bool, cx: &mut Context<Self>) {
        if let Some(filter) = self.pipeline.filters.get_mut(index) {
            filter.enabled = enabled;
            self.persist_and_sync(cx);
        }
    }

    pub fn move_up(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.pipeline.move_up(index) {
            self.persist_and_sync(cx);
        }
    }

    pub fn move_down(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.pipeline.move_down(index) {
            self.persist_and_sync(cx);
        }
    }

    pub fn adjust_intensity(&mut self, index: usize, delta: f32, cx: &mut Context<Self>) {
        if let Some(filter) = self.pipeline.filters.get_mut(index) {
            filter.intensity = (filter.intensity + delta).clamp(0.05, 1.0);
            self.persist_and_sync(cx);
        }
    }

    pub fn set_intensity(&mut self, index: usize, val: f32, cx: &mut Context<Self>) {
        if let Some(filter) = self.pipeline.filters.get_mut(index) {
            filter.intensity = val.clamp(0.05, 1.0);
            self.persist_and_sync(cx);
        }
    }
}

impl Render for FfmpegFiltersDialogView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let is_ref = self.pipeline.is_reference();
        let pipeline_enabled = self.pipeline.enabled;
        let filters_len = self.pipeline.filters.len();

        // 1. Pipeline flow preview banner
        let flow_diagram = h_flex()
            .id("filter-flow-diagram")
            .w_full()
            .px_3()
            .py_2()
            .rounded(theme.radius)
            .bg(theme.muted.opacity(0.45))
            .border_1()
            .border_color(theme.border)
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .gap_1_5()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(theme.muted_foreground)
                            .child("Поток:"),
                    )
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded(theme.radius)
                            .bg(theme.secondary)
                            .text_xs()
                            .font_medium()
                            .text_color(theme.foreground)
                            .child("Микрофон"),
                    )
                    .child(div().text_xs().text_color(theme.muted_foreground).child("→"))
                    .children(self.pipeline.filters.iter().map(|f| {
                        let active = pipeline_enabled && f.enabled;
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(theme.radius)
                                    .border_1()
                                    .border_color(if active {
                                        theme.primary.opacity(0.5)
                                    } else {
                                        theme.border
                                    })
                                    .bg(if active {
                                        theme.primary.opacity(0.12)
                                    } else {
                                        theme.muted.opacity(0.2)
                                    })
                                    .text_xs()
                                    .text_color(if active {
                                        theme.primary
                                    } else {
                                        theme.muted_foreground
                                    })
                                    .child(f.ffmpeg_name.clone()),
                            )
                            .child(div().text_xs().text_color(theme.muted_foreground).child("→"))
                    }))
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded(theme.radius)
                            .bg(theme.secondary)
                            .text_xs()
                            .font_medium()
                            .text_color(theme.foreground)
                            .child("Opus"),
                    ),
            )
            .child(if is_ref {
                div()
                    .px_2_5()
                    .py_0p5()
                    .rounded_full()
                    .bg(theme.chart_bullish.opacity(0.15))
                    .text_xs()
                    .font_medium()
                    .text_color(theme.chart_bullish)
                    .child("Эталонный вариант")
            } else {
                div()
                    .px_2_5()
                    .py_0p5()
                    .rounded_full()
                    .bg(theme.primary.opacity(0.15))
                    .text_xs()
                    .font_medium()
                    .text_color(theme.primary)
                    .child("Пользовательский")
            });

        // 2. Master toggle bar
        let master_toggle_bar = h_flex()
            .id("master-toggle-bar")
            .w_full()
            .px_3()
            .py_2()
            .rounded(theme.radius)
            .bg(theme.background)
            .border_1()
            .border_color(theme.border)
            .items_center()
            .justify_between()
            .child(
                v_flex()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .text_color(theme.foreground)
                            .child("Активность всей цепочки FFmpeg"),
                    )
                    .child(div().text_xs().text_color(theme.muted_foreground).child(
                        if pipeline_enabled {
                            "Фильтры активны и обрабатывают сигнал в реальном времени"
                        } else {
                            "Режим Bypass: необработанный звук напрямую без эффектов"
                        },
                    )),
            )
            .child(Switch::new("switch-pipeline-master").checked(pipeline_enabled).on_click(
                cx.listener(|this, checked, _, cx| {
                    this.toggle_enabled(*checked, cx);
                }),
            ));

        // 3. Filter items list with reordering
        let filters_list = v_flex()
            .id("dialog-ffmpeg-filters-list")
            .gap_2_5()
            .max_h(px(380.))
            .overflow_y_scroll()
            .children(self.pipeline.filters.clone().into_iter().enumerate().map(
                |(idx, filter)| {
                    let enabled = filter.enabled && pipeline_enabled;
                    let intensity_pct = (filter.intensity * 100.0).round() as u32;
                    let is_first = idx == 0;
                    let is_last = idx + 1 >= filters_len;

                    v_flex()
                        .id(format!("filter-card-{}", filter.id))
                        .p_3()
                        .rounded(theme.radius)
                        .border_1()
                        .border_color(if enabled {
                            theme.primary.opacity(0.35)
                        } else {
                            theme.border
                        })
                        .bg(if enabled { theme.background } else { theme.muted.opacity(0.15) })
                        .gap_2()
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .child(
                                    h_flex()
                                        .gap_2_5()
                                        .items_center()
                                        // Drag handle and reordering arrows
                                        .child(
                                            h_flex()
                                                .gap_1()
                                                .items_center()
                                                .child(
                                                    div()
                                                        .text_color(theme.muted_foreground)
                                                        .cursor_grab()
                                                        .child(IconName::GripVertical),
                                                )
                                                .child(
                                                    div()
                                                        .size(px(20.))
                                                        .rounded_full()
                                                        .bg(theme.secondary)
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .text_xs()
                                                        .font_semibold()
                                                        .text_color(theme.foreground)
                                                        .child(format!("{}", idx + 1)),
                                                )
                                                .child(
                                                    Button::new(format!("btn-up-{}", filter.id))
                                                        .ghost()
                                                        .xsmall()
                                                        .icon(IconName::ChevronUp)
                                                        .disabled(is_first)
                                                        .tooltip("Переместить выше в цепочке")
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.move_up(idx, cx);
                                                            },
                                                        )),
                                                )
                                                .child(
                                                    Button::new(format!("btn-down-{}", filter.id))
                                                        .ghost()
                                                        .xsmall()
                                                        .icon(IconName::ChevronDown)
                                                        .disabled(is_last)
                                                        .tooltip("Переместить ниже в цепочке")
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.move_down(idx, cx);
                                                            },
                                                        )),
                                                ),
                                        )
                                        .child(
                                            v_flex()
                                                .gap_0p5()
                                                .child(
                                                    h_flex()
                                                        .gap_2()
                                                        .items_center()
                                                        .child(
                                                            div()
                                                                .text_sm()
                                                                .font_semibold()
                                                                .text_color(theme.foreground)
                                                                .child(filter.name.clone()),
                                                        )
                                                        .child(
                                                            div()
                                                                .px_1_5()
                                                                .py_0p5()
                                                                .rounded(px(4.))
                                                                .bg(theme.muted)
                                                                .text_xs()
                                                                .text_color(theme.muted_foreground)
                                                                .child(filter.ffmpeg_name.clone()),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(theme.muted_foreground)
                                                        .child(filter.description.clone()),
                                                ),
                                        ),
                                )
                                .child(
                                    Switch::new(format!("sw-{}", filter.id))
                                        .checked(filter.enabled)
                                        .on_click(cx.listener(move |this, checked, _, cx| {
                                            this.toggle_filter(idx, *checked, cx);
                                        })),
                                ),
                        )
                        // Parameters and intensity bar
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .pt_1()
                                .border_t_1()
                                .border_color(theme.border.opacity(0.5))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(format!("Параметры: {}", filter.details)),
                                )
                                .child(
                                    h_flex()
                                        .gap_1_5()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_medium()
                                                .text_color(theme.muted_foreground)
                                                .child("Интенсивность:"),
                                        )
                                        .child(
                                            Button::new(format!("btn-dec-{}", filter.id))
                                                .ghost()
                                                .xsmall()
                                                .label("-10%")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.adjust_intensity(idx, -0.10, cx);
                                                })),
                                        )
                                        .child(
                                            div()
                                                .min_w(px(38.))
                                                .text_center()
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(if enabled {
                                                    theme.primary
                                                } else {
                                                    theme.muted_foreground
                                                })
                                                .child(format!("{intensity_pct}%")),
                                        )
                                        .child(
                                            Button::new(format!("btn-inc-{}", filter.id))
                                                .ghost()
                                                .xsmall()
                                                .label("+10%")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.adjust_intensity(idx, 0.10, cx);
                                                })),
                                        )
                                        .child(
                                            Button::new(format!("btn-p50-{}", filter.id))
                                                .ghost()
                                                .xsmall()
                                                .label("50%")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.set_intensity(idx, 0.50, cx);
                                                })),
                                        )
                                        .child(
                                            Button::new(format!("btn-p75-{}", filter.id))
                                                .ghost()
                                                .xsmall()
                                                .label("75%")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.set_intensity(idx, 0.75, cx);
                                                })),
                                        ),
                                ),
                        )
                },
            ));

        v_flex().gap_3().w_full().child(flow_diagram).child(master_toggle_bar).child(filters_list)
    }
}

pub fn open_ffmpeg_filters_dialog(
    commands: mpsc::Sender<AppCommand>,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let view = cx.new(|cx| FfmpegFiltersDialogView::new(commands, cx));

    window.open_dialog(cx, move |dialog, _, cx| {
        let view_clone = view.clone();
        let is_ref = view.read(cx).pipeline.is_reference();

        dialog
            .w(px(600.))
            .child(
                DialogHeader::new()
                    .child(DialogTitle::new().child("Расширенная настройка фильтров FFmpeg"))
                    .child(DialogDescription::new().child(
                        "Настройте порядок и параметры фильтрации аудио. Порядок применения (сверху вниз) имеет решающее значение для чистоты голоса."
                    )),
            )
            .child(view_clone.clone())
            .child(
                DialogFooter::new()
                    .justify_between()
                    .child(
                        Button::new("btn-reset-filters-dialog")
                            .outline()
                            .icon(IconName::RotateCw)
                            .label("Сбросить к эталону")
                            .tooltip(if is_ref {
                                "Уже активна эталонная калибровка"
                            } else {
                                "Восстановить эталонный порядок и уровни фильтров"
                            })
                            .on_click(move |_, window, cx| {
                                view_clone.update(cx, |this, cx| {
                                    this.reset_to_reference(cx);
                                });
                                window.push_notification("Цепочка фильтров сброшена к эталонному варианту", cx);
                            }),
                    )
                    .child(
                        Button::new("btn-close-filters-dialog")
                            .primary()
                            .label("Готово")
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                            }),
                    ),
            )
    });
}
