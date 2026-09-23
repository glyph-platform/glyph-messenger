use std::fmt;
use std::str::FromStr;

use data_encoding::BASE32_NOPAD;

use crate::codec::{decode_ticket, encode_ticket};
use crate::error::{ProtocolError, Result};
use crate::types::InviteTicket;

pub const TICKET_PREFIX: &str = "glyph1:";

impl InviteTicket {
    pub fn encode_string(&self) -> Result<String> {
        let bytes = encode_ticket(self)?;
        let mut encoded = BASE32_NOPAD.encode(&bytes);
        encoded.make_ascii_lowercase();
        Ok(format!("{TICKET_PREFIX}{encoded}"))
    }

    pub fn decode_string(s: &str) -> Result<Self> {
        let s = s.trim();
        let rest = s.strip_prefix(TICKET_PREFIX).unwrap_or(s);
        let bytes = BASE32_NOPAD
            .decode(rest.to_ascii_uppercase().as_bytes())
            .map_err(|_| ProtocolError::Ticket)?;
        decode_ticket(&bytes)
    }
}

impl fmt::Display for InviteTicket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.encode_string() {
            Ok(s) => f.write_str(&s),
            Err(_) => f.write_str("<invalid-ticket>"),
        }
    }
}

impl FromStr for InviteTicket {
    type Err = ProtocolError;

    fn from_str(s: &str) -> Result<Self> {
        Self::decode_string(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::EndpointId;

    #[test]
    fn ticket_string_roundtrip() {
        let mut ticket = InviteTicket::unsigned(
            EndpointId([9u8; 32]),
            Some("https://relay.example".into()),
            vec!["127.0.0.1:1234".into()],
            "alice".into(),
        );
        ticket.signature = [1u8; 64];
        let encoded = ticket.encode_string().unwrap();
        assert!(encoded.starts_with("glyph1:"));
        let decoded = InviteTicket::decode_string(&encoded).unwrap();
        assert_eq!(decoded.display_name, "alice");
        assert_eq!(decoded.endpoint_id, ticket.endpoint_id);
        assert_eq!(decoded.addrs, ticket.addrs);
    }
}
