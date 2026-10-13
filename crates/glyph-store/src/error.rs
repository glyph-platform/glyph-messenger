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

impl From<redb::Error> for StoreError {
    fn from(e: redb::Error) -> Self {
        Self::Redb(Box::new(e))
    }
}

impl From<redb::TransactionError> for StoreError {
    fn from(e: redb::TransactionError) -> Self {
        Self::RedbTxn(Box::new(e))
    }
}

impl From<redb::TableError> for StoreError {
    fn from(e: redb::TableError) -> Self {
        Self::RedbTable(Box::new(e))
    }
}

impl From<redb::StorageError> for StoreError {
    fn from(e: redb::StorageError) -> Self {
        Self::RedbStorage(Box::new(e))
    }
}

impl From<redb::CommitError> for StoreError {
    fn from(e: redb::CommitError) -> Self {
        Self::RedbCommit(Box::new(e))
    }
}

impl From<redb::DatabaseError> for StoreError {
    fn from(e: redb::DatabaseError) -> Self {
        Self::RedbDb(Box::new(e))
    }
}

pub type Result<T> = std::result::Result<T, StoreError>;
