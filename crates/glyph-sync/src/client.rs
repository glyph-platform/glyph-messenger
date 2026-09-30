use std::sync::Arc;
use std::time::Duration;
use anyhow::{Result, anyhow};
use glyph_protocol::{
    BlobHash, ChatCursor, EndpointId, KeyPackageUpload, ServerEnvelope, SyncRequest, SyncResponse,
};
use glyph_store::Store;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;
use tracing::{debug, info, warn};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncState {
    Connected,
    Syncing { progress: u8 },
    Offline,
    Reconnecting,
}

#[derive(Debug, Clone)]
pub enum SyncEvent {
    StatusChanged(SyncState),
    EnvelopesReceived(Vec<ServerEnvelope>),
    Error(String),
}

#[derive(Debug, Clone)]
pub struct SyncConfig {
    pub server_url: String,
    pub device_id: EndpointId,
    pub poll_interval: Duration,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            server_url: "http://127.0.0.1:8080".to_string(),
            device_id: EndpointId([0u8; 32]),
            poll_interval: Duration::from_millis(1500),
        }
    }
}

#[derive(Clone)]
pub struct SyncClient {
    config: Arc<SyncConfig>,
    http: Client,
    state: Arc<RwLock<SyncState>>,
}

impl SyncClient {
    pub fn new(config: SyncConfig) -> Self {
        let http = Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_default();
        Self {
            config: Arc::new(config),
            http,
            state: Arc::new(RwLock::new(SyncState::Offline)),
        }
    }

    pub fn config(&self) -> &SyncConfig {
        &self.config
    }

    pub async fn current_state(&self) -> SyncState {
        *self.state.read().await
    }

    pub async fn check_health(&self) -> bool {
        let url = format!("{}/api/health", self.config.server_url.trim_end_matches('/'));
        match self.http.get(&url).send().await {
            Ok(resp) => resp.status().is_success(),
            Err(_) => false,
        }
    }

    pub async fn register_device(&self) -> Result<()> {
        let url = format!(
            "{}/api/devices/register",
            self.config.server_url.trim_end_matches('/')
        );
        let body = serde_json::json!({
            "device_id": self.config.device_id.to_string(),
        });
        let resp = self.http.post(&url).json(&body).send().await?;
        if !resp.status().is_success() {
            return Err(anyhow!("Failed to register device: status {}", resp.status()));
        }
        Ok(())
    }

    pub async fn upload_key_packages(&self, key_packages: Vec<Vec<u8>>) -> Result<()> {
        let url = format!(
            "{}/api/keys/upload",
            self.config.server_url.trim_end_matches('/')
        );
        let payload = KeyPackageUpload {
            endpoint_id: self.config.device_id,
            key_packages,
        };
        let resp = self.http.post(&url).json(&payload).send().await?;
        if !resp.status().is_success() {
            return Err(anyhow!("Failed to upload keys: status {}", resp.status()));
        }
        Ok(())
    }

    pub async fn fetch_key_package(&self, peer: EndpointId) -> Result<Option<Vec<u8>>> {
        let url = format!(
            "{}/api/keys/{}",
            self.config.server_url.trim_end_matches('/'),
            peer
        );
        let resp = self.http.get(&url).send().await?;
        if !resp.status().is_success() {
            return Err(anyhow!("Failed to fetch key for {}: status {}", peer, resp.status()));
        }
        #[derive(Deserialize)]
        struct KeyResp {
            key_package: Option<String>,
        }
        let res: KeyResp = resp.json().await?;
        match res.key_package {
            Some(hex) => {
                let bytes = data_encoding::HEXLOWER.decode(hex.as_bytes())
                    .map_err(|e| anyhow!("Invalid key package hex: {e}"))?;
                Ok(Some(bytes))
            }
            None => Ok(None),
        }
    }

    pub async fn send_envelope(&self, envelope: ServerEnvelope) -> Result<ServerEnvelope> {
        let url = format!(
            "{}/api/messages/send",
            self.config.server_url.trim_end_matches('/')
        );
        let resp = self.http.post(&url).json(&envelope).send().await?;
        if !resp.status().is_success() {
            return Err(anyhow!("Failed to send envelope: status {}", resp.status()));
        }
        let saved: ServerEnvelope = resp.json().await?;
        Ok(saved)
    }

    pub async fn sync_envelopes(&self, cursors: Vec<ChatCursor>) -> Result<SyncResponse> {
        let url = format!(
            "{}/api/messages/sync",
            self.config.server_url.trim_end_matches('/')
        );
        let req = SyncRequest {
            device_id: self.config.device_id,
            cursors,
            limit: 100,
        };
        let resp = self.http.post(&url).json(&req).send().await?;
        if !resp.status().is_success() {
            return Err(anyhow!("Failed to sync messages: status {}", resp.status()));
        }
        let sync_resp: SyncResponse = resp.json().await?;
        Ok(sync_resp)
    }

