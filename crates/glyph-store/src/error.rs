use thiserror::Error;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("protocol: {0}")]
    Protocol(#[from] glyph_protocol::ProtocolError),
    #[error("redb: {0}")]
    Redb(#[from] redb::Error),
    #[error("redb txn: {0}")]
    RedbTxn(#[from] redb::TransactionError),
    #[error("redb table: {0}")]
    RedbTable(#[from] redb::TableError),
    #[error("redb storage: {0}")]
    RedbStorage(#[from] redb::StorageError),
    #[error("redb commit: {0}")]
    RedbCommit(#[from] redb::CommitError),
    #[error("redb database: {0}")]
    RedbDb(#[from] redb::DatabaseError),
    #[error("not found")]
    NotFound,
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("corrupt record: {0}")]
    Corrupt(&'static str),
}

pub type Result<T> = std::result::Result<T, StoreError>;
