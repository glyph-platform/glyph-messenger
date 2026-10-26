use gpui::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled,
    Window, div, prelude::*, rems,
};
use lawn_ui::IconName;
use lawn_ui::button::Button;
use lawn_ui::forms::{Input, InputState};
use lawn_ui::{ActiveTheme, StyledExt, WindowExt, h_flex, v_flex};

use crate::prefs::Preferences;

/// Drag payload uses the relay URL so reordering does not depend on row position.
#[derive(Clone, Debug, PartialEq, Eq)]
struct DragRelay(String);

/// Visual ghost element while dragging a relay row.
struct RelayDragGhost {
    url: String,
    priority: usize,
}

impl Render for RelayDragGhost {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .gap_2()
            .px_3()
            .py_1p5()
            .rounded(theme.radius_2xl)
            .bg(theme.background)
            .border_1()
            .border_color(theme.border)
            .when(theme.shadow, |this| this.shadow_lg())
            .items_center()
            .child(
                div()
                    .text_size(gpui::rems(12. / 14.))
                    .font_bold()
                    .text_color(theme.foreground)
                    .child(format!("#{}", self.priority + 1)),
            )
            .child(
                div()
                    .text_size(gpui::rems(12. / 14.))
                    .text_color(theme.foreground)
                    .child(self.url.clone()),
            )
    }
}

/// Identifies the geographical region and role of a relay server.
fn relay_region_info(url: &str) -> (&'static str, &'static str) {
    let u = url.trim().trim_end_matches('/');
    if u.contains("ретранслятор.мснжер.рф")
        || u.contains("xn--80ajthghbeggf9m.xn--e1abrerc.xn--p1ai")
    {
        ("Россия / СНГ (Основной)", "Первичный relay сообщества")
    } else if u.contains("euc1-1.relay.n0") {
        ("Европа (Франкфурт)", "Публичный n0 relay")
    } else if u.contains("use1-1.relay.n0") {
        ("США Восток (Вирджиния)", "Публичный n0 relay")
    } else if u.contains("usw1-1.relay.n0") {
        ("США Запад (Орегон)", "Публичный n0 relay")
    } else if u.contains("aps1-1.relay.n0") {
        ("Азия (Сингапур)", "Публичный n0 relay")
    } else if u.contains("euc1-1.staging-relay") {
        ("Европа (Резерв)", "Резервный n0 staging relay")
    } else if u.contains("use1-1.staging-relay") {
        ("США (Резерв)", "Резервный n0 staging relay")
    } else {
        ("Пользовательский", "Пользовательский P2P relay")
    }
}

struct AddRelayState {
    input: Entity<InputState>,
}

