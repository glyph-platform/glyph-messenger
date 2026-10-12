use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::empty::{
    Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle,
};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div, prelude::*, px,
};

use crate::app::state::{GlyphApp, format_date_separator};

impl GlyphApp {
    pub fn render_empty_state(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .flex_1()
            .h_full()
            .bg(cx.theme().background)
            .items_center()
            .justify_center()
            .p_8()
            .child(
                Empty::new()
                    .header(
                        EmptyHeader::new()
                            .media(
                                EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(
                                    Icon::new(IconName::MessageSquare)
                                        .small()
                                        .text_color(cx.theme().muted_foreground),
                                ),
                            )
                            .title(EmptyTitle::new().child("Чат не выбран"))
                            .description(EmptyDescription::new().child(
                                "Выберите диалог в боковой панели или начните новое общение.",
                            )),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                Button::new("empty-add")
                                    .primary()
                                    .small()
                                    .icon(IconName::UserPlus)
                                    .label("Создать чат")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_add_contact(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("empty-grp")
                                    .outline()
                                    .small()
                                    .icon(IconName::Users)
                                    .label("Создать группу")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_new_group(window, cx);
                                    })),
                            ),
                    ),
            )
    }

    pub fn render_conversation(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let _ = window;
        if self.active_chat().is_none() {
            return self.render_empty_state(cx).into_any_element();
        }

        let is_empty = self.messages.is_empty();
        let total_messages = self.messages.len();

        let cx_ref = &*cx;
        let mut message_elements = Vec::new();
        let mut last_date_day = None;
        let mut last_sender = None;
        let mut last_time = 0;

        for msg in &self.messages {
            let current_day = if msg.timestamp_ms > 0 {
                use chrono::{DateTime, Datelike, Local};
                DateTime::from_timestamp_millis(msg.timestamp_ms as i64)
                    .map(|d| d.with_timezone(&Local).ordinal())
            } else {
                None
            };

            // Insert Date separator if date changed
            if current_day != last_date_day && msg.timestamp_ms > 0 {
                let date_str = format_date_separator(msg.timestamp_ms);
                message_elements.push(
                    div()
                        .w_full()
                        .flex()
                        .justify_center()
                        .py_2()
                        .child(
                            div()
                                .px_3()
                                .py_1()
                                .rounded_full()
                                .bg(cx_ref.theme().muted.opacity(0.4))
                                .text_xs()
                                .font_medium()
                                .text_color(cx_ref.theme().muted_foreground)
                                .child(date_str),
                        )
                        .into_any_element(),
                );
                last_date_day = current_day;
                last_sender = None;
            }

            // Message grouping: show sender header only if sender changed or > 5 min gap
            let is_same_sender = last_sender == Some(msg.sender);
            let is_recent = msg.timestamp_ms.saturating_sub(last_time) < 300_000;
            let show_header = !is_same_sender || !is_recent;

            message_elements.push(
                self.render_message_item(msg, show_header, cx_ref)
                    .into_any_element(),
            );

            last_sender = Some(msg.sender);
            last_time = msg.timestamp_ms;
        }

        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                v_flex()
                    .size_full()
                    .min_w_0()
                    .bg(cx.theme().background)
                    .child(self.render_chat_header(cx))
                    .child(
                        div()
                            .id("messages")
                            .track_scroll(&self.messages_scroll)
                            .flex_1()
                            .overflow_y_scroll()
                            .px_4()
                            .py_3()
                            .child(if is_empty {
                                v_flex()
                                    .size_full()
                                    .items_center()
                                    .justify_center()
                                    .py_12()
                                    .child(
                                        Empty::new().header(
                                            EmptyHeader::new()
                                                .media(
                                                    EmptyMedia::new()
                                                        .with_variant(EmptyMediaVariant::Icon)
                                                        .child(
                                                            Icon::new(IconName::MessagesSquare)
                                                                .small()
                                                                .text_color(
                                                                    cx.theme().muted_foreground,
                                                                ),
                                                        ),
                                                )
                                                .title(
                                                    EmptyTitle::new().child("Сообщений пока нет"),
                                                )
                                                .description(EmptyDescription::new().child(
                                                    "Отправьте первое сообщение или прикрепите файл.",
                                                )),
                                        ),
                                    )
                                    .into_any_element()
                            } else {
                                v_flex()
                                    .gap_2()
                                    .children(message_elements)
                                    .into_any_element()
                            }),
                    )
                    .child(self.render_composer(cx)),
            )
            .when(total_messages > 8, |el| {
                el.child(
                    div()
                        .absolute()
                        .bottom(px(80.))
                        .right(px(24.))
                        .child(
                            Button::new("jump-to-latest-btn")
                                .primary()
                                .small()
                                .icon(IconName::ChevronDown)
                                .tooltip("К последним сообщениям")
                                .on_click(cx.listener(|this, _, _, _| {
                                    if !this.messages.is_empty() {
                                        this.messages_scroll
                                            .scroll_to_item(this.messages.len().saturating_sub(1));
                                    }
                                })),
                        ),
                )
            })
            .into_any_element()
    }
}
