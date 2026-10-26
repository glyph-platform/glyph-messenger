use gpui::{App, Div, Styled, div, rems};
use lawn_ui::ActiveTheme;

/// Returns a styled modal card container for `OverlayNavigator`.
pub fn modal_card(cx: &mut App) -> Div {
    div()
        .w(rems(480. / 14.))
        .max_w(rems(540. / 14.))
        .max_h(rems(640. / 14.))
        .p_6()
        .rounded(cx.theme().radius_4xl)
        .bg(cx.theme().card)
        .border_1()
        .border_color(cx.theme().card_outline)
        .shadow_xl()
        .text_color(cx.theme().foreground)
        .flex()
        .flex_col()
        .gap_4()
}

/// Returns a styled modal card container with custom width.
pub fn modal_card_wide(cx: &mut App) -> Div {
    div()
        .w(rems(560. / 14.))
        .max_w(rems(640. / 14.))
        .max_h(rems(680. / 14.))
        .p_6()
        .rounded(cx.theme().radius_4xl)
        .bg(cx.theme().card)
        .border_1()
        .border_color(cx.theme().card_outline)
        .shadow_xl()
        .text_color(cx.theme().foreground)
        .flex()
        .flex_col()
        .gap_4()
}
