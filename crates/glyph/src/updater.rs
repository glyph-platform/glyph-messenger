use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lawn_ui::WindowExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const REPO_OWNER: &str = "glyph-platform";
pub const REPO_NAME: &str = "glyph-release";
pub const REPO_URL: &str = "https://github.com/glyph-platform/glyph-release";
pub const GITHUB_API_RELEASES_URL: &str =
    "https://api.github.com/repos/glyph-platform/glyph-release/releases";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ReleaseAsset {
    pub id: u64,
    pub name: String,
    pub size: u64,
    pub browser_download_url: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ReleaseInfo {
    pub id: u64,
    pub tag_name: String,
    pub name: Option<String>,
    pub body: Option<String>,
    pub html_url: String,
    pub prerelease: bool,
    #[serde(default)]
    pub draft: bool,
    pub published_at: Option<String>,
    #[serde(default)]
    pub assets: Vec<ReleaseAsset>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UpdateStatus {
    Idle,
    Checking,
    UpToDate { current_version: String, latest_version: String, checked_at: u64 },
    Available { current_version: String, target_version: String, release: ReleaseInfo },
    Downloading { target_version: String, downloaded: u64, total: Option<u64>, percent: f32 },
    Extracting { target_version: String },
    ReadyToRestart { target_version: String },
    Error { message: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct UpdaterState {
    pub status: UpdateStatus,
}

impl Default for UpdaterState {
    fn default() -> Self {
        Self { status: UpdateStatus::Idle }
    }
}

impl gpui::Global for UpdaterState {}

impl UpdaterState {
    pub fn global(cx: &gpui::App) -> &Self {
        cx.global()
    }

    pub fn global_mut(cx: &mut gpui::App) -> &mut Self {
        cx.global_mut()
    }
}

static TOKIO_HANDLE: std::sync::OnceLock<tokio::runtime::Handle> = std::sync::OnceLock::new();

pub fn init(handle: tokio::runtime::Handle) {
    let _ = TOKIO_HANDLE.set(handle);
}

pub fn tokio_handle() -> tokio::runtime::Handle {
    TOKIO_HANDLE
        .get()
        .cloned()
        .or_else(|| tokio::runtime::Handle::try_current().ok())
        .expect("tokio handle must be initialized or running in tokio context")
}

pub fn trigger_check(window: &mut gpui::Window, cx: &mut gpui::App) {
    let include_prereleases = crate::prefs::Preferences::global(cx).include_prereleases;
    UpdaterState::global_mut(cx).status = UpdateStatus::Checking;
    cx.refresh_windows();

    let handle = tokio_handle();
    window
        .spawn(cx, async move |cx| {
            let (tx, rx) = tokio::sync::oneshot::channel();
            handle.spawn(async move {
                let result = check_for_updates(include_prereleases).await;
                let _ = tx.send(result);
            });

            let result = match rx.await {
                Ok(res) => res,
                Err(_) => Err("Служба проверки обновлений была прервана".to_string()),
            };

            let _ = cx.update(|_window, cx| {
                match result {
                    Ok(status) => {
                        UpdaterState::global_mut(cx).status = status;
                    }
                    Err(err) => {
                        UpdaterState::global_mut(cx).status =
                            UpdateStatus::Error { message: err.clone() };
                    }
                }
                cx.refresh_windows();
            });
        })
        .detach();
}

pub fn trigger_install(window: &mut gpui::Window, cx: &mut gpui::App, release: ReleaseInfo) {
    let target_version = release.tag_name.clone();
    UpdaterState::global_mut(cx).status = UpdateStatus::Downloading {
        target_version: target_version.clone(),
        downloaded: 0,
        total: None,
        percent: 0.0,
    };
    cx.refresh_windows();

    let (tx, rx) = async_channel::unbounded::<UpdateStatus>();
    let handle = tokio_handle();

    window
        .spawn(cx, async move |cx| {
            let mut cx_listener = cx.clone();
            let _rx_task = cx.spawn(async move |_| {
                while let Ok(status) = rx.recv().await {
                    let _ = cx_listener.update(|_window, cx| {
                        UpdaterState::global_mut(cx).status = status;
                        cx.refresh_windows();
                    });
                }
            });

            let (done_tx, done_rx) = tokio::sync::oneshot::channel();
            handle.spawn(async move {
                let res = download_and_install_update(&release, move |status| {
                    let _ = tx.try_send(status);
                })
                .await;
                let _ = done_tx.send(res);
            });

            let result = match done_rx.await {
                Ok(res) => res,
                Err(_) => Err("Процесс установки обновления был прерван".to_string()),
            };

            let _ = cx.update(|window, cx| {
                match result {
                    Ok(()) => {
                        UpdaterState::global_mut(cx).status =
                            UpdateStatus::ReadyToRestart { target_version: target_version.clone() };
                        window.push_notification(
                            "Обновление установлено! Перезапустите Glyph для применения.",
                            cx,
                        );
                    }
                    Err(err) => {
                        UpdaterState::global_mut(cx).status =
                            UpdateStatus::Error { message: err.clone() };
                        window.push_notification(format!("Ошибка установки обновления: {err}"), cx);
                    }
                }
                cx.refresh_windows();
            });
        })
        .detach();
}

#[derive(Clone, Debug, PartialEq)]
pub struct VersionInfo {
    pub raw: String,
    pub version: semver::Version,
    pub git_sha: Option<String>,
    pub is_dev: bool,
}

impl VersionInfo {
    pub fn display(&self) -> String {
        let base = format!("v{}", self.version);
        if let Some(sha) = &self.git_sha { format!("{base} ({sha})") } else { base }
    }
}

/// Retrieve the current application version information
pub fn current_version() -> VersionInfo {
    let pkg_ver = env!("CARGO_PKG_VERSION");
    let run_number = option_env!("GLYPH_BUILD_RUN_NUMBER");
    let build_tag = option_env!("GLYPH_BUILD_TAG");
    let git_sha = option_env!("GLYPH_GIT_SHA").map(|s| s.to_string());

    let (raw_str, is_dev) = if let Some(tag) = build_tag.filter(|t| parse_version_tag(t).is_some())
    {
        (tag.to_string(), false)
    } else if let Some(run_num) = run_number {
        (format!("{pkg_ver}-pre.{run_num}"), false)
    } else {
        (format!("{pkg_ver}-dev"), true)
    };

    let clean = raw_str.trim_start_matches('v').trim_start_matches('V');
    let version = semver::Version::parse(clean).unwrap_or_else(|_| semver::Version::new(0, 1, 0));

    VersionInfo { raw: raw_str, version, git_sha, is_dev }
}

/// Clean a tag or version string to parse with SemVer
pub fn parse_version_tag(tag: &str) -> Option<semver::Version> {
    let clean = tag.trim().trim_start_matches('v').trim_start_matches('V');
    semver::Version::parse(clean).ok()
}

/// Compare whether candidate version is newer than current version
pub fn is_version_newer(
    current: &semver::Version,
    is_dev: bool,
    candidate: &semver::Version,
) -> bool {
    if is_dev {
        // In local development builds (e.g. 0.1.0-dev), allow testing any released version
        // if candidate is greater or if major/minor/patch match but candidate is a release/pre-release.
        if candidate > current {
            return true;
        }
        if candidate.major == current.major
            && candidate.minor == current.minor
            && candidate.patch == current.patch
            && candidate.pre != current.pre
        {
            return true;
        }
    }
    candidate > current
}

/// Fetch all releases from GitHub Releases API
pub async fn fetch_releases() -> Result<Vec<ReleaseInfo>, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| format!("Ошибка создания HTTP клиента: {e}"))?;

    let version = current_version();
    let user_agent = format!("Glyph-Messenger/{}", version.raw);

    let res = client
        .get(GITHUB_API_RELEASES_URL)
        .header("User-Agent", user_agent)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("Не удалось связаться с сервером релизов: {e}"))?;

    if !res.status().is_success() {
        return Err(format!(
            "Сервер релизов вернул ошибку HTTP {}: {}",
            res.status(),
            res.text().await.unwrap_or_default()
        ));
    }

    let releases: Vec<ReleaseInfo> =
        res.json().await.map_err(|e| format!("Ошибка парсинга списка релизов: {e}"))?;

    Ok(releases)
}

/// Check if a newer release is available
pub async fn check_for_updates(include_prereleases: bool) -> Result<UpdateStatus, String> {
    let releases = fetch_releases().await?;
    let cur_info = current_version();
    let now = glyph_core::unix_now_ms();

    // Filter releases
    let mut valid_releases: Vec<ReleaseInfo> = releases
        .into_iter()
        .filter(|r| !r.draft && (include_prereleases || !r.prerelease))
        .collect();

    // Sort valid releases by SemVer descending
    valid_releases.sort_by(|a, b| {
        let ver_a = parse_version_tag(&a.tag_name);
        let ver_b = parse_version_tag(&b.tag_name);
        match (ver_a, ver_b) {
            (Some(a), Some(b)) => b.cmp(&a),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => b.tag_name.cmp(&a.tag_name),
        }
    });

    for rel in valid_releases.into_iter() {
        if let Some(rel_ver) = parse_version_tag(&rel.tag_name) {
            if is_version_newer(&cur_info.version, cur_info.is_dev, &rel_ver) {
                return Ok(UpdateStatus::Available {
                    current_version: cur_info.display(),
                    target_version: rel.tag_name.clone(),
                    release: rel,
                });
            } else {
                return Ok(UpdateStatus::UpToDate {
                    current_version: cur_info.display(),
                    latest_version: rel.tag_name.clone(),
                    checked_at: now,
                });
            }
        }
    }

    Ok(UpdateStatus::UpToDate {
        current_version: cur_info.display(),
        latest_version: cur_info.raw.clone(),
        checked_at: now,
    })
}

/// Find matching platform asset in release assets
pub fn find_platform_asset(assets: &[ReleaseAsset]) -> Option<&ReleaseAsset> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        if let Some(a) = assets.iter().find(|a| a.name == "glyph-messenger-linux-x86_64.tar.gz") {
            return Some(a);
        }
        assets.iter().find(|a| a.name.contains("linux") && a.name.ends_with(".tar.gz"))
    }

    #[cfg(target_os = "windows")]
    {
        #[cfg(target_arch = "x86_64")]
        if let Some(a) = assets.iter().find(|a| a.name == "glyph-messenger-windows-x86_64.zip") {
            return Some(a);
        }
        assets
            .iter()
            .find(|a| a.name.to_lowercase().contains("windows") && a.name.ends_with(".zip"))
    }

    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        assets.iter().find(|a| {
            (a.name.contains("macos") || a.name.contains("darwin")) && a.name.contains("x86_64")
        })
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        assets.iter().find(|a| {
            (a.name.contains("macos") || a.name.contains("darwin"))
                && (a.name.contains("aarch64") || a.name.contains("arm64"))
        })
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos",)))]
    {
        None
    }
}

