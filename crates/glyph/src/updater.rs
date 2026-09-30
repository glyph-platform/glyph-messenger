use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;

use gpui_kit::component::WindowExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const REPO_OWNER: &str = "glyph-messenger";
pub const REPO_NAME: &str = "glyph-release";
pub const REPO_URL: &str = "https://github.com/glyph-messenger/glyph-release";
pub const GITHUB_API_RELEASES_URL: &str =
    "https://api.github.com/repos/glyph-messenger/glyph-release/releases";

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

impl gpui_kit::Global for UpdaterState {}

impl UpdaterState {
    pub fn global(cx: &gpui_kit::App) -> &Self {
        cx.global()
    }

    pub fn global_mut(cx: &mut gpui_kit::App) -> &mut Self {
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

pub fn trigger_check(window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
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

            let _ = cx.update(|window, cx| {
                match result {
                    Ok(status) => {
                        if let UpdateStatus::Available { ref target_version, .. } = status {
                            window.push_notification(
                                format!("Доступна новая версия Glyph {target_version}!"),
                                cx,
                            );
                        }
                        UpdaterState::global_mut(cx).status = status;
                    }
                    Err(err) => {
                        UpdaterState::global_mut(cx).status =
                            UpdateStatus::Error { message: err.clone() };
                        window.push_notification(format!("Ошибка проверки обновлений: {err}"), cx);
                    }
                }
                cx.refresh_windows();
            });
        })
        .detach();
}

