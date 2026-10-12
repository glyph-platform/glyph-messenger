use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use glyph_core::{
    AppCommand, BlobHash, ChatId, ChatKind, ChatRecord, ContactRecord, EndpointId, MessageId,
    MessageRecord, MessageStatus, PresenceStatus, Profile, StoreBackupData, unix_now_ms,
};
use glyph_protocol::{
    AudioChannelsMode, AudioQualityMode, FfmpegFilterPipeline, MediaConfig, VideoQualityMode,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::setting::{
    NumberFieldOptions, SettingField, SettingGroup, SettingItem, SettingPage, Settings,
};
use gpui_kit::component::{
    ActiveTheme, Disableable, Side, Sizable, StyledExt, Theme, ThemeMode, WindowExt, h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, App, AppContext, ClipboardItem, Context, Global, Render, SharedString, Window, div,
    prelude::*, px,
};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::updater::{self, UpdateStatus, UpdaterState};

const MIN_FONT: f32 = 12.0;
const MAX_FONT: f32 = 22.0;
const MIN_RADIUS: f32 = 0.0;
const MAX_RADIUS: f32 = 16.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppearanceMode {
    #[default]
    System,
    Light,
    Dark,
}

impl AppearanceMode {
    fn as_key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    fn from_key(key: &str) -> Self {
        match key {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutStyle {
    #[default]
    Seamless,
    Card,
}

impl LayoutStyle {
    pub fn as_key(self) -> &'static str {
        match self {
            Self::Seamless => "seamless",
            Self::Card => "card",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "card" => Self::Card,
            _ => Self::Seamless,
        }
    }

    pub fn is_card(self) -> bool {
        matches!(self, Self::Card)
    }

    #[allow(dead_code)]
    pub fn is_seamless(self) -> bool {
        matches!(self, Self::Seamless)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowControlsStyle {
    #[default]
    System,
    Windows,
    Macos,
}

impl WindowControlsStyle {
    pub fn as_key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Windows => "windows",
            Self::Macos => "macos",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "windows" => Self::Windows,
            "macos" => Self::Macos,
            _ => Self::System,
        }
    }

    pub fn is_macos(self) -> bool {
        match self {
            Self::Macos => true,
            Self::Windows => false,
            Self::System => cfg!(target_os = "macos"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub appearance: AppearanceMode,
    pub font_size: f32,
    pub radius: f32,
    pub shadow: bool,
    pub check_updates_on_startup: bool,
    pub include_prereleases: bool,
    pub sidebar_width: f32,
    pub sidebar_side: Side,
    pub layout_style: LayoutStyle,
    pub window_controls_style: WindowControlsStyle,
    pub audio_input_device: String,
    pub audio_output_device: String,
    pub audio_channels: AudioChannelsMode,
    pub audio_quality: AudioQualityMode,
    pub video_quality: VideoQualityMode,
    pub ffmpeg_filters: FfmpegFilterPipeline,
    #[serde(alias = "server_url", default)]
    pub server_ticket: String,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            appearance: AppearanceMode::System,
            font_size: 16.0,
            radius: 8.0,
            shadow: true,
            check_updates_on_startup: true,
            include_prereleases: true,
            sidebar_width: 280.0,
            sidebar_side: Side::Left,
            layout_style: LayoutStyle::Seamless,
            window_controls_style: WindowControlsStyle::System,
            audio_input_device: "default".to_string(),
            audio_output_device: "default".to_string(),
            audio_channels: AudioChannelsMode::Auto,
            audio_quality: AudioQualityMode::Auto,
            video_quality: VideoQualityMode::Auto,
            ffmpeg_filters: FfmpegFilterPipeline::default(),
            server_ticket: String::new(),
        }
    }
}

impl Global for Preferences {}

impl Preferences {
    pub fn media_config(&self) -> MediaConfig {
        MediaConfig {
            audio_channels: self.audio_channels,
            audio_quality: self.audio_quality,
            video_quality: self.video_quality,
            ffmpeg_filters: self.ffmpeg_filters.clone(),
        }
    }

    pub fn path() -> PathBuf {
        glyph_core::data_dir().join("settings.json")
    }

    pub fn load() -> Self {
        match std::fs::read_to_string(Self::path()) {
            Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }

    pub fn global(cx: &App) -> &Self {
        cx.global()
    }

    pub fn global_mut(cx: &mut App) -> &mut Self {
        cx.global_mut()
    }

    pub fn init(cx: &mut App) {
        let prefs = Self::load();
        prefs.apply(None, cx);
        cx.set_global(prefs);
        cx.set_global(AudioDevicesState::default());
    }

    pub fn apply(&self, window: Option<&mut Window>, cx: &mut App) {
        match self.appearance {
            AppearanceMode::System => Theme::sync_system_appearance(window, cx),
            AppearanceMode::Light => Theme::change(ThemeMode::Light, window, cx),
            AppearanceMode::Dark => Theme::change(ThemeMode::Dark, window, cx),
        }
        {
            let theme = Theme::global_mut(cx);
            theme.font_size = px(self.font_size.clamp(MIN_FONT, MAX_FONT));
            theme.radius = px(self.radius.clamp(MIN_RADIUS, MAX_RADIUS));
            theme.radius_lg = px((self.radius + 4.0).clamp(MIN_RADIUS, MAX_RADIUS + 4.0));
            theme.shadow = self.shadow;
        }
        Theme::sync_base(cx);
        cx.refresh_windows();
    }

    pub fn update(cx: &mut App, edit: impl FnOnce(&mut Self)) {
        edit(cx.global_mut::<Self>());
        let snapshot = cx.global::<Self>().clone();
        snapshot.apply(None, cx);
        if let Err(err) = snapshot.save() {
            tracing::warn!("failed to write settings: {err:#}");
        }
    }
}

#[derive(Clone, Debug)]
pub struct AudioDevicesState {
    pub inputs: Vec<(SharedString, SharedString)>,
    pub outputs: Vec<(SharedString, SharedString)>,
    pub is_loading: bool,
    pub loaded_once: bool,
}

impl Default for AudioDevicesState {
    fn default() -> Self {
        Self {
            inputs: vec![("default".into(), "По умолчанию (системное)".into())],
            outputs: vec![("default".into(), "По умолчанию (системное)".into())],
            is_loading: false,
            loaded_once: false,
        }
    }
}

impl Global for AudioDevicesState {}

impl AudioDevicesState {
    pub fn global(cx: &App) -> &Self {
        cx.global()
    }

    pub fn global_mut(cx: &mut App) -> &mut Self {
        cx.global_mut()
    }
}

pub fn ensure_audio_devices_loaded(window: &mut Window, cx: &mut App) {
    if !AudioDevicesState::global(cx).loaded_once {
        refresh_audio_devices(window, cx);
    }
}

pub fn refresh_audio_devices(window: &mut Window, cx: &mut App) {
    let state = AudioDevicesState::global_mut(cx);
    if state.is_loading {
        return;
    }
    state.is_loading = true;
    cx.refresh_windows();

    window
        .spawn(cx, async move |cx| {
            let (inputs, outputs) = cx
                .background_spawn(async move {
                    let mut in_opts: Vec<(SharedString, SharedString)> = Vec::new();
                    for dev in glyph_net::media::list_input_devices() {
                        in_opts.push((dev.id.into(), dev.name.into()));
                    }
                    if in_opts.is_empty() {
                        in_opts.push(("default".into(), "По умолчанию (системное)".into()));
                    }

                    let mut out_opts: Vec<(SharedString, SharedString)> = Vec::new();
                    for dev in glyph_net::media::list_output_devices() {
                        out_opts.push((dev.id.into(), dev.name.into()));
                    }
                    if out_opts.is_empty() {
                        out_opts.push(("default".into(), "По умолчанию (системное)".into()));
                    }

                    (in_opts, out_opts)
                })
                .await;

            let _ = cx.update(|_window, cx| {
                let saved_prefs = Preferences::global(cx);
                let mut inputs = inputs;
                let mut outputs = outputs;

                if saved_prefs.audio_input_device != "default"
                    && !inputs.iter().any(|(k, _)| k.as_ref() == saved_prefs.audio_input_device)
                {
                    inputs.push((
                        saved_prefs.audio_input_device.clone().into(),
                        format!("{} (не подключено)", saved_prefs.audio_input_device).into(),
                    ));
                }
                if saved_prefs.audio_output_device != "default"
                    && !outputs.iter().any(|(k, _)| k.as_ref() == saved_prefs.audio_output_device)
                {
                    outputs.push((
                        saved_prefs.audio_output_device.clone().into(),
                        format!("{} (не подключено)", saved_prefs.audio_output_device).into(),
                    ));
                }

                let state = AudioDevicesState::global_mut(cx);
                state.inputs = inputs;
                state.outputs = outputs;
                state.is_loading = false;
                state.loaded_once = true;
                cx.refresh_windows();
            });
        })
        .detach();
}

pub struct MicMeterView {
    pub level: f32,
    pub is_ready: bool,
}

impl Render for MicMeterView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let level = self.level.clamp(0.0, 1.0);
        let theme = cx.theme();
        let is_testing = AudioTestState::global(cx).is_testing_mic;
        let is_ready = self.is_ready && is_testing;

        v_flex()
            .gap_1()
            .w_full()
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .text_color(if is_testing {
                                theme.foreground
                            } else {
                                theme.muted_foreground
                            })
                            .child(if !is_testing {
                                "Уровень сигнала:"
                            } else if is_ready {
                                "Говорите в микрофон:"
                            } else {
                                "Подключение микрофона…"
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(if !is_testing || !is_ready {
                                theme.muted_foreground
                            } else if level > 0.85 {
                                theme.danger
                            } else if level > 0.05 {
                                theme.chart_bullish
                            } else {
                                theme.muted_foreground
                            })
                            .child(if is_testing && !is_ready {
                                "⋯".to_string()
                            } else {
                                format!("{:.0}%", level * 100.0)
                            }),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h(px(8.))
                    .rounded_full()
                    .bg(theme.muted.opacity(0.4))
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .w(gpui_kit::relative(if is_testing && !is_ready { 0.05 } else { level }))
                            .bg(if !is_testing {
                                theme.muted.opacity(0.3)
                            } else if !is_ready {
                                theme.primary.opacity(0.5)
                            } else if level > 0.85 {
                                theme.danger
                            } else if level > 0.60 {
                                theme.chart_bullish
                            } else {
                                theme.primary
                            }),
                    ),
            )
    }
}

#[derive(Clone)]
pub struct AudioTestState {
    pub is_testing_output: bool,
    pub is_output_playing: bool,
    pub is_testing_mic: bool,
    pub mic_level: f32,
    pub mic_loopback: bool,
    pub stop_output: Option<Arc<AtomicBool>>,
    pub stop_mic: Option<Arc<AtomicBool>>,
    pub loopback_flag: Option<Arc<AtomicBool>>,
    pub mic_meter: Option<gpui_kit::Entity<MicMeterView>>,
}

impl Default for AudioTestState {
    fn default() -> Self {
        Self {
            is_testing_output: false,
            is_output_playing: false,
            is_testing_mic: false,
            mic_level: 0.0,
            mic_loopback: false,
            stop_output: None,
            stop_mic: None,
            loopback_flag: None,
            mic_meter: None,
        }
    }
}

impl Global for AudioTestState {}

impl AudioTestState {
    pub fn global(cx: &App) -> &Self {
        cx.global()
    }

    pub fn global_mut(cx: &mut App) -> &mut Self {
        cx.global_mut()
    }
}

pub fn set_mic_loopback(enabled: bool, cx: &mut App) {
    let state = AudioTestState::global_mut(cx);
    state.mic_loopback = enabled;
    if let Some(flag) = state.loopback_flag.as_ref() {
        flag.store(enabled, Ordering::Relaxed);
    }
    cx.refresh_windows();
}

pub fn trigger_output_test(window: &mut Window, cx: &mut App) {
    let (should_return, meter_to_reset) = {
        let state = AudioTestState::global_mut(cx);
        if state.is_testing_output {
            if let Some(stop) = state.stop_output.take() {
                stop.store(true, Ordering::Relaxed);
            }
            state.is_testing_output = false;
            state.is_output_playing = false;
            (true, None)
        } else {
            let m = if state.is_testing_mic {
                if let Some(stop) = state.stop_mic.take() {
                    stop.store(true, Ordering::Relaxed);
                }
                state.is_testing_mic = false;
                state.mic_level = 0.0;
                state.loopback_flag = None;
                state.mic_meter.clone()
            } else {
                None
            };
            (false, m)
        }
    };

    if let Some(meter) = meter_to_reset {
        meter.update(cx, |this, cx| {
            this.level = 0.0;
            this.is_ready = false;
            cx.notify();
        });
    }

    if should_return {
        cx.refresh_windows();
        return;
    }

    let stop = Arc::new(AtomicBool::new(false));
    {
        let state = AudioTestState::global_mut(cx);
        state.is_testing_output = true;
        state.is_output_playing = false;
        state.stop_output = Some(stop.clone());
    }
    cx.refresh_windows();

    let output_dev = Preferences::global(cx).audio_output_device.clone();
    let dev_name = if output_dev == "default" { None } else { Some(output_dev) };

    let stop_thread = stop.clone();
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let on_started = move || {
        let _ = started_tx.send(());
    };

    window
        .spawn(cx, async move |cx| {
            let mut cx_started = cx.clone();
            let _started_watcher = cx.spawn(async move |_| {
                if started_rx.await.is_ok() {
                    let _ = cx_started.update(|_window, cx| {
                        let state = AudioTestState::global_mut(cx);
                        if state.is_testing_output {
                            state.is_output_playing = true;
                            cx.refresh_windows();
                        }
                    });
                }
            });

            let (done_tx, done_rx) = tokio::sync::oneshot::channel();
            std::thread::Builder::new()
                .name("glyph-test-tone".into())
                .spawn(move || {
                    let res = glyph_net::media::play_test_sound(
                        dev_name.as_deref(),
                        stop_thread,
                        Some(Box::new(on_started)),
                    );
                    let _ = done_tx.send(res);
                })
                .ok();

            let res = done_rx.await;
            let _ = cx.update(|window, cx| {
                let state = AudioTestState::global_mut(cx);
                state.is_testing_output = false;
                state.is_output_playing = false;
                state.stop_output = None;
                if let Ok(Err(err)) = res {
                    window.push_notification(format!("Ошибка динамиков: {err}"), cx);
                }
                cx.refresh_windows();
            });
        })
        .detach();
}

pub fn trigger_mic_test(window: &mut Window, cx: &mut App) {
    let (should_return, meter_to_update, stop_and_loopback) = {
        let state = AudioTestState::global_mut(cx);
        if state.is_testing_mic {
            if let Some(stop) = state.stop_mic.take() {
                stop.store(true, Ordering::Relaxed);
            }
            state.is_testing_mic = false;
            state.mic_level = 0.0;
            state.loopback_flag = None;
            (true, state.mic_meter.clone(), None)
        } else {
            if state.is_testing_output {
                if let Some(stop) = state.stop_output.take() {
                    stop.store(true, Ordering::Relaxed);
                }
                state.is_testing_output = false;
                state.is_output_playing = false;
            }

            let stop = Arc::new(AtomicBool::new(false));
            let loopback_flag = Arc::new(AtomicBool::new(state.mic_loopback));
            state.is_testing_mic = true;
            state.mic_level = 0.0;
            state.stop_mic = Some(stop.clone());
            state.loopback_flag = Some(loopback_flag.clone());

            (false, state.mic_meter.clone(), Some((stop, loopback_flag)))
        }
    };

    if let Some(meter) = meter_to_update {
        meter.update(cx, |this, cx| {
            this.level = 0.0;
            this.is_ready = false;
            cx.notify();
        });
    }

    cx.refresh_windows();

    if should_return {
        return;
    }

    let (stop, loopback_flag) = stop_and_loopback.unwrap();

    let input_dev = Preferences::global(cx).audio_input_device.clone();
    let output_dev = Preferences::global(cx).audio_output_device.clone();
    let in_name = if input_dev == "default" { None } else { Some(input_dev) };
    let out_name = if output_dev == "default" { None } else { Some(output_dev) };

    let (level_tx, level_rx) = async_channel::bounded::<f32>(16);
    let stop_thread = stop.clone();

    window
        .spawn(cx, async move |cx| {
            let mut cx_listener = cx.clone();
            let _rx_task = cx.spawn(async move |_| {
                let mut last_update = std::time::Instant::now();
                let mut first_received = false;
                while let Ok(level) = level_rx.recv().await {
                    let now = std::time::Instant::now();
                    if !first_received || now.duration_since(last_update) >= Duration::from_millis(35) {
                        first_received = true;
                        last_update = now;
                        let _ = cx_listener.update(|_window, cx| {
                            let meter = AudioTestState::global(cx).mic_meter.clone();
                            if AudioTestState::global(cx).is_testing_mic {
                                AudioTestState::global_mut(cx).mic_level = level;
                                if let Some(meter) = meter {
                                    meter.update(cx, |this, cx| {
                                        this.level = level;
                                        this.is_ready = true;
                                        cx.notify();
                                    });
                                }
                            }
                        });
                    }
                }
            });

            let (done_tx, done_rx) = tokio::sync::oneshot::channel();
            std::thread::Builder::new()
                .name("glyph-test-mic".into())
                .spawn(move || {
                    let res = glyph_net::media::start_mic_test(
                        in_name.as_deref(),
                        out_name.as_deref(),
                        loopback_flag,
                        stop_thread,
                        move |lvl| {
                            let _ = level_tx.try_send(lvl);
                        },
                    );
                    let _ = done_tx.send(res);
                })
                .ok();

            let res = done_rx.await;
            let _ = cx.update(|window, cx| {
                let meter = {
                    let state = AudioTestState::global_mut(cx);
                    state.is_testing_mic = false;
                    state.mic_level = 0.0;
                    state.stop_mic = None;
                    state.loopback_flag = None;
                    state.mic_meter.clone()
                };
                if let Some(meter) = meter {
                    meter.update(cx, |this, cx| {
                        this.level = 0.0;
                        this.is_ready = false;
                        cx.notify();
                    });
                }
                if let Ok(Err(err)) = res {
                    window.push_notification(format!("Ошибка микрофона: {err}"), cx);
                }
                cx.refresh_windows();
            });
        })
        .detach();
}

pub fn stop_all_audio_tests(cx: &mut App) {
    let meter = {
        let state = AudioTestState::global_mut(cx);
        if let Some(stop) = state.stop_output.take() {
            stop.store(true, Ordering::Relaxed);
        }
        if let Some(stop) = state.stop_mic.take() {
            stop.store(true, Ordering::Relaxed);
        }
        state.is_testing_output = false;
        state.is_output_playing = false;
        state.is_testing_mic = false;
        state.mic_level = 0.0;
        state.loopback_flag = None;
        state.mic_meter.take()
    };
    if let Some(meter) = meter {
        meter.update(cx, |this, cx| {
            this.level = 0.0;
            this.is_ready = false;
            cx.notify();
        });
    }
}

fn render_output_test_field(cx: &App) -> AnyElement {
    let state = AudioTestState::global(cx);
    let is_testing = state.is_testing_output;
    let is_playing = state.is_output_playing;
    let theme = cx.theme();

    h_flex()
        .gap_3()
        .items_center()
        .child(
            if is_testing {
                Button::new("btn-stop-audio-test")
                    .danger()
                    .icon(IconName::VolumeX)
                    .label("Остановить")
                    .on_click(|_, window, cx| {
                        trigger_output_test(window, cx);
                    })
            } else {
                Button::new("btn-play-audio-test")
                    .outline()
                    .icon(IconName::Volume2)
                    .label("Проверить звук")
                    .on_click(|_, window, cx| {
                        trigger_output_test(window, cx);
                    })
            },
        )
        .when(is_testing, |this| {
            if is_playing {
                this.child(
                    div()
                        .text_xs()
                        .text_color(theme.primary)
                        .child("Воспроизведение…"),
                )
            } else {
                this.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("Подключение динамиков…"),
                )
            }
        })
        .into_any_element()
}

fn render_mic_test_field(cx: &mut App) -> AnyElement {
    let (is_testing, loopback, level, existing_meter) = {
        let state = AudioTestState::global(cx);
        (
            state.is_testing_mic,
            state.mic_loopback,
            state.mic_level.clamp(0.0, 1.0),
            state.mic_meter.clone(),
        )
    };

    let meter = if let Some(existing) = existing_meter {
        existing
    } else {
        let m = cx.new(|_| MicMeterView { level, is_ready: false });
        AudioTestState::global_mut(cx).mic_meter = Some(m.clone());
        m
    };

    let theme = cx.theme();

    v_flex()
        .gap_3()
        .w_full()
        .child(
            h_flex()
                .gap_3()
                .items_center()
                .justify_between()
                .child(
                    if is_testing {
                        Button::new("btn-stop-mic-test")
                            .danger()
                            .icon(IconName::MicOff)
                            .label("Остановить")
                            .on_click(|_, window, cx| {
                                trigger_mic_test(window, cx);
                            })
                    } else {
                        Button::new("btn-start-mic-test")
                            .primary()
                            .icon(IconName::Mic)
                            .label("Проверить микрофон")
                            .on_click(|_, window, cx| {
                                trigger_mic_test(window, cx);
                            })
                    },
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            Checkbox::new("chk-mic-loopback")
                                .checked(loopback)
                                .on_click(|checked, _, cx| {
                                    set_mic_loopback(*checked, cx);
                                }),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("Слышать себя"),
                        ),
                ),
        )
        .child(meter)
        .into_any_element()
}

fn render_media_telemetry_field(cx: &App) -> AnyElement {
    let theme = cx.theme();
    let prefs = Preferences::global(cx);
    let channels_mode = prefs.audio_channels;
    let quality_mode = prefs.audio_quality;
    let video_mode = prefs.video_quality;
    let pipeline = &prefs.ffmpeg_filters;
    let is_ref = pipeline.is_reference();

    let channels_count = channels_mode.channels();
    let audio_bitrate = quality_mode.bitrate_bps(channels_count) / 1000;
    let (video_w, video_h) = video_mode.dimensions();
    let video_bitrate = video_mode.target_bitrate_kbps();

    v_flex()
        .w_full()
        .gap_2_5()
        .child(
            h_flex()
                .w_full()
                .gap_3()
                .child(
                    // Audio telemetry card
                    v_flex()
                        .flex_1()
                        .p_3()
                        .rounded(theme.radius)
                        .bg(theme.muted.opacity(0.35))
                        .border_1()
                        .border_color(theme.border)
                        .gap_1_5()
                        .child(
                            h_flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(theme.foreground)
                                        .child("Исходящее аудио"),
                                )
                                .child(
                                    div()
                                        .px_1_5()
                                        .py_0p5()
                                        .rounded(px(4.))
                                        .bg(theme.primary.opacity(0.12))
                                        .text_xs()
                                        .text_color(theme.primary)
                                        .child(format!("{audio_bitrate} кбит/с")),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(format!(
                                    "Каналы: {} · Дискретизация: 48 кГц",
                                    if channels_count >= 2 { "Стерео (2 кан.)" } else { "Моно (1 кан.)" }
                                )),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("Кодек: Opus (RFC 6716 · 20 мс)"),
                        ),
                )
                .child(
                    // Video telemetry card
                    v_flex()
                        .flex_1()
                        .p_3()
                        .rounded(theme.radius)
                        .bg(theme.muted.opacity(0.35))
                        .border_1()
                        .border_color(theme.border)
                        .gap_1_5()
                        .child(
                            h_flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(theme.foreground)
                                        .child("Исходящее видео"),
                                )
                                .child(
                                    div()
                                        .px_1_5()
                                        .py_0p5()
                                        .rounded(px(4.))
                                        .bg(theme.chart_bullish.opacity(0.12))
                                        .text_xs()
                                        .text_color(theme.chart_bullish)
                                        .child(format!("{video_w}x{video_h}")),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(format!("Кадры: 30 FPS · Битрейт: до {video_bitrate} кбит/с")),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("Кодек: OpenH264 / VP8 (Hardware)"),
                        ),
                ),
        )
        .child(
            // Filtergraph bar
            h_flex()
                .w_full()
                .p_2_5()
                .rounded(theme.radius)
                .bg(theme.background)
                .border_1()
                .border_color(theme.border)
                .items_center()
                .justify_between()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(theme.muted_foreground)
                                .child("FFmpeg цепочка:"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(if pipeline.enabled { theme.foreground } else { theme.muted_foreground })
                                .child(pipeline.to_filtergraph_desc()),
                        ),
                )
                .child(
                    if is_ref {
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(theme.chart_bullish.opacity(0.12))
                            .text_xs()
                            .font_medium()
                            .text_color(theme.chart_bullish)
                            .child("Эталонный профиль")
                    } else {
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(theme.primary.opacity(0.12))
                            .text_xs()
                            .font_medium()
                            .text_color(theme.primary)
                            .child("Пользовательский")
                    },
                ),
        )
        .into_any_element()
}

