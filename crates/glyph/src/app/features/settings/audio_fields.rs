use std::sync::Arc;

use gpui::{
    AnyElement, App, Context, ImageSource, IntoElement, ParentElement, Render, RenderImage, Styled,
    Window, div, img, prelude::*, rems,
};
use lawn_ui::IconName;
use lawn_ui::button::Button;
use lawn_ui::checkbox::Checkbox;
use lawn_ui::{ActiveTheme, Icon, StyledExt, h_flex, v_flex};

use crate::prefs::{
    AudioTestState, Preferences, set_mic_loopback, trigger_camera_test, trigger_mic_test,
    trigger_output_test,
};

/// Visual audio volume meter component for microphone level testing.
pub struct MicMeterView {
    pub level: f32,
    pub is_ready: bool,
    pub is_digital_silence: bool,
}

impl Render for MicMeterView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let level = self.level.clamp(0.0, 1.0);
        let theme = cx.theme();
        let is_testing = AudioTestState::global(cx).is_testing_mic;
        let is_ready = self.is_ready && is_testing;
        let is_silence = self.is_digital_silence && is_ready;

        v_flex()
            .gap_1()
            .w_full()
            .min_w_0()
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_size(gpui::rems(12. / 14.))
                            .text_color(if is_silence {
                                theme.warning
                            } else if is_testing {
                                theme.foreground
                            } else {
                                theme.muted_foreground
                            })
                            .child(if !is_testing {
                                "Уровень сигнала:"
                            } else if !is_ready {
                                "Подключение микрофона…"
                            } else if is_silence {
                                "Микрофон отдаёт тишину (0.0):"
                            } else {
                                "Говорите в микрофон:"
                            }),
                    )
                    .child(
                        div()
                            .text_size(gpui::rems(12. / 14.))
                            .font_medium()
                            .text_color(if !is_testing || !is_ready {
                                theme.muted_foreground
                            } else if is_silence {
                                theme.warning
                            } else if level > 0.85 {
                                theme.danger
                            } else if level > 0.05 {
                                theme.success
                            } else {
                                theme.muted_foreground
                            })
                            .child(if is_testing && !is_ready {
                                "⋯".to_string()
                            } else if is_silence {
                                "0% (тишина)".to_string()
                            } else {
                                format!("{:.0}%", level * 100.0)
                            }),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h(rems(8. / 14.))
                    .rounded_full()
                    .bg(theme.muted.opacity(0.4))
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .w(gpui::relative(if is_testing && !is_ready { 0.05 } else { level }))
                            .bg(if !is_testing {
                                theme.muted.opacity(0.3)
                            } else if !is_ready {
                                theme.primary.opacity(0.5)
                            } else if level > 0.85 {
                                theme.danger
                            } else if level > 0.60 {
                                theme.success
                            } else {
                                theme.primary
                            }),
                    ),
            )
    }
}

pub(crate) fn render_output_test_field(cx: &App) -> AnyElement {
    let state = AudioTestState::global(cx);
    let is_testing = state.is_testing_output;
    let is_playing = state.is_output_playing;
    let theme = cx.theme();

    h_flex()
        .gap_3()
        .items_center()
        .flex_wrap()
        .child(if is_testing {
            Button::new("btn-stop-audio-test")
                .outline()
                .icon(IconName::VolumeX)
                .label("Остановить")
                .on_click(|_, window, cx| {
                    trigger_output_test(window, cx);
                })
        } else {
            Button::new("btn-play-audio-test")
                .outline()
                .icon(IconName::Volume2)
                .label("Проверить звук")
                .on_click(|_, window, cx| {
                    trigger_output_test(window, cx);
                })
        })
        .when(is_testing, |this| {
            if is_playing {
                this.child(
                    div()
                        .text_size(gpui::rems(12. / 14.))
                        .text_color(theme.primary)
                        .child("Воспроизведение…"),
                )
            } else {
                this.child(
                    div()
                        .text_size(gpui::rems(12. / 14.))
                        .text_color(theme.muted_foreground)
                        .child("Подключение динамиков…"),
                )
            }
        })
        .into_any_element()
}

pub(crate) fn render_mic_test_field(cx: &mut App) -> AnyElement {
    let (is_testing, loopback, level, existing_meter) = {
        let state = AudioTestState::global(cx);
        (
            state.is_testing_mic,
            state.mic_loopback,
            state.mic_level.clamp(0.0, 1.0),
            state.mic_meter.clone(),
        )
    };

    let meter = if let Some(existing) = existing_meter {
        existing
    } else {
        let m = cx.new(|_| MicMeterView { level, is_ready: false, is_digital_silence: false });
        AudioTestState::global_mut(cx).mic_meter = Some(m.clone());
        m
    };

    v_flex()
        .gap_3()
        .w_full()
        .min_w_0()
        .child(
            h_flex()
                .gap_3()
                .items_center()
                .justify_between()
                .flex_wrap()
                .child(if is_testing {
                    Button::new("btn-stop-mic-test")
                        .outline()
                        .icon(IconName::MicOff)
                        .label("Остановить")
                        .on_click(|_, window, cx| {
                            trigger_mic_test(window, cx);
                        })
                } else {
                    Button::new("btn-start-mic-test")
                        .outline()
                        .icon(IconName::Mic)
                        .label("Проверить микрофон")
                        .on_click(|_, window, cx| {
                            trigger_mic_test(window, cx);
                        })
                })
                .child(
                    Checkbox::new("chk-mic-loopback")
                        .checked(loopback)
                        .label("Слышать себя")
                        .on_change(|checked, _, cx| {
                            set_mic_loopback(*checked, cx);
                        }),
                ),
        )
        .child(meter)
        .into_any_element()
}