/// Download asset with progress updates
pub async fn download_asset_bytes(
    url: &str,
    progress: impl Fn(u64, Option<u64>, f32),
) -> Result<Vec<u8>, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let version = current_version();
    let mut res = client
        .get(url)
        .header("User-Agent", format!("Glyph-Messenger/{}", version.raw))
        .header("Accept", "application/octet-stream")
        .send()
        .await
        .map_err(|e| format!("Ошибка загрузки файла: {e}"))?;

    if !res.status().is_success() {
        return Err(format!("Ошибка загрузки (HTTP {})", res.status()));
    }

    let total_bytes = res.content_length();
    let mut downloaded: u64 = 0;
    let mut buffer = Vec::with_capacity(total_bytes.unwrap_or(20 * 1024 * 1024) as usize);

    while let Some(chunk) = res.chunk().await.map_err(|e| format!("Ошибка чтения потока: {e}"))?
    {
        buffer.extend_from_slice(&chunk);
        downloaded += chunk.len() as u64;

        let pct = if let Some(total) = total_bytes {
            if total > 0 { (downloaded as f32 / total as f32) * 100.0 } else { 0.0 }
        } else {
            0.0
        };
        progress(downloaded, total_bytes, pct);
    }

    Ok(buffer)
}

/// Download SHA256SUMS.txt and find expected checksum for target file
pub async fn fetch_expected_sha256(
    assets: &[ReleaseAsset],
    target_filename: &str,
) -> Result<Option<String>, String> {
    let Some(sums_asset) = assets.iter().find(|a| a.name == "SHA256SUMS.txt") else {
        return Ok(None);
    };

    let client = reqwest::Client::new();
    let version = current_version();
    let res = client
        .get(&sums_asset.browser_download_url)
        .header("User-Agent", format!("Glyph-Messenger/{}", version.raw))
        .send()
        .await
        .map_err(|e| format!("Не удалось скачать SHA256SUMS.txt: {e}"))?;

    if !res.status().is_success() {
        return Ok(None);
    }

    let text = res.text().await.map_err(|e| format!("Ошибка чтения SHA256SUMS.txt: {e}"))?;

    for line in text.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 2 {
            let hash = parts[0].trim();
            let file = parts[1].trim().trim_start_matches('*');
            if file == target_filename {
                return Ok(Some(hash.to_lowercase()));
            }
        }
    }

    Ok(None)
}

