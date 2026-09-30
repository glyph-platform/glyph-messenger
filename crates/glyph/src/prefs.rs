use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use glyph_core::{
    AppCommand, BlobHash, ChatId, ChatKind, ChatRecord, ContactRecord, EndpointId, MessageId,
    MessageRecord, MessageStatus, PresenceStatus, Profile, StoreBackupData, unix_now_ms,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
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
    pub audio_input_device: String,
    pub audio_output_device: String,
    pub server_url: String,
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
            audio_input_device: "default".to_string(),
            audio_output_device: "default".to_string(),
            server_url: "http://127.0.0.1:8080".to_string(),
        }
    }
}

impl Global for Preferences {}

impl Preferences {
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
}

impl Render for MicMeterView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let level = self.level.clamp(0.0, 1.0);
        let theme = cx.theme();
        let is_testing = AudioTestState::global(cx).is_testing_mic;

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
                            .child(if is_testing {
                                "Говорите в микрофон:"
                            } else {
                                "Уровень сигнала:"
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(if level > 0.85 {
                                theme.danger
                            } else if level > 0.05 {
                                theme.chart_bullish
                            } else {
                                theme.muted_foreground
                            })
                            .child(format!("{:.0}%", level * 100.0)),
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
                            .w(gpui_kit::relative(level))
                            .bg(if level > 0.85 {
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
            is_testing_mic: false,
            mic_level: 0.0,
            mic_loopback: true,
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
    let state = AudioTestState::global_mut(cx);
    if state.is_testing_output {
        if let Some(stop) = state.stop_output.take() {
            stop.store(true, Ordering::Relaxed);
        }
        state.is_testing_output = false;
        cx.refresh_windows();
        return;
    }

    let stop = Arc::new(AtomicBool::new(false));
    state.is_testing_output = true;
    state.stop_output = Some(stop.clone());
    cx.refresh_windows();

    let output_dev = Preferences::global(cx).audio_output_device.clone();
    let dev_name = if output_dev == "default" { None } else { Some(output_dev) };

    let stop_thread = stop.clone();
    window
        .spawn(cx, async move |cx| {
            let (done_tx, done_rx) = tokio::sync::oneshot::channel();
            std::thread::Builder::new()
                .name("glyph-test-tone".into())
                .spawn(move || {
                    let res = glyph_net::media::play_test_sound(dev_name.as_deref(), stop_thread);
                    let _ = done_tx.send(res);
                })
                .ok();

            let res = done_rx.await;
            let _ = cx.update(|window, cx| {
                let state = AudioTestState::global_mut(cx);
                state.is_testing_output = false;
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
    let state = AudioTestState::global_mut(cx);
    if state.is_testing_mic {
        if let Some(stop) = state.stop_mic.take() {
            stop.store(true, Ordering::Relaxed);
        }
        state.is_testing_mic = false;
        state.mic_level = 0.0;
        state.loopback_flag = None;
        cx.refresh_windows();
        return;
    }

    let stop = Arc::new(AtomicBool::new(false));
    let loopback_flag = Arc::new(AtomicBool::new(state.mic_loopback));
    state.is_testing_mic = true;
    state.mic_level = 0.0;
    state.stop_mic = Some(stop.clone());
    state.loopback_flag = Some(loopback_flag.clone());
    cx.refresh_windows();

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
                while let Ok(level) = level_rx.recv().await {
                    if last_update.elapsed() >= Duration::from_millis(35) {
                        last_update = std::time::Instant::now();
                        let _ = cx_listener.update(|_window, cx| {
                            let meter = AudioTestState::global(cx).mic_meter.clone();
                            if AudioTestState::global(cx).is_testing_mic {
                                AudioTestState::global_mut(cx).mic_level = level;
                                if let Some(meter) = meter {
                                    meter.update(cx, |this, cx| {
                                        this.level = level;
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
        state.is_testing_mic = false;
        state.mic_level = 0.0;
        state.loopback_flag = None;
        state.mic_meter.take()
    };
    if let Some(meter) = meter {
        meter.update(cx, |this, cx| {
            this.level = 0.0;
            cx.notify();
        });
    }
}

fn render_output_test_field(cx: &App) -> AnyElement {
    let state = AudioTestState::global(cx);
    let is_playing = state.is_testing_output;
    let theme = cx.theme();

    h_flex()
        .gap_3()
        .items_center()
        .child(
            if is_playing {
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
        .when(is_playing, |this| {
            this.child(
                div()
                    .text_xs()
                    .text_color(theme.primary)
                    .child("Воспроизведение…"),
            )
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
        let m = cx.new(|_| MicMeterView { level });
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
                                "URL сервера",
                                SettingField::input(
                                    |cx| Preferences::global(cx).server_url.clone().into(),
                                    |value, cx| {
                                        Preferences::update(cx, |prefs| {
                                            prefs.server_url = value.to_string();
                                        });
                                    },
                                )
                                .default_value(SharedString::from("http://127.0.0.1:8080")),
                            )
                            .description("Адрес сервера Glyph для доставки сообщений офлайн-пользователям и синхронизации истории.")
                            .keywords([
                                "сервер",
                                "облако",
                                "url",
                                "server",
                                "sync",
                                "cloud",
                                "хост",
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
                                            let url = Preferences::global(cx).server_url.clone();
                                            window.push_notification(format!("Проверка соединения с {url}…"), cx);
                                            let handle = crate::updater::tokio_handle();
                                            window
                                                .spawn(cx, async move |cx| {
                                                    let (tx, rx) = tokio::sync::oneshot::channel();
                                                    handle.spawn(async move {
                                                        let health_url = format!("{url}/api/health");
                                                        let client = reqwest::Client::builder()
                                                            .timeout(std::time::Duration::from_secs(3))
                                                            .build();
                                                        let ok = match client {
                                                            Ok(c) => match c.get(&health_url).send().await {
                                                                Ok(resp) => resp.status().is_success(),
                                                                Err(_) => false,
                                                            },
                                                            Err(_) => false,
                                                        };
                                                        let _ = tx.send(ok);
                                                    });

                                                    let ok = rx.await.unwrap_or(false);
                                                    let _ = cx.update(|window, cx| {
                                                        if ok {
                                                            window.push_notification("Сервер доступен и отвечает (200 OK)", cx);
                                                        } else {
                                                            window.push_notification("Сервер недоступен или вернул ошибку", cx);
                                                        }
                                                    });
                                                })
                                                .detach();
                                        })
                                }),
                            )
                            .description("Тестирование доступности HTTP API сервера Glyph.")
                            .keywords(["пинг", "проверка", "тест", "ping", "test", "health"]),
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
            SettingPage::new("Updates")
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
            audio_input_device: "custom-mic".into(),
            audio_output_device: "custom-speaker".into(),
            server_url: "http://127.0.0.1:8080".into(),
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
        assert_eq!(parsed.server_url, "http://127.0.0.1:8080");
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