fn render_ffmpeg_controls_field(
    commands: mpsc::Sender<AppCommand>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.theme();
    let prefs = Preferences::global(cx);
    let pipeline = prefs.ffmpeg_filters.clone();
    let enabled = pipeline.enabled;
    let is_ref = pipeline.is_reference();

    v_flex()
        .w_full()
        .gap_2_5()
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .child(
                            Switch::new("switch-ffmpeg-master-toggle")
                                .checked(enabled)
                                .on_click({
                                    let commands = commands.clone();
                                    move |checked, _, cx| {
                                        Preferences::update(cx, |p| {
                                            p.ffmpeg_filters.enabled = *checked;
                                        });
                                        let cfg = Preferences::global(cx).media_config();
                                        let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                    }
                                }),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .text_color(theme.foreground)
                                .child(if enabled {
                                    "Фильтры активны"
                                } else {
                                    "Фильтры отключены (Bypass)"
                                }),
                        ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            Button::new("btn-open-ffmpeg-filters-tab")
                                .outline()
                                .small()
                                .icon(IconName::SlidersHorizontal)
                                .label("Настройка фильтров в отдельной вкладке →")
                                .tooltip("Перейти в отдельную вкладку настройки цепочки фильтров FFmpeg")
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(
                                        Box::new(crate::app::actions::OpenFfmpegFilters),
                                        cx,
                                    );
                                }),
                        )
                        .child(
                            Button::new("btn-reset-filters-quick")
                                .ghost()
                                .small()
                                .icon(IconName::RotateCw)
                                .label("Сбросить к эталону")
                                .tooltip("Восстановить эталонный вариант обработки (Шумоподавление → HighPass → Компрессор → Лимитер)")
                                .on_click({
                                    let commands = commands.clone();
                                    move |_, window, cx| {
                                        Preferences::update(cx, |p| {
                                            p.ffmpeg_filters.reset_to_reference();
                                        });
                                        let cfg = Preferences::global(cx).media_config();
                                        let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                        window.push_notification("Фильтры сброшены к эталонной калибровке", cx);
                                    }
                                }),
                        ),
                ),
        )
        .child(
            h_flex()
                .gap_1_5()
                .items_center()
                .flex_wrap()
                .children(pipeline.filters.iter().map(|f| {
                    let active = enabled && f.enabled;
                    h_flex()
                        .gap_1()
                        .items_center()
                        .child(
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded(theme.radius)
                                .border_1()
                                .border_color(if active { theme.primary.opacity(0.4) } else { theme.border })
                                .bg(if active { theme.primary.opacity(0.10) } else { theme.muted.opacity(0.25) })
                                .text_xs()
                                .font_medium()
                                .text_color(if active { theme.foreground } else { theme.muted_foreground })
                                .child(format!("{} ({}%)", f.name, (f.intensity * 100.0).round() as u32)),
                        )
                }))
                .child(
                    if is_ref {
                        div()
                            .text_xs()
                            .text_color(theme.chart_bullish)
                            .child("· Эталонный вариант")
                    } else {
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("· Пользовательская настройка")
                    },
                ),
        )
        .into_any_element()
}

