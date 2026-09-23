use std::collections::HashMap;
use std::sync::Arc;

use glyph_crypto::verify_envelope;
use glyph_protocol::{ChatId, EndpointId};
use iroh_gossip::api::Event;
use iroh_gossip::{Gossip, TopicId};
use n0_future::StreamExt;
use tokio::sync::Mutex;
use tracing::{debug, info, warn};

use crate::addr::iroh_id;
use crate::error::{NetError, Result};
use crate::events::NetEvent;

#[derive(Clone)]
pub struct GossipRooms {
    gossip: Gossip,
    events: async_channel::Sender<NetEvent>,
    senders: Arc<Mutex<HashMap<ChatId, iroh_gossip::api::GossipSender>>>,
}

impl GossipRooms {
    pub fn new(gossip: Gossip, events: async_channel::Sender<NetEvent>) -> Self {
        Self { gossip, events, senders: Arc::new(Mutex::new(HashMap::new())) }
    }

    pub async fn join(&self, chat_id: ChatId, bootstrap: Vec<EndpointId>) -> Result<()> {
        if self.senders.lock().await.contains_key(&chat_id) {
            return Ok(());
        }
        let topic = TopicId::from_bytes(chat_id.0);
        let mut peers = Vec::new();
        for id in bootstrap {
            peers.push(iroh_id(id)?);
        }
        info!(?chat_id, peers = peers.len(), "joining gossip topic");
        let (sender, mut receiver) = self
            .gossip
            .subscribe(topic, peers)
            .await
            .map_err(|e| NetError::Other(e.to_string()))?
            .split();
        self.senders.lock().await.insert(chat_id, sender);
        let events = self.events.clone();
        let senders = self.senders.clone();
        tokio::spawn(async move {
            let _ = events.send(NetEvent::GossipJoined { chat_id }).await;
            while let Some(event) = receiver.next().await {
                match event {
                    Ok(Event::Received(msg)) => match verify_envelope(&msg.content) {
                        Ok(envelope) => {
                            let packed = msg.content.to_vec();
                            let _ = events
                                .send(NetEvent::Incoming { envelope, packed, via_gossip: true })
                                .await;
                        }
                        Err(err) => warn!(%err, "invalid gossip envelope"),
                    },
                    Ok(_) => {}
                    Err(err) => {
                        debug!(%err, "gossip receiver ended");
                        break;
                    }
                }
            }
            senders.lock().await.remove(&chat_id);
        });
        Ok(())
    }

    pub async fn broadcast(&self, chat_id: ChatId, packed: Vec<u8>) -> Result<()> {
        let senders = self.senders.lock().await;
        let sender = senders.get(&chat_id).ok_or(NetError::NotConnected)?;
        sender.broadcast(packed.into()).await.map_err(|e| NetError::Other(e.to_string()))?;
        Ok(())
    }
}
