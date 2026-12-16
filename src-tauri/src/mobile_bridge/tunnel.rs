//! LAN / Tailscale IP auto-detection, on-demand `cloudflared.exe` downloader & Quick Tunnel runner,
//! and encrypted Cloudflare Worker directory publisher for seamless remote mobile reconnect.

use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const CLOUDFLARED_RELEASE_API: &str =
    "https://api.github.com/repos/cloudflare/cloudflared/releases/latest";
const CLOUDFLARED_ASSET_NAME: &str = "cloudflared-windows-amd64.exe";

/// Detects `(lan_ipv4, tailscale_ipv4)` cleanly with zero external network crates.
pub fn detect_local_ips() -> (Option<String>, Option<String>) {
    let lan_ip = UdpSocket::bind("0.0.0.0:0")
        .ok()
        .and_then(|sock| {
            sock.connect("8.8.8.8:80").ok()?;
            let ip = sock.local_addr().ok()?.ip().to_string();
            if ip.starts_with("127.") || ip == "0.0.0.0" {
                None
            } else {
                Some(ip)
            }
        });

    let tailscale_ip = detect_tailscale_ipv4();
    (lan_ip, tailscale_ip)
}

fn is_tailscale_cgnat(ip: &str) -> bool {
    let parts: Vec<u8> = ip.split('.').filter_map(|p| p.parse::<u8>().ok()).collect();
    parts.len() == 4 && parts[0] == 100 && (64..=127).contains(&parts[1])
}

#[cfg(windows)]
fn detect_tailscale_ipv4() -> Option<String> {
    let mut cmd = Command::new("ipconfig.exe");
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    extract_tailscale_ip_from_text(&text)
}

#[cfg(not(windows))]
fn detect_tailscale_ipv4() -> Option<String> {
    None
}

pub fn extract_tailscale_ip_from_text(text: &str) -> Option<String> {
    for line in text.lines() {
        for tok in line.split(|c: char| !c.is_ascii_digit() && c != '.') {
            if tok.len() >= 9 && is_tailscale_cgnat(tok) {
                return Some(tok.to_string());
            }
        }
    }
    None
}

pub fn extract_trycloudflare_url(line: &str) -> Option<String> {
    let start = line.find("https://")?;
    let rest = &line[start..];
    let end = rest
        .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '|' | ')' | ']'))
        .unwrap_or(rest.len());
    let cand = &rest[..end];
    if cand.contains(".trycloudflare.com") {
        Some(cand.trim_end_matches('/').to_string())
    } else {
        None
    }
}

