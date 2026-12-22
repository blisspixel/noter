//! Declarative, color-only user theme file loader.
//!
//! User themes live under `<config dir>/noter/themes/<slug>.toml` and pass
//! through the exact same [`crate::theme::ThemePalette::validate`] boundary as
//! Noter's built-in palettes. No scripts, shaders, assets, URLs, commands, or
//! network access are permitted.

use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use eframe::egui;
use noter::core::terminal_text::{escape_terminal_text, is_terminal_unsafe};

use crate::theme::{ThemePalette, ThemeSlot};

/// Maximum accepted size of a single user theme `.toml` file (16 KiB).
pub const MAX_USER_THEME_BYTES: usize = 16 * 1024;
/// Maximum number of `.toml` files scanned from the user themes directory.
pub const MAX_USER_THEME_FILES: usize = 64;
/// Supported declarative theme schema version.
pub const USER_THEME_SCHEMA_VERSION: u32 = 1;
/// Maximum display name length in characters.
const MAX_THEME_NAME_CHARS: usize = 64;
/// Maximum slug length in ASCII bytes.
const MAX_THEME_SLUG_LEN: usize = 64;

/// A validated user-authored theme loaded from disk.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct UserTheme {
    /// Validated filename stem (`^[a-z0-9_][a-z0-9._+-]*$`).
    pub slug: String,
    /// Human-readable display name.
    pub name: String,
    /// Preferred slot (`dark` or `light`).
    pub slot: ThemeSlot,
    /// Validated complete palette.
    pub palette: ThemePalette,
    /// Source file path on disk, when loaded from a file.
    pub path: Option<PathBuf>,
}

/// Result of scanning the user themes directory.
#[derive(Clone, Default, Debug)]
pub struct UserThemeScan {
    /// Validated user themes sorted by slug.
    pub themes: Vec<UserTheme>,
    /// One-line refusal reasons for invalid `.toml` files in the directory.
    pub errors: Vec<String>,
}

/// Validates a theme slug against `^[a-z0-9_][a-z0-9._+-]*$` without path escapes.
#[must_use]
pub fn is_valid_theme_slug(slug: &str) -> bool {
    if slug.is_empty() || slug.len() > MAX_THEME_SLUG_LEN || slug.contains("..") {
        return false;
    }
    let mut bytes = slug.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    let first_ok = first.is_ascii_lowercase() || first.is_ascii_digit() || first == b'_';
    if !first_ok {
        return false;
    }
    bytes.all(|byte| {
        byte.is_ascii_lowercase()
            || byte.is_ascii_digit()
            || matches!(byte, b'.' | b'_' | b'+' | b'-')
    })
}

/// Resolves the platform user themes directory (`<config dir>/noter/themes`).
#[must_use]
pub fn default_themes_dir() -> Option<PathBuf> {
    default_themes_dir_with(|key| std::env::var_os(key))
}

fn default_themes_dir_with(env: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let base = env("APPDATA").filter(|value| !value.is_empty())?;
        Some(PathBuf::from(base).join("noter").join("themes"))
    }
    #[cfg(target_os = "macos")]
    {
        let home = env("HOME").filter(|value| !value.is_empty())?;
        Some(
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("noter")
                .join("themes"),
        )
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = env("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
            return Some(PathBuf::from(xdg).join("noter").join("themes"));
        }
        let home = env("HOME").filter(|value| !value.is_empty())?;
        Some(
            PathBuf::from(home)
                .join(".config")
                .join("noter")
                .join("themes"),
        )
    }
}

/// Scans `dir` for `<slug>.toml` files without following symlinks or exceeding bounds.
#[must_use]
pub fn scan_user_themes(dir: &Path) -> UserThemeScan {
    let Ok(entries) = fs::read_dir(dir) else {
        return UserThemeScan::default();
    };
    let mut candidates = Vec::new();
    for entry in entries.take(1_024).flatten() {
        let path = entry.path();
        if path.extension().and_then(std::ffi::OsStr::to_str) == Some("toml") {
            candidates.push(path);
        }
    }
    candidates.sort();
    candidates.truncate(MAX_USER_THEME_FILES);

    let mut scan = UserThemeScan::default();
    for path in candidates {
        match load_user_theme_file(&path) {
            Ok(theme) => scan.themes.push(theme),
            Err(error) => scan.errors.push(error),
        }
    }
    scan
}

