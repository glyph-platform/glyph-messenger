use glyph_core::AppCommand;
use glyph_protocol::{AudioChannelsMode, AudioQualityMode, VideoQualityMode};
use glyph_ui::IconName;
use glyph_ui::button::{Button, ButtonVariants};
use glyph_ui::setting::{
    NumberFieldOptions, SelectIndex, SettingField, SettingGroup, SettingItem, SettingPage, Settings,
};
use glyph_ui::{ActiveTheme, Disableable, Side, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui::{App, ClipboardItem, SharedString, Window, div, prelude::*, px};
use tokio::sync::mpsc;

use crate::app::dialogs::backup::{do_restore, open_backup_dialog};
use crate::app::dialogs::clear_data::open_clear_data_dialog;
use crate::app::pages::settings::audio_fields::{
    render_camera_test_field, render_media_telemetry_field, render_mic_test_field,
    render_output_test_field,
};
use crate::app::pages::settings::ffmpeg_panel::render_ffmpeg_full_settings_panel;
use crate::app::pages::settings::updater_field::render_updater_field;
use crate::prefs::{
    AppearanceMode, AudioDevicesState, LayoutStyle, MAX_FONT, MAX_RADIUS, MIN_FONT, MIN_RADIUS,
    Preferences, WindowControlsStyle, refresh_audio_devices,
};
use crate::updater;

/// Builds the interactive Settings page navigation tree for Glyph.
pub fn settings_ui<F>(
    commands: mpsc::Sender<AppCommand>,
    selected_page: usize,
    nav_token: usize,
    on_select_page: F,
    cx: &App,
) -> Settings
where
    F: Fn(usize, &mut Window, &mut App) + 'static,
{
    let devices = AudioDevicesState::global(cx);
    let input_options = devices.inputs.clone();
    let output_options = devices.outputs.clone();

    Settings::new(format!("glyph-settings-{}", nav_token))
        .sidebar_width(px(220.))
        .default_selected_index(SelectIndex {
            page_ix: selected_page,
            group_ix: None,
        })
        .on_select_page(on_select_page)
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
                        )
                )
                .group(
                    SettingGroup::new()
                        .title("Монитор качества и потоков")
                        .description("Сводные параметры исходящего аудио/видео сигнала и статус кодеков.")
                        .item(
                            SettingItem::render(|_, _, cx| render_media_telemetry_field(cx))
                                .keywords(["монитор", "параметры", "битрейт", "качество", "stats"]),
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
                        .description("Интерактивная настройка порядка фильтров, параметров и эталона.")
                        .item(
                            SettingItem::render({
                                let commands = commands.clone();
                                move |_, window, cx| {
                                    render_ffmpeg_full_settings_panel(commands.clone(), window, cx)
                                }
                            })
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
                            SettingItem::render(|_, _, cx| {
                                let prefs = Preferences::global(cx);
                                let needs_restart = !prefs.startup_server_ticket.is_empty()
                                    && prefs.server_ticket != prefs.startup_server_ticket;
                                if needs_restart {
                                    h_flex()
                                        .w_full()
                                        .gap_2()
                                        .items_center()
                                        .p_2p5()
                                        .rounded(cx.theme().radius)
                                        .bg(cx.theme().warning.opacity(0.12))
                                        .border_1()
                                        .border_color(cx.theme().warning.opacity(0.35))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_medium()
                                                .text_color(cx.theme().warning)
                                                .child("⚠️ Новый тикет сохранён. Перезапустите Glyph для подключения к новому серверу."),
                                        )
                                        .into_any_element()
                                } else {
                                    div().into_any_element()
                                }
                            }),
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
                        .title("P2P Relay-серверы (NAT Traversal)")
                        .item(
                            SettingItem::new(
                                "Пользовательские Relay-серверы",
                                SettingField::input(
                                    |cx| Preferences::global(cx).custom_relays.clone().into(),
                                    |value, cx| {
                                        Preferences::update(cx, |prefs| {
                                            prefs.custom_relays = value.to_string();
                                        });
                                    },
                                )
                                .default_value(SharedString::from("")),
                            )
                            .description("Список резервных relay-серверов через запятую. Glyph автоматически мониторит пинг и при недоступности переключается на следующий доступный relay.")
                            .keywords([
                                "relay",
                                "релей",
                                "nat",
                                "iroh",
                                "fallback",
                                "резерв",
                                "сервер",
                            ]),
                        )
                        .item(
                            SettingItem::new(
                                "Отказоустойчивость (Failover)",
                                SettingField::render(|_, _, cx| {
                                    let theme = cx.theme();
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .child(
                                            div()
                                                .size_2()
                                                .rounded_full()
                                                .bg(theme.success),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .child("Автоматический надзор и переключение активны. Доступно 6+ региональных и кастомных fallback-релеев."),
                                        )
                                        .into_any_element()
                                }),
                            )
                            .description("При потере пакетов, сбросе соединения или пинг-таймауте происходит мгновенная смена home relay.")
                            .keywords(["failover", "отказоустойчивость", "статус"]),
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
                    SettingGroup::new()
                        .title("Хранилище")
                        .item(
                            SettingItem::new(
                                "Папка данных",
                                SettingField::render(|_, _, cx| {
                                    let path = glyph_core::data_dir().display().to_string();
                                    let path_for_open = path.clone();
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
                                        .child(
                                            Button::new("open-data-dir")
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::Folder)
                                                .tooltip("Открыть папку в проводнике")
                                                .on_click(move |_, window, cx| {
                                                    let _ = open::that(&path_for_open);
                                                    window.push_notification("Папка открыта", cx);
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
                                "appdata",
                            ]),
                        )
                        .item(
                            SettingItem::new(
                                "Очистить кэш",
                                SettingField::render(|_, _, _| {
                                    Button::new("btn-quick-clear-cache")
                                        .outline()
                                        .label("Очистить кэш…")
                                        .on_click(|_, window, cx| {
                                            let dir = glyph_core::data_dir();
                                            let report = glyph_core::clear_cache(&dir);
                                            let freed_str = glyph_core::format_bytes(report.freed_bytes);
                                            window.push_notification(
                                                format!(
                                                    "Кэш очищен: освобождено {freed_str} ({} файлов)",
                                                    report.deleted_files
                                                ),
                                                cx,
                                            );
                                        })
                                }),
                            )
                            .description(
                                "Удаляет загруженные медиавложения и обновления. Ваши переписки, контакты и аккаунт сохранятся.",
                            )
                            .keywords([
                                "кэш",
                                "очистка",
                                "медиа",
                                "память",
                                "вложения",
                                "cache",
                                "clean",
                                "clear",
                            ]),
                        )
                        .item(
                            SettingItem::new(
                                "Очистить папку данных",
                                SettingField::render({
                                    let commands = commands.clone();
                                    move |_, _, _| {
                                        let commands = commands.clone();
                                        Button::new("btn-open-clear-data-dialog")
                                            .danger()
                                            .label("Очистить данные…")
                                            .icon(IconName::Trash)
                                            .on_click(move |_, window, cx| {
                                                open_clear_data_dialog(window, cx, commands.clone());
                                            })
                                    }
                                }),
                            )
                            .description(
                                "Очистка папки appdata/glyph или полный сброс аккаунта, истории сообщений и настроек.",
                            )
                            .keywords([
                                "очистка",
                                "сброс",
                                "удалить",
                                "данные",
                                "appdata",
                                "glyph",
                                "reset",
                                "clear",
                                "wipe",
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
                        ),
                )
                .group(
                    SettingGroup::new()
                        .title("Состояние обновления")
                        .description("Проверка наличия новых сборок и автоматическая установка.")
                        .item(
                            SettingItem::render(|_, _, cx| render_updater_field(cx))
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
