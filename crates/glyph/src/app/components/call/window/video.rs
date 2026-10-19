use glyph_core::{AppCommand, CallPhase};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Icon, StyledExt, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, ImageSource, IntoElement, ParentElement, Styled, Window, div, img,
    prelude::*, px,
};

use super::CallView;
use super::helpers::{extract_initials, format_duration};

impl CallView {
    pub(super) fn render_video_call(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
            let is_screen_sharing = model.is_screen_sharing;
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
                        .child(if is_screen_sharing {
                            Icon::new(IconName::ScreenShare)
                                .size(px(12.))
                                .text_color(cx.theme().chart_bullish)
                        } else {
                            Icon::new(if camera_on { IconName::Video } else { IconName::VideoOff })
                                .size(px(12.))
                                .text_color(if camera_on {
                                    cx.theme().chart_bullish
                                } else {
                                    cx.theme().danger
                                })
                        }),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .gap_1()
                        .child(if is_screen_sharing {
                            Icon::new(IconName::ScreenShare)
                                .size(px(24.))
                                .text_color(cx.theme().primary)
                        } else {
                            Icon::new(if camera_on { IconName::Video } else { IconName::VideoOff })
                                .size(px(24.))
                                .text_color(if camera_on {
                                    cx.theme().primary
                                } else {
                                    cx.theme().muted_foreground
                                })
                        })
                        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(
                            if is_screen_sharing {
                                "Трансляция экрана"
                            } else if camera_on {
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
            } else if model.is_screen_sharing {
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
                            .bg(cx.theme().primary.opacity(0.15))
                            .border_2()
                            .border_color(cx.theme().primary)
                            .child(
                                Icon::new(IconName::ScreenShare)
                                    .size(px(40.))
                                    .text_color(cx.theme().primary),
                            ),
                    )
                    .child(
                        div()
                            .text_xl()
                            .font_bold()
                            .text_color(cx.theme().foreground)
                            .child("Вы демонстрируете экран"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child("Собеседник видит изображение вашего рабочего стола"),
                    )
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
                    .when(model.remote_is_screen_sharing, |el| {
                        el.child(div().text_xs().text_color(cx.theme().muted_foreground).child("·"))
                            .child(
                                h_flex()
                                    .gap_1()
                                    .items_center()
                                    .child(
                                        Icon::new(IconName::ScreenShare)
                                            .size(px(12.))
                                            .text_color(cx.theme().primary),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(cx.theme().primary)
                                            .child("Экран"),
                                    ),
                            )
                    })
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
                .child({
                    let cmd_screen = model.commands.clone();
                    let state_entity = self.model.clone();
                    let is_sharing = model.is_screen_sharing;
                    Button::new("screen-share")
                        .outline()
                        .icon(if is_sharing {
                            IconName::ScreenShareOff
                        } else {
                            IconName::ScreenShare
                        })
                        .label(if is_sharing { "Остановить" } else { "Экран" })
                        .tooltip(if is_sharing {
                            "Остановить демонстрацию экрана"
                        } else {
                            "Демонстрация экрана"
                        })
                        .on_click(move |_, _, cx| {
                            let next = !is_sharing;
                            state_entity.update(cx, |m, cx| {
                                m.is_screen_sharing = next;
                                cx.notify();
                            });
                            let _ =
                                cmd_screen.try_send(AppCommand::SetScreenShare { enabled: next });
                        })
                })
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

        v_flex()
            .flex_1()
            .size_full()
            .p_4()
            .gap_4()
            .child(main_video_stage)
            .child(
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
            .into_any_element()
    }
}