fn render_ffmpeg_full_settings_panel(
    commands: mpsc::Sender<AppCommand>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.theme();
    let prefs = Preferences::global(cx);
    let pipeline = prefs.ffmpeg_filters.clone();
    let is_ref = pipeline.is_reference();
    let pipeline_enabled = pipeline.enabled;
    let filters_len = pipeline.filters.len();

    // 1. Pipeline flow diagram
    let flow_diagram = h_flex()
        .id("settings-filter-flow-diagram")
        .w_full()
        .px_4()
        .py_3()
        .rounded(theme.radius)
        .bg(theme.muted.opacity(0.35))
        .border_1()
        .border_color(theme.border)
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .flex_wrap()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(theme.muted_foreground)
                        .child("Микрофон"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("➔"),
                )
                .children(pipeline.filters.iter().enumerate().map(|(ix, f)| {
                    let active = pipeline_enabled && f.enabled;
                    h_flex()
                        .gap_1_5()
                        .items_center()
                        .child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .px_2()
                                .py_0p5()
                                .rounded(theme.radius)
                                .bg(if active {
                                    theme.primary.opacity(0.18)
                                } else {
                                    theme.muted.opacity(0.4)
                                })
                                .border_1()
                                .border_color(if active {
                                    theme.primary.opacity(0.5)
                                } else {
                                    theme.border
                                })
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(if active {
                                            theme.primary
                                        } else {
                                            theme.muted_foreground
                                        })
                                        .child(format!("{}. {}", ix + 1, f.ffmpeg_name)),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("➔"),
                        )
                }))
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(theme.muted_foreground)
                        .child("Opus-кодек"),
                ),
        )
        .child(
            h_flex()
                .gap_1_5()
                .items_center()
                .px_2()
                .py_0p5()
                .rounded(theme.radius)
                .bg(if is_ref {
                    theme.chart_bullish.opacity(0.15)
                } else {
                    theme.muted.opacity(0.4)
                })
                .border_1()
                .border_color(if is_ref {
                    theme.chart_bullish.opacity(0.4)
                } else {
                    theme.border
                })
                .child(
                    div().size(px(6.)).rounded_full().bg(if is_ref {
                        theme.chart_bullish
                    } else {
                        theme.muted_foreground
                    }),
                )
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(if is_ref {
                            theme.chart_bullish
                        } else {
                            theme.muted_foreground
                        })
                        .child(if is_ref {
                            "Эталонный вариант"
                        } else {
                            "Пользовательская конфигурация"
                        }),
                ),
        );

    // 2. Control bar
    let control_bar = h_flex()
        .id("settings-filter-control-bar")
        .w_full()
        .p_3()
        .rounded(theme.radius)
        .bg(theme.background)
        .border_1()
        .border_color(theme.border)
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            h_flex()
                .gap_3()
                .items_center()
                .child(
                    Switch::new("master-switch-settings-tab")
                        .checked(pipeline_enabled)
                        .on_click({
                            let commands = commands.clone();
                            move |checked, _, cx| {
                                Preferences::update(cx, |p| {
                                    p.ffmpeg_filters.enabled = *checked;
                                });
                                let cfg = Preferences::global(cx).media_config();
                                let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                            }
                        }),
                )
                .child(
                    v_flex()
                        .gap_0p5()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .text_color(theme.foreground)
                                .child("Главный переключатель FFmpeg обработки"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(if pipeline_enabled {
                                    "Аудио-тракт активен: фильтрация и нормализация применяются к микрофону"
                                } else {
                                    "Фильтрация отключена: микрофон передаётся без постобработки (Bypass)"
                                }),
                        ),
                ),
        )
        .child(
            Button::new("btn-reset-to-ref-settings-tab")
                .outline()
                .small()
                .icon(IconName::RotateCw)
                .label("Сбросить к эталону")
                .tooltip("Восстановить эталонный тракт обработки сигналов")
                .on_click({
                    let commands = commands.clone();
                    move |_, window, cx| {
                        Preferences::update(cx, |p| {
                            p.ffmpeg_filters.reset_to_reference();
                        });
                        let cfg = Preferences::global(cx).media_config();
                        let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                        window.push_notification("Тракт фильтров сброшен к эталонной калибровке", cx);
                    }
                }),
        );

    // 3. Filter cards list
    let filters_list = v_flex()
        .id("settings-filter-cards-list")
        .w_full()
        .gap_2p5()
        .children(pipeline.filters.iter().enumerate().map(|(ix, filter)| {
            let f_enabled = filter.enabled;
            let active = pipeline_enabled && f_enabled;
            let tag = filter.ffmpeg_name.clone();
            let title = filter.name.clone();
            let desc = filter.description.clone();
            let pct = (filter.intensity * 100.0).round() as u32;

            h_flex()
                .id(format!("settings-filter-card-{}", ix))
                .w_full()
                .p_3()
                .rounded(theme.radius)
                .bg(if active {
                    theme.background
                } else {
                    theme.muted.opacity(0.2)
                })
                .border_1()
                .border_color(if active {
                    theme.border
                } else {
                    theme.border.opacity(0.5)
                })
                .items_center()
                .justify_between()
                .gap_3()
                // Left reorder tools
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .text_color(theme.muted_foreground)
                                .cursor_grab()
                                .child(IconName::GripVertical),
                        )
                        .child(
                            div()
                                .w(px(22.))
                                .text_center()
                                .text_xs()
                                .font_bold()
                                .text_color(theme.muted_foreground)
                                .child(format!("#{}", ix + 1)),
                        )
                        .child(
                            v_flex()
                                .gap_0p5()
                                .child(
                                    Button::new(format!("set-btn-up-{}", ix))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::ChevronUp)
                                        .tooltip("Переместить выше в тракте обработки")
                                        .disabled(ix == 0)
                                        .on_click({
                                            let commands = commands.clone();
                                            move |_, _, cx| {
                                                Preferences::update(cx, |p| {
                                                    p.ffmpeg_filters.move_up(ix);
                                                });
                                                let cfg = Preferences::global(cx).media_config();
                                                let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                            }
                                        }),
                                )
                                .child(
                                    Button::new(format!("set-btn-down-{}", ix))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::ChevronDown)
                                        .tooltip("Переместить ниже в тракте обработки")
                                        .disabled(ix + 1 >= filters_len)
                                        .on_click({
                                            let commands = commands.clone();
                                            move |_, _, cx| {
                                                Preferences::update(cx, |p| {
                                                    p.ffmpeg_filters.move_down(ix);
                                                });
                                                let cfg = Preferences::global(cx).media_config();
                                                let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                            }
                                        }),
                                ),
                        ),
                )
                // Center description
                .child(
                    v_flex()
                        .flex_1()
                        .gap_1()
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .text_color(if active {
                                            theme.foreground
                                        } else {
                                            theme.muted_foreground
                                        })
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .px_1_5()
                                        .py_0p5()
                                        .rounded(theme.radius)
                                        .bg(theme.muted.opacity(0.6))
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(tag),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(desc),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground.opacity(0.8))
                                .child(match filter.kind {
                                    glyph_protocol::FilterKind::NoiseReduction => {
                                        format!("Шумоподавление: {} dB · Порог: -50 dB", (filter.intensity * 20.0).round() as u32)
                                    }
                                    glyph_protocol::FilterKind::HighPass => {
                                        format!("Частота среза: {} Гц (Roll-off: 12 dB/oct)", (filter.intensity * 160.0).round() as u32)
                                    }
                                    glyph_protocol::FilterKind::Compressor => {
                                        format!("Сжатие динамики: Ratio {}:1 · Attack: 20ms · Release: 250ms", (2.0 + filter.intensity * 6.0).round() as u32)
                                    }
                                    glyph_protocol::FilterKind::Limiter => {
                                        format!("Ограничение пиков: Threshold {:.2} · Out 0.95", 0.8 + filter.intensity * 0.19)
                                    }
                                }),
                        ),
                )
                // Right controls
                .child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .child(
                            v_flex()
                                .gap_1()
                                .items_end()
                                .child(
                                    h_flex()
                                        .gap_1_5()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .child("Сила:"),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_bold()
                                                .text_color(if active {
                                                    theme.foreground
                                                } else {
                                                    theme.muted_foreground
                                                })
                                                .child(format!("{}%", pct)),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .child(
                                            Button::new(format!("set-sub10-{}", ix))
                                                .ghost()
                                                .xsmall()
                                                .label("-10%")
                                                .disabled(!f_enabled)
                                                .on_click({
                                                    let commands = commands.clone();
                                                    move |_, _, cx| {
                                                        Preferences::update(cx, |p| {
                                                            if let Some(f) = p.ffmpeg_filters.filters.get_mut(ix) {
                                                                f.intensity = (f.intensity - 0.1).clamp(0.05, 1.0);
                                                            }
                                                        });
                                                        let cfg = Preferences::global(cx).media_config();
                                                        let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                                    }
                                                }),
                                        )
                                        .child(
                                            Button::new(format!("set-add10-{}", ix))
                                                .ghost()
                                                .xsmall()
                                                .label("+10%")
                                                .disabled(!f_enabled)
                                                .on_click({
                                                    let commands = commands.clone();
                                                    move |_, _, cx| {
                                                        Preferences::update(cx, |p| {
                                                            if let Some(f) = p.ffmpeg_filters.filters.get_mut(ix) {
                                                                f.intensity = (f.intensity + 0.1).clamp(0.05, 1.0);
                                                            }
                                                        });
                                                        let cfg = Preferences::global(cx).media_config();
                                                        let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                                    }
                                                }),
                                        )
                                        .child(
                                            Button::new(format!("set-set50-{}", ix))
                                                .ghost()
                                                .xsmall()
                                                .label("50%")
                                                .disabled(!f_enabled)
                                                .on_click({
                                                    let commands = commands.clone();
                                                    move |_, _, cx| {
                                                        Preferences::update(cx, |p| {
                                                            if let Some(f) = p.ffmpeg_filters.filters.get_mut(ix) {
                                                                f.intensity = 0.5;
                                                            }
                                                        });
                                                        let cfg = Preferences::global(cx).media_config();
                                                        let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                                    }
                                                }),
                                        )
                                        .child(
                                            Button::new(format!("set-set75-{}", ix))
                                                .ghost()
                                                .xsmall()
                                                .label("75%")
                                                .disabled(!f_enabled)
                                                .on_click({
                                                    let commands = commands.clone();
                                                    move |_, _, cx| {
                                                        Preferences::update(cx, |p| {
                                                            if let Some(f) = p.ffmpeg_filters.filters.get_mut(ix) {
                                                                f.intensity = 0.75;
                                                            }
                                                        });
                                                        let cfg = Preferences::global(cx).media_config();
                                                        let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                                    }
                                                }),
                                        ),
                                ),
                        )
                        .child(
                            Switch::new(format!("set-switch-filter-{}", ix))
                                .checked(f_enabled)
                                .on_click({
                                    let commands = commands.clone();
                                    move |checked, _, cx| {
                                        Preferences::update(cx, |p| {
                                            if let Some(f) = p.ffmpeg_filters.filters.get_mut(ix) {
                                                f.enabled = *checked;
                                            }
                                        });
                                        let cfg = Preferences::global(cx).media_config();
                                        let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                    }
                                }),
                        ),
                )
        }));

    // 4. Formula preview bar
    let formula_desc = pipeline.to_filtergraph_desc();
    let formula_bar = h_flex()
        .id("settings-filter-formula-bar")
        .w_full()
        .px_3()
        .py_2()
        .rounded(theme.radius)
        .bg(theme.muted.opacity(0.3))
        .border_1()
        .border_color(theme.border)
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(theme.muted_foreground)
                        .child("Filtergraph:"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.foreground)
                        .child(if formula_desc.is_empty() {
                            "anull (bypass)".to_string()
                        } else {
                            formula_desc.clone()
                        }),
                ),
        )
        .child(
            Button::new("set-btn-copy-formula")
                .ghost()
                .xsmall()
                .icon(IconName::Copy)
                .label("Копировать")
                .tooltip("Скопировать строку filtergraph в буфер обмена")
                .on_click(move |_, window, cx| {
                    let text = if formula_desc.is_empty() {
                        "anull".to_string()
                    } else {
                        formula_desc.clone()
                    };
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
                    window.push_notification("Строка filtergraph скопирована", cx);
                }),
        );

    v_flex()
        .w_full()
        .gap_3p5()
        .child(flow_diagram)
        .child(control_bar)
        .child(filters_list)
        .child(formula_bar)
        .into_any_element()
}

