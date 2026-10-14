use gpui_kit::component::ActiveTheme;
use gpui_kit::{App, Div, Styled, div, px};

/// Returns a styled modal card container for `OverlayNavigator`.
pub fn modal_card(cx: &mut App) -> Div {
    div()
        .w(px(480.))
        .max_w(px(540.))
        .max_h(px(640.))
        .p_5()
        .rounded(cx.theme().radius)
        .bg(cx.theme().background)
        .border_1()
        .border_color(cx.theme().border)
        .shadow_xl()
        .text_color(cx.theme().foreground)
        .flex()
        .flex_col()
        .gap_4()
}

/// Returns a styled modal card container with custom width.
pub fn modal_card_wide(cx: &mut App) -> Div {
    div()
        .w(px(560.))
        .max_w(px(640.))
        .max_h(px(680.))
        .p_5()
        .rounded(cx.theme().radius)
        .bg(cx.theme().background)
        .border_1()
        .border_color(cx.theme().border)
        .shadow_xl()
        .text_color(cx.theme().foreground)
        .flex()
        .flex_col()
        .gap_4()
}
