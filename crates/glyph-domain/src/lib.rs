//! Domain rules and capability ports for the Glyph modular monolith.
//!
//! This crate deliberately has no UI, database, protocol codec, or network
//! dependency. Ports use associated types so adapters own their representations
//! and domain tests can use ordinary in-memory values.

pub mod attachments;
pub mod calls;
pub mod delivery;
pub mod identity;
pub mod messaging;
