use glyph_core::{ContactRecord, InviteTicket};
use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, IntoElement, ParentElement, Render, Styled,
    Subscription, Window, div, prelude::*, px,
};
use gpui_transit::NavFocusable;
use lawn_ui::IconName;
use lawn_ui::avatar::Avatar;
use lawn_ui::button::Button;
use lawn_ui::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
use lawn_ui::form::Field;
use lawn_ui::input::{Input, InputEvent, InputState};
use lawn_ui::{ActiveTheme, StyledExt, h_flex, v_flex};

use super::host::DialogOutput;
use super::modal_card::modal_card;

pub struct AddContactModal {
    pub input: Entity<InputState>,
    pub contacts: Vec<ContactRecord>,
    pub focus_handle: FocusHandle,
    validation_requested: bool,
    _subscriptions: Vec<Subscription>,
}

impl AddContactModal {
    pub fn new(window: &mut Window, contacts: Vec<ContactRecord>, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("glyph1:…"));
        let observation = cx.observe(&input, |this, _, cx| {
            this.validation_requested = false;
            cx.notify();
        });
        let enter = cx.subscribe(&input, |this, _, event, cx| {
            if matches!(event, InputEvent::PressEnter { secondary: false, shift: false }) {
                this.submit(cx);
            }
        });
        Self {
            input,
            contacts,
            focus_handle: cx.focus_handle(),
            validation_requested: false,
            _subscriptions: vec![observation, enter],
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        self.validation_requested = true;
        if let Ok(ticket) = self.input.read(cx).value().trim().parse::<InviteTicket>() {
            cx.emit(DialogOutput::AddContact(ticket));
        }
        cx.notify();
    }
}

impl EventEmitter<DialogOutput> for AddContactModal {}

impl NavFocusable for AddContactModal {
    fn focus_handle(&self, _cx: &App) -> Option<FocusHandle> {
        Some(self.focus_handle.clone())
    }
}

impl Render for AddContactModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input = self.input.clone();
        let contacts = &self.contacts;
        let raw = input.read(cx).value().trim().to_string();
        let parsed = raw.parse::<InviteTicket>().ok();
        let invalid = self.validation_requested && parsed.is_none();

        modal_card(cx)
            .child(
                DialogHeader::new()
                    .child(DialogTitle::new().child("Новый чат"))
                    .child(DialogDescription::new().child(
                        "Выберите контакт для начала диалога или вставьте пригласительный билет нового собеседника."
                    )),
            )
            .child(
                v_flex()
                    .gap_3()
                    .when(!contacts.is_empty(), |el| {
                        el.child(
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("Ваши контакты"),
                                )
                                .child(
                                    v_flex()
                                        .id("contacts-list")
                                        .gap_1()
                                        .max_h(px(180.))
                                        .p_1()
                                        .rounded(cx.theme().radius)
                                        .border_1()
                                        .border_color(cx.theme().border.opacity(0.6))
                                        .overflow_y_scroll()
                                        .children(contacts.iter().map(|c| {
                                            let peer = c.endpoint_id;
                                            let name = c.display_name.clone();
                                            h_flex()
                                                .id(format!("contact-{}", peer.fmt_short()))
                                                .gap_2()
                                                .items_center()
                                                .justify_between()
                                                .px_2()
                                                .py_1p5()
                                                .rounded(cx.theme().radius)
                                                .hover(|s| s.bg(cx.theme().muted.opacity(0.5)))
                                                .child(
                                                    h_flex()
                                                        .gap_2()
                                                        .items_center()
                                                        .min_w_0()
                                                        .flex_1()
                                                        .child(Avatar::new().name(name.clone()).small())
                                                        .child(
                                                            div()
                                                                .text_sm()
                                                                .font_medium()
                                                                .truncate()
                                                                .min_w_0()
                                                                .child(name),
                                                        ),
                                                )
                                                .child(
                                                    h_flex()
                                                        .gap_1()
                                                        .items_center()
                                                        .child(
                                                            Button::new(format!("cloud-{}", peer.fmt_short()))
                                                                .ghost()
                                                                .small()
                                                                .icon(IconName::MessageSquare)
                                                                .tooltip("Облачный чат (E2EE)")
                                                                .on_click(cx.listener(move |_this, _, _, cx| {
                                                                    cx.emit(DialogOutput::StartDirectChat { peer });
                                                                }))
                                                        )
                                                        .child(
                                                            Button::new(format!("secret-{}", peer.fmt_short()))
                                                                .ghost()
                                                                .small()
                                                                .icon(IconName::Lock)
                                                                .tooltip("Секретный P2P чат")
                                                                .on_click(cx.listener(move |_this, _, _, cx| {
                                                                    cx.emit(DialogOutput::StartSecretChat { peer });
                                                                }))
                                                        ),
                                                )
                                        })),
                                ),
                        )
                    })
                    .child(
                        Field::new()
                            .label(if contacts.is_empty() {
                                "Пригласительный билет"
                            } else {
                                "Или вставьте пригласительный билет нового контакта"
                            })
                            .child(Input::new(&input).cleanable(true).accessibility_label("Приглашение собеседника"))
                            .when(invalid, |field| field.error("Не удалось прочитать приглашение. Скопируйте его целиком и повторите."))
                            .when_some(parsed.as_ref(), |field, ticket| field.description(format!("Приглашение распознано: {}", ticket.display_name))),
                    ),
            )
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("add-cancel")
                            .outline()
                            .label("Отмена")
                            .on_click(cx.listener(|_this, _, _, cx| {
                                cx.emit(DialogOutput::Close);
                            })),
                    )
                    .child(
                        Button::new("add-ok")
                            .primary()
                            .label("Добавить")
                            .disabled(raw.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                    ),
            )
    }
}