pub fn settings_ui(commands: mpsc::Sender<AppCommand>, cx: &App) -> Settings {
    let devices = AudioDevicesState::global(cx);
    let input_options = devices.inputs.clone();
    let output_options = devices.outputs.clone();

    Settings::new("glyph-settings")
        .sidebar_width(px(200.))
        .page(
            SettingPage::new("Внешний вид")
                .icon(IconName::Sun)
                .description("Тема оформления, размер шрифта и скругления.")
                .default_open(true)
                .group(
                    SettingGroup::new()
                        .title("Тема оформления")
                        .item(
                            SettingItem::new(
                                "Режим цвета",
                                SettingField::dropdown(
                                    vec![
                                        ("system".into(), "Системный".into()),
                                        ("light".into(), "Светлый".into()),
                                        ("dark".into(), "Тёмный".into()),
                                    ],
                                    |cx| {
                                        SharedString::from(
                                            Preferences::global(cx).appearance.as_key(),
                                        )
                                    },
                                    |value, cx| {
                                        Preferences::update(cx, |prefs| {
                                            prefs.appearance = AppearanceMode::from_key(&value);
                                        });
                                    },
                                )
                                .default_value(SharedString::from(AppearanceMode::System.as_key())),
                            )
                            .description("Следовать оформлению системы или зафиксировать тему.")
                            .keywords([
                                "тема",
                                "темная",
                                "светлая",
                                "системная",
                                "theme",
                                "dark",
                                "light",
                                "system",
                            ]),
                        )
                        .item(
                            SettingItem::new(
                                "Размер шрифта",
                                SettingField::number_input(
                                    NumberFieldOptions {
                                        min: MIN_FONT as f64,
                                        max: MAX_FONT as f64,
                                        step: 1.0,
                                    },
                                    |cx| Preferences::global(cx).font_size as f64,
                                    |value, cx| {
                                        Preferences::update(cx, |prefs| {
                                            prefs.font_size =
                                                (value as f32).clamp(MIN_FONT, MAX_FONT);
                                        });
                                    },
                                )
                                .default_value(16.0),
                            )
                            .description("Базовый размер элементов интерфейса, в пикселях.")
                            .keywords([
                                "шрифт",
                                "текст",
                                "размер",
                                "scale",
                                "font",
                            ]),
                        ),
                )
                .group(
                    SettingGroup::new()
                        .title("Поверхности")
                        .item(
                            SettingItem::new(
                                "Радиус скругления",
                                SettingField::number_input(
                                    NumberFieldOptions {
                                        min: MIN_RADIUS as f64,
                                        max: MAX_RADIUS as f64,
                                        step: 1.0,
                                    },
                                    |cx| Preferences::global(cx).radius as f64,
                                    |value, cx| {
                                        Preferences::update(cx, |prefs| {
                                            prefs.radius =
                                                (value as f32).clamp(MIN_RADIUS, MAX_RADIUS);
                                        });
                                    },
                                )
                                .default_value(8.0),
                            )
                            .description("Скругление кнопок, полей ввода и сообщений.")
                            .keywords([
                                "радиус",
                                "скругление",
                                "round",
                                "radius",
                            ]),
                        )
                        .item(
                            SettingItem::new(
                                "Тени",
                                SettingField::switch(
                                    |cx| Preferences::global(cx).shadow,
                                    |value, cx| {
                                        Preferences::update(cx, |prefs| prefs.shadow = value);
                                    },
                                )
                                .default_value(true),
                            )
                            .description("Глубина и тени диалогов, меню и панелей.")
                            .keywords([
                                "тени",
                                "глубина",
                                "shadow",
                                "depth",
                            ]),
                        ),
                )
                .group(
                    SettingGroup::new()
                        .title("Макет")
                        .item(
                            SettingItem::new(
                                "Стиль макета",
                                SettingField::dropdown(
                                    vec![
                                        ("seamless".into(), "Бесшовный (классический)".into()),
                                        ("card".into(), "Блочный (карточки)".into()),
                                    ],
                                    |cx| {
                                        SharedString::from(
                                            Preferences::global(cx).layout_style.as_key(),
                                        )
                                    },
                                    |value, cx| {
                                        Preferences::update(cx, |prefs| {
                                            prefs.layout_style = LayoutStyle::from_key(&value);
                                        });
                                    },
                                )
                                .default_value(SharedString::from(LayoutStyle::Seamless.as_key())),
                            )
                            .description("Сплошной полноэкранный рабочий стол или раздельные плавающие блоки.")
                            .keywords([
                                "макет",
                                "стиль",
                                "блоки",
                                "карточки",
                                "бесшовный",
                                "layout",
                                "seamless",
                                "card",
                            ]),
                        )
                        .item(
                            SettingItem::new(
                                "Положение боковой панели",
                                SettingField::dropdown(
                                    vec![
                                        ("left".into(), "Слева".into()),
                                        ("right".into(), "Справа".into()),
                                    ],
                                    |cx| {
                                        if Preferences::global(cx).sidebar_side.is_right() {
                                            "right".into()
                                        } else {
                                            "left".into()
                                        }
                                    },
                                    |value, cx| {
                                        Preferences::update(cx, |prefs| {
                                            prefs.sidebar_side = if value == "right" {
                                                Side::Right
                                            } else {
                                                Side::Left
                                            };
                                        });
                                    },
                                )
                                .default_value(SharedString::from("left")),
                            )
                            .description("Расположение списка чатов (слева или справа от диалога).")
                            .keywords([
                                "сайдбар",
                                "панель",
                                "сторона",
                                "слева",
                                "справа",
                                "sidebar",
                                "layout",
                            ]),
                        )
                        .item(
                            SettingItem::new(
                                "Стиль кнопок окна",
                                SettingField::dropdown(
                                    vec![
                                        ("system".into(), "Системный (по умолчанию)".into()),
                                        ("windows".into(), "Windows".into()),
                                        ("macos".into(), "macOS (светофор)".into()),
                                    ],
                                    |cx| {
                                        SharedString::from(
                                            Preferences::global(cx).window_controls_style.as_key(),
                                        )
                                    },
                                    |value, cx| {
                                        Preferences::update(cx, |prefs| {
                                            prefs.window_controls_style =
                                                WindowControlsStyle::from_key(&value);
                                        });
                                    },
                                )
                                .default_value(SharedString::from(
                                    WindowControlsStyle::System.as_key(),
                                )),
                            )
                            .description("Вид кнопок управления окном в плавающем тулбаре.")
                            .keywords([
                                "кнопки",
                                "окно",
                                "светофор",
                                "macos",
                                "windows",
                                "тулбар",
                                "controls",
                            ]),
                        ),
                ),
        )
        .page(
            SettingPage::new("Голос и звук")
                .icon(IconName::Volume2)
                .description("Настройка микрофона, динамиков и проверка качества звука.")
                .group(
                    SettingGroup::new()
                        .title("Устройства")
                        .item(
                            SettingItem::new(
                                "Микрофон",
                                SettingField::scrollable_dropdown(
                                    input_options,
                                    |cx| Preferences::global(cx).audio_input_device.clone().into(),
                                    {
                                        let commands = commands.clone();
                                        move |value, cx| {
                                            let val_str = value.to_string();
                                            Preferences::update(cx, |prefs| {
                                                prefs.audio_input_device = val_str.clone();
                                            });
                                            let out_dev =
                                                Preferences::global(cx).audio_output_device.clone();
                                            let _ = commands.try_send(AppCommand::SetAudioDevices {
                                                input: if val_str == "default" {
                                                    None
                                                } else {
                                                    Some(val_str)
                                                },
                                                output: if out_dev == "default" {
                                                    None
                                                } else {
                                                    Some(out_dev)
                                                },
                                            });
                                        }
                                    },
                                )
                                .default_value(SharedString::from("default")),
                            )
                            .description("Устройство ввода для голосовых и видеозвонков.")
                            .keywords([
                                "микрофон",
                                "звук",
                                "ввод",
                                "запись",
                                "аудио",
                                "mic",
                                "microphone",
                                "input",
                            ]),
                        )
                        .item(
                            SettingItem::new(
                                "Динамики",
                                SettingField::scrollable_dropdown(
                                    output_options,
                                    |cx| Preferences::global(cx).audio_output_device.clone().into(),
                                    {
                                        let commands = commands.clone();
                                        move |value, cx| {
                                            let val_str = value.to_string();
                                            Preferences::update(cx, |prefs| {
                                                prefs.audio_output_device = val_str.clone();
                                            });
                                            let in_dev =
                                                Preferences::global(cx).audio_input_device.clone();
                                            let _ = commands.try_send(AppCommand::SetAudioDevices {
                                                input: if in_dev == "default" {
                                                    None
                                                } else {
                                                    Some(in_dev)
                                                },
                                                output: if val_str == "default" {
                                                    None
                                                } else {
                                                    Some(val_str)
                                                },
                                            });
                                        }
                                    },
                                )
                                .default_value(SharedString::from("default")),
                            )
                            .description("Устройство вывода звука звонков и уведомлений.")
                            .keywords([
                                "динамики",
                                "наушники",
                                "звук",
                                "вывод",
                                "воспроизведение",
                                "аудио",
                                "speaker",
                                "headphones",
                                "output",
                            ]),
                        )
                        .item(
                            SettingItem::new(
                                "Список устройств",
                                SettingField::render(|_, _window, cx| {
                                    let is_loading = AudioDevicesState::global(cx).is_loading;
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .child(
                                            Button::new("btn-refresh-audio-devices")
                                                .outline()
                                                .icon(IconName::RotateCw)
                                                .label(if is_loading {
                                                    "Поиск устройств…"
                                                } else {
                                                    "Обновить список"
                                                })
                                                .disabled(is_loading)
                                                .on_click(|_, window, cx| {
                                                    refresh_audio_devices(window, cx);
                                                }),
                                        )
                                }),
                            )
                            .description(
                                "Пересканировать подключенные микрофоны и динамики.",
                            )
                            .keywords([
                                "обновить",
                                "поиск",
                                "устройства",
                                "звук",
                                "refresh",
                                "devices",
                            ]),
                        ),
                )
                .group(
                    SettingGroup::new()
                        .title("Проверка звука")
                        .item(
                            SettingItem::new(
                                "Динамики",
                                SettingField::render(|_, _, cx| render_output_test_field(cx)),
                            )
                            .description(
                                "Воспроизвести приятный тестовый сигнал через выбранное устройство.",
                            )
                            .keywords(["тест", "динамики", "звук", "проверка", "test", "sound"]),
                        )
                        .item(
                            SettingItem::new(
                                "Микрофон",
                                SettingField::render(|_, _, cx| render_mic_test_field(cx)),
                            )
                            .description(
                                "Проверьте чувствительность микрофона и услышьте собственный голос в реальном времени.",
                            )
                            .keywords([
                                "тест",
                                "микрофон",
                                "уровень",
                                "громкость",
                                "чувствительность",
                                "голос",
                                "mic",
                                "test",
                                "level",
                            ]),
                        ),
                )
                .group(
                    SettingGroup::new()
                        .title("Качество звука и видео")
                        .item(
                            SettingItem::new(
                                "Каналы звука",
                                SettingField::dropdown(
                                    vec![
                                        ("auto".into(), AudioChannelsMode::Auto.label().into()),
                                        ("mono".into(), AudioChannelsMode::Mono.label().into()),
                                        ("stereo".into(), AudioChannelsMode::Stereo.label().into()),
                                    ],
                                    |cx| {
                                        SharedString::from(
                                            Preferences::global(cx).audio_channels.as_key(),
                                        )
                                    },
                                    {
                                        let commands = commands.clone();
                                        move |value, cx| {
                                            Preferences::update(cx, |prefs| {
                                                prefs.audio_channels =
                                                    AudioChannelsMode::from_key(&value);
                                            });
                                            let cfg = Preferences::global(cx).media_config();
                                            let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                        }
                                    },
                                )
                                .default_value(SharedString::from(AudioChannelsMode::Auto.as_key())),
                            )
                            .description(
                                "Моно для чистой речи без посторонних шумов или Стерео для трансляции музыки.",
                            )
                            .keywords(["моно", "стерео", "каналы", "звук", "mono", "stereo", "channels"]),
                        )
                        .item(
                            SettingItem::new(
                                "Качество кодирования звука",
                                SettingField::dropdown(
                                    vec![
                                        ("auto".into(), AudioQualityMode::Auto.label().into()),
                                        ("low".into(), AudioQualityMode::Low.label().into()),
                                        ("standard".into(), AudioQualityMode::Standard.label().into()),
                                        ("high".into(), AudioQualityMode::High.label().into()),
                                        ("studio".into(), AudioQualityMode::Studio.label().into()),
                                        ("ultra".into(), AudioQualityMode::Ultra.label().into()),
                                    ],
                                    |cx| {
                                        SharedString::from(
                                            Preferences::global(cx).audio_quality.as_key(),
                                        )
                                    },
                                    {
                                        let commands = commands.clone();
                                        move |value, cx| {
                                            Preferences::update(cx, |prefs| {
                                                prefs.audio_quality =
                                                    AudioQualityMode::from_key(&value);
                                            });
                                            let cfg = Preferences::global(cx).media_config();
                                            let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                        }
                                    },
                                )
                                .default_value(SharedString::from(AudioQualityMode::Auto.as_key())),
                            )
                            .description(
                                "Битрейт голосового кодека Opus: от экономного до Hi-Fi 128 кбит/с.",
                            )
                            .keywords([
                                "качество",
                                "битрейт",
                                "opus",
                                "кодирование",
                                "авто",
                                "bitrate",
                                "quality",
                            ]),
                        )
                        .item(
                            SettingItem::new(
                                "Качество видеопотока",
                                SettingField::dropdown(
                                    vec![
                                        ("auto".into(), VideoQualityMode::Auto.label().into()),
                                        ("sd480p".into(), VideoQualityMode::Sd480p.label().into()),
                                        ("hd720p".into(), VideoQualityMode::Hd720p.label().into()),
                                        ("fhd1080p".into(), VideoQualityMode::Fhd1080p.label().into()),
                                    ],
                                    |cx| {
                                        SharedString::from(
                                            Preferences::global(cx).video_quality.as_key(),
                                        )
                                    },
                                    {
                                        let commands = commands.clone();
                                        move |value, cx| {
                                            Preferences::update(cx, |prefs| {
                                                prefs.video_quality =
                                                    VideoQualityMode::from_key(&value);
                                            });
                                            let cfg = Preferences::global(cx).media_config();
                                            let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                                        }
                                    },
                                )
                                .default_value(SharedString::from(VideoQualityMode::Auto.as_key())),
                            )
                            .description(
                                "Разрешение камеры и битрейт видео при видеозвонках.",
                            )
                            .keywords([
                                "видео",
                                "разрешение",
                                "fps",
                                "камера",
                                "hd",
                                "1080p",
                                "720p",
                                "video",
                            ]),
                        )
                        .item(
                            SettingItem::new(
                                "Монитор качества и потоков",
                                SettingField::render(|_, _, cx| render_media_telemetry_field(cx)),
                            )
                            .description(
                                "Сводные параметры исходящего аудио/видео сигнала и статус кодеков.",
                            )
                            .keywords(["монитор", "параметры", "битрейт", "качество", "stats"]),
                        ),
                )
                .group(
                    SettingGroup::new()
                        .title("FFmpeg фильтры и обработка звука")
                        .item(
                            SettingItem::new(
                                "Аудио-фильтры FFmpeg",
                                SettingField::render({
                                    let commands = commands.clone();
                                    move |_, window, cx| {
                                        render_ffmpeg_controls_field(commands.clone(), window, cx)
                                    }
                                }),
                            )
                            .description(
                                "Включение фильтрации и расширенная настройка цепочки (шумоподавление, срезы, компрессия, лимитер).",
                            )
                            .keywords([
                                "фильтры",
                                "ffmpeg",
                                "шумоподавление",
                                "компрессор",
                                "лимитер",
                                "эталон",
                                "afftdn",
                                "highpass",
                                "filters",
                            ]),
                        ),
                ),
        )
        .page(
            SettingPage::new("Фильтры FFmpeg")
                .icon(IconName::SlidersHorizontal)
                .description("Цепочка обработки звука FFmpeg, порядок звеньев и эталонная калибровка.")
                .group(
                    SettingGroup::new()
                        .title("Управление цепочкой фильтрации")
                        .item(
                            SettingItem::new(
                                "Параметры фильтров FFmpeg",
                                SettingField::render({
                                    let commands = commands.clone();
                                    move |_, window, cx| {
                                        render_ffmpeg_full_settings_panel(commands.clone(), window, cx)
                                    }
                                }),
                            )
                            .description("Интерактивная настройка порядка фильтров, параметров и эталона.")
                            .keywords([
                                "фильтры",
                                "ffmpeg",
                                "шумоподавление",
                                "компрессор",
                                "лимитер",
                                "эталон",
                                "afftdn",
                                "highpass",
                                "filters",
                            ]),
                        ),
                ),
        )
        .page(
            SettingPage::new("Сервер и сеть")
                .icon(IconName::Globe)
                .description("Настройка облачного сервера Glyph, синхронизации чатов и P2P соединений.")
                .group(
                    SettingGroup::new()
                        .title("Облачный сервер")
                        .item(
                            SettingItem::new(
                                "Тикет / ID сервера",
                                SettingField::input(
                                    |cx| Preferences::global(cx).server_ticket.clone().into(),
                                    |value, cx| {
                                        Preferences::update(cx, |prefs| {
                                            prefs.server_ticket = value.to_string();
                                        });
                                    },
                                )
                                .default_value(SharedString::from("")),
                            )
                            .description("Инвайт-тикет (glyph1:...) или Endpoint ID сервера Glyph для синхронизации и доставки через iroh.")
                            .keywords([
                                "сервер",
                                "облако",
                                "тикет",
                                "ticket",
                                "server",
                                "sync",
                                "cloud",
                                "iroh",
                            ]),
                        )
                        .item(
                            SettingItem::new(
                                "Проверка связи",
                                SettingField::render(|_, _, _cx| {
                                    Button::new("btn-check-server-conn")
                                        .outline()
                                        .icon(IconName::Globe)
                                        .label("Проверить сервер")
                                        .on_click(|_, window, cx| {
                                            let ticket = Preferences::global(cx).server_ticket.clone();
                                            if ticket.trim().is_empty() {
                                                window.push_notification("Укажите тикет или ID сервера", cx);
                                                return;
                                            }
                                            window.push_notification("Проверка соединения с сервером через iroh…", cx);
                                            let handle = crate::updater::tokio_handle();
                                            window
                                                .spawn(cx, async move |cx| {
                                                    let (tx, rx) = tokio::sync::oneshot::channel();
                                                    handle.spawn(async move {
                                                        let ok = match glyph_sync::parse_server_addr(&ticket) {
                                                            Ok(addr) => {
                                                                match iroh::Endpoint::builder(iroh::endpoint::presets::N0).bind().await {
                                                                    Ok(ep) => {
                                                                        match tokio::time::timeout(
                                                                            std::time::Duration::from_secs(5),
                                                                            ep.connect(addr, glyph_protocol::SYNC_ALPN),
                                                                        ).await {
                                                                            Ok(Ok(conn)) => {
                                                                                conn.close(0u32.into(), b"ping");
                                                                                true
                                                                            }
                                                                            _ => false,
                                                                        }
                                                                    }
                                                                    Err(_) => false,
                                                                }
                                                            }
                                                            Err(_) => false,
                                                        };
                                                        let _ = tx.send(ok);
                                                    });

                                                    let ok = rx.await.unwrap_or(false);
                                                    let _ = cx.update(|window, cx| {
                                                        if ok {
                                                            window.push_notification("Сервер доступен и отвечает по iroh (QUIC OK)", cx);
                                                        } else {
                                                            window.push_notification("Не удалось подключиться к серверу по iroh", cx);
                                                        }
                                                    });
                                                })
                                                .detach();
                                        })
                                }),
                            )
                            .description("Тестирование доступности сервера Glyph через iroh.")
                            .keywords(["пинг", "проверка", "тест", "ping", "test", "health", "iroh"]),
                        ),
                )
                .group(
                    SettingGroup::new()
                        .title("Архитектура доставки")
                        .item(
                            SettingItem::new(
                                "Модель сети",
                                SettingField::render(|_, _, cx| {
                                    let theme = cx.theme();
                                    v_flex()
                                        .gap_1()
                                        .child(
                                            h_flex()
                                                .gap_2()
                                                .items_center()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_semibold()
                                                        .text_color(theme.chart_bullish)
                                                        .child("Гибридная (Облако + P2P)"),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .child("E2EE чаты синхронизируются через сервер; голосовые звонки и секретные чаты — прямой P2P."),
                                        )
                                }),
                            )
                            .description("Обычные чаты шифруются MLS и хранятся на сервере для доставки на все ваши устройства. Звонки и секретные чаты не проходят через сервер.")
                            .keywords(["p2p", "mls", "гибрид", "сеть", "e2ee", "network", "hybrid"]),
                        ),
                ),
        )
        .page(
            SettingPage::new("Данные")
                .icon(IconName::Folder)
                .description("Локальные файлы хранилища и резервное копирование.")
                .group(
                    SettingGroup::new().title("Хранилище").item(
                        SettingItem::new(
                            "Папка данных",
                            SettingField::render(|_, _, cx| {
                                let path = glyph_core::data_dir().display().to_string();
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(path.clone()),
                                    )
                                    .child(
                                        Button::new("copy-data-dir")
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::Copy)
                                            .tooltip("Скопировать путь")
                                            .on_click(move |_, window, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    path.clone(),
                                                ));
                                                window.push_notification("Путь скопирован", cx);
                                            }),
                                    )
                            }),
                        )
                        .description(
                            "Здесь хранятся ключи идентификации, история чатов, медиа и настройки.",
                        )
                        .keywords([
                            "папка",
                            "путь",
                            "директория",
                            "хранилище",
                            "folder",
                            "path",
                        ]),
                    ),
                )
                .group(
                    SettingGroup::new()
                        .title("Резервное копирование")
                        .item(
                            SettingItem::new(
                                "Экспорт копии",
                                SettingField::render({
                                    let commands = commands.clone();
                                    move |_, _, _| {
                                        let commands = commands.clone();
                                        Button::new("backup-settings")
                                            .primary()
                                            .label("Создать копию…")
                                            .on_click(move |_, window, cx| {
                                                open_backup_dialog(window, cx, commands.clone());
                                            })
                                    }
                                }),
                            )
                            .description(
                                "Сохраните профиль, историю чатов или настройки оформления в JSON.",
                            )
                            .keywords([
                                "бекап",
                                "экспорт",
                                "копия",
                                "сохранить",
                                "json",
                                "backup",
                            ]),
                        )
                        .item(
                            SettingItem::new(
                                "Импорт копии",
                                SettingField::render({
                                    let commands = commands.clone();
                                    move |_, _, _| {
                                        let commands = commands.clone();
                                        Button::new("restore-settings")
                                            .label("Восстановить…")
                                            .on_click(move |_, window, cx| {
                                                do_restore(window, cx, commands.clone());
                                            })
                                    }
                                }),
                            )
                            .description(
                                "Восстановите профиль, чаты или настройки из резервной копии.",
                            )
                            .keywords([
                                "восстановление",
                                "импорт",
                                "копия",
                                "restore",
                                "backup",
                            ]),
                        ),
                ),
        )
        .page(
            SettingPage::new("Обновления")
                .icon(IconName::RotateCw)
                .description("Проверка и установка обновлений Glyph из GitHub.")
                .group(
                    SettingGroup::new()
                        .title("Версия и обновления")
                        .item(
                            SettingItem::new(
                                "Текущая версия",
                                SettingField::render(|_, _, _cx| {
                                    let cur_ver = updater::current_version();
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .child(
                                            div().text_sm().font_medium().child(cur_ver.display()),
                                        )
                                        .child(
                                            Button::new("btn-open-repo")
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::Github)
                                                .tooltip("Репозиторий релизов на GitHub")
                                                .on_click(|_, _, _| {
                                                    let _ = open::that(updater::REPO_URL);
                                                }),
                                        )
                                }),
                            )
                            .description("Официальный репозиторий: glyph-messenger/glyph-release")
                            .keywords([
                                "version",
                                "версия",
                                "релиз",
                                "github",
                            ]),
                        )
                        .item(
                            SettingItem::new(
                                "Обновление",
                                SettingField::render(|_, _, cx| render_updater_field(cx)),
                            )
                            .description(
                                "Проверка наличия новых сборок и автоматическая установка.",
                            )
                            .keywords([
                                "update",
                                "обновление",
                                "проверка",
                            ]),
                        ),
                )
                .group(
                    SettingGroup::new()
                        .title("Параметры проверки")
                        .item(
                            SettingItem::new(
                                "Автопроверка при запуске",
                                SettingField::switch(
                                    |cx| Preferences::global(cx).check_updates_on_startup,
                                    |value, cx| {
                                        Preferences::update(cx, |prefs| {
                                            prefs.check_updates_on_startup = value;
                                        });
                                    },
                                )
                                .default_value(true),
                            )
                            .description(
                                "Автоматически проверять наличие обновлений при старте Glyph.",
                            )
                            .keywords([
                                "auto",
                                "startup",
                                "автопроверка",
                                "запуск",
                            ]),
                        )
                        .item(
                            SettingItem::new(
                                "Предварительные версии",
                                SettingField::switch(
                                    |cx| Preferences::global(cx).include_prereleases,
                                    |value, cx| {
                                        Preferences::update(cx, |prefs| {
                                            prefs.include_prereleases = value;
                                        });
                                    },
                                )
                                .default_value(true),
                            )
                            .description(
                                "Учитывать сборки предварительного тестирования (pre-release).",
                            )
                            .keywords([
                                "prerelease",
                                "pre",
                                "бета",
                                "тест",
                            ]),
                        ),
                ),
        )
}

