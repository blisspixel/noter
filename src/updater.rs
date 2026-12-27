//! Explicit, user-initiated release checking and SHA-256-verified installation.
//!
//! Never called on startup or on a timer. Uses only the platform's native
//! `curl` and `tar` tools with HTTPS-only TLS 1.2+, bounded sizes, and zero
//! telemetry, cookies, document data, or log files.

use std::cmp::Ordering;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use noter::core::terminal_text::escape_terminal_text;

/// Official GitHub repository owning Noter releases.
pub const GITHUB_REPOSITORY: &str = "blisspixel/noter";
/// Public releases page URL shown in dialogs and CLI output.
pub const RELEASES_PAGE_URL: &str = "https://github.com/blisspixel/noter/releases";
/// Minimal GitHub Releases API endpoint returning only the latest release entry.
const RELEASES_API_URL: &str = "https://api.github.com/repos/blisspixel/noter/releases?per_page=1";
/// Maximum bytes accepted for release metadata or a `.sha256` sidecar (256 KiB).
const MAX_METADATA_BYTES: u64 = 256 * 1024;
/// Maximum bytes accepted for a compressed release archive (32 MiB).
const MAX_ARCHIVE_BYTES: u64 = 32 * 1024 * 1024;
/// Maximum seconds allowed for a metadata check request.
const CHECK_TIMEOUT_SECS: &str = "20";
/// Maximum seconds allowed for a confirmed archive download.
const DOWNLOAD_TIMEOUT_SECS: &str = "120";

/// Parsed `SemVer` 2.0.0 version supporting prerelease comparison.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    prerelease: Vec<PrereleaseId>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum PrereleaseId {
    Numeric(u64),
    Alpha(String),
}

impl Ord for PrereleaseId {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            (Self::Numeric(_), Self::Alpha(_)) => Ordering::Less,
            (Self::Alpha(_), Self::Numeric(_)) => Ordering::Greater,
            (Self::Alpha(a), Self::Alpha(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PrereleaseId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(
                || match (self.prerelease.is_empty(), other.prerelease.is_empty()) {
                    (true, true) => Ordering::Equal,
                    (true, false) => Ordering::Greater,
                    (false, true) => Ordering::Less,
                    (false, false) => self.prerelease.cmp(&other.prerelease),
                },
            )
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl SemVer {
    /// Parses a strict `SemVer` string (`X.Y.Z` or `X.Y.Z-pre.1`, optional leading `v`).
    pub fn parse(raw: &str) -> Option<Self> {
        let stripped = raw.strip_prefix('v').unwrap_or(raw);
        let (core, pre) = match stripped.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (stripped, None),
        };
        let mut parts = core.split('.');
        let major = parse_non_leading_zero_u64(parts.next()?)?;
        let minor = parse_non_leading_zero_u64(parts.next()?)?;
        let patch = parse_non_leading_zero_u64(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        let mut prerelease = Vec::new();
        if let Some(pre) = pre {
            if pre.is_empty() {
                return None;
            }
            for id in pre.split('.') {
                if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                    return None;
                }
                if id.bytes().all(|b| b.is_ascii_digit()) {
                    prerelease.push(PrereleaseId::Numeric(parse_non_leading_zero_u64(id)?));
                } else {
                    prerelease.push(PrereleaseId::Alpha(id.to_owned()));
                }
            }
        }
        Some(Self {
            major,
            minor,
            patch,
            prerelease,
        })
    }
}

fn parse_non_leading_zero_u64(text: &str) -> Option<u64> {
    if text.is_empty()
        || !text.bytes().all(|b| b.is_ascii_digit())
        || (text.len() > 1 && text.starts_with('0'))
    {
        return None;
    }
    text.parse::<u64>().ok()
}

/// Supported release target archive metadata.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PlatformAsset {
    /// Target triple matching GitHub release archive naming.
    pub target: &'static str,
    /// Archive filename (e.g. `noter-x86_64-pc-windows-msvc.zip`).
    pub archive_name: &'static str,
    /// Executable filename inside the extracted archive.
    pub binary_name: &'static str,
}

/// Returns the official release archive descriptor for the given OS and CPU.
#[must_use]
pub fn platform_asset_for(os: &str, arch: &str) -> Option<PlatformAsset> {
    match (os, arch) {
        ("windows", "x86_64") => Some(PlatformAsset {
            target: "x86_64-pc-windows-msvc",
            archive_name: "noter-x86_64-pc-windows-msvc.zip",
            binary_name: "noter.exe",
        }),
        ("linux", "x86_64") => Some(PlatformAsset {
            target: "x86_64-unknown-linux-gnu",
            archive_name: "noter-x86_64-unknown-linux-gnu.tar.xz",
            binary_name: "noter",
        }),
        ("macos", "aarch64") => Some(PlatformAsset {
            target: "aarch64-apple-darwin",
            archive_name: "noter-aarch64-apple-darwin.tar.xz",
            binary_name: "noter",
        }),
        ("macos", "x86_64") => Some(PlatformAsset {
            target: "x86_64-apple-darwin",
            archive_name: "noter-x86_64-apple-darwin.tar.xz",
            binary_name: "noter",
        }),
        _ => None,
    }
}

/// Returns the official release archive descriptor for the current OS and CPU.
#[must_use]
pub fn current_platform_asset() -> Option<PlatformAsset> {
    platform_asset_for(std::env::consts::OS, std::env::consts::ARCH)
}

/// External package manager detected from the running executable's path.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PackageManager {
    Homebrew,
    SystemManager,
    WindowsMsi,
}

impl PackageManager {
    /// Human-readable deferral instruction.
    pub const fn guidance(self) -> &'static str {
        match self {
            Self::Homebrew => "This installation is managed by Homebrew. Run `brew upgrade noter`.",
            Self::SystemManager => {
                "This installation is managed by your system package manager. Update Noter through that manager."
            }
            Self::WindowsMsi => {
                "This installation is managed by the Windows MSI package. Download and run the new MSI from GitHub Releases."
            }
        }
    }
}

fn detect_package_manager_from_path(exe_path: &Path) -> Option<PackageManager> {
    let normalized = exe_path.to_string_lossy().replace('\\', "/");
    let lower = normalized.to_ascii_lowercase();
    if lower.contains("/cellar/noter/")
        || lower.starts_with("/opt/homebrew/")
        || lower.starts_with("/home/linuxbrew/")
    {
        return Some(PackageManager::Homebrew);
    }
    if lower == "/usr/bin/noter" || lower == "/usr/sbin/noter" {
        return Some(PackageManager::SystemManager);
    }
    if lower.contains("/program files/noter/") || lower.contains("/program files (x86)/noter/") {
        return Some(PackageManager::WindowsMsi);
    }
    None
}

