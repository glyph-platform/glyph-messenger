use glyph_protocol::{EndpointId, InviteTicket};
use iroh::{EndpointAddr, PublicKey, RelayUrl, TransportAddr};

use crate::error::{NetError, Result};

pub fn iroh_id(id: EndpointId) -> Result<PublicKey> {
    PublicKey::from_bytes(id.as_bytes()).map_err(|_| NetError::Other("invalid endpoint id".into()))
}

pub fn glyph_id(id: PublicKey) -> EndpointId {
    EndpointId(*id.as_bytes())
}

pub fn endpoint_addr_from_ticket(ticket: &InviteTicket) -> Result<EndpointAddr> {
    let id = iroh_id(ticket.endpoint_id)?;
    let mut addr = EndpointAddr::new(id);
    if let Some(url) = &ticket.relay_url
        && !url.is_empty()
    {
        let relay: RelayUrl =
            url.parse().map_err(|e: iroh::RelayUrlParseError| NetError::Other(e.to_string()))?;
        addr = addr.with_relay_url(relay);
    }
    for s in &ticket.addrs {
        if let Ok(sock) = s.parse() {
            addr = addr.with_ip_addr(sock);
        }
    }
    Ok(addr)
}

pub fn ticket_from_endpoint(
    identity: &glyph_crypto::Identity,
    addr: &EndpointAddr,
    display_name: String,
) -> Result<InviteTicket> {
    let relay_url = addr.relay_urls().next().map(|u| u.to_string());
    let addrs = addr.ip_addrs().map(|a| a.to_string()).collect();
    let ticket = InviteTicket::unsigned(identity.endpoint_id(), relay_url, addrs, display_name);
    Ok(identity.sign_ticket(ticket)?)
}

pub fn describe_addr(addr: &EndpointAddr) -> (Option<String>, Vec<String>) {
    (
        addr.relay_urls().next().map(|u| u.to_string()),
        addr.ip_addrs().map(|a| a.to_string()).collect(),
    )
}

pub fn addrs_equal_enough(a: &EndpointAddr, b: &EndpointAddr) -> bool {
    a.id == b.id
}

#[allow(dead_code)]
pub fn transport_addrs(addr: &EndpointAddr) -> Vec<TransportAddr> {
    addr.addrs.iter().cloned().collect()
}

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

#[derive(Clone, Default, Debug)]
pub struct PeerBook {
    addrs: Arc<parking_lot::RwLock<HashMap<EndpointId, EndpointAddr>>>,
}

impl PeerBook {
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert or update addresses for a peer.
    pub fn update(&self, addr: EndpointAddr) {
        let peer = glyph_id(addr.id);
        let mut map = self.addrs.write();
        let entry = map.entry(peer).or_insert_with(|| EndpointAddr::new(addr.id));
        for ip in addr.ip_addrs() {
            *entry = entry.clone().with_ip_addr(*ip);
        }
        for relay in addr.relay_urls() {
            *entry = entry.clone().with_relay_url(relay.clone());
        }
    }

    /// Update with peer ID and raw string addresses / relay url (e.g. from ContactRecord).
    pub fn update_raw(
        &self,
        peer: EndpointId,
        relay_url: Option<&str>,
        addrs: &[String],
    ) -> Result<()> {
        let pubkey = iroh_id(peer)?;
        let mut addr = EndpointAddr::new(pubkey);
        if let Some(url) = relay_url {
            let trimmed = url.trim();
            if !trimmed.is_empty() {
                if let Ok(relay) = trimmed.parse::<RelayUrl>() {
                    addr = addr.with_relay_url(relay);
                }
            }
        }
        for s in addrs {
            if let Ok(ip) = s.parse::<SocketAddr>() {
                addr = addr.with_ip_addr(ip);
            }
        }
        self.update(addr);
        Ok(())
    }

    /// Add a direct socket address for a peer (e.g. from an active connection).
    pub fn add_ip(&self, peer: EndpointId, ip: SocketAddr) {
        if let Ok(pubkey) = iroh_id(peer) {
            let mut map = self.addrs.write();
            let entry = map.entry(peer).or_insert_with(|| EndpointAddr::new(pubkey));
            *entry = entry.clone().with_ip_addr(ip);
        }
    }

    /// Add a relay URL for a peer.
    pub fn add_relay(&self, peer: EndpointId, relay: RelayUrl) {
        if let Ok(pubkey) = iroh_id(peer) {
            let mut map = self.addrs.write();
            let entry = map.entry(peer).or_insert_with(|| EndpointAddr::new(pubkey));
            *entry = entry.clone().with_relay_url(relay);
        }
    }

    /// Get known EndpointAddr for a peer, if any.
    pub fn get(&self, peer: EndpointId) -> Option<EndpointAddr> {
        self.addrs.read().get(&peer).cloned()
    }

    /// Get or create EndpointAddr for dialing (falls back to EndpointAddr::new(pubkey)).
    pub fn get_or_create(&self, peer: EndpointId) -> Result<EndpointAddr> {
        if let Some(addr) = self.get(peer) {
            Ok(addr)
        } else {
            Ok(EndpointAddr::new(iroh_id(peer)?))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyph_crypto::Identity;

    #[test]
    fn test_id_conversions() {
        let identity = Identity::generate();
        let ep = identity.endpoint_id();
        let pubkey = iroh_id(ep).unwrap();
        let ep_back = glyph_id(pubkey);
        assert_eq!(ep, ep_back);
    }

    #[test]
    fn test_ticket_and_endpoint_addr_roundtrip() {
        let identity = Identity::generate();
        let ep = identity.endpoint_id();
        let pubkey = iroh_id(ep).unwrap();
        let addr = EndpointAddr::new(pubkey).with_ip_addr("127.0.0.1:4433".parse().unwrap());
        let ticket = ticket_from_endpoint(&identity, &addr, "Alice".into()).unwrap();
        assert_eq!(ticket.display_name, "Alice");
        assert_eq!(ticket.endpoint_id, ep);
        assert_eq!(ticket.addrs, vec!["127.0.0.1:4433".to_string()]);

        let reconstructed = endpoint_addr_from_ticket(&ticket).unwrap();
        assert_eq!(reconstructed.id, pubkey);
        assert!(addrs_equal_enough(&addr, &reconstructed));
    }

    #[test]
    fn test_peer_book_crud() {
        let book = PeerBook::new();
        let identity = Identity::generate();
        let peer = identity.endpoint_id();

        // Fallback to empty addr
        let initial = book.get_or_create(peer).unwrap();
        assert_eq!(initial.ip_addrs().count(), 0);

        // Update raw
        book.update_raw(
            peer,
            Some("https://relay.example.com"),
            &["192.168.1.100:5000".to_string(), "10.0.0.1:5000".to_string()],
        )
        .unwrap();

        let updated = book.get(peer).unwrap();
        assert_eq!(updated.ip_addrs().count(), 2);
        assert_eq!(updated.relay_urls().count(), 1);

        // Add additional IP
        book.add_ip(peer, "127.0.0.1:5000".parse().unwrap());
        let updated2 = book.get_or_create(peer).unwrap();
        assert_eq!(updated2.ip_addrs().count(), 3);
    }
}