    pub async fn upload_blob(&self, hash: &BlobHash, data: &[u8]) -> Result<()> {
        let url = format!(
            "{}/api/blobs/{}",
            self.config.server_url.trim_end_matches('/'),
            hash
        );
        let resp = self.http.put(&url).body(data.to_vec()).send().await?;
        if !resp.status().is_success() {
            return Err(anyhow!("Failed to upload blob: status {}", resp.status()));
        }
        Ok(())
    }

    pub async fn download_blob(&self, hash: &BlobHash) -> Result<Option<Vec<u8>>> {
        let url = format!(
            "{}/api/blobs/{}",
            self.config.server_url.trim_end_matches('/'),
            hash
        );
        let resp = self.http.get(&url).send().await?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(anyhow!("Failed to download blob: status {}", resp.status()));
        }
        let bytes = resp.bytes().await?;
        Ok(Some(bytes.to_vec()))
    }

    pub fn spawn_worker(
        self: Arc<Self>,
        store: Store,
        event_tx: async_channel::Sender<SyncEvent>,
    ) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let mut is_online = false;
            loop {
                let healthy = self.check_health().await;
                if healthy {
                    if !is_online {
                        info!("Connected to Glyph Server");
                        is_online = true;
                        let _ = self.register_device().await;
                        *self.state.write().await = SyncState::Connected;
                        let _ = event_tx.send(SyncEvent::StatusChanged(SyncState::Connected)).await;
                    }

                    // Perform sync cycle
                    let cursors = store.all_sync_cursors().unwrap_or_default();
                    match self.sync_envelopes(cursors).await {
                        Ok(resp) => {
                            if !resp.envelopes.is_empty() {
                                let count = resp.envelopes.len();
                                debug!(count, "Received synced envelopes");
                                for env in &resp.envelopes {
                                    let _ = store.update_sync_cursor(env.chat_id, env.seq_id);
                                    let _ = store.set_chat_seq_id(env.chat_id, env.seq_id);
                                }
                                let _ = event_tx.send(SyncEvent::EnvelopesReceived(resp.envelopes)).await;
                            }
                        }
                        Err(e) => {
                            debug!("Sync cycle error: {e}");
                        }
                    }
                } else if is_online {
                    warn!("Disconnected from Glyph Server");
                    is_online = false;
                    *self.state.write().await = SyncState::Offline;
                    let _ = event_tx.send(SyncEvent::StatusChanged(SyncState::Offline)).await;
                }

                tokio::time::sleep(self.config.poll_interval).await;
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyph_protocol::{ChatCursor, ChatId, EndpointId};
    use glyph_server::{ServerDb, make_router};
    use std::net::SocketAddr;

    #[tokio::test]
    async fn test_sync_client_integration() {
        let server_dir = std::env::temp_dir().join(format!("glyph-sync-test-srv-{}", glyph_protocol::unix_now_ms()));
        let db = ServerDb::open(&server_dir).unwrap();
        let app = make_router(db);

        let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();

        tokio::spawn(async move {
            glyph_server::run_server(listener, app).await.unwrap();
        });

        let device_id = EndpointId([3u8; 32]);
        let client = SyncClient::new(SyncConfig {
            server_url: format!("http://127.0.0.1:{}", port),
            device_id,
            poll_interval: Duration::from_millis(50),
        });

        // 1. Health
        assert!(client.check_health().await);

        // 2. Register
        client.register_device().await.unwrap();

        // 3. Key packages
        let pkg = vec![0xaa, 0xbb, 0xcc];
        client.upload_key_packages(vec![pkg.clone()]).await.unwrap();
        let fetched = client.fetch_key_package(device_id).await.unwrap().unwrap();
        assert_eq!(fetched, pkg);

        // 4. Send Envelope
        let chat_id = ChatId([5u8; 32]);
        let sent = client.send_envelope(ServerEnvelope {
            seq_id: 0,
            chat_id,
            sender: device_id,
            timestamp_ms: 5000,
            ciphertext: vec![1, 2, 3, 4],
        }).await.unwrap();
        assert_eq!(sent.seq_id, 1);

        // 5. Sync Envelopes
        let synced = client.sync_envelopes(vec![ChatCursor { chat_id, last_seq_id: 0 }]).await.unwrap();
        assert_eq!(synced.envelopes.len(), 1);
        assert_eq!(synced.envelopes[0].seq_id, 1);
        assert_eq!(synced.envelopes[0].ciphertext, vec![1, 2, 3, 4]);

        // 6. Blobs
        let blob_hash = BlobHash([8u8; 32]);
        let blob_data = b"hello encrypted blob";
        client.upload_blob(&blob_hash, blob_data).await.unwrap();
        let downloaded = client.download_blob(&blob_hash).await.unwrap().unwrap();
        assert_eq!(downloaded, blob_data);

        let _ = std::fs::remove_dir_all(&server_dir);
    }
}

