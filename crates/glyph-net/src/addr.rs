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
}
