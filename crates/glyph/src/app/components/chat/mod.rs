pub mod composer;
pub mod empty_state;
pub mod header;
pub mod message_item;

#[allow(unused_imports)]
pub use composer::*;
#[allow(unused_imports)]
pub use empty_state::*;
#[allow(unused_imports)]
pub use header::*;
#[allow(unused_imports)]
pub use message_item::*;

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::empty::{
    Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle,
};
use gpui_kit::component::message_scroller::MessageScroller;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, StyledExt, v_flex};
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, StyleRefinement, Styled,
    Window, div, prelude::*,
};

use crate::app::state::{GlyphApp, format_date_separator};

impl GlyphApp {
    pub fn render_conversation(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let _ = window;
        if self.active_chat().is_none() {
            return self.render_empty_state(cx);
        }

        let is_empty = self.messages.is_empty();
        let header = self.render_chat_header(cx);
        let composer = self.render_composer(cx);

        let messages = Rc::new(self.messages.clone());
        let contacts = Rc::new(self.contacts.clone());
        let media = Rc::new(self.media.clone());
        let commands = self.store.commands.clone();

        let scroller = MessageScroller::new(
            "conversation-scroller",
            self.store.messages_scroller.clone(),
            move |index, _window, cx| {
                let Some(msg) = messages.get(index) else {
                    return div().into_any_element();
                };

                let current_day = if msg.timestamp_ms > 0 {
                    use chrono::{DateTime, Datelike, Local};
                    DateTime::from_timestamp_millis(msg.timestamp_ms as i64)
                        .map(|d| d.with_timezone(&Local).ordinal())
                } else {
                    None
                };

                let prev_msg = if index > 0 { messages.get(index - 1) } else { None };
                let prev_day = prev_msg.and_then(|prev| {
                    if prev.timestamp_ms > 0 {
                        use chrono::{DateTime, Datelike, Local};
                        DateTime::from_timestamp_millis(prev.timestamp_ms as i64)
                            .map(|d| d.with_timezone(&Local).ordinal())
                    } else {
                        None
                    }
                });

                let is_new_day = (index == 0 && msg.timestamp_ms > 0)
                    || (current_day.is_some() && current_day != prev_day);

                let show_header = if let Some(prev) = prev_msg {
                    is_new_day
                        || prev.sender != msg.sender
                        || msg.timestamp_ms.saturating_sub(prev.timestamp_ms) >= 300_000
                } else {
                    true
                };

                let message_item = render_message_row(
                    msg,
                    show_header,
                    &contacts,
                    &media,
                    &commands,
                    cx,
                );

                if is_new_day {
                    let date_str = format_date_separator(msg.timestamp_ms);
                    v_flex()
                        .id(SharedString::from(format!("date-msg-row-{}", msg.id)))
                        .w_full()
                        .min_w_0()
                        .gap_2()
                        .child(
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
                                        .bg(cx.theme().muted.opacity(0.4))
                                        .text_xs()
                                        .font_medium()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(date_str),
                                ),
                        )
                        .child(message_item)
                        .into_any_element()
                } else {
                    div()
                        .id(SharedString::from(format!("msg-row-{}", msg.id)))
                        .w_full()
                        .min_w_0()
                        .child(message_item)
                        .into_any_element()
                }
            },
        )
        .size_full()
        .with_jump_button_label("К последним сообщениям")
        .with_row_style(StyleRefinement::default().px_4().pb_2())
        .with_bottom_fade(cx.theme().background);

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
                    .child(header)
                    .child(
                        div()
                            .id("messages-container")
                            .flex_1()
                            .min_h_0()
                            .size_full()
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
                                scroller.into_any_element()
                            }),
                    )
                    .child(composer),
            )
            .into_any_element()
    }
}
