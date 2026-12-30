//! Lightweight native WinHTTP HTTP/HTTPS client with streaming POST support
//! and pure-Rust base64 encoding (zero reqwest/tokio/base64 bloat).

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Networking::WinHttp::{
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};
use windows_core::{w, PCWSTR};

struct HInternet(*mut c_void);

impl Drop for HInternet {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedUrl {
    pub secure: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
}

pub fn parse_url(raw: &str) -> Result<ParsedUrl, String> {
    let trimmed = raw.trim();
    let (secure, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("Unsupported URL scheme: {trimmed}"));
    };
    let slash_idx = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..slash_idx];
    if authority.is_empty() {
        return Err("URL host is empty".into());
    }
    let path = if slash_idx < rest.len() {
        rest[slash_idx..].to_string()
    } else {
        "/".to_string()
    };
    let default_port = if secure { 443 } else { 80 };
    let (host, port) = if let Some(colon) = authority.rfind(':') {
        let h = &authority[..colon];
        let p_str = &authority[colon + 1..];
        if let Ok(p) = p_str.parse::<u16>() {
            (h.to_string(), p)
        } else {
            return Err(format!("Invalid port in URL: {authority}"));
        }
    } else {
        (authority.to_string(), default_port)
    };
    if host.is_empty() {
        return Err("URL host is empty".into());
    }
    Ok(ParsedUrl {
        secure,
        host,
        port,
        path,
    })
}

fn add_headers(req: *mut c_void, headers: &[(&str, &str)]) {
    if headers.is_empty() {
        return;
    }
    let mut raw = String::new();
    for (k, v) in headers {
        raw.push_str(k);
        raw.push_str(": ");
        raw.push_str(v);
        raw.push_str("\r\n");
    }
    let wide: Vec<u16> = raw.encode_utf16().collect();
    unsafe {
        let _ = WinHttpAddRequestHeaders(
            req,
            &wide,
            WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
        );
    }
}

fn query_status(req: *mut c_void) -> u32 {
    let mut status: u32 = 0;
    let mut status_len = std::mem::size_of::<u32>() as u32;
    unsafe {
        let _ = WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut c_void),
            &mut status_len,
            std::ptr::null_mut(),
        );
    }
    status
}

fn query_content_length(req: *mut c_void) -> Option<u64> {
    let mut len: u32 = 0;
    let mut buf_len = std::mem::size_of::<u32>() as u32;
    let ok = unsafe {
        WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut len as *mut u32 as *mut c_void),
            &mut buf_len,
            std::ptr::null_mut(),
        )
        .is_ok()
    };
    if ok && len > 0 {
        Some(len as u64)
    } else {
        None
    }
}

/// Downloads an HTTP/HTTPS resource directly to `dest` (via an atomic `.download.tmp` file),
/// reporting `(bytes_written, optional_content_length)` as chunks arrive.
pub fn http_download_to_file(
    url: &str,
    headers: &[(&str, &str)],
    dest: &std::path::Path,
    max_bytes: usize,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<u64, String> {
    use std::io::Write;

    let parsed = parse_url(url)?;
    let host_w = to_wide(&parsed.host);
    let path_w = to_wide(&parsed.path);
    let flags = if parsed.secure {
        WINHTTP_FLAG_SECURE
    } else {
        Default::default()
    };

    let tmp_path = dest.with_extension("download.tmp");
    if tmp_path.exists() {
        let _ = std::fs::remove_file(&tmp_path);
    }

    let result = unsafe {
        let session = HInternet(WinHttpOpen(
            w!("Buddy/2.0"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ));
        if session.0.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        let _ = WinHttpSetTimeouts(session.0, 6000, 10_000, 15_000, 30_000);

        let conn = HInternet(WinHttpConnect(
            session.0,
            PCWSTR(host_w.as_ptr()),
            parsed.port,
            0,
        ));
        if conn.0.is_null() {
            return Err("WinHttpConnect failed".into());
        }

        let req = HInternet(WinHttpOpenRequest(
            conn.0,
            w!("GET"),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        ));
        if req.0.is_null() {
            return Err("WinHttpOpenRequest failed".into());
        }

        add_headers(req.0, headers);
        WinHttpSendRequest(req.0, None, None, 0, 0, 0)
            .map_err(|e| format!("WinHttpSendRequest failed: {e}"))?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut())
            .map_err(|e| format!("WinHttpReceiveResponse failed: {e}"))?;

        let status = query_status(req.0);
        if status >= 400 {
            return Err(format!("HTTP {status}"));
        }

        let total = query_content_length(req.0);
        let mut file = std::fs::File::create(&tmp_path)
            .map_err(|e| format!("Create temp file failed: {e}"))?;
        let mut written: u64 = 0;

        loop {
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(req.0, &mut avail).is_err() || avail == 0 {
                break;
            }
            let to_read = (avail as usize).min(32_768);
            let mut chunk = vec![0u8; to_read];
            let mut read: u32 = 0;
            if WinHttpReadData(
                req.0,
                chunk.as_mut_ptr() as *mut c_void,
                to_read as u32,
                &mut read,
            )
            .is_err()
                || read == 0
            {
                break;
            }
            if written.saturating_add(read as u64) > max_bytes as u64 {
                return Err("Download exceeds size limit".into());
            }
            file.write_all(&chunk[..read as usize])
                .map_err(|e| format!("Write failed: {e}"))?;
            written += read as u64;
            on_progress(written, total);
        }
        file.flush().map_err(|e| format!("Flush failed: {e}"))?;
        drop(file);
        Ok(written)
    };

    match result {
        Ok(bytes) => {
            if dest.exists() {
                let _ = std::fs::remove_file(dest);
            }
            std::fs::rename(&tmp_path, dest)
                .map_err(|e| format!("Commit download failed: {e}"))?;
            Ok(bytes)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp_path);
            Err(e)
        }
    }
}

