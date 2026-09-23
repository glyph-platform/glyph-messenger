use glyph_core::ChatKind;
use gpui_kit::assets::IconName;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::{Context, IntoElement, ParentElement, Styled, div, prelude::*, px};

use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn render_chat_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(active_chat) = self.active_chat() else {
            return div().into_any_element();
        };

        let title = active_chat.title.clone();
        let is_direct = active_chat.kind == ChatKind::Direct;
        let is_peer_online = if is_direct {
            active_chat.members.iter().any(|m| self.online.contains(m))
        } else {
            false
        };
        let member_count = active_chat.members.len().max(1);

        let subtitle_el = if let Some(typing) = &self.typing {
            div()
                .text_xs()
                .text_color(cx.theme().primary)
                .font_medium()
                .child(typing.clone())
                .into_any_element()
        } else if is_direct {
            h_flex()
                .gap_1()
                .items_center()
                .child(div().size(px(6.)).rounded_full().bg(if is_peer_online {
                    cx.theme().chart_bullish
                } else {
                    cx.theme().muted_foreground
                }))
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child(
                    if is_peer_online { "В сети · MLS" } else { "Не в сети · MLS" },
                ))
                .into_any_element()
        } else {
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(format!("{member_count} участников · MLS"))
                .into_any_element()
        };

        h_flex()
            .h(px(56.))
            .px_4()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                h_flex()
                    .id("chat-header-user")
                    .gap_3()
                    .items_center()
                    .when(is_direct, |this_el| {
                        this_el.cursor_pointer().hover(|s| s.opacity(0.8)).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.open_peer_profile(window, cx);
                            }),
                        )
                    })
                    .child(Avatar::new().name(title.clone()).small())
                    .child(
                        v_flex()
                            .child(div().text_sm().font_semibold().child(title))
                            .child(subtitle_el),
                    ),
            )
            .when(is_direct, |el| {
                el.child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .child(
                            Button::new("peer-profile")
                                .ghost()
                                .small()
                                .icon(IconName::User)
                                .tooltip("Профиль собеседника")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_peer_profile(window, cx);
                                })),
                        )
                        .child(
                            Button::new("call")
                                .ghost()
                                .small()
                                .icon(IconName::Phone)
                                .tooltip(if self.call.is_idle() {
                                    "Голосовой звонок (Ctrl+Shift+E)"
                                } else {
                                    "Показать окно звонка"
                                })
                                .on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.start_call(false, cx)
                                    }),
                                ),
                        )
                        .child(
                            Button::new("video")
                                .ghost()
                                .small()
                                .icon(IconName::Video)
                                .tooltip(if self.call.is_idle() {
                                    "Видеозвонок"
                                } else {
                                    "Показать окно звонка"
                                })
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.start_call(true, cx)),
                                ),
                        ),
                )
            })
            .into_any_element()
    }
}