/// Detects whether `exe_path` (or its canonical target if it is a symlink)
/// belongs to a managed package installation.
#[must_use]
pub fn detect_package_manager(exe_path: &Path) -> Option<PackageManager> {
    if let Some(manager) = detect_package_manager_from_path(exe_path) {
        return Some(manager);
    }
    let canonical = fs::canonicalize(exe_path).ok()?;
    detect_package_manager_from_path(&canonical)
}

/// Release information parsed from one GitHub Releases API object.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ReleaseInfo {
    /// Validated Git tag (e.g. `v0.1.0-beta.2.3`).
    pub tag: String,
    /// Version without leading `v`.
    pub version: String,
    /// Official GitHub release notes URL constructed from `tag`.
    pub release_notes_url: String,
}

impl ReleaseInfo {
    /// Constructs the official archive download URL for `asset`.
    #[must_use]
    pub fn archive_url(&self, asset: PlatformAsset) -> String {
        format!(
            "https://github.com/{GITHUB_REPOSITORY}/releases/download/{}/{}",
            self.tag, asset.archive_name
        )
    }

    /// Constructs the official `.sha256` sidecar URL for `asset`.
    #[must_use]
    pub fn checksum_url(&self, asset: PlatformAsset) -> String {
        format!("{}.sha256", self.archive_url(asset))
    }
}

/// Comparison between the running version and the latest GitHub release.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum UpdateAvailability {
    /// Running version equals the latest published release.
    AlreadyCurrent,
    /// A newer official release is available.
    UpdateAvailable,
    /// Running build is newer than the latest published release (e.g. local checkout).
    AheadOfLatest,
}

/// Outcome of an explicit user-initiated release check.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct UpdateCheckReport {
    /// Running Noter version (`CARGO_PKG_VERSION`).
    pub current_version: String,
    /// Latest official release metadata.
    pub latest: ReleaseInfo,
    /// `SemVer` comparison outcome.
    pub availability: UpdateAvailability,
    /// Detected package manager that should handle upgrades instead of self-update.
    pub managed_by: Option<PackageManager>,
    /// Official release archive descriptor for this OS/CPU, if published.
    pub asset: Option<PlatformAsset>,
}

/// Reads one unambiguous top-level tag from the single-release GitHub response.
///
/// # Errors
///
/// Rejects ambiguous responses, explicit drafts and invalid `SemVer` release tags.
pub fn parse_latest_release_json(json: &str) -> Result<ReleaseInfo, String> {
    let raw_tag = release_tag(json)
        .ok_or_else(|| "Expected one GitHub release with a unique `tag_name`".to_owned())?;
    if !is_valid_release_tag(&raw_tag) {
        return Err(format!(
            "release tag `{}` is not a valid SemVer tag",
            escape_terminal_text(&raw_tag)
        ));
    }
    let version = raw_tag.strip_prefix('v').unwrap_or(&raw_tag).to_owned();
    let release_notes_url = format!("{RELEASES_PAGE_URL}/tag/{raw_tag}");
    Ok(ReleaseInfo {
        tag: raw_tag,
        version,
        release_notes_url,
    })
}

fn is_valid_release_tag(tag: &str) -> bool {
    tag.starts_with('v') && tag.len() <= 64 && SemVer::parse(tag).is_some()
}

// The endpoint requests one release. Inspect the entire envelope before using
// its tag so a later entry, duplicated key or truncated reply cannot select it.
fn release_tag(json: &str) -> Option<String> {
    let mut rest = json
        .trim_matches(JSON_SPACE)
        .strip_prefix('[')?
        .trim_start_matches(JSON_SPACE)
        .strip_prefix('{')?
        .trim_start_matches(JSON_SPACE);
    let mut tag = None;
    let mut saw_draft = false;
    loop {
        let (key, value) = json_member(rest)?;
        rest = match key.as_str() {
            "tag_name" => {
                if tag.is_some() {
                    return None;
                }
                let (tag_name, end) = scan_json_string_token(value, 0)?;
                tag = Some(tag_name);
                &value[end..]
            }
            "draft" => {
                if saw_draft {
                    return None;
                }
                saw_draft = true;
                value.strip_prefix("false")?
            }
            _ => skip_release_value(value, 32)?,
        }
        .trim_start_matches(JSON_SPACE);
        if let Some(after_object) = rest.strip_prefix('}') {
            return tag.filter(|_| after_object.trim_start_matches(JSON_SPACE) == "]");
        }
        rest = rest.strip_prefix(',')?.trim_start_matches(JSON_SPACE);
    }
}

const JSON_SPACE: [char; 4] = [' ', '\t', '\n', '\r'];

fn json_member(input: &str) -> Option<(String, &str)> {
    let (key, end) = scan_json_string_token(input, 0)?;
    let value = input[end..]
        .trim_start_matches(JSON_SPACE)
        .strip_prefix(':')?;
    Some((key, value.trim_start_matches(JSON_SPACE)))
}

// Validate ignored values as well as the tag. Bound nesting independently
// of the transport byte limit. GitHub's release objects are shallow.
fn skip_release_value(value: &str, depth: usize) -> Option<&str> {
    static SCALAR: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"^(?:true|false|null|-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?)",
        )
        .expect("valid JSON scalar grammar")
    });
    let closer = match value.as_bytes().first()? {
        b'"' => return Some(&value[scan_json_string_token(value, 0)?.1..]),
        b'{' => '}',
        b'[' => ']',
        _ => return Some(&value[SCALAR.find(value)?.end()..]),
    };
    let remaining = depth.checked_sub(1)?;
    let mut rest = value[1..].trim_start_matches(JSON_SPACE);
    if let Some(end) = rest.strip_prefix(closer) {
        return Some(end);
    }
    loop {
        if closer == '}' {
            rest = json_member(rest)?.1;
        }
        rest = skip_release_value(rest, remaining)?.trim_start_matches(JSON_SPACE);
        if let Some(end) = rest.strip_prefix(closer) {
            return Some(end);
        }
        rest = rest.strip_prefix(',')?.trim_start_matches(JSON_SPACE);
    }
}

fn scan_json_string_token(text: &str, start: usize) -> Option<(String, usize)> {
    let slice = text.get(start..)?;
    let mut chars = slice.char_indices();
    let (_, first) = chars.next()?;
    if first != '"' {
        return None;
    }
    let mut out = String::new();
    while let Some((rel, ch)) = chars.next() {
        if ch == '"' {
            return Some((out, start + rel + 1));
        }
        if ch == '\\' {
            let (_, escaped) = chars.next()?;
            match escaped {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'b' => out.push('\u{0008}'),
                'f' => out.push('\u{000C}'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    let first = parse_hex4(&mut chars)?;
                    if (0xD800..=0xDBFF).contains(&first) {
                        if chars.next()?.1 != '\\' || chars.next()?.1 != 'u' {
                            return None;
                        }
                        let second = parse_hex4(&mut chars)?;
                        if !(0xDC00..=0xDFFF).contains(&second) {
                            return None;
                        }
                        let scalar = 0x1_0000
                            + ((u32::from(first - 0xD800) << 10) | u32::from(second - 0xDC00));
                        out.push(char::from_u32(scalar)?);
                    } else if (0xDC00..=0xDFFF).contains(&first) {
                        return None;
                    } else {
                        out.push(char::from_u32(u32::from(first))?);
                    }
                }
                _ => return None,
            }
        } else if ch < '\u{0020}' {
            return None;
        } else {
            out.push(ch);
        }
    }
    None
}

