use glyph_core::{ContactRecord, EndpointId, PresenceStatus};
use gpui::{
    App, ClipboardItem, Context, EventEmitter, FocusHandle, IntoElement, ParentElement, Render,
    Styled, Window, div, prelude::*, px,
};
use gpui_transit::NavFocusable;
use lawn_ui::IconName;
use lawn_ui::avatar::Avatar;
use lawn_ui::button::Button;
use lawn_ui::{ActiveTheme, StyledExt, WindowExt, h_flex, v_flex};

use super::InspectorOutput;

pub struct PeerProfileView {
    pub contact: Option<ContactRecord>,
    pub peer_id: EndpointId,
    pub display_name: String,
    pub bio: String,
    pub custom_status: String,
    pub relay_url: Option<String>,
    pub presence: PresenceStatus,
    pub last_seen_ms: u64,
    pub media: Option<gpui::Entity<super::SharedMediaView>>,
    pub focus_handle: FocusHandle,
}

impl PeerProfileView {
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
            media: None,
            focus_handle: cx.focus_handle(),
        }
    }
}

impl EventEmitter<InspectorOutput> for PeerProfileView {}

impl NavFocusable for PeerProfileView {
    fn focus_handle(&self, _cx: &App) -> Option<FocusHandle> {
        Some(self.focus_handle.clone())
    }
}

impl Render for PeerProfileView {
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

        v_flex()
            .w_full()
            .p_4()
            .gap_4()
            // Top card with Avatar and basic info
            .child(
                v_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .py_2()
                    .child(Avatar::new().name(self.display_name.clone()).size(px(64.)))
                    .child(
                        div()
                            .text_lg()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child(self.display_name.clone()),
                    )
                    .child(
                        h_flex()
                            .gap_1_5()
                            .items_center()
                            .child(div().size(px(8.)).rounded_full().bg(presence_color))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(presence_text),
                            ),
                    ),
            )
            // Action quick buttons
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        Button::new("inspector-direct-chat")
                            .primary()
                            .small()
                            .icon(IconName::MessageSquare)
                            .label("Сообщение")
                            .flex_1()
                            .on_click(cx.listener(move |_this, _, _window, cx| {
                                cx.emit(InspectorOutput::StartDirectChat(peer_id));
                            })),
                    )
                    .child(
                        Button::new("inspector-secret-chat")
                            .outline()
                            .small()
                            .icon(IconName::Lock)
                            .label("P2P чат")
                            .flex_1()
                            .on_click(cx.listener(move |_this, _, _window, cx| {
                                cx.emit(InspectorOutput::StartSecretChat(peer_id));
                            })),
                    ),
            )
            // Custom status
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
            // Bio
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
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().foreground)
                                .child(self.bio.clone()),
                        ),
                )
            })
            // Endpoint ID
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
                                    .flex_1()
                                    .min_w_0()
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
                                        window.push_notification("Endpoint ID скопирован", cx);
                                    }),
                            ),
                    ),
            )
            // Relay URL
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
            })
            // Delete contact button if contact exists
            .when(has_contact, |el| {
                el.child(
                    Button::new("inspector-delete-contact")
                        .danger()
                        .outline()
                        .small()
                        .w_full()
                        .icon(IconName::Trash)
                        .label("Удалить контакт")
                        .on_click(cx.listener(move |_this, _, window, cx| {
                            window.push_notification("Контакт удален", cx);
                            cx.emit(InspectorOutput::DeleteContact(peer_id));
                        })),
                )
            })
            .when_some(self.media.clone(), |el, media| el.child(media))
    }
}