/// Renders the P2P relay server list.
pub(crate) fn render_relay_servers_table(window: &mut Window, cx: &mut App) -> AnyElement {
    // Keyed state for adding a custom relay
    let add_state = window.use_keyed_state("settings-add-relay-field", cx, |window, cx| {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://новый-релей.рф или URL сервера")
                .default_value("")
        });
        AddRelayState { input }
    });

    let add_input_entity = add_state.read(cx).input.clone();
    let theme = cx.theme();
    let prefs = Preferences::global(cx);
    let relays = prefs.relay_servers();
    let len = relays.len();
    let startup_relays = &prefs.startup_relay_servers;
    let needs_notice = !startup_relays.is_empty() && &relays != startup_relays;

    // 1. Notice banner when order has been modified in this session
    let notice_banner = if needs_notice {
        h_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .items_center()
            .p_2p5()
            .rounded(theme.radius_2xl)
            .bg(theme.muted.opacity(0.4))
            .border_1()
            .border_color(theme.border)
            .child(div().text_size(gpui::rems(12. / 14.)).font_medium().text_color(theme.foreground).child(
                "Список relay-серверов сохранён. Перезапустите Glyph, чтобы применить изменения.",
            ))
            .into_any_element()
    } else {
        div().into_any_element()
    };

    // 2. Toolbar: Add relay input + Add button + Reset to defaults
    let toolbar = h_flex()
        .w_full()
        .min_w_0()
        .items_end()
        .justify_between()
        .flex_wrap()
        .gap_3()
        .child(
            h_flex()
                .flex_1()
                .flex_basis(rems(440. / 14.))
                .min_w_0()
                .gap_2()
                .items_end()
                .flex_wrap()
                .child(
                    v_flex()
                        .flex_1()
                        .flex_basis(rems(240. / 14.))
                        .min_w_0()
                        .gap_1()
                        .child(
                            div()
                                .text_size(rems(12. / 14.))
                                .text_color(theme.muted_foreground)
                                .child("Новый relay-сервер"),
                        )
                        .child(
                            Input::new(&add_input_entity)
                                .small()
                                .cleanable(true)
                                .accessibility_label("URL нового relay-сервера"),
                        ),
                )
                .child({
                    let input_ent = add_input_entity.clone();
                    Button::new("btn-add-relay")
                        .outline()
                        .small()
                        .icon(IconName::Plus)
                        .label("Добавить сервер")
                        .on_click(move |_, window, cx| {
                            let value = input_ent.read(cx).value().to_string();
                            if value.trim().is_empty() {
                                window.push_notification("Введите URL адрес relay-сервера", cx);
                                return;
                            }
                            let mut added = false;
                            Preferences::update(cx, |prefs| {
                                added = prefs.add_relay(value.clone());
                            });
                            if added {
                                input_ent.update(cx, |input, cx| {
                                    input.set_value("", window, cx);
                                });
                                window.push_notification(
                                    "Relay-сервер добавлен в список резервных серверов",
                                    cx,
                                );
                            } else {
                                window.push_notification(
                                    "Некорректный адрес или сервер уже есть в списке",
                                    cx,
                                );
                            }
                        })
                }),
        )
        .child(
            Button::new("btn-reset-relays-order")
                .ghost()
                .small()
                .icon(IconName::RotateCw)
                .label("Сбросить по умолчанию")
                .tooltip("Восстановить исходный список резервных серверов")
                .on_click(move |_, window, cx| {
                    Preferences::update(cx, |prefs| {
                        prefs.reset_relays_to_default();
                    });
                    window.push_notification("Список резервных relay-серверов сброшен", cx);
                }),
        );

    // 3. Table Header
    let table_header = h_flex()
        .w_full()
        .px_3()
        .py_2()
        .bg(theme.muted.opacity(0.40))
        .border_b_1()
        .border_color(theme.card_outline)
        .items_center()
        .gap_2()
        .text_size(gpui::rems(12. / 14.))
        .font_semibold()
        .text_color(theme.muted_foreground)
        .child(div().w_20().flex_shrink_0().child("Позиция"))
        .child(div().flex_1().min_w_0().child("Адрес Relay-сервера"))
        .child(div().w_48().flex_shrink_0().child("Регион / Роль"))
        .child(div().w_32().flex_shrink_0().text_right().child("Порядок / Действия"));

    // 4. Table Rows
    let table_rows = v_flex().w_full().children(relays.iter().enumerate().map(|(ix, relay)| {
        let is_primary = ix == 0;
        let (region_title, region_desc) = relay_region_info(relay);
        let relay_url = relay.clone();
        let is_last = ix + 1 >= len;

        let row_content = h_flex()
            .w_full()
            .px_3()
            .py_2p5()
            .items_center()
            .justify_between()
            .gap_2()
            .when(!is_last, |el| el.border_b_1().border_color(theme.border.opacity(0.4)))
            .when(is_primary, |el| el.bg(theme.muted.opacity(0.4)))
            .when(!is_primary, |el| el.hover(|s| s.bg(theme.muted.opacity(0.18))))
            // Column 1: Priority
            .child(
                h_flex().w_20().flex_shrink_0().items_center().gap_1_5().child(
                    div()
                        .text_size(gpui::rems(12. / 14.))
                        .font_bold()
                        .text_color(theme.foreground)
                        .child(format!("#{}", ix + 1)),
                ),
            )
            // Column 2: URL
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .id(format!("relay-url-{relay_url}"))
                            .truncate()
                            .text_size(gpui::rems(12. / 14.))
                            .font_medium()
                            .text_color(theme.foreground)
                            .tooltip({
                                let relay_url = relay_url.clone();
                                move |window, cx| {
                                    lawn_ui::Tooltip::new(relay_url.clone())
                                        .max_w(rems(520. / 14.))
                                        .h_auto()
                                        .py_2()
                                        .build(window, cx)
                                }
                            })
                            .child(relay_url.clone()),
                    )
                    .when(is_primary, |el| {
                        el.child(
                            div()
                                .text_size(gpui::rems(12. / 14.))
                                .font_medium()
                                .text_color(theme.muted_foreground)
                                .child("Основной relay — закреплён на #1"),
                        )
                    }),
            )
            // Column 3: Region / Role
            .child(
                v_flex()
                    .w_48()
                    .flex_shrink_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_size(gpui::rems(12. / 14.))
                            .font_medium()
                            .text_color(theme.foreground)
                            .child(region_title),
                    )
                    .child(
                        div()
                            .text_size(gpui::rems(12. / 14.))
                            .text_color(theme.muted_foreground)
                            .child(region_desc),
                    ),
            )
            // Column 4: Controls & Actions
            .child(
                h_flex()
                    .w_32()
                    .flex_shrink_0()
                    .items_center()
                    .justify_end()
                    .gap_1()
                    .when(is_primary, |el| {
                        el.child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .px_2()
                                .py_0p5()
                                .rounded(theme.radius_2xl)
                                .bg(theme.muted)
                                .border_1()
                                .border_color(theme.border)
                                .child(
                                    div().text_color(theme.muted_foreground).child(IconName::Lock),
                                )
                                .child(
                                    div()
                                        .text_size(gpui::rems(12. / 14.))
                                        .font_semibold()
                                        .text_color(theme.muted_foreground)
                                        .child("Закреплён"),
                                ),
                        )
                    })
                    .when(!is_primary, |el| {
                        el.child(
                            div()
                                .id(format!("relay-drag-handle-{relay_url}"))
                                .px_1()
                                .py_0p5()
                                .text_color(theme.muted_foreground.opacity(0.7))
                                .hover(|s| s.text_color(theme.foreground))
                                .cursor_grab()
                                .child(IconName::GripVertical),
                        )
                        .child(
                            Button::new(format!("btn-up-relay-{relay_url}"))
                                .ghost()
                                .xsmall()
                                .icon(IconName::ChevronUp)
                                .accessibility_label(format!("Поднять сервер: {relay_url}"))
                                .disabled(ix == 1)
                                .tooltip(if ix == 1 {
                                    "Нельзя поднять выше основного релея #1"
                                } else {
                                    "Переместить выше в списке"
                                })
                                .on_click(move |_, _, cx| {
                                    Preferences::update(cx, |prefs| {
                                        prefs.move_relay_up(ix);
                                    });
                                }),
                        )
                        .child(
                            Button::new(format!("btn-down-relay-{relay_url}"))
                                .ghost()
                                .xsmall()
                                .icon(IconName::ChevronDown)
                                .accessibility_label(format!("Опустить сервер: {relay_url}"))
                                .disabled(is_last)
                                .tooltip("Переместить ниже в списке")
                                .on_click(move |_, _, cx| {
                                    Preferences::update(cx, |prefs| {
                                        prefs.move_relay_down(ix);
                                    });
                                }),
                        )
                        .child(
                            Button::new(format!("btn-del-relay-{relay_url}"))
                                .ghost()
                                .xsmall()
                                .icon(IconName::Trash)
                                .accessibility_label(format!("Удалить сервер: {relay_url}"))
                                .tooltip("Удалить сервер из списка")
                                .on_click(move |_, window, cx| {
                                    Preferences::update(cx, |prefs| {
                                        prefs.remove_relay(ix);
                                    });
                                    window.push_notification("Relay-сервер удален из списка", cx);
                                }),
                        )
                    }),
            );

        if is_primary {
            // Primary relay cannot be dragged and does not accept drops
            row_content.id(SharedString::from(format!("relay-row-{relay_url}"))).into_any_element()
        } else {
            // Draggable row
            let url_for_drag = relay.clone();
            let target_url = relay.clone();
            row_content
                .id(SharedString::from(format!("relay-row-{relay_url}")))
                .on_drag(DragRelay(url_for_drag.clone()), move |_drag, _point, _window, cx| {
                    cx.new(|_| RelayDragGhost { url: url_for_drag.clone(), priority: ix })
                })
                .drag_over::<DragRelay>(|style, _drag, _window, cx| {
                    style.bg(cx.theme().primary.opacity(0.12)).border_color(cx.theme().primary)
                })
                .on_drop(move |dragged: &DragRelay, window, cx| {
                    let relays = Preferences::global(cx).relay_servers();
                    let from = relays.iter().position(|candidate| candidate == &dragged.0);
                    let to = relays.iter().position(|candidate| candidate == &target_url);
                    if let (Some(from), Some(to)) = (from, to)
                        && from > 0
                        && to > 0
                        && from != to
                    {
                        Preferences::update(cx, |prefs| {
                            prefs.move_relay(from, to);
                        });
                        window.push_notification("Позиция relay-сервера изменена", cx);
                    }
                })
                .into_any_element()
        }
    }));

    // 5. Card container for the table
    let table_card = v_flex()
        .w_full()
        .min_w_0()
        .rounded(theme.radius_2xl)
        .border_1()
        .border_color(theme.card_outline)
        .bg(theme.background)
        .overflow_hidden()
        .child(
            div().id("settings-relay-table-scroll").w_full().min_w_0().overflow_x_scroll().child(
                v_flex().w_full().min_w(rems(760. / 14.)).child(table_header).child(table_rows),
            ),
        );

    // 6. Descriptive note below the table
    let footer_note = h_flex()
        .w_full()
        .gap_2()
        .items_start()
        .px_1()
        .child(
            div()
                .text_size(gpui::rems(12. / 14.))
                .text_color(theme.muted_foreground)
                .child("💡 Glyph сначала подключается к закреплённому серверу сообщества. Если за 4 секунды соединение не установлено или позже обрывается, приложение включает резервные relay-серверы. Среди доступных серверов iroh выбирает home relay по задержке; порядок резервного списка этот выбор не задаёт."),
        );

    v_flex()
        .w_full()
        .min_w_0()
        .gap_3()
        .child(notice_banner)
        .child(toolbar)
        .child(table_card)
        .child(footer_note)
        .into_any_element()
}