/// Performs a bounded HTTPS GET request (kept for LRCLIB lyrics).
pub fn https_get(host: &str, path_and_query: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let url = format!("https://{host}{path_and_query}");
    let (status, body) = http_get_url(&url, &[], max_bytes)?;
    if status >= 400 {
        return Err(format!("HTTP {status}"));
    }
    Ok(body)
}

/// Performs a bounded HTTP or HTTPS GET request with custom headers.
pub fn http_get_url(
    url: &str,
    headers: &[(&str, &str)],
    max_bytes: usize,
) -> Result<(u32, Vec<u8>), String> {
    let parsed = parse_url(url)?;
    let host_w = to_wide(&parsed.host);
    let path_w = to_wide(&parsed.path);
    let flags = if parsed.secure { WINHTTP_FLAG_SECURE } else { Default::default() };

    unsafe {
        let session = HInternet(WinHttpOpen(
            w!("Buddy/2.0"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ));
        if session.0.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        let _ = WinHttpSetTimeouts(session.0, 5000, 6000, 6000, 12_000);

        let conn = HInternet(WinHttpConnect(
            session.0,
            PCWSTR(host_w.as_ptr()),
            parsed.port,
            0,
        ));
        if conn.0.is_null() {
            return Err("WinHttpConnect failed".into());
        }

        let req = HInternet(WinHttpOpenRequest(
            conn.0,
            w!("GET"),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        ));
        if req.0.is_null() {
            return Err("WinHttpOpenRequest failed".into());
        }

        add_headers(req.0, headers);
        WinHttpSendRequest(req.0, None, None, 0, 0, 0)
            .map_err(|e| format!("WinHttpSendRequest failed: {e}"))?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut())
            .map_err(|e| format!("WinHttpReceiveResponse failed: {e}"))?;

        let status = query_status(req.0);
        let mut body = Vec::new();
        loop {
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(req.0, &mut avail).is_err() || avail == 0 {
                break;
            }
            if body.len() >= max_bytes {
                break;
            }
            let to_read = (avail as usize).min(max_bytes - body.len()).min(16_384);
            let mut chunk = vec![0u8; to_read];
            let mut read: u32 = 0;
            if WinHttpReadData(
                req.0,
                chunk.as_mut_ptr() as *mut c_void,
                to_read as u32,
                &mut read,
            )
            .is_err()
                || read == 0
            {
                break;
            }
            body.extend_from_slice(&chunk[..read as usize]);
        }
        Ok((status, body))
    }
}

