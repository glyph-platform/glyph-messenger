//! Embedded local database. The wire format (Cap'n Proto packed) is reused
//! for message bodies; metadata around them is stored as compact records.

mod error;
mod models;
mod store;

pub use error::{Result, StoreError};
pub use models::{ChatKind, ChatRecord, ContactRecord, MessageRecord, MessageStatus, Profile};
pub use store::Store;
