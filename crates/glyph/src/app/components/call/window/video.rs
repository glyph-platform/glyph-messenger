use glyph_core::{AppCommand, CallPhase};
use glyph_ui::IconName;
use glyph_ui::button::{Button, ButtonVariants};
use glyph_ui::{ActiveTheme, Icon, StyledExt, h_flex, v_flex};
use gpui::{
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
        let participant_label =
            format!("{} · Участников: {}", model.peer_name, phase.participants().len().max(1) + 1,);
        let mut other_videos = model
            .remote_videos
            .iter()
            .filter(|(peer, _)| Some(**peer) != phase.peer())
            .collect::<Vec<_>>();
        other_videos.sort_by_key(|(peer, _)| **peer);
        let remote_gallery = h_flex()
            .absolute()
            .bottom(px(12.))
            .left(px(12.))
            .right(px(12.))
            .gap_2()
            .children(other_videos.into_iter().map(|(peer, frame)| {
                div()
                    .relative()
                    .w(px(144.))
                    .h(px(88.))
                    .flex_shrink_0()
                    .rounded_lg()
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().background)
                    .overflow_hidden()
                    .child(img(ImageSource::Render(frame.clone())).size_full())
                    .child(
                        div()
                            .absolute()
                            .bottom(px(4.))
                            .left(px(4.))
                            .px_1()
                            .rounded_sm()
                            .bg(cx.theme().background.opacity(0.85))
                            .text_xs()
                            .child(peer.fmt_short()),
                    )
            }))
            .into_any_element();
        let shared_media_panel = model
            .shared_media
            .as_ref()
            .map(|sync| self.render_shared_media_controls(sync, &phase, cx))
            .unwrap_or_else(|| div().into_any_element());
        let shared_media_video = model.shared_media_video.clone();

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
            .child(if let Some(media_img) = &shared_media_video {
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(img(ImageSource::Render(media_img.clone())).size_full())
            } else if let Some(remote_img) = &model.remote_video {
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
                            .child(participant_label),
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
            .child(remote_gallery)
            .child(if shared_media_video.is_some() {
                if let Some(camera_img) = &model.remote_video {
                    div()
                        .absolute()
                        .bottom(px(18.))
                        .right(px(18.))
                        .w(px(208.))
                        .h(px(132.))
                        .rounded_xl()
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(cx.theme().background)
                        .overflow_hidden()
                        .shadow_xl()
                        .child(img(ImageSource::Render(camera_img.clone())).size_full())
                        .child(
                            div()
                                .absolute()
                                .bottom(px(6.))
                                .left(px(6.))
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .bg(cx.theme().background.opacity(0.86))
                                .text_xs()
                                .child(if model.remote_is_screen_sharing {
                                    "Экран".to_string()
                                } else {
                                    model.peer_name.clone()
                                }),
                        )
                } else {
                    div()
                }
            } else {
                div()
            })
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
            let cmd_camera = model.commands.clone();
            let state_entity = self.model.clone();
            let cam_enabled = model.local_camera_enabled;
            let overlay_enabled = model.screen_camera_overlay_enabled;
            let camera_position = model.screen_camera_position;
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
                            let next = !cam_enabled;
                            state_entity.update(cx, |m, cx| {
                                m.local_camera_enabled = next;
                                cx.notify();
                            });
                            let _ =
                                cmd_camera.try_send(AppCommand::SetCameraEnabled { enabled: next });
                        }),
                )
                .when(model.is_screen_sharing, |el| {
                    let cmd = model.commands.clone();
                    let state = self.model.clone();
                    el.child(
                        Button::new("screen-camera-overlay")
                            .outline()
                            .icon(IconName::PictureInPicture)
                            .label(if overlay_enabled {
                                "Камера поверх экрана"
                            } else {
                                "Добавить камеру"
                            })
                            .tooltip("Встроить камеру в трансляцию экрана")
                            .on_click(move |_, _, cx| {
                                let enabled = !overlay_enabled;
                                state.update(cx, |m, cx| {
                                    m.screen_camera_overlay_enabled = enabled;
                                    if enabled {
                                        m.local_camera_enabled = true;
                                    }
                                    cx.notify();
                                });
                                let _ = cmd.try_send(AppCommand::SetScreenShareCameraOverlay {
                                    enabled,
                                    position: camera_position,
                                });
                            }),
                    )
                })
                .when(model.is_screen_sharing && cfg!(target_os = "windows"), |el| {
                    let cmd = model.commands.clone();
                    let state = self.model.clone();
                    let enabled = model.system_audio_share_enabled;
                    el.child(
                        Button::new("system-audio-share")
                            .outline()
                            .icon(if enabled { IconName::Volume2 } else { IconName::VolumeX })
                            .label(if enabled {
                                "Звук системы в эфире"
                            } else {
                                "Добавить звук системы"
                            })
                            .tooltip("Передавать звук с устройства вместе с экраном")
                            .on_click(move |_, _, cx| {
                                let enabled = !enabled;
                                state.update(cx, |m, cx| {
                                    m.system_audio_share_enabled = enabled;
                                    cx.notify();
                                });
                                let _ = cmd.try_send(AppCommand::SetSystemAudioShare { enabled });
                            }),
                    )
                })
                .when(model.is_screen_sharing && overlay_enabled, |el| {
                    let cmd = model.commands.clone();
                    let state = self.model.clone();
                    el.child(
                        Button::new("screen-camera-position")
                            .outline()
                            .icon(IconName::Move)
                            .label(camera_position.label())
                            .tooltip("Переместить камеру в другой угол")
                            .on_click(move |_, _, cx| {
                                let position = camera_position.next();
                                state.update(cx, |m, cx| {
                                    m.screen_camera_position = position;
                                    cx.notify();
                                });
                                let _ = cmd.try_send(AppCommand::SetScreenShareCameraOverlay {
                                    enabled: true,
                                    position,
                                });
                            }),
                    )
                })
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
                                if !next {
                                    m.system_audio_share_enabled = false;
                                }
                                cx.notify();
                            });
                            if !next {
                                let _ = cmd_screen
                                    .try_send(AppCommand::SetSystemAudioShare { enabled: false });
                            }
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
            .child(shared_media_panel)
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
