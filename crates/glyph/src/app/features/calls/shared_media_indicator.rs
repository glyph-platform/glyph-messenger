use glyph_core::{AppCommand, SharedMediaPhase};
use glyph_protocol::{CallMediaAction, unix_now_ms};
use gpui::{
    AnyElement, Context, ImageSource, IntoElement, ParentElement, Styled, div, img, prelude::*, px,
};
use lawn_ui::button::Button;
use lawn_ui::{ActiveTheme, Icon, IconName, h_flex, v_flex};

use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn render_shared_media_indicator(&self, cx: &mut Context<Self>) -> AnyElement {
        let phase = self.state().shared_media_session.clone();
        if phase.is_idle() {
            return div().into_any_element();
        }

        let peer_name = phase
            .peer()
            .map(|peer| {
                self.state()
                    .contacts
                    .iter()
                    .find(|contact| contact.endpoint_id == peer)
                    .map(|contact| contact.display_name.clone())
                    .unwrap_or_else(|| peer.fmt_short())
            })
            .unwrap_or_default();
        let model = self.store.call_model.read(cx);
        let video = model.shared_media_video.clone();
        let sync =
            model.shared_media.clone().filter(|sync| phase.session_id() == Some(sync.call_id));
        let tracks = sync
            .as_ref()
            .filter(|sync| !sync.playlist.is_empty())
            .map(|sync| sync.playlist.clone())
            .unwrap_or_else(|| phase.playlist().to_vec());
        let current_index = sync
            .as_ref()
            .map(|sync| sync.playlist_index)
            .or_else(|| phase.playlist_index())
            .unwrap_or(0)
            .min(tracks.len().saturating_sub(1) as u32);
        let title = sync
            .as_ref()
            .map(|sync| sync.name.clone())
            .or_else(|| tracks.get(current_index as usize).map(|track| track.name.clone()))
            .unwrap_or_else(|| "Мультимедиа".into());
        let commands = self.store.commands.clone();
        let top = if self.state().call.is_idle() { px(44.) } else { px(92.) };

        v_flex()
            .absolute()
            .top(top)
            .left_0()
            .right_0()
            .items_center()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .items_center()
                    .rounded_xl()
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().popover)
                    .text_color(cx.theme().popover_foreground)
                    .shadow_lg()
                    .child(Icon::new(IconName::Volume2).small().text_color(cx.theme().primary))
                    .child(div().max_w(px(300.)).text_sm().truncate().child(match &phase {
                        SharedMediaPhase::Incoming { .. } => {
                            format!("{peer_name} предлагает включить · {title}")
                        }
                        SharedMediaPhase::Outgoing { .. } => {
                            format!("Ожидаем ответа · {title}")
                        }
                        SharedMediaPhase::Active { .. } => {
                            format!("Воспроизводите вместе · {title}")
                        }
                        SharedMediaPhase::Idle => String::new(),
                    }))
                    .when(matches!(phase, SharedMediaPhase::Incoming { .. }), |el| {
                        let commands_accept = commands.clone();
                        let commands_reject = commands.clone();
                        el.child(
                            Button::new("shared-media-invite-accept")
                                .primary()
                                .small()
                                .label("Принять")
                                .on_click(move |_, _, _| {
                                    let _ = commands_accept.try_send(
                                        AppCommand::RespondSharedMediaInvite { accepted: true },
                                    );
                                }),
                        )
                        .child(
                            Button::new("shared-media-invite-reject")
                                .outline()
                                .small()
                                .label("Отклонить")
                                .on_click(move |_, _, _| {
                                    let _ = commands_reject.try_send(
                                        AppCommand::RespondSharedMediaInvite { accepted: false },
                                    );
                                }),
                        )
                    })
                    .when(matches!(phase, SharedMediaPhase::Outgoing { .. }), |el| {
                        let commands = commands.clone();
                        el.child(
                            Button::new("shared-media-invite-cancel")
                                .outline()
                                .small()
                                .label("Отменить")
                                .on_click(move |_, _, _| {
                                    let _ = commands.try_send(AppCommand::EndSharedMediaSession);
                                }),
                        )
                    })
                    .when(matches!(phase, SharedMediaPhase::Active { .. }), |el| {
                        let mut controls = el;
                        let current_track = tracks.get(current_index as usize).cloned();
                        let is_playing =
                            sync.as_ref().is_some_and(|sync| sync.action == CallMediaAction::Play);
                        let position_ms = sync.as_ref().map_or(0, |sync| {
                            if is_playing {
                                sync.position_ms
                                    .saturating_add(unix_now_ms().saturating_sub(sync.starts_at_ms))
                            } else {
                                sync.position_ms
                            }
                        });
                        if let Some(track) = current_track {
                            let cmd = commands.clone();
                            let playlist = tracks.clone();
                            let index = current_index;
                            let hash =
                                sync.as_ref().map_or(track.blob_hash.0, |sync| sync.blob_hash.0);
                            let name = sync.as_ref().map_or(track.name, |sync| sync.name.clone());
                            controls = controls.child(
                                Button::new("shared-media-play-pause")
                                    .outline()
                                    .small()
                                    .label(if is_playing {
                                        "Пауза"
                                    } else {
                                        "Продолжить"
                                    })
                                    .on_click(move |_, _, _| {
                                        let _ = cmd.try_send(AppCommand::ControlCallMedia {
                                            action: if is_playing {
                                                CallMediaAction::Pause
                                            } else {
                                                CallMediaAction::Play
                                            },
                                            blob_hash: hash,
                                            name: name.clone(),
                                            position_ms,
                                            playlist: playlist.clone(),
                                            playlist_index: index,
                                        });
                                    }),
                            );
                        }
                        if current_index > 0 {
                            let cmd = commands.clone();
                            let playlist = tracks.clone();
                            let index = current_index - 1;
                            controls = controls.child(
                                Button::new("shared-media-previous")
                                    .ghost()
                                    .small()
                                    .label("Назад")
                                    .on_click(move |_, _, _| {
                                        if let Some(track) = playlist.get(index as usize) {
                                            let _ = cmd.try_send(AppCommand::ControlCallMedia {
                                                action: CallMediaAction::Play,
                                                blob_hash: track.blob_hash.0,
                                                name: track.name.clone(),
                                                position_ms: 0,
                                                playlist: playlist.clone(),
                                                playlist_index: index,
                                            });
                                        }
                                    }),
                            );
                        }
                        if current_index + 1 < tracks.len() as u32 {
                            let cmd = commands.clone();
                            let playlist = tracks.clone();
                            let index = current_index + 1;
                            controls = controls.child(
                                Button::new("shared-media-next")
                                    .ghost()
                                    .small()
                                    .label("Далее")
                                    .on_click(move |_, _, _| {
                                        if let Some(track) = playlist.get(index as usize) {
                                            let _ = cmd.try_send(AppCommand::ControlCallMedia {
                                                action: CallMediaAction::Play,
                                                blob_hash: track.blob_hash.0,
                                                name: track.name.clone(),
                                                position_ms: 0,
                                                playlist: playlist.clone(),
                                                playlist_index: index,
                                            });
                                        }
                                    }),
                            );
                        }
                        let commands = commands.clone();
                        controls.child(
                            Button::new("shared-media-session-end")
                                .ghost()
                                .small()
                                .label("Завершить")
                                .on_click(move |_, _, _| {
                                    let _ = commands.try_send(AppCommand::EndSharedMediaSession);
                                }),
                        )
                    }),
            )
            .when(matches!(phase, SharedMediaPhase::Active { .. }) && video.is_some(), |el| {
                let video = video.clone().unwrap();
                el.child(
                    div()
                        .w(px(640.))
                        .h(px(360.))
                        .rounded_lg()
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(cx.theme().popover)
                        .overflow_hidden()
                        .shadow_lg()
                        .child(img(ImageSource::Render(video)).size_full()),
                )
            })
            .into_any_element()
    }
}