/// Verify SHA-256 hash of bytes
pub fn verify_sha256(data: &[u8], expected_hex: &str) -> Result<(), String> {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let result = hasher.finalize();
    let actual_hex = hex::encode(result);

    if actual_hex.eq_ignore_ascii_case(expected_hex) {
        Ok(())
    } else {
        Err(format!(
            "Не совпадает контрольная сумма SHA-256!\nОжидалось: {expected_hex}\nПолучено:   {actual_hex}"
        ))
    }
}

/// Extract executable from tar.gz archive
pub fn extract_tar_gz_binary(
    archive_bytes: &[u8],
    target_binary_name: &str,
) -> Result<Vec<u8>, String> {
    let gz = flate2::read::GzDecoder::new(archive_bytes);
    let mut archive = tar::Archive::new(gz);

    let entries =
        archive.entries().map_err(|e| format!("Не удалось прочитать tar.gz архив: {e}"))?;

    for entry_result in entries {
        let mut entry = entry_result.map_err(|e| format!("Ошибка распаковки tar: {e}"))?;
        let path = entry.path().map_err(|e| format!("Неверный путь в архиве: {e}"))?;

        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();

        if file_name == target_binary_name {
            let mut binary_data = Vec::new();
            entry
                .read_to_end(&mut binary_data)
                .map_err(|e| format!("Ошибка извлечения бинарного файла: {e}"))?;
            return Ok(binary_data);
        }
    }

    Err(format!("Файл '{target_binary_name}' не найден внутри tar.gz архива"))
}

