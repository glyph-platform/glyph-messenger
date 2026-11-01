use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use glyph_protocol::{
    AudioChannelsMode, AudioQualityMode, FfmpegFilterPipeline, MediaConfig, VideoQualityMode,
};
use gpui::{App, AppContext, Global, RenderImage, SharedString, Window, px};
use image::{Frame, RgbaImage};
use lawn_ui::{Side, Theme, ThemeMode, WindowExt};
use serde::{Deserialize, Serialize};

pub const MIN_FONT: f32 = 12.0;
pub const MAX_FONT: f32 = 22.0;
pub const MIN_RADIUS: f32 = 0.0;
pub const MAX_RADIUS: f32 = 16.0;

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
    strum::VariantArray,
)]
#[strum(serialize_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum AppearanceMode {
    #[default]
    System,
    Light,
    Dark,
}

impl AppearanceMode {
    pub fn as_key(self) -> &'static str {
        self.into()
    }

    pub fn from_key(key: &str) -> Self {
        key.parse().unwrap_or_default()
    }
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
    strum::VariantArray,
)]
#[strum(serialize_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum WindowControlsStyle {
    #[default]
    System,
    Windows,
    Macos,
}

impl WindowControlsStyle {
    pub fn as_key(self) -> &'static str {
        self.into()
    }

    pub fn from_key(key: &str) -> Self {
        key.parse().unwrap_or_default()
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
    pub window_controls_style: WindowControlsStyle,
    pub radio_key: Option<String>,
    pub audio_input_device: String,
    pub audio_output_device: String,
    pub start_call_muted: bool,
    pub start_call_camera_off: bool,
    pub audio_channels: AudioChannelsMode,
    pub audio_quality: AudioQualityMode,
    pub video_quality: VideoQualityMode,
    pub ffmpeg_filters: FfmpegFilterPipeline,
    #[serde(default)]
    pub custom_relays: String,
    /// Configurable fallback relays saved in settings.json.
    /// Notice: The primary relay (`HARDCODED_PRIMARY_RELAY`) is permanently hardcoded in the binary
    /// and is never saved in the config file.
    #[serde(alias = "relay_servers", default = "default_fallback_relays")]
    pub fallback_relays: Vec<String>,
    #[serde(alias = "server_url", default)]
    pub server_ticket: String,
    #[serde(skip)]
    pub startup_server_ticket: String,
    #[serde(skip)]
    pub startup_relay_servers: Vec<String>,
}

pub fn default_fallback_relays() -> Vec<String> {
    glyph_net::relay::DEFAULT_FALLBACK_RELAYS.iter().map(|s| s.to_string()).collect()
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            appearance: AppearanceMode::System,
            font_size: 14.0,
            radius: 8.0,
            shadow: true,
            check_updates_on_startup: true,
            include_prereleases: true,
            sidebar_width: 280.0,
            sidebar_side: Side::Left,
            window_controls_style: WindowControlsStyle::System,
            radio_key: None,
            audio_input_device: "default".to_string(),
            audio_output_device: "default".to_string(),
            start_call_muted: false,
            start_call_camera_off: false,
            audio_channels: AudioChannelsMode::Auto,
            audio_quality: AudioQualityMode::Auto,
            video_quality: VideoQualityMode::Auto,
            ffmpeg_filters: FfmpegFilterPipeline::default(),
            custom_relays: String::new(),
            fallback_relays: default_fallback_relays(),
            server_ticket: String::new(),
            startup_server_ticket: String::new(),
            startup_relay_servers: Vec::new(),
        }
    }
}

impl Global for Preferences {}

