use crate::app::{mvi::Intent, state::GlyphApp};
use glyph_core::CallPhase;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
    prelude::*,
};
use lawn_ui::badge::Badge;
use lawn_ui::card::Card;
use lawn_ui::empty::{Empty, EmptyDescription, EmptyHeader, EmptyTitle};
use lawn_ui::{ActiveTheme, Avatar, Button, IconName, StyledExt, h_flex, v_flex};

impl GlyphApp {
    /// Calls own communication. Device selection and diagnostics live in Settings.
    pub fn render_calls_page(&self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let active = !self.state().call.is_idle();
        let incoming = matches!(self.state().call, CallPhase::Incoming { .. });
        let call_label = match self.state().call {
            CallPhase::Idle => "Нет активного звонка",
            CallPhase::Outgoing { .. } => "Ожидаем ответа",
            CallPhase::Incoming { .. } => "Входящий звонок",
            CallPhase::Active { .. } => "Разговор идёт",
        };
        let peer = self.state().call.peer();
        let peer_name = peer
            .and_then(|id| self.state().contacts.iter().find(|c| c.endpoint_id == id))
            .map(|c| c.display_name.clone())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| peer.map(|id| id.fmt_short()).unwrap_or_default());
        let header = h_flex()
            .px_6()
            .py_4()
            .gap_3()
            .flex_wrap()
            .justify_between()
            .child(
                v_flex().gap_1().child(div().text_lg().font_semibold().child("Звонки")).child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("Выберите контакт для аудио- или видеозвонка"),
                ),
            )
            .child(
                Button::new("calls-device-settings")
                    .outline()
                    .icon(IconName::Settings)
                    .label("Устройства…")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_settings_page(
                            crate::app::features::settings::PAGE_AUDIO,
                            window,
                            cx,
                        )
                    })),
            );
        let mut body = v_flex().gap_6().p_6();
        if active {
            let controls = h_flex()
                .gap_2()
                .flex_wrap()
                .when(incoming, |row| {
                    row.child(Button::new("calls-accept").primary().label("Принять").on_click(
                        cx.listener(|this, _, window, cx| {
                            this.dispatch(Intent::AcceptCall, window, cx)
                        }),
                    ))
                })
                .when(!incoming, |row| {
                    row.child(
                        Button::new("calls-return")
                            .outline()
                            .label("К звонку…")
                            .on_click(cx.listener(|this, _, _, cx| this.focus_call_window(cx))),
                    )
                })
                .child(
                    Button::new("btn-hangup-call")
                        .destructive()
                        .label(if incoming { "Отклонить" } else { "Завершить" })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.dispatch(
                                if incoming { Intent::RejectCall } else { Intent::HangupCall },
                                window,
                                cx,
                            )
                        })),
                );
            body = body.child(
                Card::new()
                    .p_5()
                    .gap_4()
                    .child(
                        h_flex().gap_3().child(Avatar::new().name(peer_name.clone())).child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(div().font_semibold().truncate().child(peer_name))
                                .child(Badge::new().child(call_label)),
                        ),
                    )
                    .child(controls),
            );
        }
        let mut contacts = self.state().contacts.iter().collect::<Vec<_>>();
        contacts.sort_by(|a, b| {
            self.state()
                .online
                .contains(&b.endpoint_id)
                .cmp(&self.state().online.contains(&a.endpoint_id))
                .then(a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
        });
        if contacts.is_empty() {
            body =
                body.child(
                    Empty::new()
                        .header(
                            EmptyHeader::new()
                                .title(EmptyTitle::new().child("Кому позвоним?"))
                                .description(
                                    EmptyDescription::new()
                                        .child("Добавьте контакт, чтобы начать разговор."),
                                ),
                        )
                        .child(
                            Button::new("calls-add-contact")
                                .outline()
                                .label("Добавить контакт…")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_add_contact(window, cx)
                                })),
                        ),
                );
        } else {
            body = body.child(div().font_semibold().child("Контакты"));
            for contact in contacts {
                let peer = contact.endpoint_id;
                let online = self.state().online.contains(&peer);
                let name = if contact.display_name.trim().is_empty() {
                    peer.fmt_short()
                } else {
                    contact.display_name.clone()
                };
                body = body.child(
                    h_flex()
                        .gap_3()
                        .py_2()
                        .flex_wrap()
                        .child(Avatar::new().name(name.clone()))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(div().font_medium().truncate().child(name))
                                .child(
                                    div().text_sm().text_color(cx.theme().muted_foreground).child(
                                        if online { "В сети" } else { "Не в сети" },
                                    ),
                                ),
                        )
                        .child(
                            Button::new(format!("voice-call-{peer}"))
                                .outline()
                                .icon(IconName::Phone)
                                .label("Аудио")
                                .disabled(active || !online)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.dispatch(
                                        Intent::CallContact { peer, video: false },
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            Button::new(format!("video-call-{peer}"))
                                .ghost()
                                .icon(IconName::Video)
                                .label("Видео")
                                .disabled(active || !online)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.dispatch(
                                        Intent::CallContact { peer, video: true },
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                );
            }
        }
        v_flex()
            .size_full()
            .min_w_0()
            .bg(cx.theme().background)
            .child(header)
            .child(div().id("calls-body-scroll").flex_1().min_h_0().overflow_y_scroll().child(body))
            .into_any_element()
    }
}
