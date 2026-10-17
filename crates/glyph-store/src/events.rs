use glyph_protocol::{ChatId, EndpointId};

/// Reactive change events emitted by [`Store`] upon committing transactions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreEvent {
    /// Messages in a specific chat have been inserted, updated, or deleted.
    MessagesChanged { chat_id: ChatId },
    /// Chat list metadata changed (last message snippet, title, unread count, or chat added/removed).
    ChatsChanged,
    /// Contact details, presence, or contact list changed.
    ContactChanged { endpoint_id: EndpointId },
    /// Local user profile updated.
    ProfileChanged,
    /// Outbox queue changed.
    OutboxChanged,
}
