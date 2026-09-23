use std::path::Path;

use glyph_protocol::EndpointId;
use iroh::Endpoint;
use iroh_blobs::store::fs::FsStore;
use iroh_blobs::store::mem::MemStore;
use iroh_blobs::{BlobsProtocol, Hash};
use tracing::{info, warn};

use crate::addr::iroh_id;
use crate::error::{NetError, Result};

/// File transfer store. Prefers a filesystem-backed BLAKE3 store and falls
/// back to memory if the on-disk store cannot be opened.
#[derive(Clone)]
pub enum BlobStore {
    Fs(FsStore),
    Mem(MemStore),
}

impl BlobStore {
    pub async fn open(dir: &Path) -> Result<Self> {
        match FsStore::load(dir).await {
            Ok(store) => {
                info!(path = %dir.display(), "opened fs blob store");
                Ok(Self::Fs(store))
            }
            Err(err) => {
                warn!(%err, "fs blob store unavailable, using memory");
                Ok(Self::Mem(MemStore::new()))
            }
        }
    }

    pub fn protocol(&self) -> BlobsProtocol {
        match self {
            Self::Fs(store) => BlobsProtocol::new(store, None),
            Self::Mem(store) => BlobsProtocol::new(store, None),
        }
    }

    pub async fn put(&self, bytes: &[u8]) -> Result<[u8; 32]> {
        let tag = match self {
            Self::Fs(store) => {
                store.add_slice(bytes).await.map_err(|e| NetError::Other(e.to_string()))?
            }
            Self::Mem(store) => {
                store.add_slice(bytes).await.map_err(|e| NetError::Other(e.to_string()))?
            }
        };
        Ok(*tag.hash.as_bytes())
    }

    pub async fn get_local(&self, hash: [u8; 32]) -> Result<Option<Vec<u8>>> {
        let h = Hash::from_bytes(hash);
        let res = match self {
            Self::Fs(store) => store.get_bytes(h).await,
            Self::Mem(store) => store.get_bytes(h).await,
        };
        match res {
            Ok(bytes) => Ok(Some(bytes.to_vec())),
            Err(_) => Ok(None),
        }
    }

    pub async fn fetch(
        &self,
        hash: [u8; 32],
        from: EndpointId,
        endpoint: &Endpoint,
    ) -> Result<Vec<u8>> {
        if let Some(local) = self.get_local(hash).await? {
            return Ok(local);
        }
        let h = Hash::from_bytes(hash);
        let peer = iroh_id(from)?;
        let downloader = match self {
            Self::Fs(store) => store.downloader(endpoint),
            Self::Mem(store) => store.downloader(endpoint),
        };
        downloader.download(h, Some(peer)).await.map_err(|e| NetError::Other(e.to_string()))?;
        self.get_local(hash)
            .await?
            .ok_or_else(|| NetError::Other("blob missing after download".into()))
    }
}
