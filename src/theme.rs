use std::fmt;
use std::sync::Arc;

use eframe::egui;

use crate::desktop_session::{SessionColors, SessionMode};

/// Legacy single-theme persistence key preserved for seamless migration.
pub const THEME_STORAGE_KEY: &str = "noter.theme";
/// Persisted appearance mode (`system`, `dark`, or `light`).
pub const THEME_APPEARANCE_STORAGE_KEY: &str = "noter.theme.appearance";
/// Persisted theme choice for the dark slot.
pub const THEME_DARK_SLOT_STORAGE_KEY: &str = "noter.theme.dark_slot";
/// Persisted theme choice for the light slot.
pub const THEME_LIGHT_SLOT_STORAGE_KEY: &str = "noter.theme.light_slot";

const NOTER_PROPORTIONAL_FONT: &str = "Inter Variable";
pub const NOTER_PROPORTIONAL_FONT_BYTES: &[u8] =
    include_bytes!("../assets/fonts/InterVariable.ttf");

pub const ENHANCED_TEXT_CONTRAST: f64 = 7.0;
pub const TEXT_CONTRAST: f64 = 4.5;
pub const CONTROL_CONTRAST: f64 = 3.0;

const CRT_SCANLINE_SPACING: f32 = 4.0;
const CRT_MAX_SCANLINES: usize = 1_024;
const CRT_VIGNETTE_WIDTH: f32 = 10.0;
const CRT_SCANLINE_ALPHA: u8 = 44;
const CRT_BORDER_ALPHA: u8 = 110;
const CRT_VIGNETTE_ALPHA: u8 = 46;

/// One complete, declarative color palette for a desktop window theme.
///
/// Every built-in theme and every user-authored theme file produces this single
/// structure and passes through [`ThemePalette::validate`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ThemePalette {
    /// Primary editor document background.
    pub bg: egui::Color32,
    /// Chrome, toolbar, and status-bar panel background.
    pub surface: egui::Color32,
    /// Dialog and floating window background.
    pub window: egui::Color32,
    /// Raised control and inline-code fill.
    pub raised: egui::Color32,
    /// Active, hovered, and open control fill.
    pub active: egui::Color32,
    /// Control borders and panel dividers.
    pub outline: egui::Color32,
    /// Primary document and interface text (at least 7:1 against `bg`).
    pub text: egui::Color32,
    /// Strong emphasis and active-control text (at least 7:1 against `bg`).
    pub strong_text: egui::Color32,
    /// Secondary and muted text (at least 4.5:1 against `bg`).
    pub muted: egui::Color32,
    /// Links and primary accent highlights (at least 4.5:1 against `bg`).
    pub accent: egui::Color32,
    /// Committed-save receipt ink (at least 7:1 against `surface` and `window`).
    pub success: egui::Color32,
    /// Warning text (at least 4.5:1 against `bg` and `surface`).
    pub warning: egui::Color32,
    /// Error text (at least 4.5:1 against `bg`, `surface`, and `window`).
    pub error: egui::Color32,
    /// Informational accent ink (at least 4.5:1 against `bg`).
    pub info: egui::Color32,
    /// Text selection highlight background.
    pub selection: egui::Color32,
    /// Text drawn over `selection` and `active` controls (at least 4.5:1).
    pub selected_text: egui::Color32,
}

/// Reason a [`ThemePalette`] failed the shared contrast and opacity validator.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeValidationError {
    /// Failing palette role name.
    pub role: &'static str,
    /// Surface role checked against, or `None` for an opacity failure.
    pub against: Option<&'static str>,
    /// Measured WCAG relative-luminance contrast ratio, when applicable.
    pub ratio: Option<f64>,
    /// Required minimum contrast ratio, when applicable.
    pub minimum: Option<f64>,
}

impl fmt::Display for ThemeValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let (Some(against), Some(ratio), Some(minimum)) =
            (self.against, self.ratio, self.minimum)
        {
            write!(
                f,
                "{} on {} has {ratio:.1}:1 contrast (requires at least {minimum:.1}:1)",
                self.role, against
            )
        } else {
            write!(f, "{} must be an opaque color", self.role)
        }
    }
}

impl std::error::Error for ThemeValidationError {}

/// Every built-in color literal in `src/theme.rs` lives strictly inside these
/// four complete [`ThemePalette`] constants.
mod built_in_palettes {
    use super::ThemePalette;
    use eframe::egui::Color32;

    pub const LIGHT: ThemePalette = ThemePalette {
        bg: Color32::from_rgb(255, 255, 254),
        surface: Color32::from_rgb(246, 247, 248),
        window: Color32::from_rgb(252, 252, 251),
        raised: Color32::from_rgb(238, 240, 243),
        active: Color32::from_rgb(212, 224, 240),
        outline: Color32::from_rgb(118, 124, 134),
        text: Color32::from_rgb(31, 33, 36),
        strong_text: Color32::from_rgb(17, 19, 22),
        muted: Color32::from_rgb(95, 99, 104),
        accent: Color32::from_rgb(36, 91, 161),
        success: Color32::from_rgb(0, 90, 35),
        warning: Color32::from_rgb(138, 84, 0),
        error: Color32::from_rgb(179, 38, 30),
        info: Color32::from_rgb(28, 98, 138),
        selection: Color32::from_rgb(190, 215, 245),
        selected_text: Color32::from_rgb(22, 64, 112),
    };

    pub const DARK: ThemePalette = ThemePalette {
        bg: Color32::from_rgb(23, 25, 30),
        surface: Color32::from_rgb(30, 33, 40),
        window: Color32::from_rgb(27, 29, 35),
        raised: Color32::from_rgb(38, 42, 50),
        active: Color32::from_rgb(52, 64, 84),
        outline: Color32::from_rgb(118, 126, 140),
        text: Color32::from_rgb(230, 232, 236),
        strong_text: Color32::from_rgb(248, 250, 252),
        muted: Color32::from_rgb(160, 165, 175),
        accent: Color32::from_rgb(126, 172, 238),
        success: Color32::from_rgb(120, 200, 140),
        warning: Color32::from_rgb(235, 188, 92),
        error: Color32::from_rgb(255, 180, 171),
        info: Color32::from_rgb(125, 196, 228),
        selection: Color32::from_rgb(55, 92, 139),
        selected_text: Color32::from_rgb(235, 241, 250),
    };

    pub const GREEN_SCREEN: ThemePalette = ThemePalette {
        bg: Color32::from_rgb(3, 10, 5),
        surface: Color32::from_rgb(7, 20, 10),
        window: Color32::from_rgb(5, 16, 8),
        raised: Color32::from_rgb(12, 38, 18),
        active: Color32::from_rgb(25, 75, 34),
        outline: Color32::from_rgb(77, 190, 91),
        text: Color32::from_rgb(174, 255, 181),
        strong_text: Color32::from_rgb(255, 255, 255),
        muted: Color32::from_rgb(113, 191, 121),
        accent: Color32::from_rgb(111, 235, 158),
        success: Color32::from_rgb(174, 255, 181),
        warning: Color32::from_rgb(242, 218, 109),
        error: Color32::from_rgb(255, 135, 123),
        info: Color32::from_rgb(111, 235, 158),
        selection: Color32::from_rgb(30, 88, 40),
        selected_text: Color32::from_rgb(226, 255, 229),
    };

