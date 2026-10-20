use anyhow::Result;
use glyph_protocol::{
    BlobHash, EndpointId, KeyPackageUpload, ServerEnvelope, SyncRequest, SyncResponse,
};
use redb::{Database, ReadableTable, TableDefinition};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const DEVICES: TableDefinition<&[u8], &[u8]> = TableDefinition::new("devices");
const KEY_PACKAGES: TableDefinition<&[u8], &[u8]> = TableDefinition::new("key_packages");
const CHAT_SEQS: TableDefinition<&[u8], u64> = TableDefinition::new("chat_seqs");
// Key: chat_id (32 bytes) + seq_id (8 bytes BE). Value: JSON or binary ServerEnvelope
const ENVELOPES: TableDefinition<&[u8], &[u8]> = TableDefinition::new("envelopes");

#[derive(Clone)]
pub struct ServerDb {
    db: Arc<Database>,
    blob_dir: PathBuf,
}

impl ServerDb {
    pub fn open(data_dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(data_dir)?;
        let blob_dir = data_dir.join("blobs");
        std::fs::create_dir_all(&blob_dir)?;

        let db_path = data_dir.join("glyph-server.redb");
        let db = Database::create(db_path)?;
        let s = Self { db: Arc::new(db), blob_dir };
        s.init()?;
        Ok(s)
    }

