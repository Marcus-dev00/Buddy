//! Path resolution, protected OS/credential path guards, permission risk classification,
//! destructive shell command detection, and SSRF protection for public URL fetching.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::path::{Component, Path, PathBuf};

pub fn user_home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\"))
}

pub fn resolve_user_path(raw: &str, workspace_hint: Option<&Path>) -> Result<PathBuf, String> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return Ok(workspace_hint
            .map(|p| p.to_path_buf())
            .unwrap_or_else(user_home_dir));
    }

    let home = user_home_dir();
    let lower = trimmed.to_ascii_lowercase();

    let expanded = if trimmed == "~" {
        home
    } else if let Some(rest) = trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\")) {
        home.join(rest)
    } else if lower == "desktop" || lower.starts_with("desktop\\") || lower.starts_with("desktop/") {
        let rest = &trimmed[7..].trim_start_matches(['\\', '/']);
        if rest.is_empty() {
            home.join("Desktop")
        } else {
            home.join("Desktop").join(rest)
        }
    } else if lower == "documents"
        || lower.starts_with("documents\\")
        || lower.starts_with("documents/")
    {
        let rest = &trimmed[9..].trim_start_matches(['\\', '/']);
        if rest.is_empty() {
            home.join("Documents")
        } else {
            home.join("Documents").join(rest)
        }
    } else if lower == "downloads"
        || lower.starts_with("downloads\\")
        || lower.starts_with("downloads/")
    {
        let rest = &trimmed[9..].trim_start_matches(['\\', '/']);
        if rest.is_empty() {
            home.join("Downloads")
        } else {
            home.join("Downloads").join(rest)
        }
    } else {
        let p = PathBuf::from(trimmed);
        if p.is_absolute() {
            p
        } else if let Some(base) = workspace_hint {
            base.join(p)
        } else {
            home.join(p)
        }
    };

    Ok(normalize_lexical(&expanded))
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    out.components().next_back(),
                    Some(Component::Prefix(_)) | Some(Component::RootDir) | None
                ) {
                    out.pop();
                }
            }
            c => out.push(c.as_os_str()),
        }
    }
    out
}

fn strip_windows_verbatim_prefix(s: &str) -> &str {
    if let Some(rest) = s.strip_prefix("\\\\?\\unc\\") {
        rest
    } else if let Some(rest) = s.strip_prefix("\\\\?\\") {
        rest
    } else {
        s
    }
}

pub(super) fn is_blocked_path(path: &Path, is_write: bool) -> bool {
    let raw_lower = path.to_string_lossy().to_ascii_lowercase().replace('/', "\\");
    let s = strip_windows_verbatim_prefix(&raw_lower);
    let blocked_prefixes = [
        "c:\\windows",
        "c:\\$recycle.bin",
        "c:\\system volume information",
    ];
    if blocked_prefixes.iter().any(|p| s == *p || s.starts_with(&format!("{p}\\"))) {
        return true;
    }
    if is_write {
        let write_protected = ["c:\\program files", "c:\\program files (x86)"];
        if write_protected
            .iter()
            .any(|p| s == *p || s.starts_with(&format!("{p}\\")))
        {
            return true;
        }
    }
    let sensitive_fragments = [
        "\\buddy\\secret.dpapi",
        "\\buddy\\keys\\",
        "\\buddy\\buddy.db",
        "\\buddy\\config.json",
        "\\buddy\\mobile_bridge.json",
        "\\buddy\\mcp_servers.json",
        "\\buddy\\browser_profile\\",
        "\\buddy\\logs\\",
        "\\.ssh\\",
        "\\.gnupg\\",
        "\\.aws\\credentials",
    ];
    if sensitive_fragments
        .iter()
        .any(|f| s.contains(f) || s.ends_with(f.trim_end_matches('\\')))
    {
        return true;
    }
    false
}

pub(crate) fn check_path_allowed(path: &Path, is_write: bool) -> Result<(), String> {
    if is_blocked_path(path, is_write) {
        return Err(format!(
            "Access blocked for protected OS or credential path: {}",
            path.display()
        ));
    }
    Ok(())
}