fn parse_hex4(chars: &mut std::str::CharIndices<'_>) -> Option<u16> {
    let mut hex = [0_u8; 4];
    for slot in &mut hex {
        let (_, ch) = chars.next()?;
        if !ch.is_ascii_hexdigit() {
            return None;
        }
        *slot = ch as u8;
    }
    std::str::from_utf8(&hex)
        .ok()
        .and_then(|s| u16::from_str_radix(s, 16).ok())
}

/// Parses a single-entry `<64 hex>  <filename>` `.sha256` sidecar file and
/// requires an exact 64-character hexadecimal digest (and matching filename
/// when present), rejecting multi-line files or unexpected trailing tokens.
///
/// # Errors
///
/// Returns an error if the checksum file is malformed or names another file.
pub fn parse_sha256_sidecar(text: &str, expected_filename: &str) -> Result<String, String> {
    let mut non_empty = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let line = non_empty
        .next()
        .ok_or_else(|| "SHA-256 checksum file is empty".to_owned())?;
    if non_empty.next().is_some() {
        return Err("SHA-256 checksum file must contain a single entry".to_owned());
    }
    let mut parts = line.split_whitespace();
    let digest = parts
        .next()
        .ok_or_else(|| "SHA-256 checksum file is missing its digest".to_owned())?;
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("SHA-256 checksum file does not contain a 64-character hex digest".to_owned());
    }
    if let Some(raw_name) = parts.next() {
        let listed = raw_name.strip_prefix('*').unwrap_or(raw_name);
        if listed != expected_filename {
            return Err(format!(
                "SHA-256 checksum file targets `{}`, expected `{expected_filename}`",
                escape_terminal_text(listed)
            ));
        }
    }
    if parts.next().is_some() {
        return Err("SHA-256 checksum file contains unexpected trailing tokens".to_owned());
    }
    Ok(digest.to_ascii_lowercase())
}

/// Compares `current_version` against `latest_version` using `SemVer` 2.0.0 rules.
///
/// # Errors
///
/// Returns an error if either version string is not valid `SemVer`.
pub fn compare_versions(
    current_version: &str,
    latest_version: &str,
) -> Result<UpdateAvailability, String> {
    let current = SemVer::parse(current_version)
        .ok_or_else(|| format!("invalid running version `{current_version}`"))?;
    let latest = SemVer::parse(latest_version)
        .ok_or_else(|| format!("invalid release version `{latest_version}`"))?;
    Ok(match current.cmp(&latest) {
        Ordering::Less => UpdateAvailability::UpdateAvailable,
        Ordering::Equal => UpdateAvailability::AlreadyCurrent,
        Ordering::Greater => UpdateAvailability::AheadOfLatest,
    })
}

/// Narrow transport abstraction so release checks and verified installs are
/// fully testable offline without hitting the network.
pub trait ReleaseTransport {
    /// Fetches UTF-8 text from an official HTTPS release endpoint.
    ///
    /// # Errors
    ///
    /// Returns an error on network, TLS, size-limit, or UTF-8 failure.
    fn fetch_text(&self, url: &str, max_bytes: u64) -> Result<String, String>;

    /// Downloads an official HTTPS release archive to `destination`.
    ///
    /// # Errors
    ///
    /// Returns an error on network, TLS, size-limit, or filesystem failure.
    fn download_file(&self, url: &str, destination: &Path, max_bytes: u64) -> Result<(), String>;
}

/// Production HTTPS transport backed by the operating system's native `curl`.
#[derive(Clone, Copy, Default, Debug)]
pub struct CurlTransport;

fn resolve_system_tool(unix_name: &str, windows_name: &str) -> PathBuf {
    #[cfg(windows)]
    {
        let _ = unix_name;
        if let Some(root) = std::env::var_os("SystemRoot") {
            let candidate = PathBuf::from(root).join("System32").join(windows_name);
            if candidate.is_file() {
                return candidate;
            }
        }
        PathBuf::from(r"C:\Windows\System32").join(windows_name)
    }
    #[cfg(not(windows))]
    {
        let _ = windows_name;
        PathBuf::from(unix_name)
    }
}

fn drain_bounded_stderr(stderr: Option<std::process::ChildStderr>) -> String {
    let Some(mut stderr) = stderr else {
        return String::new();
    };
    let mut kept = Vec::new();
    let mut buf = [0_u8; 1024];
    loop {
        match stderr.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                if kept.len() < 4096 {
                    let take = read.min(4096 - kept.len());
                    kept.extend_from_slice(&buf[..take]);
                }
            }
        }
    }
    escape_terminal_text(String::from_utf8_lossy(&kept).trim())
}

struct ChildGuard(Option<std::process::Child>);

impl ChildGuard {
    fn wait(mut self) -> io::Result<std::process::ExitStatus> {
        self.0.take().map_or_else(
            || Err(io::Error::other("child process already waited")),
            |mut child| child.wait(),
        )
    }