fn render_updater_field(cx: &App) -> AnyElement {
    let state = UpdaterState::global(cx).clone();
    let theme = cx.theme();

    match state.status {
        UpdateStatus::Idle => h_flex()
            .gap_2()
            .items_center()
            .child(
                Button::new("btn-check-updates")
                    .primary()
                    .icon(IconName::RotateCw)
                    .label("Проверить сейчас")
                    .on_click(|_, window, cx| {
                        updater::trigger_check(window, cx);
                    }),
            )
            .into_any_element(),
        UpdateStatus::Checking => h_flex()
            .gap_2()
            .items_center()
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("Проверка обновлений на GitHub..."),
            )
            .into_any_element(),
        UpdateStatus::UpToDate { ref latest_version, checked_at, .. } => {
            let checked_str = if checked_at > 0 { "только что" } else { "" };
            v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(div().size(px(8.)).rounded_full().bg(theme.chart_bullish))
                        .child(
                            div().text_sm().font_medium().text_color(theme.chart_bullish).child(
                                format!("У вас установлена последняя версия ({latest_version})"),
                            ),
                        ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(format!("Проверено: {checked_str}")),
                        )
                        .child(
                            Button::new("btn-recheck-updates")
                                .ghost()
                                .xsmall()
                                .icon(IconName::RotateCw)
                                .tooltip("Проверить снова")
                                .on_click(|_, window, cx| {
                                    updater::trigger_check(window, cx);
                                }),
                        ),
                )
                .into_any_element()
        }
        UpdateStatus::Available { ref current_version, ref target_version, ref release } => {
            let release_clone = release.clone();
            let release_url = release.html_url.clone();
            let notes = release.body.as_deref().unwrap_or("Нет описания изменений.");

            v_flex()
                .gap_3()
                .w_full()
                .p_3()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.primary.opacity(0.3))
                .bg(theme.primary.opacity(0.05))
                .child(
                    h_flex().justify_between().items_center().child(
                        v_flex()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(theme.primary)
                                    .child(format!("Доступно обновление: {target_version}")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(format!("Текущая версия: {current_version}")),
                            ),
                    ),
                )
                .child(
                    div()
                        .id("update-release-notes")
                        .text_xs()
                        .text_color(theme.foreground)
                        .max_h(px(150.))
                        .overflow_y_scroll()
                        .p_2()
                        .rounded(theme.radius)
                        .bg(theme.muted.opacity(0.3))
                        .child(notes.to_string()),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            Button::new("btn-install-update")
                                .primary()
                                .label("Обновить сейчас")
                                .on_click(move |_, window, cx| {
                                    updater::trigger_install(window, cx, release_clone.clone());
                                }),
                        )
                        .child(
                            Button::new("btn-open-github")
                                .outline()
                                .label("Открыть на GitHub")
                                .icon(IconName::ExternalLink)
                                .on_click(move |_, _, _| {
                                    let _ = open::that(&release_url);
                                }),
                        ),
                )
                .into_any_element()
        }
        UpdateStatus::Downloading { ref target_version, downloaded, total, percent } => {
            let dl_mb = downloaded as f64 / (1024.0 * 1024.0);
            let total_str = if let Some(tot) = total {
                let tot_mb = tot as f64 / (1024.0 * 1024.0);
                format!("{dl_mb:.1} МБ / {tot_mb:.1} МБ ({percent:.0}%)")
            } else {
                format!("{dl_mb:.1} МБ")
            };

            v_flex()
                .gap_2()
                .w_full()
                .p_3()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.border)
                .child(div().text_sm().font_medium().child(format!("Загрузка {target_version}…")))
                .child(div().text_xs().text_color(theme.muted_foreground).child(total_str))
                .into_any_element()
        }
        UpdateStatus::Extracting { ref target_version } => v_flex()
            .gap_2()
            .w_full()
            .p_3()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .child(div().text_sm().font_medium().child(format!("Установка {target_version}…")))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("Распаковка и подготовка новой версии..."),
            )
            .into_any_element(),
        UpdateStatus::ReadyToRestart { ref target_version } => v_flex()
            .gap_3()
            .w_full()
            .p_3()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.chart_bullish.opacity(0.3))
            .bg(theme.chart_bullish.opacity(0.08))
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(theme.chart_bullish)
                    .child(format!("Обновление {target_version} успешно установлено!")),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.foreground)
                    .child("Для применения обновления необходимо перезапустить мессенджер."),
            )
            .child(Button::new("btn-restart-app").primary().label("Перезапустить сейчас").on_click(
                |_, _, _| {
                    let _ = updater::restart_application();
                },
            ))
            .into_any_element(),
        UpdateStatus::Error { ref message } => {
            let msg = message.clone();
            v_flex()
                .gap_2()
                .w_full()
                .p_3()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.danger.opacity(0.3))
                .bg(theme.danger.opacity(0.08))
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(theme.danger)
                        .child("Ошибка обновления"),
                )
                .child(div().text_xs().text_color(theme.muted_foreground).child(msg))
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            Button::new("btn-retry-check").primary().label("Повторить").on_click(
                                |_, window, cx| {
                                    updater::trigger_check(window, cx);
                                },
                            ),
                        )
                        .child(
                            Button::new("btn-open-repo")
                                .outline()
                                .label("Скачать с GitHub")
                                .icon(IconName::ExternalLink)
                                .on_click(|_, _, _| {
                                    let _ = open::that(updater::REPO_URL);
                                }),
                        ),
                )
                .into_any_element()
        }
    }
}

