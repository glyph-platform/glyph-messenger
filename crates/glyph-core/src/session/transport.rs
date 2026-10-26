//! Concrete network adapter for the domain's outbound capability ports.
//!
//! The runtime owns the node lifecycle and inbound events; application handlers
//! submit delivery, call, and attachment effects through these contracts.

use super::*;

impl DeliveryPort for DeliveryContext {
    type Peer = EndpointId;
    type ChatId = ChatId;
    type Error = glyph_net::NetError;

    async fn send_direct(&self, peer: EndpointId, envelope: Vec<u8>) -> glyph_net::Result<()> {
        #[cfg(test)]
        if let Some(tx) = &self.direct_capture {
            return tx.send((peer, envelope)).await.map_err(|_| glyph_net::NetError::Closed);
        }
        self.node.send_direct(peer, envelope).await
    }

    async fn broadcast(&self, chat_id: ChatId, envelope: Vec<u8>) -> glyph_net::Result<()> {
        self.node.broadcast(chat_id, envelope).await
    }
}

impl CallPort for DeliveryContext {
    type Peer = EndpointId;
    type Error = glyph_net::NetError;

    async fn prepare_call(&self, peer: EndpointId, media: CallMedia) -> glyph_net::Result<()> {
        self.node.prepare_call(peer, media).await
    }

    async fn dial_call(&self, peer: EndpointId, media: CallMedia) -> glyph_net::Result<()> {
        self.node.dial_call(peer, media).await
    }

    async fn hangup_call(&self) -> glyph_net::Result<()> {
        self.node.hangup_call().await
    }

    async fn hangup_peer(&self, peer: EndpointId) -> glyph_net::Result<()> {
        self.node.hangup_peer(peer).await
    }

    async fn mute_call(&self, muted: bool) -> glyph_net::Result<()> {
        self.node.mute_call(muted).await
    }
}

impl AttachmentPort for DeliveryContext {
    type Peer = EndpointId;
    type Error = glyph_net::NetError;

    async fn put_blob(&self, bytes: Vec<u8>) -> glyph_net::Result<[u8; 32]> {
        self.node.put_blob(bytes).await
    }

    async fn put_blob_file(&self, path: PathBuf) -> glyph_net::Result<[u8; 32]> {
        self.node.put_blob_file(path).await
    }

    async fn fetch_blob(
        &self,
        hash: [u8; 32],
        from: EndpointId,
        fallback: Option<EndpointId>,
        destination: PathBuf,
    ) -> glyph_net::Result<()> {
        self.node.fetch_blob(hash, from, fallback, destination).await
    }
}
