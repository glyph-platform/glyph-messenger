use std::path::PathBuf;

use glyph_core::AppCommand;
use glyph_protocol::CallMediaAction;
use glyph_ui::IconName;
use glyph_ui::button::Button;
use glyph_ui::{ActiveTheme, Icon, v_flex};
use gpui::{
    App, Context, EventEmitter, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, Window, div, img, prelude::FluentBuilder, px,
};
use gpui_transit::NavFocusable;
use tokio::sync::mpsc;

use super::InspectorOutput;

pub struct SharedMediaItem {
    pub hash: [u8; 32],
    pub name: String,
    pub path: PathBuf,
}

pub struct SharedMediaView {
    pub can_play_in_call: bool,
    pub media_items: Vec<SharedMediaItem>,
    pub commands: mpsc::Sender<AppCommand>,
    pub focus_handle: FocusHandle,
}

impl SharedMediaView {
    pub fn new(
        can_play_in_call: bool,
        media_items: Vec<SharedMediaItem>,
        commands: mpsc::Sender<AppCommand>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self { can_play_in_call, media_items, commands, focus_handle: cx.focus_handle() }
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
        } else {
            v_flex().w_full().p_4().gap_2().children(self.media_items.iter().map(|item| {
                let file_name = item.name.clone();
                let file_path = item.path.clone();
                let media_hash = item.hash;
                let name_for_command = file_name.clone();
                let commands = self.commands.clone();
                let preview = file_path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| {
                        matches!(
                            ext.to_ascii_lowercase().as_str(),
                            "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp"
                        )
                    });
                let playable = file_path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| {
                        matches!(
                            ext.to_ascii_lowercase().as_str(),
                            "mp3" | "flac" | "wav" | "ogg" | "m4a" | "aac" | "opus"
                                | "mp4" | "mkv" | "webm" | "mov" | "avi" | "wmv" | "mpeg" | "mpg"
                        )
                    });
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
                            .when(preview, |el| {
                                el.child(
                                    img(file_path)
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
                                    .child(file_name),
                            )
                            .when(playable && self.can_play_in_call, |el| {
                                el.child(
                                    Button::new(id)
                                        .outline()
                                        .label("Воспроизвести всем в звонке")
                                        .on_click(move |_, _, _| {
                                            let _ = commands.try_send(AppCommand::ControlCallMedia {
                                                action: CallMediaAction::Play,
                                                blob_hash: media_hash,
                                                name: name_for_command.clone(),
                                                position_ms: 0,
                                            });
                                        }),
                                )
                            })
                            .when(playable && !self.can_play_in_call, |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("Откройте звонок в этом чате, чтобы запустить общее воспроизведение"),
                                )
                            }),
                    )
            }))
        }
    }
}