pub struct BackupPickerState {
    pub include_profile: bool,
    pub include_chats: bool,
    pub include_settings: bool,
}

impl Render for BackupPickerState {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let profile = self.include_profile;
        let chats = self.include_chats;
        let settings = self.include_settings;

        v_flex()
            .gap_2()
            .w_full()
            .child(
                h_flex()
                    .id("opt-profile")
                    .w_full()
                    .items_center()
                    .justify_between()
                    .p_2_5()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(if profile { cx.theme().primary } else { cx.theme().border })
                    .bg(if profile {
                        cx.theme().primary.opacity(0.08)
                    } else {
                        cx.theme().background
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.include_profile = !this.include_profile;
                        cx.notify();
                    }))
                    .child(
                        v_flex().child(div().text_sm().font_medium().child("Профиль")).child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Имя пользователя, статус и информация о себе"),
                        ),
                    )
                    .child(Checkbox::new("chk-profile").checked(profile).on_click(cx.listener(
                        |this, checked: &bool, _, cx| {
                            this.include_profile = *checked;
                            cx.notify();
                        },
                    ))),
            )
            .child(
                h_flex()
                    .id("opt-chats")
                    .w_full()
                    .items_center()
                    .justify_between()
                    .p_2_5()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(if chats { cx.theme().primary } else { cx.theme().border })
                    .bg(if chats {
                        cx.theme().primary.opacity(0.08)
                    } else {
                        cx.theme().background
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.include_chats = !this.include_chats;
                        cx.notify();
                    }))
                    .child(
                        v_flex().child(div().text_sm().font_medium().child("Чаты")).child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Диалоги, группы, сообщения и контакты"),
                        ),
                    )
                    .child(Checkbox::new("chk-chats").checked(chats).on_click(cx.listener(
                        |this, checked: &bool, _, cx| {
                            this.include_chats = *checked;
                            cx.notify();
                        },
                    ))),
            )
            .child(
                h_flex()
                    .id("opt-settings")
                    .w_full()
                    .items_center()
                    .justify_between()
                    .p_2_5()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(if settings { cx.theme().primary } else { cx.theme().border })
                    .bg(if settings {
                        cx.theme().primary.opacity(0.08)
                    } else {
                        cx.theme().background
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.include_settings = !this.include_settings;
                        cx.notify();
                    }))
                    .child(
                        v_flex().child(div().text_sm().font_medium().child("Настройки")).child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Оформление, тема, размер шрифта и тени"),
                        ),
                    )
                    .child(Checkbox::new("chk-settings").checked(settings).on_click(cx.listener(
                        |this, checked: &bool, _, cx| {
                            this.include_settings = *checked;
                            cx.notify();
                        },
                    ))),
            )
    }
}

