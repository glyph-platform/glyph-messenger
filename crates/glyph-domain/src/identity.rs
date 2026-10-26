//! Identity and address-book application queries.

/// Read-only identity capability. Implementations must not expose a database
/// handle: callers receive owned snapshots instead.
pub trait IdentityQueries {
    type Profile;
    type Contact;
    type Error;

    fn profile(&self) -> Result<Self::Profile, Self::Error>;
    fn contacts(&self) -> Result<Vec<Self::Contact>, Self::Error>;
}
