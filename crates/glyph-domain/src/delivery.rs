//! Outbound delivery capability, independent of a particular transport.

use std::future::Future;

/// Submit an encoded envelope to direct or group delivery.
///
/// Completion means the adapter accepted the submission, not that a remote
/// recipient persisted it. Delivery/read receipts own that separate state.
pub trait DeliveryPort {
    type Peer;
    type ChatId;
    type Error;

    fn send_direct(
        &self,
        peer: Self::Peer,
        envelope: Vec<u8>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;

    fn broadcast(
        &self,
        chat_id: Self::ChatId,
        envelope: Vec<u8>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
}