    fn kill_and_wait(mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl CurlTransport {
    fn binary_path() -> PathBuf {
        resolve_system_tool("curl", "curl.exe")
    }

    fn base_args(max_bytes: u64, timeout_secs: &str) -> Vec<String> {
        vec![
            // `-q` must be the very first argument so `~/.curlrc` / `_curlrc` cannot weaken TLS or alter output.
            "-q".to_owned(),
            "--fail".to_owned(),
            "--silent".to_owned(),
            "--show-error".to_owned(),
            "--location".to_owned(),
            "--max-redirs".to_owned(),
            "5".to_owned(),
            "--proto".to_owned(),
            "=https".to_owned(),
            "--proto-redir".to_owned(),
            "=https".to_owned(),
            "--tlsv1.2".to_owned(),
            "--max-time".to_owned(),
            timeout_secs.to_owned(),
            "--max-filesize".to_owned(),
            max_bytes.to_string(),
            "--user-agent".to_owned(),
            "noter-updater".to_owned(),
        ]
    }
}

impl ReleaseTransport for CurlTransport {
    fn fetch_text(&self, url: &str, max_bytes: u64) -> Result<String, String> {
        let binary = Self::binary_path();
        let mut command = Command::new(&binary);
        command.args(Self::base_args(max_bytes, CHECK_TIMEOUT_SECS));
        command.args(["--header", "Accept: application/vnd.github+json", "--", url]);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|error| {
            format!(
                "Could not run `{}` to check for updates: {error}",
                escape_terminal_text(&binary.display().to_string())
            )
        })?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let guard = ChildGuard(Some(child));

        let read_result = std::thread::scope(|scope| {
            let stderr_handle = scope.spawn(move || drain_bounded_stderr(stderr));
            let mut bytes = Vec::new();
            let result = if let Some(stdout) = stdout {
                stdout
                    .take(max_bytes.saturating_add(1))
                    .read_to_end(&mut bytes)
                    .map(|_| bytes)
                    .map_err(|error| format!("Could not read update metadata: {error}"))
            } else {
                Ok(bytes)
            };
            let overflowed = result.as_ref().is_ok_and(|b| (b.len() as u64) > max_bytes);
            if result.is_err() || overflowed {
                guard.kill_and_wait();
                let _ = stderr_handle.join();
                return if overflowed {
                    Err("Update metadata exceeded the safety size limit.".to_owned())
                } else {
                    result
                };
            }
            let status = guard
                .wait()
                .map_err(|error| format!("Could not wait for update check: {error}"));
            let stderr_text = stderr_handle.join().unwrap_or_default();
            match status {
                Ok(s) if s.success() => result,
                Ok(_) => Err(if stderr_text.is_empty() {
                    "Update request failed.".to_owned()
                } else {
                    format!("Update request failed: {stderr_text}")
                }),
                Err(error) => Err(error),
            }
        });
        let bytes = read_result?;
        String::from_utf8(bytes).map_err(|_| "Update metadata was not valid UTF-8.".to_owned())
    }

    fn download_file(&self, url: &str, destination: &Path, max_bytes: u64) -> Result<(), String> {
        let mut file = File::create(destination)
            .map_err(|error| format!("Could not create download staging file: {error}"))?;
        let binary = Self::binary_path();
        let mut command = Command::new(&binary);
        command.args(Self::base_args(max_bytes, DOWNLOAD_TIMEOUT_SECS));
        command.args(["--", url]);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                drop(file);
                let _ = fs::remove_file(destination);
                return Err(format!(
                    "Could not run `{}` to download the release: {error}",
                    escape_terminal_text(&binary.display().to_string())
                ));
            }
        };
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let guard = ChildGuard(Some(child));

        let outcome = std::thread::scope(|scope| {
            let stderr_handle = scope.spawn(move || drain_bounded_stderr(stderr));
            let mut total = 0_u64;
            let mut copy_error: Option<String> = None;
            if let Some(mut stdout) = stdout {
                let mut buffer = [0_u8; 16 * 1024];
                loop {
                    match stdout.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(read) => {
                            total = total.saturating_add(read as u64);
                            if total > max_bytes {
                                copy_error = Some(
                                    "Downloaded archive size was outside safety bounds.".to_owned(),
                                );
                                break;
                            }
                            if let Err(error) = file.write_all(&buffer[..read]) {
                                copy_error =
                                    Some(format!("Could not write downloaded archive: {error}"));
                                break;
                            }
                        }
                        Err(error) => {
                            copy_error = Some(format!("Could not read release download: {error}"));
                            break;
                        }
                    }
                }
            }
            if let Some(error) = copy_error {
                guard.kill_and_wait();
                let _ = stderr_handle.join();
                return Err(error);
            }
            let status = guard
                .wait()
                .map_err(|error| format!("Could not wait for release download: {error}"))?;
            let stderr_detail = stderr_handle.join().unwrap_or_default();
            if !status.success() {
                return Err(if stderr_detail.is_empty() {
                    "Release download failed.".to_owned()
                } else {
                    format!("Release download failed: {stderr_detail}")
                });
            }
            if total == 0 || total > max_bytes {
                return Err("Downloaded archive size was outside safety bounds.".to_owned());
            }
            Ok(())
        });
        drop(file);
        if outcome.is_err() {
            let _ = fs::remove_file(destination);
        }
        outcome
    }
}

/// Runs one explicit release check using `transport`.
///
/// # Errors
///
/// Returns a concise error if the release metadata cannot be fetched or parsed.
pub fn check_for_updates_with(
    current_version: &str,
    exe_path: Option<&Path>,
    asset: Option<PlatformAsset>,
    transport: &impl ReleaseTransport,
) -> Result<UpdateCheckReport, String> {
    let json = transport.fetch_text(RELEASES_API_URL, MAX_METADATA_BYTES)?;
    let latest = parse_latest_release_json(&json)?;
    let availability = compare_versions(current_version, &latest.version)?;
    let managed_by = exe_path.and_then(detect_package_manager);
    Ok(UpdateCheckReport {
        current_version: current_version.to_owned(),
        latest,
        availability,
        managed_by,
        asset,
    })
}

/// Runs one explicit release check for the running binary over HTTPS.
///
/// # Errors
///
/// Returns a concise error on network or metadata validation failure.
pub fn check_for_updates() -> Result<UpdateCheckReport, String> {
    let exe_path = std::env::current_exe().ok();
    check_for_updates_with(
        env!("CARGO_PKG_VERSION"),
        exe_path.as_deref(),
        current_platform_asset(),
        &CurlTransport,
    )
}

/// Formats a check report into concise, human-readable lines for CLI output.
#[must_use]
pub fn format_check_report(report: &UpdateCheckReport) -> String {
    let mut lines = vec![
        format!("Running version: {}", report.current_version),
        format!(
            "Latest release:  {} ({})",
            report.latest.version, report.latest.tag
        ),
        format!("Release notes:   {}", report.latest.release_notes_url),
    ];
    match report.availability {
        UpdateAvailability::AlreadyCurrent => {
            lines.push("Status:          Already up to date.".to_owned());
        }
        UpdateAvailability::AheadOfLatest => {
            lines.push(
                "Status:          Running version is newer than the latest release.".to_owned(),
            );
        }
        UpdateAvailability::UpdateAvailable => {
            lines.push("Status:          Update available.".to_owned());
            if let Some(manager) = report.managed_by {
                lines.push(manager.guidance().to_owned());
            } else if report.asset.is_some() {
                lines.push(
                    "Run `noter update --install` to download, verify, and install.".to_owned(),
                );
            } else {
                lines.push(
                    "No prebuilt binary archive is published for this platform; install from source."
                        .to_owned(),
                );
            }
        }
    }
    lines.join("\n")
}

