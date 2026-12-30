//! Pure-Rust self-updater compatible with GitHub Releases and Tauri v1 `latest.json`.

use std::fs::File;
use std::io::Read;
use std::path::PathBuf;

use crate::events::{AppEvent, EventBus};
use crate::net;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const UPDATE_LATEST_JSON_URL: &str =
    "https://github.com/Marcus-dev00/Buddy/releases/latest/download/latest.json";
pub const GITHUB_LATEST_API_URL: &str =
    "https://api.github.com/repos/Marcus-dev00/Buddy/releases/latest";
pub const RELEASES_PAGE_URL: &str =
    "https://github.com/Marcus-dev00/Buddy/releases/latest";

const MAX_MANIFEST_BYTES: usize = 512 * 1024;
const MAX_INSTALLER_BYTES: usize = 64 * 1024 * 1024;
const MIN_INSTALLER_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AvailableUpdate {
    pub version: String,
    pub notes: String,
    pub download_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateCheckOutcome {
    UpToDate { latest: String },
    Available(AvailableUpdate),
}

pub fn normalize_version(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
        .trim()
        .to_string()
}

fn parse_semver(raw: &str) -> Option<(u64, u64, u64, Option<String>)> {
    let s = normalize_version(raw);
    let core_and_pre = s.split('+').next().unwrap_or(&s);
    let (core, pre) = match core_and_pre.split_once('-') {
        Some((c, p)) => (c, Some(p.to_string())),
        None => (core_and_pre, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch, pre))
}

pub fn is_newer_version(latest: &str, current: &str) -> bool {
    let Some((l_maj, l_min, l_pat, l_pre)) = parse_semver(latest) else {
        return false;
    };
    let Some((c_maj, c_min, c_pat, c_pre)) = parse_semver(current) else {
        return true;
    };
    if (l_maj, l_min, l_pat) != (c_maj, c_min, c_pat) {
        return (l_maj, l_min, l_pat) > (c_maj, c_min, c_pat);
    }
    match (l_pre, c_pre) {
        (None, Some(_)) => true,
        (Some(_), None) => false,
        (Some(lp), Some(cp)) => lp > cp,
        (None, None) => false,
    }
}

pub fn parse_latest_json(body: &[u8]) -> Result<AvailableUpdate, String> {
    let val: serde_json::Value =
        serde_json::from_slice(body).map_err(|e| format!("Invalid latest.json: {e}"))?;
    let raw_ver = val
        .get("version")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Missing version in latest.json".to_string())?;
    let version = normalize_version(raw_ver);
    if version.is_empty() {
        return Err("Empty version in latest.json".into());
    }
    let notes = val
        .get("notes")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let platforms = val.get("platforms");
    let download_url = platforms
        .and_then(|p| p.get("windows-x86_64-nsis"))
        .and_then(|n| n.get("url"))
        .and_then(|u| u.as_str())
        .or_else(|| {
            platforms
                .and_then(|p| p.get("windows-x86_64"))
                .and_then(|n| n.get("url"))
                .and_then(|u| u.as_str())
        })
        .unwrap_or(RELEASES_PAGE_URL)
        .trim()
        .to_string();
    Ok(AvailableUpdate {
        version,
        notes,
        download_url,
    })
}

pub fn parse_github_release_api(body: &[u8]) -> Result<AvailableUpdate, String> {
    let val: serde_json::Value =
        serde_json::from_slice(body).map_err(|e| format!("Invalid release response: {e}"))?;
    let raw_ver = val
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Missing tag_name in release response".to_string())?;
    let version = normalize_version(raw_ver);
    if version.is_empty() {
        return Err("Empty tag_name in release response".into());
    }
    let notes = val
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let setup_url = val
        .get("assets")
        .and_then(|a| a.as_array())
        .and_then(|arr| {
            arr.iter().find_map(|asset| {
                let name = asset.get("name").and_then(|n| n.as_str())?;
                if name.to_ascii_lowercase().ends_with("-setup.exe") {
                    asset
                        .get("browser_download_url")
                        .and_then(|u| u.as_str())
                        .map(|s| s.trim().to_string())
                } else {
                    None
                }
            })
        });
    let download_url = setup_url
        .or_else(|| {
            val.get("html_url")
                .and_then(|u| u.as_str())
                .map(|s| s.trim().to_string())
        })
        .unwrap_or_else(|| RELEASES_PAGE_URL.to_string());
    Ok(AvailableUpdate {
        version,
        notes,
        download_url,
    })
}

pub fn is_trusted_installer_url(url: &str) -> bool {
    let trusted_prefix = url.starts_with("https://github.com/Marcus-dev00/Buddy/")
        || url.starts_with("https://objects.githubusercontent.com/");
    if !trusted_prefix {
        return false;
    }
    let path_only = url.split('?').next().unwrap_or(url);
    path_only.to_ascii_lowercase().ends_with(".exe")
}

pub fn check_for_update_async(bus: EventBus) {
    std::thread::spawn(move || {
        let mut last_err = None;
        let fetched = match net::http_get_url(
            UPDATE_LATEST_JSON_URL,
            &[("User-Agent", "Buddy/2.0"), ("Accept", "application/json")],
            MAX_MANIFEST_BYTES,
        ) {
            Ok((200, bytes)) => match parse_latest_json(&bytes) {
                Ok(upd) => Some(upd),
                Err(e) => {
                    last_err = Some(e);
                    None
                }
            },
            Ok((status, _)) => {
                last_err = Some(format!("HTTP {status}"));
                None
            }
            Err(e) => {
                last_err = Some(e);
                None
            }
        };

        let resolved = match fetched {
            Some(upd) => Ok(upd),
            None => match net::http_get_url(
                GITHUB_LATEST_API_URL,
                &[
                    ("User-Agent", "Buddy/2.0"),
                    ("Accept", "application/vnd.github+json"),
                ],
                MAX_MANIFEST_BYTES,
            ) {
                Ok((200, bytes)) => parse_github_release_api(&bytes),
                Ok((status, _)) => Err(format!("HTTP {status}")),
                Err(e) => Err(last_err.unwrap_or(e)),
            },
        };

        let outcome = resolved.map(|upd| {
            if is_newer_version(&upd.version, CURRENT_VERSION) {
                UpdateCheckOutcome::Available(upd)
            } else {
                UpdateCheckOutcome::UpToDate {
                    latest: upd.version,
                }
            }
        });
        bus.send(AppEvent::UpdateChecked(outcome));
    });
}

pub fn download_installer_async(version: String, url: String, bus: EventBus) {
    std::thread::spawn(move || {
        if !is_trusted_installer_url(&url) {
            bus.send(AppEvent::UpdateDownloadFinished(Err(
                "Untrusted download URL".into(),
            )));
            return;
        }
        let safe_ver: String = normalize_version(&version)
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
            .collect();
        let file_name = if safe_ver.is_empty() {
            "Buddy_update_x64-setup.exe".to_string()
        } else {
            format!("Buddy_{safe_ver}_x64-setup.exe")
        };
        let dest: PathBuf = std::env::temp_dir().join(file_name);

        let mut last_pct: u8 = 0;
        let dl_res = net::http_download_to_file(
            &url,
            &[("User-Agent", "Buddy/2.0")],
            &dest,
            MAX_INSTALLER_BYTES,
            &mut |written, total| {
                let pct = match total {
                    Some(t) if t > 0 => ((written.saturating_mul(100)) / t).min(100) as u8,
                    _ => 0,
                };
                if pct >= last_pct.saturating_add(3) || pct == 100 {
                    last_pct = pct;
                    bus.send(AppEvent::UpdateDownloadProgress(pct));
                }
            },
        );

        let final_res = dl_res.and_then(|size| {
            if size < MIN_INSTALLER_BYTES {
                let _ = std::fs::remove_file(&dest);
                return Err("Downloaded installer is invalid".into());
            }
            let mut magic = [0u8; 2];
            let ok_mz = File::open(&dest)
                .and_then(|mut f| f.read_exact(&mut magic))
                .is_ok()
                && &magic == b"MZ";
            if !ok_mz {
                let _ = std::fs::remove_file(&dest);
                return Err("Downloaded installer is invalid".into());
            }
            bus.send(AppEvent::UpdateDownloadProgress(100));
            Ok(dest)
        });

        bus.send(AppEvent::UpdateDownloadFinished(final_res));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparisons_handle_prefixes_and_prerelease() {
        assert!(is_newer_version("2.0.1", "2.0.0"));
        assert!(is_newer_version("2.0.0", "0.3.1"));
        assert!(is_newer_version("2.0.0", "2.0.0-alpha.1"));
        assert!(is_newer_version("v2.0.1", "2.0.0"));
        assert!(!is_newer_version("v2.0.1", "2.0.1"));
        assert!(!is_newer_version("1.9.9", "2.0.0"));
        assert!(!is_newer_version("2.0.0-alpha.1", "2.0.0"));
    }

    #[test]
    fn parses_latest_json_preferring_nsis() {
        let json = br#"{
            "version": "v2.0.1",
            "notes": "  Added auto-updater  ",
            "platforms": {
                "windows-x86_64": {
                    "url": "https://github.com/Marcus-dev00/Buddy/releases/download/v2.0.1/fallback.msi"
                },
                "windows-x86_64-nsis": {
                    "url": "https://github.com/Marcus-dev00/Buddy/releases/download/v2.0.1/Buddy_2.0.1_x64-setup.exe"
                }
            }
        }"#;
        let upd = parse_latest_json(json).unwrap();
        assert_eq!(upd.version, "2.0.1");
        assert_eq!(upd.notes, "Added auto-updater");
        assert!(upd.download_url.ends_with("Buddy_2.0.1_x64-setup.exe"));
    }

    #[test]
    fn parses_github_release_api_fallback() {
        let json = br#"{
            "tag_name": "v2.1.0",
            "body": "Release notes line 1",
            "html_url": "https://github.com/Marcus-dev00/Buddy/releases/tag/v2.1.0",
            "assets": [
                { "name": "Buddy-v2.1.0-win64-portable.zip", "browser_download_url": "https://github.com/Marcus-dev00/Buddy/releases/download/v2.1.0/Buddy-v2.1.0-win64-portable.zip" },
                { "name": "Buddy_2.1.0_x64-setup.exe", "browser_download_url": "https://github.com/Marcus-dev00/Buddy/releases/download/v2.1.0/Buddy_2.1.0_x64-setup.exe" }
            ]
        }"#;
        let upd = parse_github_release_api(json).unwrap();
        assert_eq!(upd.version, "2.1.0");
        assert_eq!(upd.notes, "Release notes line 1");
        assert!(upd.download_url.ends_with("Buddy_2.1.0_x64-setup.exe"));
    }

    #[test]
    fn validates_trusted_installer_urls() {
        assert!(is_trusted_installer_url(
            "https://github.com/Marcus-dev00/Buddy/releases/download/v2.0.1/Buddy_2.0.1_x64-setup.exe"
        ));
        assert!(is_trusted_installer_url(
            "https://objects.githubusercontent.com/github-production-release-asset/abc/setup.exe?X-Amz-Signature=1"
        ));
        assert!(!is_trusted_installer_url(
            "http://github.com/Marcus-dev00/Buddy/releases/download/v2.0.1/Buddy_2.0.1_x64-setup.exe"
        ));
        assert!(!is_trusted_installer_url(
            "https://evil.example.com/Buddy_2.0.1_x64-setup.exe"
        ));
        assert!(!is_trusted_installer_url(
            "https://github.com/Marcus-dev00/Buddy/releases/download/v2.0.1/Buddy-v2.0.1-win64-portable.zip"
        ));
    }
}
