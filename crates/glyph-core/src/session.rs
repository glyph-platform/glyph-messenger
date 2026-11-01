//! Composition root for the headless application and its capability adapters.

mod attachments;
mod backup;
mod calls;
mod delivery;
mod identity;
mod messaging;
mod runtime;
mod transport;

use attachments::*;
use backup::*;
use calls::*;
use delivery::*;
use identity::*;
use messaging::*;
use runtime::*;

pub use attachments::{downloads_glyph_dir, is_image_attachment};
use glyph_domain::{attachments::AttachmentPort, calls::CallPort, delivery::DeliveryPort};

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyph_crypto::{Identity, IdentityExt, MlsEngine, MlsPlaintext};
use glyph_net::{NetEvent, Node, NodeConfig};
use glyph_protocol::{
    Attachment, BlobHash, CallId, CallMedia, ChatId, EndpointId, InviteTicket, MessageId, Payload,
    PresenceStatus, ReceiptKind, SharedMediaTrack, unix_now_ms,
};
use glyph_store::{
    ChatKind, ChatRecord, ContactRecord, MessageRecord, MessageStatus, Profile, Store,
};
use glyph_sync::{SyncClient, SyncConfig, SyncEvent, SyncState};
use tokio::sync::mpsc;
use tracing::{info, warn};

use crate::error::{CoreError, Result};
use crate::events::{
    AppCommand, AppEvent, CallPhase, ImportReport, SharedMediaPhase, StoreBackupData,
};

pub struct Session {
    pub events: async_channel::Receiver<AppEvent>,
    pub video_frames: async_channel::Receiver<glyph_net::VideoFrame>,
    cmd_tx: mpsc::Sender<AppCommand>,
    pub endpoint_id: EndpointId,
    pub data_dir: PathBuf,
    queries: crate::ReadModel,
    #[cfg(test)]
    store: Store,
}

impl Session {
    pub async fn start(display_name: Option<String>) -> Result<Self> {
        Self::start_with_dir(data_dir(), display_name).await
    }

    pub async fn start_with_dir(data_dir: PathBuf, display_name: Option<String>) -> Result<Self> {
        Self::start_with_dir_and_ticket(data_dir, display_name, None).await
    }

    /// Start with a saved server ticket without mutating the process environment.
    /// An explicit GLYPH_SERVER_TICKET still takes precedence over preferences.
    pub async fn start_with_server_ticket(
        display_name: Option<String>,
        server_ticket: String,
    ) -> Result<Self> {
        Self::start_with_dir_and_ticket(data_dir(), display_name, Some(server_ticket)).await
    }

    async fn start_with_dir_and_ticket(
        data_dir: PathBuf,
        display_name: Option<String>,
        server_ticket: Option<String>,
    ) -> Result<Self> {
        std::fs::create_dir_all(&data_dir).map_err(|e| CoreError::Other(e.to_string()))?;

        // Open database first to acquire exclusive lock and detect another running instance
        let store = Store::open(&data_dir.join("glyph.redb"))?;
        let identity = Identity::load_or_create(&data_dir.join("identity.key"))?;
        let mls = MlsEngine::open(&data_dir.join("mls"), identity.endpoint_id())?;
        let _ = store.reset_all_contacts_presence();
        if let Some(name) = display_name {
            store.set_display_name(&name)?;
        }
        let profile = store.profile()?;

        let custom_relays = {
            let mut list = Vec::new();
            if let Ok(raw) = std::fs::read_to_string(data_dir.join("settings.json")) {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                    if let Some(r_arr) = val
                        .get("fallback_relays")
                        .or_else(|| val.get("relay_servers"))
                        .and_then(|v| v.as_array())
                    {
                        for item in r_arr {
                            if let Some(s) = item.as_str() {
                                let trimmed = s.trim();
                                if !trimmed.is_empty() {
                                    list.push(trimmed.to_string());
                                }
                            }
                        }
                    } else if let Some(r_str) = val.get("custom_relays").and_then(|v| v.as_str()) {
                        for part in r_str.split(|c| c == ',' || c == ';' || c == '\n' || c == ' ') {
                            let trimmed = part.trim();
                            if !trimmed.is_empty() {
                                list.push(trimmed.to_string());
                            }
                        }
                    }
                }
            }
            if list.is_empty() {
                list = glyph_net::relay::DEFAULT_RELAYS.iter().map(|s| s.to_string()).collect();
            }
            list
        };