pub fn trigger_install(
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
    release: ReleaseInfo,
) {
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

    let (raw_str, is_dev) = if let Some(tag) = build_tag
        .filter(|t| parse_version_tag(t).is_some())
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
        if let Some(a) = assets.iter().find(|a| a.name == "glyph-linux-x86_64.tar.gz") {
            return Some(a);
        }
        assets.iter().find(|a| a.name.contains("linux") && a.name.ends_with(".tar.gz"))
    }

    #[cfg(target_os = "windows")]
    {
        #[cfg(target_arch = "x86_64")]
        if let Some(a) = assets.iter().find(|a| a.name == "glyph-windows-x86_64.zip") {
            return Some(a);
        }
        assets.iter().find(|a| a.name.to_lowercase().contains("windows") && a.name.ends_with(".zip"))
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

    #[cfg(not(any(
        target_os = "linux",
        target_os = "windows",
        target_os = "macos",
    )))]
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

    // 5. Extract executable
    on_prog(UpdateStatus::Extracting { target_version: target_version.clone() });

    let binary_name = if cfg!(target_os = "windows") { "glyph.exe" } else { "glyph" };

    let binary_bytes = if asset_name.ends_with(".tar.gz") || asset_name.ends_with(".tgz") {
        extract_tar_gz_binary(&bytes, binary_name)?
    } else if asset_name.ends_with(".zip") {
        extract_zip_binary(&bytes, binary_name)?
    } else {
        return Err(format!("Неизвестный формат архива обновления: {asset_name}"));
    };

    // 6. Write to temp file and self-replace
    let temp_dir = glyph_core::data_dir().join("updates");
    std::fs::create_dir_all(&temp_dir)
        .map_err(|e| format!("Не удалось создать папку обновлений: {e}"))?;

    let temp_file = if cfg!(target_os = "windows") {
        temp_dir.join(format!("glyph-new-{}.exe", std::process::id()))
    } else {
        temp_dir.join(format!("glyph-new-{}", std::process::id()))
    };
    {
        let mut file = std::fs::File::create(&temp_file)
            .map_err(|e| format!("Не удалось создать временный файл: {e}"))?;
        file.write_all(&binary_bytes)
            .map_err(|e| format!("Ошибка записи файла обновления: {e}"))?;
        file.flush().map_err(|e| format!("Ошибка сброса буфера: {e}"))?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&temp_file, std::fs::Permissions::from_mode(0o755));
    }

    self_replace::self_replace(&temp_file).map_err(|e| {
        let _ = std::fs::remove_file(&temp_file);
        format!(
            "Не удалось автоматически заменить исполняемый файл: {e}.\nВозможно, у программы нет прав на запись в каталог установки. Пожалуйста, установите обновление вручную."
        )
    })?;

    let _ = std::fs::remove_file(&temp_file);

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

    #[test]
    fn test_parse_version_tag() {
        assert_eq!(parse_version_tag("v0.1.0"), Some(semver::Version::new(0, 1, 0)));
        assert_eq!(parse_version_tag("0.2.1"), Some(semver::Version::new(0, 2, 1)));
        let pre = parse_version_tag("v0.1.0-pre.4").unwrap();
        assert_eq!(pre.major, 0);
        assert_eq!(pre.minor, 1);
        assert_eq!(pre.patch, 0);
        assert_eq!(pre.pre.as_str(), "pre.4");
    }

    #[test]
    fn test_version_comparison() {
        let v010 = semver::Version::new(0, 1, 0);
        let v020 = semver::Version::new(0, 2, 0);
        let v010_pre3 = semver::Version::parse("0.1.0-pre.3").unwrap();
        let v010_pre4 = semver::Version::parse("0.1.0-pre.4").unwrap();
        let v010_dev = semver::Version::parse("0.1.0-dev").unwrap();

        // 0.2.0 is newer than 0.1.0
        assert!(is_version_newer(&v010, false, &v020));
        assert!(!is_version_newer(&v020, false, &v010));

        // pre.4 is newer than pre.3
        assert!(is_version_newer(&v010_pre3, false, &v010_pre4));
        assert!(!is_version_newer(&v010_pre4, false, &v010_pre3));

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
                "html_url": "https://github.com/glyph-messenger/glyph-release/releases/tag/v0.1.0-pre.4",
                "draft": false,
                "prerelease": true,
                "published_at": "2026-09-23T14:36:26Z",
                "assets": [
                    {
                        "id": 583952962,
                        "name": "glyph-linux-x86_64.tar.gz",
                        "size": 22786677,
                        "browser_download_url": "https://example.com/glyph-linux-x86_64.tar.gz"
                    },
                    {
                        "id": 583952967,
                        "name": "glyph-windows-x86_64.zip",
                        "size": 13722112,
                        "browser_download_url": "https://example.com/glyph-windows-x86_64.zip"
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
        assert_eq!(releases[0].assets[0].name, "glyph-linux-x86_64.tar.gz");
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
        // Create a small tar.gz in memory containing "glyph"
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        {
            let mut tar = tar::Builder::new(&mut enc);
            let content = b"#!/bin/sh\necho glyph\n";
            let mut header = tar::Header::new_gnu();
            header.set_size(content.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            tar.append_data(&mut header, "glyph", &content[..]).unwrap();
            tar.finish().unwrap();
        }
        let gz_bytes = enc.finish().unwrap();

        let extracted = extract_tar_gz_binary(&gz_bytes, "glyph").unwrap();
        assert_eq!(extracted, b"#!/bin/sh\necho glyph\n");

        assert!(extract_tar_gz_binary(&gz_bytes, "nonexistent").is_err());
    }

    #[test]
    fn test_extract_zip() {
        // Create a small zip in memory containing "glyph.exe"
        let mut zip_buf = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut zip_buf);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zip.start_file("glyph.exe", options).unwrap();
            zip.write_all(b"windows glyph binary").unwrap();
            zip.finish().unwrap();
        }
        let zip_bytes = zip_buf.into_inner();

        let extracted = extract_zip_binary(&zip_bytes, "glyph.exe").unwrap();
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
                    name: "glyph-linux-x86_64.tar.gz".into(),
                    size: 100,
                    browser_download_url: "https://example.com/file.tar.gz".into(),
                },
                // Intentionally omitting SHA256SUMS.txt
            ],
        };

        let result = download_and_install_update(&release, |_| {}).await;
        assert!(result.is_err());
        let err = result.err().unwrap();
        assert!(err.contains("отсутствует контрольная сумма SHA-256"));
    }
}