    pub const AMBER_SCREEN: ThemePalette = ThemePalette {
        bg: Color32::from_rgb(14, 9, 2),
        surface: Color32::from_rgb(25, 16, 5),
        window: Color32::from_rgb(21, 13, 4),
        raised: Color32::from_rgb(49, 30, 7),
        active: Color32::from_rgb(92, 57, 11),
        outline: Color32::from_rgb(215, 147, 42),
        text: Color32::from_rgb(255, 215, 137),
        strong_text: Color32::from_rgb(255, 255, 255),
        muted: Color32::from_rgb(202, 158, 82),
        accent: Color32::from_rgb(255, 225, 132),
        success: Color32::from_rgb(255, 215, 137),
        warning: Color32::from_rgb(255, 231, 135),
        error: Color32::from_rgb(255, 137, 119),
        info: Color32::from_rgb(255, 225, 132),
        selection: Color32::from_rgb(105, 65, 10),
        selected_text: Color32::from_rgb(255, 242, 199),
    };
}

impl ThemePalette {
    const fn opaque_roles(&self) -> [(&'static str, egui::Color32); 16] {
        [
            ("bg", self.bg),
            ("surface", self.surface),
            ("window", self.window),
            ("raised", self.raised),
            ("active", self.active),
            ("outline", self.outline),
            ("text", self.text),
            ("strong_text", self.strong_text),
            ("muted", self.muted),
            ("accent", self.accent),
            ("success", self.success),
            ("warning", self.warning),
            ("error", self.error),
            ("info", self.info),
            ("selection", self.selection),
            ("selected_text", self.selected_text),
        ]
    }

    const fn contrast_pairs(
        &self,
    ) -> [(
        &'static str,
        egui::Color32,
        &'static str,
        egui::Color32,
        f64,
    ); 36] {
        const AAA: f64 = ENHANCED_TEXT_CONTRAST;
        const AA: f64 = TEXT_CONTRAST;
        const UI: f64 = CONTROL_CONTRAST;
        [
            ("text", self.text, "bg", self.bg, AAA),
            ("text", self.text, "surface", self.surface, AAA),
            ("text", self.text, "window", self.window, AAA),
            ("strong_text", self.strong_text, "bg", self.bg, AAA),
            (
                "strong_text",
                self.strong_text,
                "surface",
                self.surface,
                AAA,
            ),
            ("strong_text", self.strong_text, "window", self.window, AAA),
            ("muted", self.muted, "bg", self.bg, AA),
            ("muted", self.muted, "surface", self.surface, AA),
            ("muted", self.muted, "window", self.window, AA),
            ("muted", self.muted, "raised", self.raised, AA),
            ("accent", self.accent, "bg", self.bg, AA),
            ("accent", self.accent, "surface", self.surface, AA),
            ("accent", self.accent, "window", self.window, AA),
            ("accent", self.accent, "raised", self.raised, AA),
            ("info", self.info, "bg", self.bg, AA),
            ("info", self.info, "surface", self.surface, AA),
            ("info", self.info, "window", self.window, AA),
            ("warning", self.warning, "bg", self.bg, AA),
            ("warning", self.warning, "surface", self.surface, AA),
            ("warning", self.warning, "window", self.window, AA),
            ("warning", self.warning, "raised", self.raised, AA),
            ("error", self.error, "bg", self.bg, AA),
            ("error", self.error, "surface", self.surface, AA),
            ("error", self.error, "window", self.window, AA),
            ("success", self.success, "surface", self.surface, AAA),
            ("success", self.success, "window", self.window, AAA),
            (
                "selected_text",
                self.selected_text,
                "selection",
                self.selection,
                AA,
            ),
            ("text", self.text, "selection", self.selection, AA),
            ("text", self.text, "raised", self.raised, AA),
            ("text", self.text, "active", self.active, AA),
            (
                "selected_text",
                self.selected_text,
                "active",
                self.active,
                AA,
            ),
            ("strong_text", self.strong_text, "active", self.active, AA),
            ("outline", self.outline, "bg", self.bg, UI),
            ("outline", self.outline, "surface", self.surface, UI),
            ("outline", self.outline, "window", self.window, UI),
            ("outline", self.outline, "raised", self.raised, UI),
        ]
    }

    /// Validates opacity and every WCAG contrast pair for this palette.
    ///
    /// # Errors
    ///
    /// Returns the first failing role with its measured and required contrast.
    pub fn validate(&self) -> Result<(), ThemeValidationError> {
        for (role, color) in self.opaque_roles() {
            if !color.is_opaque() {
                return Err(ThemeValidationError {
                    role,
                    against: None,
                    ratio: None,
                    minimum: None,
                });
            }
        }

        for (role, fg, against, bg, minimum) in self.contrast_pairs() {
            let ratio = contrast_ratio(fg, bg);
            if ratio < minimum {
                return Err(ThemeValidationError {
                    role,
                    against: Some(against),
                    ratio: Some(ratio),
                    minimum: Some(minimum),
                });
            }
        }
        Ok(())
    }

    /// Returns `true` when this palette's editor background is dark.
    #[must_use]
    pub fn is_dark(&self) -> bool {
        relative_luminance(self.bg) < 0.25
    }
}

/// Which light/dark theme slot a palette belongs to or occupies.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeSlot {
    /// Shown when the window is in dark appearance.
    Dark,
    /// Shown when the window is in light appearance.
    Light,
}

impl ThemeSlot {
    /// Human-readable label for menus and reports.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }

    /// Lowercase identifier for files and CLI output.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    /// Built-in fallback palette for this slot.
    pub const fn fallback_built_in(self) -> BuiltInTheme {
        match self {
            Self::Dark => BuiltInTheme::Dark,
            Self::Light => BuiltInTheme::Light,
        }
    }

    /// Corresponding egui theme bucket.
    pub const fn egui_theme(self) -> egui::Theme {
        match self {
            Self::Dark => egui::Theme::Dark,
            Self::Light => egui::Theme::Light,
        }
    }
}

/// Whether the window locks to Dark, locks to Light, or follows the desktop.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum ThemeAppearance {
    /// Follows the desktop's dark/light appearance live, swapping slots.
    System,
    /// Always uses the configured dark-slot theme (clean-config default).
    #[default]
    Dark,
    /// Always uses the configured light-slot theme.
    Light,
}

impl ThemeAppearance {
    /// All appearance choices in menu order.
    pub const ALL: [Self; 3] = [Self::System, Self::Dark, Self::Light];

    /// Display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }

    /// Persisted value.
    pub const fn storage_value(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    /// Parses a persisted appearance string.
    pub fn from_storage_value(value: &str) -> Option<Self> {
        match value {
            "system" => Some(Self::System),
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            _ => None,
        }
    }
}

/// Built-in concrete window themes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BuiltInTheme {
    /// Standard Dark palette (clean-config default).
    Dark,
    /// Standard Light palette.
    Light,
    /// Classic green-phosphor CRT palette (dark-slot specialty).
    GreenScreen,
    /// Classic amber-phosphor CRT palette (dark-slot specialty).
    AmberScreen,
}

impl BuiltInTheme {
    /// All built-in palettes in menu order.
    pub const ALL: [Self; 4] = [
        Self::Dark,
        Self::Light,
        Self::GreenScreen,
        Self::AmberScreen,
    ];

