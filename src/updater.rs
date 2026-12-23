//! Self-updater: checks GitHub Releases for a newer 2.x version, downloads `DesktopPet.exe`,
//! verifies it against the release's `DesktopPet.exe.sha256`, then swaps it in.
//!
//! Network calls use Windows' `WinHTTP` (system proxy and certificates); hashing uses
//! Windows' `BCrypt`. Both run on a background thread; results go back to the window as messages.

use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpAddRequestHeaders,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts,
};
use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows::core::{HSTRING, PCWSTR};

/// This build's version, from `Cargo.toml`.
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The GitHub page, from `Cargo.toml`.
pub const REPOSITORY_URL: &str = env!("CARGO_PKG_REPOSITORY");

pub const EXE_ASSET: &str = "DesktopPet.exe";
pub const HASH_ASSET: &str = "DesktopPet.exe.sha256";

/// Largest download accepted, as a guard against a wrong or runaway response.
const MAX_DOWNLOAD: usize = 64 * 1024 * 1024;

const TIMEOUT_MS: i32 = 30_000;

/// A version as `(major, minor, patch)`.
pub type Version = (u64, u64, u64);

/// Parses `2.1.0`, `v2.1` or `V2`. Missing parts count as 0. Pre-release suffixes such as
/// `2.1.0-beta` are rejected.
pub fn parse_version(text: &str) -> Option<Version> {
    let text = text.trim().trim_start_matches(['v', 'V']);
    let mut parts = text.split('.');
    let mut next = || -> Option<u64> {
        match parts.next() {
            None => Some(0),
            Some(part) => part.parse().ok(),
        }
    };
    let version = (next()?, next()?, next()?);
    parts.next().is_none().then_some(version)
}

/// A release that can replace this build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    /// Version text without the leading `v`, for messages and "skip this version".
    pub version: String,
    pub exe_url: String,
    pub hash_url: String,
}

#[derive(Deserialize)]
struct ReleaseJson {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<AssetJson>,
}

#[derive(Deserialize)]
struct AssetJson {
    name: String,
    browser_download_url: String,
}

/// Reads a GitHub "latest release" response. Returns the update if it is newer than
/// `current`, has the same major version, and has both the EXE and hash files.
pub fn update_from_release(json: &[u8], current: Version) -> Result<Option<Update>, String> {
    let release: ReleaseJson =
        serde_json::from_slice(json).map_err(|e| format!("unexpected response: {e}"))?;
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let Some(version) = parse_version(&release.tag_name) else {
        return Ok(None);
    };
    // Only 2.x updates install themselves; a new major version is a manual update.
    if version.0 != current.0 || version <= current {
        return Ok(None);
    }
    let url = |name: &str| {
        release
            .assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(name))
            .map(|a| a.browser_download_url.clone())
    };
    let (Some(exe_url), Some(hash_url)) = (url(EXE_ASSET), url(HASH_ASSET)) else {
        return Ok(None);
    };
    Ok(Some(Update {
        version: format!("{}.{}.{}", version.0, version.1, version.2),
        exe_url,
        hash_url,
    }))
}

/// The "latest release" API address for the repository in `Cargo.toml`.
pub fn latest_release_api_url() -> String {
    let repo = REPOSITORY_URL
        .trim_end_matches('/')
        .trim_start_matches("https://github.com/");
    format!("https://api.github.com/repos/{repo}/releases/latest")
}

/// Asks GitHub for a newer 2.x release.
pub fn check() -> Result<Option<Update>, String> {
    let current = parse_version(CURRENT_VERSION).ok_or("this build has no valid version")?;
    let json = http_get(
        &latest_release_api_url(),
        Some("application/vnd.github+json"),
    )?;
    update_from_release(&json, current)
}