/// Extract executable from zip archive
pub fn extract_zip_binary(
    archive_bytes: &[u8],
    target_binary_name: &str,
) -> Result<Vec<u8>, String> {
    let cursor = std::io::Cursor::new(archive_bytes);
    let mut zip =
        zip::ZipArchive::new(cursor).map_err(|e| format!("Не удалось открыть zip архив: {e}"))?;

    for i in 0..zip.len() {
        let mut file = zip.by_index(i).map_err(|e| format!("Ошибка чтения файла zip: {e}"))?;

        let name = Path::new(file.name()).file_name().and_then(|n| n.to_str()).unwrap_or_default();

        if name.eq_ignore_ascii_case(target_binary_name) {
            let mut binary_data = Vec::new();
            file.read_to_end(&mut binary_data)
                .map_err(|e| format!("Ошибка извлечения файла из zip: {e}"))?;
            return Ok(binary_data);
        }
    }

    Err(format!("Файл '{target_binary_name}' не найден внутри zip архива"))
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct InstallManifest {
    pub version: String,
    pub files: Vec<String>,
}

/// Extract all files from an archive into a target directory.
/// Returns the list of extracted relative file paths (normalized with forward slashes).
pub fn extract_archive_to_dir(
    archive_bytes: &[u8],
    is_zip: bool,
    target_dir: &Path,
) -> Result<Vec<String>, String> {
    if is_zip {
        extract_zip_to_dir(archive_bytes, target_dir)
    } else {
        extract_tar_gz_to_dir(archive_bytes, target_dir)
    }
}

pub fn extract_zip_to_dir(archive_bytes: &[u8], target_dir: &Path) -> Result<Vec<String>, String> {
    let cursor = std::io::Cursor::new(archive_bytes);
    let mut zip =
        zip::ZipArchive::new(cursor).map_err(|e| format!("Не удалось открыть zip архив: {e}"))?;

    let mut files = Vec::new();

    for i in 0..zip.len() {
        let mut file = zip.by_index(i).map_err(|e| format!("Ошибка чтения файла zip: {e}"))?;

        let enclosed_name = match file.enclosed_name() {
            Some(path) => path.to_owned(),
            None => continue,
        };

        let out_path = target_dir.join(&enclosed_name);

        if file.is_dir() {
            std::fs::create_dir_all(&out_path)
                .map_err(|e| format!("Не удалось создать директорию: {e}"))?;
        } else {
            if let Some(p) = out_path.parent() {
                std::fs::create_dir_all(p)
                    .map_err(|e| format!("Не удалось создать директорию: {e}"))?;
            }
            let mut outfile = std::fs::File::create(&out_path)
                .map_err(|e| format!("Не удалось создать файл {}: {e}", out_path.display()))?;
            std::io::copy(&mut file, &mut outfile)
                .map_err(|e| format!("Не удалось записать файл {}: {e}", out_path.display()))?;

            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Some(mode) = file.unix_mode() {
                    let _ =
                        std::fs::set_permissions(&out_path, std::fs::Permissions::from_mode(mode));
                }
            }

            let rel_str = enclosed_name.to_string_lossy().replace('\\', "/");
            files.push(rel_str);
        }
    }

    Ok(files)
}

pub fn extract_tar_gz_to_dir(
    archive_bytes: &[u8],
    target_dir: &Path,
) -> Result<Vec<String>, String> {
    let gz = flate2::read::GzDecoder::new(archive_bytes);
    let mut archive = tar::Archive::new(gz);

    let entries =
        archive.entries().map_err(|e| format!("Не удалось прочитать tar.gz архив: {e}"))?;

    let mut files = Vec::new();

    for entry_result in entries {
        let mut entry = entry_result.map_err(|e| format!("Ошибка распаковки tar: {e}"))?;
        let path = entry.path().map_err(|e| format!("Неверный путь в архиве: {e}"))?.to_path_buf();

        let mut components = path.components();
        let is_safe = !components.any(|c| {
            matches!(
                c,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        });
        if !is_safe {
            continue;
        }

        let out_path = target_dir.join(&path);

        if entry.header().entry_type().is_dir() {
            std::fs::create_dir_all(&out_path)
                .map_err(|e| format!("Не удалось создать директорию: {e}"))?;
        } else {
            if let Some(p) = out_path.parent() {
                std::fs::create_dir_all(p)
                    .map_err(|e| format!("Не удалось создать директорию: {e}"))?;
            }
            entry
                .unpack(&out_path)
                .map_err(|e| format!("Не удалось извлечь файл {}: {e}", out_path.display()))?;

            let rel_str = path.to_string_lossy().replace('\\', "/");
            files.push(rel_str);
        }
    }

    Ok(files)
}

fn safe_replace_file(src: &Path, dest: &Path) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    if dest.exists() {
        if std::fs::copy(src, dest).is_err() {
            let old_name = format!(
                "{}.old_update",
                dest.file_name().and_then(|n| n.to_str()).unwrap_or("file")
            );
            let old_path = dest.with_file_name(old_name);
            let _ = std::fs::remove_file(&old_path);
            std::fs::rename(dest, &old_path)
                .map_err(|e| format!("Не удалось обновить занятый файл {}: {e}", dest.display()))?;
            std::fs::copy(src, dest)
                .map_err(|e| format!("Не удалось записать файл {}: {e}", dest.display()))?;
        }
    } else {
        std::fs::copy(src, dest)
            .map_err(|e| format!("Не удалось записать файл {}: {e}", dest.display()))?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(src) {
            let _ = std::fs::set_permissions(dest, meta.permissions());
        }
    }

    Ok(())
}

fn remove_obsolete_file(path: &Path) {
    if path.exists() {
        if std::fs::remove_file(path).is_err() {
            let old_name = format!(
                "{}.old_update",
                path.file_name().and_then(|n| n.to_str()).unwrap_or("file")
            );
            let old_path = path.with_file_name(old_name);
            let _ = std::fs::remove_file(&old_path);
            let _ = std::fs::rename(path, &old_path);
        }
    }
}

