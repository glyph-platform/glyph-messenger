use std::path::PathBuf;
use std::time::Duration;

use std::sync::Arc;

use glyph_core::{AppCommand, CallPhase};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Icon, Root, StyledExt, TitleBar, h_flex, v_flex};
use gpui_kit::{
    App, Bounds, Context, Entity, ImageSource, IntoElement, ParentElement, Render, RenderImage,
    Styled, Subscription, Window, WindowBounds, WindowHandle, WindowOptions, div, img, prelude::*,
    px,
};
use image::{Frame, RgbaImage};
use tokio::sync::mpsc;

#[derive(Clone)]
pub struct CallViewModel {
    pub phase: CallPhase,
    pub peer_name: String,
    pub peer_short: String,
    pub peer_avatar: Option<PathBuf>,
    pub elapsed_seconds: u64,
    pub local_camera_enabled: bool,
    pub ended_message: Option<String>,
    pub commands: mpsc::Sender<AppCommand>,
    pub remote_video: Option<Arc<RenderImage>>,
    pub stats: Option<glyph_protocol::CallMediaStats>,
}

impl CallViewModel {
    pub fn update_remote_frame(&mut self, width: u32, height: u32, rgba: Vec<u8>) {
        if let Some(img) = RgbaImage::from_raw(width, height, rgba) {
            let frame = Frame::new(img);
            let render_img = RenderImage::new(vec![frame]);
            self.remote_video = Some(Arc::new(render_img));
        }
    }
}

pub struct CallView {
    pub model: Entity<CallViewModel>,
    _observe_sub: Subscription,
    _timer_task: Option<gpui_kit::Task<()>>,
}

impl CallView {
    pub fn new(model: Entity<CallViewModel>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let observe_sub = cx.observe(&model, |this, model, cx| {
            let phase = model.read(cx).phase.clone();
            if matches!(phase, CallPhase::Active { .. }) && this._timer_task.is_none() {
                this.start_timer(cx);
            } else if !matches!(phase, CallPhase::Active { .. }) {
                this._timer_task = None;
            }
            cx.notify();
        });

        let mut view = Self { model, _observe_sub: observe_sub, _timer_task: None };

        if matches!(view.model.read(cx).phase, CallPhase::Active { .. }) {
            view.start_timer(cx);
        }

        view
    }

