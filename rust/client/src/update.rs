use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::process::Command as TokioCommand;
use tokio::time::timeout;

pub const RELEASES_URL: &str = "https://github.com/Solmus/Camcore-Suite/releases/latest";
pub const API_LATEST_URL: &str =
    "https://api.github.com/repos/Solmus/Camcore-Suite/releases/latest";
pub const USER_AGENT: &str = concat!("Camcore-Client/", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseAsset {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub digest: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DownloadedUpdate {
    pub path: PathBuf,
    pub kind: AssetKind,
    pub replaced_running: bool,
    pub version: String,
}

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub tag: String,
    pub version: String,
    pub notes: String,
    pub html_url: String,
    pub assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetKind {
    AppImage,
    Deb,
    Rpm,
    Sh,
}

impl AssetKind {
    pub fn extension(self) -> &'static str {
        match self {
            AssetKind::AppImage => "AppImage",
            AssetKind::Deb => "deb",
            AssetKind::Rpm => "rpm",
            AssetKind::Sh => "sh",
        }
    }
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn parse_version(raw: &str) -> (u64, u64, u64) {
    let clean = raw.trim().trim_start_matches(['v', 'V']);
    let mut parts = clean
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .next()
        .unwrap_or("")
        .split('.');
    let major = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let minor = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let patch = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    (major, minor, patch)
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    parse_version(latest) > parse_version(current)
}

pub fn parse_latest_release(value: &Value) -> Result<ReleaseInfo, String> {
    let tag = value
        .get("tag_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "release sem tag_name".to_string())?
        .to_string();
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    let notes = value
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let html_url = value
        .get("html_url")
        .and_then(|v| v.as_str())
        .filter(|v| !v.is_empty())
        .unwrap_or(RELEASES_URL)
        .to_string();
    let mut assets = Vec::new();
    if let Some(list) = value.get("assets").and_then(|v| v.as_array()) {
        for item in list {
            let name = match item.get("name").and_then(|v| v.as_str()) {
                Some(name) if !name.is_empty() => name.to_string(),
                _ => continue,
            };
            let url = match item.get("browser_download_url").and_then(|v| v.as_str()) {
                Some(url) if is_official_download_url(url) => url.to_string(),
                _ => continue,
            };
            let size = item.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            let digest = item
                .get("digest")
                .and_then(|v| v.as_str())
                .map(|s| s.trim_start_matches("sha256:").to_string())
                .filter(|s| s.len() == 64);
            assets.push(ReleaseAsset {
                name,
                url,
                size,
                digest,
            });
        }
    }
    Ok(ReleaseInfo {
        tag,
        version,
        notes,
        html_url,
        assets,
    })
}

pub const OFFICIAL_DOWNLOAD_PREFIX: &str =
    "https://github.com/Solmus/Camcore-Suite/releases/download/";

pub fn is_official_download_url(url: &str) -> bool {
    url.starts_with(OFFICIAL_DOWNLOAD_PREFIX) && !url.contains(char::is_whitespace)
}

pub fn select_checksum_asset<'a>(release: &'a ReleaseInfo) -> Option<&'a ReleaseAsset> {
    let ver = release.tag.trim_start_matches(['v', 'V']);
    let named = format!("camcore_client_V{ver}.SHA256SUMS");
    release
        .assets
        .iter()
        .find(|a| a.name == named)
        .or_else(|| release.assets.iter().find(|a| a.name == "SHA256SUMS"))
}

/// Extrai o SHA-256 de um arquivo no formato do `sha256sum` para o asset.
pub fn parse_sha256sums(text: &str, filename: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(2, char::is_whitespace);
        let hash = parts.next().unwrap_or("").trim();
        let name = parts.next().unwrap_or("").trim().trim_start_matches('*');
        if hash.len() == 64
            && hash.chars().all(|c| c.is_ascii_hexdigit())
            && name == filename
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

async fn fetch_checksum_text(url: &str) -> Result<String, String> {
    if !is_official_download_url(url) {
        return Err("origem do SHA256SUMS não é o repositório oficial".into());
    }
    let mut cmd = TokioCommand::new("curl");
    cmd.args([
        "--fail",
        "--location",
        "--silent",
        "--show-error",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-time",
        "20",
        "--user-agent",
        USER_AGENT,
        url,
    ]);
    cmd.stdin(Stdio::null());
    cmd.kill_on_drop(true);
    let output = match timeout(Duration::from_secs(25), cmd.output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(err)) => {
            return Err(if err.kind() == std::io::ErrorKind::NotFound {
                "curl não está instalado".into()
            } else {
                format!("falha ao executar curl: {err}")
            })
        }
        Err(_) => return Err("tempo limite ao baixar SHA256SUMS".into()),
    };
    if !output.status.success() {
        return Err("não foi possível baixar o SHA256SUMS da release".into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

async fn expected_sha256(
    release: &ReleaseInfo,
    asset: &ReleaseAsset,
) -> Result<String, String> {
    if let Some(checksum_asset) = select_checksum_asset(release) {
        let text = fetch_checksum_text(&checksum_asset.url).await?;
        if let Some(hash) = parse_sha256sums(&text, &asset.name) {
            if let Some(digest) = &asset.digest {
                if !digest.eq_ignore_ascii_case(&hash) {
                    return Err("SHA256SUMS e digest da release divergem".into());
                }
            }
            return Ok(hash);
        }
        return Err(format!(
            "{} não está listado em {}",
            asset.name, checksum_asset.name
        ));
    }
    if let Some(digest) = &asset.digest {
        if digest.len() == 64 && digest.chars().all(|c| c.is_ascii_hexdigit()) {
            return Ok(digest.to_ascii_lowercase());
        }
    }
    Err("checksum SHA-256 ausente na release; download recusado".into())
}

pub async fn fetch_latest_release() -> Result<ReleaseInfo, String> {
    let mut cmd = TokioCommand::new("curl");
    cmd.args([
        "--fail",
        "--location",
        "--silent",
        "--show-error",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-time",
        "20",
        "--user-agent",
        USER_AGENT,
        "-H",
        "Accept: application/vnd.github+json",
        API_LATEST_URL,
    ]);
    cmd.stdin(Stdio::null());
    cmd.kill_on_drop(true);
    let output = match timeout(Duration::from_secs(25), cmd.output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(err)) => {
            return Err(if err.kind() == std::io::ErrorKind::NotFound {
                "curl não está instalado".into()
            } else {
                format!("falha ao executar curl: {err}")
            })
        }
        Err(_) => return Err("tempo limite ao consultar o GitHub".into()),
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("GitHub respondeu {}", output.status)
        } else {
            stderr
        });
    }
    let value: Value = serde_json::from_slice(&output.stdout)
        .map_err(|err| format!("resposta inválida do GitHub: {err}"))?;
    parse_latest_release(&value)
}

pub fn detect_asset_kind() -> AssetKind {
    if std::env::var_os("APPIMAGE").is_some() {
        return AssetKind::AppImage;
    }
    if let Ok(exe) = std::env::current_exe() {
        let name = exe.to_string_lossy().to_ascii_lowercase();
        if name.ends_with(".appimage") {
            return AssetKind::AppImage;
        }
    }
    if Path::new("/usr/bin/dpkg").exists() {
        AssetKind::Deb
    } else if Path::new("/usr/bin/rpm").exists()
        || Path::new("/usr/bin/dnf").exists()
        || Path::new("/usr/bin/zypper").exists()
    {
        AssetKind::Rpm
    } else {
        AssetKind::AppImage
    }
}

pub fn select_client_asset<'a>(
    release: &'a ReleaseInfo,
    kind: AssetKind,
) -> Option<&'a ReleaseAsset> {
    let ver = release.tag.trim_start_matches(['v', 'V']);
    let expected = format!("camcore_client_V{}.{}", ver, kind.extension());
    if let Some(asset) = release.assets.iter().find(|a| a.name == expected) {
        return Some(asset);
    }
    // Fallback tolerando diferenças de caixa na extensão.
    let prefix = format!("camcore_client_V{}.", ver);
    let ext = kind.extension().to_ascii_lowercase();
    release.assets.iter().find(|a| {
        a.name.starts_with(&prefix) && a.name.to_ascii_lowercase().ends_with(&format!(".{ext}"))
    })
}