/// Validates whether a file may be served over BuddyMobile's `/api/file` endpoint.
/// Inside Buddy's `data_dir`, ONLY safe media/attachment subdirectories (`screenshots`,
/// `thumbnails`, `pasted`, `mobile_uploads`) are permitted — secrets, keys, DB, config,
/// browser profiles, and logs are always rejected. Outside `data_dir`, only files strictly
/// under `allowed_extra_roots` (e.g. Downloads / configured workspace) are permitted.
pub(crate) fn is_mobile_file_allowed(
    path: &Path,
    data_dir: &Path,
    allowed_extra_roots: &[PathBuf],
) -> bool {
    let Ok(canon_file) = path.canonicalize() else {
        return false;
    };
    if !canon_file.is_file() {
        return false;
    }
    if is_blocked_path(&canon_file, false) {
        return false;
    }

    if let Ok(canon_data) = data_dir.canonicalize() {
        if canon_file.starts_with(&canon_data) {
            const SAFE_DATA_SUBDIRS: &[&str] =
                &["screenshots", "thumbnails", "pasted", "mobile_uploads"];
            return SAFE_DATA_SUBDIRS.iter().any(|sub| {
                canon_data
                    .join(sub)
                    .canonicalize()
                    .map(|sd| canon_file.starts_with(&sd))
                    .unwrap_or(false)
            });
        }
    }

    allowed_extra_roots.iter().any(|root| {
        root.canonicalize()
            .map(|cr| canon_file.starts_with(&cr))
            .unwrap_or(false)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentPermissionMode {
    Ask,
    Default,
    Auto,
}

impl AgentPermissionMode {
    pub fn from_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ask" => Self::Ask,
            "auto" => Self::Auto,
            _ => Self::Default,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ToolRiskKind {
    ReadOnly,
    ReversibleWrite,
    ExternalSideEffect,
    /// Non-destructive `run_shell` command that is NOT on the Auto read-only/build allowlist.
    /// Ask: confirms individually; Default: confirms with Approve All; Auto: still confirms.
    ShellApprovalRequired,
    /// Localhost / LAN / `file://` navigation in built-in browser.
    /// Requires explicit confirmation across all modes to block silent SSRF / local file reads.
    LocalBrowserAccess,
    DangerousOrDelete,
}

pub(super) fn approval_flags_for(
    mode: AgentPermissionMode,
    risk: ToolRiskKind,
) -> (bool, bool, bool) {
    let is_destructive = risk == ToolRiskKind::DangerousOrDelete;
    match (mode, risk) {
        (_, ToolRiskKind::ReadOnly) => (false, false, false),
        (_, ToolRiskKind::LocalBrowserAccess) => (true, false, false),
        (
            AgentPermissionMode::Ask,
            ToolRiskKind::ReversibleWrite
            | ToolRiskKind::ExternalSideEffect
            | ToolRiskKind::ShellApprovalRequired
            | ToolRiskKind::DangerousOrDelete,
        ) => (true, false, is_destructive),
        (
            AgentPermissionMode::Default,
            ToolRiskKind::ReversibleWrite | ToolRiskKind::ShellApprovalRequired,
        ) => (true, true, false),
        (
            AgentPermissionMode::Default,
            ToolRiskKind::ExternalSideEffect | ToolRiskKind::DangerousOrDelete,
        ) => (true, false, is_destructive),
        (
            AgentPermissionMode::Auto,
            ToolRiskKind::ReversibleWrite | ToolRiskKind::ExternalSideEffect,
        ) => (false, false, false),
        (AgentPermissionMode::Auto, ToolRiskKind::ShellApprovalRequired) => (true, false, false),
        (AgentPermissionMode::Auto, ToolRiskKind::DangerousOrDelete) => (true, false, true),
    }
}

pub(super) fn is_dangerous_shell_command(cmd: &str) -> bool {
    let normalized: String = cmd
        .to_ascii_lowercase()
        .replace('`', "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if normalized.is_empty() {
        return true;
    }

    const SUBSTR_PATTERNS: &[&str] = &[
        "remove-item",
        "clear-content",
        "clear-item",
        "remove-itemproperty",
        "set-itemproperty",
        "new-itemproperty",
        "stop-process",
        "stop-service",
        "set-service",
        "remove-service",
        "restart-computer",
        "stop-computer",
        "format-volume",
        "format-disk",
        "clear-disk",
        "remove-partition",
        "invoke-expression",
        "-encodedcommand",
        "frombase64string",
        "start-bitstransfer",
        "file]::delete",
        "directory]::delete",
        ".delete(",
        "os.remove",
        "os.unlink",
        "shutil.rmtree",
        "fs.unlink",
        "fs.rm",
        "rmsync",
        "rmdirsync",
        "unlinksync",
        "uninstall-package",
        "uninstall-module",
        "winget uninstall",
        "npm uninstall",
        "pip uninstall",
        "cargo clean",
        "git clean",
        "git reset --hard",
        "git push",
        "git branch -d",
        "git checkout --",
        "git restore",
        "git rebase",
        "reg delete",
        "reg add",
        "reg import",
        "reg restore",
        "-verb runas",
        "-verb 'runas'",
        "-verb \"runas\"",
        " -force",
        " --force",
    ];
    if SUBSTR_PATTERNS.iter().any(|p| normalized.contains(p)) {
        return true;
    }
    if normalized.contains("cipher") && normalized.contains("/w") {
        return true;
    }
    if normalized.contains(" -enc ") || normalized.ends_with(" -enc") {
        return true;
    }

    const DANGEROUS_CMDS: &[&str] = &[
        "rm",
        "del",
        "erase",
        "rd",
        "rmdir",
        "ri",
        "clc",
        "kill",
        "taskkill",
        "shutdown",
        "logoff",
        "diskpart",
        "bcdedit",
        "vssadmin",
        "wbadmin",
        "reg",
        "regedit",
        "schtasks",
        "netsh",
        "net",
        "icacls",
        "takeown",
        "iex",
        "runas",
        "format",
        "sfc",
        "dism",
        "sc",
    ];

    for segment in normalized.split(|c| matches!(c, ';' | '|' | '&' | '\n' | '\r' | '(' | '{')) {
        let mut iter = segment.split_whitespace().peekable();
        // Skip shell wrappers / invocation prefixes to inspect the actual verb
        while let Some(raw_tok) = iter.peek().copied() {
            let tok = raw_tok
                .trim_matches(|c| matches!(c, '\'' | '"' | '.'))
                .trim_end_matches(".exe");
            if matches!(
                tok,
                "" | "cmd" | "powershell" | "pwsh" | "/c" | "/k" | "-c" | "-command" | "-noprofile"
                    | "-nologo" | "-noninteractive" | "sudo"
            ) {
                iter.next();
                continue;
            }
            if DANGEROUS_CMDS.contains(&tok) {
                return true;
            }
            break;
        }
    }

    false
}

/// Strict allowlist for shell commands permitted to run without confirmation in `Auto` mode.
/// Only read-only inspection and standard local build/test/lint invocations are auto-approved;
/// anything else (including redirections, script blocks, subshells, arbitrary scripts, or network
/// fetchers) requires explicit user approval.
pub(super) fn is_safe_auto_shell_command(cmd: &str) -> bool {
    let trimmed = cmd.trim();
    if trimmed.is_empty() || is_dangerous_shell_command(trimmed) {
        return false;
    }
    // Reject multiline commands, redirections, backticks, subshells, script blocks, and call operator
    if trimmed.contains('\n')
        || trimmed.contains('\r')
        || trimmed.contains('>')
        || trimmed.contains('<')
        || trimmed.contains('`')
        || trimmed.contains("$(")
        || trimmed.contains('{')
        || trimmed.contains('}')
    {
        return false;
    }

    // Split only on `|`, `;`, or `&&` (reject standalone `&` call/background operator)
    let bytes = trimmed.as_bytes();
    let mut segments: Vec<&str> = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    while i < bytes.len() {
        let ch = bytes[i];
        if ch == b'\'' && !in_double {
            in_single = !in_single;
            i += 1;
            continue;
        }
        if ch == b'"' && !in_single {
            in_double = !in_double;
            i += 1;
            continue;
        }
        if !in_single && !in_double {
            if ch == b'|' || ch == b';' {
                segments.push(&trimmed[start..i]);
                i += 1;
                if ch == b'|' && i < bytes.len() && bytes[i] == b'|' {
                    i += 1;
                }
                start = i;
                continue;
            }
            if ch == b'&' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'&' {
                    segments.push(&trimmed[start..i]);
                    i += 2;
                    start = i;
                    continue;
                }
                // Standalone `&` (PowerShell call operator or backgrounding) is not allowlisted
                return false;
            }
        }
        i += 1;
    }
    if in_single || in_double {
        return false;
    }
    segments.push(&trimmed[start..]);

    let mut non_empty = 0usize;
    for seg in segments {
        let seg_trim = seg.trim();
        if seg_trim.is_empty() {
            continue;
        }
        non_empty += 1;
        if !is_safe_auto_shell_segment(seg_trim) {
            return false;
        }
    }
    non_empty > 0
}

fn is_safe_auto_shell_segment(segment: &str) -> bool {
    let tokens: Vec<String> = segment
        .split_whitespace()
        .map(|t| t.trim_matches(|c| matches!(c, '\'' | '"')).to_ascii_lowercase())
        .collect();
    let Some(first_raw) = tokens.first() else {
        return false;
    };
    let cmd = first_raw.trim_end_matches(".exe").trim_end_matches(".cmd");
    let arg1 = tokens.get(1).map(String::as_str).unwrap_or("");
    let arg2 = tokens.get(2).map(String::as_str).unwrap_or("");

    // 1. Read-only inspection & formatting commands
    const READONLY_CMDS: &[&str] = &[
        "dir",
        "ls",
        "gci",
        "get-childitem",
        "cat",
        "type",
        "gc",
        "get-content",
        "gi",
        "get-item",
        "get-itemproperty",
        "pwd",
        "gl",
        "get-location",
        "sls",
        "select-string",
        "select",
        "select-object",
        "sort",
        "sort-object",
        "measure",
        "measure-object",
        "ft",
        "format-table",
        "fl",
        "format-list",
        "out-string",
        "findstr",
        "tree",
        "test-path",
        "resolve-path",
        "split-path",
        "join-path",
        "get-filehash",
        "get-date",
        "gps",
        "get-process",
        "gsv",
        "get-service",
        "get-netipaddress",
        "ipconfig",
        "hostname",
        "whoami",
        "where",
        "gcm",
        "get-command",
        "echo",
        "write-output",
        "head",
        "tail",
        "wc",
        "rg",
        "fd",
        "grep",
    ];
    if READONLY_CMDS.contains(&cmd) {
        return true;
    }

    // 2. Version checks for common runtimes
    if matches!(cmd, "node" | "python" | "py" | "rustc" | "go" | "java" | "dotnet")
        && matches!(arg1, "--version" | "-v" | "-V" | "version")
        && tokens.len() == 2
    {
        return true;
    }

    // 3. Git read-only subcommands
    if cmd == "git" {
        return match arg1 {
            "status" | "log" | "diff" | "show" | "rev-parse" | "describe" | "ls-files"
            | "blame" | "shortlog" | "grep" | "--version" => true,
            "branch" => tokens
                .iter()
                .skip(2)
                .all(|t| matches!(t.as_str(), "-a" | "--all" | "-v" | "-vv" | "--list" | "-r" | "--remotes")),
            "tag" => tokens
                .iter()
                .skip(2)
                .all(|t| matches!(t.as_str(), "-l" | "--list" | "-n")),
            "remote" => matches!(arg2, "" | "-v" | "show"),
            _ => false,
        };
    }

    // 4. Rust / Cargo check, test, build, lint
    if cmd == "cargo" {
        return match arg1 {
            "check" | "test" | "build" | "clippy" | "metadata" | "tree" | "--version" => true,
            "fmt" => tokens.iter().any(|t| t == "--check"),
            _ => false,
        };
    }

    // 5. JS/TS package manager build/test/lint/typecheck
    if matches!(cmd, "npm" | "pnpm" | "yarn") {
        return match arg1 {
            "test" | "ls" | "list" | "--version" | "-v" => true,
            "run" => {
                arg2 == "test"
                    || arg2.starts_with("test:")
                    || arg2 == "build"
                    || arg2.starts_with("build:")
                    || arg2 == "lint"
                    || arg2.starts_with("lint:")
                    || arg2 == "typecheck"
                    || arg2 == "check"
            }
            "build" | "lint" | "typecheck" if cmd != "npm" => true,
            _ => false,
        };
    }

    // 6. Direct test/lint/build runners
    match cmd {
        "tsc" | "eslint" | "vitest" | "jest" | "pytest" => true,
        "prettier" => tokens.iter().any(|t| t == "--check" || t == "-c"),
        "npx" => matches!(arg1, "tsc" | "vitest" | "jest" | "eslint"),
        "go" => matches!(arg1, "test" | "build" | "vet" | "version"),
        "dotnet" => matches!(arg1, "build" | "test" | "--version" | "--info"),
        "mvn" | "gradle" | "gradlew" => matches!(arg1, "test" | "compile" | "check" | "--version"),
        _ => false,
    }
}

// ============================================================================
// SSRF-Safe Public URL / IP Validators
// ============================================================================

fn is_blocked_ipv4(ip: Ipv4Addr) -> bool {
    let oct = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        // CGNAT 100.64.0.0/10
        || (oct[0] == 100 && (oct[1] & 0b1100_0000) == 64)
        // Reserved / protocol / bench ranges
        || (oct[0] == 192 && oct[1] == 0 && oct[2] == 0)
        || (oct[0] == 198 && (oct[1] == 18 || oct[1] == 19))
        || oct[0] >= 240
}

fn is_blocked_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_blocked_ipv4(v4);
    }
    let seg0 = ip.segments()[0];
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (seg0 & 0xfe00) == 0xfc00 // fc00::/7 unique local
        || (seg0 & 0xffc0) == 0xfe80 // fe80::/10 link-local
}

pub fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_blocked_ipv4(v4),
        IpAddr::V6(v6) => is_blocked_ipv6(v6),
    }
}