/// Loads and validates one `<slug>.toml` user theme file with a 16 KiB bound.
///
/// # Errors
///
/// Returns a concise one-line reason when the filename, size, schema, keys,
/// color syntax, or contrast ratios fail validation.
pub fn load_user_theme_file(path: &Path) -> Result<UserTheme, String> {
    let file_name = path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .ok_or_else(|| "theme filename must be valid UTF-8".to_owned())?;
    let slug = file_name.strip_suffix(".toml").ok_or_else(|| {
        format!(
            "theme `{}` must end in `.toml`",
            escape_terminal_text(file_name)
        )
    })?;
    if !is_valid_theme_slug(slug) {
        return Err(format!(
            "theme `{}` has an invalid slug; use lowercase letters, digits, `_`, `.`, `+`, or `-`",
            escape_terminal_text(slug)
        ));
    }

    let metadata = fs::symlink_metadata(path)
        .map_err(|error| format!("theme `{slug}` could not be read: {error}"))?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(format!("theme `{slug}` must be a regular file"));
    }
    if metadata.len() > MAX_USER_THEME_BYTES as u64 {
        return Err(format!(
            "theme `{slug}` exceeds the {MAX_USER_THEME_BYTES}-byte size limit"
        ));
    }

    let file = noter_platform::open_existing_no_follow(path)
        .map_err(|error| format!("theme `{slug}` could not be opened: {error}"))?;
    let opened_meta = file
        .metadata()
        .map_err(|error| format!("theme `{slug}` could not be inspected: {error}"))?;
    if opened_meta.file_type().is_symlink() || !opened_meta.is_file() {
        return Err(format!("theme `{slug}` must be a regular file"));
    }
    let mut bytes = Vec::with_capacity(
        usize::try_from(metadata.len())
            .unwrap_or(MAX_USER_THEME_BYTES)
            .min(MAX_USER_THEME_BYTES),
    );
    file.take((MAX_USER_THEME_BYTES as u64) + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("theme `{slug}` could not be read: {error}"))?;
    if bytes.len() > MAX_USER_THEME_BYTES {
        return Err(format!(
            "theme `{slug}` exceeds the {MAX_USER_THEME_BYTES}-byte size limit"
        ));
    }
    let text =
        String::from_utf8(bytes).map_err(|_| format!("theme `{slug}` must be valid UTF-8"))?;
    let mut theme = parse_user_theme_toml(slug, &text)?;
    theme.path = Some(path.to_path_buf());
    Ok(theme)
}

#[derive(Default)]
struct RawUserThemeFields {
    schema: Option<u32>,
    name: Option<String>,
    slot: Option<ThemeSlot>,
    bg: Option<egui::Color32>,
    surface: Option<egui::Color32>,
    window: Option<egui::Color32>,
    raised: Option<egui::Color32>,
    active: Option<egui::Color32>,
    outline: Option<egui::Color32>,
    text: Option<egui::Color32>,
    strong_text: Option<egui::Color32>,
    muted: Option<egui::Color32>,
    accent: Option<egui::Color32>,
    success: Option<egui::Color32>,
    warning: Option<egui::Color32>,
    error: Option<egui::Color32>,
    info: Option<egui::Color32>,
    selection: Option<egui::Color32>,
    selected_text: Option<egui::Color32>,
}