pub fn asset_download_dir() -> PathBuf {
    if let Some(downloads) = dirs::download_dir() {
        if downloads.exists() || std::fs::create_dir_all(&downloads).is_ok() {
            return downloads;
        }
    }
    if let Some(home) = dirs::home_dir() {
        let downloads = home.join("Downloads");
        if std::fs::create_dir_all(&downloads).is_ok() {
            return downloads;
        }
    }
    update_cache_dir()
}

pub fn update_cache_dir() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("camcore-client-v1.16")
        .join("updates")
}

async fn sha256_file(path: &Path) -> Result<String, String> {
    let mut cmd = TokioCommand::new("sha256sum");
    cmd.arg(path);
    cmd.stdin(Stdio::null());
    cmd.kill_on_drop(true);
    let output = match timeout(Duration::from_secs(30), cmd.output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(err)) => return Err(format!("falha ao executar sha256sum: {err}")),
        Err(_) => return Err("tempo limite ao calcular SHA-256".into()),
    };
    if !output.status.success() {
        return Err("não foi possível calcular o SHA-256 do arquivo".into());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.split_whitespace()
        .next()
        .map(String::from)
        .ok_or_else(|| "saída inválida do sha256sum".to_string())
}

pub async fn download_and_verify(
    release: &ReleaseInfo,
    asset: &ReleaseAsset,
    kind: AssetKind,
) -> Result<PathBuf, String> {
    if !is_official_download_url(&asset.url) {
        return Err("download recusado: origem fora do repositório oficial".into());
    }
    let expected = expected_sha256(release, asset).await?;
    let dir = if kind == AssetKind::AppImage {
        update_cache_dir()
    } else {
        asset_download_dir()
    };
    std::fs::create_dir_all(&dir).map_err(|err| format!("não foi possível criar {}: {err}", dir.display()))?;
    let dest = dir.join(&asset.name);
    let temp = dir.join(format!("{}.part", asset.name));
    let _ = std::fs::remove_file(&temp);

    let temp_string = temp.to_string_lossy().to_string();
    let url_string = asset.url.clone();
    let mut cmd = TokioCommand::new("curl");
    cmd.args([
        "--fail",
        "--location",
        "--silent",
        "--show-error",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-time",
        "300",
        "--user-agent",
        USER_AGENT,
        "--output",
        &temp_string,
        &url_string,
    ]);
    cmd.stdin(Stdio::null());
    cmd.kill_on_drop(true);
    let output = match timeout(Duration::from_secs(310), cmd.output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(err)) => {
            let _ = std::fs::remove_file(&temp);
            return Err(if err.kind() == std::io::ErrorKind::NotFound {
                "curl não está instalado".into()
            } else {
                format!("falha ao executar curl: {err}")
            });
        }
        Err(_) => {
            let _ = std::fs::remove_file(&temp);
            return Err("tempo limite ao baixar a atualização".into());
        }
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let _ = std::fs::remove_file(&temp);
        return Err(if stderr.is_empty() {
            format!("download falhou ({})", output.status)
        } else {
            stderr
        });
    }

    let actual = sha256_file(&temp).await?;
    if !actual.eq_ignore_ascii_case(&expected) {
        let _ = std::fs::remove_file(&temp);
        return Err("SHA-256 do arquivo baixado não confere com o SHA256SUMS da release".into());
    }

    if kind == AssetKind::AppImage || kind == AssetKind::Sh {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o755));
        }
    }
    std::fs::rename(&temp, &dest)
        .map_err(|err| format!("não foi possível salvar em {}: {err}", dest.display()))?;
    Ok(dest)
}

