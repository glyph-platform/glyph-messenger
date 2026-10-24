use glyph_core::{AppCommand, CallPhase};
use glyph_protocol::{CallMediaAction, CallMediaSync, unix_now_ms};
use glyph_ui::button::Button;
use glyph_ui::{ActiveTheme, h_flex};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, Styled, div, prelude::FluentBuilder, px,
};

use super::CallView;

impl CallView {
    pub(super) fn render_shared_media_controls(
        &self,
        sync: &CallMediaSync,
        phase: &CallPhase,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let model = self.model.read(cx);
        let cmd = model.commands.clone();
        let is_playing = sync.action == CallMediaAction::Play;
        let position_ms = current_position_ms(sync);
        let position_label =
            format!("{:02}:{:02}", position_ms / 60_000, (position_ms / 1_000) % 60);
        let name = sync.name.clone();
        let hash = sync.blob_hash.0;
        let playlist = sync.playlist.clone();
        let playlist_index = sync.playlist_index;
        let toggle_name = name.clone();
        let toggle_playlist = playlist.clone();

        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_2()
            .rounded_lg()
            .bg(cx.theme().background)
            .border_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_sm()
                    .text_color(cx.theme().foreground)
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(format!("Общий просмотр · {name} · {position_label}")),
            )
            .child(
                Button::new("shared-media-toggle")
                    .outline()
                    .label(if is_playing { "Пауза" } else { "Продолжить" })
                    .on_click(move |_, _, _| {
                        let action =
                            if is_playing { CallMediaAction::Pause } else { CallMediaAction::Play };
                        let _ = cmd.try_send(AppCommand::ControlCallMedia {
                            action,
                            blob_hash: hash,
                            name: toggle_name.clone(),
                            position_ms,
                            playlist: toggle_playlist.clone(),
                            playlist_index,
                        });
                    }),
            )
            .when(matches!(phase, CallPhase::Active { .. }), |el| {
                let cmd = model.commands.clone();
                let hash = hash;
                let name = name.clone();
                let playlist = playlist.clone();
                let playlist_index = playlist_index;
                el.child(Button::new("shared-media-back").outline().label("−10 с").on_click(
                    move |_, _, _| {
                        let _ = cmd.try_send(AppCommand::ControlCallMedia {
                            action: CallMediaAction::Play,
                            blob_hash: hash,
                            name: name.clone(),
                            position_ms: position_ms.saturating_sub(10_000),
                            playlist: playlist.clone(),
                            playlist_index,
                        });
                    },
                ))
            })
            .when(matches!(phase, CallPhase::Active { .. }), |el| {
                let cmd = model.commands.clone();
                let hash = hash;
                let name = name.clone();
                let playlist = playlist.clone();
                let playlist_index = playlist_index;
                el.child(Button::new("shared-media-forward").outline().label("+10 с").on_click(
                    move |_, _, _| {
                        let _ = cmd.try_send(AppCommand::ControlCallMedia {
                            action: CallMediaAction::Play,
                            blob_hash: hash,
                            name: name.clone(),
                            position_ms: position_ms.saturating_add(10_000),
                            playlist: playlist.clone(),
                            playlist_index,
                        });
                    },
                ))
            })
            .when(sync.playlist_index > 0, |el| {
                let cmd = model.commands.clone();
                let playlist = playlist.clone();
                let index = playlist_index - 1;
                el.child(
                    Button::new("shared-media-previous-track")
                        .outline()
                        .label("Предыдущая")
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
                )
            })
            .when((playlist_index as usize) + 1 < playlist.len(), |el| {
                let cmd = model.commands.clone();
                let playlist = playlist.clone();
                let index = playlist_index + 1;
                el.child(
                    Button::new("shared-media-next-track").outline().label("Следующая").on_click(
                        move |_, _, _| {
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
                        },
                    ),
                )
            })
            .when(model.shared_media_error.is_some(), |el| {
                el.child(
                    div()
                        .max_w(px(220.))
                        .text_xs()
                        .text_color(cx.theme().danger)
                        .child(model.shared_media_error.clone().unwrap_or_default()),
                )
            })
            .into_any_element()
    }
}

fn current_position_ms(sync: &CallMediaSync) -> u64 {
    if sync.action == CallMediaAction::Play {
        sync.position_ms.saturating_add(unix_now_ms().saturating_sub(sync.starts_at_ms))
    } else {
        sync.position_ms
    }
}
