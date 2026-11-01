use std::sync::Arc;

use glyph_core::{AppCommand, InviteTicket, PresenceStatus};
use gpui::{
    AnyElement, Context, Entity, ImageSource, IntoElement, ParentElement, RenderImage, Styled,
    Subscription, Window, div, img, prelude::*, px,
};
use lawn_ui::input::{Input, InputEvent, InputState};
use lawn_ui::{ActiveTheme, Avatar, Button, StyledExt, h_flex, v_flex};
use qrcode::{Color, QrCode};

use crate::app::{mvi::Intent, state::GlyphApp};

pub(crate) struct ContactsPanel {
    pub show_invitation: bool,
    input: Entity<InputState>,
    error: Option<String>,
    qr_ticket: String,
    qr: Option<Arc<RenderImage>>,
    _subscriptions: Vec<Subscription>,
}

impl ContactsPanel {
    pub fn new(window: &mut Window, cx: &mut Context<GlyphApp>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("glyph1:…"));
        let subscription = cx.subscribe(&input, |app, _, event, cx| match event {
            InputEvent::PressEnter { secondary: false, shift: false } => app.accept_invitation(cx),
            InputEvent::Change => {
                app.contacts_panel.error = None;
                cx.notify();
            }
            _ => {}
        });
        Self {
            show_invitation: false,
            input,
            error: None,
            qr_ticket: String::new(),
            qr: None,
            _subscriptions: vec![subscription],
        }
    }
}

fn ticket_qr(ticket: &str) -> Option<Arc<RenderImage>> {
    let code = QrCode::new(ticket.as_bytes()).ok()?;
    let width = code.width();
    // Four blank modules on each edge form the QR quiet zone.
    let size = (width + 8) * 4;
    let pixels = image::RgbaImage::from_fn(size as u32, size as u32, |x, y| {
        let (x, y) = (x as usize / 4, y as usize / 4);
        let dark = (4..width + 4).contains(&x)
            && (4..width + 4).contains(&y)
            && code[(x - 4, y - 4)] == Color::Dark;
        let value = if dark { 0 } else { 255 };
        image::Rgba([value, value, value, 255])
    });
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}

impl GlyphApp {
    fn accept_invitation(&mut self, cx: &mut Context<Self>) {
        let raw = self.contacts_panel.input.read(cx).value();
        self.contacts_panel.error = match raw.trim().parse::<InviteTicket>() {
            Ok(ticket) => {
                self.store.commands.try_send(AppCommand::AddContact(ticket)).err().map(|_| {
                    "Не удалось отправить приглашение на обработку. Попробуйте ещё раз.".into()
                })
            }
            Err(_) => Some("Не удалось прочитать приглашение. Вставьте тикет целиком.".into()),
        };
        cx.notify();
    }

    pub(crate) fn render_contacts_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let pane = v_flex().id("contact-details").size_full().overflow_y_scroll().p_6().gap_4();
        if self.contacts_panel.show_invitation {
            let ticket = &self.store.state.ticket;
            if *ticket != self.contacts_panel.qr_ticket {
                self.contacts_panel.qr = ticket_qr(ticket);
                self.contacts_panel.qr_ticket.clone_from(ticket);
            }
            return pane
                .child(div().text_lg().font_semibold().child("Моё приглашение"))
                .child(
                    v_flex()
                        .items_start()
                        .gap_3()
                        .when_some(self.contacts_panel.qr.clone(), |el, qr| {
                            el.child(img(ImageSource::Render(qr)).size(px(240.)))
                        })
                        .when(self.contacts_panel.qr.is_none(), |el| {
                            el.child(if ticket.is_empty() {
                                "Приглашение пока недоступно"
                            } else {
                                "Тикет слишком длинный для QR-кода"
                            })
                        })
                        .child(
                            Button::new("copy-contact-invitation")
                                .outline()
                                .label("Скопировать тикет")
                                .disabled(ticket.is_empty())
                                .on_click(cx.listener(|app, _, window, cx| {
                                    app.dispatch(Intent::CopyTicket, window, cx)
                                })),
                        ),
                )
                .child(
                    v_flex()
                        .items_start()
                        .gap_2()
                        .pt_4()
                        .child(div().font_semibold().child("Полученное приглашение"))
                        .child(
                            Input::new(&self.contacts_panel.input)
                                .accessibility_label("Тикет собеседника")
                                .cleanable(true),
                        )
                        .when_some(self.contacts_panel.error.clone(), |el, error| {
                            el.child(div().text_sm().text_color(cx.theme().danger).child(error))
                        })
                        .child(
                            Button::new("accept-contact-invitation")
                                .primary()
                                .label("Начать чат")
                                .disabled(
                                    self.contacts_panel.input.read(cx).value().trim().is_empty(),
                                )
                                .on_click(cx.listener(|app, _, _, cx| app.accept_invitation(cx))),
                        ),
                )
                .into_any_element();
        }
        let selected = self.store.sidebar.read(cx).state.selected_contact;
        let Some(contact) = self.state().contacts.iter().find(|c| Some(c.endpoint_id) == selected)
        else {
            return pane
                .items_center()
                .justify_center()
                .child("Выберите контакт или нажмите «+», чтобы обменяться приглашениями.")
                .into_any_element();
        };
        let peer = contact.endpoint_id;
        let name = if contact.display_name.trim().is_empty() {
            peer.fmt_short()
        } else {
            contact.display_name.clone()
        };
        let avatar = contact.avatar_hash.and_then(|hash| self.state().media.get(&hash.0).cloned());
        let presence = match (self.state().online.contains(&peer), contact.presence) {
            (true, PresenceStatus::Online) => "В сети".into(),
            (true, PresenceStatus::Away) => "Отошёл".into(),
            (true, PresenceStatus::Busy) => "Занят".into(),
            _ => super::format_last_seen(contact.last_seen_ms),
        };
        pane.child(
            h_flex()
                .items_center()
                .gap_3()
                .child(
                    Avatar::new()
                        .lg()
                        .name(name.clone())
                        .when_some(avatar, |el, path| el.image(path)),
                )
                .child(v_flex().child(div().text_lg().font_semibold().child(name)).child(
                    div().text_sm().text_color(cx.theme().muted_foreground).child(presence),
                )),
        )
        .when(!contact.bio.trim().is_empty(), |el| el.child(contact.bio.clone()))
        .when(
            !contact.status.trim().is_empty()
                && !crate::app::status::UserStatus::is_generic(&contact.status),
            |el| el.child(contact.status.clone()),
        )
        .child(v_flex().gap_1().child("ID контакта").child(div().text_sm().child(peer.to_string())))
        .child(
            h_flex()
                .gap_2()
                .child(Button::new("contact-direct-chat").primary().label("Написать").on_click(
                    cx.listener(move |app, _, window, cx| {
                        app.dispatch(Intent::StartChatWithContact(peer), window, cx)
                    }),
                ))
                .child(
                    Button::new("contact-secret-chat").outline().label("Секретный чат").on_click(
                        cx.listener(move |app, _, window, cx| {
                            app.dispatch(Intent::StartSecretChatWithContact(peer), window, cx)
                        }),
                    ),
                ),
        )
        .into_any_element()
    }
}