fn open_backup_dialog(window: &mut Window, cx: &mut App, commands: mpsc::Sender<AppCommand>) {
    let picker = cx.new(|_| BackupPickerState {
        include_profile: true,
        include_chats: true,
        include_settings: true,
    });
    window.open_dialog(cx, move |dialog, _, _| {
        let picker = picker.clone();
        let commands = commands.clone();
        dialog
            .child(
                DialogHeader::new().child(DialogTitle::new().child("Резервное копирование")).child(
                    DialogDescription::new()
                        .child("Выберите данные для включения в резервную копию:"),
                ),
            )
            .child(picker.clone())
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("backup-cancel")
                            .outline()
                            .label("Отмена")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(Button::new("backup-ok").primary().label("Экспорт…").on_click(
                        move |_, window, cx| {
                            let profile = picker.read(cx).include_profile;
                            let chats = picker.read(cx).include_chats;
                            let settings = picker.read(cx).include_settings;
                            if !profile && !chats && !settings {
                                window.push_notification(
                                    "Выберите хотя бы один пункт для бекапа",
                                    cx,
                                );
                                return;
                            }
                            window.close_dialog(cx);
                            do_backup(window, cx, commands.clone(), profile, chats, settings);
                        },
                    )),
            )
    });
}

fn do_backup(
    window: &mut Window,
    cx: &mut App,
    commands: mpsc::Sender<AppCommand>,
    include_profile: bool,
    include_chats: bool,
    include_settings: bool,
) {
    let settings = if include_settings { Some(Preferences::global(cx).clone()) } else { None };
    window
        .spawn(cx, async move |cx| {
            let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
            let _ = commands
                .send(AppCommand::ExportStoreBackup {
                    include_profile,
                    include_chats,
                    reply: reply_tx,
                })
                .await;
            let store_data = match reply_rx.await {
                Ok(Ok(data)) => data,
                Ok(Err(err)) => {
                    let _ = cx.update(|window, cx| {
                        window.push_notification(format!("Ошибка экспорта данных: {err}"), cx);
                    });
                    return;
                }
                Err(_) => {
                    let _ = cx.update(|window, cx| {
                        window.push_notification("Служба сессии не ответила", cx);
                    });
                    return;
                }
            };

            let backup_file = build_backup_file(store_data, settings);
            let json_bytes = match serde_json::to_vec_pretty(&backup_file) {
                Ok(bytes) => bytes,
                Err(err) => {
                    let _ = cx.update(|window, cx| {
                        window.push_notification(format!("Ошибка сериализации бекапа: {err}"), cx);
                    });
                    return;
                }
            };

            let path = cx
                .background_spawn(async {
                    rfd::FileDialog::new()
                        .set_file_name("glyph-backup.json")
                        .add_filter("JSON", &["json"])
                        .save_file()
                })
                .await;

            let Some(path) = path else { return };
            let result = std::fs::write(&path, json_bytes);
            let _ = cx.update(|window, cx| match result {
                Ok(()) => {
                    window.push_notification(format!("Бекап сохранен в {}", path.display()), cx);
                }
                Err(err) => {
                    window.push_notification(format!("Ошибка записи файла: {err}"), cx);
                }
            });
        })
        .detach();
}

