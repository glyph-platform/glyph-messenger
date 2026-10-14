use std::collections::HashSet;

use glyph_core::{ChatRecord, ContactRecord, EndpointId, PresenceStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::badge::Badge;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::{
    App, ClipboardItem, Context, EventEmitter, FocusHandle, IntoElement, ParentElement, Render,
    Styled, Window, div, prelude::*, px,
};
use gpui_mvi_nav::NavFocusable;

use super::host::DialogOutput;
use super::modal_card::modal_card;

pub struct GroupInfoModal {
    pub chat: ChatRecord,
    pub contacts: Vec<ContactRecord>,
    pub online_set: HashSet<EndpointId>,
    pub my_id: Option<EndpointId>,
    pub focus_handle: FocusHandle,
}

impl GroupInfoModal {
    pub fn new(
        chat: ChatRecord,
        contacts: Vec<ContactRecord>,
        online_set: HashSet<EndpointId>,
        my_id: Option<EndpointId>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self { chat, contacts, online_set, my_id, focus_handle: cx.focus_handle() }
    }
}

impl EventEmitter<DialogOutput> for GroupInfoModal {}

impl NavFocusable for GroupInfoModal {
    fn focus_handle(&self, _cx: &App) -> Option<FocusHandle> {
        Some(self.focus_handle.clone())
    }
}

impl Render for GroupInfoModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.chat.title.clone();
        let members = self.chat.members.clone();
        let member_count = members.len();
        let contacts = &self.contacts;
        let online_set = &self.online_set;
        let my_id = self.my_id;

        modal_card(cx)
            .child(
                DialogHeader::new().child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(Avatar::new().name(title.clone()).size(px(40.)))
                        .child(v_flex().gap_0p5().child(DialogTitle::new().child(title)).child(
                            DialogDescription::new().child(format!(
                                "{member_count} участников · Сквозное шифрование MLS"
                            )),
                        )),
                ),
            )
            .child(
                v_flex()
                    .gap_3()
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("УЧАСТНИКИ ГРУППЫ"),
                            )
                            .child(Badge::new().count(member_count)),
                    )
                    .child(
                        v_flex()
                            .id("group-members-scroll")
                            .gap_1()
                            .max_h(px(260.))
                            .overflow_y_scroll()
                            .children(members.iter().map(|&endpoint| {
                                let is_me = Some(endpoint) == my_id;
                                let contact = contacts.iter().find(|c| c.endpoint_id == endpoint);
                                let display_name = if is_me {
                                    "Вы".to_string()
                                } else {
                                    contact
                                        .map(|c| c.display_name.clone())
                                        .unwrap_or_else(|| endpoint.fmt_short())
                                };
                                let is_online = is_me || online_set.contains(&endpoint);
                                let presence = if is_me {
                                    PresenceStatus::Online
                                } else if is_online {
                                    contact.map(|c| c.presence).unwrap_or(PresenceStatus::Online)
                                } else {
                                    PresenceStatus::Offline
                                };
                                let (presence_color, presence_label) = match presence {
                                    PresenceStatus::Online => (cx.theme().chart_bullish, "В сети"),
                                    PresenceStatus::Busy => (cx.theme().danger, "Занят"),
                                    PresenceStatus::Away => (cx.theme().warning, "Отошёл"),
                                    PresenceStatus::Offline => {
                                        (cx.theme().muted_foreground, "Не в сети")
                                    }
                                };
                                let ep_full = endpoint.to_string();

                                h_flex()
                                    .id(format!("member-row-{}", endpoint.fmt_short()))
                                    .gap_2()
                                    .items_center()
                                    .justify_between()
                                    .p_2()
                                    .rounded(cx.theme().radius)
                                    .hover(|s| s.bg(cx.theme().muted.opacity(0.4)))
                                    .child(
                                        h_flex()
                                            .gap_2_5()
                                            .items_center()
                                            .child(Avatar::new().name(display_name.clone()).small())
                                            .child(
                                                v_flex()
                                                    .child(
                                                        h_flex()
                                                            .gap_1_5()
                                                            .items_center()
                                                            .child(
                                                                div()
                                                                    .text_sm()
                                                                    .font_medium()
                                                                    .child(display_name),
                                                            )
                                                            .when(is_me, |el| {
                                                                el.child(
                                                                    div()
                                                                        .text_xs()
                                                                        .text_color(
                                                                            cx.theme()
                                                                                .muted_foreground,
                                                                        )
                                                                        .child("(вы)"),
                                                                )
                                                            }),
                                                    )
                                                    .child(
                                                        h_flex()
                                                            .gap_1()
                                                            .items_center()
                                                            .child(
                                                                div()
                                                                    .size(px(5.))
                                                                    .rounded_full()
                                                                    .bg(presence_color),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(presence_color)
                                                                    .child(presence_label),
                                                            ),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        Button::new(format!("copy-ep-{}", endpoint.fmt_short()))
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::Copy)
                                            .tooltip("Скопировать ID участника")
                                            .on_click(move |_, window, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    ep_full.clone(),
                                                ));
                                                window.push_notification(
                                                    "Endpoint ID скопирован",
                                                    cx,
                                                );
                                            }),
                                    )
                            })),
                    ),
            )
            .child(DialogFooter::new().child(
                Button::new("group-info-close").primary().label("Закрыть").on_click(cx.listener(
                    |_this, _, _, cx| {
                        cx.emit(DialogOutput::Close);
                    },
                )),
            ))
    }
}