/// Reads the hash from a `.sha256` file: the first 64-character hex word.
pub fn parse_hash_file(text: &str) -> Option<String> {
    text.split_whitespace()
        .next()
        .filter(|word| word.len() == 64 && word.chars().all(|c| c.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
}

/// Downloads and verifies the update, then puts it in place of the running EXE.
/// Afterwards the caller starts the new EXE and exits.
pub fn install(update: &Update, exe: &Path) -> Result<(), String> {
    let hash_text = http_get(&update.hash_url, None)?;
    let expected = parse_hash_file(&String::from_utf8_lossy(&hash_text))
        .ok_or("the release's hash file is not valid")?;
    let bytes = http_get(&update.exe_url, None)?;
    replace_exe(exe, &bytes, &expected)
}

/// Verifies `bytes` against `expected` (lowercase hex SHA-256), then swaps them in for `exe`.
/// On any failure the current EXE stays in place.
fn replace_exe(exe: &Path, bytes: &[u8], expected: &str) -> Result<(), String> {
    let actual = sha256_hex(bytes)?;
    if actual != expected {
        return Err("the download does not match the release's hash; nothing was changed".into());
    }

    let new = with_suffix(exe, "new");
    let old = old_exe_path(exe);
    fs::write(&new, bytes).map_err(|e| format!("could not save the update: {e}"))?;
    // Windows lets a running EXE be renamed, but not overwritten.
    let _ = fs::remove_file(&old);
    if let Err(e) = fs::rename(exe, &old) {
        let _ = fs::remove_file(&new);
        return Err(format!("could not move the current version aside: {e}"));
    }
    if let Err(e) = fs::rename(&new, exe) {
        let _ = fs::rename(&old, exe);
        return Err(format!("could not put the update in place: {e}"));
    }
    Ok(())
}

/// Where the previous EXE waits after an update, until the new version deletes it.
pub fn old_exe_path(exe: &Path) -> PathBuf {
    with_suffix(exe, "old")
}

/// Deletes the EXE left by an update. The old process may still be closing, so this
/// retries for a few seconds on a background thread.
pub fn remove_old_exe(exe: &Path) {
    let old = old_exe_path(exe);
    if !old.exists() {
        return;
    }
    std::thread::spawn(move || {
        for _ in 0..20 {
            if fs::remove_file(&old).is_ok() || !old.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        crate::logfile::write(&format!("Could not delete {}", old.display()));
    });
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".");
    name.push(suffix);
    PathBuf::from(name)
}

pub fn sha256_hex(bytes: &[u8]) -> Result<String, String> {
    let mut digest = [0u8; 32];
    // SAFETY: one-shot hash with Windows' built-in SHA-256 provider into a 32-byte buffer.
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut digest) };
    if status.is_err() {
        return Err(format!("hashing failed (0x{:08X})", status.0));
    }
    let mut hex = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}

/// Splits `https://host/path` into host and path. Only HTTPS is accepted.
fn split_url(url: &str) -> Result<(&str, &str), String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| format!("not an https address: {url}"))?;
    let (host, path) = rest.find('/').map_or((rest, "/"), |i| rest.split_at(i));
    if host.is_empty() || host.contains(':') {
        return Err(format!("unsupported address: {url}"));
    }
    Ok((host, path))
}