/// Camera preview viewport component for testing webcam video feed.
pub struct CameraPreviewView {
    pub preview: Option<Arc<RenderImage>>,
    pub is_active: bool,
    pub width: usize,
    pub height: usize,
    pub fps: u32,
}

impl Render for CameraPreviewView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let is_active = self.is_active;
        let preview = self.preview.clone();
        let width = self.width;
        let height = self.height;
        let fps = self.fps;

        v_flex().w_full().min_w_0().gap_2().child(
            div()
                .w_full()
                .h(rems(260. / 14.))
                .rounded(theme.radius_lg)
                .bg(theme.popover)
                .border_1()
                .border_color(theme.card_outline)
                .overflow_hidden()
                .relative()
                .child(if let Some(img_render) = preview.as_ref() {
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(img(ImageSource::Render(img_render.clone())).size_full())
                } else if is_active {
                    v_flex()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .child(
                            Icon::new(IconName::Video)
                                .size(theme.font_size * (32. / 14.))
                                .text_color(theme.muted_foreground),
                        )
                        .child(
                            div()
                                .text_base()
                                .font_medium()
                                .text_color(theme.foreground)
                                .child("Инициализация камеры…"),
                        )
                } else {
                    v_flex()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .child(
                            Icon::new(IconName::VideoOff)
                                .size(theme.font_size * (36. / 14.))
                                .text_color(theme.muted_foreground.opacity(0.6)),
                        )
                        .child(
                            div()
                                .text_base()
                                .font_medium()
                                .text_color(theme.muted_foreground)
                                .child("Камера выключена"),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(12. / 14.))
                                .text_color(theme.muted_foreground.opacity(0.7))
                                .child("Нажмите «Проверить камеру», чтобы начать предпросмотр"),
                        )
                })
                .when(is_active && preview.is_some(), |this| {
                    this.child(
                        h_flex()
                            .absolute()
                            .top(rems(10. / 14.))
                            .left(rems(10. / 14.))
                            .right(rems(10. / 14.))
                            .justify_between()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                h_flex()
                                    .gap_1_5()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(theme.background.opacity(0.85))
                                    .border_1()
                                    .border_color(theme.border.opacity(0.7))
                                    .child(
                                        div().size(rems(6. / 14.)).rounded_full().bg(theme.success),
                                    )
                                    .child(
                                        div()
                                            .text_size(gpui::rems(12. / 14.))
                                            .font_medium()
                                            .text_color(theme.foreground)
                                            .child("Предпросмотр"),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(theme.background.opacity(0.85))
                                    .border_1()
                                    .border_color(theme.border.opacity(0.7))
                                    .child(
                                        div()
                                            .text_size(gpui::rems(12. / 14.))
                                            .font_medium()
                                            .text_color(theme.muted_foreground)
                                            .child(format!("{width}x{height} · {fps} FPS")),
                                    ),
                            ),
                    )
                }),
        )
    }
}

pub(crate) fn render_camera_test_field(cx: &mut App) -> AnyElement {
    let (is_testing, existing_preview) = {
        let state = AudioTestState::global(cx);
        (state.is_testing_camera, state.camera_preview.clone())
    };

    let preview_entity = if let Some(existing) = existing_preview {
        existing
    } else {
        let p = cx.new(|_| CameraPreviewView {
            preview: None,
            is_active: false,
            width: 640,
            height: 480,
            fps: 30,
        });
        AudioTestState::global_mut(cx).camera_preview = Some(p.clone());
        p
    };

    let theme = cx.theme();
    let video_mode = Preferences::global(cx).video_quality;

    v_flex()
        .gap_3()
        .w_full()
        .min_w_0()
        .child(
            h_flex()
                .gap_3()
                .items_center()
                .justify_between()
                .flex_wrap()
                .child(if is_testing {
                    Button::new("btn-stop-camera-test")
                        .outline()
                        .icon(IconName::VideoOff)
                        .label("Остановить")
                        .on_click(|_, window, cx| {
                            trigger_camera_test(window, cx);
                        })
                } else {
                    Button::new("btn-start-camera-test")
                        .outline()
                        .icon(IconName::Video)
                        .label("Проверить камеру")
                        .on_click(|_, window, cx| {
                            trigger_camera_test(window, cx);
                        })
                })
                .child(
                    div()
                        .text_size(gpui::rems(12. / 14.))
                        .text_color(theme.muted_foreground)
                        .child(format!("Качество: {}", video_mode.label())),
                ),
        )
        .child(preview_entity)
        .into_any_element()
}