/// Performs a streaming HTTP/HTTPS JSON POST, invoking `on_chunk` as bytes arrive.
pub fn http_post_json_stream(
    url: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    cancel: &AtomicBool,
    on_chunk: &mut dyn FnMut(&[u8]),
) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Cancelled".into());
    }
    let parsed = parse_url(url)?;
    let host_w = to_wide(&parsed.host);
    let path_w = to_wide(&parsed.path);
    let flags = if parsed.secure { WINHTTP_FLAG_SECURE } else { Default::default() };

    unsafe {
        let session = HInternet(WinHttpOpen(
            w!("Buddy/2.0"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ));
        if session.0.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        let _ = WinHttpSetTimeouts(session.0, 6000, 10_000, 15_000, 60_000);

        let conn = HInternet(WinHttpConnect(
            session.0,
            PCWSTR(host_w.as_ptr()),
            parsed.port,
            0,
        ));
        if conn.0.is_null() {
            return Err("WinHttpConnect failed".into());
        }

        let req = HInternet(WinHttpOpenRequest(
            conn.0,
            w!("POST"),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        ));
        if req.0.is_null() {
            return Err("WinHttpOpenRequest failed".into());
        }

        let mut all_headers = vec![("Content-Type", "application/json")];
        all_headers.extend_from_slice(headers);
        add_headers(req.0, &all_headers);

        let body_ptr = if body.is_empty() {
            None
        } else {
            Some(body.as_ptr() as *const c_void)
        };
        WinHttpSendRequest(req.0, None, body_ptr, body.len() as u32, body.len() as u32, 0)
            .map_err(|e| format!("WinHttpSendRequest failed: {e}"))?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut())
            .map_err(|e| format!("WinHttpReceiveResponse failed: {e}"))?;

        let status = query_status(req.0);
        if status >= 400 {
            let mut err_buf = Vec::new();
            loop {
                let mut avail: u32 = 0;
                if WinHttpQueryDataAvailable(req.0, &mut avail).is_err() || avail == 0 {
                    break;
                }
                if err_buf.len() >= 4096 {
                    break;
                }
                let to_read = (avail as usize).min(4096 - err_buf.len());
                let mut chunk = vec![0u8; to_read];
                let mut read: u32 = 0;
                if WinHttpReadData(
                    req.0,
                    chunk.as_mut_ptr() as *mut c_void,
                    to_read as u32,
                    &mut read,
                )
                .is_err()
                    || read == 0
                {
                    break;
                }
                err_buf.extend_from_slice(&chunk[..read as usize]);
            }
            let msg = String::from_utf8_lossy(&err_buf);
            let snippet: String = msg.trim().chars().take(180).collect();
            return Err(format!("HTTP {status}: {snippet}"));
        }

        loop {
            if cancel.load(Ordering::Acquire) {
                return Err("Cancelled".into());
            }
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(req.0, &mut avail).is_err() || avail == 0 {
                break;
            }
            let to_read = (avail as usize).min(16_384);
            let mut chunk = vec![0u8; to_read];
            let mut read: u32 = 0;
            if WinHttpReadData(
                req.0,
                chunk.as_mut_ptr() as *mut c_void,
                to_read as u32,
                &mut read,
            )
            .is_err()
                || read == 0
            {
                break;
            }
            on_chunk(&chunk[..read as usize]);
        }
        Ok(())
    }
}

/// Performs a buffered HTTP/HTTPS JSON POST (bounded to 2 MB).
pub fn http_post_json(
    url: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    http_post_json_stream(url, headers, body, cancel, &mut |chunk| {
        if out.len() < 2 * 1024 * 1024 {
            let take = chunk.len().min(2 * 1024 * 1024 - out.len());
            out.extend_from_slice(&chunk[..take]);
        }
    })?;
    Ok(out)
}

/// Percent-encodes a UTF-8 string for safe query-parameter usage.
pub fn url_encode(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 8);
    for b in raw.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Pure-Rust standard Base64 encoder (RFC 4648).
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn to_wide(s: &str) -> Vec<u16> {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_ascii_and_unicode_query_params() {
        assert_eq!(url_encode("hello world"), "hello%20world");
        assert_eq!(url_encode("晴天"), "%E6%99%B4%E5%A4%A9");
        assert_eq!(url_encode("a-b_c.d~1"), "a-b_c.d~1");
    }

    #[test]
    fn parses_http_and_https_urls_with_custom_ports() {
        let a = parse_url("https://api.openai.com/v1/chat/completions").unwrap();
        assert!(a.secure);
        assert_eq!(a.host, "api.openai.com");
        assert_eq!(a.port, 443);
        assert_eq!(a.path, "/v1/chat/completions");

        let b = parse_url("http://127.0.0.1:11434/v1/models").unwrap();
        assert!(!b.secure);
        assert_eq!(b.host, "127.0.0.1");
        assert_eq!(b.port, 11434);
        assert_eq!(b.path, "/v1/models");

        assert!(parse_url("ftp://example.com").is_err());
    }

    #[test]
    fn base64_encodes_rfc4648_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }
}