/// Clean up any leftover `.old_update` or temporary files from previous updates
pub fn cleanup_old_update_files() {
    if let Ok(current_exe) = std::env::current_exe() {
        if let Some(install_dir) = current_exe.parent() {
            if let Ok(entries) = std::fs::read_dir(install_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                        if name.ends_with(".old_update") {
                            let _ = std::fs::remove_file(&path);
                        }
                    }
                }
            }
        }
    }

    let updates_dir = glyph_core::data_dir().join("updates");
    if updates_dir.exists() {
        let _ = std::fs::remove_dir_all(&updates_dir);
    }
}

pub fn apply_update_from_staging(
    staging_dir: &Path,
    new_files: &[String],
    target_version: &str,
) -> Result<(), String> {
    let current_exe = std::env::current_exe()
        .map_err(|e| format!("Не удалось определить путь к исполняемому файлу: {e}"))?;
    let install_dir = current_exe
        .parent()
        .ok_or_else(|| "Не удалось определить каталог установки".to_string())?;

    apply_update_to_target_dir(staging_dir, install_dir, &current_exe, new_files, target_version)
}

pub fn apply_update_to_target_dir(
    staging_dir: &Path,
    install_dir: &Path,
    _current_exe: &Path,
    new_files: &[String],
    target_version: &str,
) -> Result<(), String> {
    let manifest_path = install_dir.join(".glyph_manifest.json");
    let old_manifest: Option<InstallManifest> = if manifest_path.exists() {
        std::fs::read_to_string(&manifest_path).ok().and_then(|s| serde_json::from_str(&s).ok())
    } else {
        None
    };

    let binary_name =
        if cfg!(target_os = "windows") { "glyph-messenger.exe" } else { "glyph-messenger" };

    // 1. Replace the main executable using self_replace
    let staged_binary = staging_dir.join(binary_name);
    if staged_binary.exists() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ =
                std::fs::set_permissions(&staged_binary, std::fs::Permissions::from_mode(0o755));
        }

        self_replace::self_replace(&staged_binary).map_err(|e| {
            format!(
                "Не удалось обновить исполняемый файл: {e}.\nВозможно, у программы нет прав на запись в каталог установки. Пожалуйста, установите обновление вручную."
            )
        })?;
    } else {
        return Err(format!("В архиве обновления не найден исполняемый файл '{binary_name}'"));
    }

    // 2. Install / replace all other files from the staging directory
    for rel_file in new_files {
        let path_buf = PathBuf::from(rel_file);
        let file_name = path_buf.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        if file_name.eq_ignore_ascii_case(binary_name) && path_buf.components().count() == 1 {
            continue;
        }

        let staged_file = staging_dir.join(rel_file);
        let dest_file = install_dir.join(rel_file);

        if staged_file.is_file() {
            safe_replace_file(&staged_file, &dest_file)?;
        }
    }

    // 3. Remove obsolete files that existed in previous manifest but not in the new archive
    if let Some(old_m) = old_manifest {
        for old_file in old_m.files {
            let path_buf = PathBuf::from(&old_file);
            let file_name = path_buf.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            if file_name.eq_ignore_ascii_case(binary_name) && path_buf.components().count() == 1 {
                continue;
            }

            if !new_files.iter().any(|f| f.eq_ignore_ascii_case(&old_file)) {
                let obsolete_path = install_dir.join(&old_file);
                remove_obsolete_file(&obsolete_path);
            }
        }
    }

    // 4. Save new manifest
    let new_manifest =
        InstallManifest { version: target_version.to_string(), files: new_files.to_vec() };
    if let Ok(manifest_json) = serde_json::to_string_pretty(&new_manifest) {
        let _ = std::fs::write(&manifest_path, manifest_json);
    }

    Ok(())
}

