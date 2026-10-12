//! Glyph sync client library.

pub mod client;

pub use client::{SyncClient, SyncConfig, SyncEvent, SyncState, parse_server_addr};