    /// Full display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::GreenScreen => "Green Screen",
            Self::AmberScreen => "Amber Screen",
        }
    }

    /// Compact toolbar label.
    pub const fn compact_label(self) -> &'static str {
        match self {
            Self::GreenScreen => "Green",
            Self::AmberScreen => "Amber",
            Self::Dark | Self::Light => self.label(),
        }
    }

    /// Stable slug / storage value.
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
            Self::GreenScreen => "green",
            Self::AmberScreen => "amber",
        }
    }

    /// Parses a built-in theme slug.
    pub fn from_slug(value: &str) -> Option<Self> {
        match value {
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            "green" => Some(Self::GreenScreen),
            "amber" => Some(Self::AmberScreen),
            _ => None,
        }
    }

    /// Primary slot this built-in belongs to.
    pub const fn default_slot(self) -> ThemeSlot {
        match self {
            Self::Light => ThemeSlot::Light,
            Self::Dark | Self::GreenScreen | Self::AmberScreen => ThemeSlot::Dark,
        }
    }

    /// Complete declarative palette for this built-in theme.
    pub const fn palette(self) -> ThemePalette {
        match self {
            Self::Light => built_in_palettes::LIGHT,
            Self::Dark => built_in_palettes::DARK,
            Self::GreenScreen => built_in_palettes::GREEN_SCREEN,
            Self::AmberScreen => built_in_palettes::AMBER_SCREEN,
        }
    }

    /// Whether this built-in uses square CRT chrome, monospace UI type, and glass overlay.
    pub const fn uses_crt_chrome(self) -> bool {
        matches!(self, Self::GreenScreen | Self::AmberScreen)
    }

    /// Optional idle screen effect owned by this theme.
    pub const fn idle_effect(self) -> Option<ThemeIdleEffect> {
        match self {
            Self::GreenScreen => Some(ThemeIdleEffect::DigitalRain),
            Self::Dark | Self::Light | Self::AmberScreen => None,
        }
    }
}

/// Theme assigned to either the dark or light slot.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ThemeChoice {
    /// One of Noter's four built-in palettes.
    BuiltIn(BuiltInTheme),
    /// Adapts to the Linux Omarchy `colors.toml` session palette.
    Omarchy,
    /// Declarative user theme loaded from `<config>/noter/themes/<slug>.toml`.
    User(String),
}

impl ThemeChoice {
    /// Encodes this choice for eframe storage.
    pub fn storage_value(&self) -> String {
        match self {
            Self::BuiltIn(built_in) => built_in.slug().to_owned(),
            Self::Omarchy => "omarchy".to_owned(),
            Self::User(slug) => format!("user:{slug}"),
        }
    }

    /// Parses a stored slot choice.
    pub fn from_storage_value(value: &str) -> Option<Self> {
        if let Some(built_in) = BuiltInTheme::from_slug(value) {
            return Some(Self::BuiltIn(built_in));
        }
        if value == "omarchy" {
            return Some(Self::Omarchy);
        }
        let slug = value.strip_prefix("user:")?;
        crate::user_themes::is_valid_theme_slug(slug).then(|| Self::User(slug.to_owned()))
    }

    /// Idle screen effect for this choice, if any.
    pub const fn idle_effect(&self) -> Option<ThemeIdleEffect> {
        match self {
            Self::BuiltIn(built_in) => built_in.idle_effect(),
            Self::Omarchy | Self::User(_) => None,
        }
    }

    /// Whether this choice uses CRT chrome and overlay.
    pub const fn uses_crt_chrome(&self) -> bool {
        match self {
            Self::BuiltIn(built_in) => built_in.uses_crt_chrome(),
            Self::Omarchy | Self::User(_) => false,
        }
    }
}

/// Complete persisted theme settings: appearance mode plus dark and light slots.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ThemePreferences {
    /// Whether to follow the desktop (`System`) or lock to `Dark` / `Light`.
    pub appearance: ThemeAppearance,
    /// Theme shown when the active appearance is dark.
    pub dark_slot: ThemeChoice,
    /// Theme shown when the active appearance is light.
    pub light_slot: ThemeChoice,
}

impl Default for ThemePreferences {
    fn default() -> Self {
        Self {
            appearance: ThemeAppearance::Dark,
            dark_slot: ThemeChoice::BuiltIn(BuiltInTheme::Dark),
            light_slot: ThemeChoice::BuiltIn(BuiltInTheme::Light),
        }
    }
}

impl ThemePreferences {
    /// Loads preferences from eframe storage, preserving legacy `noter.theme`
    /// values while defaulting a clean config to Dark.
    pub fn from_storage(storage: Option<&dyn eframe::Storage>) -> Self {
        let Some(storage) = storage else {
            return Self::default();
        };
        if let Some(appearance) = storage
            .get_string(THEME_APPEARANCE_STORAGE_KEY)
            .as_deref()
            .and_then(ThemeAppearance::from_storage_value)
        {
            let dark_slot = storage
                .get_string(THEME_DARK_SLOT_STORAGE_KEY)
                .as_deref()
                .and_then(ThemeChoice::from_storage_value)
                .unwrap_or(ThemeChoice::BuiltIn(BuiltInTheme::Dark));
            let light_slot = storage
                .get_string(THEME_LIGHT_SLOT_STORAGE_KEY)
                .as_deref()
                .and_then(ThemeChoice::from_storage_value)
                .unwrap_or(ThemeChoice::BuiltIn(BuiltInTheme::Light));
            return Self {
                appearance,
                dark_slot,
                light_slot,
            };
        }
        storage
            .get_string(THEME_STORAGE_KEY)
            .as_deref()
            .and_then(AppTheme::from_storage_value)
            .map_or_else(Self::default, AppTheme::into_preferences)
    }

    /// Persists preferences to eframe storage.
    pub fn save(&self, storage: &mut dyn eframe::Storage) {
        storage.set_string(
            THEME_APPEARANCE_STORAGE_KEY,
            self.appearance.storage_value().to_owned(),
        );
        storage.set_string(THEME_DARK_SLOT_STORAGE_KEY, self.dark_slot.storage_value());
        storage.set_string(
            THEME_LIGHT_SLOT_STORAGE_KEY,
            self.light_slot.storage_value(),
        );
        if let Some(legacy) = self.legacy_app_theme() {
            storage.set_string(THEME_STORAGE_KEY, legacy.storage_value().to_owned());
        }
    }

    /// Returns the slot currently visible for the given resolved egui theme.
    pub const fn active_slot(&self, resolved: egui::Theme) -> ThemeSlot {
        match self.appearance {
            ThemeAppearance::Dark => ThemeSlot::Dark,
            ThemeAppearance::Light => ThemeSlot::Light,
            ThemeAppearance::System => match resolved {
                egui::Theme::Dark => ThemeSlot::Dark,
                egui::Theme::Light => ThemeSlot::Light,
            },
        }
    }

    /// Returns the theme choice assigned to `slot`.
    pub const fn slot(&self, slot: ThemeSlot) -> &ThemeChoice {
        match slot {
            ThemeSlot::Dark => &self.dark_slot,
            ThemeSlot::Light => &self.light_slot,
        }
    }

    /// Mutably returns the theme choice assigned to `slot`.
    pub const fn slot_mut(&mut self, slot: ThemeSlot) -> &mut ThemeChoice {
        match slot {
            ThemeSlot::Dark => &mut self.dark_slot,
            ThemeSlot::Light => &mut self.light_slot,
        }
    }

    /// Returns the active choice for the currently resolved egui theme.
    pub const fn active_choice(&self, resolved: egui::Theme) -> &ThemeChoice {
        self.slot(self.active_slot(resolved))
    }