/// Computes the directory write key (SHA-256 of `pair_id:token`) so the Cloudflare directory
/// never sees the raw pairing token.
pub fn compute_directory_auth_hash(pair_id: &str, token: &str) -> String {
    let mut h = Sha256::new();
    h.update(pair_id.as_bytes());
    h.update(b":");
    h.update(token.as_bytes());
    let digest = h.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub async fn publish_tunnel_to_directory(
    directory_base: &str,
    pair_id: &str,
    token: &str,
    tunnel_url: &str,
    lan_url: Option<&str>,
) -> Result<(), String> {
    let base = directory_base.trim().trim_end_matches('/');
    if base.is_empty() || (!base.starts_with("https://") && !base.starts_with("http://")) {
        return Ok(());
    }
    let endpoint = format!("{base}/api/directory/update");
    let auth_hash = compute_directory_auth_hash(pair_id, token);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .post(&endpoint)
        .json(&serde_json::json!({
            "pair_id": pair_id,
            "auth_hash": auth_hash,
            "remote_url": tunnel_url,
            "lan_url": lan_url.unwrap_or("")
        }))
        .send()
        .await
        .map_err(|e| format!("Directory publish failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Directory returned HTTP {}", resp.status()));
    }
    Ok(())
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn extract_sha256_from_digest(digest: &str) -> Option<String> {
    let trimmed = digest.trim();
    let hex = trimmed
        .strip_prefix("sha256:")
        .or_else(|| trimmed.strip_prefix("SHA256:"))
        .unwrap_or(trimmed)
        .trim();
    if is_valid_sha256_hex(hex) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
}

/// Extracts the official SHA-256 hex digest for `asset_name` from a GitHub Release JSON object
/// (prefers the native `assets[].digest` field, falling back to SHA-256 lines in `body`).
pub(crate) fn extract_cloudflared_release_info(
    rel: &serde_json::Value,
) -> Result<(String, String), String> {
    let assets = rel["assets"]
        .as_array()
        .ok_or_else(|| "GitHub cloudflared release missing assets list".to_string())?;
    let asset = assets
        .iter()
        .find(|a| a["name"].as_str() == Some(CLOUDFLARED_ASSET_NAME))
        .ok_or_else(|| format!("Asset `{CLOUDFLARED_ASSET_NAME}` not found in latest release"))?;
    let dl_url = asset["browser_download_url"]
        .as_str()
        .filter(|s| s.starts_with("https://"))
        .ok_or_else(|| "Invalid cloudflared download URL in release metadata".to_string())?
        .to_string();

    if let Some(hex) = asset["digest"].as_str().and_then(extract_sha256_from_digest) {
        return Ok((dl_url, hex));
    }

    if let Some(body) = rel["body"].as_str() {
        for line in body.lines() {
            if line.contains(CLOUDFLARED_ASSET_NAME) {
                for tok in line.split(|c: char| !c.is_ascii_hexdigit()) {
                    if is_valid_sha256_hex(tok) {
                        return Ok((dl_url, tok.to_ascii_lowercase()));
                    }
                }
            }
        }
    }

    Err("Refusing to download cloudflared without an authoritative SHA-256 digest from GitHub".into())
}

fn hash_and_validate_pe(path: &Path, min_bytes: u64) -> Result<String, String> {
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let meta_len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if meta_len < min_bytes {
        return Err(format!("Binary too small ({meta_len} bytes)"));
    }
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut first_read = true;
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        if first_read {
            first_read = false;
            if n < 2 || &buf[..2] != b"MZ" {
                return Err("Binary failed Windows PE header verification".into());
            }
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub async fn ensure_cloudflared_binary<F>(
    data_dir: &Path,
    mirror_prefix: &str,
    on_progress: F,
) -> Result<PathBuf, String>
where
    F: Fn(u8) + Send + Sync,
{
    let bin_dir = data_dir.join("engines").join("cloudflared");
    let _ = std::fs::create_dir_all(&bin_dir);
    let bin_path = bin_dir.join("cloudflared.exe");
    let sha_path = bin_dir.join("cloudflared.sha256");

    // Reuse cached binary ONLY if its PE header and recorded SHA-256 match cleanly
    if bin_path.exists() && sha_path.exists() {
        if let Ok(expected) = std::fs::read_to_string(&sha_path) {
            let expected = expected.trim().to_ascii_lowercase();
            if is_valid_sha256_hex(&expected) {
                if let Ok(actual) = hash_and_validate_pe(&bin_path, 2_000_000) {
                    if actual == expected {
                        return Ok(bin_path);
                    }
                }
            }
        }
    }

    let client = reqwest::Client::builder()
        .user_agent("Buddy-Desktop")
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|e| e.to_string())?;

    // Always resolve authoritative download URL + SHA-256 directly from GitHub API
    let rel: serde_json::Value = client
        .get(CLOUDFLARED_RELEASE_API)
        .send()
        .await
        .map_err(|e| format!("Failed querying cloudflared release metadata: {e}"))?
        .error_for_status()
        .map_err(|e| format!("GitHub release metadata HTTP error: {e}"))?
        .json()
        .await
        .map_err(|e| format!("Invalid cloudflared release JSON: {e}"))?;
    let (official_url, expected_sha) = extract_cloudflared_release_info(&rel)?;

    let m = mirror_prefix.trim();
    let dl_url = if m.is_empty() {
        official_url
    } else if m.ends_with('/') {
        format!("{m}{official_url}")
    } else {
        format!("{m}/{official_url}")
    };

    let mut resp = client
        .get(&dl_url)
        .send()
        .await
        .map_err(|e| format!("Failed to download cloudflared: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("cloudflared download HTTP {}", resp.status()));
    }

    let total = resp.content_length().unwrap_or(0);
    let tmp_path = bin_dir.join("cloudflared.exe.part");
    let mut file = std::fs::File::create(&tmp_path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut received: u64 = 0;
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp_path);
            format!("Download interrupted: {e}")
        })?
    {
        hasher.update(&chunk);
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        received += chunk.len() as u64;
        if total > 0 {
            let pct = ((received * 100) / total).min(99) as u8;
            on_progress(pct);
        }
    }
    file.flush().map_err(|e| e.to_string())?;
    drop(file);

    let actual_sha = format!("{:x}", hasher.finalize());
    if actual_sha != expected_sha {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!(
            "cloudflared SHA-256 verification failed (expected {expected_sha}, got {actual_sha})"
        ));
    }
    if let Err(e) = hash_and_validate_pe(&tmp_path, 2_000_000) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("cloudflared integrity check failed: {e}"));
    }

    if bin_path.exists() {
        let _ = std::fs::remove_file(&bin_path);
    }
    std::fs::rename(&tmp_path, &bin_path).map_err(|e| e.to_string())?;
    let _ = std::fs::write(&sha_path, &actual_sha);
    on_progress(100);
    Ok(bin_path)
}

pub struct TunnelHandle {
    child: Mutex<Option<Child>>,
}

impl TunnelHandle {
    pub fn spawn_quick_tunnel<F>(
        bin_path: &Path,
        local_port: u16,
        on_url: F,
    ) -> Result<Arc<Self>, String>
    where
        F: Fn(String) + Send + 'static,
    {
        let mut cmd = Command::new(bin_path);
        cmd.args([
            "tunnel",
            "--no-autoupdate",
            "--url",
            &format!("http://127.0.0.1:{local_port}"),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

        #[cfg(windows)]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to start cloudflared: {e}"))?;
        let stderr = child.stderr.take();

        if let Some(err_stream) = stderr {
            std::thread::spawn(move || {
                let reader = BufReader::new(err_stream);
                let mut sent = false;
                for line in reader.lines().map_while(Result::ok) {
                    if !sent {
                        if let Some(url) = extract_trycloudflare_url(&line) {
                            sent = true;
                            on_url(url);
                        }
                    }
                }
            });
        }

        Ok(Arc::new(Self {
            child: Mutex::new(Some(child)),
        }))
    }

    pub fn stop(&self) {
        if let Ok(mut g) = self.child.lock() {
            if let Some(mut c) = g.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
    }
}

impl Drop for TunnelHandle {
    fn drop(&mut self) {
        self.stop();
    }
}
