pub mod chat_item;
pub mod header;
pub mod user_card;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::empty::{
    Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle,
};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, v_flex};
use gpui_kit::{AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, div, prelude::*};

use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn render_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let chats = self.filtered_chats(cx);
        let active = self.active;
        let search_val = self.search_query(cx);
        let is_searching = !search_val.trim().is_empty();

        let header = self.render_sidebar_header(cx);

        let chat_list_content = if chats.is_empty() {
            if is_searching {
                v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .p_6()
                    .child(
                        Empty::new().header(
                            EmptyHeader::new()
                                .media(
                                    EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(
                                        Icon::new(IconName::Search)
                                            .small()
                                            .text_color(cx.theme().muted_foreground),
                                    ),
                                )
                                .title(EmptyTitle::new().child("Ничего не найдено"))
                                .description(
                                    EmptyDescription::new()
                                        .child("Попробуйте изменить поисковый запрос."),
                                ),
                        ),
                    )
                    .into_any_element()
            } else {
                v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .p_6()
                    .child(
                        Empty::new()
                            .header(
                                EmptyHeader::new()
                                    .media(
                                        EmptyMedia::new()
                                            .with_variant(EmptyMediaVariant::Icon)
                                            .child(
                                                Icon::new(IconName::MessageSquare)
                                                    .small()
                                                    .text_color(cx.theme().muted_foreground),
                                            ),
                                    )
                                    .title(EmptyTitle::new().child("Нет диалогов"))
                                    .description(EmptyDescription::new().child(
                                        "Создайте новый чат или вставьте билет собеседника.",
                                    )),
                            )
                            .child(
                                Button::new("start-first-chat")
                                    .primary()
                                    .small()
                                    .icon(IconName::UserPlus)
                                    .label("Новый диалог")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_add_contact(window, cx);
                                    })),
                            ),
                    )
                    .into_any_element()
            }
        } else {
            let mut items = Vec::new();
            for chat in &chats {
                let selected = Some(chat.id) == active;
                items.push(self.render_chat_item(chat, selected, cx));
            }
            v_flex().gap_1().children(items).into_any_element()
        };

        let user_card = self.render_user_card(cx);

        v_flex()
            .id("chats-sidebar")
            .size_full()
            .bg(cx.theme().tokens.sidebar)
            .text_color(cx.theme().foreground)
            .child(header)
            .child(
                div()
                    .id("chats-scroll-list")
                    .flex_1()
                    .overflow_y_scroll()
                    .px_2()
                    .py_1p5()
                    .child(chat_list_content),
            )
            .child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .px_2()
                    .py_2()
                    .border_t_1()
                    .border_color(cx.theme().border.opacity(0.5))
                    .bg(cx.theme().tokens.sidebar)
                    .child(user_card),
            )
            .into_any_element()
    }
}