/// Downloads, SHA-256-verifies, extracts, version-checks, and installs the
/// release described by `report` onto `target_exe`.
///
/// Verification precedes replacement. A failed Windows rollback reports the
/// backup location so the previous binary can be recovered.
///
/// # Errors
///
/// Returns a concise error when managed by a package manager, checksum
/// verification fails, extraction fails, version check fails, or replacement
/// fails.
pub fn install_verified_update_with(
    report: &UpdateCheckReport,
    target_exe: &Path,
    transport: &impl ReleaseTransport,
    extract: impl FnOnce(&Path, &Path, PlatformAsset) -> Result<PathBuf, String>,
    verify_binary_version: impl FnOnce(&Path, &str) -> Result<(), String>,
) -> Result<String, String> {
    if let Some(manager) = report.managed_by {
        return Err(manager.guidance().to_owned());
    }
    if report.availability != UpdateAvailability::UpdateAvailable {
        return Err("No newer release is available to install.".to_owned());
    }
    let asset = report.asset.ok_or_else(|| {
        "No prebuilt release archive is available for this operating system and CPU.".to_owned()
    })?;

    let parent = target_exe
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .ok_or_else(|| "Could not determine the installation directory.".to_owned())?;
    let staging = create_private_staging_dir(parent)?;
    let _cleanup = TempDirGuard(staging.clone());

    let checksum_text =
        transport.fetch_text(&report.latest.checksum_url(asset), MAX_METADATA_BYTES)?;
    let expected_sha256 = parse_sha256_sidecar(&checksum_text, asset.archive_name)?;

    let archive_path = staging.join(asset.archive_name);
    transport.download_file(
        &report.latest.archive_url(asset),
        &archive_path,
        MAX_ARCHIVE_BYTES,
    )?;

    let actual_sha256 = sha256_file(&archive_path)
        .map_err(|error| format!("Could not compute SHA-256 of downloaded archive: {error}"))?;
    if actual_sha256 != expected_sha256 {
        return Err(format!(
            "SHA-256 verification failed for {} (expected {expected_sha256}, got {actual_sha256}). Current installation was left unchanged.",
            asset.archive_name
        ));
    }

    let extract_dir = staging.join("extracted");
    fs::create_dir(&extract_dir)
        .map_err(|error| format!("Could not prepare extraction directory: {error}"))?;
    let extracted_binary = extract(&archive_path, &extract_dir, asset)?;
    verify_binary_version(&extracted_binary, &report.latest.version)?;

    replace_executable(&extracted_binary, target_exe)?;
    Ok(format!(
        "Installed Noter {} (SHA-256 verified). Restart Noter to use the updated version.",
        report.latest.version
    ))
}

/// Runs the confirmed production update install for the running executable.
///
/// # Errors
///
/// Returns a concise error if verification or replacement fails, including
/// the recovery path if Windows cannot restore the previous executable.
pub fn install_verified_update(report: &UpdateCheckReport) -> Result<String, String> {
    let raw_exe = std::env::current_exe()
        .map_err(|error| format!("Could not locate the running Noter executable: {error}"))?;
    let target_exe = fs::canonicalize(&raw_exe).unwrap_or_else(|_| raw_exe.clone());
    if let Some(manager) =
        detect_package_manager(&raw_exe).or_else(|| detect_package_manager(&target_exe))
    {
        return Err(manager.guidance().to_owned());
    }
    install_verified_update_with(
        report,
        &target_exe,
        &CurlTransport,
        extract_archive_with_tar,
        verify_extracted_binary_version,
    )
}

fn create_private_staging_dir(parent: &Path) -> Result<PathBuf, String> {
    let mut nonce = [0_u8; 8];
    getrandom::fill(&mut nonce)
        .map_err(|error| format!("Could not create update staging directory: {error}"))?;
    let mut suffix = String::with_capacity(16);
    for byte in nonce {
        use std::fmt::Write as _;
        let _ = write!(suffix, "{byte:02x}");
    }
    let dir = parent.join(format!(".noter-update-{suffix}"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&dir)
            .map_err(|error| format!("Could not create update staging directory: {error}"))?;
    }
    #[cfg(not(unix))]
    {
        fs::create_dir(&dir)
            .map_err(|error| format!("Could not create update staging directory: {error}"))?;
    }
    Ok(dir)
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn extract_archive_with_tar(
    archive: &Path,
    dest_dir: &Path,
    asset: PlatformAsset,
) -> Result<PathBuf, String> {
    let tar_bin = resolve_system_tool("tar", "tar.exe");
    let mut command = Command::new(&tar_bin);
    if asset.archive_name.ends_with(".tar.xz") {
        command.arg("-xJf");
    } else {
        command.arg("-xf");
    }
    command.arg(archive).arg("-C").arg(dest_dir);
    let output = command.output().map_err(|error| {
        format!(
            "Could not extract release archive with `{}`: {error}",
            escape_terminal_text(&tar_bin.display().to_string())
        )
    })?;
    if !output.status.success() {
        let detail = escape_terminal_text(String::from_utf8_lossy(&output.stderr).trim());
        return Err(format!("Failed to extract release archive: {detail}"));
    }
    find_extracted_binary(dest_dir, asset.binary_name, 0)
        .ok_or_else(|| format!("Release archive did not contain `{}`.", asset.binary_name))
}

fn find_extracted_binary(dir: &Path, binary_name: &str, depth: usize) -> Option<PathBuf> {
    if depth > 4 {
        return None;
    }
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_file() && path.file_name().and_then(std::ffi::OsStr::to_str) == Some(binary_name)
        {
            return Some(path);
        }
        if meta.is_dir()
            && let Some(found) = find_extracted_binary(&path, binary_name, depth + 1)
        {
            return Some(found);
        }
    }
    None
}

