use std::path::PathBuf;

use glyph_core::{CallPhase, EndpointId};
use gpui::{AppContext, Context, Window, prelude::*};

use crate::app::features::inspector::shared_media::SharedMediaItem;
use crate::app::features::inspector::{
    GroupInfoView, InspectorHost, InspectorOutput, PeerProfileView, SharedMediaView,
};
use crate::app::mvi::Intent;
use crate::app::routes::InspectorRoute;
use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn open_inspector_route(
        &mut self,
        route: InspectorRoute,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let contacts = self.store.state.contacts.clone();
        let chats = self.store.state.chats.clone();
        let online_set = self.store.state.online.clone();
        let my_id = self.store.state.endpoint_id;
        let media_map = self.store.state.media.clone();
        let shared_media_call_chat = match &self.store.state.call {
            CallPhase::Active { chat_id, .. } => Some(*chat_id),
            _ => None,
        };
        let shared_media_session_chat = match &self.store.state.shared_media_session {
            glyph_core::SharedMediaPhase::Active { chat_id, .. } => Some(*chat_id),
            _ => None,
        };
        let shared_media_invite_allowed =
            self.store.state.call.is_idle() && self.store.state.shared_media_session.is_idle();
        let shared_media_items = match &route {
            InspectorRoute::SharedMedia(chat_id) => self
                .store
                .queries
                .messages(*chat_id, 500)
                .unwrap_or_default()
                .into_iter()
                .flat_map(|message| message.attachments)
                .filter_map(|attachment| {
                    media_map.get(&attachment.blob_hash.0).cloned().map(|path| SharedMediaItem {
                        hash: attachment.blob_hash.0,
                        name: attachment.name,
                        mime: attachment.mime,
                        path,
                    })
                })
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        };
        let shared_media_commands = self.store.commands.clone();

        self.store.inspector_stack.push_and_focus_in(
            route,
            window,
            cx,
            move |route, _window, cx| match route {
                InspectorRoute::PeerProfile(peer) => {
                    let contact = contacts.iter().find(|c| c.endpoint_id == *peer).cloned();
                    let is_online = online_set.contains(peer);
                    let child = cx.new(|cx| PeerProfileView::new(*peer, contact, is_online, cx));
                    InspectorHost::peer_profile(child, cx)
                }
                InspectorRoute::GroupInfo(chat_id) => {
                    let chat =
                        chats.iter().find(|c| c.id == *chat_id).cloned().unwrap_or_else(|| {
                            glyph_core::ChatRecord {
                                id: *chat_id,
                                title: "Группа".into(),
                                chat_type: glyph_core::ChatType::P2PGroup,
                                kind: glyph_core::ChatKind::Group,
                                peer: None,
                                members: vec![],
                                created_ms: 0,
                                last_message_ms: 0,
                                last_preview: String::new(),
                                unread: 0,
                                last_seq_id: 0,
                            }
                        });
                    let child =
                        cx.new(|cx| GroupInfoView::new(chat, contacts, online_set, my_id, cx));
                    InspectorHost::group_info(child, cx)
                }
                InspectorRoute::SharedMedia(chat_id) => {
                    let chat_is_direct = chats.iter().any(|chat| {
                        chat.id == *chat_id && chat.kind == glyph_core::ChatKind::Direct
                    });
                    let child = cx.new(|cx| {
                        SharedMediaView::new(
                            *chat_id,
                            shared_media_call_chat == Some(*chat_id)
                                || shared_media_session_chat == Some(*chat_id),
                            shared_media_invite_allowed && chat_is_direct,
                            shared_media_items,
                            shared_media_commands,
                            cx,
                        )
                    });
                    InspectorHost::shared_media(child, cx)
                }
            },
            |this, _child, output, window, cx| {
                this.handle_inspector_output(output, window, cx);
            },
        );
    }

    pub fn handle_inspector_output(
        &mut self,
        output: &InspectorOutput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match output {
            InspectorOutput::Close => {
                self.store.inspector_stack.clear(cx);
            }
            InspectorOutput::OpenPeerProfile(peer) => {
                self.open_inspector_route(InspectorRoute::PeerProfile(*peer), window, cx);
            }
            InspectorOutput::OpenGroupInfo(chat_id) => {
                self.open_inspector_route(InspectorRoute::GroupInfo(*chat_id), window, cx);
            }
            InspectorOutput::OpenSharedMedia(chat_id) => {
                self.open_inspector_route(InspectorRoute::SharedMedia(*chat_id), window, cx);
            }
            InspectorOutput::StartDirectChat(peer) => {
                self.dispatch(Intent::StartChatWithContact(*peer), window, cx);
            }
            InspectorOutput::StartSecretChat(peer) => {
                self.dispatch(Intent::StartSecretChatWithContact(*peer), window, cx);
            }
            InspectorOutput::DeleteContact(peer) => {
                self.dispatch(Intent::DeleteContact(*peer), window, cx);
                self.store.inspector_stack.clear(cx);
            }
        }
    }

    pub fn render_inspector(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        use gpui::{IntoElement, ParentElement, Styled, div, px};
        use lawn_ui::IconName;
        use lawn_ui::button::Button;
        use lawn_ui::{ActiveTheme, StyledExt, h_flex, v_flex};

        let title = self
            .store
            .inspector_stack
            .active_entity()
            .map(|e| e.read(cx).title())
            .unwrap_or("Инспектор");
        let can_go_back = self.store.inspector_stack.can_go_back();

        v_flex()
            .id("inspector-panel")
            .size_full()
            .bg(cx.theme().background)
            .child(
                h_flex()
                    .h(px(52.))
                    .px_4()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .when(can_go_back, |h| {
                                h.child(
                                    Button::new("inspector-back")
                                        .ghost()
                                        .small()
                                        .icon(IconName::ArrowLeft)
                                        .tooltip("Назад")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.store.inspector_stack.pop_and_focus(window, cx);
                                        })),
                                )
                            })
                            .child(
                                div()
                                    .font_semibold()
                                    .text_sm()
                                    .text_color(cx.theme().foreground)
                                    .child(title),
                            ),
                    )
                    .child(
                        Button::new("inspector-close")
                            .ghost()
                            .small()
                            .icon(IconName::Close)
                            .tooltip("Закрыть")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.store.inspector_stack.clear(cx);
                                this.focus_workspace_conversation(window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .id("inspector-content-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(self.store.inspector_stack.render_active()),
            )
            .into_any_element()
    }

    #[allow(dead_code)]
    pub fn resolve_peer_info(&self, peer: EndpointId) -> (String, String, Option<PathBuf>) {
        self.store.state.resolve_peer_info(peer)
    }
}
