use std::collections::HashSet;

use glyph_core::{ChatRecord, ContactRecord, EndpointId, PresenceStatus};
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::badge::Badge;
use gpui_kit::component::{ActiveTheme, StyledExt, h_flex, v_flex};
use gpui_kit::{
    App, Context, EventEmitter, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, Window, div, px, prelude::*,
};
use gpui_mvi_nav::NavFocusable;

use super::InspectorOutput;

pub struct GroupInfoView {
    pub chat: ChatRecord,
    pub contacts: Vec<ContactRecord>,
    pub online_set: HashSet<EndpointId>,
    pub my_id: Option<EndpointId>,
    pub focus_handle: FocusHandle,
}

impl GroupInfoView {
    pub fn new(
        chat: ChatRecord,
        contacts: Vec<ContactRecord>,
        online_set: HashSet<EndpointId>,
        my_id: Option<EndpointId>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            chat,
            contacts,
            online_set,
            my_id,
            focus_handle: cx.focus_handle(),
        }
    }
}

impl EventEmitter<InspectorOutput> for GroupInfoView {}

impl NavFocusable for GroupInfoView {
    fn focus_handle(&self, _cx: &App) -> Option<FocusHandle> {
        Some(self.focus_handle.clone())
    }
}

impl Render for GroupInfoView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.chat.title.clone();
        let members = self.chat.members.clone();
        let member_count = members.len();
        let contacts = &self.contacts;
        let online_set = &self.online_set;
        let my_id = self.my_id;

        v_flex()
            .w_full()
            .p_4()
            .gap_4()
            // Group header card
            .child(
                v_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .py_2()
                    .child(Avatar::new().name(title.clone()).size(px(64.)))
                    .child(
                        div()
                            .text_lg()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child(title),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(cx.theme().radius)
                                    .bg(cx.theme().muted)
                                    .text_color(cx.theme().foreground)
                                    .child(match self.chat.chat_type {
                                        glyph_core::ChatType::CloudDirect => "Direct",
                                        glyph_core::ChatType::CloudGroup => "MLS Group",
                                        glyph_core::ChatType::P2PSecret => "P2P Secret",
                                    }),
                            )
                            .child(Badge::new().count(member_count)),
                    ),
            )
            // Members section
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().muted_foreground)
                            .child("Участники"),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .children(members.into_iter().map(|member_id| {
                                let contact = contacts.iter().find(|c| c.endpoint_id == member_id);
                                let name = contact
                                    .map(|c| c.display_name.clone())
                                    .unwrap_or_else(|| member_id.fmt_short());
                                let is_online = online_set.contains(&member_id)
                                    || contact
                                        .map(|c| c.presence == PresenceStatus::Online)
                                        .unwrap_or(false);
                                let is_me = my_id == Some(member_id);
                                let member_el_id: gpui_kit::SharedString =
                                    format!("inspector-member-{}", member_id).into();

                                div()
                                    .id(member_el_id)
                                    .p_2()
                                    .rounded(cx.theme().radius)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(cx.theme().muted.opacity(0.4)))
                                    .on_click(cx.listener(move |_this, _, _window, cx| {
                                        cx.emit(InspectorOutput::OpenPeerProfile(member_id));
                                    }))
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                h_flex()
                                                    .gap_2()
                                                    .items_center()
                                                    .child(Avatar::new().name(name.clone()).size(px(32.)))
                                                    .child(
                                                        v_flex()
                                                            .gap_0p5()
                                                            .child(
                                                                div()
                                                                    .text_sm()
                                                                    .font_medium()
                                                                    .text_color(cx.theme().foreground)
                                                                    .child(name),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(cx.theme().muted_foreground)
                                                                    .child(member_id.fmt_short()),
                                                            ),
                                                    ),
                                            )
                                            .child(
                                                h_flex()
                                                    .gap_1_5()
                                                    .items_center()
                                                    .when(is_me, |h| {
                                                        h.child(
                                                            div()
                                                                .text_xs()
                                                                .px_1p5()
                                                                .py_0p5()
                                                                .rounded(cx.theme().radius)
                                                                .bg(cx.theme().muted)
                                                                .text_color(cx.theme().muted_foreground)
                                                                .child("Вы"),
                                                        )
                                                    })
                                                    .child(
                                                        div()
                                                            .size(px(7.))
                                                            .rounded_full()
                                                            .bg(if is_online {
                                                                cx.theme().chart_bullish
                                                            } else {
                                                                cx.theme().muted_foreground
                                                            }),
                                                    ),
                                            ),
                                    )
                            })),
                    ),
            )
    }
}
