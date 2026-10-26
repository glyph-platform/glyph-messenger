use crate::entity::key_package;
use anyhow::{Context, Result};
use glyph_protocol::{
    BlobHash, EndpointId, KeyPackageUpload, ServerEnvelope, SyncRequest, SyncResponse,
};
use sea_orm::{
    ActiveValue::NotSet, ConnectOptions, ConnectionTrait, Database, DatabaseConnection, DbBackend,
    EntityTrait, Set, Statement, TransactionTrait,
};
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct ServerDb {
    db: DatabaseConnection,
    blob_dir: PathBuf,
}

impl ServerDb {
    pub async fn connect(database_url: &str, data_dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(data_dir)?;
        let blob_dir = data_dir.join("blobs");
        std::fs::create_dir_all(&blob_dir)?;

        let mut options = ConnectOptions::new(database_url.to_owned());
        options
            .max_connections(8)
            .min_connections(1)
            .connect_timeout(std::time::Duration::from_secs(10))
            .acquire_timeout(std::time::Duration::from_secs(10));
        let db = Database::connect(options).await.context("connect to PostgreSQL")?;
        Self::migrate(&db).await?;
        Ok(Self { db, blob_dir })
    }

    async fn migrate(db: &DatabaseConnection) -> Result<()> {
        let txn = db.begin().await.context("begin database migration")?;
        txn.query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT pg_advisory_xact_lock(719384621)".to_owned(),
        ))
        .await?;
        txn.execute_unprepared(
            "CREATE TABLE IF NOT EXISTS glyph_schema_migrations (
                version BIGINT PRIMARY KEY,
                applied_at TIMESTAMPTZ NOT NULL DEFAULT now()
            )",
        )
        .await?;

        let applied = txn
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT version FROM glyph_schema_migrations WHERE version = 1".to_owned(),
            ))
            .await?;
        if applied.is_none() {
            txn.execute_unprepared(
                "CREATE TABLE IF NOT EXISTS devices (
                    endpoint_id BYTEA PRIMARY KEY CHECK (octet_length(endpoint_id) = 32),
                    registered_at_ms BIGINT NOT NULL
                )",
            )
            .await?;
            txn.execute_unprepared(
                "CREATE TABLE IF NOT EXISTS key_packages (
                    id BIGSERIAL PRIMARY KEY,
                    endpoint_id BYTEA NOT NULL CHECK (octet_length(endpoint_id) = 32),
                    package BYTEA NOT NULL,
                    created_at_ms BIGINT NOT NULL
                )",
            )
            .await?;
            txn.execute_unprepared(
                "CREATE INDEX IF NOT EXISTS key_packages_endpoint_id_id_idx
                    ON key_packages (endpoint_id, id DESC)",
            )
            .await?;
            txn.execute_unprepared(
                "CREATE TABLE IF NOT EXISTS chat_sequences (
                    chat_id BYTEA PRIMARY KEY CHECK (octet_length(chat_id) = 32),
                    last_seq BIGINT NOT NULL CHECK (last_seq > 0)
                )",
            )
            .await?;
            txn.execute_unprepared(
                "CREATE TABLE IF NOT EXISTS envelopes (
                    chat_id BYTEA NOT NULL CHECK (octet_length(chat_id) = 32),
                    seq_id BIGINT NOT NULL CHECK (seq_id > 0),
                    sender BYTEA NOT NULL CHECK (octet_length(sender) = 32),
                    timestamp_ms BIGINT NOT NULL,
                    ciphertext BYTEA NOT NULL,
                    PRIMARY KEY (chat_id, seq_id)
                )",
            )
            .await?;
            txn.execute_unprepared("INSERT INTO glyph_schema_migrations (version) VALUES (1)")
                .await?;
        }
        txn.commit().await.context("commit database migration")?;
        Ok(())
    }

    pub async fn register_device(&self, device_id: EndpointId) -> Result<()> {
        self.db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO devices (endpoint_id, registered_at_ms) VALUES ($1, $2)
                 ON CONFLICT (endpoint_id) DO UPDATE SET registered_at_ms = EXCLUDED.registered_at_ms",
                [
                    device_id.as_bytes().to_vec().into(),
                    i64::try_from(glyph_protocol::unix_now_ms())?.into(),
                ],
            ))
            .await?;
        Ok(())
    }

    pub async fn upload_key_packages(&self, upload: &KeyPackageUpload) -> Result<()> {
        let txn = self.db.begin().await?;
        let created_at = i64::try_from(glyph_protocol::unix_now_ms())?;
        let models = upload
            .key_packages
            .iter()
            .map(|package| key_package::ActiveModel {
                id: NotSet,
                endpoint_id: Set(upload.endpoint_id.as_bytes().to_vec()),
                package: Set(package.clone()),
                created_at_ms: Set(created_at),
            })
            .collect::<Vec<_>>();
        if !models.is_empty() {
            key_package::Entity::insert_many(models).exec(&txn).await?;
        }
        txn.commit().await?;
        Ok(())
    }

    pub async fn fetch_key_package(&self, peer: EndpointId) -> Result<Option<Vec<u8>>> {
        let row = self
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "DELETE FROM key_packages
                 WHERE id = (SELECT id FROM key_packages WHERE endpoint_id = $1 ORDER BY id DESC LIMIT 1)
                 RETURNING package",
                [peer.as_bytes().to_vec().into()],
            ))
            .await?;
        row.map(|row| row.try_get::<Vec<u8>>("", "package").map_err(Into::into)).transpose()
    }

    pub async fn save_envelope(&self, mut envelope: ServerEnvelope) -> Result<ServerEnvelope> {
        let chat_id = envelope.chat_id.0.to_vec();
        let txn = self.db.begin().await?;
        let row = txn
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO chat_sequences (chat_id, last_seq) VALUES ($1, 1)
                 ON CONFLICT (chat_id) DO UPDATE SET last_seq = chat_sequences.last_seq + 1
                 RETURNING last_seq",
                [chat_id.clone().into()],
            ))
            .await?
            .context("sequence update did not return a row")?;
        let seq_id = row.try_get::<i64>("", "last_seq")?;
        envelope.seq_id = u64::try_from(seq_id).context("invalid sequence number in database")?;

        txn.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO envelopes (chat_id, seq_id, sender, timestamp_ms, ciphertext)
             VALUES ($1, $2, $3, $4, $5)",
            [
                chat_id.into(),
                seq_id.into(),
                envelope.sender.as_bytes().to_vec().into(),
                i64::try_from(envelope.timestamp_ms)?.into(),
                envelope.ciphertext.clone().into(),
            ],
        ))
        .await?;
        txn.commit().await?;
        Ok(envelope)
    }

    pub async fn sync_envelopes(&self, req: &SyncRequest) -> Result<SyncResponse> {
        let limit = if req.limit == 0 || req.limit > 1000 { 100 } else { req.limit as usize };
        let mut envelopes = Vec::new();
        let mut has_more = false;

        for cursor in &req.cursors {
            let remaining = limit.saturating_sub(envelopes.len());
            if remaining == 0 {
                has_more = true;
                break;
            }
            let rows = self
                .db
                .query_all_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "SELECT seq_id, sender, timestamp_ms, ciphertext FROM envelopes
                     WHERE chat_id = $1 AND seq_id > $2 ORDER BY seq_id ASC LIMIT $3",
                    [
                        cursor.chat_id.0.to_vec().into(),
                        i64::try_from(cursor.last_seq_id)?.into(),
                        i64::try_from(remaining + 1)?.into(),
                    ],
                ))
                .await?;
            if rows.len() > remaining {
                has_more = true;
            }
            for row in rows.into_iter().take(remaining) {
                envelopes.push(ServerEnvelope {
                    seq_id: u64::try_from(row.try_get::<i64>("", "seq_id")?)?,
                    chat_id: cursor.chat_id,
                    sender: EndpointId::from_slice(&row.try_get::<Vec<u8>>("", "sender")?)?,
                    timestamp_ms: u64::try_from(row.try_get::<i64>("", "timestamp_ms")?)?,
                    ciphertext: row.try_get("", "ciphertext")?,
                });
            }
        }
        Ok(SyncResponse { envelopes, has_more })
    }

    pub fn save_blob(&self, hash: &BlobHash, data: &[u8]) -> Result<()> {
        let dest = self.blob_dir.join(format!("{hash}"));
        std::fs::write(dest, data)?;
        Ok(())
    }

    pub fn read_blob(&self, hash: &BlobHash) -> Result<Option<Vec<u8>>> {
        let path = self.blob_dir.join(format!("{hash}"));
        if path.exists() { Ok(Some(std::fs::read(path)?)) } else { Ok(None) }
    }
}
