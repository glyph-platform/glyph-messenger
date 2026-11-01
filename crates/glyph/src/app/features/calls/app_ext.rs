use std::sync::Arc;
use std::time::Duration;

use glyph_core::{AppEvent, CallPhase};
use gpui::{Context, RenderImage};
use image::{Frame, RgbaImage};

use crate::app::mvi::Intent;
use crate::app::state::GlyphApp;
use crate::call_window::open_call_window;

impl GlyphApp {
    pub fn subscribe_video_frames(
        &mut self,
        video_frames: async_channel::Receiver<glyph_core::VideoFrame>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            while let Ok(frame) = video_frames.recv().await {
                let mut latest = frame;
                while let Ok(f) = video_frames.try_recv() {
                    latest = f;
                }
                let ok = this
                    .update(cx, |this, cx| {
                        let phase = this.store.state.call.clone();
                        if phase.peer() == Some(latest.peer)
                            || phase.participants().contains(&latest.peer)
                        {
                            this.store.call_model.update(cx, |m, cx| {
                                m.update_remote_frame(
                                    latest.peer,
                                    latest.width,
                                    latest.height,
                                    latest.rgba,
                                );
                                cx.notify();
                            });
                        }
                    })
                    .is_ok();
                if !ok {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn handle_call_core_event(&mut self, event: &AppEvent, cx: &mut Context<Self>) {
        match event {
            AppEvent::CallStats { peer, stats } => {
                if let Some(active_peer) = self.store.state.call.peer()
                    && active_peer == *peer
                {
                    let stats = stats.clone();
                    self.store.call_model.update(cx, |m, cx| {
                        m.stats = Some(stats);
                        cx.notify();
                    });
                }
            }
            AppEvent::CallMediaSync { sync, .. } => {
                let sync = sync.clone();
                self.store.call_model.update(cx, |m, cx| {
                    m.shared_media = Some(sync);
                    m.shared_media_error = None;
                    cx.notify();
                });
            }
            AppEvent::ScreenShareChanged { peer, active } => {
                if let Some(active_peer) = self.store.state.call.peer()
                    && active_peer == *peer
                {
                    let is_active = *active;
                    self.store.call_model.update(cx, |m, cx| {
                        m.remote_is_screen_sharing = is_active;
                        if !is_active && !m.phase.is_video() && !m.is_screen_sharing {
                            m.remote_video = None;
                            m.remote_videos.clear();
                        }
                        cx.notify();
                    });
                }
            }
            AppEvent::VideoFrame { peer, width, height, rgba } => {
                let phase = self.store.state.call.clone();
                if phase.peer() == Some(*peer) || phase.participants().contains(peer) {
                    let (w, h, bytes) = (*width, *height, rgba.clone());
                    self.store.call_model.update(cx, |m, cx| {
                        m.update_remote_frame(*peer, w, h, bytes);
                        cx.notify();
                    });
                }
            }
            AppEvent::MediaReady { .. } => {
                if let Some(peer) = self.store.state.call.peer() {
                    let (_, _, avatar) = self.store.state.resolve_peer_info(peer);
                    self.store.call_model.update(cx, |m, cx| {
                        m.peer_avatar = avatar;
                        cx.notify();
                    });
                }
            }
            _ => {}
        }
    }

    pub(crate) fn handle_shared_media_event(&mut self, event: &AppEvent, cx: &mut Context<Self>) {
        match event {
            AppEvent::CallMediaSync { sync, .. } => {
                self.pending_shared_media_sync = Some(sync.clone());
                if sync.action == glyph_protocol::CallMediaAction::Stop {
                    self.pending_shared_media_sync = None;
                    self.shared_media_load_generation =
                        self.shared_media_load_generation.wrapping_add(1);
                    self.shared_media_loading_hash = None;
                    self.shared_media_player = None;
                    self.store.call_model.update(cx, |model, cx| {
                        model.shared_media_video = None;
                        model.shared_media_error = None;
                        cx.notify();
                    });
                } else {
                    self.open_or_control_shared_media(sync.clone(), cx);
                }
            }
            AppEvent::MediaReady { hash, .. } => {
                if let Some(sync) = self.pending_shared_media_sync.clone()
                    && sync.blob_hash.0 == *hash
                {
                    self.open_or_control_shared_media(sync, cx);
                }
            }
            AppEvent::Call(phase)
                if phase.is_idle() && self.store.state.shared_media_session.is_idle() =>
            {
                self.shared_media_load_generation =
                    self.shared_media_load_generation.wrapping_add(1);
                self.shared_media_loading_hash = None;
                self.pending_shared_media_sync = None;
                self.shared_media_player = None;
                self.store.call_model.update(cx, |model, cx| {
                    model.shared_media_video = None;
                    model.shared_media = None;
                    model.shared_media_error = None;
                    cx.notify();
                });
            }
            AppEvent::SharedMedia(phase) if phase.is_idle() && self.store.state.call.is_idle() => {
                self.shared_media_load_generation =
                    self.shared_media_load_generation.wrapping_add(1);
                self.shared_media_loading_hash = None;
                self.pending_shared_media_sync = None;
                self.shared_media_player = None;
                self.store.call_model.update(cx, |model, cx| {
                    model.shared_media_video = None;
                    model.shared_media = None;
                    model.shared_media_error = None;
                    cx.notify();
                });
            }
            _ => {}
        }
    }

    pub(crate) fn open_or_control_shared_media(
        &mut self,
        sync: glyph_protocol::CallMediaSync,
        cx: &mut Context<Self>,
    ) {
        let hash = sync.blob_hash.0;
        if let Some((loaded_hash, player)) = self.shared_media_player.as_ref()
            && *loaded_hash == hash
        {
            player.apply(sync.action, sync.starts_at_ms, sync.position_ms);
            return;
        }
        if self.shared_media_loading_hash == Some(hash) {
            return;
        }
        let Some(path) = self.store.state.media.get(&hash).cloned() else {
            return;
        };

        self.shared_media_load_generation = self.shared_media_load_generation.wrapping_add(1);
        let generation = self.shared_media_load_generation;
        self.shared_media_loading_hash = Some(hash);
        let output_device = crate::prefs::Preferences::global(cx).audio_output_device.clone();
        cx.spawn(async move |this, cx| {
            let opened = cx
                .background_executor()
                .spawn(
                    async move { glyph_media::SharedMediaPlayer::open(path, Some(output_device)) },
                )
                .await;
            let player = match opened {
                Ok(player) => player,
                Err(err) => {
                    let _ = this.update(cx, |this, cx| {
                        if this.shared_media_load_generation == generation {
                            this.shared_media_loading_hash = None;
                            this.store.call_model.update(cx, |model, cx| {
                                model.shared_media_error = Some(err.to_string());
                                cx.notify();
                            });
                        }
                    });
                    return;
                }
            };
            let mut video_frames = player.subscribe_video_frames();
            let installed = this.update(cx, |this, cx| {
                if this.shared_media_load_generation != generation {
                    return false;
                }
                this.shared_media_loading_hash = None;
                let pending = this
                    .pending_shared_media_sync
                    .as_ref()
                    .filter(|pending| pending.blob_hash.0 == hash)
                    .cloned();
                if let Some(sync) = pending {
                    player.apply(sync.action, sync.starts_at_ms, sync.position_ms);
                }
                this.shared_media_player = Some((hash, player));
                this.store.call_model.update(cx, |model, cx| {
                    model.shared_media_video = None;
                    model.shared_media_error = None;
                    cx.notify();
                });
                true
            });
            if !installed.unwrap_or(false) {
                return;
            }

            loop {
                let frame = match video_frames.recv().await {
                    Ok(frame) => frame,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                };
                let Some(img) = RgbaImage::from_raw(frame.width, frame.height, frame.rgba) else {
                    continue;
                };
                let image = Arc::new(RenderImage::new(vec![Frame::new(img)]));
                let current = this.update(cx, |this, cx| {
                    let current = this
                        .store
                        .call_model
                        .read(cx)
                        .shared_media
                        .as_ref()
                        .is_some_and(|sync| sync.blob_hash.0 == hash);
                    if current {
                        this.store.call_model.update(cx, |model, cx| {
                            model.shared_media_video = Some(image);
                            cx.notify();
                        });
                    }
                    current
                });
                if !current.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn open_call_window_effect(&mut self, cx: &mut Context<Self>) {
        let mut is_open = false;
        if let Some(handle) = self.store.call_window
            && handle
                .update(cx, |_, window, _| {
                    window.activate_window();
                })
                .is_ok()
        {
            is_open = true;
        }

        if !is_open {
            let model = self.store.call_model.clone();
            if let Ok(handle) = open_call_window(cx, model) {
                self.store.call_window = Some(handle.into());
            }
        }
    }

    pub(crate) fn focus_call_window_effect(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.store.call_window {
            let ok = handle
                .update(cx, |_, window, _| {
                    window.activate_window();
                })
                .is_ok();
            if ok {
                return;
            }
        }
        if !self.store.state.call.is_idle() {
            let model = self.store.call_model.clone();
            if let Ok(handle) = open_call_window(cx, model) {
                self.store.call_window = Some(handle.into());
            }
        }
    }

    pub(crate) fn close_call_window_effect(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.store.call_window.take() {
            cx.spawn(async move |_this, cx| {
                cx.background_executor().timer(Duration::from_millis(1000)).await;
                cx.update(|cx| {
                    let _ = handle.update(cx, |_, window, _| {
                        window.remove_window();
                    });
                });
            })
            .detach();
        }
    }

    pub(crate) fn update_call_phase_effect(&mut self, phase: CallPhase, cx: &mut Context<Self>) {
        let is_active = !phase.is_idle();
        let preserve_shared_media = !self.store.state.shared_media_session.is_idle();
        crate::prefs::AudioTestState::global_mut(cx).is_call_active = is_active;
        if let Some(peer) = phase.peer() {
            let (peer_name, peer_short, peer_avatar) = self.store.state.resolve_peer_info(peer);
            let verification =
                super::verification::call_emoji(&phase, self.store.state.endpoint_id);
            self.store.call_model.update(cx, |m, cx| {
                let was_active = matches!(m.phase, CallPhase::Active { .. });
                if m.phase.is_idle() {
                    m.local_camera_enabled = phase.is_video()
                        && !crate::prefs::Preferences::global(cx).start_call_camera_off;
                }
                m.phase = phase.clone();
                m.verification = verification;
                m.peer_name = peer_name;
                m.peer_short = peer_short;
                m.peer_avatar = peer_avatar;
                m.ended_message = None;
                if !matches!(phase, CallPhase::Active { .. }) {
                    m.is_screen_sharing = false;
                    m.system_audio_share_enabled = false;
                    m.remote_is_screen_sharing = false;
                    if phase.is_idle() && !preserve_shared_media {
                        m.shared_media = None;
                    }
                } else if !was_active {
                    m.elapsed_seconds = 0;
                    m.remote_video = None;
                    m.remote_videos.clear();
                    m.is_screen_sharing = false;
                    m.system_audio_share_enabled = false;
                    m.remote_is_screen_sharing = false;
                }
                cx.notify();
            });
        } else {
            self.store.call_model.update(cx, |m, cx| {
                m.ended_message = Some("Звонок завершён".into());
                m.phase = CallPhase::Idle;
                m.verification = None;
                m.elapsed_seconds = 0;
                m.remote_video = None;
                m.remote_videos.clear();
                m.is_screen_sharing = false;
                m.system_audio_share_enabled = false;
                m.remote_is_screen_sharing = false;
                if !preserve_shared_media {
                    m.shared_media = None;
                }
                cx.notify();
            });
        }
    }

    #[allow(dead_code)]
    pub fn start_call(&mut self, video: bool, cx: &mut Context<Self>) {
        self.dispatch_no_win(Intent::StartCall { video }, cx);
    }

    #[allow(dead_code)]
    pub fn focus_call_window(&mut self, cx: &mut Context<Self>) {
        self.dispatch_no_win(Intent::FocusCallWindow, cx);
    }
}