fn do_restore(window: &mut Window, cx: &mut App, commands: mpsc::Sender<AppCommand>) {
    window
        .spawn(cx, async move |cx| {
            let path = cx
                .background_spawn(async {
                    rfd::FileDialog::new().add_filter("JSON", &["json"]).pick_file()
                })
                .await;
            let Some(path) = path else { return };
            let raw = match std::fs::read_to_string(&path) {
                Ok(s) => s,
                Err(err) => {
                    let _ = cx.update(|window, cx| {
                        window.push_notification(format!("Ошибка чтения файла: {err}"), cx);
                    });
                    return;
                }
            };

            let (store_data, settings_opt) =
                if let Ok(backup) = serde_json::from_str::<BackupFile>(&raw) {
                    (parse_store_backup(&backup), backup.settings)
                } else if let Ok(legacy_prefs) = serde_json::from_str::<Preferences>(&raw) {
                    (StoreBackupData::default(), Some(legacy_prefs))
                } else {
                    let _ = cx.update(|window, cx| {
                        window.push_notification("Неверный формат файла резервной копии", cx);
                    });
                    return;
                };

            let settings_restored = if let Some(prefs) = settings_opt {
                let _ = cx.update(|window, cx| {
                    *Preferences::global_mut(cx) = prefs.clone();
                    prefs.apply(Some(window), cx);
                    let _ = prefs.save();
                });
                true
            } else {
                false
            };

            let has_store_data = store_data.profile.is_some()
                || store_data.chats.is_some()
                || store_data.contacts.is_some()
                || store_data.messages.is_some();

            let report_opt = if has_store_data {
                let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
                let _ = commands
                    .send(AppCommand::ImportStoreBackup { data: store_data, reply: reply_tx })
                    .await;
                reply_rx.await.ok().and_then(|res| res.ok())
            } else {
                None
            };

            let _ = cx.update(|window, cx| {
                let mut parts = Vec::new();
                if settings_restored {
                    parts.push("настройки".to_string());
                }
                if let Some(report) = report_opt {
                    if report.profile_imported {
                        parts.push("профиль".to_string());
                    }
                    if report.chats_imported > 0 || report.messages_imported > 0 {
                        parts.push(format!(
                            "чаты ({}) и сообщения ({})",
                            report.chats_imported, report.messages_imported
                        ));
                    }
                    if report.contacts_imported > 0 {
                        parts.push(format!("контакты ({})", report.contacts_imported));
                    }
                }
                if parts.is_empty() {
                    window.push_notification(
                        "Резервная копия не содержит данных для восстановления",
                        cx,
                    );
                } else {
                    window.push_notification(format!("Восстановлено: {}", parts.join(", ")), cx);
                }
            });
        })
        .detach();
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackupFile {
    #[serde(default = "default_backup_version")]
    pub version: u32,
    #[serde(default)]
    pub timestamp_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<ProfileBackupJson>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chats: Option<Vec<ChatBackupJson>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub messages: Option<Vec<MessageBackupJson>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contacts: Option<Vec<ContactBackupJson>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<Preferences>,
}

fn default_backup_version() -> u32 {
    1
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProfileBackupJson {
    pub display_name: String,
    pub bio: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar_hash: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChatBackupJson {
    pub id: String,
    pub kind: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peer: Option<String>,
    pub members: Vec<String>,
    pub created_ms: u64,
    pub last_message_ms: u64,
    pub last_preview: String,
    pub unread: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MessageBackupJson {
    pub id: String,
    pub chat_id: String,
    pub sender: String,
    pub body: String,
    pub timestamp_ms: u64,
    pub status: String,
    pub outgoing: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ContactBackupJson {
    pub endpoint_id: String,
    pub display_name: String,
    pub bio: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relay_url: Option<String>,
    pub addrs: Vec<String>,
    pub added_ms: u64,
    pub last_seen_ms: u64,
}

fn build_backup_file(data: StoreBackupData, settings: Option<Preferences>) -> BackupFile {
    let profile = data.profile.map(|p| ProfileBackupJson {
        display_name: p.display_name,
        bio: p.bio,
        status: p.status,
        avatar_hash: p.avatar_hash.map(|h| h.to_string()),
    });
    let chats = data.chats.map(|list| {
        list.into_iter()
            .map(|c| ChatBackupJson {
                id: c.id.to_string(),
                kind: match c.kind {
                    ChatKind::Direct => "direct".into(),
                    ChatKind::Group => "group".into(),
                },
                title: c.title,
                peer: c.peer.map(|p| p.to_string()),
                members: c.members.into_iter().map(|m| m.to_string()).collect(),
                created_ms: c.created_ms,
                last_message_ms: c.last_message_ms,
                last_preview: c.last_preview,
                unread: c.unread,
            })
            .collect()
    });
    let messages = data.messages.map(|list| {
        list.into_iter()
            .map(|m| MessageBackupJson {
                id: m.id.to_string(),
                chat_id: m.chat_id.to_string(),
                sender: m.sender.to_string(),
                body: m.body,
                timestamp_ms: m.timestamp_ms,
                status: match m.status {
                    MessageStatus::Pending => "Pending".into(),
                    MessageStatus::Sent => "Sent".into(),
                    MessageStatus::Delivered => "Delivered".into(),
                    MessageStatus::Read => "Read".into(),
                    MessageStatus::Failed => "Failed".into(),
                },
                outgoing: m.outgoing,
            })
            .collect()
    });
    let contacts = data.contacts.map(|list| {
        list.into_iter()
            .map(|c| ContactBackupJson {
                endpoint_id: c.endpoint_id.to_string(),
                display_name: c.display_name,
                bio: c.bio,
                status: c.status,
                avatar_hash: c.avatar_hash.map(|h| h.to_string()),
                relay_url: c.relay_url,
                addrs: c.addrs,
                added_ms: c.added_ms,
                last_seen_ms: c.last_seen_ms,
            })
            .collect()
    });
    BackupFile {
        version: 1,
        timestamp_ms: unix_now_ms(),
        profile,
        chats,
        messages,
        contacts,
        settings,
    }
}

fn parse_store_backup(file: &BackupFile) -> StoreBackupData {
    let profile = file.profile.as_ref().map(|p| Profile {
        display_name: p.display_name.clone(),
        bio: p.bio.clone(),
        status: p.status.clone(),
        avatar_hash: p.avatar_hash.as_deref().and_then(|s| s.parse::<BlobHash>().ok()),
    });
    let chats = file.chats.as_ref().map(|list| {
        list.iter()
            .filter_map(|c| {
                let id = c.id.parse::<ChatId>().ok()?;
                let kind = if c.kind == "group" { ChatKind::Group } else { ChatKind::Direct };
                let peer = c.peer.as_deref().and_then(|p| p.parse::<EndpointId>().ok());
                let members =
                    c.members.iter().filter_map(|m| m.parse::<EndpointId>().ok()).collect();
                Some(ChatRecord {
                    id,
                    kind,
                    chat_type: match kind {
                        ChatKind::Direct => glyph_core::ChatType::CloudDirect,
                        ChatKind::Group => glyph_core::ChatType::CloudGroup,
                    },
                    title: c.title.clone(),
                    peer,
                    members,
                    created_ms: c.created_ms,
                    last_message_ms: c.last_message_ms,
                    last_preview: c.last_preview.clone(),
                    unread: c.unread,
                    last_seq_id: 0,
                })
            })
            .collect()
    });
    let messages = file.messages.as_ref().map(|list| {
        list.iter()
            .filter_map(|m| {
                let id = m.id.parse::<MessageId>().ok()?;
                let chat_id = m.chat_id.parse::<ChatId>().ok()?;
                let sender = m.sender.parse::<EndpointId>().ok()?;
                let status = match m.status.as_str() {
                    "Pending" => MessageStatus::Pending,
                    "Sent" => MessageStatus::Sent,
                    "Delivered" => MessageStatus::Delivered,
                    "Read" => MessageStatus::Read,
                    _ => MessageStatus::Failed,
                };
                Some(MessageRecord {
                    id,
                    chat_id,
                    sender,
                    body: m.body.clone(),
                    timestamp_ms: m.timestamp_ms,
                    status,
                    outgoing: m.outgoing,
                    attachments: Vec::new(),
                })
            })
            .collect()
    });
    let contacts = file.contacts.as_ref().map(|list| {
        list.iter()
            .filter_map(|c| {
                let endpoint_id = c.endpoint_id.parse::<EndpointId>().ok()?;
                let avatar_hash = c.avatar_hash.as_deref().and_then(|s| s.parse::<BlobHash>().ok());
                Some(ContactRecord {
                    endpoint_id,
                    display_name: c.display_name.clone(),
                    bio: c.bio.clone(),
                    status: c.status.clone(),
                    avatar_hash,
                    relay_url: c.relay_url.clone(),
                    addrs: c.addrs.clone(),
                    presence: PresenceStatus::Offline,
                    added_ms: c.added_ms,
                    last_seen_ms: c.last_seen_ms,
                })
            })
            .collect()
    });
    StoreBackupData { profile, chats, messages, contacts }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_json_roundtrip() {
        let prefs = Preferences {
            appearance: AppearanceMode::Dark,
            font_size: 18.0,
            radius: 6.0,
            shadow: false,
            check_updates_on_startup: true,
            include_prereleases: false,
            sidebar_width: 310.0,
            sidebar_side: Side::Right,
            layout_style: LayoutStyle::Card,
            window_controls_style: WindowControlsStyle::Macos,
            audio_input_device: "custom-mic".into(),
            audio_output_device: "custom-speaker".into(),
            audio_channels: AudioChannelsMode::Stereo,
            audio_quality: AudioQualityMode::High,
            video_quality: VideoQualityMode::Sd480p,
            ffmpeg_filters: FfmpegFilterPipeline::default(),
            server_ticket: "glyph1:test".into(),
        };
        let raw = serde_json::to_string(&prefs).unwrap();
        let parsed: Preferences = serde_json::from_str(&raw).unwrap();
        assert_eq!(prefs, parsed);
    }

    #[test]
    fn settings_json_defaults_when_missing_audio_devices() {
        let legacy_json = r#"{
            "appearance": "system",
            "font_size": 16.0,
            "radius": 8.0,
            "shadow": true,
            "check_updates_on_startup": true,
            "include_prereleases": true,
            "sidebar_width": 280.0,
            "sidebar_side": "left"
        }"#;
        let parsed: Preferences = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(parsed.audio_input_device, "default");
        assert_eq!(parsed.audio_output_device, "default");
        assert_eq!(parsed.server_ticket, "");
    }

    #[test]
    fn settings_json_reads_legacy_server_url() {
        let json = r#"{"server_url": "glyph1:legacy"}"#;
        let parsed: Preferences = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.server_ticket, "glyph1:legacy");
    }

    #[test]
    fn backup_file_roundtrip() {
        let file = BackupFile {
            version: 1,
            timestamp_ms: 12345,
            profile: Some(ProfileBackupJson {
                display_name: "Alice".into(),
                bio: "Bio".into(),
                status: "Online".into(),
                avatar_hash: None,
            }),
            chats: Some(vec![ChatBackupJson {
                id: "0102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f20".into(),
                kind: "direct".into(),
                title: "Alice".into(),
                peer: Some(
                    "0102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f20".into(),
                ),
                members: vec![],
                created_ms: 100,
                last_message_ms: 200,
                last_preview: "hi".into(),
                unread: 0,
            }]),
            messages: Some(vec![]),
            contacts: Some(vec![]),
            settings: Some(Preferences::default()),
        };
        let raw = serde_json::to_string(&file).unwrap();
        let parsed: BackupFile = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed.profile.as_ref().unwrap().display_name, "Alice");
        assert_eq!(parsed.chats.as_ref().unwrap().len(), 1);
        assert!(parsed.settings.is_some());

        let store_data = parse_store_backup(&parsed);
        assert_eq!(store_data.profile.unwrap().display_name, "Alice");
        assert_eq!(store_data.chats.unwrap().len(), 1);
    }

    #[test]
    fn selective_backup_only_profile_and_settings() {
        let file = BackupFile {
            version: 1,
            timestamp_ms: 100,
            profile: Some(ProfileBackupJson {
                display_name: "Bob".into(),
                bio: "".into(),
                status: "".into(),
                avatar_hash: None,
            }),
            chats: None,
            messages: None,
            contacts: None,
            settings: Some(Preferences::default()),
        };
        let raw = serde_json::to_string(&file).unwrap();
        let parsed: BackupFile = serde_json::from_str(&raw).unwrap();
        assert!(parsed.chats.is_none());
        assert!(parsed.profile.is_some());
        assert!(parsed.settings.is_some());
    }
}