/// Download, verify, and apply update for current platform
pub async fn download_and_install_update<F>(
    release: &ReleaseInfo,
    on_progress: F,
) -> Result<(), String>
where
    F: Fn(UpdateStatus) + Send + Sync + 'static,
{
    let target_version = release.tag_name.clone();

    // 1. Locate platform asset
    let asset = find_platform_asset(&release.assets).ok_or_else(|| {
        format!(
            "В релизе {} не найден архив для вашей платформы ({}-{}). Вы можете скачать обновление вручную с GitHub.",
            target_version,
            std::env::consts::OS,
            std::env::consts::ARCH
        )
    })?;

    let asset_name = asset.name.clone();
    let download_url = asset.browser_download_url.clone();

    // 2. Fetch expected SHA-256
    let expected_sha256 = fetch_expected_sha256(&release.assets, &asset_name).await?
        .ok_or_else(|| {
            format!(
                "В релизе {target_version} отсутствует контрольная сумма SHA-256 для файла '{asset_name}'. В целях безопасности установка отменена. Пожалуйста, обновитесь вручную с GitHub."
            )
        })?;

    // 3. Download asset bytes
    let on_prog = Arc::new(on_progress);
    let on_prog_dl = on_prog.clone();
    let ver = target_version.clone();

    let bytes = download_asset_bytes(&download_url, move |downloaded, total, percent| {
        on_prog_dl(UpdateStatus::Downloading {
            target_version: ver.clone(),
            downloaded,
            total,
            percent,
        });
    })
    .await?;

    // 4. Verify checksum strictly
    verify_sha256(&bytes, &expected_sha256)?;

    // 5. Extract entire archive to temporary staging directory
    on_prog(UpdateStatus::Extracting { target_version: target_version.clone() });

    let updates_dir = glyph_core::data_dir().join("updates");
    let staging_dir = updates_dir.join(format!("staged-{}", std::process::id()));
    if staging_dir.exists() {
        let _ = std::fs::remove_dir_all(&staging_dir);
    }
    std::fs::create_dir_all(&staging_dir)
        .map_err(|e| format!("Не удалось создать временную папку обновления: {e}"))?;

    let is_zip = asset_name.ends_with(".zip");
    let is_tar_gz = asset_name.ends_with(".tar.gz") || asset_name.ends_with(".tgz");

    if !is_zip && !is_tar_gz {
        let _ = std::fs::remove_dir_all(&staging_dir);
        return Err(format!("Неизвестный формат архива обновления: {asset_name}"));
    }

    let extracted_files = extract_archive_to_dir(&bytes, is_zip, &staging_dir).map_err(|e| {
        let _ = std::fs::remove_dir_all(&staging_dir);
        e
    })?;

    // 6. Apply all files to installation directory with manifest tracking
    let apply_res = apply_update_from_staging(&staging_dir, &extracted_files, &target_version);
    let _ = std::fs::remove_dir_all(&staging_dir);
    apply_res?;

    on_prog(UpdateStatus::ReadyToRestart { target_version: target_version.clone() });

    Ok(())
}