    fn start_timer(&mut self, cx: &mut Context<Self>) {
        self._timer_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let active = this.update(cx, |this, cx| {
                    if matches!(this.model.read(cx).phase, CallPhase::Active { .. }) {
                        this.model.update(cx, |m, cx| {
                            m.elapsed_seconds += 1;
                            cx.notify();
                        });
                        true
                    } else {
                        false
                    }
                });
                if !active.unwrap_or(false) {
                    break;
                }
            }
        }));
    }

    fn render_audio_call(&self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = self.model.read(cx).clone();
        let phase = model.phase.clone();
        let is_active = matches!(phase, CallPhase::Active { .. });
        let is_outgoing = matches!(phase, CallPhase::Outgoing { .. });
        let is_incoming = matches!(phase, CallPhase::Incoming { .. });
        let is_ended = model.ended_message.is_some() || phase.is_idle();

        let muted = match &phase {
            CallPhase::Active { muted, .. } => *muted,
            _ => false,
        };

        let status_badge = if is_ended {
            let msg = model.ended_message.clone().unwrap_or_else(|| "Звонок завершён".into());
            div()
                .px_3()
                .py_1()
                .rounded_full()
                .bg(cx.theme().danger.opacity(0.15))
                .text_sm()
                .text_color(cx.theme().danger)
                .child(msg)
        } else if is_active {
            div()
                .px_3()
                .py_1()
                .rounded_full()
                .bg(cx.theme().chart_bullish.opacity(0.15))
                .text_sm()
                .font_medium()
                .text_color(cx.theme().chart_bullish)
                .child("В разговоре · E2E защита")
        } else if is_outgoing {
            div()
                .px_3()
                .py_1()
                .rounded_full()
                .bg(cx.theme().muted)
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("Исходящий звонок · Вызов…")
        } else {
            div()
                .px_3()
                .py_1()
                .rounded_full()
                .bg(cx.theme().primary.opacity(0.15))
                .text_sm()
                .font_medium()
                .text_color(cx.theme().primary)
                .child("Входящий аудиозвонок…")
        };

        let avatar_el = if let Some(path) = &model.peer_avatar {
            div()
                .size(px(104.))
                .rounded_full()
                .overflow_hidden()
                .border_2()
                .border_color(cx.theme().primary)
                .child(img(path.clone()).size_full())
        } else {
            let initials = extract_initials(&model.peer_name);
            div()
                .size(px(104.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(cx.theme().secondary)
                .border_2()
                .border_color(cx.theme().primary)
                .child(div().text_3xl().font_bold().text_color(cx.theme().primary).child(initials))
        };

        let soundwave = if is_active && !muted {
            h_flex()
                .gap_1()
                .items_center()
                .h(px(24.))
                .child(div().w(px(3.)).h(px(8.)).rounded_full().bg(cx.theme().primary))
                .child(div().w(px(3.)).h(px(18.)).rounded_full().bg(cx.theme().primary))
                .child(div().w(px(3.)).h(px(12.)).rounded_full().bg(cx.theme().primary))
                .child(div().w(px(3.)).h(px(22.)).rounded_full().bg(cx.theme().primary))
                .child(div().w(px(3.)).h(px(16.)).rounded_full().bg(cx.theme().primary))
                .child(div().w(px(3.)).h(px(6.)).rounded_full().bg(cx.theme().primary))
        } else {
            h_flex().h(px(24.))
        };

        let duration_text = if is_active {
            div()
                .text_2xl()
                .font_bold()
                .text_color(cx.theme().foreground)
                .child(format_duration(model.elapsed_seconds))
        } else {
            div()
        };

        let controls = if is_incoming {
            let cmd_accept = model.commands.clone();
            let cmd_reject = model.commands.clone();
            h_flex()
                .gap_6()
                .items_center()
                .justify_center()
                .child(
                    Button::new("accept")
                        .primary()
                        .icon(IconName::Phone)
                        .label("Ответить")
                        .on_click(move |_, _, _| {
                            let _ = cmd_accept.try_send(AppCommand::AcceptCall);
                        }),
                )
                .child(
                    Button::new("reject")
                        .danger()
                        .icon(IconName::PhoneOff)
                        .label("Отклонить")
                        .on_click(move |_, window, _| {
                            let _ = cmd_reject.try_send(AppCommand::RejectCall);
                            window.remove_window();
                        }),
                )
                .into_any_element()
        } else if is_outgoing {
            let cmd = model.commands.clone();
            h_flex()
                .justify_center()
                .child(
                    Button::new("hangup")
                        .danger()
                        .icon(IconName::PhoneOff)
                        .label("Завершить")
                        .on_click(move |_, window, _| {
                            let _ = cmd.try_send(AppCommand::HangupCall);
                            window.remove_window();
                        }),
                )
                .into_any_element()
        } else if is_active {
            let cmd_mute = model.commands.clone();
            let cmd_hangup = model.commands.clone();
            let cmd_filters = model.commands.clone();
            h_flex()
                .gap_3()
                .items_center()
                .justify_center()
                .child(
                    Button::new("mute")
                        .outline()
                        .icon(if muted { IconName::MicOff } else { IconName::Mic })
                        .label(if muted {
                            "Вкл. микрофон"
                        } else {
                            "Выкл. микрофон"
                        })
                        .on_click(move |_, _, _| {
                            let _ = cmd_mute.try_send(AppCommand::MuteCall { muted: !muted });
                        }),
                )
                .child(
                    Button::new("call-filters")
                        .outline()
                        .icon(IconName::SlidersHorizontal)
                        .label("Фильтры")
                        .tooltip("Настройка аудио-фильтров FFmpeg")
                        .on_click(move |_, window, cx| {
                            crate::app::dialogs::ffmpeg_filters::open_ffmpeg_filters_dialog(
                                cmd_filters.clone(),
                                window,
                                cx,
                            );
                        }),
                )
                .child(
                    Button::new("hangup")
                        .danger()
                        .icon(IconName::PhoneOff)
                        .label("Завершить")
                        .on_click(move |_, window, _| {
                            let _ = cmd_hangup.try_send(AppCommand::HangupCall);
                            window.remove_window();
                        }),
                )
                .into_any_element()
        } else {
            h_flex()
                .justify_center()
                .child(Button::new("close").outline().label("Закрыть").on_click(|_, window, _| {
                    window.remove_window();
                }))
                .into_any_element()
        };

        let stats_hud = if is_active {
            let prefs = crate::prefs::Preferences::global(cx);
            let channels_mode = prefs.audio_channels;
            let filter_desc = prefs.ffmpeg_filters.to_filtergraph_desc();

            let (tx_kbps, loss_pct, jitter_ms) = if let Some(st) = &model.stats {
                (
                    st.audio_tx_bitrate_kbps,
                    st.audio_rx_loss_percent,
                    st.audio_jitter_ms,
                )
            } else {
                let default_kbps = (prefs.audio_quality.bitrate_bps(channels_mode.channels()) / 1000) as u32;
                (default_kbps, 0.0, 40)
            };

            let channels_label = match channels_mode {
                glyph_protocol::AudioChannelsMode::Stereo => "Стерео (2 кан.)",
                _ => "Моно (1 кан.)",
            };

            v_flex()
                .gap_1()
                .px_3()
                .py_1_5()
                .rounded_lg()
                .bg(cx.theme().muted.opacity(0.35))
                .border_1()
                .border_color(cx.theme().border)
                .items_center()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .child(div().size(px(6.)).rounded_full().bg(cx.theme().chart_bullish))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(cx.theme().foreground)
                                        .child(format!("TX {tx_kbps} кбит/с")),
                                ),
                        )
                        .child(div().text_xs().text_color(cx.theme().muted_foreground).child("·"))
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(cx.theme().muted_foreground)
                                .child(channels_label),
                        )
                        .child(div().text_xs().text_color(cx.theme().muted_foreground).child("·"))
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(if loss_pct > 2.0 { cx.theme().warning } else { cx.theme().muted_foreground })
                                .child(format!("Потери: {loss_pct:.1}%")),
                        )
                        .child(div().text_xs().text_color(cx.theme().muted_foreground).child("·"))
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("{jitter_ms} мс")),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(if prefs.ffmpeg_filters.enabled { cx.theme().primary } else { cx.theme().muted_foreground })
                        .child(format!("FFmpeg: {filter_desc}")),
                )
        } else {
            v_flex()
        };

        v_flex()
            .flex_1()
            .size_full()
            .items_center()
            .justify_between()
            .py_8()
            .px_6()
            .child(
                v_flex()
                    .gap_3()
                    .items_center()
                    .child(avatar_el)
                    .child(
                        div()
                            .text_2xl()
                            .font_bold()
                            .text_color(cx.theme().foreground)
                            .child(model.peer_name),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("@{}", model.peer_short)),
                    )
                    .child(status_badge),
            )
            .child(
                v_flex()
                    .gap_2()
                    .items_center()
                    .child(duration_text)
                    .child(soundwave)
                    .when(is_active, |el| el.child(stats_hud)),
            )
            .child(controls)
    }

    fn render_video_call(&self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = self.model.read(cx).clone();
        let phase = model.phase.clone();
        let is_active = matches!(phase, CallPhase::Active { .. });
        let is_incoming = matches!(phase, CallPhase::Incoming { .. });
        let is_outgoing = matches!(phase, CallPhase::Outgoing { .. });
        let _is_ended = model.ended_message.is_some() || phase.is_idle();

        let muted = match &phase {
            CallPhase::Active { muted, .. } => *muted,
            _ => false,
        };

        let status_label = if let Some(msg) = &model.ended_message {
            msg.clone()
        } else if is_active {
            "В разговоре".to_string()
        } else if is_incoming {
            "Входящий видеозвонок…".to_string()
        } else {
            "Вызов…".to_string()
        };

        // Self-view PiP box
        let pip_box = {
            let camera_on = model.local_camera_enabled;
            v_flex()
                .absolute()
                .top(px(16.))
                .right(px(16.))
                .w(px(160.))
                .h(px(110.))
                .rounded_xl()
                .bg(cx.theme().background.opacity(0.92))
                .border_1()
                .border_color(cx.theme().border)
                .shadow_xl()
                .p_2()
                .justify_between()
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().foreground)
                                .child("Вы"),
                        )
                        .child(
                            Icon::new(if camera_on { IconName::Video } else { IconName::VideoOff })
                                .size(px(12.))
                                .text_color(if camera_on {
                                    cx.theme().chart_bullish
                                } else {
                                    cx.theme().danger
                                }),
                        ),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .gap_1()
                        .child(
                            Icon::new(if camera_on { IconName::Video } else { IconName::VideoOff })
                                .size(px(24.))
                                .text_color(if camera_on {
                                    cx.theme().primary
                                } else {
                                    cx.theme().muted_foreground
                                }),
                        )
                        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(
                            if camera_on {
                                "Камера вкл."
                            } else {
                                "Камера выкл."
                            },
                        )),
                )
        };

        // Video viewport (remote participant)
        let main_video_stage = v_flex()
            .flex_1()
            .size_full()
            .relative()
            .rounded_xl()
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().border)
            .overflow_hidden()
            .child(if let Some(remote_img) = &model.remote_video {
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(img(ImageSource::Render(remote_img.clone())).size_full())
            } else {
                v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(
                        div()
                            .size(px(88.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(cx.theme().secondary)
                            .border_2()
                            .border_color(cx.theme().primary)
                            .child(
                                div()
                                    .text_3xl()
                                    .font_bold()
                                    .text_color(cx.theme().primary)
                                    .child(extract_initials(&model.peer_name)),
                            ),
                    )
                    .child(
                        div()
                            .text_xl()
                            .font_bold()
                            .text_color(cx.theme().foreground)
                            .child(model.peer_name.clone()),
                    )
                    .child(
                        div().text_sm().text_color(cx.theme().muted_foreground).child(status_label),
                    )
            })
            .child(
                // Top-left overlay info
                h_flex()
                    .absolute()
                    .top(px(16.))
                    .left(px(16.))
                    .gap_2()
                    .items_center()
                    .px_3()
                    .py_1()
                    .rounded_lg()
                    .bg(cx.theme().background.opacity(0.85))
                    .border_1()
                    .border_color(cx.theme().border)
                    .child(div().size(px(8.)).rounded_full().bg(if is_active {
                        cx.theme().chart_bullish
                    } else {
                        cx.theme().warning
                    }))
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child(model.peer_name),
                    )
                    .when(is_active, |el| {
                        let stats_summary = if let Some(st) = &model.stats {
                            let w = st.video_rx_width.max(st.video_tx_width);
                            let h = st.video_rx_height.max(st.video_tx_height);
                            let fps = st.video_rx_fps.max(st.video_tx_fps);
                            let total_kbps = st.video_tx_bitrate_kbps + st.audio_tx_bitrate_kbps;
                            if w > 0 && h > 0 {
                                format!("· {w}x{h} @ {fps} FPS · {total_kbps} кбит/с")
                            } else {
                                format!("· {total_kbps} кбит/с")
                            }
                        } else {
                            String::new()
                        };

                        el.child(div().text_xs().text_color(cx.theme().muted_foreground).child("·"))
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().primary)
                                    .child(format_duration(model.elapsed_seconds)),
                            )
                            .when(!stats_summary.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(stats_summary),
                                )
                            })
                    }),
            )
            .child(pip_box);

        // Video bottom controls
        let controls = if is_incoming {
            let cmd_accept = model.commands.clone();
            let cmd_reject = model.commands.clone();
            h_flex()
                .gap_6()
                .items_center()
                .justify_center()
                .child(
                    Button::new("accept_video")
                        .primary()
                        .icon(IconName::Video)
                        .label("Ответить с видео")
                        .on_click(move |_, _, _| {
                            let _ = cmd_accept.try_send(AppCommand::AcceptCall);
                        }),
                )
                .child(
                    Button::new("reject")
                        .danger()
                        .icon(IconName::PhoneOff)
                        .label("Отклонить")
                        .on_click(move |_, window, _| {
                            let _ = cmd_reject.try_send(AppCommand::RejectCall);
                            window.remove_window();
                        }),
                )
                .into_any_element()
        } else if is_outgoing {
            let cmd = model.commands.clone();
            h_flex()
                .justify_center()
                .child(
                    Button::new("hangup")
                        .danger()
                        .icon(IconName::PhoneOff)
                        .label("Завершить")
                        .on_click(move |_, window, _| {
                            let _ = cmd.try_send(AppCommand::HangupCall);
                            window.remove_window();
                        }),
                )
                .into_any_element()
        } else if is_active {
            let cmd_mute = model.commands.clone();
            let cmd_hangup = model.commands.clone();
            let state_entity = self.model.clone();
            let cam_enabled = model.local_camera_enabled;
            h_flex()
                .gap_4()
                .items_center()
                .justify_center()
                .child(
                    Button::new("mute")
                        .outline()
                        .icon(if muted { IconName::MicOff } else { IconName::Mic })
                        .label(if muted {
                            "Вкл. микрофон"
                        } else {
                            "Выкл. микрофон"
                        })
                        .on_click(move |_, _, _| {
                            let _ = cmd_mute.try_send(AppCommand::MuteCall { muted: !muted });
                        }),
                )
                .child(
                    Button::new("camera")
                        .outline()
                        .icon(if cam_enabled { IconName::Video } else { IconName::VideoOff })
                        .label(if cam_enabled {
                            "Выкл. камеру"
                        } else {
                            "Вкл. камеру"
                        })
                        .on_click(move |_, _, cx| {
                            state_entity.update(cx, |m, cx| {
                                m.local_camera_enabled = !m.local_camera_enabled;
                                cx.notify();
                            });
                        }),
                )
                .child(
                    Button::new("video-call-filters")
                        .outline()
                        .icon(IconName::SlidersHorizontal)
                        .label("Фильтры")
                        .tooltip("Настройка аудио-фильтров FFmpeg")
                        .on_click({
                            let cmd = model.commands.clone();
                            move |_, window, cx| {
                                crate::app::dialogs::ffmpeg_filters::open_ffmpeg_filters_dialog(
                                    cmd.clone(),
                                    window,
                                    cx,
                                );
                            }
                        }),
                )
                .child(
                    Button::new("hangup")
                        .danger()
                        .icon(IconName::PhoneOff)
                        .label("Завершить")
                        .on_click(move |_, window, _| {
                            let _ = cmd_hangup.try_send(AppCommand::HangupCall);
                            window.remove_window();
                        }),
                )
                .into_any_element()
        } else {
            h_flex()
                .justify_center()
                .child(Button::new("close").outline().label("Закрыть").on_click(|_, window, _| {
                    window.remove_window();
                }))
                .into_any_element()
        };

        v_flex().flex_1().size_full().p_4().gap_4().child(main_video_stage).child(
            h_flex().w_full().justify_center().child(
                h_flex()
                    .px_6()
                    .py_2()
                    .rounded_2xl()
                    .bg(cx.theme().background)
                    .border_1()
                    .border_color(cx.theme().border)
                    .shadow_lg()
                    .child(controls),
            ),
        )
    }
}

