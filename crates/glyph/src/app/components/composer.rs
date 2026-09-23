use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::{ActiveTheme, h_flex};
use gpui_kit::{Context, IntoElement, ParentElement, Styled, div};

use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn render_composer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .p_3()
            .gap_2()
            .items_end()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                Button::new("attach")
                    .ghost()
                    .icon(IconName::Paperclip)
                    .tooltip("Прикрепить файл")
                    .on_click(cx.listener(|this, _, _, cx| this.pick_media(cx))),
            )
            .child(div().flex_1().child(Textarea::new(&self.composer)))
            .child(
                Button::new("send")
                    .primary()
                    .icon(IconName::Send)
                    .tooltip("Отправить (Enter)")
                    .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
            )
    }
}