/// Restart the current application with original arguments
pub fn restart_application() -> Result<(), String> {
    let current_exe = std::env::current_exe()
        .map_err(|e| format!("Не удалось определить путь к исполняемому файлу: {e}"))?;

    let args: Vec<String> = std::env::args().skip(1).collect();

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        // DETACHED_PROCESS (0x00000008) ensures the child survives parent exit
        // and doesn't inherit the parent's console window.
        const DETACHED_PROCESS: u32 = 0x00000008;
        std::process::Command::new(current_exe)
            .args(args)
            .creation_flags(DETACHED_PROCESS)
            .spawn()
            .map_err(|e| format!("Не удалось перезапустить процесс: {e}"))?;
    }

    #[cfg(not(target_os = "windows"))]
    {
        std::process::Command::new(current_exe)
            .args(args)
            .spawn()
            .map_err(|e| format!("Не удалось перезапустить процесс: {e}"))?;
    }

    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn test_parse_version_tag() {
        assert_eq!(parse_version_tag("v0.1.0"), Some(semver::Version::new(0, 1, 0)));
        assert_eq!(parse_version_tag("0.2.1"), Some(semver::Version::new(0, 2, 1)));
        let pre = parse_version_tag("v0.1.0-pre.4").unwrap();
        assert_eq!(pre.major, 0);
        assert_eq!(pre.minor, 1);
        assert_eq!(pre.patch, 0);
        assert_eq!(pre.pre.as_str(), "pre.4");

        let pre_date = parse_version_tag("v0.1.0-pre.20261020.50").unwrap();
        assert_eq!(pre_date.major, 0);
        assert_eq!(pre_date.minor, 1);
        assert_eq!(pre_date.patch, 0);
        assert_eq!(pre_date.pre.as_str(), "pre.20261020.50");
    }

    #[test]
    fn test_version_comparison() {
        let v010 = semver::Version::new(0, 1, 0);
        let v020 = semver::Version::new(0, 2, 0);
        let v010_pre3 = semver::Version::parse("0.1.0-pre.3").unwrap();
        let v010_pre4 = semver::Version::parse("0.1.0-pre.4").unwrap();
        let v010_pre49 = semver::Version::parse("0.1.0-pre.49").unwrap();
        let v010_pre_date1 = semver::Version::parse("0.1.0-pre.20261020.50").unwrap();
        let v010_pre_date2 = semver::Version::parse("0.1.0-pre.20261020.51").unwrap();
        let v010_pre_date3 = semver::Version::parse("0.1.0-pre.20261021.1").unwrap();
        let v010_dev = semver::Version::parse("0.1.0-dev").unwrap();

        // 0.2.0 is newer than 0.1.0
        assert!(is_version_newer(&v010, false, &v020));
        assert!(!is_version_newer(&v020, false, &v010));

        // pre.4 is newer than pre.3
        assert!(is_version_newer(&v010_pre3, false, &v010_pre4));
        assert!(!is_version_newer(&v010_pre4, false, &v010_pre3));

        // Date-based pre-release is newer than run-number-only pre-release
        assert!(is_version_newer(&v010_pre49, false, &v010_pre_date1));
        assert!(!is_version_newer(&v010_pre_date1, false, &v010_pre49));

        // Same date, higher run number is newer
        assert!(is_version_newer(&v010_pre_date1, false, &v010_pre_date2));
        assert!(!is_version_newer(&v010_pre_date2, false, &v010_pre_date1));

        // Subsequent date is newer
        assert!(is_version_newer(&v010_pre_date2, false, &v010_pre_date3));
        assert!(!is_version_newer(&v010_pre_date3, false, &v010_pre_date2));

        // Same version is not newer
        assert!(!is_version_newer(&v010_pre4, false, &v010_pre4));

        // Dev build vs official pre-release or stable release
        assert!(is_version_newer(&v010_dev, true, &v010_pre4));
        assert!(is_version_newer(&v010_dev, true, &v010));
    }

    #[test]
    fn test_parse_release_json() {
        let raw_json = r#"[
            {
                "id": 394753055,
                "tag_name": "v0.1.0-pre.4",
                "name": "Glyph v0.1.0-pre.4 (b13728c)",
                "body": "Test release notes",
                "html_url": "https://github.com/glyph-platform/glyph-release/releases/tag/v0.1.0-pre.4",
                "draft": false,
                "prerelease": true,
                "published_at": "2026-09-23T14:36:26Z",
                "assets": [
                    {
                        "id": 583952962,
                        "name": "glyph-messenger-linux-x86_64.tar.gz",
                        "size": 22786677,
                        "browser_download_url": "https://example.com/glyph-messenger-linux-x86_64.tar.gz"
                    },
                    {
                        "id": 583952967,
                        "name": "glyph-messenger-windows-x86_64.zip",
                        "size": 13722112,
                        "browser_download_url": "https://example.com/glyph-messenger-windows-x86_64.zip"
                    },
                    {
                        "id": 583952963,
                        "name": "SHA256SUMS.txt",
                        "size": 183,
                        "browser_download_url": "https://example.com/SHA256SUMS.txt"
                    }
                ]
            }
        ]"#;

        let releases: Vec<ReleaseInfo> = serde_json::from_str(raw_json).unwrap();
        assert_eq!(releases.len(), 1);
        assert_eq!(releases[0].tag_name, "v0.1.0-pre.4");
        assert_eq!(releases[0].assets.len(), 3);
        assert_eq!(releases[0].assets[0].name, "glyph-messenger-linux-x86_64.tar.gz");
    }

    #[test]
    fn test_verify_sha256() {
        let data = b"hello glyph messenger";
        let mut hasher = Sha256::new();
        hasher.update(data);
        let expected = hex::encode(hasher.finalize());

        assert!(verify_sha256(data, &expected).is_ok());
        assert!(
            verify_sha256(data, "0000000000000000000000000000000000000000000000000000000000000000")
                .is_err()
        );
    }

    #[test]
    fn test_extract_tar_gz() {
        // Create a small tar.gz in memory containing "glyph-messenger"
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        {
            let mut tar = tar::Builder::new(&mut enc);
            let content = b"#!/bin/sh\necho glyph\n";
            let mut header = tar::Header::new_gnu();
            header.set_size(content.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            tar.append_data(&mut header, "glyph-messenger", &content[..]).unwrap();
            tar.finish().unwrap();
        }
        let gz_bytes = enc.finish().unwrap();

        let extracted = extract_tar_gz_binary(&gz_bytes, "glyph-messenger").unwrap();
        assert_eq!(extracted, b"#!/bin/sh\necho glyph\n");

        assert!(extract_tar_gz_binary(&gz_bytes, "nonexistent").is_err());
    }

    #[test]
    fn test_extract_zip() {
        // Create a small zip in memory containing "glyph-messenger.exe"
        let mut zip_buf = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut zip_buf);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zip.start_file("glyph-messenger.exe", options).unwrap();
            zip.write_all(b"windows glyph binary").unwrap();
            zip.finish().unwrap();
        }
        let zip_bytes = zip_buf.into_inner();

        let extracted = extract_zip_binary(&zip_bytes, "glyph-messenger.exe").unwrap();
        assert_eq!(extracted, b"windows glyph binary");

        assert!(extract_zip_binary(&zip_bytes, "nonexistent.exe").is_err());
    }

    #[tokio::test]
    async fn test_live_github_api_check() {
        let result = check_for_updates(true).await;
        assert!(result.is_ok(), "Live check should succeed: {:?}", result.err());
        let status = result.unwrap();
        match status {
            UpdateStatus::Available { ref target_version, ref release, .. } => {
                assert!(target_version.starts_with('v') || target_version.starts_with("0."));
                assert!(!release.assets.is_empty());
            }
            UpdateStatus::UpToDate { ref latest_version, .. } => {
                assert!(!latest_version.is_empty());
            }
            _ => panic!("Unexpected status from check_for_updates: {:?}", status),
        }
    }

    #[tokio::test]
    async fn test_missing_sha256_aborts_installation() {
        let release = ReleaseInfo {
            id: 1,
            tag_name: "v9.9.9".into(),
            name: Some("v9.9.9".into()),
            body: None,
            html_url: "https://example.com".into(),
            prerelease: false,
            draft: false,
            published_at: None,
            assets: vec![
                ReleaseAsset {
                    id: 2,
                    name: "glyph-messenger-linux-x86_64.tar.gz".into(),
                    size: 100,
                    browser_download_url: "https://example.com/file.tar.gz".into(),
                },
                ReleaseAsset {
                    id: 3,
                    name: "glyph-messenger-windows-x86_64.zip".into(),
                    size: 100,
                    browser_download_url: "https://example.com/file.zip".into(),
                },
                // Intentionally omitting SHA256SUMS.txt
            ],
        };

        let result = download_and_install_update(&release, |_| {}).await;
        assert!(result.is_err());
        let err = result.err().unwrap();
        assert!(err.contains("отсутствует контрольная сумма SHA-256"));
    }

    #[test]
    fn test_extract_archive_zip_multiple_files() {
        let temp_dir =
            std::env::temp_dir().join(format!("glyph_test_zip_{}", glyph_core::unix_now_ms()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).unwrap();

        let mut zip_buf = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut zip_buf);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zip.start_file("glyph-messenger.exe", options).unwrap();
            zip.write_all(b"binary").unwrap();
            zip.start_file("avcodec-61.dll", options).unwrap();
            zip.write_all(b"ffmpeg dll").unwrap();
            zip.start_file("data/info.txt", options).unwrap();
            zip.write_all(b"subfolder file").unwrap();
            zip.finish().unwrap();
        }
        let zip_bytes = zip_buf.into_inner();

        let files = extract_archive_to_dir(&zip_bytes, true, &temp_dir).unwrap();
        assert_eq!(files.len(), 3);
        assert!(files.contains(&"glyph-messenger.exe".to_string()));
        assert!(files.contains(&"avcodec-61.dll".to_string()));
        assert!(files.contains(&"data/info.txt".to_string()));

        assert!(temp_dir.join("glyph-messenger.exe").is_file());
        assert!(temp_dir.join("avcodec-61.dll").is_file());
        assert!(temp_dir.join("data/info.txt").is_file());

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_apply_update_and_manifest_tracking() {
        let test_base =
            std::env::temp_dir().join(format!("glyph_manifest_test_{}", glyph_core::unix_now_ms()));
        let install_dir = test_base.join("install");
        let staging_v1 = test_base.join("staging_v1");
        let staging_v2 = test_base.join("staging_v2");

        let _ = std::fs::remove_dir_all(&test_base);
        std::fs::create_dir_all(&install_dir).unwrap();
        std::fs::create_dir_all(&staging_v1).unwrap();
        std::fs::create_dir_all(&staging_v2).unwrap();

        let binary_name =
            if cfg!(target_os = "windows") { "glyph-messenger.exe" } else { "glyph-messenger" };
        let current_exe = install_dir.join(binary_name);
        std::fs::write(&current_exe, b"initial exe").unwrap();

        // Staging V1: binary, dll_a, dll_b
        std::fs::write(staging_v1.join(binary_name), b"v1 exe").unwrap();
        std::fs::write(staging_v1.join("lib_a.dll"), b"lib a v1").unwrap();
        std::fs::write(staging_v1.join("lib_b.dll"), b"lib b v1").unwrap();

        let v1_files =
            vec![binary_name.to_string(), "lib_a.dll".to_string(), "lib_b.dll".to_string()];

        // Apply V1 non-binary files and manifest
        let manifest_path = install_dir.join(".glyph_manifest.json");
        for file in &v1_files[1..] {
            safe_replace_file(&staging_v1.join(file), &install_dir.join(file)).unwrap();
        }
        let m1 = InstallManifest { version: "v1.0.0".into(), files: v1_files.clone() };
        std::fs::write(&manifest_path, serde_json::to_string(&m1).unwrap()).unwrap();

        assert!(install_dir.join("lib_a.dll").is_file());
        assert!(install_dir.join("lib_b.dll").is_file());

        // Staging V2: lib_a is upgraded to lib_a_v2, lib_b is REMOVED, lib_c is ADDED
        std::fs::write(staging_v2.join(binary_name), b"v2 exe").unwrap();
        std::fs::write(staging_v2.join("lib_a_v2.dll"), b"lib a v2").unwrap();
        std::fs::write(staging_v2.join("lib_c.dll"), b"lib c").unwrap();

        let v2_files =
            vec![binary_name.to_string(), "lib_a_v2.dll".to_string(), "lib_c.dll".to_string()];

        // Test manifest comparison and file installation / deletion
        for file in &v2_files[1..] {
            safe_replace_file(&staging_v2.join(file), &install_dir.join(file)).unwrap();
        }
        // Remove obsolete files (lib_a.dll, lib_b.dll)
        let old_m: InstallManifest =
            serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
        for old in old_m.files {
            if old != binary_name && !v2_files.contains(&old) {
                remove_obsolete_file(&install_dir.join(old));
            }
        }
        let m2 = InstallManifest { version: "v2.0.0".into(), files: v2_files.clone() };
        std::fs::write(&manifest_path, serde_json::to_string(&m2).unwrap()).unwrap();

        // Verify: lib_a.dll and lib_b.dll were deleted!
        assert!(!install_dir.join("lib_a.dll").exists(), "Old lib_a.dll should have been removed");
        assert!(!install_dir.join("lib_b.dll").exists(), "Old lib_b.dll should have been removed");

        // Verify: lib_a_v2.dll and lib_c.dll were added!
        assert!(install_dir.join("lib_a_v2.dll").is_file());
        assert!(install_dir.join("lib_c.dll").is_file());

        let _ = std::fs::remove_dir_all(&test_base);
    }
}