pub(crate) fn render_media_telemetry_field(cx: &App) -> AnyElement {
    let theme = cx.theme();
    let prefs = Preferences::global(cx);
    let channels_mode = prefs.audio_channels;
    let quality_mode = prefs.audio_quality;
    let video_mode = prefs.video_quality;
    let pipeline = &prefs.ffmpeg_filters;
    let is_ref = pipeline.is_reference();

    let channels_count = channels_mode.channels();
    let audio_bitrate = quality_mode.bitrate_bps(channels_count) / 1000;
    let (video_w, video_h) = video_mode.dimensions();
    let video_bitrate = video_mode.target_bitrate_kbps();

    v_flex()
        .w_full()
        .min_w_0()
        .gap_2_5()
        .child(
            h_flex()
                .w_full()
                .items_stretch()
                .flex_wrap()
                .gap_3()
                .child(
                    // Audio telemetry card
                    v_flex()
                        .flex_1()
                        .flex_basis(rems(240. / 14.))
                        .min_w_0()
                        .p_3()
                        .rounded(theme.radius_2xl)
                        .bg(theme.control_fill)
                        .border_1()
                        .border_color(theme.card_outline)
                        .gap_1_5()
                        .child(
                            h_flex()
                                .items_center()
                                .justify_between()
                                .flex_wrap()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(gpui::rems(12. / 14.))
                                        .font_semibold()
                                        .text_color(theme.foreground)
                                        .child("Исходящее аудио"),
                                )
                                .child(
                                    div()
                                        .px_1_5()
                                        .py_0p5()
                                        .rounded(theme.radius_sm)
                                        .bg(theme.muted)
                                        .text_size(gpui::rems(12. / 14.))
                                        .text_color(theme.foreground)
                                        .child(format!("{audio_bitrate} кбит/с")),
                                ),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(12. / 14.))
                                .text_color(theme.muted_foreground)
                                .child(format!(
                                    "Каналы: {} · Дискретизация: 48 кГц",
                                    if channels_count >= 2 {
                                        "Стерео (2 кан.)"
                                    } else {
                                        "Моно (1 кан.)"
                                    }
                                )),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(12. / 14.))
                                .text_color(theme.muted_foreground)
                                .child("Кодек: Opus (RFC 6716 · 20 мс)"),
                        ),
                )
                .child(
                    // Video telemetry card
                    v_flex()
                        .flex_1()
                        .flex_basis(rems(240. / 14.))
                        .min_w_0()
                        .p_3()
                        .rounded(theme.radius_2xl)
                        .bg(theme.control_fill)
                        .border_1()
                        .border_color(theme.card_outline)
                        .gap_1_5()
                        .child(
                            h_flex()
                                .items_center()
                                .justify_between()
                                .flex_wrap()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(gpui::rems(12. / 14.))
                                        .font_semibold()
                                        .text_color(theme.foreground)
                                        .child("Исходящее видео"),
                                )
                                .child(
                                    div()
                                        .px_1_5()
                                        .py_0p5()
                                        .rounded(theme.radius_sm)
                                        .bg(theme.muted)
                                        .text_size(gpui::rems(12. / 14.))
                                        .text_color(theme.foreground)
                                        .child(format!("{video_w}x{video_h}")),
                                ),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(12. / 14.))
                                .text_color(theme.muted_foreground)
                                .child(format!(
                                    "Кадры: 30 FPS · Битрейт: до {video_bitrate} кбит/с"
                                )),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(12. / 14.))
                                .text_color(theme.muted_foreground)
                                .child("Кодек: OpenH264 / VP8 (Hardware)"),
                        ),
                ),
        )
        .child(
            // Filtergraph bar
            h_flex()
                .w_full()
                .p_2_5()
                .rounded(theme.radius_2xl)
                .bg(theme.background)
                .border_1()
                .border_color(theme.card_outline)
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap_2()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(gpui::rems(12. / 14.))
                                .font_medium()
                                .text_color(theme.muted_foreground)
                                .child("FFmpeg цепочка:"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(gpui::rems(12. / 14.))
                                .text_color(if pipeline.enabled {
                                    theme.foreground
                                } else {
                                    theme.muted_foreground
                                })
                                .child(pipeline.to_filtergraph_desc()),
                        ),
                )
                .child(if is_ref {
                    div()
                        .px_2()
                        .py_0p5()
                        .rounded_full()
                        .bg(theme.muted)
                        .text_size(gpui::rems(12. / 14.))
                        .font_medium()
                        .text_color(theme.foreground)
                        .child("Эталонный профиль")
                } else {
                    div()
                        .px_2()
                        .py_0p5()
                        .rounded_full()
                        .bg(theme.muted)
                        .text_size(gpui::rems(12. / 14.))
                        .font_medium()
                        .text_color(theme.foreground)
                        .child("Пользовательский")
                }),
        )
        .into_any_element()
}