pub fn validate_public_url(raw_url: &str, resolve_dns: bool) -> Result<reqwest::Url, String> {
    let trimmed = raw_url.trim();
    let parsed = reqwest::Url::parse(trimmed).map_err(|e| format!("Invalid URL: {e}"))?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return Err(format!("Blocked non-HTTP URL scheme: {scheme}"));
    }
    let host_raw = parsed
        .host_str()
        .ok_or_else(|| "URL has no host".to_string())?;
    let host = host_raw.trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
    if host.is_empty()
        || host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host.ends_with(".lan")
    {
        return Err(format!("Blocked local/private host: {host}"));
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        if is_blocked_ip(ip) {
            return Err(format!("Blocked non-public IP: {ip}"));
        }
        return Ok(parsed);
    }
    if !host.contains('.') {
        return Err(format!("Blocked single-label intranet host: {host}"));
    }
    if resolve_dns {
        let port = parsed.port_or_known_default().unwrap_or(80);
        let addrs: Vec<_> = (host.as_str(), port)
            .to_socket_addrs()
            .map_err(|e| format!("DNS resolution failed for `{host}`: {e}"))?
            .collect();
        if addrs.is_empty() {
            return Err(format!("No DNS addresses resolved for `{host}`"));
        }
        for sa in addrs {
            if is_blocked_ip(sa.ip()) {
                return Err(format!(
                    "Blocked host `{host}` resolving to private/local IP {}",
                    sa.ip()
                ));
            }
        }
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_blocking_protects_os_and_secrets() {
        assert!(is_blocked_path(Path::new("C:\\Windows\\System32\\cmd.exe"), false));
        assert!(is_blocked_path(Path::new("\\\\?\\C:\\Windows\\System32\\cmd.exe"), false));
        assert!(is_blocked_path(Path::new("C:\\Program Files\\App\\a.dll"), true));
        assert!(is_blocked_path(Path::new("C:\\Users\\Test\\AppData\\Local\\Buddy\\secret.dpapi"), false));
        assert!(is_blocked_path(Path::new("C:\\Users\\Test\\AppData\\Local\\Buddy\\keys\\prof_1.dpapi"), false));
        assert!(is_blocked_path(Path::new("C:\\Users\\Test\\AppData\\Local\\Buddy\\buddy.db"), false));
        assert!(is_blocked_path(Path::new("C:\\Users\\Test\\AppData\\Local\\Buddy\\mobile_bridge.json"), false));
        assert!(is_blocked_path(Path::new("C:\\Users\\Test\\AppData\\Local\\Buddy\\browser_profile\\Cookies"), false));
        assert!(!is_blocked_path(Path::new("C:\\Users\\Test\\Desktop\\notes.md"), true));
    }

    #[test]
    fn auto_shell_allowlist_permits_readonly_and_build_only() {
        assert!(is_safe_auto_shell_command("git status"));
        assert!(is_safe_auto_shell_command("Get-ChildItem | Select-Object Name"));
        assert!(is_safe_auto_shell_command("cargo test && cargo clippy"));
        assert!(is_safe_auto_shell_command("npm run build"));
        assert!(is_safe_auto_shell_command("npm run test:ui"));
        assert!(is_safe_auto_shell_command("tsc --noEmit"));

        // Non-allowlisted commands must require confirmation in Auto
        assert!(!is_safe_auto_shell_command("python script.py"));
        assert!(!is_safe_auto_shell_command("curl https://example.com"));
        assert!(!is_safe_auto_shell_command("echo hi > out.txt"));
        assert!(!is_safe_auto_shell_command("git status; python evil.py"));
        assert!(!is_safe_auto_shell_command("ls $(whoami)"));
        assert!(!is_safe_auto_shell_command("Get-ChildItem | Where-Object { Remove-Item $_ }"));
        assert!(!is_safe_auto_shell_command("& notepad.exe"));
        assert!(!is_safe_auto_shell_command("git commit -m 'x'"));
    }

    #[test]
    fn mobile_file_access_blocks_secrets_and_allows_safe_media() {
        let base = std::env::temp_dir().join("buddy_mobile_file_acl_test");
        let _ = std::fs::remove_dir_all(&base);
        let data_dir = base.join("Buddy");
        let shots = data_dir.join("screenshots");
        let keys = data_dir.join("keys");
        let downloads = base.join("Downloads");
        let unrelated = base.join("Other");
        std::fs::create_dir_all(&shots).unwrap();
        std::fs::create_dir_all(&keys).unwrap();
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::create_dir_all(&unrelated).unwrap();

        let shot = shots.join("s1.png");
        let secret = data_dir.join("secret.dpapi");
        let key_file = keys.join("p1.dpapi");
        let db_file = data_dir.join("buddy.db");
        let bridge_cfg = data_dir.join("mobile_bridge.json");
        let dl_mp3 = downloads.join("song.mp3");
        let other_txt = unrelated.join("private.txt");
        for f in [&shot, &secret, &key_file, &db_file, &bridge_cfg, &dl_mp3, &other_txt] {
            std::fs::write(f, b"test").unwrap();
        }

        let extra = vec![downloads.clone()];
        assert!(is_mobile_file_allowed(&shot, &data_dir, &extra));
        assert!(is_mobile_file_allowed(&dl_mp3, &data_dir, &extra));
        assert!(!is_mobile_file_allowed(&secret, &data_dir, &extra));
        assert!(!is_mobile_file_allowed(&key_file, &data_dir, &extra));
        assert!(!is_mobile_file_allowed(&db_file, &data_dir, &extra));
        assert!(!is_mobile_file_allowed(&bridge_cfg, &data_dir, &extra));
        assert!(!is_mobile_file_allowed(&other_txt, &data_dir, &extra));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn ssrf_blocks_local_private_and_metadata_urls() {
        assert!(validate_public_url("http://127.0.0.1:8080/admin", false).is_err());
        assert!(validate_public_url("http://localhost:1420/", false).is_err());
        assert!(validate_public_url("http://169.254.169.254/latest/meta-data", false).is_err());
        assert!(validate_public_url("http://192.168.1.1/", false).is_err());
        assert!(validate_public_url("http://[::1]:3000/", false).is_err());
        assert!(validate_public_url("file:///C:/Windows/win.ini", false).is_err());
        assert!(validate_public_url("https://example.com/docs", false).is_ok());
    }
}
