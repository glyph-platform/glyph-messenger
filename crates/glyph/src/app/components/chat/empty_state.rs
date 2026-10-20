use glyph_ui::IconName;
use glyph_ui::button::{Button, ButtonVariants};
use glyph_ui::empty::{
    Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle,
};
use glyph_ui::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled};

use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn render_empty_state(&self, cx: &mut Context<Self>) -> AnyElement {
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
            .into_any_element()
    }
}