impl Render for CallView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_video = self.model.read(cx).phase.is_video();
        let cmd = self.model.read(cx).commands.clone();
        let phase = self.model.read(cx).phase.clone();

        let title_str = if is_video {
            "GLYPH · ВИДЕОЗВОНОК"
        } else {
            "GLYPH · АУДИОЗВОНОК"
        };

        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                TitleBar::new()
                    .on_close_window(move |_, window, _| {
                        match &phase {
                            CallPhase::Incoming { .. } => {
                                let _ = cmd.try_send(AppCommand::RejectCall);
                            }
                            CallPhase::Outgoing { .. } | CallPhase::Active { .. } => {
                                let _ = cmd.try_send(AppCommand::HangupCall);
                            }
                            _ => {}
                        }
                        window.remove_window();
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .h_full()
                            .items_center()
                            .px_3()
                            .gap_2()
                            .child(
                                Icon::new(if is_video { IconName::Video } else { IconName::Phone })
                                    .size(px(14.))
                                    .text_color(cx.theme().primary),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().primary)
                                    .child(title_str),
                            ),
                    ),
            )
            .child(if is_video {
                self.render_video_call(window, cx).into_any_element()
            } else {
                self.render_audio_call(window, cx).into_any_element()
            })
            .children(Root::render_notification_layer(window, cx))
    }
}

