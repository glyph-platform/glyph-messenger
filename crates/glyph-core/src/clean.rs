use std::path::Path;

/// Statistics on the contents of the Glyph data directory (`appdata/glyph`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DataDirStats {
    pub total_bytes: u64,
    pub media_bytes: u64,
    pub media_files: usize,
    pub updates_bytes: u64,
    pub updates_files: usize,
    pub blobs_bytes: u64,
    pub database_bytes: u64,
    pub mls_bytes: u64,
    pub identity_bytes: u64,
    pub settings_bytes: u64,
    pub other_bytes: u64,
}

impl DataDirStats {
    /// Total bytes occupied by safe-to-delete cache (media attachments and update files).
    pub fn cache_bytes(&self) -> u64 {
        self.media_bytes + self.updates_bytes
    }

    /// Total count of files in the safe-to-delete cache.
    pub fn cache_files(&self) -> usize {
        self.media_files + self.updates_files
    }
}

/// Summary report of a cleanup operation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClearReport {
    pub freed_bytes: u64,
    pub deleted_files: usize,
    pub errors: Vec<String>,
}

/// Computes the total size and file count inside a directory recursively.
pub fn dir_size_and_count(path: &Path) -> (u64, usize) {
    let mut total_size = 0;
    let mut total_count = 0;
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            if let Ok(metadata) = entry.metadata() {
                if metadata.is_dir() {
                    let (sub_size, sub_count) = dir_size_and_count(&entry.path());
                    total_size += sub_size;
                    total_count += sub_count;
                } else {
                    total_size += metadata.len();
                    total_count += 1;
                }
            }
        }
    }
    (total_size, total_count)
}

/// Inspects the contents of the Glyph data directory and categorizes its size.
pub fn inspect_data_dir(dir: &Path) -> DataDirStats {
    let mut stats = DataDirStats::default();
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return stats,
    };

    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let name_str = file_name.to_string_lossy();
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };

        if meta.is_dir() {
            let (dir_bytes, file_count) = dir_size_and_count(&path);
            match name_str.as_ref() {
                "media" => {
                    stats.media_bytes = dir_bytes;
                    stats.media_files = file_count;
                }
                "updates" => {
                    stats.updates_bytes = dir_bytes;
                    stats.updates_files = file_count;
                }
                "blobs" => {
                    stats.blobs_bytes = dir_bytes;
                }
                "mls" => {
                    stats.mls_bytes = dir_bytes;
                }
                _ => {
                    stats.other_bytes += dir_bytes;
                }
            }
            stats.total_bytes += dir_bytes;
        } else {
            let file_bytes = meta.len();
            match name_str.as_ref() {
                "glyph.redb" => {
                    stats.database_bytes = file_bytes;
                }
                "identity.key" => {
                    stats.identity_bytes = file_bytes;
                }
                "settings.json" => {
                    stats.settings_bytes = file_bytes;
                }
                _ => {
                    stats.other_bytes += file_bytes;
                }
            }
            stats.total_bytes += file_bytes;
        }
    }

    stats
}

/// Removes only safe cache files (media attachments, update installers, temporary blobs).
///
/// Preserves user identity, settings, and message history database.
pub fn clear_cache(dir: &Path) -> ClearReport {
    let mut report = ClearReport::default();

    // 1. Clear media directory
    let media_dir = dir.join("media");
    clean_directory_contents(&media_dir, &mut report);

    // 2. Clear updates directory
    let updates_dir = dir.join("updates");
    clean_directory_contents(&updates_dir, &mut report);

    // 3. Clear blobs/temp directory if present
    let blobs_temp = dir.join("blobs").join("temp");
    clean_directory_contents(&blobs_temp, &mut report);

    report
}

/// Recursively removes all files and subdirectories inside a directory,
/// while keeping the parent directory itself.
fn clean_directory_contents(dir: &Path, report: &mut ClearReport) {
    if !dir.exists() {
        return;
    }
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Ok(meta) = entry.metadata() {
                if meta.is_dir() {
                    let (size, count) = dir_size_and_count(&path);
                    match std::fs::remove_dir_all(&path) {
                        Ok(()) => {
                            report.freed_bytes += size;
                            report.deleted_files += count;
                        }
                        Err(err) => {
                            report.errors.push(format!("{}: {err}", path.display()));
                        }
                    }
                } else {
                    let len = meta.len();
                    match std::fs::remove_file(&path) {
                        Ok(()) => {
                            report.freed_bytes += len;
                            report.deleted_files += 1;
                        }
                        Err(err) => {
                            report.errors.push(format!("{}: {err}", path.display()));
                        }
                    }
                }
            }
        }
    }
}