    fn init(&self) -> Result<()> {
        let tx = self.db.begin_write()?;
        {
            let _ = tx.open_table(DEVICES)?;
            let _ = tx.open_table(KEY_PACKAGES)?;
            let _ = tx.open_table(CHAT_SEQS)?;
            let _ = tx.open_table(ENVELOPES)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn register_device(&self, device_id: EndpointId) -> Result<()> {
        let tx = self.db.begin_write()?;
        {
            let mut table = tx.open_table(DEVICES)?;
            let now = glyph_protocol::unix_now_ms().to_le_bytes();
            table.insert(device_id.as_bytes().as_slice(), now.as_slice())?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn upload_key_packages(&self, upload: &KeyPackageUpload) -> Result<()> {
        let tx = self.db.begin_write()?;
        {
            let mut table = tx.open_table(KEY_PACKAGES)?;
            let mut packages: Vec<Vec<u8>> =
                match table.get(upload.endpoint_id.as_bytes().as_slice())? {
                    Some(bytes) => bincode::deserialize(bytes.value())
                        .or_else(|_| serde_json::from_slice(bytes.value()))
                        .unwrap_or_default(),
                    None => Vec::new(),
                };
            packages.extend(upload.key_packages.clone());
            let serialized = bincode::serialize(&packages)?;
            table.insert(upload.endpoint_id.as_bytes().as_slice(), serialized.as_slice())?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn fetch_key_package(&self, peer: EndpointId) -> Result<Option<Vec<u8>>> {
        let tx = self.db.begin_write()?;
        let pkg = {
            let mut table = tx.open_table(KEY_PACKAGES)?;
            let mut packages: Vec<Vec<u8>> = match table.get(peer.as_bytes().as_slice())? {
                Some(bytes) => bincode::deserialize(bytes.value())
                    .or_else(|_| serde_json::from_slice(bytes.value()))
                    .unwrap_or_default(),
                None => Vec::new(),
            };
            let popped = packages.pop();
            if popped.is_some() {
                let serialized = bincode::serialize(&packages)?;
                table.insert(peer.as_bytes().as_slice(), serialized.as_slice())?;
            }
            popped
        };
        tx.commit()?;
        Ok(pkg)
    }

    pub fn save_envelope(&self, mut envelope: ServerEnvelope) -> Result<ServerEnvelope> {
        let tx = self.db.begin_write()?;
        let assigned_seq = {
            let mut seq_table = tx.open_table(CHAT_SEQS)?;
            let chat_key = envelope.chat_id.as_bytes().as_slice();
            let current = seq_table.get(chat_key)?.map(|v| v.value()).unwrap_or(0);
            let next = current + 1;
            seq_table.insert(chat_key, next)?;
            next
        };

        envelope.seq_id = assigned_seq;
        {
            let mut env_table = tx.open_table(ENVELOPES)?;
            let mut key = Vec::with_capacity(32 + 8);
            key.extend_from_slice(envelope.chat_id.as_bytes());
            key.extend_from_slice(&assigned_seq.to_be_bytes());

            let val = serde_json::to_vec(&envelope)?;
            env_table.insert(key.as_slice(), val.as_slice())?;
        }
        tx.commit()?;
        Ok(envelope)
    }

    pub fn sync_envelopes(&self, req: &SyncRequest) -> Result<SyncResponse> {
        let tx = self.db.begin_read()?;
        let env_table = tx.open_table(ENVELOPES)?;
        let limit = if req.limit == 0 || req.limit > 1000 { 100 } else { req.limit as usize };

        let mut envelopes = Vec::new();
        let mut has_more = false;

        for cursor in &req.cursors {
            let mut start_key = Vec::with_capacity(32 + 8);
            start_key.extend_from_slice(cursor.chat_id.as_bytes());
            start_key.extend_from_slice(&(cursor.last_seq_id + 1).to_be_bytes());

            let mut end_key = Vec::with_capacity(32 + 8);
            end_key.extend_from_slice(cursor.chat_id.as_bytes());
            end_key.extend_from_slice(&u64::MAX.to_be_bytes());

            for entry in env_table.range(start_key.as_slice()..=end_key.as_slice())? {
                let (_, val) = entry?;
                if let Ok(env) = serde_json::from_slice::<ServerEnvelope>(val.value()) {
                    envelopes.push(env);
                    if envelopes.len() >= limit {
                        has_more = true;
                        break;
                    }
                }
            }
            if envelopes.len() >= limit {
                break;
            }
        }

        Ok(SyncResponse { envelopes, has_more })
    }

    pub fn save_blob(&self, hash: &BlobHash, data: &[u8]) -> Result<()> {
        let dest = self.blob_dir.join(format!("{}", hash));
        std::fs::write(dest, data)?;
        Ok(())
    }

    pub fn read_blob(&self, hash: &BlobHash) -> Result<Option<Vec<u8>>> {
        let path = self.blob_dir.join(format!("{}", hash));
        if path.exists() {
            let bytes = std::fs::read(path)?;
            Ok(Some(bytes))
        } else {
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyph_protocol::{ChatCursor, ChatId, EndpointId};

    #[test]
    fn test_server_db_flow() {
        let dir = std::env::temp_dir()
            .join(format!("glyph-server-test-{}", glyph_protocol::unix_now_ms()));
        let db = ServerDb::open(&dir).unwrap();

        let device_id = EndpointId([7u8; 32]);
        db.register_device(device_id).unwrap();

        // Key package test
        let kp1 = vec![1, 2, 3];
        let kp2 = vec![4, 5, 6];
        db.upload_key_packages(&KeyPackageUpload {
            endpoint_id: device_id,
            key_packages: vec![kp1.clone(), kp2.clone()],
        })
        .unwrap();

        let fetched1 = db.fetch_key_package(device_id).unwrap().unwrap();
        assert_eq!(fetched1, kp2);
        let fetched2 = db.fetch_key_package(device_id).unwrap().unwrap();
        assert_eq!(fetched2, kp1);
        assert!(db.fetch_key_package(device_id).unwrap().is_none());

        // Envelopes & sequences
        let chat_id = ChatId([9u8; 32]);
        let env1 = db
            .save_envelope(ServerEnvelope {
                seq_id: 0,
                chat_id,
                sender: device_id,
                timestamp_ms: 1000,
                ciphertext: vec![10, 20],
            })
            .unwrap();
        assert_eq!(env1.seq_id, 1);

        let env2 = db
            .save_envelope(ServerEnvelope {
                seq_id: 0,
                chat_id,
                sender: device_id,
                timestamp_ms: 1001,
                ciphertext: vec![30, 40],
            })
            .unwrap();
        assert_eq!(env2.seq_id, 2);

        // Sync from cursor 0 -> should receive both
        let sync_res = db
            .sync_envelopes(&SyncRequest {
                device_id,
                cursors: vec![ChatCursor { chat_id, last_seq_id: 0 }],
                limit: 10,
            })
            .unwrap();
        assert_eq!(sync_res.envelopes.len(), 2);

        // Sync from cursor 1 -> should receive only env2
        let sync_res2 = db
            .sync_envelopes(&SyncRequest {
                device_id,
                cursors: vec![ChatCursor { chat_id, last_seq_id: 1 }],
                limit: 10,
            })
            .unwrap();
        assert_eq!(sync_res2.envelopes.len(), 1);
        assert_eq!(sync_res2.envelopes[0].seq_id, 2);

        // Sync from cursor 2 -> should receive nothing
        let sync_res3 = db
            .sync_envelopes(&SyncRequest {
                device_id,
                cursors: vec![ChatCursor { chat_id, last_seq_id: 2 }],
                limit: 10,
            })
            .unwrap();
        assert_eq!(sync_res3.envelopes.len(), 0);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