pub fn open_call_window(
    cx: &mut App,
    model: Entity<CallViewModel>,
) -> gpui_kit::Result<WindowHandle<Root>> {
    let is_video = model.read(cx).phase.is_video();
    let (width, height) = if is_video { (px(760.), px(540.)) } else { (px(440.), px(540.)) };
    let bounds = Bounds::centered(None, gpui_kit::size(width, height), cx);
    let min_size = if is_video {
        gpui_kit::size(px(520.), px(420.))
    } else {
        gpui_kit::size(px(360.), px(460.))
    };

    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(min_size),
            ..TitleBar::window_options()
        },
        |window, cx| {
            crate::prefs::Preferences::global(cx).clone().apply(Some(window), cx);
            let model_clone = model.clone();
            window.on_window_should_close(cx, move |_, cx| {
                let m = model_clone.read(cx);
                match &m.phase {
                    CallPhase::Incoming { .. } => {
                        let _ = m.commands.try_send(AppCommand::RejectCall);
                    }
                    CallPhase::Outgoing { .. } | CallPhase::Active { .. } => {
                        let _ = m.commands.try_send(AppCommand::HangupCall);
                    }
                    _ => {}
                }
                true
            });
            let view = cx.new(|cx| CallView::new(model, window, cx));
            window.activate_window();
            cx.new(|cx| Root::new(view, window, cx))
        },
    )
}

