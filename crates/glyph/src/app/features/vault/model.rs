use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum FileKind {
    #[default]
    All,
    Images,
    Documents,
    Audio,
    Video,
}
impl FileKind {
    pub(super) const ALL: [(Self, &'static str, &'static str); 5] = [
        (Self::All, "all", "Все файлы"),
        (Self::Images, "images", "Фото"),
        (Self::Documents, "documents", "Документы"),
        (Self::Audio, "audio", "Аудио"),
        (Self::Video, "video", "Видео"),
    ];
    pub(super) fn of(path: &Path) -> Self {
        match path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase().as_str()
        {
            "png" | "jpg" | "jpeg" | "webp" | "gif" => Self::Images,
            "mp3" | "wav" | "flac" | "ogg" | "m4a" => Self::Audio,
            "mp4" | "mkv" | "webm" | "mov" => Self::Video,
            _ => Self::Documents,
        }
    }
}

#[derive(Clone)]
pub(super) struct FileEntry {
    pub(super) hash: [u8; 32],
    pub(super) id: String,
    pub(super) name: String,
    pub(super) path: PathBuf,
    pub(super) kind: FileKind,
    pub(super) source: Option<String>,
    pub(super) size: Option<u64>,
}

pub(super) fn entries(media: &HashMap<[u8; 32], PathBuf>) -> Vec<FileEntry> {
    let mut entries: Vec<_> = media
        .iter()
        .map(|(hash, path)| FileEntry {
            hash: *hash,
            id: hex::encode(hash),
            name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            path: path.clone(),
            kind: FileKind::of(path),
            source: None,
            size: None,
        })
        .collect();
    entries.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
    entries
}

pub(super) fn matching(entries: &[FileEntry], query: &str, kind: FileKind) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    entries
        .iter()
        .enumerate()
        .filter(|(_, file)| {
            (kind == FileKind::All || kind == file.kind)
                && file.name.to_lowercase().contains(&query)
        })
        .map(|(ix, _)| ix)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters_compose_and_identity_does_not_depend_on_order() {
        let mut media = HashMap::from([([1; 32], "Фото.PNG".into()), ([2; 32], "plan.pdf".into())]);
        let first = entries(&media);
        assert_eq!(matching(&first, " ФОТО ", FileKind::Images).len(), 1);
        assert!(matching(&first, "Фото", FileKind::Documents).is_empty());
        let id = first.iter().find(|f| f.name == "Фото.PNG").unwrap().id.clone();
        media.insert([3; 32], "a.pdf".into());
        assert_eq!(entries(&media).iter().find(|f| f.name == "Фото.PNG").unwrap().id, id);
    }
}
