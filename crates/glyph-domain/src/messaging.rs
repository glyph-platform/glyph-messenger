//! Messaging projections and delivery state rules.

/// Read-only messaging capability used by application projections.
pub trait MessagingQueries {
    type ChatId;
    type Chat;
    type Message;
    type Error;

    fn chats(&self) -> Result<Vec<Self::Chat>, Self::Error>;
    fn messages(
        &self,
        chat_id: Self::ChatId,
        limit: usize,
    ) -> Result<Vec<Self::Message>, Self::Error>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReceiptKind {
    Delivered,
    Read,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageStatus {
    Pending,
    Sent,
    Delivered,
    Read,
    Failed,
}

impl MessageStatus {
    /// Late or duplicate delivery receipts never downgrade a read message.
    /// A receipt can recover a locally timed-out message because the peer may
    /// have persisted it before the local timer expired.
    pub fn apply_receipt(self, receipt: ReceiptKind) -> Self {
        match (self, receipt) {
            (Self::Read, _) | (_, ReceiptKind::Read) => Self::Read,
            (_, ReceiptKind::Delivered) => Self::Delivered,
        }
    }

    /// A local timer may fail only messages still awaiting a receipt.
    pub fn delivery_timed_out(self) -> Self {
        match self {
            Self::Pending | Self::Sent => Self::Failed,
            status => status,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receipts_are_idempotent_and_never_downgrade_read() {
        for status in [
            MessageStatus::Pending,
            MessageStatus::Sent,
            MessageStatus::Delivered,
            MessageStatus::Read,
            MessageStatus::Failed,
        ] {
            let read = status.apply_receipt(ReceiptKind::Read);
            assert_eq!(read, MessageStatus::Read);
            assert_eq!(read.apply_receipt(ReceiptKind::Delivered), read);
            let delivered = status.apply_receipt(ReceiptKind::Delivered);
            assert_eq!(delivered.apply_receipt(ReceiptKind::Delivered), delivered);
        }
    }

    #[test]
    fn receipt_after_timeout_recovers_delivery() {
        assert_eq!(
            MessageStatus::Sent.delivery_timed_out().apply_receipt(ReceiptKind::Delivered),
            MessageStatus::Delivered
        );
    }

    #[test]
    fn timeout_preserves_acknowledged_messages() {
        for status in [MessageStatus::Delivered, MessageStatus::Read, MessageStatus::Failed] {
            assert_eq!(status.delivery_timed_out(), status);
        }
        assert_eq!(MessageStatus::Pending.delivery_timed_out(), MessageStatus::Failed);
        assert_eq!(MessageStatus::Sent.delivery_timed_out(), MessageStatus::Failed);
    }
}