/// Cleans all files and directories inside `appdata/glyph`.
///
/// Attempts to delete all entries. Files currently locked by open database handles
/// may return errors and will be collected in [`ClearReport::errors`].
pub fn clear_all_data(dir: &Path) -> ClearReport {
    let mut report = ClearReport::default();
    clean_directory_contents(dir, &mut report);
    report
}

/// Formats a byte count into a human-readable Russian string.
pub fn format_bytes(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * KB;
    const GB: u64 = 1024 * MB;

    if bytes >= GB {
        format!("{:.1} ГБ", bytes as f64 / GB as f64)
    } else if bytes >= MB {
        format!("{:.1} МБ", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.1} КБ", bytes as f64 / KB as f64)
    } else {
        format!("{bytes} Б")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_bytes() {
        assert_eq!(format_bytes(0), "0 Б");
        assert_eq!(format_bytes(512), "512 Б");
        assert_eq!(format_bytes(1024), "1.0 КБ");
        assert_eq!(format_bytes(2048), "2.0 КБ");
        assert_eq!(format_bytes(15 * 1024 * 1024), "15.0 МБ");
        assert_eq!(format_bytes(2 * 1024 * 1024 * 1024), "2.0 ГБ");
    }

    #[test]
    fn test_inspect_and_clear_cache() {
        let temp = std::env::temp_dir()
            .join(format!("glyph-test-clean-{}", glyph_protocol::unix_now_ms()));
        std::fs::create_dir_all(&temp).unwrap();
        let media = temp.join("media");
        std::fs::create_dir_all(&media).unwrap();
        std::fs::write(media.join("photo1.jpg"), vec![0u8; 1000]).unwrap();
        std::fs::write(media.join("photo2.png"), vec![0u8; 2000]).unwrap();

        let updates = temp.join("updates");
        std::fs::create_dir_all(&updates).unwrap();
        std::fs::write(updates.join("glyph-update.exe"), vec![0u8; 5000]).unwrap();

        // Also add database and identity which should NOT be cleared by clear_cache
        std::fs::write(temp.join("glyph.redb"), vec![0u8; 10000]).unwrap();
        std::fs::write(temp.join("identity.key"), vec![0u8; 32]).unwrap();
        std::fs::write(temp.join("settings.json"), vec![0u8; 100]).unwrap();

        let stats = inspect_data_dir(&temp);
        assert_eq!(stats.media_bytes, 3000);
        assert_eq!(stats.media_files, 2);
        assert_eq!(stats.updates_bytes, 5000);
        assert_eq!(stats.updates_files, 1);
        assert_eq!(stats.cache_bytes(), 8000);
        assert_eq!(stats.cache_files(), 3);
        assert_eq!(stats.database_bytes, 10000);
        assert_eq!(stats.identity_bytes, 32);
        assert_eq!(stats.settings_bytes, 100);
        assert_eq!(stats.total_bytes, 18132);

        // Run clear_cache
        let report = clear_cache(&temp);
        assert_eq!(report.freed_bytes, 8000);
        assert_eq!(report.deleted_files, 3);
        assert!(report.errors.is_empty());

        // Verify media and updates are empty
        assert!(std::fs::read_dir(&media).unwrap().next().is_none());
        assert!(std::fs::read_dir(&updates).unwrap().next().is_none());

        // Verify database and identity still exist
        assert!(temp.join("glyph.redb").exists());
        assert!(temp.join("identity.key").exists());
        assert!(temp.join("settings.json").exists());

        // Now run clear_all_data
        let report_all = clear_all_data(&temp);
        assert_eq!(report_all.freed_bytes, 10132);
        assert_eq!(report_all.deleted_files, 3); // redb, key, json

        assert!(!temp.join("glyph.redb").exists());
        assert!(!temp.join("identity.key").exists());
        assert!(!temp.join("settings.json").exists());

        let _ = std::fs::remove_dir_all(&temp);
    }
}
