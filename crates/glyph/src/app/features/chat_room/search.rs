use super::room::ChatRoomFeature;
use gpui::{AnyElement, Context, Focusable, IntoElement, ParentElement, Styled, Window, div};
use lawn_ui::input::Input;
use lawn_ui::{ActiveTheme, Button, IconName, h_flex};

impl ChatRoomFeature {
    pub(crate) fn open_message_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_open = true;
        self.refresh_message_search(cx);
        cx.on_next_frame(window, |this, window, cx| {
            if this.search_open {
                this.message_search.read(cx).focus_handle(cx).focus(window, cx);
            }
        });
    }
    pub(super) fn close_message_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_open = false;
        self.composer.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }
    pub(super) fn refresh_message_search(&mut self, cx: &mut Context<Self>) {
        let query = self.message_search.read(cx).value().trim().to_lowercase();
        self.search_matches = self
            .state
            .messages
            .iter()
            .enumerate()
            .filter(|(_, message)| {
                message.body.to_lowercase().contains(&query)
                    || message
                        .attachments
                        .iter()
                        .any(|file| file.name.to_lowercase().contains(&query))
            })
            .map(|(ix, _)| ix)
            .collect();
        self.search_scroller
            .update(cx, |scroller, cx| scroller.reset(self.search_matches.len(), cx));
        cx.notify();
    }
    pub(super) fn render_message_search(&self, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .px_4()
            .py_3()
            .gap_2()
            .flex_wrap()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.message_search)
                        .cleanable(true)
                        .accessibility_label("Поиск в загруженной истории"),
                ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("Найдено: {}", self.search_matches.len())),
            )
            .child(
                Button::new("close-message-search")
                    .ghost()
                    .icon(IconName::Close)
                    .tooltip("Закрыть поиск (Esc)")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.close_message_search(window, cx)),
                    ),
            )
            .into_any_element()
    }
}
