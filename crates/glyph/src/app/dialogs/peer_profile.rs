use glyph_core::{ContactRecord, EndpointId, PresenceStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::{
    App, ClipboardItem, Context, EventEmitter, FocusHandle, IntoElement, ParentElement, Render,
    Styled, Window, div, prelude::*, px,
};
use gpui_transit::NavFocusable;

use super::host::DialogOutput;
use super::modal_card::modal_card;

pub struct PeerProfileModal {
    pub contact: Option<ContactRecord>,
    pub peer_id: EndpointId,
    pub display_name: String,
    pub bio: String,
    pub custom_status: String,
    pub relay_url: Option<String>,
    pub presence: PresenceStatus,
    pub last_seen_ms: u64,
    pub focus_handle: FocusHandle,
}

impl PeerProfileModal {
    pub fn new(
        peer_id: EndpointId,
        contact: Option<ContactRecord>,
        is_online: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let display_name =
            contact.as_ref().map(|c| c.display_name.clone()).unwrap_or_else(|| peer_id.fmt_short());
        let bio = contact.as_ref().map(|c| c.bio.clone()).unwrap_or_default();
        let custom_status = contact.as_ref().map(|c| c.status.clone()).unwrap_or_default();
        let relay_url = contact.as_ref().and_then(|c| c.relay_url.clone());
        let presence = if is_online {
            contact.as_ref().map(|c| c.presence).unwrap_or(PresenceStatus::Online)
        } else {
            PresenceStatus::Offline
        };
        let last_seen_ms = contact.as_ref().map(|c| c.last_seen_ms).unwrap_or(0);

        Self {
            contact,
            peer_id,
            display_name,
            bio,
            custom_status,
            relay_url,
            presence,
            last_seen_ms,
            focus_handle: cx.focus_handle(),
        }
    }
}

impl EventEmitter<DialogOutput> for PeerProfileModal {}

impl NavFocusable for PeerProfileModal {
    fn focus_handle(&self, _cx: &App) -> Option<FocusHandle> {
        Some(self.focus_handle.clone())
    }
}

impl Render for PeerProfileModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (presence_color, presence_text) = match self.presence {
            PresenceStatus::Online => (cx.theme().chart_bullish, "В сети".to_string()),
            PresenceStatus::Busy => (cx.theme().danger, "Занят".to_string()),
            PresenceStatus::Away => (cx.theme().warning, "Отошёл".to_string()),
            PresenceStatus::Offline => (
                cx.theme().muted_foreground,
                crate::app::state::format_last_seen(self.last_seen_ms),
            ),
        };
        let endpoint_full = self.peer_id.to_string();
        let endpoint_full_clone = endpoint_full.clone();
        let has_contact = self.contact.is_some();
        let peer_id = self.peer_id;
        let show_custom_status = !self.custom_status.trim().is_empty()
            && !crate::app::status::UserStatus::is_generic(&self.custom_status);

        modal_card(cx)
            .child(
                DialogHeader::new().child(DialogTitle::new().child("Профиль собеседника")).child(
                    DialogDescription::new()
                        .child("Информация о контакте и параметрах MLS P2P соединения."),
                ),
            )
            .child(
                v_flex()
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .child(Avatar::new().name(self.display_name.clone()).size(px(52.)))
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_semibold()
                                            .child(self.display_name.clone()),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_1_5()
                                            .items_center()
                                            .child(
                                                div()
                                                    .size(px(7.))
                                                    .rounded_full()
                                                    .bg(presence_color),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(presence_text),
                                            ),
                                    ),
                            ),
                    )
                    .when(show_custom_status, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .p_2()
                                .rounded(cx.theme().radius)
                                .bg(cx.theme().muted.opacity(0.4))
                                .child(format!("«{}»", self.custom_status)),
                        )
                    })
                    .when(!self.bio.is_empty(), |el| {
                        el.child(
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("О себе"),
                                )
                                .child(div().text_sm().child(self.bio.clone())),
                        )
                    })
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Endpoint ID"),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .justify_between()
                                    .p_2()
                                    .rounded(cx.theme().radius)
                                    .bg(cx.theme().muted.opacity(0.3))
                                    .child(
                                        div()
                                            .text_xs()
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .child(endpoint_full),
                                    )
                                    .child(
                                        Button::new("copy-peer-endpoint")
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::Copy)
                                            .tooltip("Скопировать Endpoint ID")
                                            .on_click(move |_, window, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    endpoint_full_clone.clone(),
                                                ));
                                                window.push_notification(
                                                    "Endpoint ID скопирован",
                                                    cx,
                                                );
                                            }),
                                    ),
                            ),
                    )
                    .when_some(self.relay_url.clone(), |el, url| {
                        el.child(
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("Relay"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .p_2()
                                        .rounded(cx.theme().radius)
                                        .bg(cx.theme().muted.opacity(0.3))
                                        .child(url),
                                ),
                        )
                    }),
            )
            .child(
                DialogFooter::new()
                    .when(has_contact, |footer| {
                        footer.child(
                            Button::new("delete-peer-contact")
                                .danger()
                                .outline()
                                .label("Удалить контакт")
                                .on_click(cx.listener(move |_this, _, window, cx| {
                                    window.push_notification("Контакт удален", cx);
                                    cx.emit(DialogOutput::DeleteContact(peer_id));
                                })),
                        )
                    })
                    .child(Button::new("peer-close").primary().label("Закрыть").on_click(
                        cx.listener(|_this, _, _, cx| {
                            cx.emit(DialogOutput::Close);
                        }),
                    )),
            )
    }
}