/// Closes a `WinHTTP` handle when dropped.
struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void, what: &str) -> Result<Self, String> {
        if raw.is_null() {
            Err(format!(
                "{what} failed: {}",
                windows::core::Error::from_thread()
            ))
        } else {
            Ok(Self(raw))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from WinHTTP and is closed once.
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

/// HTTPS GET. Follows redirects (release downloads redirect to a CDN).
fn http_get(url: &str, accept: Option<&str>) -> Result<Vec<u8>, String> {
    let (host, path) = split_url(url)?;
    let agent = HSTRING::from(format!("DesktopPet/{CURRENT_VERSION}"));
    // SAFETY: WinHTTP calls with handles wrapped in `Handle`; buffers are locals that
    // outlive each call.
    unsafe {
        let session = Handle::new(
            WinHttpOpen(
                &agent,
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ),
            "starting WinHTTP",
        )?;
        let _ = WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS);
        let connection = Handle::new(
            WinHttpConnect(session.0, &HSTRING::from(host), 443, 0),
            "connecting",
        )?;
        let request = Handle::new(
            WinHttpOpenRequest(
                connection.0,
                &HSTRING::from("GET"),
                &HSTRING::from(path),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_OPEN_REQUEST_FLAGS(WINHTTP_FLAG_SECURE.0),
            ),
            "opening the request",
        )?;
        if let Some(accept) = accept {
            let header: Vec<u16> = format!("Accept: {accept}\r\n").encode_utf16().collect();
            let _ = WinHttpAddRequestHeaders(request.0, &header, 0x2000_0000); // ADD
        }
        WinHttpSendRequest(request.0, None, None, 0, 0, 0)
            .map_err(|e| format!("could not reach {host}: {e}"))?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())
            .map_err(|e| format!("no response from {host}: {e}"))?;

        let mut status: u32 = 0;
        let mut size = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(std::ptr::from_mut(&mut status).cast()),
            &raw mut size,
            std::ptr::null_mut(),
        )
        .map_err(|e| format!("bad response from {host}: {e}"))?;
        if status != 200 {
            return Err(format!("{host} answered with status {status}"));
        }

        let mut body = Vec::new();
        loop {
            let mut available: u32 = 0;
            WinHttpQueryDataAvailable(request.0, &raw mut available)
                .map_err(|e| format!("download from {host} failed: {e}"))?;
            if available == 0 {
                break;
            }
            let start = body.len();
            body.resize(start + available as usize, 0);
            let mut read: u32 = 0;
            WinHttpReadData(
                request.0,
                body[start..].as_mut_ptr().cast(),
                available,
                &raw mut read,
            )
            .map_err(|e| format!("download from {host} failed: {e}"))?;
            body.truncate(start + read as usize);
            if body.len() > MAX_DOWNLOAD {
                return Err(format!("download from {host} is too large"));
            }
        }
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, assets: &[&str]) -> Vec<u8> {
        let assets: Vec<_> = assets
            .iter()
            .map(|name| {
                serde_json::json!({
                    "name": name,
                    "browser_download_url": format!("https://example.com/{tag}/{name}"),
                })
            })
            .collect();
        serde_json::to_vec(&serde_json::json!({ "tag_name": tag, "assets": assets })).unwrap()
    }

    const BOTH: [&str; 2] = [EXE_ASSET, HASH_ASSET];

    #[test]
    fn versions_parse() {
        assert_eq!(parse_version("2.1.3"), Some((2, 1, 3)));
        assert_eq!(parse_version("v2.1"), Some((2, 1, 0)));
        assert_eq!(parse_version("V9"), Some((9, 0, 0)));
        assert_eq!(parse_version("2.1.0-beta"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
        assert_eq!(parse_version("latest"), None);
        assert!(parse_version(CURRENT_VERSION).is_some());
    }

    #[test]
    fn newer_minor_release_is_an_update() {
        let update = update_from_release(&release("v2.1.0", &BOTH), (2, 0, 0))
            .unwrap()
            .unwrap();
        assert_eq!(update.version, "2.1.0");
        assert!(update.exe_url.ends_with("/DesktopPet.exe"));
        assert!(update.hash_url.ends_with("/DesktopPet.exe.sha256"));
    }

    #[test]
    fn same_or_older_release_is_not_an_update() {
        assert_eq!(
            update_from_release(&release("v2.0.0", &BOTH), (2, 0, 0)),
            Ok(None)
        );
        assert_eq!(
            update_from_release(&release("v2.0.0", &BOTH), (2, 0, 1)),
            Ok(None)
        );
    }

    #[test]
    fn other_major_versions_are_ignored() {
        // The V1 releases (for example "V9" with only DesktopPet.zip) and a future 3.0.
        assert_eq!(
            update_from_release(&release("V9", &["DesktopPet.zip"]), (2, 0, 0)),
            Ok(None)
        );
        assert_eq!(
            update_from_release(&release("v9", &BOTH), (2, 0, 0)),
            Ok(None)
        );
        assert_eq!(
            update_from_release(&release("v3.0.0", &BOTH), (2, 0, 0)),
            Ok(None)
        );
    }

    #[test]
    fn release_without_both_files_is_ignored() {
        assert_eq!(
            update_from_release(&release("v2.1.0", &[EXE_ASSET]), (2, 0, 0)),
            Ok(None)
        );
        assert_eq!(
            update_from_release(&release("v2.1.0", &[HASH_ASSET]), (2, 0, 0)),
            Ok(None)
        );
    }

    #[test]
    fn prerelease_flag_is_ignored() {
        let json = serde_json::to_vec(&serde_json::json!({
            "tag_name": "v2.1.0",
            "prerelease": true,
            "assets": [],
        }))
        .unwrap();
        assert_eq!(update_from_release(&json, (2, 0, 0)), Ok(None));
        assert!(update_from_release(b"not json", (2, 0, 0)).is_err());
    }

    #[test]
    fn api_url_comes_from_cargo_repository() {
        assert_eq!(
            latest_release_api_url(),
            "https://api.github.com/repos/pomtom44/DesktopPet/releases/latest"
        );
    }

    #[test]
    fn hash_file_formats() {
        let hash = "A".repeat(64);
        assert_eq!(parse_hash_file(&hash), Some("a".repeat(64)));
        assert_eq!(
            parse_hash_file(&format!("{hash}  DesktopPet.exe\n")),
            Some("a".repeat(64))
        );
        assert_eq!(parse_hash_file("abc"), None);
        assert_eq!(parse_hash_file(""), None);
    }

    #[test]
    fn sha256_matches_known_value() {
        assert_eq!(
            sha256_hex(b"abc").unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn urls_split_into_host_and_path() {
        assert_eq!(
            split_url("https://api.github.com/repos/x/y"),
            Ok(("api.github.com", "/repos/x/y"))
        );
        assert_eq!(split_url("https://example.com"), Ok(("example.com", "/")));
        assert!(split_url("http://example.com/").is_err());
        assert!(split_url("https://example.com:8443/").is_err());
    }

    #[test]
    fn install_paths() {
        let exe = Path::new(r"C:\Pets\DesktopPet.exe");
        assert_eq!(
            old_exe_path(exe),
            PathBuf::from(r"C:\Pets\DesktopPet.exe.old")
        );
        assert_eq!(
            with_suffix(exe, "new"),
            PathBuf::from(r"C:\Pets\DesktopPet.exe.new")
        );
    }

    #[test]
    fn replace_swaps_and_keeps_old_until_cleanup() {
        let dir = std::env::temp_dir().join(format!("desktoppet-update-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("DesktopPet.exe");
        fs::write(&exe, b"old version").unwrap();

        // Wrong hash: nothing changes.
        assert!(replace_exe(&exe, b"new version", &"0".repeat(64)).is_err());
        assert_eq!(fs::read(&exe).unwrap(), b"old version");
        assert!(!with_suffix(&exe, "new").exists());

        // Right hash: new EXE in place, old one kept aside.
        let hash = sha256_hex(b"new version").unwrap();
        replace_exe(&exe, b"new version", &hash).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new version");
        assert_eq!(fs::read(old_exe_path(&exe)).unwrap(), b"old version");

        // A second update replaces a leftover .old file.
        let hash = sha256_hex(b"newer version").unwrap();
        replace_exe(&exe, b"newer version", &hash).unwrap();
        assert_eq!(fs::read(old_exe_path(&exe)).unwrap(), b"new version");

        fs::remove_dir_all(&dir).unwrap();
    }

    /// Talks to the real GitHub API. Run with `cargo test -- --ignored`.
    #[test]
    #[ignore = "needs network"]
    fn live_github_check() {
        let result = check();
        println!("live check: {result:?}");
        assert!(result.is_ok(), "{result:?}");

        // Release downloads redirect to another host; WinHTTP must follow.
        let exe = http_get(
            &format!("{REPOSITORY_URL}/releases/latest/download/{EXE_ASSET}"),
            None,
        )
        .unwrap();
        println!("downloaded {} bytes", exe.len());
        assert!(exe.starts_with(b"MZ"), "a Windows EXE");
    }
}