    /// Returns `true` if either active slot follows Omarchy `colors.toml`.
    pub fn uses_omarchy(&self) -> bool {
        match self.appearance {
            ThemeAppearance::Dark => self.dark_slot == ThemeChoice::Omarchy,
            ThemeAppearance::Light => self.light_slot == ThemeChoice::Omarchy,
            ThemeAppearance::System => {
                self.dark_slot == ThemeChoice::Omarchy || self.light_slot == ThemeChoice::Omarchy
            }
        }
    }

    /// Returns a legacy [`AppTheme`] when this configuration matches one exactly.
    pub fn legacy_app_theme(&self) -> Option<AppTheme> {
        match self.appearance {
            ThemeAppearance::System
                if self.dark_slot == ThemeChoice::BuiltIn(BuiltInTheme::Dark)
                    && self.light_slot == ThemeChoice::BuiltIn(BuiltInTheme::Light) =>
            {
                Some(AppTheme::System)
            }
            ThemeAppearance::Light
                if self.light_slot == ThemeChoice::BuiltIn(BuiltInTheme::Light) =>
            {
                Some(AppTheme::Light)
            }
            ThemeAppearance::Dark => match &self.dark_slot {
                ThemeChoice::BuiltIn(BuiltInTheme::Dark) => Some(AppTheme::Dark),
                ThemeChoice::BuiltIn(BuiltInTheme::GreenScreen) => Some(AppTheme::GreenScreen),
                ThemeChoice::BuiltIn(BuiltInTheme::AmberScreen) => Some(AppTheme::AmberScreen),
                _ => None,
            },
            _ => None,
        }
    }
}

/// A bounded, local-only idle effect associated with a built-in theme.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeIdleEffect {
    /// Deterministic green character rain with no document or network access.
    DigitalRain,
}

/// Command-line and legacy single-value startup theme selector.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum AppTheme {
    System,
    Light,
    #[default]
    Dark,
    GreenScreen,
    AmberScreen,
}

impl AppTheme {
    #[cfg(test)]
    pub const ALL: [Self; 5] = [
        Self::System,
        Self::Light,
        Self::Dark,
        Self::GreenScreen,
        Self::AmberScreen,
    ];

    #[cfg(test)]
    pub const fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::GreenScreen => "Green Screen",
            Self::AmberScreen => "Amber Screen",
        }
    }

    pub const fn storage_value(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
            Self::GreenScreen => "green",
            Self::AmberScreen => "amber",
        }
    }

    pub fn from_storage_value(value: &str) -> Option<Self> {
        match value {
            "system" => Some(Self::System),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            "green" => Some(Self::GreenScreen),
            "amber" => Some(Self::AmberScreen),
            _ => None,
        }
    }

    /// Converts this startup theme selector into slot-based [`ThemePreferences`].
    pub const fn into_preferences(self) -> ThemePreferences {
        match self {
            Self::System => ThemePreferences {
                appearance: ThemeAppearance::System,
                dark_slot: ThemeChoice::BuiltIn(BuiltInTheme::Dark),
                light_slot: ThemeChoice::BuiltIn(BuiltInTheme::Light),
            },
            Self::Light => ThemePreferences {
                appearance: ThemeAppearance::Light,
                dark_slot: ThemeChoice::BuiltIn(BuiltInTheme::Dark),
                light_slot: ThemeChoice::BuiltIn(BuiltInTheme::Light),
            },
            Self::Dark => ThemePreferences {
                appearance: ThemeAppearance::Dark,
                dark_slot: ThemeChoice::BuiltIn(BuiltInTheme::Dark),
                light_slot: ThemeChoice::BuiltIn(BuiltInTheme::Light),
            },
            Self::GreenScreen => ThemePreferences {
                appearance: ThemeAppearance::Dark,
                dark_slot: ThemeChoice::BuiltIn(BuiltInTheme::GreenScreen),
                light_slot: ThemeChoice::BuiltIn(BuiltInTheme::Light),
            },
            Self::AmberScreen => ThemePreferences {
                appearance: ThemeAppearance::Dark,
                dark_slot: ThemeChoice::BuiltIn(BuiltInTheme::AmberScreen),
                light_slot: ThemeChoice::BuiltIn(BuiltInTheme::Light),
            },
        }
    }

    /// Returns the optional idle effect owned by this theme.
    #[cfg(test)]
    pub const fn idle_effect(self) -> Option<ThemeIdleEffect> {
        match self {
            Self::GreenScreen => Some(ThemeIdleEffect::DigitalRain),
            Self::System | Self::Light | Self::Dark | Self::AmberScreen => None,
        }
    }

    pub fn apply(self, context: &egui::Context) {
        let crt = matches!(self, Self::GreenScreen | Self::AmberScreen);
        apply_ui_font_family(context, crt);
        match self {
            Self::System => {
                apply_built_in_to_slot(context, ThemeSlot::Light, BuiltInTheme::Light);
                apply_built_in_to_slot(context, ThemeSlot::Dark, BuiltInTheme::Dark);
                context.set_theme(egui::ThemePreference::System);
            }
            Self::Light => {
                apply_built_in_to_slot(context, ThemeSlot::Light, BuiltInTheme::Light);
                context.set_theme(egui::ThemePreference::Light);
            }
            Self::Dark => {
                apply_built_in_to_slot(context, ThemeSlot::Dark, BuiltInTheme::Dark);
                context.set_theme(egui::ThemePreference::Dark);
            }
            Self::GreenScreen => {
                apply_built_in_to_slot(context, ThemeSlot::Dark, BuiltInTheme::GreenScreen);
                context.set_theme(egui::ThemePreference::Dark);
            }
            Self::AmberScreen => {
                apply_built_in_to_slot(context, ThemeSlot::Dark, BuiltInTheme::AmberScreen);
                context.set_theme(egui::ThemePreference::Dark);
            }
        }
    }
}

/// Applies one validated [`ThemePalette`] to the requested egui theme bucket,
/// failing closed to `fallback_slot`'s built-in palette if validation rejects it.
pub fn apply_palette_to_slot(
    context: &egui::Context,
    slot: ThemeSlot,
    palette: ThemePalette,
    crt_chrome: bool,
) {
    context.style_mut_of(slot.egui_theme(), |style| {
        apply_validated_palette(&mut style.visuals, palette, slot, crt_chrome);
    });
}

/// Applies one built-in theme into `slot`.
pub fn apply_built_in_to_slot(context: &egui::Context, slot: ThemeSlot, built_in: BuiltInTheme) {
    apply_palette_to_slot(
        context,
        slot,
        built_in.palette(),
        built_in.uses_crt_chrome(),
    );
}

/// Updates the UI text family (Inter Variable vs Monospace for CRT themes).
pub fn apply_ui_font_family(context: &egui::Context, crt_monospace: bool) {
    let family = if crt_monospace {
        egui::FontFamily::Monospace
    } else {
        egui::FontFamily::Proportional
    };
    apply_text_family(context, &family);
}

/// Applies a validated Omarchy session palette onto `slot`.
pub fn apply_session_palette_to_slot(
    context: &egui::Context,
    slot: ThemeSlot,
    colors: &SessionColors,
) {
    apply_built_in_to_slot(context, slot, slot.fallback_built_in());
    context.style_mut_of(slot.egui_theme(), |style| {
        overlay_session_visuals(&mut style.visuals, colors);
    });
}

