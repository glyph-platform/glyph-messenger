use gpui::{App, IntoElement, ParentElement, SharedString, Styled, div, prelude::*, rems};
use lawn_ui::IconName;
use lawn_ui::Side;
use lawn_ui::button::Button;
use lawn_ui::{ActiveTheme, Theme, h_flex, v_flex};

use lawn_ui::setting::{NumberFieldOptions, SettingField, SettingGroup, SettingItem, SettingPage};

use crate::prefs::{
    AppearanceMode, MAX_FONT, MAX_RADIUS, MIN_FONT, MIN_RADIUS, Preferences, WindowControlsStyle,
};

fn render_theme_choices(cx: &App) -> gpui::AnyElement {
    let theme = cx.theme().clone();
    let appearance = Preferences::global(cx).appearance;

    h_flex()
        .w_full()
        .items_stretch()
        .flex_wrap()
        .gap_4()
        .children(
            [
                (AppearanceMode::Light, "Светлая", Theme::light()),
                (AppearanceMode::Dark, "Тёмная", Theme::dark()),
                (AppearanceMode::System, "Системная", theme.clone()),
            ]
            .into_iter()
            .map(move |(mode, label, preview)| {
                let selected = appearance == mode;
                Button::new(format!("settings-theme-{}", mode.as_key()))
                    .outline()
                    .selected(selected)
                    .accessibility_label(format!("Тема: {label}"))
                    .flex_1()
                    .min_w(rems(180. / 14.))
                    .h(rems(116. / 14.))
                    .p_0()
                    .rounded(theme.radius_xl)
                    .border_color(if selected { theme.foreground } else { theme.border })
                    .on_click(move |_, _, cx| {
                        Preferences::update(cx, |prefs| prefs.appearance = mode);
                    })
                    .child(
                        v_flex()
                            .size_full()
                            .px_4()
                            .py_3()
                            .gap_4()
                            .rounded(theme.radius_xl)
                            .bg(preview.background)
                            .text_color(preview.foreground)
                            .child(
                                h_flex()
                                    .w_full()
                                    .gap_2()
                                    .child(div().flex_1().min_w_0().text_base().child(label))
                                    .when(selected, |this| {
                                        this.child(
                                            div()
                                                .flex_shrink_0()
                                                .rounded(theme.radius_lg)
                                                .px_2()
                                                .py_0p5()
                                                .text_size(rems(12. / 14.))
                                                .bg(theme.primary)
                                                .text_color(theme.primary_foreground)
                                                .child("Выбрана"),
                                        )
                                    }),
                            )
                            .child(
                                v_flex()
                                    .gap_2()
                                    .child(
                                        div()
                                            .w_full()
                                            .h(rems(6. / 14.))
                                            .rounded(theme.radius_sm)
                                            .bg(preview.muted_foreground.opacity(0.25)),
                                    )
                                    .child(
                                        div()
                                            .w(gpui::relative(0.67))
                                            .h(rems(6. / 14.))
                                            .rounded(theme.radius_sm)
                                            .bg(preview.muted_foreground.opacity(0.25)),
                                    ),
                            ),
                    )
            }),
        )
        .into_any_element()
}

pub fn appearance_page(_cx: &App) -> SettingPage {
    SettingPage::new("Внешний вид")
        .icon(IconName::Sun)
        .description("Настройки применяются сразу; масштаб меняет весь интерфейс.")
        .default_open(true)
        .group(
            SettingGroup::new()
                .title("Тема оформления")
                .item(
                    SettingItem::render(|_, _, cx| render_theme_choices(cx))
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
                        "Положение боковой панели",
                        SettingField::scrollable_dropdown(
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
                        SettingField::scrollable_dropdown(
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
        .group(
            SettingGroup::new().item(
                SettingItem::render(|_, _, _| {
                    h_flex().w_full().justify_end().child(
                        Button::new("settings-reset-appearance")
                            .outline()
                            .small()
                            .icon(IconName::RotateCw)
                            .label("Сбросить оформление")
                            .on_click(|_, _, cx| {
                                Preferences::update(cx, |prefs| {
                                    let defaults = Preferences::default();
                                    prefs.appearance = defaults.appearance;
                                    prefs.font_size = defaults.font_size;
                                    prefs.radius = defaults.radius;
                                    prefs.shadow = defaults.shadow;
                                    prefs.sidebar_side = defaults.sidebar_side;
                                    prefs.window_controls_style = defaults.window_controls_style;
                                });
                            }),
                    )
                })
                .keywords(["сбросить", "оформление", "тема", "по умолчанию", "reset"]),
            ),
        )
}
