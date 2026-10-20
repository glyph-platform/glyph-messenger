use thiserror::Error;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("protocol: {0}")]
    Protocol(#[from] glyph_protocol::ProtocolError),
    #[error("redb: {0}")]
    Redb(Box<redb::Error>),
    #[error("redb txn: {0}")]
    RedbTxn(Box<redb::TransactionError>),
    #[error("redb table: {0}")]
    RedbTable(Box<redb::TableError>),
    #[error("redb storage: {0}")]
    RedbStorage(Box<redb::StorageError>),
    #[error("redb commit: {0}")]
    RedbCommit(Box<redb::CommitError>),
    #[error("redb database: {0}")]
    RedbDb(Box<redb::DatabaseError>),
    #[error("not found")]
    NotFound,
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("corrupt record: {0}")]
    Corrupt(&'static str),
}

impl StoreError {
    pub fn is_already_open(&self) -> bool {
        match self {
            Self::RedbDb(e) => matches!(**e, redb::DatabaseError::DatabaseAlreadyOpen),
            _ => false,
        }
    }
}

macro_rules! impl_from_redb {
    ($err:ty, $variant:ident) => {
        impl From<$err> for StoreError {
            fn from(e: $err) -> Self {
                Self::$variant(Box::new(e))
            }
        }
    };
}

impl_from_redb!(redb::Error, Redb);
impl_from_redb!(redb::TransactionError, RedbTxn);
impl_from_redb!(redb::TableError, RedbTable);
impl_from_redb!(redb::StorageError, RedbStorage);
impl_from_redb!(redb::CommitError, RedbCommit);
impl_from_redb!(redb::DatabaseError, RedbDb);

pub type Result<T> = std::result::Result<T, StoreError>;