fn format_duration(seconds: u64) -> String {
    let mins = seconds / 60;
    let secs = seconds % 60;
    if mins < 60 {
        format!("{mins:02}:{secs:02}")
    } else {
        let hours = mins / 60;
        let mins = mins % 60;
        format!("{hours:02}:{mins:02}:{secs:02}")
    }
}

fn extract_initials(name: &str) -> String {
    let mut initials = String::new();
    let parts: Vec<&str> = name.split_whitespace().collect();
    if parts.len() >= 2 {
        if let Some(c) = parts[0].chars().next() {
            initials.push(c);
        }
        if let Some(c) = parts[1].chars().next() {
            initials.push(c);
        }
    } else if let Some(first) = parts.first() {
        for c in first.chars().take(2) {
            initials.push(c);
        }
    }
    if initials.is_empty() {
        initials = "?".into();
    }
    initials.to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_duration() {
        assert_eq!(format_duration(0), "00:00");
        assert_eq!(format_duration(9), "00:09");
        assert_eq!(format_duration(59), "00:59");
        assert_eq!(format_duration(60), "01:00");
        assert_eq!(format_duration(75), "01:15");
        assert_eq!(format_duration(3599), "59:59");
        assert_eq!(format_duration(3600), "01:00:00");
        assert_eq!(format_duration(3665), "01:01:05");
    }

    #[test]
    fn test_extract_initials() {
        assert_eq!(extract_initials("Иван Иванов"), "ИИ");
        assert_eq!(extract_initials("Alice"), "AL");
        assert_eq!(extract_initials("Bob"), "BO");
        assert_eq!(extract_initials("John Smith Doe"), "JS");
        assert_eq!(extract_initials(""), "?");
        assert_eq!(extract_initials("   "), "?");
    }
}
