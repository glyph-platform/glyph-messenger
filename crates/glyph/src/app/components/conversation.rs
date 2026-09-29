use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::empty::{
    Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle,
};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div, prelude::*,
};

use crate::app::state::GlyphApp;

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
                                        this.open_add_contact(window, cx)
                                    })),
                            )
                            .child(
                                Button::new("empty-grp")
                                    .outline()
                                    .small()
                                    .icon(IconName::Users)
                                    .label("Создать группу")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_new_group(window, cx)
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

        v_flex()
            .flex_1()
            .h_full()
            .bg(cx.theme().background)
            .child(self.render_chat_header(cx))
            .child(
                div()
                    .id("messages")
                    .track_scroll(&self.messages_scroll)
                    .flex_1()
                    .overflow_y_scroll()
                    .p_4()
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
                                                        .text_color(cx.theme().muted_foreground),
                                                ),
                                        )
                                        .title(EmptyTitle::new().child("Сообщений пока нет"))
                                        .description(EmptyDescription::new().child(
                                            "Отправьте первое сообщение или прикрепите файл.",
                                        )),
                                ),
                            )
                            .into_any_element()
                    } else {
                        let cx_ref = &*cx;
                        v_flex()
                            .gap_3()
                            .children(
                                self.messages
                                    .iter()
                                    .map(|msg| self.render_message_item(msg, cx_ref)),
                            )
                            .into_any_element()
                    }),
            )
            .child(self.render_composer(cx))
            .into_any_element()
    }
}
