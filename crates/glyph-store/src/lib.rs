//! Embedded local database. The wire format (Cap'n Proto packed) is reused
//! for message bodies; metadata around them is stored as compact records.

mod error;
mod events;
mod models;
mod store;

pub use error::{Result, StoreError};
pub use events::StoreEvent;
pub use models::{ChatKind, ChatRecord, ContactRecord, MessageRecord, MessageStatus, Profile};
pub use store::Store;
