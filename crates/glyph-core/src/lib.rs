//! Application session: the façade the UI talks to.
//!
//! `Session` owns identity, the redb store, and the iroh node, and translates
//! between [`AppCommand`] / [`AppEvent`] and the lower layers.

mod clean;
mod error;
mod events;
mod queries;
mod session;

pub use clean::{
    ClearReport, DataDirStats, clear_all_data, clear_cache, dir_size_and_count, format_bytes,
    inspect_data_dir,
};
pub use error::{CoreError, Result};
pub use events::{
    AppCommand, AppEvent, CallPhase, ImportReport, SharedMediaPhase, StoreBackupData,
};
pub use glyph_net::VideoFrame;
pub use glyph_protocol::{
    Attachment, BlobHash, CallId, CallMedia, ChatId, ChatType, EndpointId, InviteTicket, MessageId,
    PresenceStatus, unix_now_ms,
};
pub use glyph_store::{
    ChatKind, ChatRecord, ContactRecord, MessageRecord, MessageStatus, Profile, StoreEvent,
};
pub use glyph_sync::SyncState;
pub use queries::{ReadModel, ReadQueries};
pub use session::{Session, data_dir, downloads_glyph_dir, is_image_attachment};
