use std::{collections::HashSet, path::PathBuf};

use glyph_core::AppCommand;
use glyph_protocol::{CallMediaAction, SharedMediaTrack};
use gpui::{
    App, Context, EventEmitter, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, Window, div, img, prelude::FluentBuilder, px,
};
use gpui_transit::NavFocusable;
use lawn_ui::IconName;
use lawn_ui::button::Button;
use lawn_ui::{ActiveTheme, Icon, StyledExt, v_flex};
use tokio::sync::mpsc;

use super::InspectorOutput;

pub struct SharedMediaItem {
    pub hash: [u8; 32],
    pub name: String,
    pub mime: String,
    pub path: Option<PathBuf>,
    pub sender: glyph_core::EndpointId,
}

pub struct SharedMediaView {
    pub chat_id: glyph_core::ChatId,
    pub can_control: bool,
    pub can_invite: bool,
    pub media_items: Vec<SharedMediaItem>,
    pub commands: mpsc::Sender<AppCommand>,
    pub focus_handle: FocusHandle,
}

impl SharedMediaView {
    pub fn new(
        chat_id: glyph_core::ChatId,
        can_control: bool,
        can_invite: bool,
        media_items: Vec<SharedMediaItem>,
        commands: mpsc::Sender<AppCommand>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            chat_id,
            can_control,
            can_invite,
            media_items,
            commands,
            focus_handle: cx.focus_handle(),
        }
    }
}

impl EventEmitter<InspectorOutput> for SharedMediaView {}

impl NavFocusable for SharedMediaView {
    fn focus_handle(&self, _cx: &App) -> Option<FocusHandle> {
        Some(self.focus_handle.clone())
    }
}

impl Render for SharedMediaView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.media_items.is_empty() {
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .p_6()
                .gap_2()
                .child(Icon::new(IconName::Image).size_8().text_color(cx.theme().muted_foreground))
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("Нет общих медиафайлов"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Прикрепите файл кнопкой «+» и отправьте его в чат."),
                )
        } else {
            let mut seen = HashSet::new();
            let playlist = self
                .media_items
                .iter()
                .filter(|item| {
                    item.path.is_some() && is_playable(std::path::Path::new(&item.name), &item.mime)
                })
                .filter(|item| seen.insert(item.hash))
                .take(500)
                .map(|item| {
                    SharedMediaTrack::new(glyph_protocol::BlobHash(item.hash), item.name.clone())
                })
                .collect::<Vec<_>>();
            let chat_id = self.chat_id;
            let commands = self.commands.clone();
            let can_control = self.can_control;
            let can_invite = self.can_invite;
            v_flex()
                .w_full()
                .p_4()
                .gap_2()
                .child(
                    v_flex()
                        .gap_1()
                        .pb_2()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .text_color(cx.theme().foreground)
                                .child("Плейлист аудио и видео"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("{} файлов в очереди", playlist.len())),
                        ),
                )
                .children(self.media_items.iter().map(|item| {
                    let file_name = item.name.clone();
                    let file_path = item.path.clone();
                    let media_hash = item.hash;
                    let name_for_command = file_name.clone();
                    let commands = commands.clone();
                    let preview = file_path.clone().filter(|_| {
                        glyph_core::is_image_attachment(Some(&item.name), Some(&item.mime))
                    });
                    let sender = item.sender;
                    let playlist = playlist.clone();
                    let playlist_index = playlist
                        .iter()
                        .position(|track| track.blob_hash.0 == media_hash)
                        .map(|index| index as u32);
                    let id = format!(
                        "shared-media-play-{}",
                        media_hash.iter().map(|byte| format!("{byte:02x}")).collect::<String>()
                    );

                    div()
                        .w_full()
                        .p_2()
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().muted.opacity(0.3))
                        .hover(|s| s.bg(cx.theme().muted.opacity(0.5)))
                        .child(
                            v_flex()
                                .gap_2()
                                .when_some(preview, |el, path| {
                                    el.child(
                                        img(path)
                                            .w_full()
                                            .max_h(px(160.))
                                            .rounded(cx.theme().radius),
                                    )
                                })
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().foreground)
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .child(file_name.clone()),
                                )
                                .child(if let Some(path) = file_path {
                                    Button::new(format!("save-{id}"))
                                        .ghost()
                                        .small()
                                        .label("Сохранить как…")
                                        .on_click(move |_, window, cx| {
                                            crate::app::features::vault::save_file(
                                                file_name.clone(),
                                                path.clone(),
                                                window,
                                                cx,
                                            )
                                        })
                                } else {
                                    let commands = commands.clone();
                                    Button::new(format!("download-{id}"))
                                        .outline()
                                        .small()
                                        .label("Загрузить")
                                        .on_click(move |_, window, cx| {
                                            use lawn_ui::WindowExt;
                                            let result =
                                                commands.try_send(AppCommand::FetchAttachment {
                                                    hash: glyph_protocol::BlobHash(media_hash),
                                                    sender,
                                                });
                                            window.push_notification(
                                                if result.is_ok() {
                                                    "Запрошена загрузка файла"
                                                } else {
                                                    "Не удалось начать загрузку"
                                                },
                                                cx,
                                            );
                                        })
                                })
                                .when(playlist_index.is_some() && can_control, |el| {
                                    let playlist = playlist.clone();
                                    let commands = commands.clone();
                                    let id = id.clone();
                                    let playlist_index = playlist_index.unwrap_or_default();
                                    el.child(
                                        Button::new(id)
                                            .outline()
                                            .label("Воспроизвести всем")
                                            .on_click(move |_, _, _| {
                                                let _ = commands.try_send(
                                                    AppCommand::ControlCallMedia {
                                                        action: CallMediaAction::Play,
                                                        blob_hash: media_hash,
                                                        name: name_for_command.clone(),
                                                        position_ms: 0,
                                                        playlist: playlist.clone(),
                                                        playlist_index,
                                                    },
                                                );
                                            }),
                                    )
                                })
                                .when(
                                    playlist_index.is_some() && !can_control && can_invite,
                                    |el| {
                                        let commands = commands.clone();
                                        let playlist = playlist.clone();
                                        let id = id.clone();
                                        let playlist_index = playlist_index.unwrap_or_default();
                                        el.child(
                                            div().child(
                                                Button::new(id)
                                                    .outline()
                                                    .label("Пригласить послушать")
                                                    .on_click(move |_, _, _| {
                                                        let _ = commands.try_send(
                                                            AppCommand::InviteSharedMedia {
                                                                chat_id,
                                                                playlist: playlist.clone(),
                                                                playlist_index,
                                                            },
                                                        );
                                                    }),
                                            ),
                                        )
                                    },
                                ),
                        )
                }))
        }
    }
}

fn is_playable(path: &std::path::Path, mime: &str) -> bool {
    mime.starts_with("audio/")
        || mime.starts_with("video/")
        || path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "mp3"
                    | "flac"
                    | "wav"
                    | "ogg"
                    | "m4a"
                    | "aac"
                    | "opus"
                    | "mp4"
                    | "mkv"
                    | "webm"
                    | "mov"
                    | "avi"
                    | "wmv"
                    | "mpeg"
                    | "mpg"
            )
        })
}
