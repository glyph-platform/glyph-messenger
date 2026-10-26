//! Attachment classification and content-transfer capability.

use std::future::Future;
use std::path::{Path, PathBuf};

/// Content transfer with opaque hashes and adapter-defined peer identifiers.
/// The adapter owns filesystem and network effects.
pub trait AttachmentPort {
    type Peer;
    type Error;

    fn put_blob(
        &self,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<[u8; 32], Self::Error>> + Send;

    fn put_blob_file(
        &self,
        path: PathBuf,
    ) -> impl Future<Output = Result<[u8; 32], Self::Error>> + Send;

    fn fetch_blob(
        &self,
        hash: [u8; 32],
        from: Self::Peer,
        fallback: Option<Self::Peer>,
        destination: PathBuf,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

/// Attachment presentation policy; this performs no filesystem access.
pub fn is_image_attachment(name: Option<&str>, mime: Option<&str>) -> bool {
    if mime.is_some_and(|mime| mime.starts_with("image/")) {
        return true;
    }
    name.and_then(|name| Path::new(name).extension())
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg"
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_classification_accepts_mime_or_known_extension() {
        assert!(is_image_attachment(None, Some("image/avif")));
        assert!(is_image_attachment(Some("photo.JPEG"), None));
        assert!(is_image_attachment(Some("photo.webp"), Some("application/octet-stream")));
        assert!(!is_image_attachment(Some("photo.png.exe"), None));
        assert!(!is_image_attachment(None, Some("video/mp4")));
        assert!(!is_image_attachment(None, None));
    }
}