impl RawUserThemeFields {
    fn apply_field(&mut self, slug: &str, key: &str, value: &str) -> Result<(), String> {
        match key {
            "schema" => {
                let parsed = value.parse::<u32>().map_err(|_| {
                    format!("theme `{slug}`: `schema` must be integer {USER_THEME_SCHEMA_VERSION}")
                })?;
                if parsed != USER_THEME_SCHEMA_VERSION {
                    return Err(format!(
                        "theme `{slug}`: unsupported schema version {parsed} (expected {USER_THEME_SCHEMA_VERSION})"
                    ));
                }
                self.schema = Some(parsed);
            }
            "name" => {
                let parsed = parse_toml_string(value)
                    .ok_or_else(|| format!("theme `{slug}`: `name` must be a quoted string"))?;
                if parsed.is_empty()
                    || parsed.chars().count() > MAX_THEME_NAME_CHARS
                    || parsed.chars().any(is_terminal_unsafe)
                {
                    return Err(format!(
                        "theme `{slug}`: `name` must be 1..={MAX_THEME_NAME_CHARS} printable characters"
                    ));
                }
                self.name = Some(parsed);
            }
            "slot" => {
                let parsed = parse_toml_string(value).ok_or_else(|| {
                    format!("theme `{slug}`: `slot` must be \"dark\" or \"light\"")
                })?;
                self.slot = Some(match parsed.as_str() {
                    "dark" => ThemeSlot::Dark,
                    "light" => ThemeSlot::Light,
                    _ => {
                        return Err(format!(
                            "theme `{slug}`: `slot` must be \"dark\" or \"light\""
                        ));
                    }
                });
            }
            "bg" => self.bg = Some(parse_hex_role(slug, key, value)?),
            "surface" => self.surface = Some(parse_hex_role(slug, key, value)?),
            "window" => self.window = Some(parse_hex_role(slug, key, value)?),
            "raised" => self.raised = Some(parse_hex_role(slug, key, value)?),
            "active" => self.active = Some(parse_hex_role(slug, key, value)?),
            "outline" => self.outline = Some(parse_hex_role(slug, key, value)?),
            "text" => self.text = Some(parse_hex_role(slug, key, value)?),
            "strong_text" => self.strong_text = Some(parse_hex_role(slug, key, value)?),
            "muted" => self.muted = Some(parse_hex_role(slug, key, value)?),
            "accent" => self.accent = Some(parse_hex_role(slug, key, value)?),
            "success" => self.success = Some(parse_hex_role(slug, key, value)?),
            "warning" => self.warning = Some(parse_hex_role(slug, key, value)?),
            "error" => self.error = Some(parse_hex_role(slug, key, value)?),
            "info" => self.info = Some(parse_hex_role(slug, key, value)?),
            "selection" => self.selection = Some(parse_hex_role(slug, key, value)?),
            "selected_text" => self.selected_text = Some(parse_hex_role(slug, key, value)?),
            _ => {
                return Err(format!(
                    "theme `{slug}`: unknown key `{}`",
                    escape_terminal_text(key)
                ));
            }
        }
        Ok(())
    }

    fn into_user_theme(self, slug: &str) -> Result<UserTheme, String> {
        if self.schema.is_none() {
            return Err(format!(
                "theme `{slug}`: missing required `schema = {USER_THEME_SCHEMA_VERSION}`"
            ));
        }
        let name = self
            .name
            .ok_or_else(|| format!("theme `{slug}`: missing required `name`"))?;
        let bg = self
            .bg
            .ok_or_else(|| format!("theme `{slug}`: missing required color `bg`"))?;
        let surface = self
            .surface
            .ok_or_else(|| format!("theme `{slug}`: missing required color `surface`"))?;
        let text = self
            .text
            .ok_or_else(|| format!("theme `{slug}`: missing required color `text`"))?;
        let muted = self
            .muted
            .ok_or_else(|| format!("theme `{slug}`: missing required color `muted`"))?;
        let accent = self
            .accent
            .ok_or_else(|| format!("theme `{slug}`: missing required color `accent`"))?;
        let success = self
            .success
            .ok_or_else(|| format!("theme `{slug}`: missing required color `success`"))?;
        let warning = self
            .warning
            .ok_or_else(|| format!("theme `{slug}`: missing required color `warning`"))?;
        let error = self
            .error
            .ok_or_else(|| format!("theme `{slug}`: missing required color `error`"))?;
        let info = self
            .info
            .ok_or_else(|| format!("theme `{slug}`: missing required color `info`"))?;
        let selection = self
            .selection
            .ok_or_else(|| format!("theme `{slug}`: missing required color `selection`"))?;

        let palette = ThemePalette {
            bg,
            surface,
            window: self.window.unwrap_or(surface),
            raised: self.raised.unwrap_or(surface),
            active: self.active.unwrap_or(selection),
            outline: self.outline.unwrap_or(muted),
            text,
            strong_text: self.strong_text.unwrap_or(text),
            muted,
            accent,
            success,
            warning,
            error,
            info,
            selection,
            selected_text: self.selected_text.unwrap_or(text),
        };
        if let Err(err) = palette.validate() {
            return Err(format!("theme `{slug}`: {err}"));
        }
        let slot = self.slot.unwrap_or_else(|| {
            if palette.is_dark() {
                ThemeSlot::Dark
            } else {
                ThemeSlot::Light
            }
        });
        Ok(UserTheme {
            slug: slug.to_owned(),
            name,
            slot,
            palette,
            path: None,
        })
    }
}

