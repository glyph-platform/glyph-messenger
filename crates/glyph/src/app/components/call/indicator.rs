use glyph_core::CallPhase;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, StyledExt, h_flex};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, Styled, div, prelude::*, px};

use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn render_call_indicator(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.call.is_idle() {
            return div().into_any_element();
        }
        let peer_name = self
            .call
            .peer()
            .map(|peer| {
                self.contacts
                    .iter()
                    .find(|c| c.endpoint_id == peer)
                    .map(|c| c.display_name.clone())
                    .unwrap_or_else(|| peer.fmt_short())
            })
            .unwrap_or_default();

        let is_video = self.call.is_video();
        let is_active = matches!(self.call, CallPhase::Active { .. });
        let is_incoming = matches!(self.call, CallPhase::Incoming { .. });

        let status_desc = if is_incoming {
            format!("Входящий звонок от {peer_name}")
        } else if is_active {
            format!("Разговор с {peer_name}")
        } else {
            format!("Вызов {peer_name}…")
        };

        div()
            .absolute()
            .top(px(44.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                h_flex()
                    .gap_3()
                    .px_4()
                    .py_2()
                    .items_center()
                    .rounded_xl()
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().popover)
                    .text_color(cx.theme().popover_foreground)
                    .shadow_lg()
                    .child(
                        Icon::new(if is_video { IconName::Video } else { IconName::Phone })
                            .small()
                            .text_color(cx.theme().primary),
                    )
                    .child(div().text_sm().font_medium().child(status_desc))
                    .child(
                        Button::new("focus_call_btn")
                            .outline()
                            .small()
                            .label("Окно звонка")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.dispatch_no_win(crate::app::mvi::Intent::FocusCallWindow, cx);
                            })),
                    )
                    .when(is_incoming, |el| {
                        el.child(
                            Button::new("accept_quick_btn")
                                .primary()
                                .small()
                                .icon(IconName::Phone)
                                .label("Ответить")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dispatch_no_win(crate::app::mvi::Intent::AcceptCall, cx);
                                })),
                        )
                        .child(
                            Button::new("reject_quick_btn")
                                .danger()
                                .small()
                                .icon(IconName::PhoneOff)
                                .label("Отклонить")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dispatch_no_win(crate::app::mvi::Intent::RejectCall, cx);
                                })),
                        )
                    })
                    .when(!is_incoming, |el| {
                        el.child(
                            Button::new("hangup_quick_btn")
                                .danger()
                                .small()
                                .icon(IconName::PhoneOff)
                                .label("Завершить")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dispatch_no_win(crate::app::mvi::Intent::HangupCall, cx);
                                })),
                        )
                    }),
            )
            .into_any_element()
    }
}
