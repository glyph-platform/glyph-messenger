use glyph_core::CallPhase;
use lawn_ui::IconName;
use lawn_ui::button::Button;
use lawn_ui::{ActiveTheme, Icon, StyledExt, h_flex};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, div, prelude::*, px};

use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn render_call_indicator(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.state().call.is_idle() {
            return div().into_any_element();
        }
        let peer_name = self
            .state()
            .call
            .peer()
            .map(|peer| {
                self.state()
                    .contacts
                    .iter()
                    .find(|c| c.endpoint_id == peer)
                    .map(|c| c.display_name.clone())
                    .unwrap_or_else(|| peer.fmt_short())
            })
            .unwrap_or_default();

        let call_m = self.store.call_model.read(cx);
        let is_local_screen = call_m.is_screen_sharing;
        let is_remote_screen = call_m.remote_is_screen_sharing;
        let is_active = matches!(self.state().call, CallPhase::Active { .. });
        let is_incoming = matches!(self.state().call, CallPhase::Incoming { .. });

        let status_desc = if is_incoming {
            format!("Входящий звонок от {peer_name}")
        } else if is_local_screen {
            format!("Демонстрация экрана для {peer_name}")
        } else if is_remote_screen {
            format!("{peer_name} демонстрирует экран")
        } else if is_active {
            format!("Разговор с {peer_name}")
        } else {
            format!("Вызов {peer_name}…")
        };

        let icon_name = if is_local_screen || is_remote_screen {
            IconName::ScreenShare
        } else if self.state().call.is_video() {
            IconName::Video
        } else {
            IconName::Phone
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
                    .child(Icon::new(icon_name).small().text_color(cx.theme().primary))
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