/// Parses and validates declarative TOML theme text for `slug`.
///
/// # Errors
///
/// Returns a concise one-line error naming any schema, syntax, unknown-key,
/// hex-color, or WCAG contrast failure.
pub fn parse_user_theme_toml(slug: &str, text: &str) -> Result<UserTheme, String> {
    if !is_valid_theme_slug(slug) {
        return Err(format!(
            "theme `{}` has an invalid slug; use lowercase letters, digits, `_`, `.`, `+`, or `-`",
            escape_terminal_text(slug)
        ));
    }
    if text.len() > MAX_USER_THEME_BYTES {
        return Err(format!(
            "theme `{slug}` exceeds the {MAX_USER_THEME_BYTES}-byte size limit"
        ));
    }

    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut seen_keys = BTreeSet::new();
    let mut fields = RawUserThemeFields::default();

    for (index, raw_line) in text.lines().enumerate() {
        let line_no = index + 1;
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let section = line[1..line.len() - 1].trim();
            if section == "colors" {
                continue;
            }
            return Err(format!(
                "theme `{slug}` line {line_no}: unknown table `[{}]`",
                escape_terminal_text(section)
            ));
        }
        let Some((raw_key, raw_value)) = line.split_once('=') else {
            return Err(format!(
                "theme `{slug}` line {line_no}: expected `key = value`"
            ));
        };
        let key = raw_key.trim();
        let value = raw_value.trim();
        if !seen_keys.insert(key.to_owned()) {
            return Err(format!(
                "theme `{slug}`: duplicate key `{}`",
                escape_terminal_text(key)
            ));
        }
        fields.apply_field(slug, key, value)?;
    }

    fields.into_user_theme(slug)
}

fn parse_hex_role(slug: &str, key: &str, value: &str) -> Result<egui::Color32, String> {
    let quoted = parse_toml_string(value)
        .ok_or_else(|| format!("theme `{slug}`: `{key}` must be a quoted #rrggbb color"))?;
    parse_strict_hex_rgb(&quoted)
        .ok_or_else(|| format!("theme `{slug}`: `{key}` must be a strict #rrggbb hex color"))
}

/// Parses an exact 7-character `#rrggbb` color string.
#[must_use]
pub fn parse_strict_hex_rgb(value: &str) -> Option<egui::Color32> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let red = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let green = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let blue = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some(egui::Color32::from_rgb(red, green, blue))
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (index, ch) in line.char_indices() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else if ch == '"' {
            in_double = true;
        } else if ch == '\'' {
            in_single = true;
        } else if ch == '#' {
            return &line[..index];
        }
    }
    line
}

fn parse_toml_string(value: &str) -> Option<String> {
    if let Some(inner) = value
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
    {
        return (!inner.contains('\'')).then(|| inner.to_owned());
    }
    let inner = value.strip_prefix('"')?.strip_suffix('"')?;
    let mut output = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next()? {
                '"' => output.push('"'),
                '\\' => output.push('\\'),
                _ => return None,
            }
        } else if ch == '"' {
            return None;
        } else {
            output.push(ch);
        }
    }
    Some(output)
}