/// Para AppImage em execução, substitui o arquivo de forma atômica.
/// Retorna (caminho_final, substituiu_appimage_em_execucao).
pub fn install_downloaded_asset(
    kind: AssetKind,
    downloaded: &Path,
) -> Result<(PathBuf, bool), String> {
    if kind != AssetKind::AppImage {
        return Ok((downloaded.to_path_buf(), false));
    }
    let target = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::current_exe().ok().filter(|p| {
                p.to_string_lossy().to_ascii_lowercase().ends_with(".appimage")
            })
        });
    let Some(target) = target else {
        return Ok((downloaded.to_path_buf(), false));
    };
    let parent = target
        .parent()
        .ok_or_else(|| "caminho do AppImage inválido".to_string())?;
    if !parent.exists() {
        return Ok((downloaded.to_path_buf(), false));
    }
    let tmp = parent.join(format!(
        ".{}.update-new",
        target
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "camcore.AppImage".into())
    ));
    if let Err(err) = std::fs::copy(downloaded, &tmp) {
        return Err(format!("não foi possível preparar o novo AppImage: {err}"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
    }
    if let Err(err) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("não foi possível substituir o AppImage: {err}"));
    }
    let _ = std::fs::remove_file(downloaded);
    Ok((target, true))
}

pub fn shorten_notes(notes: &str, max_chars: usize) -> String {
    let trimmed = notes.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(max_chars).collect();
    out.push_str("\n…");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison_handles_empty_patch() {
        assert_eq!(parse_version("v1.16"), (1, 16, 0));
        assert_eq!(parse_version("1.16.0"), (1, 16, 0));
        assert!(is_newer("v1.16", "1.16.0") == false);
        assert!(is_newer("v1.17", "1.16.0"));
        assert!(is_newer("1.16.1", "1.16.0"));
        assert!(!is_newer("1.15", "1.16.0"));
    }

    #[test]
    fn parses_release_and_selects_client_assets() {
        let payload: Value = serde_json::from_str(r##"{
            "tag_name": "v1.17",
            "body": "Novidades: teste",
            "html_url": "https://github.com/Solmus/Camcore-Suite/releases/tag/v1.17",
            "assets": [
                {"name":"camcore_client_V1.17.AppImage","browser_download_url":"https://github.com/Solmus/Camcore-Suite/releases/download/v1.17/camcore_client_V1.17.AppImage","size":10,"digest":"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
                {"name":"camcore_client_V1.17.deb","browser_download_url":"https://github.com/Solmus/Camcore-Suite/releases/download/v1.17/camcore_client_V1.17.deb","size":10},
                {"name":"camcore_client_V1.17.rpm","browser_download_url":"https://github.com/Solmus/Camcore-Suite/releases/download/v1.17/camcore_client_V1.17.rpm","size":10},
                {"name":"camcore_client_V1.17.sh","browser_download_url":"https://github.com/Solmus/Camcore-Suite/releases/download/v1.17/camcore_client_V1.17.sh","size":10}
            ]
        }"##).unwrap();
        let release = parse_latest_release(&payload).unwrap();
        assert_eq!(release.version, "1.17");
        assert_eq!(release.tag, "v1.17");
        for (kind, expected) in [
            (AssetKind::AppImage, "camcore_client_V1.17.AppImage"),
            (AssetKind::Deb, "camcore_client_V1.17.deb"),
            (AssetKind::Rpm, "camcore_client_V1.17.rpm"),
            (AssetKind::Sh, "camcore_client_V1.17.sh"),
        ] {
            assert_eq!(select_client_asset(&release, kind).unwrap().name, expected);
        }
        assert!(is_official_download_url(
            "https://github.com/Solmus/Camcore-Suite/releases/download/v1.17/camcore_client_V1.17.AppImage"
        ));
        assert!(!is_official_download_url(
            "https://example.com/camcore_client_V1.17.AppImage"
        ));
        assert!(!is_official_download_url(
            "http://github.com/Solmus/Camcore-Suite/releases/download/v1.17/x"
        ));
    }

    #[test]
    fn parses_checksum_file_for_asset() {
        let sums = "aa11bb22cc33dd44ee55ff6677889900aa11bb22cc33dd44ee55ff6677889900  camcore_client_V1.17.AppImage\nbb22cc33dd44ee55ff6677889900aa11bb22cc33dd44ee55ff6677889900aa11  camcore_client_V1.17.deb\n";
        assert_eq!(
            parse_sha256sums(sums, "camcore_client_V1.17.deb").as_deref(),
            Some("bb22cc33dd44ee55ff6677889900aa11bb22cc33dd44ee55ff6677889900aa11")
        );
        assert_eq!(parse_sha256sums(sums, "outro.deb"), None);
    }
}
