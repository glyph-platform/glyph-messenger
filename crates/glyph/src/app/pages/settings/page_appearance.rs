use glyph_ui::IconName;
use glyph_ui::Side;
use glyph_ui::setting::{SettingField, SettingGroup, SettingItem, SettingPage};
use gpui::{App, SharedString};

use crate::prefs::{
    AppearanceMode, LayoutStyle, MAX_FONT, MAX_RADIUS, MIN_FONT, MIN_RADIUS, Preferences,
    WindowControlsStyle,
};
use glyph_ui::setting::NumberFieldOptions;

pub fn appearance_page(_cx: &App) -> SettingPage {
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
                            |cx| SharedString::from(Preferences::global(cx).appearance.as_key()),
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
                        "тёмная",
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
                        "Масштаб интерфейса",
                        SettingField::number_input(
                            NumberFieldOptions {
                                min: MIN_FONT as f64,
                                max: MAX_FONT as f64,
                                step: 1.0,
                            },
                            |cx| Preferences::global(cx).font_size as f64,
                            |value, cx| {
                                Preferences::update(cx, |prefs| {
                                    prefs.font_size = (value as f32).clamp(MIN_FONT, MAX_FONT);
                                });
                            },
                        )
                        .default_value(14.0),
                    )
                    .description("Базовый размер текста в пикселях. Элементы и отступы меняются вместе с ним.")
                    .keywords(["шрифт", "текст", "размер", "scale", "font"]),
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
                                    prefs.radius = (value as f32).clamp(MIN_RADIUS, MAX_RADIUS);
                                });
                            },
                        )
                        .default_value(8.0),
                    )
                    .description("Скругление кнопок, полей ввода и сообщений.")
                    .keywords(["радиус", "скругление", "round", "radius"]),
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
                    .keywords(["тени", "глубина", "shadow", "depth"]),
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
                            |cx| SharedString::from(Preferences::global(cx).layout_style.as_key()),
                            |value, cx| {
                                Preferences::update(cx, |prefs| {
                                    prefs.layout_style = LayoutStyle::from_key(&value);
                                });
                            },
                        )
                        .default_value(SharedString::from(LayoutStyle::Seamless.as_key())),
                    )
                    .description(
                        "Сплошной полноэкранный рабочий стол или раздельные плавающие блоки.",
                    )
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
                                    prefs.sidebar_side =
                                        if value == "right" { Side::Right } else { Side::Left };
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
                        .default_value(SharedString::from(WindowControlsStyle::System.as_key())),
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
        )
}