        let node = Node::start(NodeConfig {
            identity: identity.clone(),
            display_name: profile.display_name.clone(),
            data_dir: data_dir.clone(),
            relay_urls: custom_relays,
        })
        .await?;

        if let Ok(contacts) = store.contacts() {
            for c in contacts {
                node.update_peer_addr(c.endpoint_id, c.relay_url.clone(), c.addrs.clone());
                if !c.addrs.is_empty() || c.relay_url.is_some() {
                    let ticket = glyph_protocol::InviteTicket::unsigned(
                        c.endpoint_id,
                        c.relay_url,
                        c.addrs,
                        c.display_name,
                    );
                    let _ = node.connect_ticket(ticket).await;
                }
            }
        }

        let (app_tx, app_rx) = async_channel::bounded(256);
        let (cmd_tx, cmd_rx) = mpsc::channel(64);
        let endpoint_id = node.endpoint_id;

        let server_target = resolve_server_target(
            std::env::var("GLYPH_SERVER_TICKET").ok(),
            server_ticket,
            std::env::var("GLYPH_SERVER_URL").ok(),
        );
        let sync_client = Arc::new(SyncClient::new(
            node.endpoint.clone(),
            identity.clone(),
            profile.display_name.clone(),
            SyncConfig {
                server_target,
                device_id: node.endpoint_id,
                poll_interval: std::time::Duration::from_millis(1500),
            },
        ));
        let (sync_tx, sync_rx) = async_channel::bounded(128);
        let _sync_handle = sync_client.clone().spawn_worker(store.clone(), sync_tx);

        let video_frames = node.video_frames.clone();

        let mut store_sub = store.subscribe();
        let store_app_tx = app_tx.clone();
        let lag_store = store.clone();
        tokio::spawn(async move {
            loop {
                match store_sub.recv().await {
                    Ok(event) => {
                        if store_app_tx.send(AppEvent::Store(event)).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(missed)) => {
                        warn!(missed, "store subscriber lagged; invalidating all projections");
                        if store_app_tx
                            .send(AppEvent::Store(glyph_store::StoreEvent::ChatsChanged))
                            .await
                            .is_err()
                        {
                            break;
                        }
                        if let Ok(chats) = lag_store.chats() {
                            for chat in chats {
                                if store_app_tx
                                    .send(AppEvent::Store(
                                        glyph_store::StoreEvent::MessagesChanged {
                                            chat_id: chat.id,
                                        },
                                    ))
                                    .await
                                    .is_err()
                                {
                                    return;
                                }
                            }
                        }
                        if let Ok(contacts) = lag_store.contacts() {
                            let _ = store_app_tx.send(AppEvent::Contacts(contacts)).await;
                        }
                        if let Ok(profile) = lag_store.profile() {
                            let _ = store_app_tx.send(AppEvent::Profile(profile)).await;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });

        tokio::spawn(run(RunState {
            identity: IdentityContext { signer: identity, profile },
            messaging: MessagingContext { mls, key_packages: HashMap::new(), active_chat: None },
            delivery: DeliveryContext {
                #[cfg(test)]
                cloud_capture: None,
                #[cfg(test)]
                direct_capture: None,
                node,
                connected_peers: HashSet::new(),
                sync_client,
                sync_rx,
            },
            calls: CallsContext {
                default_muted: false,
                default_camera_off: false,
                initially_muted: false,
                phase: CallPhase::Idle,
                participants: Vec::new(),
                shared_media: SharedMediaPhase::Idle,
                current_media: None,
            },
            attachments: AttachmentContext { data_dir: data_dir.clone() },
            store: store.clone(),
            app_tx,
            cmd_rx,
        }));

        Ok(Self {
            events: app_rx,
            video_frames,
            cmd_tx,
            endpoint_id,
            data_dir,
            queries: crate::queries::new(store.clone()),
            #[cfg(test)]
            store,
        })
    }

    pub fn commands(&self) -> mpsc::Sender<AppCommand> {
        self.cmd_tx.clone()
    }

    /// Read-only application queries. All mutations go through `commands()`.
    pub fn queries(&self) -> crate::ReadModel {
        self.queries.clone()
    }
}

fn resolve_server_target(
    environment_ticket: Option<String>,
    saved_ticket: Option<String>,
    environment_url: Option<String>,
) -> String {
    environment_ticket
        .or_else(|| saved_ticket.filter(|ticket| !ticket.trim().is_empty()))
        .or(environment_url)
        .unwrap_or_default()
}

pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("GLYPH_DATA_DIR") {
        return PathBuf::from(dir);
    }
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("glyph")
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod cloud_security_tests;
