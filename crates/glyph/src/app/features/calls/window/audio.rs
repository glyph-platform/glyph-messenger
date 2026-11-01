use glyph_core::{AppCommand, CallPhase};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, Styled, Window, div, img, prelude::*, px,
};
use lawn_ui::IconName;
use lawn_ui::button::Button;
use lawn_ui::{ActiveTheme, StyledExt, h_flex, v_flex};

use super::CallView;
use super::helpers::{extract_initials, format_duration};

impl CallView {
    pub(super) fn render_audio_call(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let model = self.model.read(cx).clone();
        let phase = model.phase.clone();
        let is_active = matches!(phase, CallPhase::Active { .. });
        let is_outgoing = matches!(phase, CallPhase::Outgoing { .. });
        let is_incoming = matches!(phase, CallPhase::Incoming { .. });
        let is_ended = model.ended_message.is_some() || phase.is_idle();
        let participant_count = phase.participants().len().max(1) + 1;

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
                .child(format!("В разговоре · Участников: {participant_count} · E2E защита"))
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

        let radio_waiting =
            crate::prefs::Preferences::global(cx).radio_key.is_some() && !self.radio_held;
        let soundwave = if is_active && !muted && !radio_waiting {
            let t = model.elapsed_seconds as f32;
            let h1 = 6.0 + (t * 2.1).sin().abs() * 12.0;
            let h2 = 8.0 + (t * 2.7 + 1.0).sin().abs() * 14.0;
            let h3 = 10.0 + (t * 1.9 + 2.0).sin().abs() * 12.0;
            let h4 = 8.0 + (t * 2.5 + 3.0).sin().abs() * 14.0;
            let h5 = 6.0 + (t * 2.2 + 4.0).sin().abs() * 12.0;
            let h6 = 5.0 + (t * 1.8 + 5.0).sin().abs() * 10.0;

            h_flex()
                .gap_1()
                .items_center()
                .h(px(24.))
                .child(div().w(px(3.)).h(px(h1)).rounded_full().bg(cx.theme().primary))
                .child(div().w(px(3.)).h(px(h2)).rounded_full().bg(cx.theme().primary))
                .child(div().w(px(3.)).h(px(h3)).rounded_full().bg(cx.theme().primary))
                .child(div().w(px(3.)).h(px(h4)).rounded_full().bg(cx.theme().primary))
                .child(div().w(px(3.)).h(px(h5)).rounded_full().bg(cx.theme().primary))
                .child(div().w(px(3.)).h(px(h6)).rounded_full().bg(cx.theme().primary))
        } else if is_active {
            h_flex()
                .gap_1()
                .items_center()
                .h(px(24.))
                .child(
                    div()
                        .w(px(3.))
                        .h(px(4.))
                        .rounded_full()
                        .bg(cx.theme().muted_foreground.opacity(0.5)),
                )
                .child(
                    div()
                        .w(px(3.))
                        .h(px(4.))
                        .rounded_full()
                        .bg(cx.theme().muted_foreground.opacity(0.5)),
                )
                .child(
                    div()
                        .w(px(3.))
                        .h(px(4.))
                        .rounded_full()
                        .bg(cx.theme().muted_foreground.opacity(0.5)),
                )
                .child(
                    div()
                        .w(px(3.))
                        .h(px(4.))
                        .rounded_full()
                        .bg(cx.theme().muted_foreground.opacity(0.5)),
                )
                .child(
                    div()
                        .w(px(3.))
                        .h(px(4.))
                        .rounded_full()
                        .bg(cx.theme().muted_foreground.opacity(0.5)),
                )
                .child(
                    div()
                        .w(px(3.))
                        .h(px(4.))
                        .rounded_full()
                        .bg(cx.theme().muted_foreground.opacity(0.5)),
                )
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
            let cmd_screen = model.commands.clone();
            let state_entity = self.model.clone();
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
                    Button::new("audio-screen-share")
                        .outline()
                        .icon(IconName::ScreenShare)
                        .label("Экран")
                        .tooltip("Начать демонстрацию экрана")
                        .on_click(move |_, _, cx| {
                            state_entity.update(cx, |m, cx| {
                                m.is_screen_sharing = true;
                                cx.notify();
                            });
                            let _ =
                                cmd_screen.try_send(AppCommand::SetScreenShare { enabled: true });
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
                (st.audio_tx_bitrate_kbps, st.audio_rx_loss_percent, st.audio_jitter_ms)
            } else {
                let default_kbps =
                    (prefs.audio_quality.bitrate_bps(channels_mode.channels()) / 1000) as u32;
                (default_kbps, 0.0, 0)
            };

            let channels_label = match channels_mode {
                glyph_protocol::AudioChannelsMode::Stereo => "Стерео (2 кан.)",
                _ => "Моно (1 кан.)",
            };

            let mic_label = if prefs.audio_input_device == "default" {
                "по умолчанию".to_string()
            } else {
                prefs.audio_input_device.clone()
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
                                .child(
                                    div().size(px(6.)).rounded_full().bg(cx.theme().chart_bullish),
                                )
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
                                .text_color(if loss_pct > 2.0 {
                                    cx.theme().warning
                                } else {
                                    cx.theme().muted_foreground
                                })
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
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .text_xs()
                                .text_color(if prefs.ffmpeg_filters.enabled {
                                    cx.theme().primary
                                } else {
                                    cx.theme().muted_foreground
                                })
                                .child(format!("FFmpeg: {filter_desc}")),
                        )
                        .child(div().text_xs().text_color(cx.theme().muted_foreground).child("·"))
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("Микрофон: {mic_label}")),
                        ),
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
            .into_any_element()
    }
}