fn verify_extracted_binary_version(binary: &Path, expected_version: &str) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(binary, fs::Permissions::from_mode(0o755));
    }
    let output = Command::new(binary)
        .arg("--version")
        .output()
        .map_err(|error| format!("Downloaded binary could not be verified: {error}"))?;
    if !output.status.success() {
        return Err("Downloaded binary exited unsuccessfully during version check.".to_owned());
    }
    let reported = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let expected = format!("noter {expected_version}");
    if reported != expected {
        return Err(format!(
            "Downloaded binary reported `{}`, expected `{expected}`. Current installation was left unchanged.",
            escape_terminal_text(&reported)
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn move_executable_new(from: &Path, to: &Path) -> io::Result<()> {
    // The Windows adapter moves without replacement or cross-volume copying.
    // Its directory barrier is explicitly unsupported.
    let (_, parent) = noter_platform::install_new(from, to)?.into_parts();
    parent.sync().map(|_| ())
}

#[cfg(windows)]
fn replace_executable(staged_binary: &Path, target_exe: &Path) -> Result<(), String> {
    let backup = target_exe.with_extension("exe.old");
    move_executable_new(target_exe, &backup).map_err(|error| {
        let path = escape_terminal_text(&backup.display().to_string());
        format!("Could not back up the running executable. Check '{path}' before retrying. {error}")
    })?;
    if let Err(error) = move_executable_new(staged_binary, target_exe) {
        return Err(restore_after_failed_update(&backup, target_exe, &error));
    }
    // A running Windows image may remain locked until exit.
    let _ = fs::remove_file(&backup);
    Ok(())
}

#[cfg(windows)]
fn restore_after_failed_update(backup: &Path, target: &Path, error: &io::Error) -> String {
    match move_executable_new(backup, target) {
        Ok(()) => format!("Could not install update (previous version restored): {error}"),
        Err(rollback) => {
            let path = escape_terminal_text(&backup.display().to_string());
            format!(
                "Could not install update: {error}. Restore failed: {rollback}. Check the previous version at '{path}'."
            )
        }
    }
}

#[cfg(not(windows))]
fn replace_executable(staged_binary: &Path, target_exe: &Path) -> Result<(), String> {
    fs::rename(staged_binary, target_exe).map_err(|error| {
        format!("Could not replace executable (current installation unchanged): {error}")
    })
}

/// Computes lowercase hex FIPS 180-4 SHA-256 of a file without external crates.
///
/// # Errors
///
/// Returns an [`io::Error`] if the file cannot be read.
pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 16 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize_hex())
}

/// Computes lowercase hex FIPS 180-4 SHA-256 of an in-memory byte slice.
#[cfg(test)]
#[must_use]
pub fn sha256_bytes(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize_hex()
}

struct Sha256 {
    state: [u32; 8],
    buffer: [u8; 64],
    buffer_len: usize,
    total_bytes: u64,
}

impl Sha256 {
    const INITIAL_STATE: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];

    const fn new() -> Self {
        Self {
            state: Self::INITIAL_STATE,
            buffer: [0; 64],
            buffer_len: 0,
            total_bytes: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_bytes = self.total_bytes.saturating_add(data.len() as u64);
        if self.buffer_len > 0 {
            let take = (64 - self.buffer_len).min(data.len());
            self.buffer[self.buffer_len..self.buffer_len + take].copy_from_slice(&data[..take]);
            self.buffer_len += take;
            data = &data[take..];
            if self.buffer_len == 64 {
                let block = self.buffer;
                self.compress(&block);
                self.buffer_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0_u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buffer[..data.len()].copy_from_slice(data);
            self.buffer_len = data.len();
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut schedule = [0_u32; 64];
        for (index, &chunk) in block.as_chunks::<4>().0.iter().enumerate() {
            schedule[index] = u32::from_be_bytes(chunk);
        }
        for idx in 16..64 {
            let sig0 = schedule[idx - 15].rotate_right(7)
                ^ schedule[idx - 15].rotate_right(18)
                ^ (schedule[idx - 15] >> 3);
            let sig1 = schedule[idx - 2].rotate_right(17)
                ^ schedule[idx - 2].rotate_right(19)
                ^ (schedule[idx - 2] >> 10);
            schedule[idx] = schedule[idx - 16]
                .wrapping_add(sig0)
                .wrapping_add(schedule[idx - 7])
                .wrapping_add(sig1);
        }
        let [
            mut s0,
            mut s1,
            mut s2,
            mut s3,
            mut s4,
            mut s5,
            mut s6,
            mut s7,
        ] = self.state;
        for (&word, &round_const) in schedule.iter().zip(Self::K.iter()) {
            let sum1 = s4.rotate_right(6) ^ s4.rotate_right(11) ^ s4.rotate_right(25);
            let choice = (s4 & s5) ^ ((!s4) & s6);
            let temp1 = s7
                .wrapping_add(sum1)
                .wrapping_add(choice)
                .wrapping_add(round_const)
                .wrapping_add(word);
            let sum0 = s0.rotate_right(2) ^ s0.rotate_right(13) ^ s0.rotate_right(22);
            let majority = (s0 & s1) ^ (s0 & s2) ^ (s1 & s2);
            let temp2 = sum0.wrapping_add(majority);

            s7 = s6;
            s6 = s5;
            s5 = s4;
            s4 = s3.wrapping_add(temp1);
            s3 = s2;
            s2 = s1;
            s1 = s0;
            s0 = temp1.wrapping_add(temp2);
        }
        for (slot, delta) in self.state.iter_mut().zip([s0, s1, s2, s3, s4, s5, s6, s7]) {
            *slot = slot.wrapping_add(delta);
        }
    }

    fn finalize_hex(mut self) -> String {
        let total_bits = self.total_bytes.wrapping_mul(8);
        self.buffer[self.buffer_len] = 0x80;
        self.buffer_len += 1;
        if self.buffer_len > 56 {
            self.buffer[self.buffer_len..].fill(0);
            let block = self.buffer;
            self.compress(&block);
            self.buffer.fill(0);
        } else {
            self.buffer[self.buffer_len..56].fill(0);
        }
        self.buffer[56..64].copy_from_slice(&total_bits.to_be_bytes());
        let block = self.buffer;
        self.compress(&block);

        let mut out = String::with_capacity(64);
        for word in self.state {
            use std::fmt::Write as _;
            let _ = write!(out, "{word:08x}");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct MockTransport {
        texts: HashMap<String, String>,
        files: HashMap<String, Vec<u8>>,
    }

    impl ReleaseTransport for MockTransport {
        fn fetch_text(&self, url: &str, _max_bytes: u64) -> Result<String, String> {
            self.texts
                .get(url)
                .cloned()
                .ok_or_else(|| format!("mock 404 for {url}"))
        }

        fn download_file(
            &self,
            url: &str,
            destination: &Path,
            _max_bytes: u64,
        ) -> Result<(), String> {
            let bytes = self
                .files
                .get(url)
                .ok_or_else(|| format!("mock 404 for {url}"))?;
            fs::write(destination, bytes).map_err(|error| error.to_string())
        }
    }

    #[test]
    fn sha256_matches_nist_fips_180_4_test_vectors() {
        assert_eq!(
            sha256_bytes(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_bytes(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn semver_ordering_handles_prereleases_and_releases() {
        let versions = [
            "0.1.0-beta.2.2",
            "0.1.0-beta.2.3",
            "0.1.0-beta.10",
            "0.1.0-rc.1",
            "0.1.0",
            "0.1.1",
            "1.0.0",
        ];
        for pair in versions.windows(2) {
            assert_eq!(
                compare_versions(pair[0], pair[1]),
                Ok(UpdateAvailability::UpdateAvailable),
                "{} < {}",
                pair[0],
                pair[1]
            );
            assert_eq!(
                compare_versions(pair[1], pair[0]),
                Ok(UpdateAvailability::AheadOfLatest)
            );
            assert_eq!(
                compare_versions(pair[0], pair[0]),
                Ok(UpdateAvailability::AlreadyCurrent)
            );
        }
    }

    #[test]
    fn parses_valid_release_json_and_rejects_untrusted_tags() {
        let json = r#"[{"tag_name":"v0.1.0-beta.2.3","draft":false}]"#;
        let info = parse_latest_release_json(json).expect("valid release json");
        assert_eq!(info.tag, "v0.1.0-beta.2.3");
        assert_eq!(info.version, "0.1.0-beta.2.3");
        assert_eq!(
            info.release_notes_url,
            "https://github.com/blisspixel/noter/releases/tag/v0.1.0-beta.2.3"
        );

        assert!(parse_latest_release_json(r#"[{"tag_name":"../evil"}]"#).is_err());
        assert!(parse_latest_release_json(r#"[{"tag_name":"main"}]"#).is_err());
    }

    #[test]
    fn release_selection_requires_one_complete_unambiguous_release() {
        for json in [
            r#"[{"tag_name":"v1.0.0","draft":true}]"#,
            r#"[{"draft":null,"tag_name":"v1.0.0"}]"#,
            r#"[{},{"tag_name":"v1.0.0"}]"#,
            r#"[{"tag_name":"v1.0.0"},{"tag_name":"v2.0.0"}]"#,
            r#"[{"tag_name":"v1.0.0","tag\u005fname":"v2.0.0"}]"#,
            r#"[{"tag_name":null,"tag_name":"v2.0.0"}]"#,
            r#"[[{"tag_name":"v1.0.0"}]]"#,
            r#"[{"tag_name":"v1.0.0""#,
            r#"[{"tag_name":"v1.0.0","assets":[}]"#,
            r#"[{"tag_name":"v1.0.0"}] trailing"#,
            r#"[{"tag_name":"v1.0.0","id":}]"#,
            r#"[{"tag_name":"v1.0.0","body":"x" "draft":true}]"#,
            r#"[{"tag_name":"v1.0.0","id":45 "draft":true}]"#,
            r#"[{"tag_name":"v1.0.0","assets":[] "draft":true}]"#,
            r#"[{"tag_name":"v1.0.0","id":1"#,
            r#"[{"tag_name":"v1.0.0","assets":[[{},{}]]]"#,
            r#"[{"tag_name":"v1.0.0","body":"unfinished}]"#,
        ] {
            assert!(parse_latest_release_json(json).is_err(), "{json}");
        }
        let json = r#" [ { "assets":[{"tag_name":"v3.0.0","draft":true}],
            "id":45, "draft":false,
            "tag_name":"v1.0.0", "body":"界 closing ]} and \"tag_name\"" } ] "#;
        assert_eq!(parse_latest_release_json(json).unwrap().tag, "v1.0.0");
    }

    #[test]
    fn ignored_release_fields_require_bounded_json() {
        let envelope = |value: &str| format!(r#"[{{"tag_name":"v1.0.0","extra":{value}}}]"#);
        for invalid in [
            "[1,]",
            r#"{"x":}"#,
            r#"[{"x":1 "y":2}]"#,
            "01",
            "+3",
            "1.",
            "1e",
            "true\u{000c}",
        ] {
            assert!(
                parse_latest_release_json(&envelope(invalid)).is_err(),
                "{invalid}"
            );
        }
        let nested = |n| format!("{}null{}", "[".repeat(n), "]".repeat(n));
        assert!(parse_latest_release_json(&envelope(&nested(32))).is_ok());
        assert!(parse_latest_release_json(&envelope(&nested(33))).is_err());
        assert!(parse_latest_release_json(&envelope("[{},[],false,0,-1.2e+30]")).is_ok());
        assert!(
            parse_latest_release_json(r#"[{"tag_name":"v1.0.0","draft":false,"draft":false}]"#)
                .is_err()
        );
    }

    #[test]
    fn checksum_accepts_at_most_one_binary_marker() {
        let digest = "a".repeat(64);
        for name in ["**noter.zip", "***noter.zip", "*", "*other.zip"] {
            let text = format!("{digest} {name}\n");
            assert!(parse_sha256_sidecar(&text, "noter.zip").is_err(), "{name}");
        }
    }

    #[test]
    fn detects_managed_install_locations() {
        assert_eq!(
            detect_package_manager(Path::new("/opt/homebrew/Cellar/noter/0.1.0/bin/noter")),
            Some(PackageManager::Homebrew)
        );
        assert_eq!(
            detect_package_manager(Path::new("/usr/bin/noter")),
            Some(PackageManager::SystemManager)
        );
        assert_eq!(
            detect_package_manager(Path::new(r"C:\Program Files\Noter\bin\noter.exe")),
            Some(PackageManager::WindowsMsi)
        );
        assert_eq!(
            detect_package_manager(Path::new("/home/user/.local/bin/noter")),
            None
        );
    }

    #[test]
    fn check_and_install_cover_current_available_tampered_and_verified_paths() {
        let asset = PlatformAsset {
            target: "x86_64-unknown-linux-gnu",
            archive_name: "noter-x86_64-unknown-linux-gnu.tar.xz",
            binary_name: "noter",
        };
        let archive_bytes = b"fake-archive-payload".to_vec();
        let good_sha = sha256_bytes(&archive_bytes);
        let archive_url = "https://github.com/blisspixel/noter/releases/download/v0.1.0-beta.2.3/noter-x86_64-unknown-linux-gnu.tar.xz";
        let sha_url = format!("{archive_url}.sha256");

        let mut transport = MockTransport {
            texts: HashMap::from([
                (
                    RELEASES_API_URL.to_owned(),
                    r#"[{"tag_name":"v0.1.0-beta.2.3"}]"#.to_owned(),
                ),
                (
                    sha_url.clone(),
                    format!("{good_sha}  noter-x86_64-unknown-linux-gnu.tar.xz\n"),
                ),
            ]),
            files: HashMap::from([(archive_url.to_owned(), archive_bytes)]),
        };

        // Already current
        let current = check_for_updates_with("0.1.0-beta.2.3", None, Some(asset), &transport)
            .expect("check succeeds");
        assert_eq!(current.availability, UpdateAvailability::AlreadyCurrent);
        assert!(format_check_report(&current).contains("Already up to date."));

        // Update available
        let available = check_for_updates_with("0.1.0-beta.2.2", None, Some(asset), &transport)
            .expect("check succeeds");
        assert_eq!(available.availability, UpdateAvailability::UpdateAvailable);
        assert!(format_check_report(&available).contains("Update available."));

        // Verified install replaces target binary cleanly
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("noter");
        fs::write(&target, b"old-binary").expect("write old");
        let installed = install_verified_update_with(
            &available,
            &target,
            &transport,
            |_archive, extract_dir, asset| {
                let bin = extract_dir.join(asset.binary_name);
                fs::write(&bin, b"new-binary-0.1.0-beta.2.3").map_err(|e| e.to_string())?;
                Ok(bin)
            },
            |_bin, expected| {
                assert_eq!(expected, "0.1.0-beta.2.3");
                Ok(())
            },
        )
        .expect("verified install succeeds");
        assert!(installed.contains("SHA-256 verified"));
        assert_eq!(
            fs::read(&target).expect("read new"),
            b"new-binary-0.1.0-beta.2.3"
        );

        // Failed SHA-256 verification refuses install and leaves existing binary intact
        transport.texts.insert(
            sha_url,
            format!(
                "{}  noter-x86_64-unknown-linux-gnu.tar.xz\n",
                "0".repeat(64)
            ),
        );
        fs::write(&target, b"kept-binary").expect("write kept");
        let err = install_verified_update_with(
            &available,
            &target,
            &transport,
            |_archive, _extract_dir, _asset| unreachable!("must not extract tampered archive"),
            |_bin, _expected| unreachable!("must not run tampered binary"),
        )
        .expect_err("tampered archive must be refused");
        assert!(err.contains("SHA-256 verification failed"));
        assert_eq!(fs::read(&target).expect("read kept"), b"kept-binary");

        // Refuses install when already current or ahead of latest.
        let mut current = available;
        current.availability = UpdateAvailability::AlreadyCurrent;
        let refused = install_verified_update_with(
            &current,
            &target,
            &transport,
            |_archive, _extract_dir, _asset| unreachable!("must not extract when current"),
            |_bin, _expected| unreachable!("must not run when current"),
        )
        .expect_err("AlreadyCurrent must be refused");
        assert!(refused.contains("No newer release"));
    }

    #[test]
    #[cfg(windows)]
    fn windows_update_never_overwrites_a_backup_or_a_competing_destination() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("noter.exe");
        let backup = dir.path().join("noter.exe.old");
        let stage = dir.path().join("stage.exe");
        fs::write(&target, b"current").unwrap();
        fs::write(&backup, b"earlier").unwrap();
        fs::write(&stage, b"new").unwrap();
        let error = replace_executable(&stage, &target).unwrap_err();
        assert!(error.contains("noter.exe.old"));
        assert_eq!(fs::read(&target).unwrap(), b"current");
        assert_eq!(fs::read(&backup).unwrap(), b"earlier");
        assert_eq!(fs::read(&stage).unwrap(), b"new");

        let error = restore_after_failed_update(&backup, &target, &io::Error::other("busy"));
        assert!(error.contains("Restore failed") && error.contains("noter.exe.old"));
        assert!(!error.contains("previous version restored"));
        assert_eq!(fs::read(&target).unwrap(), b"current");
        assert_eq!(fs::read(&backup).unwrap(), b"earlier");

        fs::remove_file(&backup).unwrap();
        fs::remove_file(&stage).unwrap();
        let error = replace_executable(&stage, &target).unwrap_err();
        assert!(error.contains("previous version restored"));
        assert_eq!(fs::read(&target).unwrap(), b"current");
        assert!(!backup.exists());
    }

    #[test]
    fn updater_escapes_terminal_controls_ignores_nested_tags_and_hardens_curl_args() {
        use noter::core::terminal_text::is_terminal_unsafe;

        // Nested object `"tag_name"` must not shadow top-level release `"tag_name"`.
        let nested_json = r#"[{"author":{"tag_name":"v9.9.9"},"tag_name":"v0.2.0"}]"#;
        let parsed = parse_latest_release_json(nested_json).expect("parse top-level tag");
        assert_eq!(parsed.tag, "v0.2.0");

        // Bidi override in invalid tag is escaped in error text.
        let evil_tag_json = "[{\"tag_name\":\"bad\u{202E}tag\"}]";
        let err = parse_latest_release_json(evil_tag_json).expect_err("invalid tag");
        assert!(!err.chars().any(is_terminal_unsafe), "escaped: {err:?}");

        // ANSI escape in sidecar filename mismatch is escaped.
        let sidecar = format!("{}  evil\x1b]52;c;YQ==\x07.zip\n", "a".repeat(64));
        let err = parse_sha256_sidecar(&sidecar, "expected.zip").expect_err("mismatch");
        assert!(!err.chars().any(is_terminal_unsafe), "escaped: {err:?}");

        // Valid single-line digest-only and starred/unstarred forms succeed; multi-line or trailing tokens fail.
        let digest = "A".repeat(64);
        assert_eq!(
            parse_sha256_sidecar(&digest, "noter.zip").expect("digest only"),
            "a".repeat(64)
        );
        assert_eq!(
            parse_sha256_sidecar(&format!("\n  {digest} *noter.zip  \r\n"), "noter.zip")
                .expect("starred sidecar with blank lines"),
            "a".repeat(64)
        );
        let multi_line = format!("{digest}  noter.zip\n{}  other.zip\n", "b".repeat(64));
        assert!(
            parse_sha256_sidecar(&multi_line, "noter.zip")
                .expect_err("multi-line")
                .contains("single entry")
        );
        let extra_tokens = format!("{digest}  noter.zip extra\n");
        assert!(
            parse_sha256_sidecar(&extra_tokens, "noter.zip")
                .expect_err("trailing token")
                .contains("trailing tokens")
        );

        // Curl base args disable ~/.curlrc (`-q` first) and restrict redirects.
        let args = CurlTransport::base_args(1024, "20");
        assert_eq!(args.first().map(String::as_str), Some("-q"));
        assert!(args.windows(2).any(|w| w == ["--proto-redir", "=https"]));
        assert!(args.windows(2).any(|w| w == ["--max-redirs", "5"]));

        // Lone UTF-16 surrogates in JSON strings are rejected while valid surrogate pairs pass.
        assert!(parse_latest_release_json(r#"[{"tag_name":"\uD800v0.2.0"}]"#).is_err());
        let surrogate_body = r#"[{"body":"rocket \uD83D\uDE80","tag_name":"v0.2.1"}]"#;
        assert_eq!(
            parse_latest_release_json(surrogate_body)
                .expect("valid surrogate pair in body")
                .tag,
            "v0.2.1"
        );

        // Windows verbatim canonical paths still detect MSI installations.
        assert_eq!(
            detect_package_manager(Path::new(r"\\?\C:\Program Files\Noter\bin\noter.exe")),
            Some(PackageManager::WindowsMsi)
        );
    }

    #[cfg(unix)]
    #[test]
    fn detect_package_manager_follows_symlinks_into_homebrew_cellar() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cellar_bin = dir.path().join("Cellar/noter/0.1.0/bin");
        fs::create_dir_all(&cellar_bin).expect("create cellar dir");
        let real_bin = cellar_bin.join("noter");
        fs::write(&real_bin, b"bin").expect("write real bin");
        let link_bin = dir.path().join("noter-link");
        std::os::unix::fs::symlink(&real_bin, &link_bin).expect("create symlink");
        assert_eq!(
            detect_package_manager(&link_bin),
            Some(PackageManager::Homebrew)
        );
    }
}