/// Applies a validated session palette on top of the built-in System theme.
///
/// Explicit themes replace this overlay.
pub fn apply_session_palette(context: &egui::Context, colors: &SessionColors) {
    AppTheme::System.apply(context);
    let (slot, preference) = match colors.mode() {
        SessionMode::Light => (ThemeSlot::Light, egui::ThemePreference::Light),
        SessionMode::Dark => (ThemeSlot::Dark, egui::ThemePreference::Dark),
    };
    apply_session_palette_to_slot(context, slot, colors);
    context.set_theme(preference);
}

fn overlay_session_visuals(visuals: &mut egui::Visuals, colors: &SessionColors) {
    let background = colors.background();
    let foreground = colors.foreground();
    visuals.override_text_color = Some(foreground);
    visuals.panel_fill = background;
    visuals.window_fill = background;
    visuals.extreme_bg_color = background;
    visuals.text_edit_bg_color = Some(background);
    if contrast_ratio(foreground, visuals.faint_bg_color) < TEXT_CONTRAST {
        visuals.faint_bg_color = background;
    }
    if contrast_ratio(foreground, visuals.code.bg_color) < TEXT_CONTRAST {
        visuals.code.bg_color = background;
    }
    visuals.selection.bg_fill = colors.selection();
    visuals.selection.stroke = egui::Stroke::new(1.0, colors.selection_text());
    visuals.text_cursor.stroke = egui::Stroke::new(2.0, foreground);
    if let Some(accent) = colors.accent() {
        visuals.hyperlink_color = accent;
    } else if contrast_ratio(visuals.hyperlink_color, background) < TEXT_CONTRAST {
        visuals.hyperlink_color = foreground;
    }
    if visuals
        .weak_text_color
        .is_none_or(|weak| contrast_ratio(weak, background) < TEXT_CONTRAST)
    {
        visuals.weak_text_color = Some(foreground);
    }
    if contrast_ratio(visuals.error_fg_color, background) < TEXT_CONTRAST
        || contrast_ratio(visuals.error_fg_color, visuals.panel_fill) < TEXT_CONTRAST
    {
        visuals.error_fg_color = foreground;
    }
    if contrast_ratio(visuals.warn_fg_color, background) < TEXT_CONTRAST
        || contrast_ratio(visuals.warn_fg_color, visuals.panel_fill) < TEXT_CONTRAST
    {
        visuals.warn_fg_color = foreground;
    }
    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        if contrast_ratio(foreground, widget.bg_fill) < TEXT_CONTRAST {
            widget.bg_fill = background;
            widget.weak_bg_fill = background;
            widget.fg_stroke.color = foreground;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct CrtOverlay {
    scanline: egui::Color32,
    border: egui::Color32,
    vignette: egui::Color32,
}

fn with_alpha(color: egui::Color32, alpha: u8) -> egui::Color32 {
    let [r, g, b, _] = color.to_array();
    egui::Color32::from_rgba_unmultiplied(r, g, b, alpha)
}

fn crt_overlay_for_palette(palette: ThemePalette) -> CrtOverlay {
    CrtOverlay {
        scanline: with_alpha(palette.surface, CRT_SCANLINE_ALPHA),
        border: with_alpha(palette.outline, CRT_BORDER_ALPHA),
        vignette: with_alpha(palette.bg, CRT_VIGNETTE_ALPHA),
    }
}

/// Paints a bounded, noninteractive glass-layer treatment for CRT themes.
pub fn paint_crt_overlay_for_choice(context: &egui::Context, choice: &ThemeChoice) {
    let ThemeChoice::BuiltIn(built_in) = choice else {
        return;
    };
    if !built_in.uses_crt_chrome() {
        return;
    }
    paint_crt_overlay_with(context, crt_overlay_for_palette(built_in.palette()));
}

fn paint_crt_overlay_with(context: &egui::Context, overlay: CrtOverlay) {
    let rect = context.content_rect();
    if !rect.is_finite() || rect.is_negative() {
        return;
    }
    let painter = context.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("noter-crt-glass"),
    ));
    for line in 0..CRT_MAX_SCANLINES {
        let y = rect.top() + (line as f32).mul_add(CRT_SCANLINE_SPACING, 0.5);
        if y >= rect.bottom() {
            break;
        }
        painter.line_segment(
            [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
            egui::Stroke::new(1.0, overlay.scanline),
        );
    }

    let edge = CRT_VIGNETTE_WIDTH
        .min(rect.width() / 2.0)
        .min(rect.height() / 2.0);
    painter.rect_filled(
        egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), rect.top() + edge)),
        egui::CornerRadius::ZERO,
        overlay.vignette,
    );
    painter.rect_filled(
        egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - edge), rect.max),
        egui::CornerRadius::ZERO,
        overlay.vignette,
    );
    painter.rect_filled(
        egui::Rect::from_min_max(
            egui::pos2(rect.left(), rect.top() + edge),
            egui::pos2(rect.left() + edge, rect.bottom() - edge),
        ),
        egui::CornerRadius::ZERO,
        overlay.vignette,
    );
    painter.rect_filled(
        egui::Rect::from_min_max(
            egui::pos2(rect.right() - edge, rect.top() + edge),
            egui::pos2(rect.right(), rect.bottom() - edge),
        ),
        egui::CornerRadius::ZERO,
        overlay.vignette,
    );
    painter.rect_stroke(
        rect.shrink(1.0),
        egui::CornerRadius::ZERO,
        egui::Stroke::new(1.0, overlay.border),
        egui::StrokeKind::Inside,
    );
}

