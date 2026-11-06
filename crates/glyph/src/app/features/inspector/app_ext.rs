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
        let media_chat = match &route {
            InspectorRoute::SharedMedia(chat_id) | InspectorRoute::GroupInfo(chat_id) => {
                Some(*chat_id)
            }
            InspectorRoute::PeerProfile(peer) => chats
                .iter()
                .filter(|chat| {
                    chat.peer == Some(*peer) && chat.kind == glyph_core::ChatKind::Direct
                })
                .max_by_key(|chat| (Some(chat.id) == self.state().active, chat.last_message_ms))
                .map(|chat| chat.id),
        };
        let media = media_chat.map(|chat_id| {
            let (control, invite) = self.shared_media_controls(chat_id);
            let items = self.shared_media_items(chat_id);
            let commands = self.store.commands.clone();
            cx.new(|cx| {
                let mut view = SharedMediaView::new(chat_id, control, invite, items, commands, cx);
                if !matches!(route, InspectorRoute::SharedMedia(_)) {
                    view.mode = super::shared_media::MediaViewMode::Attachments;
                }
                view
            })
        });

        self.store.inspector_stack.push_and_focus_in(
            route,
            window,
            cx,
            move |route, _window, cx| match route {
                InspectorRoute::PeerProfile(peer) => {
                    let contact = contacts.iter().find(|c| c.endpoint_id == *peer).cloned();
                    let is_online = online_set.contains(peer);
                    let child = cx.new(|cx| {
                        let mut profile = PeerProfileView::new(*peer, contact, is_online, cx);
                        profile.media = media;
                        profile
                    });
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
                    let child = cx.new(|cx| {
                        let mut profile = GroupInfoView::new(chat, contacts, online_set, my_id, cx);
                        profile.media = media;
                        profile
                    });
                    InspectorHost::group_info(child, cx)
                }
                InspectorRoute::SharedMedia(_) => {
                    InspectorHost::shared_media(media.expect("media route has a chat"), cx)
                }
            },
            |this, _child, output, window, cx| {
                this.handle_inspector_output(output, window, cx);
            },
        );
    }

    fn shared_media_controls(&self, chat_id: glyph_core::ChatId) -> (bool, bool) {
        let state = self.state();
        let control = matches!(&state.call, CallPhase::Active { chat_id: id, .. } if *id == chat_id)
            || matches!(&state.shared_media_session, glyph_core::SharedMediaPhase::Active { chat_id: id, .. } if *id == chat_id);
        let invite = state.call.is_idle()
            && state.shared_media_session.is_idle()
            && state
                .chats
                .iter()
                .any(|c| c.id == chat_id && c.kind == glyph_core::ChatKind::Direct);
        (control, invite)
    }

    fn shared_media_items(&self, chat_id: glyph_core::ChatId) -> Vec<SharedMediaItem> {
        let messages = self.store.queries.messages(chat_id, usize::MAX).unwrap_or_default();
        let mut items = self.collect_media_items(&messages, std::collections::HashSet::new());
        let seen = items.iter().map(|item| item.hash).collect();
        let recent: Vec<_> =
            self.state().messages.iter().filter(|m| m.chat_id == chat_id).cloned().collect();
        items.splice(0..0, self.collect_media_items(&recent, seen));
        items
    }

    fn collect_media_items(
        &self,
        messages: &[glyph_core::MessageRecord],
        mut seen: std::collections::HashSet<[u8; 32]>,
    ) -> Vec<SharedMediaItem> {
        messages
            .iter()
            .rev()
            .flat_map(|message| message.attachments.iter().map(move |a| (message.sender, a)))
            .filter(|(_, a)| seen.insert(a.blob_hash.0))
            .map(|(sender, a)| {
                let path = self
                    .state()
                    .media
                    .get(&a.blob_hash.0)
                    .filter(|p| p.is_file())
                    .cloned()
                    .or_else(|| {
                        let path =
                            self.state().data_dir.join("media").join(a.blob_hash.to_string());
                        path.is_file().then_some(path)
                    });
                SharedMediaItem {
                    hash: a.blob_hash.0,
                    name: a.name.clone(),
                    mime: a.mime.clone(),
                    path,
                    sender,
                }
            })
            .collect()
    }

    pub fn sync_shared_media_inspector(
        &self,
        event: &glyph_core::AppEvent,
        cx: &mut Context<Self>,
    ) {
        use glyph_core::AppEvent;
        let Some(host) = self.store.inspector_stack.active_entity() else { return };
        let entity = match host.read(cx) {
            InspectorHost::SharedMedia { entity, .. } => Some(entity.clone()),
            InspectorHost::PeerProfile { entity, .. } => entity.read(cx).media.clone(),
            InspectorHost::GroupInfo { entity, .. } => entity.read(cx).media.clone(),
        };
        let Some(entity) = entity else { return };
        let chat_id = entity.read(cx).chat_id;
        match event {
            AppEvent::Messages { chat_id: id, messages } if *id == chat_id => {
                self.append_shared_media(&entity, messages, cx);
            }
            AppEvent::IncomingMessage { chat_id: id, message } if *id == chat_id => {
                self.append_shared_media(&entity, std::slice::from_ref(message), cx);
            }
            AppEvent::MediaReady { hash, path } => {
                entity.update(cx, |view, cx| {
                    if let Some(item) = view.media_items.iter_mut().find(|i| i.hash == *hash) {
                        item.path = Some(path.clone());
                        cx.notify();
                    }
                });
            }
            AppEvent::Call(_) | AppEvent::SharedMedia(_) | AppEvent::Chats(_) => {
                let (control, invite) = self.shared_media_controls(chat_id);
                entity.update(cx, |view, cx| {
                    view.can_control = control;
                    view.can_invite = invite;
                    cx.notify();
                });
            }
            _ => {}
        }
    }

    fn refresh_inspector_media(&self, cx: &mut Context<Self>) {
        let Some(host) = self.store.inspector_stack.active_entity() else { return };
        let media = match host.read(cx) {
            InspectorHost::SharedMedia { entity, .. } => Some(entity.clone()),
            InspectorHost::PeerProfile { entity, .. } => entity.read(cx).media.clone(),
            InspectorHost::GroupInfo { entity, .. } => entity.read(cx).media.clone(),
        };
        if let Some(media) = media {
            let chat_id = media.read(cx).chat_id;
            let items = self.shared_media_items(chat_id);
            let (control, invite) = self.shared_media_controls(chat_id);
            media.update(cx, |view, cx| {
                view.media_items = items;
                view.can_control = control;
                view.can_invite = invite;
                cx.notify();
            });
        }
    }

    fn append_shared_media(
        &self,
        entity: &gpui::Entity<SharedMediaView>,
        messages: &[glyph_core::MessageRecord],
        cx: &mut Context<Self>,
    ) {
        if messages.iter().all(|m| m.attachments.is_empty()) {
            return;
        }
        let seen = entity.read(cx).media_items.iter().map(|i| i.hash).collect();
        let items = self.collect_media_items(messages, seen);
        if !items.is_empty() {
            entity.update(cx, |view, cx| {
                view.media_items.splice(0..0, items);
                cx.notify();
            });
        }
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
        docked: bool,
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
        use gpui_transit::NavFocusable;
        let focus = self
            .store
            .inspector_stack
            .active_entity()
            .and_then(|host| host.read(cx).focus_handle(cx));

        v_flex()
            .id("inspector-panel")
            .when(docked, |panel| panel.when_some(focus, |panel, focus| panel.track_focus(&focus)))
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
                                            this.refresh_inspector_media(cx);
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
