use glyph_core::AppCommand;
use glyph_protocol::{AudioChannelsMode, AudioQualityMode, VideoQualityMode};
use gpui::{App, ParentElement, SharedString, Styled};
use lawn_ui::IconName;
use lawn_ui::button::Button;
use lawn_ui::h_flex;
use lawn_ui::setting::{SettingField, SettingGroup, SettingItem, SettingPage};
use tokio::sync::mpsc;

use crate::app::features::settings::audio_fields::{
    render_camera_test_field, render_media_telemetry_field, render_mic_test_field,
    render_output_test_field,
};
use crate::prefs::{AudioDevicesState, Preferences, refresh_audio_devices};

pub fn audio_page(commands: mpsc::Sender<AppCommand>, cx: &App) -> SettingPage {
    let devices = AudioDevicesState::global(cx);
    let input_options = devices.inputs.clone();
    let output_options = devices.outputs.clone();

    SettingPage::new("Голос и звук")
        .icon(IconName::Volume2)
        .description("Настройка микрофона, динамиков и проверка качества звука.")
        .group(
            SettingGroup::new()
                .title("В начале звонка")
                .description("Для исходящих и принятых звонков.")
                .item(SettingItem::new(
                    "Включать микрофон",
                    SettingField::switch(
                        |cx| !Preferences::global(cx).start_call_muted,
                        {
                            let commands = commands.clone();
                            move |enabled, cx| {
                                Preferences::update(cx, |prefs| prefs.start_call_muted = !enabled);
                                let cfg = Preferences::global(cx).media_config();
                                let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                            }
                        },
                    ).default_value(true),
                ))
                .item(SettingItem::new(
                    "Включать камеру в видеозвонках",
                    SettingField::switch(
                        |cx| !Preferences::global(cx).start_call_camera_off,
                        {
                            let commands = commands.clone();
                            move |enabled, cx| {
                                Preferences::update(cx, |prefs| prefs.start_call_camera_off = !enabled);
                                let cfg = Preferences::global(cx).media_config();
                                let _ = commands.try_send(AppCommand::SetMediaConfig(cfg));
                            }
                        },
                    ).default_value(true),
                )),
        )
        .group(
            SettingGroup::new()
                .title("Микрофон в звонке")
                .item(SettingItem::new(
                    "Режим рации",
                    SettingField::dropdown(
                        std::iter::once(("off".into(), "Выключен".into()))
                            .chain((1..=12).map(|n| (format!("f{n}").into(), format!("F{n}").into())))
                            .collect::<Vec<_>>(),
                        |cx| Preferences::global(cx).radio_key.clone().unwrap_or_else(|| "off".into()).into(),
                        |value, cx| Preferences::update(cx, |p| {
                            p.radio_key = (value.to_string() != "off").then(|| value.to_string());
                        }),
                    ),
                ).description("Выберите клавишу и удерживайте её в окне звонка, чтобы говорить.")),
        )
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
                                    crate::prefs::stop_all_audio_tests(cx);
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
                                    crate::prefs::stop_all_audio_tests(cx);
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
                .description("Проверка работы динамиков и уровня микрофона.")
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
                    SettingItem::render(|_, _, cx| render_mic_test_field(cx))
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
                .title("Проверка камеры")
                .description("Предварительный просмотр видеосигнала и проверка работы веб-камеры.")
                .item(
                    SettingItem::render(|_, _, cx| render_camera_test_field(cx))
                        .keywords([
                            "камера",
                            "видео",
                            "тест",
                            "веб-камера",
                            "предпросмотр",
                            "camera",
                            "video",
                            "test",
                            "webcam",
                            "preview",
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
                ),
        )
        .group(
            SettingGroup::new()
                .title("Монитор качества и потоков")
                .description("Сводные параметры исходящего аудио/видео сигнала и статус кодеков.")
                .item(
                    SettingItem::render(|_, _, cx| render_media_telemetry_field(cx))
                        .keywords(["монитор", "параметры", "битрейт", "качество", "stats"]),
                ),
        )
}