fn validate_themes_folder_path(dir: &Path) -> Result<(), String> {
    if dir.as_os_str().is_empty() || !dir.is_absolute() {
        return Err(format!(
            "Could not open themes folder `{}`: expected an absolute path",
            escape_terminal_text(&dir.display().to_string())
        ));
    }
    if dir.to_string_lossy().chars().any(is_terminal_unsafe) {
        return Err(format!(
            "Could not open themes folder `{}`: path contains unsafe control characters",
            escape_terminal_text(&dir.display().to_string())
        ));
    }
    Ok(())
}

#[cfg(any(windows, test))]
fn is_valid_windows_system_root(raw: &std::ffi::OsStr) -> bool {
    let Some(text) = raw.to_str() else {
        return false;
    };
    if text.is_empty()
        || text.chars().any(is_terminal_unsafe)
        || text.split(['\\', '/']).any(|segment| segment == "..")
    {
        return false;
    }
    let bytes = text.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

#[cfg(any(windows, test))]
fn windows_explorer_executable(system_root: Option<std::ffi::OsString>) -> PathBuf {
    let root = system_root
        .filter(|value| is_valid_windows_system_root(value))
        .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    root.join("explorer.exe")
}

/// Opens `dir` in the platform's file manager, creating it if needed.
///
/// # Errors
///
/// Returns a concise error if the directory path is unsafe, cannot be created
/// as an ordinary directory, or the file manager cannot be launched.
pub fn open_themes_folder(dir: &Path) -> Result<(), String> {
    validate_themes_folder_path(dir)?;
    if let Ok(meta) = fs::symlink_metadata(dir)
        && (meta.file_type().is_symlink() || !meta.file_type().is_dir())
    {
        return Err(format!(
            "Could not open themes folder `{}`: expected an ordinary directory",
            escape_terminal_text(&dir.display().to_string())
        ));
    }
    fs::create_dir_all(dir).map_err(|error| format!("Could not create themes folder: {error}"))?;
    let meta = fs::symlink_metadata(dir)
        .map_err(|error| format!("Could not inspect themes folder: {error}"))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return Err(format!(
            "Could not open themes folder `{}`: expected an ordinary directory",
            escape_terminal_text(&dir.display().to_string())
        ));
    }

    #[cfg(windows)]
    let child =
        std::process::Command::new(windows_explorer_executable(std::env::var_os("SystemRoot")))
            .arg(dir)
            .spawn();
    #[cfg(target_os = "macos")]
    let child = std::process::Command::new("/usr/bin/open").arg(dir).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let child = std::process::Command::new("xdg-open").arg(dir).spawn();

    let child = child.map_err(|error| format!("Could not open themes folder: {error}"))?;
    #[cfg(unix)]
    {
        let mut child = child;
        let _ = std::thread::Builder::new()
            .name("noter-open-themes".to_owned())
            .spawn(move || {
                let _ = child.wait();
            });
    }
    #[cfg(not(unix))]
    drop(child);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID_DARK_TOML: &str = "\
schema = 1
name = \"Midnight Slate\"
slot = \"dark\"
bg = \"#141820\"
surface = \"#1c222d\"
window = \"#181d27\"
raised = \"#242c3a\"
active = \"#30425c\"
outline = \"#78869a\"
text = \"#e8ecf2\"
strong_text = \"#ffffff\"
muted = \"#a2aebf\"
accent = \"#7fb2f0\"
success = \"#7cd493\"
warning = \"#ecc164\"
error = \"#ffb3aa\"
info = \"#7ec8e3\"
selection = \"#355a8a\"
selected_text = \"#eef4fb\"
";

    #[test]
    fn slug_validation_matches_regex_and_rejects_escapes() {
        for valid in ["slate", "paper-warm", "high_contrast.1+a", "0theme"] {
            assert!(is_valid_theme_slug(valid), "`{valid}` should be valid");
        }
        for invalid in [
            "",
            "-leading-dash",
            ".hidden",
            "UpperCase",
            "has space",
            "a..b",
            "a/b",
            "a\\b",
            &"a".repeat(65),
        ] {
            assert!(
                !is_valid_theme_slug(invalid),
                "`{invalid}` must be rejected"
            );
        }
    }

    #[test]
    fn parses_valid_user_theme_and_supports_minimal_family_roles() {
        let full = parse_user_theme_toml("midnight-slate", VALID_DARK_TOML)
            .expect("valid full theme should parse");
        assert_eq!(full.slug, "midnight-slate");
        assert_eq!(full.name, "Midnight Slate");
        assert_eq!(full.slot, ThemeSlot::Dark);
        assert_eq!(full.palette.validate(), Ok(()));

        let minimal = "\
schema = 1
name = \"Minimal Dark\"
[colors]
bg = \"#101216\"
surface = \"#161920\"
text = \"#eceff4\"
muted = \"#a4adb9\"
accent = \"#7eb0ee\"
success = \"#78d290\"
warning = \"#e9be60\"
error = \"#ffb2a8\"
info = \"#7dc4e0\"
selection = \"#2a4a72\"
";
        let parsed = parse_user_theme_toml("minimal-dark", minimal)
            .expect("minimal family roles should derive valid defaults");
        assert_eq!(parsed.slot, ThemeSlot::Dark);
        assert_eq!(parsed.palette.validate(), Ok(()));
    }

    #[test]
    fn rejects_non_hex_unknown_keys_oversized_and_low_contrast_themes() {
        // Non-hex value
        let non_hex = VALID_DARK_TOML.replace("#141820", "rgb(20, 24, 32)");
        let err = parse_user_theme_toml("bad-hex", &non_hex).expect_err("non-hex must fail");
        assert!(err.contains("bg"));
        assert!(err.contains("#rrggbb"));

        // Short hex or alpha hex
        let alpha_hex = VALID_DARK_TOML.replace("#141820", "#141820ff");
        assert!(parse_user_theme_toml("alpha-hex", &alpha_hex).is_err());

        // Unknown key (e.g., URL or script)
        let unknown = format!("{VALID_DARK_TOML}script = \"evil.sh\"\n");
        let err =
            parse_user_theme_toml("unknown-key", &unknown).expect_err("unknown key must fail");
        assert!(err.contains("unknown key `script`"));

        // Unsupported schema version
        let bad_schema = VALID_DARK_TOML.replace("schema = 1", "schema = 2");
        assert!(parse_user_theme_toml("v2", &bad_schema).is_err());

        // Low-contrast body text (~3:1) fails with one line naming the role and ratio.
        let low_contrast = VALID_DARK_TOML.replace("text = \"#e8ecf2\"", "text = \"#5d6574\"");
        let err = parse_user_theme_toml("low-contrast", &low_contrast)
            .expect_err("3:1 body text must fail");
        assert_eq!(err.lines().count(), 1);
        assert!(err.contains("text on bg"));
        assert!(err.contains("7.0:1"));

        // Oversized (> 16 KiB) file is refused.
        let dir = tempfile::tempdir().expect("tempdir");
        let huge_path = dir.path().join("huge.toml");
        let huge = format!("{VALID_DARK_TOML}# {}\n", "x".repeat(MAX_USER_THEME_BYTES));
        fs::write(&huge_path, huge).expect("write huge theme");
        let err = load_user_theme_file(&huge_path).expect_err("over-16KB theme must fail");
        assert!(err.contains("size limit"));
    }

    #[test]
    fn scans_themes_folder_live_and_reports_invalid_files_without_hiding_valid_ones() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("midnight-slate.toml"), VALID_DARK_TOML).expect("write valid");
        fs::write(
            dir.path().join("broken.toml"),
            "schema = 1\nname = \"Broken\"\nurl = \"https://example.com\"\n",
        )
        .expect("write invalid");
        fs::write(dir.path().join("README.txt"), "ignored").expect("write non-toml");

        let scan = scan_user_themes(dir.path());
        assert_eq!(scan.themes.len(), 1);
        assert_eq!(scan.themes[0].slug, "midnight-slate");
        assert_eq!(scan.errors.len(), 1);
        assert!(scan.errors[0].contains("unknown key `url`"));
    }

    #[test]
    fn user_theme_errors_escape_terminal_controls_and_parser_accepts_utf8_bom() {
        let with_bom = format!("\u{FEFF}{VALID_DARK_TOML}");
        let parsed = parse_user_theme_toml("bom-theme", &with_bom).expect("BOM must be accepted");
        assert_eq!(parsed.slug, "bom-theme");

        let bad_table = format!("{VALID_DARK_TOML}[\x1b]52;c;YQ==\x07]\n");
        let err = parse_user_theme_toml("evil", &bad_table).expect_err("bad table");
        assert!(!err.chars().any(is_terminal_unsafe), "escaped: {err:?}");

        let bad_key = format!("{VALID_DARK_TOML}k\u{202E}x = \"1\"\n");
        let err = parse_user_theme_toml("evil", &bad_key).expect_err("bad key");
        assert!(!err.chars().any(is_terminal_unsafe), "escaped: {err:?}");

        let bad_slug_err =
            parse_user_theme_toml("bad\x1bslug", VALID_DARK_TOML).expect_err("bad slug");
        assert!(
            !bad_slug_err.chars().any(is_terminal_unsafe),
            "escaped: {bad_slug_err:?}"
        );
    }

    #[test]
    fn open_themes_folder_validates_paths_and_resolves_pinned_explorer() {
        let empty_err = validate_themes_folder_path(Path::new("")).expect_err("empty path");
        assert!(empty_err.contains("absolute path"));

        let rel_err =
            validate_themes_folder_path(Path::new("relative/themes")).expect_err("relative path");
        assert!(rel_err.contains("absolute path"));

        let dir = tempfile::tempdir().expect("tempdir");
        let unsafe_path = dir.path().join("bad\x1bdir");
        let unsafe_err = validate_themes_folder_path(&unsafe_path).expect_err("control chars");
        assert!(!unsafe_err.chars().any(is_terminal_unsafe));
        assert!(unsafe_err.contains("unsafe control characters"));

        assert!(validate_themes_folder_path(dir.path()).is_ok());

        let file_path = dir.path().join("not-a-dir.txt");
        fs::write(&file_path, b"x").expect("write file");
        let file_err = open_themes_folder(&file_path).expect_err("file is not a dir");
        assert!(file_err.contains("ordinary directory"));

        #[cfg(unix)]
        {
            let target_dir = dir.path().join("real-themes");
            fs::create_dir(&target_dir).expect("create target dir");
            let link_dir = dir.path().join("linked-themes");
            std::os::unix::fs::symlink(&target_dir, &link_dir).expect("create symlink");
            let link_err = open_themes_folder(&link_dir).expect_err("symlink dir must fail");
            assert!(link_err.contains("ordinary directory"));
        }

        assert_eq!(
            windows_explorer_executable(Some(std::ffi::OsString::from(r"D:\WinRoot"))),
            PathBuf::from(r"D:\WinRoot").join("explorer.exe")
        );
        assert_eq!(
            windows_explorer_executable(None),
            PathBuf::from(r"C:\Windows").join("explorer.exe")
        );
        assert_eq!(
            windows_explorer_executable(Some(std::ffi::OsString::new())),
            PathBuf::from(r"C:\Windows").join("explorer.exe")
        );
        for invalid_root in [
            "Windows",
            r"C:\Windows\..\Evil",
            "C:Windows",
            "D:\\Win\x1bRoot",
        ] {
            assert_eq!(
                windows_explorer_executable(Some(std::ffi::OsString::from(invalid_root))),
                PathBuf::from(r"C:\Windows").join("explorer.exe"),
                "invalid SystemRoot {invalid_root:?} must fall back"
            );
        }
    }
}