pub fn configure_styles(context: &egui::Context) {
    configure_fonts(context);
    context.all_styles_mut(|style| {
        for (text_style, font_id) in &mut style.text_styles {
            if *text_style == egui::TextStyle::Body {
                font_id.size = 15.0;
            } else if *text_style == egui::TextStyle::Button {
                font_id.size = 14.0;
            } else if *text_style == egui::TextStyle::Small {
                font_id.size = 12.0;
            } else if *text_style == egui::TextStyle::Monospace {
                font_id.size = 15.0;
            } else if *text_style == egui::TextStyle::Heading {
                font_id.size = 24.0;
            }
        }
        style.spacing.item_spacing = egui::vec2(6.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.interact_size = egui::vec2(44.0, 28.0);
        configure_visual_details(&mut style.visuals);
    });

    apply_built_in_to_slot(context, ThemeSlot::Light, BuiltInTheme::Light);
    apply_built_in_to_slot(context, ThemeSlot::Dark, BuiltInTheme::Dark);
}

fn reset_visuals(visuals: &mut egui::Visuals, mut base: egui::Visuals) {
    base.text_options = visuals.text_options;
    *visuals = base;
    configure_visual_details(visuals);
}

fn configure_visual_details(visuals: &mut egui::Visuals) {
    visuals.text_options.font_hinting = true;
    visuals.text_options.subpixel_binning = true;
    visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
    visuals.widgets.inactive.corner_radius = 4.into();
    visuals.widgets.hovered.corner_radius = 4.into();
    visuals.widgets.active.corner_radius = 4.into();
    visuals.widgets.open.corner_radius = 4.into();
}

fn apply_text_family(context: &egui::Context, family: &egui::FontFamily) {
    context.all_styles_mut(|style| {
        for text_style in [
            egui::TextStyle::Body,
            egui::TextStyle::Button,
            egui::TextStyle::Small,
            egui::TextStyle::Heading,
        ] {
            if let Some(font_id) = style.text_styles.get_mut(&text_style) {
                font_id.family = family.clone();
            }
        }
    });
}

fn apply_validated_palette(
    visuals: &mut egui::Visuals,
    palette: ThemePalette,
    fallback_slot: ThemeSlot,
    crt_chrome: bool,
) {
    let (palette, crt_chrome) = if palette.validate().is_ok() {
        (palette, crt_chrome)
    } else {
        (fallback_slot.fallback_built_in().palette(), false)
    };
    let base = if palette.is_dark() {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    reset_visuals(visuals, base);

    visuals.override_text_color = Some(palette.text);
    visuals.weak_text_color = Some(palette.muted);
    visuals.panel_fill = palette.surface;
    visuals.window_fill = palette.window;
    visuals.extreme_bg_color = palette.bg;
    visuals.text_edit_bg_color = Some(palette.bg);
    visuals.faint_bg_color = palette.raised;
    visuals.code.bg_color = palette.raised;
    visuals.hyperlink_color = palette.accent;
    visuals.selection.bg_fill = palette.selection;
    visuals.selection.stroke = egui::Stroke::new(1.0, palette.selected_text);
    visuals.text_cursor.stroke =
        egui::Stroke::new(if crt_chrome { 8.0 } else { 2.0 }, palette.text);
    visuals.warn_fg_color = palette.warning;
    visuals.error_fg_color = palette.error;
    visuals.window_stroke = egui::Stroke::new(1.0, palette.outline);

    configure_widget(
        &mut visuals.widgets.noninteractive,
        palette.window,
        palette.surface,
        palette.outline,
        palette.text,
    );
    configure_widget(
        &mut visuals.widgets.inactive,
        palette.raised,
        palette.raised,
        palette.outline,
        palette.text,
    );
    configure_widget(
        &mut visuals.widgets.hovered,
        palette.active,
        palette.active,
        palette.outline,
        palette.selected_text,
    );
    configure_widget(
        &mut visuals.widgets.active,
        palette.active,
        palette.active,
        palette.selected_text,
        palette.strong_text,
    );
    configure_widget(
        &mut visuals.widgets.open,
        palette.active,
        palette.active,
        palette.outline,
        palette.selected_text,
    );
    if crt_chrome {
        visuals.window_corner_radius = egui::CornerRadius::ZERO;
        visuals.menu_corner_radius = egui::CornerRadius::ZERO;
        for widget in [
            &mut visuals.widgets.noninteractive,
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
        ] {
            widget.corner_radius = egui::CornerRadius::ZERO;
        }
    } else {
        for widget in [
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
        ] {
            widget.corner_radius = egui::CornerRadius::same(4);
        }
    }
}

/// Color for the quiet save receipt derived directly from the active palette.
pub const fn save_receipt_color_for_palette(palette: &ThemePalette) -> egui::Color32 {
    palette.success
}

/// Color for the quiet save receipt for legacy [`AppTheme`] callers.
#[cfg(test)]
pub const fn save_receipt_color(theme: AppTheme, visuals: &egui::Visuals) -> egui::Color32 {
    match theme {
        AppTheme::GreenScreen => BuiltInTheme::GreenScreen.palette().success,
        AppTheme::AmberScreen => BuiltInTheme::AmberScreen.palette().success,
        AppTheme::Light => BuiltInTheme::Light.palette().success,
        AppTheme::Dark => BuiltInTheme::Dark.palette().success,
        AppTheme::System => {
            if visuals.dark_mode {
                BuiltInTheme::Dark.palette().success
            } else {
                BuiltInTheme::Light.palette().success
            }
        }
    }
}

/// Computes the WCAG 2.x relative-luminance contrast ratio between two colors.
#[must_use]
pub fn contrast_ratio(first: egui::Color32, second: egui::Color32) -> f64 {
    let brighter = relative_luminance(first).max(relative_luminance(second));
    let darker = relative_luminance(first).min(relative_luminance(second));
    (brighter + 0.05) / (darker + 0.05)
}

/// Computes sRGB relative luminance in `[0.0, 1.0]`.
#[must_use]
pub fn relative_luminance(color: egui::Color32) -> f64 {
    let [red, green, blue, _] = color.to_array();
    [red, green, blue]
        .into_iter()
        .zip([0.2126, 0.7152, 0.0722])
        .map(|(channel, weight)| {
            let channel = f64::from(channel) / 255.0;
            let linear = if channel <= 0.04045 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            };
            linear * weight
        })
        .sum()
}

fn configure_widget(
    widget: &mut egui::style::WidgetVisuals,
    background: egui::Color32,
    weak_background: egui::Color32,
    outline: egui::Color32,
    foreground: egui::Color32,
) {
    widget.bg_fill = background;
    widget.weak_bg_fill = weak_background;
    widget.bg_stroke = egui::Stroke::new(1.0, outline);
    widget.fg_stroke = egui::Stroke::new(1.0, foreground);
}

fn configure_fonts(context: &egui::Context) {
    context.set_fonts(noter_font_definitions());
}

pub fn noter_font_definitions() -> egui::FontDefinitions {
    let mut definitions = egui::FontDefinitions::default();
    definitions.font_data.insert(
        NOTER_PROPORTIONAL_FONT.to_owned(),
        Arc::new(egui::FontData::from_static(NOTER_PROPORTIONAL_FONT_BYTES)),
    );
    definitions
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, NOTER_PROPORTIONAL_FONT.to_owned());
    definitions
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::Storage as _;

    fn rgb_to_hsv(color: egui::Color32) -> (f64, f64, f64) {
        let [r, g, b, _] = color.to_array();
        let rf = f64::from(r) / 255.0;
        let gf = f64::from(g) / 255.0;
        let bf = f64::from(b) / 255.0;
        let max = rf.max(gf).max(bf);
        let min = rf.min(gf).min(bf);
        let delta = max - min;
        let hue = if delta == 0.0 {
            0.0
        } else if (max - rf).abs() < f64::EPSILON {
            60.0 * (((gf - bf) / delta).rem_euclid(6.0))
        } else if (max - gf).abs() < f64::EPSILON {
            60.0 * (((bf - rf) / delta) + 2.0)
        } else {
            60.0 * (((rf - gf) / delta) + 4.0)
        };
        let saturation = if max == 0.0 { 0.0 } else { delta / max };
        (hue, saturation, max)
    }

    #[test]
    fn every_built_in_palette_passes_the_single_validator_and_hue_bounds() {
        for built_in in BuiltInTheme::ALL {
            let palette = built_in.palette();
            assert_eq!(
                palette.validate(),
                Ok(()),
                "built-in `{}` failed validation",
                built_in.label()
            );
            let (hue, sat, _val) = rgb_to_hsv(palette.accent);
            let is_magenta_neon = (275.0..=345.0).contains(&hue) && sat > 0.35;
            assert!(
                !is_magenta_neon,
                "built-in `{}` accent hue {hue:.1} deg (sat {sat:.2}) must not be saturated magenta/neon",
                built_in.label()
            );
            // Assert calm accent hue range: amber (~45), green (~143), or cool blue (~214-215).
            assert!(
                (30.0..=235.0).contains(&hue),
                "built-in `{}` accent hue {hue:.1} deg fell outside approved hue range",
                built_in.label()
            );
        }
    }

    #[test]
    fn clean_config_defaults_to_dark_and_preserves_legacy_system_setting() {
        #[derive(Default)]
        struct MemoryStorage(std::collections::HashMap<String, String>);
        impl eframe::Storage for MemoryStorage {
            fn get_string(&self, key: &str) -> Option<String> {
                self.0.get(key).cloned()
            }
            fn set_string(&mut self, key: &str, value: String) {
                self.0.insert(key.to_owned(), value);
            }
            fn remove_string(&mut self, key: &str) {
                self.0.remove(key);
            }
            fn flush(&mut self) {}
        }

        assert_eq!(
            ThemePreferences::default().appearance,
            ThemeAppearance::Dark
        );
        assert_eq!(
            ThemePreferences::default().dark_slot,
            ThemeChoice::BuiltIn(BuiltInTheme::Dark)
        );
        assert_eq!(
            ThemePreferences::default().light_slot,
            ThemeChoice::BuiltIn(BuiltInTheme::Light)
        );
        assert_eq!(
            ThemePreferences::from_storage(None),
            ThemePreferences::default()
        );

        // Empty storage opens in Dark.
        let empty = MemoryStorage::default();
        assert_eq!(
            ThemePreferences::from_storage(Some(&empty)),
            ThemePreferences::default()
        );

        // Existing `noter.theme = "system"` config is preserved unchanged.
        let mut legacy_system = MemoryStorage::default();
        legacy_system.set_string(THEME_STORAGE_KEY, "system".to_owned());
        let migrated = ThemePreferences::from_storage(Some(&legacy_system));
        assert_eq!(migrated.appearance, ThemeAppearance::System);
        assert_eq!(migrated.dark_slot, ThemeChoice::BuiltIn(BuiltInTheme::Dark));
        assert_eq!(
            migrated.light_slot,
            ThemeChoice::BuiltIn(BuiltInTheme::Light)
        );

        // Slot preferences round-trip cleanly including user themes and Omarchy.
        let mut slot_storage = MemoryStorage::default();
        let custom = ThemePreferences {
            appearance: ThemeAppearance::System,
            dark_slot: ThemeChoice::BuiltIn(BuiltInTheme::GreenScreen),
            light_slot: ThemeChoice::User("paper-warm".to_owned()),
        };
        custom.save(&mut slot_storage);
        assert_eq!(ThemePreferences::from_storage(Some(&slot_storage)), custom);
    }

    #[test]
    fn persisted_values_round_trip() {
        for theme in AppTheme::ALL {
            assert_eq!(
                AppTheme::from_storage_value(theme.storage_value()),
                Some(theme)
            );
        }
    }

    #[test]
    fn unknown_persisted_value_is_rejected() {
        assert_eq!(AppTheme::from_storage_value("sepia"), None);
    }

    #[test]
    fn applying_each_theme_updates_the_context_preference() {
        let context = egui::Context::default();
        configure_styles(&context);

        AppTheme::Light.apply(&context);
        assert_eq!(context.theme(), egui::Theme::Light);
        AppTheme::Dark.apply(&context);
        assert_eq!(context.theme(), egui::Theme::Dark);
        AppTheme::GreenScreen.apply(&context);
        assert_eq!(context.theme(), egui::Theme::Dark);
        AppTheme::AmberScreen.apply(&context);
        assert_eq!(context.theme(), egui::Theme::Dark);
    }

    #[test]
    fn only_green_screen_owns_the_digital_rain_idle_effect() {
        for theme in AppTheme::ALL {
            assert_eq!(
                theme.idle_effect(),
                (theme == AppTheme::GreenScreen).then_some(ThemeIdleEffect::DigitalRain)
            );
        }
    }

    #[test]
    fn specialty_palettes_keep_bright_phosphor_body_text_and_white_strong_text() {
        let context = egui::Context::default();
        configure_styles(&context);

        for theme in [AppTheme::GreenScreen, AppTheme::AmberScreen] {
            theme.apply(&context);
            let visuals = &context.style_of(egui::Theme::Dark).visuals;
            let text = visuals
                .override_text_color
                .expect("specialty themes define an exact text color");
            let weak_text = visuals
                .weak_text_color
                .expect("specialty themes define an exact weak-text color");

            assert!(contrast_ratio(text, visuals.text_edit_bg_color()) >= 7.0);
            assert!(contrast_ratio(weak_text, visuals.text_edit_bg_color()) >= 4.5);
            assert!(
                contrast_ratio(visuals.strong_text_color(), visuals.text_edit_bg_color()) >= 7.0
            );
            assert_ne!(visuals.strong_text_color(), text);
            assert_eq!(
                visuals.strong_text_color(),
                BuiltInTheme::GreenScreen.palette().strong_text
            );
            assert!(
                contrast_ratio(visuals.selection.stroke.color, visuals.selection.bg_fill) >= 4.5
            );
            assert!(
                contrast_ratio(visuals.widgets.inactive.bg_stroke.color, visuals.panel_fill) >= 3.0
            );
        }
    }

    #[test]
    fn invalid_palette_fails_closed_to_slot_built_in() {
        let mut expected_dark = egui::Visuals::dark();
        apply_validated_palette(
            &mut expected_dark,
            BuiltInTheme::Dark.palette(),
            ThemeSlot::Dark,
            false,
        );
        let mut invalid = BuiltInTheme::GreenScreen.palette();
        invalid.text = invalid.bg;
        let err = invalid
            .validate()
            .expect_err("zero-contrast text must fail validation");
        assert_eq!(err.role, "text");
        assert_eq!(err.against, Some("bg"));
        assert!(err.to_string().contains("text on bg"));
        assert!(err.to_string().contains("7.0:1"));

        for specialty in [BuiltInTheme::GreenScreen, BuiltInTheme::AmberScreen] {
            let mut visuals = egui::Visuals::dark();
            apply_validated_palette(&mut visuals, specialty.palette(), ThemeSlot::Dark, true);
            assert_ne!(visuals, expected_dark);

            apply_validated_palette(&mut visuals, invalid, ThemeSlot::Dark, true);
            assert_eq!(visuals, expected_dark);
        }
    }

    #[test]
    fn selecting_a_standard_or_system_theme_removes_specialty_palette_state() {
        let context = egui::Context::default();
        configure_styles(&context);
        let standard_dark = context.style_of(egui::Theme::Dark).visuals.clone();

        AppTheme::GreenScreen.apply(&context);
        assert_ne!(context.style_of(egui::Theme::Dark).visuals, standard_dark);

        AppTheme::Dark.apply(&context);
        assert_eq!(context.style_of(egui::Theme::Dark).visuals, standard_dark);

        AppTheme::AmberScreen.apply(&context);
        AppTheme::System.apply(&context);
        assert_eq!(context.style_of(egui::Theme::Dark).visuals, standard_dark);
    }

    #[test]
    fn configured_styles_use_readable_type_and_modern_rasterization() {
        let context = egui::Context::default();

        configure_styles(&context);

        for theme in [egui::Theme::Light, egui::Theme::Dark] {
            let style = context.style_of(theme);
            assert_eq!(
                style.text_styles[&egui::TextStyle::Body].size.to_bits(),
                15.0_f32.to_bits()
            );
            assert_eq!(
                style.text_styles[&egui::TextStyle::Button].size.to_bits(),
                14.0_f32.to_bits()
            );
            assert_eq!(
                style.text_styles[&egui::TextStyle::Monospace]
                    .size
                    .to_bits(),
                15.0_f32.to_bits()
            );
            assert!(style.visuals.text_options.font_hinting);
            assert!(style.visuals.text_options.subpixel_binning);
            assert_eq!(style.spacing.interact_size.y.to_bits(), 28.0_f32.to_bits());
        }
        assert_eq!(
            context
                .style_of(egui::Theme::Light)
                .visuals
                .text_options
                .color_transfer_function,
            egui::epaint::FontColorTransferFunction::LIGHT_MODE_DEFAULT
        );
        assert_eq!(
            context
                .style_of(egui::Theme::Dark)
                .visuals
                .text_options
                .color_transfer_function,
            egui::epaint::FontColorTransferFunction::DARK_MODE_DEFAULT
        );
    }

    #[test]
    fn bundled_proportional_font_supports_real_weight_variation() {
        let data = egui::FontData::from_static(NOTER_PROPORTIONAL_FONT_BYTES);
        let weight = data
            .variation_axes()
            .into_iter()
            .find(|axis| axis.tag.to_be_bytes() == *b"wght")
            .expect("the bundled font must expose a weight axis");

        assert!(weight.range.min <= 400.0);
        assert!(weight.range.max >= 700.0);
    }

    #[test]
    fn bundled_font_keeps_the_complete_default_fallback_chain() {
        let defaults = egui::FontDefinitions::default();
        let configured = noter_font_definitions();
        let proportional = &configured.families[&egui::FontFamily::Proportional];

        assert_eq!(
            proportional.first().map(String::as_str),
            Some(NOTER_PROPORTIONAL_FONT)
        );
        assert_eq!(
            &proportional[1..],
            defaults.families[&egui::FontFamily::Proportional].as_slice()
        );
        assert_eq!(
            configured.families[&egui::FontFamily::Monospace],
            defaults.families[&egui::FontFamily::Monospace]
        );
    }

    #[test]
    fn specialty_themes_use_terminal_type_and_square_controls_then_reset_cleanly() {
        let context = egui::Context::default();
        configure_styles(&context);

        for theme in [AppTheme::GreenScreen, AppTheme::AmberScreen] {
            theme.apply(&context);
            let style = context.style_of(egui::Theme::Dark);
            assert_eq!(
                style.text_styles[&egui::TextStyle::Body].family,
                egui::FontFamily::Monospace
            );
            assert_eq!(
                style.text_styles[&egui::TextStyle::Heading].family,
                egui::FontFamily::Monospace
            );
            assert_eq!(
                style.visuals.widgets.inactive.corner_radius,
                egui::CornerRadius::ZERO
            );
        }

        AppTheme::Dark.apply(&context);
        let restored = context.style_of(egui::Theme::Dark);
        assert_eq!(
            restored.text_styles[&egui::TextStyle::Body].family,
            egui::FontFamily::Proportional
        );
        assert_eq!(
            restored.visuals.widgets.inactive.corner_radius,
            egui::CornerRadius::same(4)
        );
    }

    #[test]
    #[allow(clippy::float_cmp)]
    fn theme_text_cursor_matches_theme_palette() {
        let context = egui::Context::default();
        configure_styles(&context);

        AppTheme::Light.apply(&context);
        let light_style = context.style_of(egui::Theme::Light);
        assert_eq!(
            light_style.visuals.text_cursor.stroke.color,
            BuiltInTheme::Light.palette().text
        );
        assert_eq!(light_style.visuals.text_cursor.stroke.width, 2.0);

        AppTheme::Dark.apply(&context);
        let dark_style = context.style_of(egui::Theme::Dark);
        assert_eq!(
            dark_style.visuals.text_cursor.stroke.color,
            BuiltInTheme::Dark.palette().text
        );
        assert_eq!(dark_style.visuals.text_cursor.stroke.width, 2.0);

        AppTheme::GreenScreen.apply(&context);
        let green_style = context.style_of(egui::Theme::Dark);
        assert_eq!(
            green_style.visuals.text_cursor.stroke.color,
            BuiltInTheme::GreenScreen.palette().text
        );
        assert_eq!(green_style.visuals.text_cursor.stroke.width, 8.0);

        AppTheme::AmberScreen.apply(&context);
        let amber_style = context.style_of(egui::Theme::Dark);
        assert_eq!(
            amber_style.visuals.text_cursor.stroke.color,
            BuiltInTheme::AmberScreen.palette().text
        );
        assert_eq!(amber_style.visuals.text_cursor.stroke.width, 8.0);
    }

    #[test]
    fn session_palette_follows_system_and_clears_for_an_explicit_theme() {
        let context = egui::Context::default();
        configure_styles(&context);
        let standard_dark = context.style_of(egui::Theme::Dark).visuals.clone();
        let standard_light = context.style_of(egui::Theme::Light).visuals.clone();
        let colors = crate::desktop_session::parse_session_palette(
            "mode = \"dark\"\nbackground = \"#121212\"\nforeground = \"#bebebe\"\nselection = \"#2a2a2a\"\naccent = \"#e68e0d\"\n",
        )
        .expect("the sample session palette is valid");

        apply_session_palette(&context, &colors);

        assert_eq!(context.theme(), egui::Theme::Dark);
        let overlaid = &context.style_of(egui::Theme::Dark).visuals;
        assert_eq!(overlaid.panel_fill, colors.background());
        assert_eq!(overlaid.override_text_color, Some(colors.foreground()));
        assert_eq!(
            overlaid.hyperlink_color,
            colors.accent().expect("accent present")
        );
        assert_eq!(context.style_of(egui::Theme::Light).visuals, standard_light);

        AppTheme::Dark.apply(&context);
        assert_eq!(context.style_of(egui::Theme::Dark).visuals, standard_dark);

        apply_session_palette(&context, &colors);
        AppTheme::GreenScreen.apply(&context);
        AppTheme::System.apply(&context);
        assert_eq!(context.style_of(egui::Theme::Dark).visuals, standard_dark);
    }

    #[test]
    fn save_receipt_color_meets_contrast_and_keeps_phosphor_text() {
        let context = egui::Context::default();
        configure_styles(&context);
        for (theme, egui_theme) in [
            (AppTheme::Light, egui::Theme::Light),
            (AppTheme::Dark, egui::Theme::Dark),
        ] {
            theme.apply(&context);
            let visuals = &context.style_of(egui_theme).visuals;
            let color = save_receipt_color(theme, visuals);
            assert!(contrast_ratio(color, visuals.panel_fill) >= ENHANCED_TEXT_CONTRAST);
            assert!(contrast_ratio(color, visuals.window_fill) >= ENHANCED_TEXT_CONTRAST);
            assert_eq!(save_receipt_color(AppTheme::System, visuals), color);
        }

        for theme in [AppTheme::GreenScreen, AppTheme::AmberScreen] {
            theme.apply(&context);
            let visuals = &context.style_of(egui::Theme::Dark).visuals;
            let color = save_receipt_color(theme, visuals);
            let phosphor = visuals
                .override_text_color
                .expect("phosphor themes set an exact text color");
            assert_eq!(color, phosphor);
            assert!(contrast_ratio(color, visuals.panel_fill) >= ENHANCED_TEXT_CONTRAST);
        }
    }

    #[test]
    fn validator_rejects_low_contrast_panel_text_on_surface() {
        let mut low_panel = built_in_palettes::DARK;
        low_panel.bg = egui::Color32::from_rgb(0x00, 0x00, 0x00);
        low_panel.surface = egui::Color32::from_rgb(0xff, 0xff, 0xff);
        low_panel.window = egui::Color32::from_rgb(0xff, 0xff, 0xff);
        low_panel.text = egui::Color32::from_rgb(0xcc, 0xcc, 0xcc);
        let err = low_panel
            .validate()
            .expect_err("1.61:1 panel text on surface must be rejected");
        assert_eq!(err.role, "text");
        assert_eq!(err.against, Some("surface"));
    }
}
