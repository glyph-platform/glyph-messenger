pub mod audio;
pub mod helpers;
pub mod shared_media;
pub mod video;

#[allow(unused_imports)]
pub use helpers::*;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use glyph_core::{AppCommand, CallPhase};
use gpui::{
    App, Bounds, Context, Entity, IntoElement, ParentElement, Render, RenderImage, Styled,
    Subscription, Window, WindowBounds, WindowHandle, WindowOptions, div, prelude::*, px,
};
use image::{Frame, RgbaImage};
use lawn_ui::IconName;
use lawn_ui::{ActiveTheme, Icon, Root, StyledExt, TitleBar, h_flex, v_flex};
use tokio::sync::mpsc;

#[derive(Clone)]
pub struct CallViewModel {
    pub phase: CallPhase,
    pub verification: Option<String>,
    pub peer_name: String,
    pub peer_short: String,
    pub peer_avatar: Option<PathBuf>,
    pub elapsed_seconds: u64,
    pub local_camera_enabled: bool,
    pub ended_message: Option<String>,
    pub commands: mpsc::Sender<AppCommand>,
    pub remote_video: Option<Arc<RenderImage>>,
    pub remote_videos: HashMap<glyph_core::EndpointId, Arc<RenderImage>>,
    pub shared_media_video: Option<Arc<RenderImage>>,
    pub shared_media_error: Option<String>,
    pub stats: Option<glyph_protocol::CallMediaStats>,
    pub shared_media: Option<glyph_protocol::CallMediaSync>,
    pub is_screen_sharing: bool,
    pub system_audio_share_enabled: bool,
    pub remote_is_screen_sharing: bool,
    pub screen_camera_overlay_enabled: bool,
    pub screen_camera_position: glyph_net::media::ScreenCameraPosition,
}

impl CallViewModel {
    pub fn update_remote_frame(
        &mut self,
        peer: glyph_core::EndpointId,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) {
        if let Some(img) = RgbaImage::from_raw(width, height, rgba) {
            let frame = Frame::new(img);
            let render_img = RenderImage::new(vec![frame]);
            let render_img = Arc::new(render_img);
            self.remote_videos.insert(peer, render_img.clone());
            if self.phase.peer() == Some(peer) {
                self.remote_video = Some(render_img);
            }
        }
    }
}

pub struct CallView {
    pub model: Entity<CallViewModel>,
    focus: gpui::FocusHandle,
    radio_held: bool,
    _activation: Subscription,
    _observe_sub: Subscription,
    _timer_task: Option<gpui::Task<()>>,
}

impl CallView {
    pub fn new(model: Entity<CallViewModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let observe_sub = cx.observe(&model, |this, model, cx| {
            let phase = model.read(cx).phase.clone();
            if matches!(phase, CallPhase::Active { .. }) && this._timer_task.is_none() {
                this.start_timer(cx);
            } else if !matches!(phase, CallPhase::Active { .. }) {
                this.release_radio(cx);
                this._timer_task = None;
            }
            cx.notify();
        });

        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.release_radio(cx);
            }
        });
        cx.on_release(|this, cx| {
            if this.radio_held {
                glyph_media::device::session::set_radio_mic_blocked(
                    crate::prefs::Preferences::global(cx).radio_key.is_some(),
                );
            }
        })
        .detach();
        let mut view = Self {
            model,
            focus,
            radio_held: false,
            _activation: activation,
            _observe_sub: observe_sub,
            _timer_task: None,
        };

        if matches!(view.model.read(cx).phase, CallPhase::Active { .. }) {
            view.start_timer(cx);
        }

        view
    }

    fn release_radio(&mut self, cx: &mut Context<Self>) {
        if self.radio_held {
            self.radio_held = false;
            glyph_media::device::session::set_radio_mic_blocked(
                crate::prefs::Preferences::global(cx).radio_key.is_some(),
            );
            cx.notify();
        }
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
}

impl Render for CallView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = self.model.read(cx);
        let has_screen_share = m.is_screen_sharing || m.remote_is_screen_sharing;
        let is_video = m.phase.is_video()
            || m.remote_video.is_some()
            || m.shared_media.is_some()
            || m.shared_media_video.is_some()
            || has_screen_share;
        let cmd = m.commands.clone();
        let phase = m.phase.clone();

        let title_str = if has_screen_share {
            "GLYPH · ДЕМОНСТРАЦИЯ ЭКРАНА"
        } else if is_video {
            "GLYPH · ВИДЕОЗВОНОК"
        } else {
            "GLYPH · АУДИОЗВОНОК"
        };
        let title_icon = if has_screen_share {
            IconName::ScreenShare
        } else if is_video {
            IconName::Video
        } else {
            IconName::Phone
        };

        let radio_key = crate::prefs::Preferences::global(cx).radio_key.clone();
        v_flex()
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if window.is_window_active()
                    && matches!(this.model.read(cx).phase, CallPhase::Active { muted: false, .. })
                    && crate::prefs::Preferences::global(cx).radio_key.as_deref()
                        == Some(event.keystroke.key.as_str())
                {
                    if !event.is_held && !this.radio_held {
                        this.radio_held = true;
                        glyph_media::device::session::set_radio_mic_blocked(false);
                        cx.notify();
                    }
                    cx.stop_propagation();
                }
            }))
            .capture_key_up(cx.listener(|this, event: &gpui::KeyUpEvent, _, cx| {
                if this.radio_held
                    && crate::prefs::Preferences::global(cx).radio_key.as_deref()
                        == Some(event.keystroke.key.as_str())
                {
                    this.release_radio(cx);
                    cx.stop_propagation();
                }
            }))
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
                                Icon::new(title_icon).size(px(14.)).text_color(cx.theme().primary),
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
            .when_some(
                radio_key.filter(|_| matches!(m.phase, CallPhase::Active { .. })),
                |view, key| {
                    let label = if matches!(m.phase, CallPhase::Active { muted: true, .. }) {
                        "Микрофон выключен".to_string()
                    } else if self.radio_held {
                        "Микрофон включён".to_string()
                    } else {
                        format!("Удерживайте {}, чтобы говорить", key.to_uppercase())
                    };
                    view.child(div().text_sm().text_color(cx.theme().muted_foreground).child(label))
                },
            )
            .when_some(m.verification.clone(), |view, code| {
                view.child(
                    v_flex()
                        .w_full()
                        .items_center()
                        .py_2()
                        .gap_1()
                        .child(div().text_lg().child(code))
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Сверьте эмодзи с собеседником"),
                        ),
                )
            })
            .child(if is_video {
                self.render_video_call(window, cx)
            } else {
                self.render_audio_call(window, cx)
            })
    }
}

pub fn open_call_window(
    cx: &mut App,
    model: Entity<CallViewModel>,
) -> gpui::Result<WindowHandle<Root>> {
    let m = model.read(cx);
    let is_video = m.phase.is_video()
        || m.is_screen_sharing
        || m.remote_video.is_some()
        || m.shared_media.is_some()
        || m.shared_media_video.is_some()
        || m.remote_is_screen_sharing;
    let (width, height) = if is_video { (px(760.), px(540.)) } else { (px(440.), px(540.)) };
    let bounds = Bounds::centered(None, gpui::size(width, height), cx);
    let min_size =
        if is_video { gpui::size(px(520.), px(420.)) } else { gpui::size(px(360.), px(460.)) };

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
