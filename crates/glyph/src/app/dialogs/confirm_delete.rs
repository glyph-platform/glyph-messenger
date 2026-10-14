use glyph_core::ChatId;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
use gpui_kit::{
    App, Context, EventEmitter, FocusHandle, IntoElement, ParentElement, Render, Window,
};
use gpui_mvi_nav::NavFocusable;

use super::host::DialogOutput;
use super::modal_card::modal_card;

pub struct ConfirmDeleteModal {
    pub chat_id: ChatId,
    pub title: String,
    pub is_group: bool,
    pub focus_handle: FocusHandle,
}

impl ConfirmDeleteModal {
    pub fn new(chat_id: ChatId, title: String, is_group: bool, cx: &mut Context<Self>) -> Self {
        Self {
            chat_id,
            title,
            is_group,
            focus_handle: cx.focus_handle(),
        }
    }
}

impl EventEmitter<DialogOutput> for ConfirmDeleteModal {}

impl NavFocusable for ConfirmDeleteModal {
    fn focus_handle(&self, _cx: &App) -> Option<FocusHandle> {
        Some(self.focus_handle.clone())
    }
}

impl Render for ConfirmDeleteModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let prompt_title = if self.is_group {
            format!("Удалить группу «{}»?", self.title)
        } else {
            format!("Удалить диалог с {}?", self.title)
        };
        let chat_id = self.chat_id;

        modal_card(cx)
            .child(
                DialogHeader::new()
                    .child(DialogTitle::new().child(prompt_title))
                    .child(
                        DialogDescription::new().child(
                            "История сообщений и все вложения этого чата будут безвозвратно удалены с вашего устройства.",
                        ),
                    ),
            )
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("cancel-delete")
                            .outline()
                            .label("Отмена")
                            .on_click(cx.listener(|_this, _, _, cx| {
                                cx.emit(DialogOutput::Close);
                            })),
                    )
                    .child(
                        Button::new("confirm-delete")
                            .danger()
                            .label("Удалить")
                            .on_click(cx.listener(move |_this, _, _, cx| {
                                cx.emit(DialogOutput::DeleteChat(chat_id));
                            })),
                    ),
            )
    }
}