impl Preferences {
    pub fn media_config(&self) -> MediaConfig {
        MediaConfig {
            start_call_muted: self.start_call_muted,
            start_call_camera_off: self.start_call_camera_off,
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
        let mut prefs: Self = match std::fs::read_to_string(Self::path()) {
            Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            Err(_) => Self::default(),
        };
        // Ensure hardcoded primary relay is NEVER kept in fallback_relays config
        prefs.fallback_relays.retain(|r| {
            let t = r.trim().trim_end_matches('/');
            t != glyph_net::relay::PRIMARY_RELAY
                && t != "ретранслятор.мснжер.рф"
                && t != "https://xn--80ajthghbeggf9m.xn--e1abrerc.xn--p1ai"
                && t != "xn--80ajthghbeggf9m.xn--e1abrerc.xn--p1ai"
        });
        if prefs.fallback_relays.is_empty() {
            prefs.fallback_relays = default_fallback_relays();
        }
        if !prefs.custom_relays.trim().is_empty() {
            for part in prefs.custom_relays.split(|c| c == ',' || c == ';' || c == '\n' || c == ' ')
            {
                let trimmed = part.trim();
                let trim_slash = trimmed.trim_end_matches('/');
                if !trimmed.is_empty()
                    && trim_slash != glyph_net::relay::PRIMARY_RELAY
                    && trim_slash != "ретранслятор.мснжер.рф"
                    && trim_slash != "https://xn--80ajthghbeggf9m.xn--e1abrerc.xn--p1ai"
                    && trim_slash != "xn--80ajthghbeggf9m.xn--e1abrerc.xn--p1ai"
                    && !prefs.fallback_relays.iter().any(|r| r.trim_end_matches('/') == trim_slash)
                {
                    prefs.fallback_relays.push(trimmed.to_string());
                }
            }
        }
        prefs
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

    /// Install preferences already read off the UI thread during startup.
    pub fn install(mut prefs: Self, cx: &mut App) {
        prefs.startup_server_ticket = prefs.server_ticket.clone();
        prefs.startup_relay_servers = prefs.relay_servers();
        glyph_media::device::session::set_radio_mic_blocked(prefs.radio_key.is_some());
        prefs.apply(None, cx);
        cx.set_global(prefs);
        cx.set_global(AudioDevicesState::default());
    }

    /// Returns all relay servers. Index 0 is permanently HARDCODED in code to `HARDCODED_PRIMARY_RELAY`,
    /// followed by the user-ordered fallback relays from config.
    pub fn relay_servers(&self) -> Vec<String> {
        let mut all = vec![glyph_net::relay::PRIMARY_RELAY.to_string()];
        for r in &self.fallback_relays {
            let t = r.trim().trim_end_matches('/');
            if t != glyph_net::relay::PRIMARY_RELAY
                && t != "ретранслятор.мснжер.рф"
                && t != "https://xn--80ajthghbeggf9m.xn--e1abrerc.xn--p1ai"
                && t != "xn--80ajthghbeggf9m.xn--e1abrerc.xn--p1ai"
            {
                all.push(r.clone());
            }
        }
        all
    }

    /// Moves a relay server from index `from` to index `to`.
    /// Note: Index 0 is permanently hardcoded and cannot be moved or displaced.
    pub fn move_relay(&mut self, from: usize, to: usize) {
        if from == 0 || to == 0 {
            return;
        }
        let fb_from = from - 1;
        let fb_to = to - 1;
        if fb_from >= self.fallback_relays.len()
            || fb_to >= self.fallback_relays.len()
            || fb_from == fb_to
        {
            return;
        }
        let item = self.fallback_relays.remove(fb_from);
        self.fallback_relays.insert(fb_to, item);
        self.sync_custom_relays_field();
    }

    pub fn move_relay_up(&mut self, ix: usize) {
        if ix > 1 {
            self.move_relay(ix, ix - 1);
        }
    }

    pub fn move_relay_down(&mut self, ix: usize) {
        let len = self.relay_servers().len();
        if ix > 0 && ix + 1 < len {
            self.move_relay(ix, ix + 1);
        }
    }

    pub fn add_relay(&mut self, url: String) -> bool {
        let normalized = if let Some(n) = glyph_net::relay::normalize_relay_url(&url) {
            n
        } else {
            return false;
        };
        let norm_trim = normalized.trim_end_matches('/');
        if norm_trim == glyph_net::relay::PRIMARY_RELAY
            || norm_trim == "https://xn--80ajthghbeggf9m.xn--e1abrerc.xn--p1ai"
        {
            // Primary relay is already hardcoded permanently at index 0
            return false;
        }
        if !self.fallback_relays.iter().any(|r| r.trim_end_matches('/') == norm_trim) {
            self.fallback_relays.push(normalized);
            self.sync_custom_relays_field();
            true
        } else {
            false
        }
    }

    pub fn remove_relay(&mut self, ix: usize) -> bool {
        if ix == 0 {
            // Cannot remove the hardcoded primary relay
            return false;
        }
        let fb_ix = ix - 1;
        if fb_ix >= self.fallback_relays.len() {
            return false;
        }
        self.fallback_relays.remove(fb_ix);
        self.sync_custom_relays_field();
        true
    }

    pub fn reset_relays_to_default(&mut self) {
        self.fallback_relays = default_fallback_relays();
        self.sync_custom_relays_field();
    }

    fn sync_custom_relays_field(&mut self) {
        self.custom_relays = self.fallback_relays.join(", ");
    }

    pub fn apply(&self, window: Option<&mut Window>, cx: &mut App) {
        match self.appearance {
            AppearanceMode::System => Theme::sync_system_appearance(window, cx),
            AppearanceMode::Light => Theme::change(ThemeMode::Light, window, cx),
            AppearanceMode::Dark => Theme::change(ThemeMode::Dark, window, cx),
        }
        {
            let theme = Theme::global_mut(cx);
            theme.set_scale(
                px(self.font_size.clamp(MIN_FONT, MAX_FONT)),
                px(self.radius.clamp(MIN_RADIUS, MAX_RADIUS)),
            );
            theme.shadow = self.shadow;
        }
        Theme::sync_base(cx);
        cx.refresh_windows();
    }

    pub fn update(cx: &mut App, edit: impl FnOnce(&mut Self)) {
        let prev = cx.global::<Self>().clone();
        edit(cx.global_mut::<Self>());
        let snapshot = cx.global::<Self>().clone();
        if prev.radio_key != snapshot.radio_key {
            glyph_media::device::session::set_radio_mic_blocked(snapshot.radio_key.is_some());
        }

        if let Some(live) = AudioTestState::global(cx).live_filters.as_ref() {
            *live.write() = snapshot.ffmpeg_filters.clone();
        }

        // Only re-apply theme if appearance/font/radius/shadow changed
        if prev.appearance != snapshot.appearance
            || (prev.font_size - snapshot.font_size).abs() > 0.01
            || (prev.radius - snapshot.radius).abs() > 0.01
            || prev.shadow != snapshot.shadow
        {
            snapshot.apply(None, cx);
        } else {
            cx.refresh_windows();
        }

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
                let mut inputs = inputs;
                let mut outputs = outputs;

                // WASAPI used friendly names as saved IDs before endpoint IDs
                // were introduced. Migrate those values to the first matching
                // endpoint while retaining the displayed friendly name.
                let saved_input = Preferences::global(cx).audio_input_device.clone();
                let saved_output = Preferences::global(cx).audio_output_device.clone();
                let migrate_input = if saved_input != "default"
                    && !inputs.iter().any(|(id, _)| id.as_ref() == saved_input)
                {
                    inputs
                        .iter()
                        .find(|(_, name)| name.as_ref() == saved_input)
                        .map(|(id, _)| id.to_string())
                } else {
                    None
                };
                let migrate_output = if saved_output != "default"
                    && !outputs.iter().any(|(id, _)| id.as_ref() == saved_output)
                {
                    outputs
                        .iter()
                        .find(|(_, name)| name.as_ref() == saved_output)
                        .map(|(id, _)| id.to_string())
                } else {
                    None
                };
                if migrate_input.is_some() || migrate_output.is_some() {
                    Preferences::update(cx, |prefs| {
                        if let Some(id) = migrate_input {
                            prefs.audio_input_device = id;
                        }
                        if let Some(id) = migrate_output {
                            prefs.audio_output_device = id;
                        }
                    });
                }

                let saved_prefs = Preferences::global(cx);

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

pub use crate::app::features::settings::{CameraPreviewView, MicMeterView};

#[derive(Clone)]
pub struct AudioTestState {
    pub is_testing_output: bool,
    pub is_output_playing: bool,
    pub is_testing_mic: bool,
    pub is_testing_camera: bool,
    pub is_call_active: bool,
    pub mic_level: f32,
    pub mic_loopback: bool,
    pub stop_output: Option<Arc<AtomicBool>>,
    pub stop_mic: Option<Arc<AtomicBool>>,
    pub stop_camera: Option<Arc<AtomicBool>>,
    pub loopback_flag: Option<Arc<AtomicBool>>,
    pub live_filters: Option<Arc<parking_lot::RwLock<glyph_protocol::FfmpegFilterPipeline>>>,
    pub mic_meter: Option<gpui::Entity<MicMeterView>>,
    pub camera_preview: Option<gpui::Entity<CameraPreviewView>>,
}

impl Default for AudioTestState {
    fn default() -> Self {
        Self {
            is_testing_output: false,
            is_output_playing: false,
            is_testing_mic: false,
            is_testing_camera: false,
            is_call_active: false,
            mic_level: 0.0,
            mic_loopback: false,
            stop_output: None,
            stop_mic: None,
            stop_camera: None,
            loopback_flag: None,
            live_filters: None,
            mic_meter: None,
            camera_preview: None,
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
    if AudioTestState::global(cx).is_call_active {
        window.push_notification("Проверка аудио недоступна во время активного звонка", cx);
        return;
    }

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
    if AudioTestState::global(cx).is_call_active {
        window.push_notification("Проверка микрофона недоступна во время активного звонка", cx);
        return;
    }

    let initial_filters = Preferences::global(cx).ffmpeg_filters.clone();
    let (should_return, meter_to_update, stop_and_loopback) = {
        let state = AudioTestState::global_mut(cx);
        if state.is_testing_mic {
            if let Some(stop) = state.stop_mic.take() {
                stop.store(true, Ordering::Relaxed);
            }
            state.is_testing_mic = false;
            state.mic_level = 0.0;
            state.loopback_flag = None;
            state.live_filters = None;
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
            let live_filters = Arc::new(parking_lot::RwLock::new(initial_filters));
            state.is_testing_mic = true;
            state.mic_level = 0.0;
            state.stop_mic = Some(stop.clone());
            state.loopback_flag = Some(loopback_flag.clone());
            state.live_filters = Some(live_filters.clone());

            (false, state.mic_meter.clone(), Some((stop, loopback_flag, live_filters)))
        }
    };

    if let Some(meter) = meter_to_update {
        meter.update(cx, |this, cx| {
            this.level = 0.0;
            this.is_ready = false;
            this.is_digital_silence = false;
            cx.notify();
        });
    }

    cx.refresh_windows();

    if should_return {
        return;
    }

    let (stop, loopback_flag, live_filters) = stop_and_loopback.unwrap();

    let input_dev = Preferences::global(cx).audio_input_device.clone();
    let output_dev = Preferences::global(cx).audio_output_device.clone();
    let in_name = if input_dev == "default" { None } else { Some(input_dev) };
    let out_name = if output_dev == "default" { None } else { Some(output_dev) };

    let (level_tx, level_rx) = async_channel::bounded::<(f32, bool)>(16);
    let stop_thread = stop.clone();

    window
        .spawn(cx, async move |cx| {
            let mut cx_listener = cx.clone();
            let _rx_task = cx.spawn(async move |_| {
                let mut last_update = std::time::Instant::now();
                let mut first_received = false;
                while let Ok((level, is_silence)) = level_rx.recv().await {
                    let now = std::time::Instant::now();
                    if !first_received
                        || now.duration_since(last_update) >= Duration::from_millis(35)
                    {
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
                                        this.is_digital_silence = is_silence;
                                        cx.notify();
                                    });
                                }
                            }
                        });
                    }
                }
            });

            let (done_tx, done_rx) = tokio::sync::oneshot::channel();
            let live_filters_clone = live_filters.clone();
            std::thread::Builder::new()
                .name("glyph-test-mic".into())
                .spawn(move || {
                    let res = glyph_net::media::start_mic_test(
                        in_name.as_deref(),
                        out_name.as_deref(),
                        loopback_flag,
                        stop_thread,
                        Some(live_filters_clone),
                        move |lvl, is_silence| {
                            let _ = level_tx.try_send((lvl, is_silence));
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
                    state.live_filters = None;
                    state.mic_meter.clone()
                };
                if let Some(meter) = meter {
                    meter.update(cx, |this, cx| {
                        this.level = 0.0;
                        this.is_ready = false;
                        this.is_digital_silence = false;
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

pub fn trigger_camera_test(window: &mut Window, cx: &mut App) {
    if AudioTestState::global(cx).is_call_active {
        window.push_notification("Проверка камеры недоступна во время активного звонка", cx);
        return;
    }

    let (should_return, preview_to_reset) = {
        let state = AudioTestState::global_mut(cx);
        if state.is_testing_camera {
            if let Some(stop) = state.stop_camera.take() {
                stop.store(true, Ordering::Relaxed);
            }
            state.is_testing_camera = false;
            (true, state.camera_preview.clone())
        } else {
            (false, None)
        }
    };

    if let Some(preview) = preview_to_reset {
        preview.update(cx, |this, cx| {
            this.is_active = false;
            this.preview = None;
            cx.notify();
        });
    }

    if should_return {
        cx.refresh_windows();
        return;
    }

    let stop = Arc::new(AtomicBool::new(false));
    let preview_entity = {
        let state = AudioTestState::global_mut(cx);
        state.is_testing_camera = true;
        state.stop_camera = Some(stop.clone());
        state.camera_preview.clone()
    };

    let video_mode = Preferences::global(cx).video_quality;
    let (target_w, target_h) = video_mode.dimensions();
    let (width, height) = if target_w > 1280 { (1280, 720) } else { (target_w, target_h) };

    if let Some(ref preview) = preview_entity {
        preview.update(cx, |this, cx| {
            this.is_active = true;
            this.width = width;
            this.height = height;
            this.fps = 30;
            cx.notify();
        });
    }

    cx.refresh_windows();

    let (frame_tx, frame_rx) = async_channel::bounded::<Vec<u8>>(2);
    let stop_thread = stop.clone();

    window
        .spawn(cx, async move |cx| {
            let mut cx_frame = cx.clone();
            let _rx_task = cx.spawn(async move |_| {
                let mut last_fps_time = std::time::Instant::now();
                let mut frame_count_for_fps: u32 = 0;
                let mut current_fps: u32 = 30;
                let mut last_frame_time = std::time::Instant::now();
                let mut first_frame = true;

                while let Ok(rgba) = frame_rx.recv().await {
                    let now = std::time::Instant::now();
                    frame_count_for_fps += 1;
                    let fps_elapsed = now.duration_since(last_fps_time);
                    if fps_elapsed >= Duration::from_millis(1000) {
                        current_fps =
                            (frame_count_for_fps as f64 / fps_elapsed.as_secs_f64()).round() as u32;
                        frame_count_for_fps = 0;
                        last_fps_time = now;
                    }

                    if !first_frame
                        && now.duration_since(last_frame_time) < Duration::from_millis(30)
                    {
                        continue;
                    }
                    first_frame = false;
                    last_frame_time = now;

                    let fps = current_fps;
                    let _ = cx_frame.update(|_window, cx| {
                        let preview_entity = AudioTestState::global(cx).camera_preview.clone();
                        if AudioTestState::global(cx).is_testing_camera {
                            if let Some(preview_entity) = preview_entity {
                                if let Some(img) =
                                    RgbaImage::from_raw(width as u32, height as u32, rgba)
                                {
                                    let frame = Frame::new(img);
                                    let render_img = RenderImage::new(vec![frame]);
                                    preview_entity.update(cx, |this, cx| {
                                        this.preview = Some(Arc::new(render_img));
                                        this.is_active = true;
                                        this.width = width;
                                        this.height = height;
                                        this.fps = fps;
                                        cx.notify();
                                    });
                                }
                            }
                        }
                    });
                }
            });

            let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
            std::thread::Builder::new()
                .name("glyph-test-camera".into())
                .spawn(move || {
                    let mut camera = glyph_net::media::CameraSource::new(width, height);
                    let frame_duration = Duration::from_millis(33); // ~30 fps
                    while !stop_thread.load(Ordering::Relaxed) {
                        let start = std::time::Instant::now();
                        let rgba = camera.next_frame();
                        let _ = frame_tx.try_send(rgba);
                        let elapsed = start.elapsed();
                        if elapsed < frame_duration {
                            std::thread::sleep(frame_duration - elapsed);
                        }
                    }
                    let _ = done_tx.send(());
                })
                .ok();

            let _ = done_rx.await;
            let _ = cx.update(|_window, cx| {
                let preview = {
                    let state = AudioTestState::global_mut(cx);
                    state.is_testing_camera = false;
                    state.stop_camera = None;
                    state.camera_preview.clone()
                };
                if let Some(preview) = preview {
                    preview.update(cx, |this, cx| {
                        this.is_active = false;
                        this.preview = None;
                        cx.notify();
                    });
                }
                cx.refresh_windows();
            });
        })
        .detach();
}

pub fn stop_all_audio_tests(cx: &mut App) {
    let (meter, preview) = {
        let state = AudioTestState::global_mut(cx);
        if let Some(stop) = state.stop_output.take() {
            stop.store(true, Ordering::Relaxed);
        }
        if let Some(stop) = state.stop_mic.take() {
            stop.store(true, Ordering::Relaxed);
        }
        if let Some(stop) = state.stop_camera.take() {
            stop.store(true, Ordering::Relaxed);
        }
        state.is_testing_output = false;
        state.is_output_playing = false;
        state.is_testing_mic = false;
        state.is_testing_camera = false;
        state.mic_level = 0.0;
        state.loopback_flag = None;
        state.live_filters = None;
        (state.mic_meter.take(), state.camera_preview.clone())
    };
    if let Some(meter) = meter {
        meter.update(cx, |this, cx| {
            this.level = 0.0;
            this.is_ready = false;
            cx.notify();
        });
    }
    if let Some(preview) = preview {
        preview.update(cx, |this, cx| {
            this.is_active = false;
            this.preview = None;
            cx.notify();
        });
    }
}

// Re-exports from modularized UI packages for backward compatibility
#[allow(unused_imports)]
pub use crate::app::dialogs::backup::*;
#[allow(unused_imports)]
pub use crate::app::features::settings::settings_ui;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_card_layout_preserves_other_preferences() {
        let parsed: Preferences = serde_json::from_str(
            r#"{"layout_style":"card","font_size":18.0,"shadow":false,"sidebar_side":"right"}"#,
        )
        .unwrap();
        assert_eq!(parsed.font_size, 18.0);
        assert!(!parsed.shadow);
        assert_eq!(parsed.sidebar_side, Side::Right);
        assert!(serde_json::to_value(&parsed).unwrap().get("layout_style").is_none());
    }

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
            window_controls_style: WindowControlsStyle::Macos,
            radio_key: Some("f8".into()),
            audio_input_device: "custom-mic".into(),
            audio_output_device: "custom-speaker".into(),
            start_call_muted: true,
            start_call_camera_off: true,
            audio_channels: AudioChannelsMode::Stereo,
            audio_quality: AudioQualityMode::High,
            video_quality: VideoQualityMode::Sd480p,
            ffmpeg_filters: FfmpegFilterPipeline::default(),
            custom_relays: "https://relay.test".into(),
            fallback_relays: default_fallback_relays(),
            server_ticket: "glyph1:test".into(),
            startup_server_ticket: String::new(),
            startup_relay_servers: Vec::new(),
        };
        let raw = serde_json::to_string(&prefs).unwrap();
        let parsed: Preferences = serde_json::from_str(&raw).unwrap();
        assert_eq!(prefs, parsed);
    }

    #[test]
    fn test_relay_priority_and_pinning() {
        let mut prefs = Preferences::default();
        let servers = prefs.relay_servers();
        // Hardcoded server is ALWAYS #1 in relay_servers()
        assert_eq!(servers[0], "https://ретранслятор.мснжер.рф");

        // Hardcoded server is NOT in fallback_relays (not stored in config file)
        assert!(!prefs.fallback_relays.iter().any(|r| r.contains("ретранслятор.мснжер.рф")));

        // Attempting to move index 0 down must fail / do nothing
        prefs.move_relay(0, 2);
        assert_eq!(prefs.relay_servers()[0], "https://ретранслятор.мснжер.рф");

        // Attempting to move index 2 to index 0 must fail / do nothing
        prefs.move_relay(2, 0);
        assert_eq!(prefs.relay_servers()[0], "https://ретранслятор.мснжер.рф");

        // Attempting to move index 1 up must do nothing (cannot overtake #1)
        prefs.move_relay_up(1);
        assert_eq!(prefs.relay_servers()[0], "https://ретранслятор.мснжер.рф");

        // Attempting to remove index 0 must fail
        assert!(!prefs.remove_relay(0));
        assert_eq!(prefs.relay_servers()[0], "https://ретранслятор.мснжер.рф");

        // Moving index 3 to index 1 must succeed
        let target_item = prefs.relay_servers()[3].clone();
        prefs.move_relay(3, 1);
        assert_eq!(prefs.relay_servers()[0], "https://ретранслятор.мснжер.рф");
        assert_eq!(prefs.relay_servers()[1], target_item);

        // Adding custom relay
        assert!(prefs.add_relay("https://custom-node.example.org".to_string()));
        let list = prefs.relay_servers();
        assert_eq!(list[0], "https://ретранслятор.мснжер.рф");
        assert!(list.contains(&"https://custom-node.example.org".to_string()));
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
        assert!(!parsed.start_call_muted);
        assert!(!parsed.start_call_camera_off);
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
    fn audio_test_state_camera_defaults() {
        let state = AudioTestState::default();
        assert!(!state.is_testing_camera);
        assert!(!state.is_testing_mic);
        assert!(!state.is_testing_output);
        assert!(state.stop_camera.is_none());
        assert!(state.camera_preview.is_none());
    }
}
