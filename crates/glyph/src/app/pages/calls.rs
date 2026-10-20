use gpui_kit::assets::IconName;
use gpui_kit::component::badge::Badge;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
    prelude::*, px,
};

use crate::app::mvi::Intent;
use crate::app::pages::settings::audio_fields::{
    render_camera_test_field, render_mic_test_field, render_output_test_field,
};
use crate::app::state::GlyphApp;

impl GlyphApp {
    /// Renders the Calls & Media Testing page.
    pub fn render_calls_page(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_in_call = !self.call.is_idle();
        let online_contacts: Vec<_> = self
            .contacts
            .iter()
            .filter(|c| self.online.contains(&c.endpoint_id))
            .collect();

        let header = h_flex()
            .id("calls-page-header")
            .h(px(52.))
            .px_6()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child("Звонки и аудио/видео устройства"),
                    )
                    .child(
                        Badge::new()
                            .child(if is_in_call { "Вызов активен" } else { "Ожидание" }),
                    ),
            )
            .child(
                if is_in_call {
                    Button::new("btn-hangup-call")
                        .danger()
                        .small()
                        .icon(IconName::PhoneOff)
                        .label("Завершить вызов")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.dispatch(Intent::HangupCall, window, cx);
                        }))
                } else {
                    Button::new("btn-start-call")
                        .primary()
                        .small()
                        .icon(IconName::Phone)
                        .label("Начать звонок")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.dispatch(Intent::StartCall { video: false }, window, cx);
                        }))
                },
            );

        // Active Call Card if in call
        let call_card = if is_in_call {
            v_flex()
                .p_4()
                .gap_3()
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().primary.opacity(0.08))
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .text_color(cx.theme().foreground)
                                .child("Текущий вызов"),
                        )
                        .child(
                            Badge::new()
                                .child(format!("{:?}", self.call)),
                        ),
                )
                .into_any_element()
        } else {
            div().into_any_element()
        };

        // Hardware test section
        let lab_card = v_flex()
            .p_5()
            .gap_4()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().tokens.sidebar)
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(cx.theme().foreground)
                    .child("Диагностика оборудования (микрофон, динамики, камера)"),
            )
            .child(render_mic_test_field(cx))
            .child(render_output_test_field(cx))
            .child(render_camera_test_field(cx));

        // Online peers ready to call
        let peers_section = v_flex()
            .p_5()
            .gap_3()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(cx.theme().foreground)
                    .child(format!("Контакты онлайн для звонка ({})", online_contacts.len())),
            );

        let peers_content = if online_contacts.is_empty() {
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("В данный момент нет доступных контактов в сети.")
                .into_any_element()
        } else {
            let mut list = v_flex().gap_2();
            for contact in online_contacts {
                let peer_id = contact.endpoint_id;
                let name = if !contact.display_name.trim().is_empty() {
                    contact.display_name.clone()
                } else {
                    format!("Узел {}", &peer_id.to_string()[..8])
                };

                list = list.child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .p_2p5()
                        .rounded(cx.theme().radius)
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(cx.theme().tokens.sidebar)
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(
                                    div()
                                        .size(px(8.))
                                        .rounded_full()
                                        .bg(cx.theme().chart_bullish),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(cx.theme().foreground)
                                        .child(name),
                                ),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    Button::new(format!("voice-call-{}", peer_id))
                                        .ghost()
                                        .small()
                                        .icon(IconName::Phone)
                                        .label("Голос")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.dispatch(
                                                Intent::StartChatWithContact(peer_id),
                                                window,
                                                cx,
                                            );
                                            this.dispatch(
                                                Intent::StartCall { video: false },
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    Button::new(format!("video-call-{}", peer_id))
                                        .ghost()
                                        .small()
                                        .icon(IconName::Video)
                                        .label("Видео")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.dispatch(
                                                Intent::StartChatWithContact(peer_id),
                                                window,
                                                cx,
                                            );
                                            this.dispatch(
                                                Intent::StartCall { video: true },
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        ),
                );
            }
            list.into_any_element()
        };

        let body = v_flex()
            .id("calls-body-scroll")
            .flex_1()
            .p_6()
            .gap_6()
            .overflow_y_scroll()
            .child(call_card)
            .child(peers_section.child(peers_content))
            .child(lab_card);

        v_flex()
            .id("calls-page-container")
            .size_full()
            .bg(cx.theme().background)
            .child(header)
            .child(body)
            .into_any_element()
    }
}
