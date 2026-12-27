use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui;
use eframe::egui::TextBuffer as _;
use noter::core::conflict::{
    ConflictCommand, ConflictDecision, ConflictEffect, ConflictState, classify_external_change,
};
use noter::core::document::{Document, PreparedSaveAs};
use noter::core::edit::{
    AppliedTransaction, EditError, EditOrigin, EditTimestamp, EditTransaction, Selection, TextRange,
};
use noter::core::file_observation::inspect_target;
use noter::core::fs_storage::{
    remove_verified_retained_siblings, retained_sibling_removal_message,
};
use noter::core::lifecycle::{
    DestructiveIntent as PendingAbandonAction, DirtyDecision, LifecycleCommand, LifecycleEffect,
    LifecycleState, SaveContinuation,
};
use noter::core::line_endings::LineEndingProfile;
use noter::core::markdown_quality::{
    CancellationFlag, DiagnosticCategory, FormatOutcome, FormatProposal, MAX_QUALITY_SOURCE_BYTES,
    MarkdownProfile, QualityAnalysis, QualityDiagnostic, QualityError, QualityRule, RuleSet,
    analyze_quality, build_diagnostic_fix_transaction, format_markdown_document,
};
use noter::core::revision::Revision;
use noter::core::save::{
    FileObservation, RetainedSaveSibling, SaveOutcome, SaveStage, TargetState,
};
#[cfg(test)]
use noter::core::save_recovery::MAX_SAVE_RECOVERY_LABEL_BYTES;
use noter::core::save_recovery::{
    MAX_SAVE_RECOVERY_DESTINATION_BYTES, MAX_SAVE_RECOVERY_MESSAGE_BYTES,
    MAX_SAVE_RECOVERY_RECORDS, bounded_destination_label, recovery_path_clipboard_text,
    write_save_recovery_message,
};
use noter::core::search::SearchDirection;
use noter::core::terminal_text::escape_terminal_text;
use noter::core::undo::{HistoryApplyOutcome, HistoryRecordOutcome, UndoHistory};
use noter::core::word_count::WordCountTracker;
use noter::error::NoterError;

use crate::bounded_text_input::{
    ImeFrameState, ProjectedTextBuffer, ProjectedTextCache, display_selection_to_source,
    focused_ime_frame_state, isolate_active_ime_commit, retain_active_ime_commit_focus,
    sanitize_projected_text_events, source_selection_to_display, take_events_after_ime_terminal,
};
use crate::crash_recovery::{
    CrashRecoverySession, RECOVERY_CLEANUP_FAILURE_MESSAGE, RECOVERY_PERSIST_FAILURE_MESSAGE,
    SaveDurabilityRisk,
};
#[cfg(test)]
use crate::crash_recovery::{
    RECOVERY_UNAVAILABLE_MESSAGE, RecoveryStoreTestExt, recovery_store_root_for_test,
};
use crate::desktop_session::{self, DESKTOP_PROBE_INTERVAL_SECS};
use crate::editor_settings::{
    EditorZoom, PointerZoomAccumulator, TextWrap, WORD_WRAP_STORAGE_KEY, ZOOM_STORAGE_KEY,
    apply_editor_zoom,
};
use crate::find_ui::{FindBar, FindBarAction, ReplaceScope};
use crate::font_fallback::FontFallback;
use crate::go_to_line_ui::{GoToLineAction, GoToLineDialog};
use crate::idle_screen::IdleScreen;
use crate::keyboard_nav::{
    KeyboardPlatform, consume_navigation_gestures, editor_event_orders_input,
    modal_event_may_complete_action, resolve_navigation_gesture,
};
use crate::markdown_ui::{MarkdownEditor, MarkdownProjectionLimit, markdown_projection_limit};
use crate::theme::{
    self, AppTheme, BuiltInTheme, ThemeAppearance, ThemeChoice, ThemePalette, ThemePreferences,
    ThemeSlot,
};
use crate::updater::{self, UpdateAvailability, UpdateCheckReport};
use crate::user_themes::{self, UserTheme};

mod appearance;
mod quality;
mod status;

#[cfg(test)]
mod measurement;

const EDITOR_ID_SALT: &str = "noter-document-editor";
const TEXT_EDITOR_ACCESSIBLE_NAME: &str = "Document text editor";
const ABOUT_SUMMARY: &str = "A focused editor for plain text and Markdown files.";
const ABOUT_MARKDOWN_STATUS: &str = "Markdown Mode provides a formatted, direct editing surface while keeping ordinary Markdown source authoritative on disk.";
const ABOUT_PRIVACY: &str = "Noter has no accounts, telemetry, or background network activity.";
const ABOUT_LINK_BEHAVIOR: &str = "The project link opens in your default browser.";
pub const UPDATE_STATUS: &str = "Noter does not check for updates in the background. Open the releases page to compare this version with published builds.";
pub const RELEASES_URL: &str = "https://github.com/blisspixel/noter/releases";
/// Names the window opened by `noter update` while its status is still shown.
const UPDATE_WINDOW_TITLE: &str = "Update status";
const UNCERTAIN_SAVE_ABANDON_GUIDANCE: &str = "Cancel this dialog and reconcile every uncertain save outcome before attempting another save. Your current text remains editable.";
const MENU_BAR_HEIGHT: f32 = 30.0;
/// Horizontal gap between top-level menu names.
///
/// Menu names are separate targets, not one run of words, so they need visible
/// air between them at every supported width.
const MENU_ITEM_SPACING: f32 = 8.0;
/// Horizontal gap between the Mode and Theme controls in the top bar.
const TOP_CONTROL_SPACING: f32 = 4.0;
pub const MENU_SHORTCUT_GAP: f32 = 14.0;
const EDITOR_TOOLBAR_HEIGHT: f32 = 40.0;
const STATUS_BAR_HEIGHT: f32 = 26.0;
const EXPANDED_TOP_CONTROLS_MIN_WIDTH: f32 = 600.0;
const EXPANDED_TOP_CONTROLS_WIDTH: f32 = 372.0;
const COMPACT_TOP_CONTROLS_WIDTH: f32 = 280.0;
const MARKDOWN_READING_TOP_PADDING: f32 = 16.0;
const MARKDOWN_READING_BOTTOM_PADDING: f32 = 48.0;
const INLINE_ZOOM_MIN_WIDTH: f32 = 180.0;
const INTERACTIVE_TEXT_MAX_BYTES: usize = 8 << 20;
const INTERACTIVE_TEXT_MAX_LABEL: &str = "8 MiB";
// Focus regain always inspects. While focused, re-check at a bounded interval
// so concurrent writers surface without thrashing large-file fingerprint work.
const EXTERNAL_INSPECT_INTERVAL_SECS: f64 = 15.0;
const EXTERNAL_CHANGE_SAVE_BLOCK_MESSAGE: &str = "Ordinary Save is paused while an external file change needs a decision. Choose Reload Disk Version, Keep Editing, or Save As first.";
const SAVE_RECOVERY_BLOCK_MESSAGE: &str = "Another save cannot start while an uncertain save outcome remains. Inspect the destination and retained recovery artifact, preserve the version you need, and explicitly reconcile the listed outcome first.";
const SAVE_RECOVERY_RESERVATION_FAILURE_MESSAGE: &str = "Save stopped before writing because Noter could not safely retain the recovery evidence required if the commit outcome became uncertain. Preserve and reconcile any listed recovery artifacts before retrying.";
const SAVE_RECOVERY_PATH_LIMIT_MESSAGE: &str = "Save stopped before writing because the selected destination path is too large to retain safely if the commit outcome becomes uncertain.";
const TEXT_INPUT_LIMIT_PREFIX: &str =
    "Input was limited to keep this document within its supported";
const MARKDOWN_INPUT_LIMIT_MESSAGE: &str = "Markdown Mode limited this input to keep the source within its 1 MiB safety budget. Text within the remaining budget was preserved.";

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum DocumentView {
    #[default]
    Text,
    Markdown,
}

impl DocumentView {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::Markdown => "Markdown",
        }
    }
}

/// One width for every Mode button, sized for the longest label.
///
/// Two segments of the same control must not change size with their text, or
/// the pair reads as a layout accident rather than one switch.
const DOCUMENT_VIEW_BUTTON_WIDTH: f32 = 96.0;

#[derive(Default, Debug, PartialEq, Eq)]
pub struct LaunchOptions {
    pub initial_path: Option<PathBuf>,
    pub theme: Option<AppTheme>,
    pub view: Option<DocumentView>,
    pub show_updates: bool,
    pub screenshot_path: Option<PathBuf>,
    pub screenshot_idle: bool,
    pub interface: InterfaceRequest,
}

/// The interface the command line asked for.
///
/// `Auto` lets the launch environment decide; the explicit variants come from
/// `--gui` and `--tui` and are never overridden.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum InterfaceRequest {
    #[default]
    Auto,
    Gui,
    Tui,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FileCommand {
    New,
    Open,
    Reload,
    Save,
    SaveAs,
    Quit,
}

impl FileCommand {
    const SHORTCUTS_IN_PRECEDENCE_ORDER: [(Self, egui::KeyboardShortcut); 4] = [
        (
            Self::SaveAs,
            egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT),
                egui::Key::S,
            ),
        ),
        (
            Self::New,
            egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::N),
        ),
        (
            Self::Open,
            egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::O),
        ),
        (
            Self::Save,
            egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::S),
        ),
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::New => "New",
            Self::Open => "Open...",
            Self::Reload => "Reload from Disk",
            Self::Save => "Save",
            Self::SaveAs => "Save As...",
            Self::Quit => "Quit",
        }
    }

    fn shortcut(self) -> Option<egui::KeyboardShortcut> {
        Self::SHORTCUTS_IN_PRECEDENCE_ORDER
            .iter()
            .find_map(|(command, shortcut)| (*command == self).then_some(*shortcut))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum EditCommand {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Find,
    FindNext,
    FindPrevious,
    Replace,
    GoToLine,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum NativeClipboardAction {
    Copy,
    Cut,
}

impl EditCommand {
    const INPUT_PRECEDENCE: [Self; 11] = [
        Self::FindPrevious,
        Self::Redo,
        Self::Undo,
        Self::Cut,
        Self::Copy,
        Self::Paste,
        Self::SelectAll,
        Self::Find,
        Self::Replace,
        Self::GoToLine,
        Self::FindNext,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::Cut => "Cut",
            Self::Copy => "Copy",
            Self::Paste => "Paste",
            Self::SelectAll => "Select All",
            Self::Find => "Find...",
            Self::FindNext => "Find Next",
            Self::FindPrevious => "Find Previous",
            Self::Replace => "Replace...",
            Self::GoToLine => "Go To Line...",
        }
    }

    const fn shortcut(self, operating_system: egui::os::OperatingSystem) -> egui::KeyboardShortcut {
        match (self, operating_system) {
            (Self::Redo, egui::os::OperatingSystem::Mac) => egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT),
                egui::Key::Z,
            ),
            (Self::Redo, _) => egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Y),
            (Self::Undo, _) => egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Z),
            (Self::Cut, _) => egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::X),
            (Self::Copy, _) => egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::C),
            (Self::Paste, _) => egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::V),
            (Self::SelectAll, _) => {
                egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::A)
            }
            (Self::Find, _) => egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::F),
            (Self::FindNext, egui::os::OperatingSystem::Mac) => {
                egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::G)
            }
            (Self::FindNext, _) => {
                egui::KeyboardShortcut::new(egui::Modifiers::NONE, egui::Key::F3)
            }
            (Self::FindPrevious, egui::os::OperatingSystem::Mac) => egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT),
                egui::Key::G,
            ),
            (Self::FindPrevious, _) => {
                egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::F3)
            }
            (Self::Replace, egui::os::OperatingSystem::Mac) => egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND.plus(egui::Modifiers::ALT),
                egui::Key::F,
            ),
            (Self::Replace, _) => {
                egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::H)
            }
            (Self::GoToLine, _) => egui::KeyboardShortcut::new(egui::Modifiers::CTRL, egui::Key::G),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ViewCommand {
    ToggleWordWrap,
    ToggleDocumentView,
    ToggleFullscreen,
    ZoomIn,
    ZoomOut,
    ResetZoom,
}

fn zoom_command_from_wheel_delta(delta: egui::Vec2) -> Option<ViewCommand> {
    if !delta.y.is_finite() || delta.y == 0.0 {
        return None;
    }
    Some(if delta.y > 0.0 {
        ViewCommand::ZoomIn
    } else {
        ViewCommand::ZoomOut
    })
}

fn shortcut_matches_event(event: &egui::Event, shortcut: egui::KeyboardShortcut) -> bool {
    matches!(
        event,
        egui::Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } if *key == shortcut.logical_key && modifiers.matches_logically(shortcut.modifiers)
    )
}

fn file_command_for_shortcut_event(event: &egui::Event) -> Option<FileCommand> {
    FileCommand::SHORTCUTS_IN_PRECEDENCE_ORDER
        .into_iter()
        .find_map(|(command, shortcut)| shortcut_matches_event(event, shortcut).then_some(command))
}

fn edit_command_for_shortcut_event(
    event: &egui::Event,
    operating_system: egui::os::OperatingSystem,
    document_shortcuts_enabled: bool,
    go_to_line_shortcut_enabled: bool,
) -> Option<EditCommand> {
    let alternate_redo = egui::KeyboardShortcut::new(
        egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT),
        egui::Key::Z,
    );
    if document_shortcuts_enabled && shortcut_matches_event(event, alternate_redo) {
        return Some(EditCommand::Redo);
    }
    EditCommand::INPUT_PRECEDENCE.into_iter().find(|candidate| {
        if !document_shortcuts_enabled
            && matches!(
                candidate,
                EditCommand::Undo
                    | EditCommand::Redo
                    | EditCommand::Cut
                    | EditCommand::Copy
                    | EditCommand::Paste
                    | EditCommand::SelectAll
            )
        {
            return false;
        }
        if !go_to_line_shortcut_enabled && *candidate == EditCommand::GoToLine {
            return false;
        }
        shortcut_matches_event(event, candidate.shortcut(operating_system))
    })
}

fn view_command_for_shortcut_event(
    event: &egui::Event,
    document_shortcuts_enabled: bool,
) -> Option<ViewCommand> {
    if document_shortcuts_enabled {
        for command in [ViewCommand::ToggleDocumentView, ViewCommand::ToggleWordWrap] {
            if shortcut_matches_event(event, command.shortcut()) {
                return Some(command);
            }
        }
    }
    for command in [
        ViewCommand::ToggleFullscreen,
        ViewCommand::ResetZoom,
        ViewCommand::ZoomIn,
        ViewCommand::ZoomOut,
    ] {
        if shortcut_matches_event(event, command.shortcut()) {
            return Some(command);
        }
    }
    shortcut_matches_event(event, egui::gui_zoom::kb_shortcuts::ZOOM_IN_SECONDARY)
        .then_some(ViewCommand::ZoomIn)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ViewCommandFocus {
    RestoreDocument,
    PreserveControl,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct ViewCommandRequest {
    command: ViewCommand,
    focus: ViewCommandFocus,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum InputShortcut {
    File(FileCommand),
    Edit(EditCommand),
    View(ViewCommandRequest),
}

fn input_shortcut_for_event(
    event: &egui::Event,
    operating_system: egui::os::OperatingSystem,
    document_shortcuts_enabled: bool,
    go_to_line_shortcut_enabled: bool,
) -> Option<InputShortcut> {
    if let Some(command) = file_command_for_shortcut_event(event) {
        return Some(InputShortcut::File(command));
    }
    if let Some(command) = edit_command_for_shortcut_event(
        event,
        operating_system,
        document_shortcuts_enabled,
        go_to_line_shortcut_enabled,
    ) {
        return Some(InputShortcut::Edit(command));
    }
    view_command_for_shortcut_event(event, document_shortcuts_enabled)
        .map(ViewCommandRequest::preserve_control)
        .map(InputShortcut::View)
}

impl ViewCommandRequest {
    const fn restore_document(command: ViewCommand) -> Self {
        Self {
            command,
            focus: ViewCommandFocus::RestoreDocument,
        }
    }

    const fn preserve_control(command: ViewCommand) -> Self {
        Self {
            command,
            focus: ViewCommandFocus::PreserveControl,
        }
    }
}

impl ViewCommand {
    const fn label(self) -> &'static str {
        match self {
            Self::ToggleWordWrap => "Word Wrap",
            Self::ToggleDocumentView => "Switch Mode",
            Self::ToggleFullscreen => "Full Screen",
            Self::ZoomIn => "Zoom In",
            Self::ZoomOut => "Zoom Out",
            Self::ResetZoom => "Reset Zoom",
        }
    }

    const fn shortcut(self) -> egui::KeyboardShortcut {
        match self {
            Self::ToggleWordWrap => egui::KeyboardShortcut::new(egui::Modifiers::ALT, egui::Key::Z),
            Self::ToggleDocumentView => egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT),
                egui::Key::M,
            ),
            Self::ToggleFullscreen => {
                egui::KeyboardShortcut::new(egui::Modifiers::NONE, egui::Key::F11)
            }
            Self::ZoomIn => egui::gui_zoom::kb_shortcuts::ZOOM_IN,
            Self::ZoomOut => egui::gui_zoom::kb_shortcuts::ZOOM_OUT,
            Self::ResetZoom => egui::gui_zoom::kb_shortcuts::ZOOM_RESET,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct MarkdownIssueCache {
    document_serial: u64,
    revision: Revision,
    rules: RuleSet,
    issue_count: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct StatusSnapshot {
    line: usize,
    column: usize,
    selected_characters: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct StatusCache {
    document_serial: u64,
    revision: Revision,
    selection: Selection,
    snapshot: StatusSnapshot,
}

#[derive(Clone, Copy, Debug)]
struct EditorFrameOutcome {
    changed: bool,
    selection: Selection,
    origin: EditOrigin,
    observed_at: EditTimestamp,
}

#[derive(Debug)]
struct TextImeComposition {
    draft: String,
    base_selection: Selection,
}

#[derive(Debug)]
struct TextProjectionCache {
    document_serial: u64,
    revision: Revision,
    ime_active: bool,
    projection: ProjectedTextCache,
}

#[derive(Debug)]
enum PendingHardLinkSave {
    Current {
        target: PathBuf,
        link_count: u64,
    },
    SaveAs {
        prepared: PreparedSaveAs,
        target: PathBuf,
        link_count: u64,
    },
}

impl PendingHardLinkSave {
    const fn link_count(&self) -> u64 {
        match self {
            Self::Current { link_count, .. } | Self::SaveAs { link_count, .. } => *link_count,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct SaveRecovery {
    destination: PathBuf,
    destination_label: String,
    message: String,
    notice_pending: bool,
}

#[derive(Debug)]
struct SaveRecoveryReservation {
    record_count: usize,
    attempt: SaveAttempt,
    destination_label: String,
    message: String,
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum SaveAttempt {
    Current(PathBuf),
    SaveAs(PathBuf),
}

impl SaveAttempt {
    fn destination(&self) -> &Path {
        match self {
            Self::Current(destination) | Self::SaveAs(destination) => destination,
        }
    }

    fn into_destination(self) -> PathBuf {
        match self {
            Self::Current(destination) | Self::SaveAs(destination) => destination,
        }
    }
}

#[derive(Default)]
enum UpdateActionState {
    #[default]
    Idle,
    Checking(std::sync::mpsc::Receiver<Result<UpdateCheckReport, String>>),
    Ready(UpdateCheckReport),
    ConfirmInstall(UpdateCheckReport),
    Installing(std::sync::mpsc::Receiver<Result<String, String>>),
    Installed(String),
    Failed(String),
}

enum UpdateUiIntent {
    TriggerCheck,
    RequestConfirm(UpdateCheckReport),
    CancelConfirm(UpdateCheckReport),
    ConfirmInstall(UpdateCheckReport),
}

fn show_update_action_body(
    ui: &mut egui::Ui,
    state: &UpdateActionState,
    document_dirty: bool,
) -> Option<UpdateUiIntent> {
    let mut intent = None;
    match state {
        UpdateActionState::Idle => {
            if ui.button("Check for updates").clicked() {
                intent = Some(UpdateUiIntent::TriggerCheck);
            }
        }
        UpdateActionState::Checking(_) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Checking GitHub releases...");
            });
        }
        UpdateActionState::Ready(report) => {
            ui.label(format!(
                "Latest release: {} ({})",
                report.latest.version, report.latest.tag
            ));
            ui.hyperlink_to("Open release notes", &report.latest.release_notes_url);
            match report.availability {
                UpdateAvailability::AlreadyCurrent => {
                    ui.label("Already up to date.");
                }
                UpdateAvailability::AheadOfLatest => {
                    ui.label("Running version is newer than the latest release.");
                }
                UpdateAvailability::UpdateAvailable => {
                    if let Some(manager) = report.managed_by {
                        ui.label(manager.guidance());
                    } else if report.asset.is_none() {
                        ui.label("No prebuilt binary archive is published for this platform.");
                    } else if document_dirty {
                        ui.label("Save or discard unsaved changes before installing an update.");
                    } else if ui
                        .button(format!("Install {}...", report.latest.tag))
                        .clicked()
                    {
                        intent = Some(UpdateUiIntent::RequestConfirm(report.clone()));
                    }
                }
            }
            if ui.button("Check again").clicked() {
                intent = Some(UpdateUiIntent::TriggerCheck);
            }
        }
        UpdateActionState::ConfirmInstall(report) => {
            ui.label(format!(
                "Install Noter {} after verifying its SHA-256 checksum?",
                report.latest.version
            ));
            if let Some(asset) = report.asset {
                ui.label(format!("Archive: {}", asset.archive_name));
            }
            ui.hyperlink_to("Open release notes", &report.latest.release_notes_url);
            if document_dirty {
                ui.label("Save or discard unsaved changes before installing an update.");
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!document_dirty, egui::Button::new("Confirm install"))
                    .on_disabled_hover_text(
                        "Save or discard unsaved changes before installing an update.",
                    )
                    .clicked()
                {
                    intent = Some(UpdateUiIntent::ConfirmInstall(report.clone()));
                }
                if ui.button("Cancel").clicked() {
                    intent = Some(UpdateUiIntent::CancelConfirm(report.clone()));
                }
            });
        }
        UpdateActionState::Installing(_) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Downloading and verifying SHA-256 checksum...");
            });
        }
        UpdateActionState::Installed(summary) => {
            ui.label(summary);
        }
        UpdateActionState::Failed(error) => {
            ui.colored_label(ui.visuals().error_fg_color, error);
            if ui.button("Check for updates").clicked() {
                intent = Some(UpdateUiIntent::TriggerCheck);
            }
        }
    }
    intent
}

/// Whether the local update status is showing, and what opened it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum UpdateStatusState {
    #[default]
    Closed,
    /// Opened from Help > Check for Updates during an editing session.
    Open,
    /// Opened by `noter update`, which also names the window while it shows.
    OpenedByLaunch,
}

impl UpdateStatusState {
    const fn is_open(self) -> bool {
        !matches!(self, Self::Closed)
    }

    const fn names_the_window(self) -> bool {
        matches!(self, Self::OpenedByLaunch)
    }
}

struct DesktopSessionState {
    text_scale: f32,
    text_scale_probe: Option<std::sync::mpsc::Receiver<Option<f32>>>,
    last_probe_at: Option<f64>,
    palette_stamp: Option<desktop_session::PaletteStamp>,
    palette_applied: bool,
    /// Screenshot capture keeps built-in colors and a desktop scale of 1.
    hold_session: bool,
}

impl Default for DesktopSessionState {
    fn default() -> Self {
        Self {
            text_scale: 1.0,
            text_scale_probe: None,
            last_probe_at: None,
            palette_stamp: None,
            palette_applied: false,
            hold_session: false,
        }
    }
}

enum RetainedSiblingPrompt {
    Confirm,
    Result(String),
}

/// Session-long window note that private recovery is off.
///
/// Dismiss hides the note. It does not turn recovery back on, and a later
/// refresh must not show the note again.
struct RecoveryOffNotice {
    message: Option<String>,
    dismissed: bool,
}

impl RecoveryOffNotice {
    const fn new() -> Self {
        Self {
            message: None,
            dismissed: false,
        }
    }
}

#[derive(Default)]
enum FormatDialogState {
    #[default]
    Closed,
    Unchanged,
    Proposed(Box<FormatProposal>),
    Failed(String),
}

struct InFlightDiagnostics {
    document_serial: u64,
    revision: Revision,
    rules: RuleSet,
    cancel: CancellationFlag,
    receiver: std::sync::mpsc::Receiver<Result<QualityAnalysis, QualityError>>,
}

struct MarkdownQualityUiState {
    format_dialog: FormatDialogState,
    diagnostics_open: bool,
    rules: RuleSet,
    diagnostics_cache: Option<(
        u64,
        Revision,
        RuleSet,
        Result<QualityAnalysis, QualityError>,
    )>,
    pending_status_refresh: Option<(u64, Revision, RuleSet, Instant)>,
    in_flight: Option<InFlightDiagnostics>,
}

impl MarkdownQualityUiState {
    fn cancel_in_flight(&mut self) {
        if let Some(job) = self.in_flight.take() {
            job.cancel.cancel();
        }
    }

    fn reset_for_document(&mut self) {
        self.cancel_in_flight();
        self.pending_status_refresh = None;
        self.diagnostics_cache = None;
        self.format_dialog = FormatDialogState::Closed;
    }
}

impl Default for MarkdownQualityUiState {
    fn default() -> Self {
        Self {
            format_dialog: FormatDialogState::Closed,
            diagnostics_open: false,
            rules: RuleSet::all(),
            diagnostics_cache: None,
            pending_status_refresh: None,
            in_flight: None,
        }
    }
}

/// Threshold above which Markdown quality analysis runs on a cancellable worker thread.
const ASYNC_QUALITY_THRESHOLD_BYTES: usize = 64 * 1024;
/// Idle debounce before spawning a background Markdown quality check for large buffers.
const MARKDOWN_STATUS_IDLE_DELAY: Duration = Duration::from_millis(200);

pub fn format_quality_error(error: &QualityError) -> String {
    match error {
        QualityError::SourceTooLarge { max_bytes, .. } => format!(
            "Document exceeds the {max_bytes}-byte Markdown quality limit. Text Mode editing and saving remain available."
        ),
        QualityError::EventBudgetExceeded { max_events } => format!(
            "Document exceeded the {max_events}-event parser budget. Text Mode editing and saving remain available."
        ),
        QualityError::Cancelled => "Markdown quality pass was cancelled.".to_owned(),
        QualityError::SemanticMismatch => {
            "Formatting was refused because the candidate would change document semantics. Source was left unchanged."
                .to_owned()
        }
        QualityError::InvalidFix(reason) => format!("Could not apply fix: {reason}."),
        QualityError::Transaction(err) => format!("Could not build edit transaction: {err}"),
    }
}

enum DiagnosticRowAction {
    JumpTo(std::ops::Range<usize>),
    ApplyFix(QualityDiagnostic),
}

const MAX_FORMAT_DIFF_PREVIEW_CHARS: usize = 240;

pub fn escaped_diff_line(line: &str) -> String {
    if line.is_empty() {
        return "(blank line)".to_owned();
    }
    let trimmed_len = line.trim_end_matches([' ', '\t']).len();
    let (head, tail) = line.split_at(trimmed_len);
    let mut preview = escape_terminal_text(head);
    for ch in tail.chars() {
        match ch {
            ' ' => preview.push('\u{00B7}'),
            '\t' => preview.push('\u{2192}'),
            _ => preview.push(ch),
        }
    }
    preview
}

fn format_diff_preview_line(line: &str) -> String {
    let mut preview = escaped_diff_line(line);
    if preview.chars().count() > MAX_FORMAT_DIFF_PREVIEW_CHARS {
        let cutoff = preview
            .char_indices()
            .nth(MAX_FORMAT_DIFF_PREVIEW_CHARS - 3)
            .map_or(preview.len(), |(idx, _)| idx);
        preview.truncate(cutoff);
        preview.push_str("...");
    }
    preview
}

fn show_format_diff_preview(
    ui: &mut egui::Ui,
    proposal: &FormatProposal,
    added_color: egui::Color32,
) {
    egui::ScrollArea::both().max_height(260.0).show(ui, |ui| {
        for hunk in proposal.diff().hunks().iter().take(100) {
            ui.label(
                egui::RichText::new(format!("Line {}:", hunk.original_line))
                    .monospace()
                    .color(ui.visuals().weak_text_color()),
            );
            if let Some(before) = &hunk.before {
                let preview = format_diff_preview_line(before);
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    egui::RichText::new(format!("  - {preview}")).monospace(),
                );
            }
            if let Some(after) = &hunk.after {
                let preview = format_diff_preview_line(after);
                ui.colored_label(
                    added_color,
                    egui::RichText::new(format!("  + {preview}")).monospace(),
                );
            }
        }
        if proposal.diff().changed_count() > 100 {
            ui.label("... additional changed lines omitted from preview.");
        }
    });
}

fn show_markdown_diagnostics_list(
    ui: &mut egui::Ui,
    analysis: &QualityAnalysis,
) -> Option<DiagnosticRowAction> {
    let mut action = None;
    let syntax_count = analysis
        .diagnostics()
        .iter()
        .filter(|d| d.category() == DiagnosticCategory::PortableSyntax)
        .count();
    let style_count = analysis.diagnostics().len().saturating_sub(syntax_count);
    let total = analysis.diagnostics().len();
    let noun = if total == 1 { "finding" } else { "findings" };
    ui.label(format!(
        "Profile: {} ({total} {noun}: {syntax_count} syntax, {style_count} style{})",
        analysis.profile().name(),
        if analysis.is_truncated() {
            ", capped"
        } else {
            ""
        }
    ));
    ui.separator();
    if analysis.diagnostics().is_empty() {
        ui.label("No Markdown issues found.");
        return None;
    }
    egui::ScrollArea::vertical()
        .max_height(280.0)
        .show(ui, |ui| {
            for diag in analysis.diagnostics() {
                let (kind, badge_color) = match diag.category() {
                    DiagnosticCategory::PortableSyntax => ("Syntax", ui.visuals().warn_fg_color),
                    DiagnosticCategory::StylePolicy => ("Style", ui.visuals().weak_text_color()),
                };
                ui.horizontal_wrapped(|ui| {
                    let badge =
                        egui::RichText::new(format!("[{kind}] {} L{}", diag.code(), diag.line()))
                            .monospace()
                            .color(badge_color);
                    if ui
                        .button(badge)
                        .on_hover_text("Jump to finding in document")
                        .clicked()
                    {
                        action = Some(DiagnosticRowAction::JumpTo(diag.byte_range().clone()));
                    }
                    if let Some(fix) = diag.fix()
                        && ui.button(fix.description()).clicked()
                    {
                        action = Some(DiagnosticRowAction::ApplyFix(diag.clone()));
                    }
                    ui.label(diag.message());
                });
            }
        });
    action
}

#[derive(Default)]
struct ThemeMenuState {
    slot: Option<ThemeSlot>,
    was_open: bool,
    open_this_frame: bool,
    preview: Option<(ThemeSlot, ThemeChoice)>,
    hovered_this_frame: Option<(ThemeSlot, ThemeChoice)>,
}

impl ThemeMenuState {
    fn selected_slot(&self, fallback: ThemeSlot) -> ThemeSlot {
        self.slot.unwrap_or(fallback)
    }
}

pub struct NoterApp {
    text: String,
    text_ime_composition: Option<TextImeComposition>,
    text_projection_cache: Option<TextProjectionCache>,
    document: Document,
    history: UndoHistory,
    selection: Selection,
    pending_selection_restore: Option<Selection>,
    preserve_focus_on_selection_restore: bool,
    pending_document_view: Option<DocumentView>,
    deferred_input_events: Vec<egui::Event>,
    deferred_blocking_modal_events: Vec<egui::Event>,
    view: DocumentView,
    theme_prefs: ThemePreferences,
    user_themes: Vec<UserTheme>,
    theme_errors: Vec<String>,
    theme_notice: Option<String>,
    theme_menu: ThemeMenuState,
    applied_crt_font: Option<bool>,
    omarchy_colors: Option<desktop_session::SessionColors>,
    themes_dir: Option<PathBuf>,
    text_wrap: TextWrap,
    editor_zoom: EditorZoom,
    pointer_zoom: PointerZoomAccumulator,
    find_bar: FindBar,
    go_to_line: GoToLineDialog,
    idle_screen: IdleScreen,
    markdown_editor: MarkdownEditor,
    document_editor_serial: u64,
    markdown_issue_cache: Option<MarkdownIssueCache>,
    status_cache: Option<StatusCache>,
    word_count: WordCountTracker,
    error_msg: Option<String>,
    /// Follow-up after a committed save. It is not a failed save.
    save_follow_up: Option<String>,
    /// Quiet receipt after a file-and-directory sync with no warning.
    /// It replaces `Saved` for [`crate::save_status::SAVE_RECEIPT_LIFETIME`].
    save_receipt: Option<crate::save_status::SaveReceipt>,
    recovery_off: RecoveryOffNotice,
    /// Durable recovery note for a path launch or a restore that needs an explanation.
    recovery_notice: Option<String>,
    save_recoveries: Vec<SaveRecovery>,
    retained_save_siblings: Vec<RetainedSaveSibling>,
    confirm_retained_sibling_removal: Option<RetainedSiblingPrompt>,
    pending_recovery_reconciliation: Option<usize>,
    about_open: bool,
    updates: UpdateStatusState,
    update_action: UpdateActionState,
    markdown_quality_ui: MarkdownQualityUiState,
    /// The last title handed to the window manager, so repeats are not resent.
    sent_window_title: Option<String>,
    pending_hard_link_save: Option<PendingHardLinkSave>,
    lifecycle: LifecycleState,
    conflict: ConflictState,
    external_memory_at_risk: bool,
    save_durability: SaveDurabilityRisk,
    last_external_inspect_at: Option<f64>,
    desktop_session: DesktopSessionState,
    crash_recovery: CrashRecoverySession,
    /// Present only in a real window, so tests never scan system fonts.
    font_fallback: Option<FontFallback>,
    #[cfg(test)]
    test_recovery_root: Option<tempfile::TempDir>,
    #[cfg(feature = "screenshot-qa")]
    screenshot: Option<ScreenshotCapture>,
}

impl Default for NoterApp {
    fn default() -> Self {
        #[cfg(test)]
        {
            let test_recovery_root =
                tempfile::tempdir().expect("app tests require an isolated recovery directory");
            let crash_recovery = CrashRecoverySession::open_at(test_recovery_root.path());
            let mut app = Self::with_crash_recovery(crash_recovery);
            app.test_recovery_root = Some(test_recovery_root);
            app
        }
        #[cfg(not(test))]
        {
            Self::with_crash_recovery(CrashRecoverySession::open_default())
        }
    }
}

impl NoterApp {
    fn with_crash_recovery(crash_recovery: CrashRecoverySession) -> Self {
        Self {
            text: String::new(),
            text_ime_composition: None,
            text_projection_cache: None,
            document: Document::new(),
            history: UndoHistory::default(),
            selection: Selection::caret(0),
            pending_selection_restore: None,
            preserve_focus_on_selection_restore: false,
            pending_document_view: None,
            deferred_input_events: Vec::new(),
            deferred_blocking_modal_events: Vec::new(),
            view: DocumentView::Text,
            theme_prefs: ThemePreferences::default(),
            user_themes: Vec::new(),
            theme_errors: Vec::new(),
            theme_notice: None,
            theme_menu: ThemeMenuState::default(),
            applied_crt_font: None,
            omarchy_colors: None,
            themes_dir: None,
            text_wrap: TextWrap::default(),
            editor_zoom: EditorZoom::default(),
            pointer_zoom: PointerZoomAccumulator::default(),
            find_bar: FindBar::default(),
            go_to_line: GoToLineDialog::default(),
            idle_screen: IdleScreen::default(),
            markdown_editor: MarkdownEditor::default(),
            document_editor_serial: 0,
            markdown_issue_cache: None,
            status_cache: None,
            word_count: WordCountTracker::default(),
            error_msg: None,
            save_follow_up: None,
            save_receipt: None,
            recovery_off: RecoveryOffNotice::new(),
            recovery_notice: None,
            save_recoveries: Vec::new(),
            retained_save_siblings: Vec::new(),
            confirm_retained_sibling_removal: None,
            pending_recovery_reconciliation: None,
            about_open: false,
            updates: UpdateStatusState::Closed,
            update_action: UpdateActionState::Idle,
            markdown_quality_ui: MarkdownQualityUiState::default(),
            sent_window_title: None,
            pending_hard_link_save: None,
            lifecycle: LifecycleState::default(),
            conflict: ConflictState::default(),
            external_memory_at_risk: false,
            save_durability: SaveDurabilityRisk::Clear,
            last_external_inspect_at: None,
            desktop_session: DesktopSessionState::default(),
            crash_recovery,
            font_fallback: None,
            #[cfg(test)]
            test_recovery_root: None,
            #[cfg(feature = "screenshot-qa")]
            screenshot: None,
        }
    }

    fn interactive_text_maximum_for(document: &Document) -> usize {
        document
            .maximum_text_bytes()
            .min(INTERACTIVE_TEXT_MAX_BYTES)
    }

    fn interactive_text_maximum(&self) -> usize {
        Self::interactive_text_maximum_for(&self.document)
    }

    pub fn new(cc: &eframe::CreationContext<'_>, options: &LaunchOptions) -> Self {
        theme::configure_styles(&cc.egui_ctx);
        cc.egui_ctx
            .options_mut(|options| options.zoom_with_keyboard = false);
        let theme_prefs = options.theme.map_or_else(
            || ThemePreferences::from_storage(cc.storage),
            AppTheme::into_preferences,
        );

        let mut app = Self::with_crash_recovery(CrashRecoverySession::open_default());
        app.font_fallback = Some(FontFallback::new(cc.egui_ctx.clone()));
        app.theme_prefs = theme_prefs;
        app.themes_dir = user_themes::default_themes_dir();
        app.desktop_session.hold_session = options.screenshot_path.is_some();
        app.refresh_user_themes(&cc.egui_ctx);
        if cfg!(target_os = "linux")
            && app.uses_omarchy_session()
            && !app.desktop_session.hold_session
        {
            app.refresh_session_palette(&cc.egui_ctx, true);
        } else {
            app.apply_active_themes(&cc.egui_ctx);
        }
        app.text_wrap = TextWrap::from_storage(cc.storage);
        app.editor_zoom = EditorZoom::from_storage(cc.storage);
        app.updates = if options.show_updates {
            UpdateStatusState::OpenedByLaunch
        } else {
            UpdateStatusState::Closed
        };
        app.surface_recovery_unavailable();
        // Explicit file opens and screenshot automation skip interactive recovery
        // offers so double-click open and capture remain deterministic. Records
        // stay on disk for a later untitled launch; Discard is a user choice.
        // A matching path still gets a calm hint before the offer is hidden.
        let path_hint = options.initial_path.as_ref().and_then(|path| {
            app.crash_recovery
                .path_recovery_hint(path)
                .map(|hint| hint.message().to_owned())
        });
        let skip_recovery_offers =
            options.initial_path.is_some() || options.screenshot_path.is_some();
        if skip_recovery_offers {
            app.crash_recovery.defer_startup_offers();
        }
        app.recovery_notice = path_hint;
        if let Some(path) = options.initial_path.clone() {
            app.open_path(&path, options.view);
        } else if let Some(view) = options.view {
            app.select_document_view(view);
        }
        if options.initial_path.is_none() && options.screenshot_path.is_none() {
            app.request_untitled_editor_focus();
        }

        #[cfg(feature = "screenshot-qa")]
        if let Some(path) = &options.screenshot_path {
            if app.view == DocumentView::Markdown {
                app.markdown_editor.activate_first_block(&app.text);
            }
            if options.screenshot_idle {
                app.idle_screen.force_active_for_capture();
            }
            app.screenshot = Some(ScreenshotCapture::new(path.clone()));
        }
        #[cfg(not(feature = "screenshot-qa"))]
        if options.screenshot_path.is_some() {
            app.error_msg = Some(
                "Screenshot capture requires a build with the `screenshot-qa` feature.".to_owned(),
            );
        }

        app
    }

    fn open_path(&mut self, path: &std::path::Path, requested_view: Option<DocumentView>) {
        let document = match Self::prepare_open_path(path) {
            Ok(document) => document,
            Err(message) => {
                self.error_msg = Some(message);
                return;
            }
        };
        self.install_prepared_document(document);
        self.begin_fresh_recovery_identity();
        self.select_document_view(requested_view.unwrap_or_else(|| preferred_view_for_path(path)));
    }

    fn prepare_open_path(path: &std::path::Path) -> Result<Document, String> {
        let document =
            Document::from_path(path).map_err(|error| format!("Failed to open file: {error}"))?;
        let source_bytes = document.rope().len_bytes();
        let maximum = Self::interactive_text_maximum_for(&document);
        if source_bytes > maximum {
            return Err(format!(
                "This file contains {source_bytes} UTF-8 bytes. The current editor safely supports files up to {INTERACTIVE_TEXT_MAX_LABEL}, so the file was not opened. Larger-file editing requires the planned virtualized editor."
            ));
        }
        Ok(document)
    }

    fn install_prepared_document(&mut self, document: Document) {
        // The receipt names one save. Another document must not display it.
        self.save_receipt = None;
        self.text = String::from(document.rope());
        self.observe_glyphs_in_text();
        self.document = document;
        self.save_durability = SaveDurabilityRisk::Clear;
        self.history.reset(self.document.revision());
        self.selection = Selection::caret(0);
        self.pending_selection_restore = Some(self.selection);
        self.advance_document_editor();
        self.find_bar.reset();
        self.go_to_line.reset();
        self.markdown_editor.reset();
        self.markdown_issue_cache = None;
        self.markdown_quality_ui.reset_for_document();
        self.error_msg = None;
        self.reset_external_conflict_state();
        self.view = DocumentView::Text;
    }

    fn do_open_unchecked(&mut self, parent: Option<&eframe::Frame>) {
        if let Some(path) = self.pick_open_path(parent) {
            self.open_path(&path, None);
        }
    }

    fn document_directory(&self) -> Option<PathBuf> {
        self.document
            .path()
            .and_then(|path| path.parent())
            .filter(|path| !path.as_os_str().is_empty())
            .map(Path::to_path_buf)
    }

    /// Returns true when the Linux file chooser must not be opened.
    fn block_file_dialog_if_needed(&mut self) -> bool {
        let Some(reason) = desktop_session::file_dialog_block_reason() else {
            return false;
        };
        self.error_msg = Some(reason.to_owned());
        true
    }

    fn document_dialog(&self, title: &str, parent: Option<&eframe::Frame>) -> rfd::FileDialog {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .add_filter("Markdown", &["md", "markdown"])
            .add_filter("Text", &["txt"])
            .add_filter("All files", &["*"]);
        if let Some(directory) = self.document_directory() {
            dialog = dialog.set_directory(directory);
        }
        if let Some(parent) = parent {
            dialog = dialog.set_parent(parent);
        }
        dialog
    }

    fn pick_open_path(&mut self, parent: Option<&eframe::Frame>) -> Option<PathBuf> {
        if self.block_file_dialog_if_needed() {
            return None;
        }
        self.document_dialog("Open", parent).pick_file()
    }

    fn pick_save_path(&mut self, parent: Option<&eframe::Frame>) -> Option<PathBuf> {
        if self.block_file_dialog_if_needed() {
            return None;
        }
        let mut dialog = self.document_dialog("Save As", parent);
        if let Some(name) = self
            .document
            .path()
            .and_then(|path| path.file_name())
            .and_then(|name| name.to_str())
        {
            dialog = dialog.set_file_name(name);
        }
        dialog.save_file()
    }

    fn reload_current_path_unchecked(&mut self) {
        let Some(path) = self.document.path().map(std::path::Path::to_path_buf) else {
            self.error_msg = Some(
                "Reload is unavailable because this document has not been saved yet.".to_owned(),
            );
            return;
        };
        let view = self.view;
        self.open_path(&path, Some(view));
    }

    fn discard_retained_clean_copy_and_reload(&mut self) {
        debug_assert!(!self.document.is_dirty());
        debug_assert!(self.external_memory_at_risk);
        let Some(path) = self.document.path().map(std::path::Path::to_path_buf) else {
            self.error_msg = Some(
                "Reload is unavailable because this document has not been saved yet.".to_owned(),
            );
            return;
        };
        let view = self.view;
        let document = match Self::prepare_open_path(&path) {
            Ok(document) => document,
            Err(message) => {
                self.error_msg = Some(message);
                return;
            }
        };

        // Preparation above has fully loaded and bounded the replacement. Only
        // now commit the user's explicit discard of the retained clean copy.
        self.crash_recovery.on_discarded();
        self.install_prepared_document(document);
        self.surface_recovery_unavailable();
        self.select_document_view(view);
    }

    #[cfg(test)]
    fn request_open(&mut self, ctx: &egui::Context) {
        self.request_open_with(ctx, None);
    }

    fn request_open_with(&mut self, ctx: &egui::Context, parent: Option<&eframe::Frame>) {
        self.request_destructive_action(PendingAbandonAction::Open, ctx, parent);
    }

    fn request_reload(&mut self, ctx: &egui::Context) {
        self.request_destructive_action(PendingAbandonAction::Reload, ctx, None);
    }

    #[cfg(test)]
    fn do_save(&mut self) {
        self.do_save_with(None);
    }

    fn do_save_with(&mut self, parent: Option<&eframe::Frame>) {
        self.do_save_with_retained_conflict(false, parent);
    }

    fn do_save_for_pending_abandon(&mut self, parent: Option<&eframe::Frame>) {
        self.do_save_with_retained_conflict(self.pending_reload_can_attempt_durable_save(), parent);
    }

    fn do_save_with_retained_conflict(
        &mut self,
        allow_retained_conflict: bool,
        parent: Option<&eframe::Frame>,
    ) {
        if self.conflict.blocks_ordinary_save() && !allow_retained_conflict {
            self.error_msg = Some(EXTERNAL_CHANGE_SAVE_BLOCK_MESSAGE.to_owned());
            return;
        }
        if self.save_is_blocked() {
            self.show_active_save_recovery_messages();
            self.error_msg = Some(SAVE_RECOVERY_BLOCK_MESSAGE.to_owned());
            return;
        }
        let Some(path) = self.document.path().map(std::path::Path::to_path_buf) else {
            self.do_save_as(parent);
            return;
        };
        let Some(reservation) = self.reserve_save_recovery_slot(SaveAttempt::Current(path.clone()))
        else {
            return;
        };
        let result = self.document.save();
        if let Err(NoterError::HardLinkedTarget(link_count)) = result {
            self.pending_hard_link_save = Some(PendingHardLinkSave::Current {
                target: path,
                link_count,
            });
            self.error_msg = None;
            return;
        }
        self.handle_save_result(result, reservation);
    }

    fn do_save_as(&mut self, parent: Option<&eframe::Frame>) {
        if self.save_is_blocked() {
            self.show_active_save_recovery_messages();
            self.error_msg = Some(SAVE_RECOVERY_BLOCK_MESSAGE.to_owned());
            return;
        }
        if let Some(path) = self.pick_save_path(parent) {
            self.do_save_as_to(path);
        }
    }

    fn do_save_as_to(&mut self, path: PathBuf) {
        if self.save_is_blocked() {
            self.show_active_save_recovery_messages();
            self.error_msg = Some(SAVE_RECOVERY_BLOCK_MESSAGE.to_owned());
            return;
        }
        let prepared = match self.document.prepare_save_as(&path) {
            Ok(prepared) => prepared,
            Err(error) => {
                self.error_msg = Some(format!("Failed to save file: {error}"));
                return;
            }
        };
        if let Some(link_count) = prepared
            .hard_link_count()
            .filter(|link_count| *link_count > 1)
        {
            self.pending_hard_link_save = Some(PendingHardLinkSave::SaveAs {
                prepared,
                target: path,
                link_count,
            });
            self.error_msg = None;
            return;
        }
        let Some(reservation) = self.reserve_save_recovery_slot(SaveAttempt::SaveAs(path)) else {
            return;
        };
        let result = self.document.save_prepared_as(prepared);
        self.handle_save_result(result, reservation);
    }

    fn confirm_pending_hard_link_save(&mut self) {
        if self.save_is_blocked() {
            self.show_active_save_recovery_messages();
            self.error_msg = Some(SAVE_RECOVERY_BLOCK_MESSAGE.to_owned());
            return;
        }
        let Some(attempt) = self
            .pending_hard_link_save
            .as_ref()
            .map(|pending| match pending {
                PendingHardLinkSave::Current { target, .. } => SaveAttempt::Current(target.clone()),
                PendingHardLinkSave::SaveAs { target, .. } => SaveAttempt::SaveAs(target.clone()),
            })
        else {
            return;
        };
        let Some(reservation) = self.reserve_save_recovery_slot(attempt) else {
            return;
        };
        let Some(pending) = self.pending_hard_link_save.take() else {
            return;
        };
        let result = match pending {
            PendingHardLinkSave::Current { .. } => {
                self.document.save_confirming_hard_link_replacement()
            }
            PendingHardLinkSave::SaveAs { prepared, .. } => self
                .document
                .save_prepared_as_confirming_hard_link_replacement(prepared),
        };
        self.handle_save_result(result, reservation);
    }

    fn handle_save_result(
        &mut self,
        result: Result<SaveOutcome, NoterError>,
        reservation: SaveRecoveryReservation,
    ) {
        let SaveRecoveryReservation {
            record_count,
            attempt,
            destination_label,
            mut message,
        } = reservation;
        // A new save replaces any earlier receipt. Only a clean
        // file-and-directory sync stores a new one.
        self.save_receipt = None;
        self.error_msg = match result {
            Ok(SaveOutcome::Committed {
                durability,
                observation,
                ref warnings,
                ..
            }) if warnings.is_empty() => {
                self.reset_external_conflict_state();
                self.retained_save_siblings.clear();
                self.confirm_retained_sibling_removal = None;
                self.save_durability = SaveDurabilityRisk::Clear;
                self.save_follow_up = None;
                self.crash_recovery
                    .on_committed_save(self.document.revision());
                self.save_receipt = noter_platform::local_short_time().and_then(|time| {
                    crate::save_status::durable_receipt_text(
                        durability,
                        warnings,
                        observation.length(),
                        &time,
                    )
                    .map(|text| crate::save_status::SaveReceipt::new(text, Instant::now()))
                });
                None
            }
            Ok(SaveOutcome::Committed { warnings, .. }) => {
                self.reset_external_conflict_state();
                self.retained_save_siblings = warnings.retained().to_vec();
                self.confirm_retained_sibling_removal = None;
                self.save_durability = SaveDurabilityRisk::from_warnings(&warnings);
                if self.save_durability.is_at_risk() {
                    self.crash_recovery
                        .on_retained(&self.document, self.selection);
                } else {
                    self.crash_recovery
                        .on_committed_save(self.document.revision());
                }
                let mut details = Vec::new();
                details.extend(
                    warnings
                        .cleanup()
                        .iter()
                        .map(noter::core::save::StorageError::message),
                );
                details.extend(
                    warnings
                        .durability()
                        .iter()
                        .map(noter::core::save::StorageError::message),
                );
                self.save_follow_up = Some(crate::save_status::committed_save_notice(
                    self.save_durability.is_at_risk(),
                    &details,
                ));
                None
            }
            Ok(SaveOutcome::Conflict { cleanup_error, .. }) => {
                let mut message =
                    "Save stopped because the destination changed. Your edits remain unsaved."
                        .to_owned();
                crate::save_status::append_cleanup_warning(&mut message, cleanup_error.as_ref());
                Some(message)
            }
            Ok(SaveOutcome::NotCommitted {
                error,
                cleanup_error,
                ..
            }) => Some(crate::save_status::not_committed_status(
                attempt.destination(),
                &error,
                cleanup_error.as_ref(),
            )),
            Ok(SaveOutcome::CommitStateUnknown {
                error,
                recovery_artifact,
                ..
            }) => {
                message = write_save_recovery_message(message, &recovery_artifact, &error);
                debug_assert_eq!(self.save_recoveries.len(), record_count);
                self.save_recoveries.push(SaveRecovery {
                    destination: attempt.into_destination(),
                    destination_label,
                    message,
                    notice_pending: true,
                });
                None
            }
            Err(error) => Some(format!("Failed to save file: {error}")),
        };
    }

    const fn ordinary_save_is_blocked(&self) -> bool {
        self.save_is_blocked() || self.conflict.blocks_ordinary_save()
    }

    fn pending_reload_can_attempt_durable_save(&self) -> bool {
        self.lifecycle.pending_intent() == Some(PendingAbandonAction::Reload)
            && self.document.is_dirty()
            && self.conflict.is_prompting()
            && !self.conflict.is_confirming_overwrite()
    }

    fn pending_abandon_save_is_blocked(&self) -> bool {
        self.save_is_blocked()
            || (self.conflict.blocks_ordinary_save()
                && !self.pending_reload_can_attempt_durable_save())
    }

    const fn save_is_blocked(&self) -> bool {
        !self.save_recoveries.is_empty()
    }

    fn reset_external_conflict_state(&mut self) {
        let _ = self.conflict.reduce(ConflictCommand::Reset);
        self.external_memory_at_risk = false;
        self.last_external_inspect_at = None;
    }

    const fn has_unsaved_state(&self) -> bool {
        self.document.is_dirty()
            || self.external_memory_at_risk
            || self.save_durability.is_at_risk()
    }

    fn synchronize_crash_recovery(&mut self) {
        if self.has_unsaved_state() {
            self.crash_recovery
                .on_retained(&self.document, self.selection);
        } else {
            self.crash_recovery.on_saved_clean(self.document.revision());
        }
    }

    fn show_active_save_recovery_messages(&mut self) {
        for recovery in &mut self.save_recoveries {
            recovery.notice_pending = true;
        }
    }

    fn reserve_save_recovery_slot(
        &mut self,
        attempt: SaveAttempt,
    ) -> Option<SaveRecoveryReservation> {
        if self.save_recoveries.len() >= MAX_SAVE_RECOVERY_RECORDS {
            self.show_active_save_recovery_messages();
            self.error_msg = Some(SAVE_RECOVERY_RESERVATION_FAILURE_MESSAGE.to_owned());
            return None;
        }
        if self.save_is_blocked() {
            self.show_active_save_recovery_messages();
            self.error_msg = Some(SAVE_RECOVERY_BLOCK_MESSAGE.to_owned());
            return None;
        }
        if attempt.destination().as_os_str().as_encoded_bytes().len()
            > MAX_SAVE_RECOVERY_DESTINATION_BYTES
        {
            self.error_msg = Some(SAVE_RECOVERY_PATH_LIMIT_MESSAGE.to_owned());
            return None;
        }
        if self.save_recoveries.try_reserve(1).is_err() {
            self.show_active_save_recovery_messages();
            self.error_msg = Some(SAVE_RECOVERY_RESERVATION_FAILURE_MESSAGE.to_owned());
            return None;
        }
        let mut message = String::new();
        if message
            .try_reserve_exact(MAX_SAVE_RECOVERY_MESSAGE_BYTES)
            .is_err()
        {
            self.show_active_save_recovery_messages();
            self.error_msg = Some(SAVE_RECOVERY_RESERVATION_FAILURE_MESSAGE.to_owned());
            return None;
        }
        let Some(destination_label) = bounded_destination_label(attempt.destination()) else {
            self.error_msg = Some(SAVE_RECOVERY_RESERVATION_FAILURE_MESSAGE.to_owned());
            return None;
        };
        Some(SaveRecoveryReservation {
            record_count: self.save_recoveries.len(),
            attempt,
            destination_label,
            message,
        })
    }

    fn request_untitled_editor_focus(&mut self) {
        if self.crash_recovery.active_offer().is_none() {
            self.pending_selection_restore = Some(self.selection);
        }
    }

    fn start_new_document_unchecked(&mut self) {
        // The receipt names one save. A new document must not display it.
        self.save_receipt = None;
        self.text.clear();
        self.document = Document::new();
        self.save_durability = SaveDurabilityRisk::Clear;
        self.history.reset(self.document.revision());
        self.selection = Selection::caret(0);
        self.pending_selection_restore = Some(self.selection);
        self.view = DocumentView::Text;
        self.advance_document_editor();
        self.find_bar.reset();
        self.go_to_line.reset();
        self.markdown_editor.reset();
        self.markdown_issue_cache = None;
        self.markdown_quality_ui.reset_for_document();
        self.error_msg = None;
        self.reset_external_conflict_state();
        // Clean New skips the discard prompt, so rotate recovery identity here
        // the same way Open and dirty-Discard do. Otherwise later dirty
        // snapshots would reuse the previous session's instance file.
        self.begin_fresh_recovery_identity();
    }

    fn request_new_document(&mut self, ctx: &egui::Context) {
        self.request_destructive_action(PendingAbandonAction::New, ctx, None);
    }

    fn request_close(&mut self, ctx: &egui::Context) {
        let revision = self.document.revision();
        let has_unsaved_state = self.has_unsaved_state();
        let dirty_close_is_blocked =
            has_unsaved_state && !self.lifecycle.close_authorized(revision);
        let effect = self.lifecycle.reduce(LifecycleCommand::Request {
            intent: PendingAbandonAction::Quit,
            document_dirty: has_unsaved_state,
            revision,
        });
        if dirty_close_is_blocked {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        self.apply_lifecycle_effect(effect, ctx, None);
    }

    fn protect_native_close(&mut self, ctx: &egui::Context) {
        let revision = self.document.revision();
        if ctx.input(|input| input.viewport().close_requested())
            && self.has_unsaved_state()
            && !self.lifecycle.close_authorized(revision)
        {
            let effect = self.lifecycle.reduce(LifecycleCommand::Request {
                intent: PendingAbandonAction::Quit,
                document_dirty: true,
                revision,
            });
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.apply_lifecycle_effect(effect, ctx, None);
        }
    }

    fn request_destructive_action(
        &mut self,
        intent: PendingAbandonAction,
        ctx: &egui::Context,
        parent: Option<&eframe::Frame>,
    ) {
        let effect = self.lifecycle.reduce(LifecycleCommand::Request {
            intent,
            document_dirty: self.has_unsaved_state(),
            revision: self.document.revision(),
        });
        self.apply_lifecycle_effect(effect, ctx, parent);
    }

    fn cancel_pending_abandon(&mut self) {
        let _ = self
            .lifecycle
            .reduce(LifecycleCommand::Decide(DirtyDecision::Cancel));
        self.show_active_save_recovery_messages();
    }

    #[cfg(test)]
    fn discard_pending_abandon(&mut self, ctx: &egui::Context) {
        self.discard_pending_abandon_with(ctx, None);
    }

    fn discard_pending_abandon_with(
        &mut self,
        ctx: &egui::Context,
        parent: Option<&eframe::Frame>,
    ) {
        let effect = self
            .lifecycle
            .reduce(LifecycleCommand::Decide(DirtyDecision::Discard));
        self.crash_recovery.on_discarded();
        self.surface_recovery_unavailable();
        match effect {
            LifecycleEffect::Continue(action) => {
                self.execute_abandon_action(action, ctx, parent);
                self.rearm_recovery_after_incomplete_abandon(action, ctx);
            }
            other => self.apply_lifecycle_effect(other, ctx, parent),
        }
    }

    fn rearm_recovery_after_incomplete_abandon(
        &mut self,
        action: PendingAbandonAction,
        ctx: &egui::Context,
    ) {
        if !matches!(
            action,
            PendingAbandonAction::Open | PendingAbandonAction::Reload
        ) || !self.has_unsaved_state()
        {
            return;
        }
        self.synchronize_crash_recovery();
        if let Some(delay) = self.crash_recovery.next_persist_delay() {
            ctx.request_repaint_after(delay);
        }
        self.surface_recovery_unavailable();
    }

    fn begin_fresh_recovery_identity(&mut self) {
        self.crash_recovery.begin_fresh_identity();
        self.surface_recovery_unavailable();
    }

    fn surface_recovery_unavailable(&mut self) {
        if self.crash_recovery.is_unavailable() && !self.recovery_off.dismissed {
            self.recovery_off.message = Some(self.crash_recovery.unavailable_message());
        }
    }

    #[cfg(test)]
    fn save_pending_abandon(&mut self, ctx: &egui::Context) {
        self.save_pending_abandon_with(ctx, None);
    }

    fn save_pending_abandon_with(&mut self, ctx: &egui::Context, parent: Option<&eframe::Frame>) {
        let effect = self
            .lifecycle
            .reduce(LifecycleCommand::Decide(DirtyDecision::Save));
        self.apply_lifecycle_effect(effect, ctx, parent);
    }

    fn continue_pending_abandon_if_clean(
        &mut self,
        ctx: &egui::Context,
        parent: Option<&eframe::Frame>,
    ) {
        let effect = self
            .lifecycle
            .reduce(LifecycleCommand::SaveSettled(SaveContinuation::new(
                self.document.revision(),
                self.has_unsaved_state(),
                self.pending_hard_link_save.is_some(),
                self.error_msg.is_some()
                    || self.save_follow_up.is_some()
                    || self.crash_recovery.active_offer().is_some(),
            )));
        self.apply_lifecycle_effect(effect, ctx, parent);
    }

    fn apply_lifecycle_effect(
        &mut self,
        effect: LifecycleEffect,
        ctx: &egui::Context,
        parent: Option<&eframe::Frame>,
    ) {
        match effect {
            LifecycleEffect::None => {}
            LifecycleEffect::PromptDirty(_) => {
                self.show_active_save_recovery_messages();
            }
            LifecycleEffect::StartSave => {
                self.do_save_for_pending_abandon(parent);
                self.continue_pending_abandon_if_clean(ctx, parent);
            }
            LifecycleEffect::Continue(action) => self.execute_abandon_action(action, ctx, parent),
        }
    }

    fn maybe_inspect_external_change(&mut self, ctx: &egui::Context) {
        if self.lifecycle.pending_intent().is_some()
            || self.pending_hard_link_save.is_some()
            || self.pending_recovery_reconciliation.is_some()
            || self.crash_recovery.active_offer().is_some()
            || self.about_open
            || self.updates.is_open()
        {
            return;
        }
        let Some(path) = self.document.path().map(Path::to_path_buf) else {
            return;
        };
        if self.document.saved_target().is_none() {
            return;
        }

        let (now, focus_regained, window_focused) = ctx.input(|input| {
            let window_visible = input.viewport().visible().unwrap_or(true);
            (
                input.time,
                input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::WindowFocused(true))),
                // Unknown focus is treated as unfocused so background or
                // minimized sessions do not schedule periodic disk inspection.
                // Hidden or occluded sessions also suppress periodic repaints.
                window_visible && input.viewport().focused.unwrap_or(false),
            )
        });
        let interval_elapsed = self
            .last_external_inspect_at
            .is_none_or(|last| now - last >= EXTERNAL_INSPECT_INTERVAL_SECS);
        if !(focus_regained || (window_focused && interval_elapsed)) {
            if window_focused {
                ctx.request_repaint_after(Duration::from_secs_f64(EXTERNAL_INSPECT_INTERVAL_SECS));
            }
            return;
        }

        self.last_external_inspect_at = Some(now);
        if window_focused {
            ctx.request_repaint_after(Duration::from_secs_f64(EXTERNAL_INSPECT_INTERVAL_SECS));
        }
        let observed = inspect_target(&path, SaveStage::InspectInitial).map_err(|_| ());
        self.record_external_observation(observed, ctx);
    }

    fn revoke_stale_close_authorization(&mut self, ctx: &egui::Context) {
        let revision = self.document.revision();
        if !self.lifecycle.close_authorized(revision) {
            return;
        }
        let effect = self.lifecycle.reduce(LifecycleCommand::Request {
            intent: PendingAbandonAction::Quit,
            document_dirty: true,
            revision,
        });
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        self.apply_lifecycle_effect(effect, ctx, None);
    }

    fn record_external_observation(
        &mut self,
        observed: Result<TargetState, ()>,
        ctx: &egui::Context,
    ) {
        let Some(expected) = self.document.saved_target() else {
            return;
        };
        let kind = classify_external_change(Some(expected), Some(observed));
        let _ = self.conflict.reduce(ConflictCommand::ObservedExact {
            kind,
            evidence: observed,
            revision: self.document.revision(),
        });
        if kind.requires_prompt() {
            if !self.external_memory_at_risk {
                self.external_memory_at_risk = true;
                self.revoke_stale_close_authorization(ctx);
                self.synchronize_crash_recovery();
                if let Some(delay) = self.crash_recovery.next_persist_delay() {
                    ctx.request_repaint_after(delay);
                }
                self.surface_recovery_unavailable();
            }
        } else if self.external_memory_at_risk {
            self.external_memory_at_risk = false;
            self.synchronize_crash_recovery();
        }
    }

    #[cfg(test)]
    fn apply_conflict_effect(&mut self, effect: ConflictEffect, ctx: &egui::Context) {
        self.apply_conflict_effect_with(effect, ctx, None);
    }

    fn apply_conflict_effect_with(
        &mut self,
        effect: ConflictEffect,
        ctx: &egui::Context,
        parent: Option<&eframe::Frame>,
    ) {
        match effect {
            ConflictEffect::None
            | ConflictEffect::Prompt(_)
            | ConflictEffect::PromptOverwriteConfirm(_) => {}
            ConflictEffect::RequestReload if self.document.is_dirty() => self.request_reload(ctx),
            ConflictEffect::RequestReload => self.discard_retained_clean_copy_and_reload(),
            ConflictEffect::RequestSaveAs => self.do_save_as(parent),
            ConflictEffect::AuthorizeOverwrite(reviewed) => {
                self.perform_authorized_overwrite(reviewed, ctx, parent);
            }
        }
    }

    fn perform_authorized_overwrite(
        &mut self,
        reviewed: FileObservation,
        ctx: &egui::Context,
        parent: Option<&eframe::Frame>,
    ) {
        let Some(path) = self.document.path().map(Path::to_path_buf) else {
            self.error_msg = Some(
                "Overwrite is unavailable because this document has not been saved yet.".to_owned(),
            );
            return;
        };
        match inspect_target(&path, SaveStage::InspectInitial) {
            Ok(TargetState::Regular(observation)) if observation == reviewed => {
                self.document.rebaseline_to_observed_disk(observation);
                self.do_save_with(parent);
            }
            Ok(observed) => {
                self.record_external_observation(Ok(observed), ctx);
                self.error_msg = Some(
                    "Overwrite stopped because the disk version changed again. Review the latest disk state before retrying.".to_owned(),
                );
            }
            Err(error) => {
                self.record_external_observation(Err(()), ctx);
                self.error_msg = Some(format!(
                    "Overwrite stopped because the path could not be inspected safely: {error}"
                ));
            }
        }
    }

    fn show_external_change_confirmation(
        &mut self,
        ctx: &egui::Context,
        parent: Option<&eframe::Frame>,
    ) {
        let Some(kind) = self.conflict.prompt_kind() else {
            return;
        };
        if self.conflict.is_confirming_overwrite() {
            self.show_overwrite_second_confirmation(ctx, kind, parent);
            return;
        }
        let mut reload = false;
        let mut keep = false;
        let mut save_as = false;
        let mut overwrite = false;
        let recovery_blocked = self.save_is_blocked();
        let allow_overwrite = matches!(
            kind,
            noter::core::conflict::ExternalChangeKind::ContentOrIdentityChanged
        ) && !recovery_blocked
            && self.document.path().is_some();

        let response =
            egui::Modal::new(egui::Id::unique("external-change-confirmation")).show(ctx, |ui| {
                ui.set_min_width(440.0);
                ui.set_max_width(560.0);
                ui.heading("File changed on disk");
                ui.label(kind.description());
                ui.label(
                    "Noter has not overwritten the disk version. Choose how to continue with the current in-memory document.",
                );
                if recovery_blocked {
                    ui.separator();
                    ui.label(SAVE_RECOVERY_BLOCK_MESSAGE);
                }
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    reload = ui.button("Reload Disk Version").clicked();
                    keep = ui.button("Keep Editing").clicked();
                    save_as = ui
                        .add_enabled(!recovery_blocked, egui::Button::new("Save As..."))
                        .on_disabled_hover_text(
                            "Save As is blocked until the uncertain save state is reconciled",
                        )
                        .clicked();
                    overwrite = ui
                        .add_enabled(
                            allow_overwrite,
                            egui::Button::new("Overwrite Disk Version..."),
                        )
                        .on_disabled_hover_text(
                            "Overwrite is available only when the path still points at a regular file and no uncertain save is open",
                        )
                        .clicked();
                });
            });

        if reload {
            let effect = self
                .conflict
                .reduce(ConflictCommand::Decide(ConflictDecision::ReloadDisk));
            self.apply_conflict_effect_with(effect, ctx, parent);
        } else if keep || response.should_close() {
            let effect = self
                .conflict
                .reduce(ConflictCommand::Decide(ConflictDecision::KeepEditing));
            self.apply_conflict_effect_with(effect, ctx, parent);
        } else if save_as {
            let effect = self
                .conflict
                .reduce(ConflictCommand::Decide(ConflictDecision::SaveAs));
            self.apply_conflict_effect_with(effect, ctx, parent);
        } else if overwrite {
            let effect = self
                .conflict
                .reduce(ConflictCommand::Decide(ConflictDecision::RequestOverwrite));
            self.apply_conflict_effect_with(effect, ctx, parent);
        }
    }

    fn show_overwrite_second_confirmation(
        &mut self,
        ctx: &egui::Context,
        kind: noter::core::conflict::ExternalChangeKind,
        parent: Option<&eframe::Frame>,
    ) {
        let mut confirm = false;
        let mut cancel = false;
        let response =
            egui::Modal::new(egui::Id::unique("external-change-overwrite-confirm")).show(ctx, |ui| {
                ui.set_min_width(440.0);
                ui.set_max_width(560.0);
                ui.heading("Replace the disk version?");
                ui.label(kind.description());
                ui.label(
                    "This replaces the file on disk with the text currently in this window. The disk version will not be recoverable from Noter after this save.",
                );
                ui.separator();
                ui.horizontal(|ui| {
                    confirm = ui
                        .add(egui::Button::new("Replace Disk Version").min_size(egui::vec2(160.0, 28.0)))
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        if confirm {
            let effect = self
                .conflict
                .reduce(ConflictCommand::Decide(ConflictDecision::ConfirmOverwrite));
            self.apply_conflict_effect_with(effect, ctx, parent);
        } else if cancel || response.should_close() {
            let effect = self
                .conflict
                .reduce(ConflictCommand::Decide(ConflictDecision::CancelOverwrite));
            self.apply_conflict_effect_with(effect, ctx, parent);
        }
    }

    fn execute_abandon_action(
        &mut self,
        action: PendingAbandonAction,
        ctx: &egui::Context,
        parent: Option<&eframe::Frame>,
    ) {
        match action {
            PendingAbandonAction::New => self.start_new_document_unchecked(),
            PendingAbandonAction::Open => self.do_open_unchecked(parent),
            PendingAbandonAction::Reload => self.reload_current_path_unchecked(),
            PendingAbandonAction::Quit => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn restore_deferred_input(&mut self, ui: &egui::Ui) {
        if self.deferred_input_events.is_empty() {
            return;
        }
        ui.input_mut(|input| {
            self.deferred_input_events.append(&mut input.events);
            std::mem::swap(&mut self.deferred_input_events, &mut input.events);
        });
    }

    fn defer_input_events(&mut self, mut deferred: Vec<egui::Event>) {
        deferred.append(&mut self.deferred_input_events);
        self.deferred_input_events = deferred;
    }

    fn restore_document_focus(&mut self, ctx: &egui::Context) {
        self.pending_selection_restore = Some(self.selection);
        self.preserve_focus_on_selection_restore = false;
        ctx.request_repaint();
    }

    fn blocking_modal_open(&self) -> bool {
        self.crash_recovery.active_offer().is_some()
            || self.confirm_retained_sibling_removal.is_some()
            || self.pending_recovery_reconciliation.is_some()
            || self.pending_hard_link_save.is_some()
            || self.lifecycle.pending_intent().is_some()
            || self.conflict.is_prompting()
    }

    fn discard_deferred_input(&mut self) {
        self.deferred_input_events.clear();
        self.find_bar.discard_deferred_input();
        self.markdown_editor.discard_deferred_input();
    }

    fn serialize_next_text_navigation(&mut self, ui: &egui::Ui) {
        let mut deferred = Vec::new();
        let platform = KeyboardPlatform::from_egui(ui.ctx().os());
        ui.input_mut(|input| {
            let Some(position) = input.events.iter().position(|event| {
                matches!(
                    event,
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } if resolve_navigation_gesture(*key, *modifiers, platform).is_some()
                )
            }) else {
                return;
            };
            if input.events[..position]
                .iter()
                .any(editor_event_orders_input)
            {
                deferred = input.events.split_off(position);
            } else if position + 1 < input.events.len() {
                deferred = input.events.split_off(position + 1);
            }
        });
        if !deferred.is_empty() {
            self.defer_input_events(deferred);
            ui.ctx().request_repaint();
        }
    }

    fn take_native_text_clipboard_action(
        &mut self,
        ui: &egui::Ui,
        editor_focused: bool,
    ) -> Option<NativeClipboardAction> {
        if !editor_focused {
            return None;
        }
        let composition_active = self.text_ime_composition.is_some();
        let mut deferred = Vec::new();
        let action = ui.input_mut(|input| {
            let (position, action) =
                input
                    .events
                    .iter()
                    .enumerate()
                    .find_map(|(position, event)| {
                        let action = match event {
                            egui::Event::Copy => NativeClipboardAction::Copy,
                            egui::Event::Cut => NativeClipboardAction::Cut,
                            _ => return None,
                        };
                        Some((position, action))
                    })?;
            if input.events[..position]
                .iter()
                .any(editor_event_orders_input)
            {
                deferred = input.events.split_off(position);
                return None;
            }
            input.events.remove(position);
            deferred = input.events.split_off(position);
            // The widget selects its transient pre-edit range, so native Copy
            // or Cut would otherwise publish or mutate bytes that have not
            // reached authoritative document state. Consume the action while
            // retaining its ordered suffix until composition terminates.
            (!composition_active).then_some(action)
        });
        if !deferred.is_empty() {
            self.defer_input_events(deferred);
            ui.ctx().request_repaint();
        }
        action
    }

    fn collect_input_shortcut(
        &mut self,
        ui: &egui::Ui,
        document_shortcuts_enabled: bool,
        go_to_line_shortcut_enabled: bool,
    ) -> Option<InputShortcut> {
        let mut deferred = Vec::new();
        let operating_system = ui.ctx().os();
        let command = ui.input_mut(|input| {
            let (position, command) =
                input
                    .events
                    .iter()
                    .enumerate()
                    .find_map(|(position, event)| {
                        input_shortcut_for_event(
                            event,
                            operating_system,
                            document_shortcuts_enabled,
                            go_to_line_shortcut_enabled,
                        )
                        .map(|command| (position, command))
                    })?;
            if input.events[..position]
                .iter()
                .any(editor_event_orders_input)
            {
                deferred = input.events.split_off(position);
                return None;
            }
            input.events.remove(position);
            deferred = input.events.split_off(position);
            Some(command)
        });
        if !deferred.is_empty() {
            self.defer_input_events(deferred);
            ui.ctx().request_repaint();
        }
        command
    }

    fn execute_input_shortcut(
        &mut self,
        shortcut: Option<InputShortcut>,
        commands_enabled: bool,
        context: &egui::Context,
        parent: Option<&eframe::Frame>,
    ) -> bool {
        if !commands_enabled {
            return false;
        }
        match shortcut {
            Some(InputShortcut::File(command)) => {
                self.execute_file_command(command, context, parent);
            }
            Some(InputShortcut::Edit(command)) => {
                self.execute_edit_command(command, context);
                return true;
            }
            Some(InputShortcut::View(command)) => {
                self.execute_view_command(command, context);
                self.apply_pending_document_view();
            }
            None => {}
        }
        false
    }

    fn execute_file_command(
        &mut self,
        command: FileCommand,
        ctx: &egui::Context,
        parent: Option<&eframe::Frame>,
    ) {
        match command {
            FileCommand::New => self.request_new_document(ctx),
            FileCommand::Open => self.request_open_with(ctx, parent),
            FileCommand::Reload => self.request_reload(ctx),
            FileCommand::Save => self.do_save_with(parent),
            FileCommand::SaveAs => self.do_save_as(parent),
            FileCommand::Quit => self.request_close(ctx),
        }
    }

    fn execute_edit_command(&mut self, command: EditCommand, ctx: &egui::Context) {
        if matches!(command, EditCommand::Copy | EditCommand::Cut)
            && self.document_ime_composition_active()
        {
            // A pre-edit draft has no stable authoritative-source selection.
            // Consume every app-level route, including menu and logical-key
            // commands, until the composition commits or cancels.
            return;
        }
        match command {
            EditCommand::Find => {
                self.find_bar.open(false, &self.text, self.selection);
                return;
            }
            EditCommand::FindNext => {
                if !self.find_bar.has_query() {
                    self.find_bar.open(false, &self.text, self.selection);
                    return;
                }
                self.execute_find_navigation(SearchDirection::Next);
                return;
            }
            EditCommand::FindPrevious => {
                if !self.find_bar.has_query() {
                    self.find_bar.open(false, &self.text, self.selection);
                    return;
                }
                self.execute_find_navigation(SearchDirection::Previous);
                return;
            }
            EditCommand::Replace => {
                self.find_bar.open(true, &self.text, self.selection);
                return;
            }
            EditCommand::GoToLine => {
                let (current_line, _) = caret_line_column(&self.text, self.selection.active());
                self.go_to_line.open(current_line);
                return;
            }
            EditCommand::SelectAll => {
                self.selection = Selection::new(0, self.text.len());
                self.pending_selection_restore = Some(self.selection);
                self.preserve_focus_on_selection_restore = false;
                return;
            }
            EditCommand::Copy => {
                self.clipboard_copy(ctx);
                return;
            }
            EditCommand::Cut => {
                self.clipboard_cut(ctx);
                return;
            }
            EditCommand::Paste => {
                self.clipboard_paste(ctx);
                return;
            }
            EditCommand::Undo | EditCommand::Redo => {}
        }
        let result = match command {
            EditCommand::Undo => self.history.undo(&mut self.document),
            EditCommand::Redo => self.history.redo(&mut self.document),
            EditCommand::Find
            | EditCommand::FindNext
            | EditCommand::FindPrevious
            | EditCommand::Replace
            | EditCommand::GoToLine
            | EditCommand::SelectAll
            | EditCommand::Cut
            | EditCommand::Copy
            | EditCommand::Paste => return,
        };
        match result {
            Ok(Some(outcome)) => self.synchronize_after_history(outcome),
            Ok(None) => {}
            Err(error) => {
                self.restore_editor_after_failed_change(&error);
                self.history.reset(self.document.revision());
            }
        }
    }

    fn execute_view_command(&mut self, request: ViewCommandRequest, ctx: &egui::Context) {
        let ViewCommandRequest { command, focus } = request;
        match command {
            ViewCommand::ToggleWordWrap
                if self.pending_document_view.unwrap_or(self.view) == DocumentView::Text =>
            {
                self.text_wrap.toggle();
            }
            ViewCommand::ToggleWordWrap => return,
            ViewCommand::ToggleDocumentView => {
                let effective_view = self.pending_document_view.unwrap_or(self.view);
                let next = match effective_view {
                    DocumentView::Text => DocumentView::Markdown,
                    DocumentView::Markdown => DocumentView::Text,
                };
                self.request_document_view(next);
                return;
            }
            ViewCommand::ToggleFullscreen => {
                let is_fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!is_fullscreen));
            }
            ViewCommand::ZoomIn => {
                let _ = self.editor_zoom.zoom_in();
            }
            ViewCommand::ZoomOut => {
                let _ = self.editor_zoom.zoom_out();
            }
            ViewCommand::ResetZoom => {
                let _ = self.editor_zoom.reset();
            }
        }
        if focus == ViewCommandFocus::RestoreDocument {
            self.pending_selection_restore = Some(self.selection);
            self.preserve_focus_on_selection_restore = false;
        }
    }

    fn synchronize_after_history(&mut self, outcome: HistoryApplyOutcome) {
        debug_assert_eq!(outcome.revision(), self.document.revision());
        self.text = String::from(self.document.rope());
        self.selection = outcome.selection();
        self.synchronize_crash_recovery();
        self.markdown_editor.reset();
        self.pending_selection_restore = Some(self.selection);
        self.markdown_issue_cache = None;
        if self.view == DocumentView::Markdown
            && let Some(limit) = markdown_projection_limit(&self.text)
        {
            self.view = DocumentView::Text;
            self.error_msg = Some(markdown_limit_message(self.text.len(), limit));
        }
    }

    fn execute_find_navigation(&mut self, direction: SearchDirection) {
        let search = match self
            .find_bar
            .prepared_search(self.document.revision(), &self.text)
        {
            Ok(search) => search,
            Err(error) => {
                self.error_msg = Some(format!(
                    "Find could not run: {error}. The document was not changed."
                ));
                return;
            }
        };
        let selected = self.selection.ordered_range();
        let position = match (direction, search.matches_range(&self.text, selected)) {
            (SearchDirection::Next, true) => selected.end(),
            (SearchDirection::Previous, true) => selected.start(),
            (SearchDirection::Next | SearchDirection::Previous, false) => self.selection.active(),
        };
        let Some(navigation) = search.navigate(&self.text, position, direction) else {
            return;
        };
        let range = navigation.range();
        self.selection = Selection::new(range.start(), range.end());
        self.pending_selection_restore = Some(self.selection);
        self.preserve_focus_on_selection_restore = true;
        self.find_bar.record_navigation(navigation);
    }

    fn execute_find_bar_action(&mut self, action: FindBarAction, observed_at: EditTimestamp) {
        match action {
            FindBarAction::Close => {
                self.pending_selection_restore = Some(self.selection);
                self.preserve_focus_on_selection_restore = false;
            }
            FindBarAction::Next => self.execute_find_navigation(SearchDirection::Next),
            FindBarAction::Previous => self.execute_find_navigation(SearchDirection::Previous),
            FindBarAction::Replace => self.replace_selected_match(observed_at),
            FindBarAction::ReplaceAll => self.replace_all_matches(observed_at),
        }
    }

    fn replace_selected_match(&mut self, observed_at: EditTimestamp) {
        let search = match self
            .find_bar
            .prepared_search(self.document.revision(), &self.text)
        {
            Ok(search) => search,
            Err(error) => {
                self.error_msg = Some(format!(
                    "Replace could not run: {error}. The document was not changed."
                ));
                return;
            }
        };
        let range = self.selection.ordered_range();
        if !search.matches_range(&self.text, range) {
            return;
        }
        let replacement = self.find_bar.replacement().to_owned();
        if self.text.get(range.start()..range.end()) == Some(replacement.as_str()) {
            self.find_bar
                .record_replacements(0, self.document.revision());
            return;
        }
        let maximum = self.interactive_text_maximum();
        let Some(projected) =
            projected_replacement_length(self.text.len(), range, replacement.len())
        else {
            self.error_msg = Some(
                "Replace could not calculate a bounded result. The document was not changed."
                    .to_owned(),
            );
            return;
        };
        if projected > maximum {
            self.error_msg = Some(format!(
                "Replace would create {projected} bytes; the maximum is {maximum} bytes. The document was not changed."
            ));
            return;
        }
        let Some(selection_end) = range.start().checked_add(replacement.len()) else {
            self.error_msg = Some(
                "Replace could not calculate a valid selection. The document was not changed."
                    .to_owned(),
            );
            return;
        };
        self.text
            .replace_range(range.start()..range.end(), &replacement);
        let revision_before = self.document.revision();
        self.record_editor_change(EditorFrameOutcome {
            changed: true,
            selection: Selection::caret(selection_end),
            origin: EditOrigin::Replace,
            observed_at,
        });
        if self.document.revision() != revision_before {
            self.synchronize_after_external_edit();
            self.find_bar
                .record_replacements(1, self.document.revision());
        }
    }

    fn replace_all_matches(&mut self, observed_at: EditTimestamp) {
        let search = match self
            .find_bar
            .prepared_search(self.document.revision(), &self.text)
        {
            Ok(search) => search,
            Err(error) => {
                self.error_msg = Some(format!(
                    "Replace All could not run: {error}. The document was not changed."
                ));
                return;
            }
        };
        let replace_scope = self.find_bar.replace_scope();
        let scope = match replace_scope {
            ReplaceScope::Selection => self.selection.ordered_range(),
            ReplaceScope::Document => TextRange::new(0, self.text.len()),
        };
        if scope.start() == scope.end() {
            return;
        }
        let replacement = self.find_bar.replacement().to_owned();
        let plan = match search.replace_all_plan(
            &self.text,
            scope,
            &replacement,
            self.interactive_text_maximum(),
        ) {
            Ok(Some(plan)) => plan,
            Ok(None) => return,
            Err(error) => {
                self.error_msg = Some(format!(
                    "Replace All could not run: {error}. The document was not changed."
                ));
                return;
            }
        };
        if plan.edits().is_empty() {
            self.find_bar
                .record_replacements(0, self.document.revision());
            return;
        }
        let replacement_count = plan.replacement_count();
        let Some(scope_end) = scope.start().checked_add(plan.scoped_text().len()) else {
            self.error_msg = Some(
                "Replace All could not calculate a valid selection. The document was not changed."
                    .to_owned(),
            );
            return;
        };
        let selection_was_forward = self.selection.anchor() <= self.selection.active();
        let preserved_active = self.selection.active();
        self.text
            .replace_range(scope.start()..scope.end(), plan.scoped_text());
        let selection_after = match replace_scope {
            ReplaceScope::Selection if selection_was_forward => {
                Selection::new(scope.start(), scope_end)
            }
            ReplaceScope::Selection => Selection::new(scope_end, scope.start()),
            ReplaceScope::Document => {
                Selection::caret(byte_at_or_before(&self.text, preserved_active))
            }
        };
        let revision_before = self.document.revision();
        let transaction = EditTransaction::new(
            revision_before,
            plan.into_edits(),
            self.selection,
            selection_after,
            EditOrigin::Replace,
            observed_at,
        );
        self.record_editor_change_with(&transaction, Document::apply_transaction);
        if self.document.revision() != revision_before {
            self.synchronize_after_external_edit();
            self.find_bar
                .record_replacements(replacement_count, self.document.revision());
        }
    }

    fn synchronize_after_external_edit(&mut self) {
        self.markdown_editor.reset();
        self.pending_selection_restore = Some(self.selection);
        self.preserve_focus_on_selection_restore = true;
    }

    /// Returns the window title for the current session and document state.
    ///
    /// A session started by `noter update` names the update status it opened
    /// with, so an outside observer can tell that window apart from a blank
    /// editor. Dismissing the status returns the window to document titles.
    fn window_title(&self) -> String {
        if self.updates.names_the_window() {
            return format!("{UPDATE_WINDOW_TITLE} - Noter");
        }
        let dirty = if self.has_unsaved_state() { "*" } else { "" };
        self.document.path().map_or_else(
            || format!("Untitled{dirty} - Noter"),
            |path| {
                let file_name = path.file_name().unwrap_or_default().to_string_lossy();
                format!("{file_name}{dirty} - Noter")
            },
        )
    }

    /// Sends the window title only when it actually changes.
    ///
    /// Every viewport command requests a repaint, so sending an unchanged title
    /// each frame would hold the event loop awake and burn a core while the
    /// window sits idle.
    fn update_title(&mut self, ctx: &egui::Context) {
        let title = self.window_title();
        if self.sent_window_title.as_deref() == Some(title.as_str()) {
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
        self.sent_window_title = Some(title);
    }

    fn show_menu(
        &mut self,
        ui: &mut egui::Ui,
        file_command: &mut Option<FileCommand>,
        edit_command: &mut Option<EditCommand>,
        view_command: &mut Option<ViewCommandRequest>,
    ) {
        self.theme_menu.open_this_frame = false;
        self.theme_menu.hovered_this_frame = None;
        egui::Panel::top("menu_bar")
            .exact_size(MENU_BAR_HEIGHT)
            .show(ui, |ui| {
                let available = ui.available_rect_before_wrap();
                let expanded = available.width() >= EXPANDED_TOP_CONTROLS_MIN_WIDTH;
                let controls_width = if expanded {
                    EXPANDED_TOP_CONTROLS_WIDTH
                } else {
                    COMPACT_TOP_CONTROLS_WIDTH
                }
                .min(available.width());
                let split_x = available.max.x - controls_width;
                let menu_rect =
                    egui::Rect::from_min_max(available.min, egui::pos2(split_x, available.max.y));
                let controls_rect =
                    egui::Rect::from_min_max(egui::pos2(split_x, available.min.y), available.max);

                let mut menu_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(menu_rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                menu_ui.spacing_mut().item_spacing.x = MENU_ITEM_SPACING;
                egui::MenuBar::new().ui(&mut menu_ui, |ui| {
                    ui.menu_button("File", |ui| self.show_file_menu(ui, file_command));
                    if expanded {
                        ui.menu_button("Edit", |ui| self.show_edit_menu(ui, edit_command));
                        ui.menu_button("View", |ui| {
                            self.show_view_menu(ui, view_command);
                        });
                        ui.menu_button("Help", |ui| self.show_help_menu(ui));
                    } else {
                        ui.menu_button("More", |ui| {
                            ui.menu_button("Edit", |ui| self.show_edit_menu(ui, edit_command));
                            ui.menu_button("View", |ui| {
                                self.show_view_preferences(ui, view_command);
                            });
                            ui.menu_button("Help", |ui| self.show_help_menu(ui));
                        });
                    }
                });

                let mut controls_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(controls_rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                self.show_top_controls(&mut controls_ui, expanded);
            });
        self.finish_theme_menu_frame(ui.ctx());
    }

    fn show_top_controls(&mut self, ui: &mut egui::Ui, expanded: bool) {
        ui.spacing_mut().item_spacing.x = TOP_CONTROL_SPACING;
        let resolved = ui.ctx().theme();
        let compact_theme = self.active_theme_compact_label(resolved);
        if !expanded {
            self.show_document_mode_menu_button(ui);
            let theme_label = format!("Theme: {compact_theme}");
            self.show_theme_menu_button(ui, &theme_label);
            return;
        }

        ui.label(
            egui::RichText::new("Mode")
                .text_style(egui::TextStyle::Button)
                .weak(),
        );
        for view in [DocumentView::Text, DocumentView::Markdown] {
            let is_selected = self.view == view;
            let response = ui.add(
                egui::Button::selectable(is_selected, view.label())
                    .min_size(egui::vec2(DOCUMENT_VIEW_BUTTON_WIDTH, 28.0)),
            );
            response.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::Role::RadioButton,
                    true,
                    is_selected,
                    format!("{} Mode", view.label()),
                )
            });
            if response.clicked() {
                self.request_document_view(view);
            }
        }
        ui.separator();
        ui.label(
            egui::RichText::new("Theme")
                .text_style(egui::TextStyle::Button)
                .weak(),
        );
        self.show_theme_menu_button(ui, &compact_theme);
    }

    fn show_document_mode_menu_button(&mut self, ui: &mut egui::Ui) {
        let label = format!("Mode: {}", self.view.label());
        let response = ui
            .menu_button(&label, |ui| {
                ui.set_min_width(132.0);
                self.show_document_mode_choices(ui);
            })
            .response;
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, &label));
    }

    fn show_theme_menu_button(&mut self, ui: &mut egui::Ui, label: &str) {
        let full_label = self.active_theme_label(ui.ctx().theme());
        let response = ui
            .menu_button(label, |ui| {
                ui.set_min_width(220.0);
                self.show_theme_choices(ui);
            })
            .response;
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::ComboBox, true, format!("Theme: {full_label}"))
        });
        if matches!(
            self.theme_prefs.active_choice(ui.ctx().theme()),
            ThemeChoice::User(_)
        ) {
            response.on_hover_text(format!("Theme: {full_label}"));
        } else {
            response.on_hover_text("Choose the application theme");
        }
    }

    fn show_file_menu(&self, ui: &mut egui::Ui, command: &mut Option<FileCommand>) {
        for (index, candidate) in [
            FileCommand::New,
            FileCommand::Open,
            FileCommand::Reload,
            FileCommand::Save,
            FileCommand::SaveAs,
        ]
        .into_iter()
        .enumerate()
        {
            if index == 2 {
                ui.separator();
            }
            let mut button = egui::Button::new(candidate.label());
            if let Some(shortcut) = candidate.shortcut() {
                button = button
                    .shortcut_text(ui.ctx().format_shortcut(&shortcut))
                    .gap(MENU_SHORTCUT_GAP);
            }
            let enabled = self.file_command_enabled(candidate);
            let response = ui.add_enabled(enabled, button);
            if !enabled && candidate == FileCommand::Reload {
                response
                    .clone()
                    .on_disabled_hover_text("Available after this document has been saved");
            } else if !enabled
                && candidate == FileCommand::Save
                && self.conflict.blocks_ordinary_save()
            {
                response.clone().on_disabled_hover_text(
                    "Choose how to handle the external file change before ordinary Save",
                );
            } else if !enabled && matches!(candidate, FileCommand::Save | FileCommand::SaveAs) {
                response.clone().on_disabled_hover_text(
                    "Reconcile every uncertain save outcome before saving again",
                );
            }
            if response.clicked() {
                command.get_or_insert(candidate);
                ui.close();
            }
        }
        ui.separator();
        if ui.button(FileCommand::Quit.label()).clicked() {
            command.get_or_insert(FileCommand::Quit);
            ui.close();
        }
    }

    fn file_command_enabled(&self, command: FileCommand) -> bool {
        match command {
            FileCommand::Reload => self.document.path().is_some(),
            FileCommand::Save => !self.ordinary_save_is_blocked(),
            FileCommand::SaveAs => !self.save_is_blocked(),
            FileCommand::New | FileCommand::Open | FileCommand::Quit => true,
        }
    }

    fn show_edit_menu(&mut self, ui: &mut egui::Ui, command: &mut Option<EditCommand>) {
        for (index, candidate) in [
            EditCommand::Undo,
            EditCommand::Redo,
            EditCommand::Cut,
            EditCommand::Copy,
            EditCommand::Paste,
            EditCommand::SelectAll,
            EditCommand::Find,
            EditCommand::FindNext,
            EditCommand::FindPrevious,
            EditCommand::Replace,
            EditCommand::GoToLine,
        ]
        .into_iter()
        .enumerate()
        {
            if matches!(index, 2 | 5 | 6 | 10) {
                ui.separator();
            }
            let enabled = self.edit_command_enabled(candidate);
            let shortcut = candidate.shortcut(ui.ctx().os());
            let button = egui::Button::new(candidate.label())
                .shortcut_text(ui.ctx().format_shortcut(&shortcut))
                .gap(MENU_SHORTCUT_GAP);
            let response = ui.add_enabled(enabled, button);
            if !enabled && candidate == EditCommand::GoToLine {
                response
                    .clone()
                    .on_disabled_hover_text("Available in Text Mode");
            }
            if response.clicked() {
                command.get_or_insert(candidate);
                ui.close();
            }
        }
        ui.separator();
        if ui.button("Format Markdown...").clicked() {
            self.open_format_markdown_preview();
            ui.close();
        }
    }

    fn edit_command_enabled(&self, command: EditCommand) -> bool {
        match command {
            EditCommand::Undo => self.history.can_undo(),
            EditCommand::Redo => self.history.can_redo(),
            EditCommand::Cut | EditCommand::Copy => {
                self.selection.anchor() != self.selection.active()
            }
            EditCommand::GoToLine => self.view == DocumentView::Text,
            EditCommand::Paste
            | EditCommand::SelectAll
            | EditCommand::Find
            | EditCommand::FindNext
            | EditCommand::FindPrevious
            | EditCommand::Replace => true,
        }
    }

    fn selected_source_text(&self) -> String {
        let range = self.selection.ordered_range();
        let start = range.start().min(self.text.len());
        let end = range.end().min(self.text.len());
        if start > end || !self.text.is_char_boundary(start) || !self.text.is_char_boundary(end) {
            return String::new();
        }
        self.text[start..end].to_owned()
    }

    fn clipboard_copy(&self, ctx: &egui::Context) {
        let selected = self.selected_source_text();
        if selected.is_empty() {
            return;
        }
        ctx.copy_text(selected);
    }

    fn clipboard_cut(&mut self, ctx: &egui::Context) {
        let selected = self.selected_source_text();
        if selected.is_empty() {
            return;
        }
        ctx.copy_text(selected);
        self.replace_selection_with("", EditOrigin::Programmatic);
    }

    fn clipboard_paste(&mut self, ctx: &egui::Context) {
        // System paste arrives as Event::Paste in the same input frame as Ctrl+V.
        // Menu Paste without an OS event cannot invent clipboard bytes; request
        // a platform paste so the next frame can deliver Event::Paste when the
        // integration supports it, and apply any paste event already present.
        let payload = ctx.input(|input| {
            input.events.iter().rev().find_map(|event| {
                if let egui::Event::Paste(text) = event {
                    Some(text.clone())
                } else {
                    None
                }
            })
        });
        if let Some(text) = payload.filter(|text| !text.is_empty()) {
            self.replace_selection_with(&text, EditOrigin::Paste);
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
    }

    fn replace_selection_with(&mut self, replacement: &str, origin: EditOrigin) {
        if self.view == DocumentView::Text {
            self.replace_text_selection_with_projection(replacement, origin);
            return;
        }
        let range = self.selection.ordered_range();
        let start = range.start().min(self.text.len());
        let end = range.end().min(self.text.len());
        if start > end || !self.text.is_char_boundary(start) || !self.text.is_char_boundary(end) {
            return;
        }
        let mut next = String::with_capacity(self.text.len() - (end - start) + replacement.len());
        next.push_str(&self.text[..start]);
        next.push_str(replacement);
        next.push_str(&self.text[end..]);
        let caret = start + replacement.len();
        if !next.is_char_boundary(caret) {
            return;
        }
        let after = Selection::caret(caret);
        let observed_at = EditTimestamp::new(std::time::Duration::from_secs(0));
        self.text = next;
        self.record_editor_change(EditorFrameOutcome {
            changed: true,
            selection: after,
            origin,
            observed_at,
        });
    }

    fn replace_text_selection_with_projection(&mut self, replacement: &str, origin: EditOrigin) {
        let maximum = self.interactive_text_maximum();
        let insertion_context = LineEndingProfile::detect(&self.text).full_insertion_context();
        let mut next = self.text.clone();
        let Some((selection_after, was_limited)) = (|| {
            let mut buffer = ProjectedTextBuffer::new(&mut next, maximum, insertion_context);
            let cursor_range = buffer.selection_to_display(self.selection)?;
            let mut cursor = buffer.delete_selected(&cursor_range);
            buffer.insert_text_at(&mut cursor, replacement, usize::MAX);
            let selection_after =
                buffer.selection_to_source(egui::text::CCursorRange::one(cursor))?;
            Some((selection_after, buffer.was_limited()))
        })() else {
            return;
        };
        if was_limited {
            self.error_msg = Some(format!(
                "{TEXT_INPUT_LIMIT_PREFIX} {maximum}-byte safety limit. Text within the remaining budget was preserved."
            ));
        }
        if next == self.text {
            return;
        }
        self.text = next;
        self.record_editor_change(EditorFrameOutcome {
            changed: true,
            selection: selection_after,
            origin,
            observed_at: EditTimestamp::default(),
        });
        self.pending_selection_restore = Some(self.selection);
        self.preserve_focus_on_selection_restore = false;
    }

    fn show_view_menu(&mut self, ui: &mut egui::Ui, command: &mut Option<ViewCommandRequest>) {
        ui.label("Mode");
        self.show_document_mode_choices(ui);
        ui.separator();
        ui.label("Theme");
        self.show_theme_choices(ui);
        ui.separator();
        self.show_view_preferences(ui, command);
    }

    fn show_view_preferences(
        &mut self,
        ui: &mut egui::Ui,
        command: &mut Option<ViewCommandRequest>,
    ) {
        let mut wrap_button = egui::Button::selectable(
            self.text_wrap.is_wrapped(),
            ViewCommand::ToggleWordWrap.label(),
        );
        wrap_button = wrap_button
            .shortcut_text(
                ui.ctx()
                    .format_shortcut(&ViewCommand::ToggleWordWrap.shortcut()),
            )
            .gap(MENU_SHORTCUT_GAP);
        let wrap = ui.add_enabled(self.view == DocumentView::Text, wrap_button);
        if self.view != DocumentView::Text {
            wrap.clone()
                .on_disabled_hover_text("Markdown Mode wraps formatted content by design");
        }
        if wrap.clicked() {
            command.get_or_insert(ViewCommandRequest::restore_document(
                ViewCommand::ToggleWordWrap,
            ));
            ui.close();
        }
        let is_fullscreen = ui.ctx().input(|i| i.viewport().fullscreen.unwrap_or(false));
        let mut fs_button =
            egui::Button::selectable(is_fullscreen, ViewCommand::ToggleFullscreen.label());
        fs_button = fs_button
            .shortcut_text(
                ui.ctx()
                    .format_shortcut(&ViewCommand::ToggleFullscreen.shortcut()),
            )
            .gap(MENU_SHORTCUT_GAP);
        if ui.add(fs_button).clicked() {
            command.get_or_insert(ViewCommandRequest::restore_document(
                ViewCommand::ToggleFullscreen,
            ));
            ui.close();
        }
        ui.menu_button(format!("Zoom: {}%", self.editor_zoom.percent()), |ui| {
            for candidate in [
                ViewCommand::ZoomIn,
                ViewCommand::ZoomOut,
                ViewCommand::ResetZoom,
            ] {
                let mut button = egui::Button::new(candidate.label());
                button = button
                    .shortcut_text(ui.ctx().format_shortcut(&candidate.shortcut()))
                    .gap(MENU_SHORTCUT_GAP);
                let enabled = self.view_command_enabled(candidate);
                let response = ui.add_enabled(enabled, button);
                if !enabled {
                    response.clone().on_disabled_hover_text(match candidate {
                        ViewCommand::ZoomIn => "Already at maximum zoom",
                        ViewCommand::ZoomOut => "Already at minimum zoom",
                        _ => "The current zoom is already 100%",
                    });
                }
                if response.clicked() {
                    command.get_or_insert(ViewCommandRequest::restore_document(candidate));
                    ui.close();
                }
            }
        });
        ui.separator();
        let diag_button = egui::Button::selectable(
            self.markdown_quality_ui.diagnostics_open,
            "Markdown Diagnostics...",
        );
        if ui.add(diag_button).clicked() {
            self.markdown_quality_ui.diagnostics_open = !self.markdown_quality_ui.diagnostics_open;
            if self.markdown_quality_ui.diagnostics_open {
                self.refresh_markdown_diagnostics(ui.ctx());
            }
            ui.close();
        }
    }

    const fn view_command_enabled(&self, command: ViewCommand) -> bool {
        match command {
            ViewCommand::ZoomIn => self.editor_zoom.can_zoom_in(),
            ViewCommand::ZoomOut => self.editor_zoom.can_zoom_out(),
            ViewCommand::ResetZoom => self.editor_zoom.percent() != 100,
            ViewCommand::ToggleWordWrap
            | ViewCommand::ToggleDocumentView
            | ViewCommand::ToggleFullscreen => true,
        }
    }

    fn show_document_mode_choices(&mut self, ui: &mut egui::Ui) {
        for view in [DocumentView::Text, DocumentView::Markdown] {
            if ui
                .selectable_label(self.view == view, view.label())
                .clicked()
            {
                self.request_document_view(view);
                ui.close();
            }
        }
    }

    fn select_document_view(&mut self, view: DocumentView) {
        self.pending_document_view = None;
        if view == DocumentView::Markdown
            && let Some(limit) = markdown_projection_limit(&self.text)
        {
            self.error_msg = Some(markdown_limit_message(self.text.len(), limit));
            return;
        }
        if view == DocumentView::Markdown
            && !MarkdownEditor::can_restore_source_selection(&self.text, self.selection)
        {
            self.pending_selection_restore = Some(self.selection);
            self.error_msg = Some(
                "Markdown Mode could not map the current selection to exact UTF-8 source boundaries, so Noter kept Text Mode and preserved the selection."
                    .to_owned(),
            );
            return;
        }
        if self.view != view {
            self.view = view;
            if view != DocumentView::Text {
                self.go_to_line.reset();
            }
            self.markdown_editor.reset();
            self.pending_selection_restore = Some(self.selection);
        }
    }

    fn request_document_view(&mut self, view: DocumentView) {
        self.pending_document_view = (self.view != view).then_some(view);
    }

    fn apply_pending_document_view(&mut self) {
        if let Some(view) = self.pending_document_view.take() {
            self.select_document_view(view);
        }
    }

    fn refresh_linux_desktop_session(&mut self, ctx: &egui::Context) {
        if !cfg!(target_os = "linux") || self.desktop_session.hold_session {
            return;
        }
        self.finish_text_scale_probe(ctx);
        let (now, focus_regained, focused) = ctx.input(|input| {
            let visible = input.viewport().visible().unwrap_or(true);
            (
                input.time,
                input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::WindowFocused(true))),
                visible && input.viewport().focused.unwrap_or(false),
            )
        });
        if !focused {
            return;
        }
        let due = focus_regained
            || self
                .desktop_session
                .last_probe_at
                .is_none_or(|last| now - last >= DESKTOP_PROBE_INTERVAL_SECS);
        ctx.request_repaint_after(Duration::from_secs_f64(DESKTOP_PROBE_INTERVAL_SECS));
        if !due {
            return;
        }
        self.desktop_session.last_probe_at = Some(now);
        if self.uses_omarchy_session() {
            self.refresh_session_palette(ctx, false);
        }
        self.start_text_scale_probe(ctx);
    }

    fn finish_text_scale_probe(&mut self, ctx: &egui::Context) {
        let Some(receiver) = self.desktop_session.text_scale_probe.take() else {
            return;
        };
        match receiver.try_recv() {
            Ok(Some(factor)) => self.apply_desktop_text_scale(ctx, factor),
            Ok(None) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.desktop_session.text_scale_probe = Some(receiver);
            }
        }
    }

    fn apply_desktop_text_scale(&mut self, ctx: &egui::Context, factor: f32) {
        if self.desktop_session.text_scale.to_bits() == factor.to_bits() {
            return;
        }
        self.desktop_session.text_scale = factor;
        ctx.set_zoom_factor(factor);
    }

    fn start_text_scale_probe(&mut self, ctx: &egui::Context) {
        if self.desktop_session.text_scale_probe.is_some() {
            return;
        }
        let (sender, receiver) = std::sync::mpsc::channel();
        let context = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("noter-text-scale".to_owned())
            .spawn(move || {
                let value = desktop_session::read_desktop_text_scale();
                let _ = sender.send(value);
                context.request_repaint();
            });
        if spawned.is_ok() {
            self.desktop_session.text_scale_probe = Some(receiver);
        }
    }

    fn refresh_session_palette(&mut self, ctx: &egui::Context, force: bool) {
        let Some(path) = desktop_session::default_omarchy_colors_path() else {
            self.omarchy_colors = None;
            if force || self.desktop_session.palette_applied {
                self.apply_active_themes(ctx);
            }
            self.desktop_session.palette_applied = false;
            self.desktop_session.palette_stamp = None;
            return;
        };
        let stamp = desktop_session::palette_stamp(&path);
        if !force && self.desktop_session.palette_stamp == Some(stamp) {
            return;
        }
        self.desktop_session.palette_stamp = Some(stamp);
        if let Some(colors) = desktop_session::read_session_palette(&path) {
            self.omarchy_colors = Some(colors);
            if self.theme_prefs.uses_omarchy() {
                self.apply_active_themes(ctx);
            } else if let Some(colors) = &self.omarchy_colors {
                theme::apply_session_palette(ctx, colors);
            }
            self.desktop_session.palette_applied = true;
            return;
        }
        self.omarchy_colors = None;
        if force || self.desktop_session.palette_applied {
            self.apply_active_themes(ctx);
        }
        self.desktop_session.palette_applied = false;
    }

    fn show_help_menu(&mut self, ui: &mut egui::Ui) {
        if ui.button("Check for Updates...").clicked() {
            self.open_updates();
            ui.close();
        }
        ui.separator();
        if ui.button("About Noter").clicked() {
            self.open_about();
            ui.close();
        }
    }

    const fn open_about(&mut self) {
        self.about_open = true;
    }

    const fn open_updates(&mut self) {
        self.updates = UpdateStatusState::Open;
    }

    fn show_about(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }

        let mut open = self.about_open;
        let mut close =
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        egui::Window::new("About Noter")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.heading("Noter");
                ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
                ui.label(ABOUT_SUMMARY);
                ui.separator();
                ui.label(ABOUT_MARKDOWN_STATUS);
                ui.label(ABOUT_PRIVACY);
                ui.label(ABOUT_LINK_BEHAVIOR);
                ui.hyperlink_to("Project repository", env!("CARGO_PKG_REPOSITORY"));
                ui.separator();
                if ui.button("Close").clicked() {
                    close = true;
                }
            });
        self.about_open = dialog_remains_open(open, close);
        if !self.about_open {
            self.pending_selection_restore = Some(self.selection);
            self.preserve_focus_on_selection_restore = false;
        }
    }

    fn poll_update_action(&mut self) {
        match &self.update_action {
            UpdateActionState::Checking(receiver) => match receiver.try_recv() {
                Ok(Ok(report)) => self.update_action = UpdateActionState::Ready(report),
                Ok(Err(error)) => self.update_action = UpdateActionState::Failed(error),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.update_action =
                        UpdateActionState::Failed("Update check stopped unexpectedly.".to_owned());
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            },
            UpdateActionState::Installing(receiver) => match receiver.try_recv() {
                Ok(Ok(summary)) => self.update_action = UpdateActionState::Installed(summary),
                Ok(Err(error)) => self.update_action = UpdateActionState::Failed(error),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.update_action = UpdateActionState::Failed(
                        "Update stopped unexpectedly. Check the installed version before retrying."
                            .to_owned(),
                    );
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            },
            UpdateActionState::Idle
            | UpdateActionState::Ready(_)
            | UpdateActionState::ConfirmInstall(_)
            | UpdateActionState::Installed(_)
            | UpdateActionState::Failed(_) => {}
        }
    }

    fn start_explicit_update_check(&mut self, ctx: &egui::Context) {
        let (sender, receiver) = std::sync::mpsc::channel();
        let context = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("noter-update-check".to_owned())
            .spawn(move || {
                let result = updater::check_for_updates();
                let _ = sender.send(result);
                context.request_repaint();
            });
        match spawned {
            Ok(_) => self.update_action = UpdateActionState::Checking(receiver),
            Err(error) => {
                self.update_action =
                    UpdateActionState::Failed(format!("Could not start update check: {error}"));
            }
        }
    }

    fn start_confirmed_update_install(&mut self, report: UpdateCheckReport, ctx: &egui::Context) {
        if self.has_unsaved_state() {
            self.update_action = UpdateActionState::Failed(
                "Save or discard unsaved changes before installing an update.".to_owned(),
            );
            return;
        }
        let (sender, receiver) = std::sync::mpsc::channel();
        let context = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("noter-update-install".to_owned())
            .spawn(move || {
                let result = updater::install_verified_update(&report);
                let _ = sender.send(result);
                context.request_repaint();
            });
        match spawned {
            Ok(_) => self.update_action = UpdateActionState::Installing(receiver),
            Err(error) => {
                self.update_action =
                    UpdateActionState::Failed(format!("Could not start update install: {error}"));
            }
        }
    }

    fn show_updates(&mut self, ctx: &egui::Context) {
        if !self.updates.is_open() {
            return;
        }
        self.poll_update_action();

        let mut open = true;
        let mut close = false;
        let mut next_intent: Option<UpdateUiIntent> = None;
        let document_dirty = self.has_unsaved_state();
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            match &self.update_action {
                UpdateActionState::ConfirmInstall(report) => {
                    next_intent = Some(UpdateUiIntent::CancelConfirm(report.clone()));
                }
                UpdateActionState::Installing(_) => {}
                _ => close = true,
            }
        }

        egui::Window::new("Noter Updates")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.heading("Update status");
                ui.label(format!("Running version: {}", env!("CARGO_PKG_VERSION")));
                ui.label(UPDATE_STATUS);
                ui.separator();

                next_intent = show_update_action_body(ui, &self.update_action, document_dirty);

                ui.separator();
                ui.label("The releases page opens only when you select this link.");
                ui.hyperlink_to("Open Noter releases", RELEASES_URL);
                ui.separator();
                if ui.button("Close").clicked() {
                    close = true;
                }
            });

        match next_intent {
            Some(UpdateUiIntent::TriggerCheck) => self.start_explicit_update_check(ctx),
            Some(UpdateUiIntent::RequestConfirm(report)) => {
                self.update_action = UpdateActionState::ConfirmInstall(report);
            }
            Some(UpdateUiIntent::CancelConfirm(report)) => {
                self.update_action = UpdateActionState::Ready(report);
            }
            Some(UpdateUiIntent::ConfirmInstall(report)) => {
                self.start_confirmed_update_install(report, ctx);
            }
            None => {}
        }

        if !dialog_remains_open(open, close) {
            self.updates = UpdateStatusState::Closed;
            self.pending_selection_restore = Some(self.selection);
            self.preserve_focus_on_selection_restore = false;
        }
    }

    fn show_unsaved_changes_confirmation(
        &mut self,
        ctx: &egui::Context,
        parent: Option<&eframe::Frame>,
    ) {
        let Some(action) = self.lifecycle.pending_intent() else {
            return;
        };
        if self.pending_hard_link_save.is_some() {
            return;
        }

        let document_name = self.document.path().map_or_else(
            || "Untitled".to_owned(),
            |path| {
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            },
        );
        let mut save = false;
        let mut discard = false;
        let mut cancel = false;
        let mut reconcile = None;
        let save_is_blocked = self.pending_abandon_save_is_blocked();
        let save_recoveries = &self.save_recoveries;

        let response =
            egui::Modal::new(egui::Id::unique("unsaved-changes-confirmation")).show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.set_max_width(560.0);
                ui.heading("Save changes?");
                ui.label(format!("{document_name} has unsaved changes."));
                ui.label(pending_abandon_prompt(action));
                if !save_recoveries.is_empty() {
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .max_height(144.0)
                        .show(ui, |ui| {
                            reconcile = show_save_recovery_records(ui, save_recoveries, false);
                        });
                    ui.label(UNCERTAIN_SAVE_ABANDON_GUIDANCE);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    let disabled_save_hint = if self.save_is_blocked() {
                        "Ordinary Save is blocked until the uncertain save state is reconciled"
                    } else {
                        "Ordinary Save is blocked until the external file change is resolved"
                    };
                    save = ui
                        .add_enabled(
                            !save_is_blocked,
                            egui::Button::new(egui::RichText::new("Save").strong()),
                        )
                        .on_disabled_hover_text(disabled_save_hint)
                        .clicked();
                    discard = ui.button("Discard Changes").clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });

        if let Some(index) = reconcile {
            self.pending_recovery_reconciliation = Some(index);
        } else if save {
            self.save_pending_abandon_with(ctx, parent);
        } else if discard {
            self.discard_pending_abandon_with(ctx, parent);
        } else if cancel || response.should_close() {
            self.cancel_pending_abandon();
        }
    }

    fn retained_siblings_status_label(count: usize, inspection_only: bool) -> String {
        if inspection_only {
            if count == 1 {
                "Retained sibling (1)".to_owned()
            } else {
                format!("Retained siblings ({count})")
            }
        } else if count == 1 {
            "Remove verified sibling".to_owned()
        } else {
            format!("Remove verified siblings ({count})")
        }
    }

    fn render_retained_sibling_list(&self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.retained_save_siblings.is_empty() {
            return;
        }
        egui::ScrollArea::vertical()
            .max_height(180.0)
            .show(ui, |ui| {
                for (index, sibling) in self.retained_save_siblings.iter().enumerate() {
                    let path = sibling.path();
                    let raw_name = path.file_name().map_or_else(
                        || path.display().to_string(),
                        |name| name.to_string_lossy().into_owned(),
                    );
                    let display_name = escape_terminal_text(&raw_name);
                    let full_hover = escape_terminal_text(&path.display().to_string());
                    ui.push_id(index, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(display_name).on_hover_text(full_hover);
                            if ui.button("Copy path").clicked() {
                                ctx.copy_text(recovery_path_clipboard_text(path));
                            }
                        });
                    });
                }
            });
    }

    fn show_retained_sibling_removal(&mut self, ctx: &egui::Context) {
        self.show_retained_sibling_removal_with_policy(ctx, cfg!(not(windows)));
    }

    fn show_retained_sibling_removal_with_policy(
        &mut self,
        ctx: &egui::Context,
        inspection_only: bool,
    ) {
        let mut confirm = false;
        let mut close = false;
        let result = match &self.confirm_retained_sibling_removal {
            Some(RetainedSiblingPrompt::Result(message)) => Some(message.clone()),
            _ => None,
        };
        let response = egui::Modal::new(egui::Id::unique("retained-sibling-removal")).show(ctx, |ui| {
            ui.set_min_width(440.0);
            if inspection_only {
                ui.heading("Retained save siblings");
                ui.label(
                    "These temporary save files hold earlier versions kept when an atomic replace could not remove the staging file. Your saved document committed separately.",
                );
                ui.label(
                    "Because this platform cannot safely unlink an open file by verified handle, Noter keeps these files instead of deleting by filename.",
                );
                ui.label(
                    "Inspect each listed file in the destination folder and remove it manually once you confirm you no longer need the older copy.",
                );
                self.render_retained_sibling_list(ui, ctx);
                ui.separator();
                close = ui.button("Close").clicked();
                return;
            }
            ui.heading("Remove verified retained sibling");
            if let Some(message) = &result {
                ui.label(message);
                self.render_retained_sibling_list(ui, ctx);
                close = ui.button("Close").clicked();
            } else {
                ui.label(
                    "This removes a retained save sibling only when its path still names the same single-link file. A replaced name is left untouched.",
                );
                ui.label(
                    "On systems that cannot delete an open file by handle, Noter keeps the file.",
                );
                self.render_retained_sibling_list(ui, ctx);
                ui.separator();
                ui.horizontal(|ui| {
                    close = ui.button("Cancel").clicked();
                    confirm = ui.button("Remove Verified Sibling").clicked();
                });
            }
        });
        if confirm && !inspection_only {
            self.run_retained_sibling_removal();
        } else if close || response.should_close() {
            self.confirm_retained_sibling_removal = None;
        }
    }

    fn run_retained_sibling_removal(&mut self) {
        let (count, remaining) = remove_verified_retained_siblings(&self.retained_save_siblings);
        self.retained_save_siblings = remaining;
        self.confirm_retained_sibling_removal = Some(RetainedSiblingPrompt::Result(
            retained_sibling_removal_message(count),
        ));
    }

    fn show_hard_link_confirmation(&mut self, ctx: &egui::Context, parent: Option<&eframe::Frame>) {
        let Some(pending) = self.pending_hard_link_save.as_ref() else {
            return;
        };
        let link_count = pending.link_count();
        let mut confirm = false;
        let mut cancel = false;

        let response = egui::Modal::new(egui::Id::unique("hard-link-save-confirmation")).show(
            ctx,
            |ui| {
                ui.set_min_width(440.0);
                ui.heading("Confirm hard-link replacement");
                ui.label(format!(
                    "This file has {link_count} directory entries that currently share the same bytes."
                ));
                ui.label(
                    "Replacing this entry will save here only. The other hard links will keep the previous revision.",
                );
                ui.label("Your edits remain unsaved unless you confirm.");
                ui.separator();
                ui.horizontal(|ui| {
                    cancel = ui.button("Cancel").clicked();
                    confirm = ui.button("Replace This Entry").clicked();
                });
            },
        );

        if confirm {
            self.confirm_pending_hard_link_save();
            self.continue_pending_abandon_if_clean(ctx, parent);
        } else if cancel || response.should_close() {
            self.pending_hard_link_save = None;
            self.continue_pending_abandon_if_clean(ctx, parent);
        }
    }

    /// Draws a notice that wraps inside the window and keeps Dismiss reachable.
    ///
    /// A short note keeps Dismiss on its row. A note wider than the window
    /// wraps at word boundaries and places Dismiss on a following row. A top
    /// panel's height comes from the previous frame, so the first paint can
    /// clip that extra row. The following paint uses the wrapped height.
    fn show_wrapping_bar(
        ui: &mut egui::Ui,
        id: &'static str,
        text: &str,
        color: egui::Color32,
    ) -> bool {
        let mut dismiss = false;
        egui::Panel::top(id).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::Label::new(egui::RichText::new(text).color(color))
                        .wrap_mode(egui::TextWrapMode::Wrap),
                );
                dismiss = ui.button("Dismiss").clicked();
            });
        });
        dismiss
    }

    fn show_error(&mut self, ui: &mut egui::Ui) {
        let dismiss = self.error_msg.as_deref().is_some_and(|error| {
            let banner = if error.starts_with("Not saved") || error.starts_with("Error:") {
                error.to_owned()
            } else {
                format!("Error: {error}")
            };
            Self::show_wrapping_bar(ui, "error_bar", &banner, ui.visuals().error_fg_color)
        });
        if dismiss {
            self.error_msg = None;
            self.pending_selection_restore = Some(self.selection);
            self.preserve_focus_on_selection_restore = false;
        }
    }

    fn show_save_follow_up(&mut self, ui: &mut egui::Ui) {
        let dismiss = self.save_follow_up.as_deref().is_some_and(|notice| {
            Self::show_wrapping_bar(ui, "save_follow_up", notice, ui.visuals().warn_fg_color)
        });
        if dismiss {
            self.save_follow_up = None;
        }
    }

    fn show_recovery_unavailable(&mut self, ui: &mut egui::Ui) {
        let dismiss = self.recovery_off.message.as_deref().is_some_and(|notice| {
            Self::show_wrapping_bar(
                ui,
                "recovery_unavailable",
                notice,
                ui.visuals().warn_fg_color,
            )
        });
        if dismiss {
            self.recovery_off.message = None;
            self.recovery_off.dismissed = true;
        }
    }

    fn show_save_recovery_notice(&mut self, ui: &mut egui::Ui) {
        if !self
            .save_recoveries
            .iter()
            .any(|recovery| recovery.notice_pending)
        {
            return;
        }

        let mut dismiss = false;
        let mut reconcile = None;
        egui::Panel::top("save_recovery_bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong("Recovery follow-up required");
                dismiss = ui.button("Dismiss notice").clicked();
            });
            egui::ScrollArea::vertical()
                .max_height(144.0)
                .show(ui, |ui| {
                    reconcile = show_save_recovery_records(ui, &self.save_recoveries, true);
                });
        });
        if let Some(index) = reconcile {
            self.pending_recovery_reconciliation = Some(index);
        }
        if dismiss {
            for recovery in &mut self.save_recoveries {
                recovery.notice_pending = false;
            }
        }
    }

    fn show_save_recovery_reconciliation(&mut self, ctx: &egui::Context) {
        let Some(index) = self.pending_recovery_reconciliation else {
            return;
        };
        let Some(recovery) = self.save_recoveries.get(index) else {
            self.pending_recovery_reconciliation = None;
            return;
        };
        let mut confirm = false;
        let mut cancel = false;
        let response =
            egui::Modal::new(egui::Id::unique("save-recovery-reconciliation")).show(ctx, |ui| {
                (confirm, cancel) = show_save_recovery_reconciliation_contents(ui, recovery);
            });

        if confirm {
            self.reconcile_save_recovery(index);
        } else if cancel || response.should_close() {
            self.pending_recovery_reconciliation = None;
        }
    }

    fn reconcile_save_recovery(&mut self, index: usize) -> bool {
        if index >= self.save_recoveries.len() {
            self.pending_recovery_reconciliation = None;
            return false;
        }
        self.save_recoveries.remove(index);
        self.pending_recovery_reconciliation = None;
        if self.save_recoveries.is_empty()
            && self.error_msg.as_deref() == Some(SAVE_RECOVERY_BLOCK_MESSAGE)
        {
            self.error_msg = None;
        }
        true
    }

    fn show_format_toolbar(
        &mut self,
        ui: &mut egui::Ui,
        view_command: &mut Option<ViewCommandRequest>,
    ) {
        if self.view != DocumentView::Markdown {
            return;
        }

        egui::Panel::top("editor_toolbar")
            .exact_size(EDITOR_TOOLBAR_HEIGHT)
            .show(ui, |ui| {
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    self.markdown_editor.toolbar(ui);
                    let editor_is_active = self.markdown_editor.is_editing();
                    let zoom = self.editor_zoom;
                    if !editor_is_active && ui.available_width() >= INLINE_ZOOM_MIN_WIDTH + 300.0 {
                        ui.weak("Click, drag, or press Enter in text to edit");
                    }
                    if ui.available_width() >= INLINE_ZOOM_MIN_WIDTH {
                        ui.add_space(ui.available_width() - INLINE_ZOOM_MIN_WIDTH);
                        Self::show_inline_zoom_controls(ui, zoom, view_command);
                    }
                });
            });
    }

    fn show_inline_zoom_controls(
        ui: &mut egui::Ui,
        zoom: EditorZoom,
        command: &mut Option<ViewCommandRequest>,
    ) {
        if ui.available_width() < INLINE_ZOOM_MIN_WIDTH {
            return;
        }

        ui.spacing_mut().item_spacing.x = 4.0;
        ui.weak("Zoom");
        if Self::inline_zoom_button(
            ui,
            "-",
            ViewCommand::ZoomOut,
            zoom.can_zoom_out(),
            "Decrease document zoom",
        )
        .clicked()
        {
            command.get_or_insert(ViewCommandRequest::preserve_control(ViewCommand::ZoomOut));
        }
        let reset = Self::inline_zoom_button(
            ui,
            &format!("{}%", zoom.percent()),
            ViewCommand::ResetZoom,
            true,
            "Click to reset document zoom to 100%. Scroll to zoom in or out.",
        );
        if reset.clicked() {
            command.get_or_insert(ViewCommandRequest::preserve_control(ViewCommand::ResetZoom));
        } else if reset.hovered() {
            let wheel_delta = ui.input(|input| {
                input
                    .events
                    .iter()
                    .filter_map(|event| match event {
                        egui::Event::MouseWheel { delta, .. } => Some(*delta),
                        _ => None,
                    })
                    .fold(egui::Vec2::ZERO, |total, delta| total + delta)
            });
            if let Some(wheel_command) = zoom_command_from_wheel_delta(wheel_delta) {
                command.get_or_insert(ViewCommandRequest::preserve_control(wheel_command));
            }
        }
        if Self::inline_zoom_button(
            ui,
            "+",
            ViewCommand::ZoomIn,
            zoom.can_zoom_in(),
            "Increase document zoom",
        )
        .clicked()
        {
            command.get_or_insert(ViewCommandRequest::preserve_control(ViewCommand::ZoomIn));
        }
    }

    fn inline_zoom_button(
        ui: &mut egui::Ui,
        visible_label: &str,
        command: ViewCommand,
        enabled: bool,
        hover_text: &str,
    ) -> egui::Response {
        let width = if command == ViewCommand::ResetZoom {
            54.0
        } else {
            30.0
        };
        let response = ui.add_enabled(
            enabled,
            egui::Button::new(visible_label).min_size(egui::vec2(width, 28.0)),
        );
        let accessible_label = if command == ViewCommand::ResetZoom {
            format!("{visible_label}, {}", command.label())
        } else {
            command.label().to_owned()
        };
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, enabled, &accessible_label)
        });
        if command == ViewCommand::ResetZoom {
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_value(visible_label);
            });
        }
        response.on_hover_text(hover_text)
    }

    fn show_find_bar(&mut self, ui: &mut egui::Ui) {
        let action = self
            .find_bar
            .show(ui, self.document.revision(), &self.text, self.selection);
        if let Some(action) = action {
            self.execute_find_bar_action(action, edit_timestamp(ui));
        }
    }

    fn show_go_to_line(&mut self, context: &egui::Context) {
        let total_lines = self.document.line_endings().counts().total() + 1;
        let Some(action) = self.go_to_line.show(context, &self.text, total_lines) else {
            return;
        };
        let deferred = self
            .go_to_line
            .take_deferred_input_events()
            .into_iter()
            .filter(document_input_event_survives_modal_transition)
            .collect::<Vec<_>>();
        if !deferred.is_empty() {
            self.defer_input_events(deferred);
        }
        match action {
            GoToLineAction::Navigate(offset) => {
                self.selection = Selection::caret(offset);
            }
            GoToLineAction::Close => {}
        }
        self.restore_document_focus(context);
    }

    fn show_editor(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(ui.visuals().extreme_bg_color)
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ui, |ui| {
                let pointer_over_document = ui.rect_contains_pointer(ui.max_rect());
                if pointer_over_document {
                    let delta = ui.input(egui::InputState::zoom_delta);
                    if self.pointer_zoom.apply(delta, &mut self.editor_zoom) {
                        self.pending_selection_restore = Some(self.selection);
                        self.preserve_focus_on_selection_restore = false;
                    }
                } else {
                    self.pointer_zoom.reset();
                }
                apply_editor_zoom(ui.style_mut(), self.editor_zoom);
                let outcome = match self.view {
                    DocumentView::Text => self.show_text_editor(ui),
                    DocumentView::Markdown => self.show_markdown_editor(ui),
                };
                if outcome.changed {
                    let revision_before = self.document.revision();
                    let text_projection_is_current = matches!(self.view, DocumentView::Text)
                        && self.text_projection_cache.as_ref().is_some_and(|cache| {
                            cache.document_serial == self.document_editor_serial
                                && cache.revision == revision_before
                        });
                    self.record_editor_change(outcome);
                    if text_projection_is_current
                        && self.document.revision() != revision_before
                        && let Some(cache) = self.text_projection_cache.as_mut()
                    {
                        cache.revision = self.document.revision();
                        cache.ime_active = self.text_ime_composition.is_some();
                    }
                } else {
                    self.selection = valid_selection_or_end(&self.text, outcome.selection);
                }
            });
    }

    fn record_editor_change(&mut self, outcome: EditorFrameOutcome) {
        let maximum = self.interactive_text_maximum();
        if self.text.len() > maximum {
            let error =
                format!("the result exceeded the current {maximum}-byte interactive safety limit");
            self.restore_editor_after_failed_change(&error);
            return;
        }
        let transaction = EditTransaction::between_rope(
            self.document.revision(),
            self.document.rope(),
            &self.text,
            self.selection,
            outcome.selection,
            outcome.origin,
            outcome.observed_at,
        );
        match transaction {
            Ok(Some(transaction)) => {
                self.record_editor_change_with(&transaction, Document::apply_transaction);
            }
            Ok(None) => self.selection = outcome.selection,
            Err(error) => self.restore_editor_after_failed_change(&error),
        }
    }

    fn record_editor_change_with(
        &mut self,
        transaction: &EditTransaction,
        record: impl FnOnce(&mut Document, &EditTransaction) -> Result<AppliedTransaction, EditError>,
    ) {
        match record(&mut self.document, transaction) {
            Ok(applied) => {
                if let Some(fonts) = &mut self.font_fallback {
                    for edit in transaction.edits() {
                        fonts.observe(edit.inserted());
                    }
                }
                self.selection = applied.selection();
                self.word_count.apply_transaction(
                    self.document_editor_serial,
                    self.document.revision(),
                    self.document.rope(),
                    transaction,
                );
                let history_outcome = self.history.record(applied);
                // The transaction is the difference between the rope and this
                // text, so after it applies the two are already equal.
                self.markdown_issue_cache = None;
                self.crash_recovery
                    .on_edited(&self.document, self.selection);
                if history_outcome == HistoryRecordOutcome::ClearedForOversizedTransaction {
                    self.error_msg = Some(format!(
                        "The edit was applied, but its {}-byte inverse exceeded the bounded undo history and older history was cleared.",
                        transaction.retained_bytes()
                    ));
                }
            }
            Err(error) => {
                self.restore_editor_after_failed_change(&error);
                return;
            }
        }
        if self.view == DocumentView::Markdown {
            let Some(limit) = markdown_projection_limit(&self.text) else {
                return;
            };
            self.view = DocumentView::Text;
            self.markdown_editor.reset();
            self.pending_selection_restore = Some(self.selection);
            self.error_msg = Some(markdown_limit_message(self.text.len(), limit));
        }
    }

    fn observe_glyphs_in_text(&mut self) {
        if let Some(fonts) = &mut self.font_fallback {
            fonts.observe(&self.text);
        }
    }

    fn restore_editor_after_failed_change(&mut self, error: &dyn std::fmt::Display) {
        self.text = String::from(self.document.rope());
        self.advance_document_editor();
        self.markdown_editor.reset();
        self.pending_selection_restore = Some(self.selection);
        self.error_msg = Some(format!(
            "Failed to record edit. The editor was restored to the last authoritative text: {error}"
        ));
    }

    fn show_text_editor(&mut self, ui: &mut egui::Ui) -> EditorFrameOutcome {
        self.show_text_editor_with_limit(ui, self.interactive_text_maximum())
    }

    fn cancel_text_ime_for_plain_enter(&mut self, ui: &egui::Ui) -> bool {
        let should_cancel = self.text_ime_composition.is_some()
            && ui.input(|input| {
                input.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::Key {
                            key: egui::Key::Enter,
                            pressed: true,
                            modifiers,
                            ..
                        } if !modifiers.any()
                    )
                })
            });
        let Some(composition) = should_cancel
            .then(|| self.text_ime_composition.take())
            .flatten()
        else {
            return false;
        };
        // Enter owns the logical line break. Cancel the transient pre-edit
        // first so the widget applies that one bounded edit to authoritative
        // source rather than publishing the draft through an empty IME
        // terminal paired with the key event.
        self.selection = composition.base_selection;
        self.pending_selection_restore = Some(composition.base_selection);
        self.preserve_focus_on_selection_restore = true;
        self.text_projection_cache = None;
        true
    }

    fn show_text_editor_with_limit(
        &mut self,
        ui: &mut egui::Ui,
        maximum_text_bytes: usize,
    ) -> EditorFrameOutcome {
        let observed_at = edit_timestamp(ui);
        let origin = direct_input_origin(ui, EditOrigin::TextInput);
        let editor_id = self.editor_id();
        let ime_focus_restore =
            retain_active_ime_commit_focus(ui, editor_id, self.text_ime_composition.is_some());
        let cancelled_ime_for_plain_enter = self.cancel_text_ime_for_plain_enter(ui);
        // Apply pure word/line-home/document policy before TextEdit so Ctrl/Cmd
        // and Home/End share one path with unit tests. Plain arrows stay with
        // egui for platform grapheme movement.
        let editor_focused = ui.memory(|memory| memory.has_focus(editor_id));
        let deferred =
            take_events_after_ime_terminal(ui, editor_focused, self.text_ime_composition.is_some());
        if !deferred.is_empty() {
            self.defer_input_events(deferred);
            ui.ctx().request_repaint();
        }
        if editor_focused && self.text_ime_composition.is_none() {
            self.serialize_next_text_navigation(ui);
            let gestures =
                consume_navigation_gestures(ui, KeyboardPlatform::from_egui(ui.ctx().os()));
            if !gestures.is_empty() {
                let mut next = self.selection;
                for gesture in gestures {
                    next = gesture.apply(&self.text, next);
                }
                self.selection = valid_selection_or_end(&self.text, next);
                self.pending_selection_restore = Some(self.selection);
                self.preserve_focus_on_selection_restore = true;
            }
        }
        let native_clipboard_action = self.take_native_text_clipboard_action(ui, editor_focused);
        let (restored_selection, restore_focus) = self.restore_text_editor_selection(ui, editor_id);
        let insertion_context = LineEndingProfile::detect(&self.text).full_insertion_context();
        let (ime_state, event_was_limited) =
            self.prepare_text_ime_input(ui, editor_id, maximum_text_bytes, insertion_context);
        let native_cut_changed = native_clipboard_action
            .is_some_and(|action| self.apply_native_text_clipboard_action(ui, editor_id, action));
        if native_cut_changed {
            self.text_projection_cache = None;
        }

        let viewport_size = ui.available_size();
        let desired_width = if self.text_wrap.is_wrapped() {
            viewport_size.x
        } else {
            f32::INFINITY
        };
        let (response, buffer_was_limited, widget_source_selection) = self.render_text_edit(
            ui,
            editor_id,
            maximum_text_bytes,
            insertion_context,
            viewport_size,
            desired_width,
        );
        let input_was_limited = event_was_limited || buffer_was_limited;
        if input_was_limited {
            self.error_msg = Some(format!(
                "{TEXT_INPUT_LIMIT_PREFIX} {maximum_text_bytes}-byte safety limit. Text within the remaining budget was preserved."
            ));
        }
        if restore_focus {
            // A mode/menu pointer click can surrender focus during TextEdit's
            // interaction pass. Reassert it after the widget as well.
            response.request_focus();
        }
        let mut state = egui::TextEdit::load_state(ui.ctx(), editor_id).unwrap_or_default();
        let displayed_text = self.text_editor_displayed_text();
        let fallback_selection = restored_selection
            .unwrap_or_else(|| valid_selection_or_end(displayed_text, self.selection));
        let widget_selection = widget_source_selection
            .or_else(|| {
                source_selection_to_display(displayed_text, fallback_selection)
                    .and_then(|range| display_selection_to_source(displayed_text, range))
            })
            .unwrap_or_else(|| Selection::caret(displayed_text.len()));
        let widget_changed = native_cut_changed
            || (response.changed() && !(cancelled_ime_for_plain_enter && input_was_limited));
        let (changed, selection) = self.resolve_text_ime_input(
            ui,
            ime_state,
            widget_changed,
            widget_selection,
            &mut state,
        );
        // Shared document history owns Undo and Redo. Discard egui's whole-string
        // snapshots so they cannot retain a second, separately bounded history.
        state.clear_undoer();
        egui::TextEdit::store_state(ui.ctx(), editor_id, state);
        if let Some(restore) = ime_focus_restore {
            restore.restore(ui, editor_id);
        }
        EditorFrameOutcome {
            changed,
            selection,
            origin,
            observed_at,
        }
    }

    fn render_text_edit(
        &mut self,
        ui: &mut egui::Ui,
        editor_id: egui::Id,
        maximum_text_bytes: usize,
        insertion_context: noter::core::line_endings::LineEndingInsertionContext,
        viewport_size: egui::Vec2,
        desired_width: f32,
    ) -> (egui::Response, bool, Option<Selection>) {
        let document_serial = self.document_editor_serial;
        let revision = self.document.revision();
        let ime_active = self.text_ime_composition.is_some();
        let cached_projection = self
            .text_projection_cache
            .take()
            .filter(|cache| {
                cache.document_serial == document_serial
                    && cache.revision == revision
                    && cache.ime_active == ime_active
            })
            .map(|cache| cache.projection);
        let editable_text = self
            .text_ime_composition
            .as_mut()
            .map_or(&mut self.text, |composition| &mut composition.draft);
        let mut buffer = ProjectedTextBuffer::new_reusing(
            editable_text,
            maximum_text_bytes,
            insertion_context,
            cached_projection,
        );
        let editor = egui::TextEdit::multiline(&mut buffer)
            .id(editor_id)
            .font(egui::TextStyle::Monospace)
            .code_editor()
            .desired_width(desired_width)
            .min_size(viewport_size)
            .frame(egui::Frame::NONE)
            .lock_focus(true);
        let output = if self.text_wrap.is_wrapped() {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| editor.show(ui))
                .inner
        } else {
            egui::ScrollArea::both()
                .auto_shrink([false, false])
                .show(ui, |ui| editor.show(ui))
                .inner
        };
        set_editor_name(ui, output.response.id, TEXT_EDITOR_ACCESSIBLE_NAME);
        let selection = output
            .cursor_range
            .and_then(|cursor_range| buffer.selection_to_source(cursor_range));
        let was_limited = buffer.was_limited();
        let projection = buffer.into_cache();
        self.text_projection_cache = Some(TextProjectionCache {
            document_serial,
            revision,
            ime_active,
            projection,
        });
        (output.response.response, was_limited, selection)
    }

    fn text_editor_displayed_text(&self) -> &str {
        self.text_ime_composition
            .as_ref()
            .map_or(self.text.as_str(), |composition| composition.draft.as_str())
    }

    fn apply_native_text_clipboard_action(
        &mut self,
        ui: &egui::Ui,
        editor_id: egui::Id,
        action: NativeClipboardAction,
    ) -> bool {
        let mut state = egui::TextEdit::load_state(ui.ctx(), editor_id).unwrap_or_default();
        let source = self.text_editor_displayed_text();
        let Some(cursor_range) = state.cursor.char_range() else {
            return false;
        };
        let Some(selection) = display_selection_to_source(source, cursor_range) else {
            return false;
        };
        let selected = selection.ordered_range();
        let Some(exact_source) = source.get(selected.start()..selected.end()) else {
            return false;
        };
        if exact_source.is_empty() {
            return false;
        }
        ui.ctx().copy_text(exact_source.to_owned());
        if action == NativeClipboardAction::Copy {
            return false;
        }

        let editable_text = self
            .text_ime_composition
            .as_mut()
            .map_or(&mut self.text, |composition| &mut composition.draft);
        editable_text.replace_range(selected.start()..selected.end(), "");
        let Some(cursor_range) =
            source_selection_to_display(editable_text, Selection::caret(selected.start()))
        else {
            return false;
        };
        state.cursor.set_char_range(Some(cursor_range));
        state.clear_undoer();
        egui::TextEdit::store_state(ui.ctx(), editor_id, state);
        true
    }

    fn restore_text_editor_selection(
        &mut self,
        ui: &egui::Ui,
        editor_id: egui::Id,
    ) -> (Option<Selection>, bool) {
        if self.pending_selection_restore.is_some() {
            self.text_ime_composition = None;
        }
        let restored_selection = self
            .pending_selection_restore
            .take()
            .map(|pending| valid_selection_or_end(&self.text, pending));
        let restore_focus = restored_selection.is_some()
            && !std::mem::take(&mut self.preserve_focus_on_selection_restore);
        let mut state = egui::TextEdit::load_state(ui.ctx(), editor_id).unwrap_or_default();
        let restored_selection = restored_selection.and_then(|selection| {
            let cursor_range = source_selection_to_display(&self.text, selection)?;
            let canonical = display_selection_to_source(&self.text, cursor_range)?;
            state.cursor.set_char_range(Some(cursor_range));
            Some(canonical)
        });
        if restored_selection.is_some() && restore_focus {
            ui.memory_mut(|memory| memory.request_focus(editor_id));
        }
        state.clear_undoer();
        egui::TextEdit::store_state(ui.ctx(), editor_id, state);
        (restored_selection, restore_focus)
    }

    fn prepare_text_ime_input(
        &mut self,
        ui: &egui::Ui,
        editor_id: egui::Id,
        maximum_text_bytes: usize,
        insertion_context: noter::core::line_endings::LineEndingInsertionContext,
    ) -> (ImeFrameState, bool) {
        let composition_was_active = self.text_ime_composition.is_some();
        let state_before_sanitizing =
            focused_ime_frame_state(ui, editor_id, composition_was_active);
        if self.text_ime_composition.is_none() && state_before_sanitizing != ImeFrameState::None {
            self.text_ime_composition = Some(TextImeComposition {
                draft: self.text.clone(),
                base_selection: self.selection,
            });
        }
        let event_was_limited = sanitize_projected_text_events(
            ui,
            editor_id,
            self.text_editor_displayed_text(),
            maximum_text_bytes,
            insertion_context,
        );
        (
            focused_ime_frame_state(ui, editor_id, composition_was_active),
            event_was_limited,
        )
    }

    fn resolve_text_ime_input(
        &mut self,
        ui: &egui::Ui,
        ime_state: ImeFrameState,
        widget_changed: bool,
        widget_selection: Selection,
        state: &mut egui::text_edit::TextEditState,
    ) -> (bool, Selection) {
        match ime_state {
            ImeFrameState::Composing => {
                let base_selection = self
                    .text_ime_composition
                    .as_ref()
                    .map_or(self.selection, |composition| composition.base_selection);
                (false, base_selection)
            }
            ImeFrameState::Committed => {
                if let Some(composition) = self.text_ime_composition.take() {
                    let changed = composition.draft != self.text;
                    self.text = composition.draft;
                    (changed, widget_selection)
                } else {
                    (widget_changed, widget_selection)
                }
            }
            ImeFrameState::Cancelled => {
                let base_selection = self
                    .text_ime_composition
                    .take()
                    .map_or(self.selection, |composition| composition.base_selection);
                if let Some(cursor_range) = source_selection_to_display(&self.text, base_selection)
                {
                    state.cursor.set_char_range(Some(cursor_range));
                }
                self.pending_selection_restore = Some(base_selection);
                self.preserve_focus_on_selection_restore = true;
                ui.ctx().request_repaint();
                (false, base_selection)
            }
            ImeFrameState::None => self
                .text_ime_composition
                .take()
                .map_or((widget_changed, widget_selection), |composition| {
                    (false, composition.base_selection)
                }),
        }
    }

    fn show_markdown_editor(&mut self, ui: &mut egui::Ui) -> EditorFrameOutcome {
        let observed_at = edit_timestamp(ui);
        // Commit any dirty Markdown draft before selection restore. Restore
        // replaces the active block and must not discard uncommitted formatting
        // or typing from the same frame's toolbar or prior unfinished edit.
        let committed_origin = self.markdown_editor.commit_pending_source(&mut self.text);
        if let Some(pending) = self.pending_selection_restore.take() {
            let restore_focus = !std::mem::take(&mut self.preserve_focus_on_selection_restore);
            let _ = self.markdown_editor.restore_source_selection_with_focus(
                &self.text,
                pending,
                restore_focus,
            );
        }
        let outcome = egui::ScrollArea::vertical()
            .show(ui, |ui| {
                ui.add_space(MARKDOWN_READING_TOP_PADDING);
                let outcome = self.markdown_editor.show(ui, &mut self.text);
                ui.add_space(MARKDOWN_READING_BOTTOM_PADDING);
                outcome
            })
            .inner;
        let input_was_limited = self.markdown_editor.take_input_was_limited();
        let selection = self
            .markdown_editor
            .source_selection()
            .unwrap_or_else(|| valid_selection_or_end(&self.text, self.selection));
        if let Some(limit) = outcome.projection_limit() {
            self.view = DocumentView::Text;
            self.markdown_editor.reset();
            self.pending_selection_restore = Some(selection);
            self.error_msg = Some(markdown_limit_message(self.text.len(), limit));
        } else if input_was_limited {
            self.error_msg = Some(MARKDOWN_INPUT_LIMIT_MESSAGE.to_owned());
        }
        EditorFrameOutcome {
            changed: outcome.changed() || committed_origin.is_some(),
            selection,
            origin: outcome
                .origin()
                .or(committed_origin)
                .unwrap_or(EditOrigin::MarkdownInput),
            observed_at,
        }
    }

    #[cfg(test)]
    fn render_frame(&mut self, ui: &mut egui::Ui) {
        self.render_frame_with_parent(ui, None);
    }

    #[allow(clippy::too_many_lines)]
    fn render_frame_with_parent(&mut self, ui: &mut egui::Ui, parent: Option<&eframe::Frame>) {
        if let Some(fonts) = &mut self.font_fallback {
            ui.input(|input| fonts.observe_input(&input.events));
        }
        // Inspect before dispatching commands so a focus-regain observation can
        // protect the retained in-memory revision in this same input frame.
        let blocking_modal_before_inspection = self.blocking_modal_open();
        self.maybe_inspect_external_change(ui.ctx());
        let blocking_modal_at_start = self.blocking_modal_open();
        let modal_opened_during_inspection =
            !blocking_modal_before_inspection && blocking_modal_at_start;
        let mut blocking_modal_input = if blocking_modal_at_start {
            self.take_blocking_modal_input(ui, modal_opened_during_inspection)
        } else {
            self.restore_deferred_input(ui);
            self.find_bar.restore_deferred_input(ui);
            self.markdown_editor.restore_deferred_input(ui);
            Vec::new()
        };
        let isolated_ime_commit = if blocking_modal_at_start {
            None
        } else {
            self.isolate_document_ime_commit(ui)
        };
        let document_shortcuts_enabled =
            !self.find_bar.owns_text_focus(ui.ctx()) && !self.go_to_line.owns_text_focus(ui.ctx());
        let go_to_line_shortcut_enabled =
            document_shortcuts_enabled && self.view == DocumentView::Text;
        let input_shortcut = self.collect_input_shortcut(
            ui,
            document_shortcuts_enabled,
            go_to_line_shortcut_enabled,
        );
        let input_file_command = match input_shortcut {
            Some(InputShortcut::File(command)) => Some(command),
            _ => None,
        };
        let input_shortcut = if input_file_command.is_some() {
            None
        } else {
            input_shortcut
        };
        let mut file_command = None;
        let mut edit_command = None;
        let mut view_command = None;
        self.show_menu(ui, &mut file_command, &mut edit_command, &mut view_command);
        self.show_error(ui);
        self.show_save_follow_up(ui);
        self.show_recovery_unavailable(ui);
        self.show_crash_recovery_quarantine_notices(ui);
        self.show_crash_recovery_persist_failure(ui);
        self.show_crash_recovery_cleanup_failure(ui);
        self.show_pending_legacy_recovery_cleanup(ui);
        self.show_pending_legacy_recovery_review(ui);
        self.show_recovery_notice(ui);
        self.show_theme_notice(ui);
        self.show_save_recovery_notice(ui);
        let recovery_offer_open = self.crash_recovery.active_offer().is_some();
        let commands_enabled = !blocking_modal_at_start;
        let input_edit_executed =
            self.execute_input_shortcut(input_shortcut, commands_enabled, ui.ctx(), parent);
        if !blocking_modal_at_start && self.blocking_modal_open() {
            self.discard_deferred_input();
        }
        let menu_edit_executed = commands_enabled
            && edit_command.take().is_some_and(|command| {
                self.execute_edit_command(command, ui.ctx());
                true
            });
        self.show_find_bar(ui);
        self.show_format_toolbar(ui, &mut view_command);
        if commands_enabled && let Some(command) = view_command {
            self.execute_view_command(command, ui.ctx());
            self.apply_pending_document_view();
        }
        self.show_go_to_line(ui.ctx());
        let available = ui.available_rect_before_wrap();
        let status_height = STATUS_BAR_HEIGHT.min(available.height());
        let editor_height = (available.height() - status_height).max(0.0);
        let editor_rect =
            egui::Rect::from_min_size(available.min, egui::vec2(available.width(), editor_height));
        let status_rect = egui::Rect::from_min_size(
            egui::pos2(available.min.x, available.min.y + editor_height),
            egui::vec2(available.width(), status_height),
        );

        ui.scope_builder(egui::UiBuilder::new().max_rect(editor_rect), |ui| {
            self.show_editor_with_isolated_ime_commit(ui, isolated_ime_commit);
        });
        self.markdown_editor.finish_input_frame();
        self.apply_pending_document_view();

        ui.scope_builder(egui::UiBuilder::new().max_rect(status_rect), |ui| {
            self.show_status(ui);
        });
        ui.allocate_rect(available, egui::Sense::hover());
        if commands_enabled
            && !input_edit_executed
            && !menu_edit_executed
            && let Some(command) = input_file_command.or(file_command)
        {
            self.execute_file_command(command, ui.ctx(), parent);
        }
        if !recovery_offer_open {
            self.crash_recovery.on_tick(&self.document, self.selection);
            if let Some(delay) = self.crash_recovery.next_persist_delay() {
                // The window sleeps when nothing is happening, so a dirty
                // document has to book its own wake-up for the next persist.
                ui.ctx().request_repaint_after(delay);
            }
        }
        self.surface_crash_recovery_failures();
        self.protect_native_close(ui.ctx());
        self.update_title(ui.ctx());
        self.show_about(ui.ctx());
        self.show_updates(ui.ctx());
        self.show_format_markdown_dialog(ui.ctx());
        self.show_markdown_diagnostics_dialog(ui.ctx());
        if !blocking_modal_input.is_empty() {
            ui.input_mut(|input| {
                blocking_modal_input.append(&mut input.events);
                std::mem::swap(&mut blocking_modal_input, &mut input.events);
            });
        }
        if !blocking_modal_at_start && self.blocking_modal_open() {
            self.discard_deferred_input();
        }
        self.show_blocking_modal(
            ui.ctx(),
            recovery_offer_open,
            blocking_modal_at_start,
            parent,
        );
    }

    fn show_blocking_modal(
        &mut self,
        ctx: &egui::Context,
        recovery_offer_open: bool,
        blocking_modal_at_start: bool,
        parent: Option<&eframe::Frame>,
    ) {
        if recovery_offer_open {
            self.show_startup_recovery_offer(ctx);
        } else if self.confirm_retained_sibling_removal.is_some() {
            self.show_retained_sibling_removal(ctx);
        } else if self.pending_recovery_reconciliation.is_some() {
            self.show_save_recovery_reconciliation(ctx);
        } else if self.pending_hard_link_save.is_some() {
            self.show_hard_link_confirmation(ctx, parent);
        } else if self.lifecycle.pending_intent().is_some() {
            self.show_unsaved_changes_confirmation(ctx, parent);
        } else if self.conflict.is_prompting() {
            self.show_external_change_confirmation(ctx, parent);
        }
        if blocking_modal_at_start && !self.blocking_modal_open() {
            self.finish_blocking_modal_close(ctx);
        }
    }

    fn take_blocking_modal_input(
        &mut self,
        ui: &egui::Ui,
        modal_opened_during_inspection: bool,
    ) -> Vec<egui::Event> {
        let mut events = ui.input_mut(|input| std::mem::take(&mut input.events));
        if !self.deferred_blocking_modal_events.is_empty() {
            self.deferred_blocking_modal_events.append(&mut events);
            std::mem::swap(&mut self.deferred_blocking_modal_events, &mut events);
        }
        if !modal_opened_during_inspection {
            if let Some(position) = events.iter().position(modal_event_may_complete_action)
                && position + 1 < events.len()
            {
                self.deferred_blocking_modal_events = events.split_off(position + 1);
                ui.ctx().request_repaint();
            }
            return events;
        }
        let (deferred, modal): (Vec<_>, Vec<_>) = events
            .into_iter()
            .partition(document_input_event_survives_modal_transition);
        if !deferred.is_empty() {
            self.defer_input_events(deferred);
            ui.ctx().request_repaint();
        }
        modal
    }

    fn finish_blocking_modal_close(&mut self, ctx: &egui::Context) {
        let deferred = std::mem::take(&mut self.deferred_blocking_modal_events)
            .into_iter()
            .filter(document_input_event_survives_modal_transition)
            .collect::<Vec<_>>();
        if !deferred.is_empty() {
            self.defer_input_events(deferred);
        }
        self.restore_document_focus(ctx);
    }

    fn surface_crash_recovery_failures(&mut self) {
        if self.error_msg.is_some() {
            return;
        }
        if self.crash_recovery.has_persist_failure() {
            self.error_msg = Some(RECOVERY_PERSIST_FAILURE_MESSAGE.to_owned());
        } else if self.crash_recovery.has_cleanup_failure() {
            self.error_msg = Some(RECOVERY_CLEANUP_FAILURE_MESSAGE.to_owned());
        }
    }

    fn show_crash_recovery_quarantine_notices(&mut self, ui: &mut egui::Ui) {
        if self.crash_recovery.quarantine_notices().is_empty() {
            return;
        }
        egui::Panel::top("crash_recovery_quarantine").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "Noter found an issue while reviewing private recovery records.",
                );
                if ui.button("Dismiss").clicked() {
                    self.crash_recovery.clear_quarantine_notices();
                }
            });
            for notice in self.crash_recovery.quarantine_notices() {
                ui.label(notice.as_str());
            }
        });
    }

    fn show_crash_recovery_persist_failure(&mut self, ui: &mut egui::Ui) {
        if !self.crash_recovery.has_persist_failure() {
            return;
        }
        egui::Panel::top("crash_recovery_persist_failure").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ui.visuals().warn_fg_color, RECOVERY_PERSIST_FAILURE_MESSAGE);
                if ui.button("Dismiss notice").clicked() {
                    self.crash_recovery.dismiss_persist_failure();
                    if self.error_msg.as_deref() == Some(RECOVERY_PERSIST_FAILURE_MESSAGE) {
                        self.error_msg = None;
                    }
                }
            });
        });
    }

    fn show_crash_recovery_cleanup_failure(&mut self, ui: &mut egui::Ui) {
        if !self.crash_recovery.has_cleanup_failure() {
            return;
        }
        egui::Panel::top("crash_recovery_cleanup_failure").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ui.visuals().warn_fg_color, RECOVERY_CLEANUP_FAILURE_MESSAGE);
                if ui.button("Dismiss notice").clicked() {
                    self.crash_recovery.dismiss_cleanup_failure();
                    if self.error_msg.as_deref() == Some(RECOVERY_CLEANUP_FAILURE_MESSAGE) {
                        self.error_msg = None;
                    }
                }
            });
        });
    }

    fn show_pending_legacy_recovery_cleanup(&mut self, ui: &mut egui::Ui) {
        if !self.crash_recovery.has_pending_legacy_cleanup() {
            return;
        }
        egui::Panel::top("legacy_recovery_cleanup").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "An older RoamingAppData recovery copy remains from a restored document.",
                );
                if ui.button("Discard older copy").clicked()
                    && self.crash_recovery.discard_pending_legacy_copy()
                    && !self.crash_recovery.has_cleanup_failure()
                    && self.error_msg.as_deref() == Some(RECOVERY_CLEANUP_FAILURE_MESSAGE)
                {
                    self.error_msg = None;
                }
            });
        });
    }

    fn show_recovery_notice(&mut self, ui: &mut egui::Ui) {
        let mut dismiss = false;
        if let Some(notice) = self.recovery_notice.as_deref() {
            egui::Panel::top("recovery_notice").show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(ui.visuals().warn_fg_color, notice);
                    dismiss = ui.button("Dismiss").clicked();
                });
            });
        }
        if dismiss {
            self.recovery_notice = None;
        }
    }

    fn show_pending_legacy_recovery_review(&self, ui: &mut egui::Ui) {
        if !self.crash_recovery.has_pending_legacy_review() {
            return;
        }
        egui::Panel::top("legacy_recovery_review").show(ui, |ui| {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "A separate RoamingAppData recovery copy needs review after this document saves safely.",
            );
        });
    }

    fn show_startup_recovery_offer(&mut self, ctx: &egui::Context) {
        let Some(offer) = self.crash_recovery.active_offer() else {
            return;
        };
        let label = offer.original_path_label();
        let content_preview_len = offer.metadata().content_len();
        let mut restore = false;
        let mut discard = false;
        let mut later = false;
        let response = egui::Modal::new(egui::Id::unique("startup-crash-recovery")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.heading("Recover unsaved work?");
            ui.add_space(8.0);
            ui.label(format!(
                "Noter found a private recovery copy for \"{label}\" ({content_preview_len} bytes)."
            ));
            ui.label(
                "Restore opens it as an unsaved document in this window. Later hides this offer for now and keeps the private copy. Discard deletes only that private recovery copy. Your original file on disk is not changed until you Save.",
            );
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                restore = ui
                    .add(egui::Button::new("Restore").min_size(egui::vec2(100.0, 28.0)))
                    .clicked();
                later = ui
                    .add(egui::Button::new("Later").min_size(egui::vec2(100.0, 28.0)))
                    .clicked();
                discard = ui
                    .add(egui::Button::new("Discard").min_size(egui::vec2(100.0, 28.0)))
                    .clicked();
            });
        });
        if restore {
            if let Some(offer) = self.crash_recovery.active_offer()
                && offer.metadata().content_len() > INTERACTIVE_TEXT_MAX_BYTES
            {
                self.error_msg = Some(format!(
                    "The recovered document is larger than the current {INTERACTIVE_TEXT_MAX_LABEL} interactive limit and was not opened. Use Later to keep the private copy, Discard to remove only that copy, or restore it with a future virtualized editor."
                ));
                return;
            }
            let preferred_view = self.crash_recovery.active_offer().and_then(|offer| {
                std::str::from_utf8(offer.metadata().original_path())
                    .ok()
                    .filter(|path| !path.is_empty())
                    .map(std::path::Path::new)
                    .map(preferred_view_for_path)
            });
            let path_bytes = self
                .crash_recovery
                .active_offer()
                .map_or_default(|offer| offer.metadata().original_path().to_vec());
            match self.crash_recovery.restore_active_offer() {
                Ok((mut document, selection)) => {
                    let notice = crate::crash_recovery::bind_recovered_destination(
                        &mut document,
                        &path_bytes,
                    );
                    self.recovery_notice = Some(notice.to_owned());
                    self.install_restored_document(document, selection, preferred_view);
                }
                Err(message) => {
                    self.error_msg = Some(message);
                }
            }
        } else if later || response.should_close() {
            self.crash_recovery.defer_startup_offers();
        } else if discard {
            self.crash_recovery.discard_active_offer();
        }
    }

    fn install_restored_document(
        &mut self,
        document: Document,
        selection: Selection,
        preferred_view: Option<DocumentView>,
    ) {
        self.text = String::from(document.rope());
        self.observe_glyphs_in_text();
        self.document = document;
        self.save_durability = SaveDurabilityRisk::Clear;
        self.history.reset(self.document.revision());
        self.selection = valid_selection_or_end(&self.text, selection);
        self.pending_selection_restore = Some(self.selection);
        self.advance_document_editor();
        self.find_bar.reset();
        self.go_to_line.reset();
        self.markdown_editor.reset();
        self.markdown_issue_cache = None;
        self.markdown_quality_ui.reset_for_document();
        self.error_msg = None;
        self.reset_external_conflict_state();
        self.view = DocumentView::Text;
        if let Some(view) = preferred_view {
            self.select_document_view(view);
        }
        self.crash_recovery
            .on_edited(&self.document, self.selection);
        // Remaining offers stay on disk for a later untitled launch.
        // Presenting the next one now would replace this restored document.
        self.crash_recovery.defer_startup_offers();
    }

    fn editor_id(&self) -> egui::Id {
        egui::Id::unique((EDITOR_ID_SALT, self.document_editor_serial))
    }

    fn document_ime_composition_active(&self) -> bool {
        match self.view {
            DocumentView::Text => self.text_ime_composition.is_some(),
            DocumentView::Markdown => self.markdown_editor.has_active_ime_composition(),
        }
    }

    fn isolate_document_ime_commit(&mut self, ui: &egui::Ui) -> Option<egui::Event> {
        let (commit, deferred) =
            isolate_active_ime_commit(ui, self.document_ime_composition_active())?;
        if !deferred.is_empty() {
            self.defer_input_events(deferred);
            ui.ctx().request_repaint();
        }
        Some(commit)
    }

    fn show_editor_with_isolated_ime_commit(
        &mut self,
        ui: &mut egui::Ui,
        commit: Option<egui::Event>,
    ) {
        let commit_was_isolated = commit.is_some();
        if let Some(commit) = commit {
            ui.input_mut(|input| input.events.push(commit));
        }
        self.show_editor(ui);
        if commit_was_isolated {
            let frame_retained_commit = ui.input_mut(|input| {
                if matches!(
                    input.events.last(),
                    Some(egui::Event::Ime(egui::ImeEvent::Commit(_)))
                ) {
                    input.events.pop();
                    true
                } else {
                    false
                }
            });
            let app_owns_deferred_commit = self
                .deferred_input_events
                .iter()
                .any(|event| matches!(event, egui::Event::Ime(egui::ImeEvent::Commit(_))));
            debug_assert!(
                frame_retained_commit
                    || app_owns_deferred_commit
                    || self.markdown_editor.owns_deferred_ime_commit(),
                "an isolated IME commit must remain frame-owned or be acknowledged by document deferral"
            );
        }
    }

    fn advance_document_editor(&mut self) {
        self.document_editor_serial = self.document_editor_serial.wrapping_add(1);
        self.text_ime_composition = None;
        self.text_projection_cache = None;
        self.discard_deferred_input();
    }

    #[cfg(feature = "screenshot-qa")]
    fn advance_screenshot_capture(&mut self, ctx: &egui::Context) {
        self.markdown_editor.suppress_capture_focus(ctx);
        let completed = self.screenshot.as_ref().and_then(|capture| {
            capture
                .completed
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take()
        });

        if let Some(image) = completed {
            let Some(capture) = self.screenshot.take() else {
                return;
            };
            if let Err(error) = write_screenshot_png(&capture.path, &image) {
                self.error_msg = Some(format!("Failed to write screenshot: {error}"));
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        let Some(capture) = self.screenshot.as_mut() else {
            return;
        };
        if capture.requested {
            return;
        }
        if capture.frames_remaining > 0 {
            capture.frames_remaining -= 1;
            ctx.request_repaint();
            return;
        }
        capture.requested = true;
        let slot = std::sync::Arc::clone(&capture.completed);
        let repaint_ctx = ctx.clone();
        ctx.request_screenshot(move |image| {
            *slot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(image);
            repaint_ctx.request_repaint();
        });
    }
}

fn show_save_recovery_records(
    ui: &mut egui::Ui,
    recoveries: &[SaveRecovery],
    pending_only: bool,
) -> Option<usize> {
    let mut reconcile = None;
    let mut displayed_record = false;
    for (index, recovery) in recoveries.iter().enumerate() {
        if pending_only && !recovery.notice_pending {
            continue;
        }
        if displayed_record {
            ui.separator();
        }
        displayed_record = true;
        ui.strong(format!("Destination: {}", recovery.destination_label));
        ui.colored_label(ui.visuals().error_fg_color, &recovery.message);
        show_save_recovery_copy_action(ui, recovery);
        ui.horizontal(|ui| {
            if ui.button("Reconcile...").clicked() {
                reconcile = Some(index);
            }
        });
    }
    reconcile
}

fn show_save_recovery_reconciliation_contents(
    ui: &mut egui::Ui,
    recovery: &SaveRecovery,
) -> (bool, bool) {
    ui.set_min_width(460.0);
    ui.set_max_width(600.0);
    ui.heading("Reconcile uncertain save");
    ui.strong(format!("Destination: {}", recovery.destination_label));
    show_save_recovery_copy_action(ui, recovery);
    egui::ScrollArea::vertical()
        .max_height(120.0)
        .show(ui, |ui| {
            ui.colored_label(ui.visuals().error_fg_color, &recovery.message);
        });
    ui.label(
        "Continue only after you inspected the destination and retained private sibling, preserved the version you need, and determined whether the earlier save committed.",
    );
    ui.label(
        "Confirming removes this safety record. It does not write, retry, or change the document.",
    );
    ui.separator();
    let mut cancel = false;
    let mut confirm = false;
    ui.horizontal(|ui| {
        cancel = ui.button("Cancel").clicked();
        confirm = ui.button("I Have Reconciled This Outcome").clicked();
    });
    (confirm, cancel)
}

fn show_save_recovery_copy_action(ui: &mut egui::Ui, recovery: &SaveRecovery) {
    let path_is_unicode = recovery.destination.to_str().is_some();
    if !path_is_unicode {
        ui.label(
            "This operating-system path is not valid Unicode. Copy uses a reversible hexadecimal representation instead of changing the path.",
        );
    }
    let button_label = if path_is_unicode {
        "Copy Destination Path"
    } else {
        "Copy Exact Path Encoding"
    };
    if ui.button(button_label).clicked() {
        ui.ctx()
            .copy_text(recovery_path_clipboard_text(&recovery.destination));
    }
}

const fn document_input_event_survives_modal_transition(event: &egui::Event) -> bool {
    matches!(
        event,
        egui::Event::Cut
            | egui::Event::Paste(_)
            | egui::Event::Text(_)
            | egui::Event::Key { pressed: true, .. }
            | egui::Event::Ime(_)
    )
}

enum PersistenceText {
    Steady(&'static str),
    Receipt { text: String, remaining: Duration },
}

fn persistence_status_label(document: &Document, external_memory_at_risk: bool) -> &'static str {
    if document.is_dirty() || external_memory_at_risk {
        "Modified"
    } else if document.path().is_none() {
        "Unsaved"
    } else {
        "Saved"
    }
}

fn preferred_view_for_path(path: &std::path::Path) -> DocumentView {
    let is_markdown = path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("markdown")
    });
    if is_markdown {
        DocumentView::Markdown
    } else {
        DocumentView::Text
    }
}

const fn pending_abandon_prompt(action: PendingAbandonAction) -> &'static str {
    match action {
        PendingAbandonAction::New => "Save your changes before creating a new document?",
        PendingAbandonAction::Open => "Save your changes before opening another file?",
        PendingAbandonAction::Reload => "Save your changes before reloading from disk?",
        PendingAbandonAction::Quit => "Save your changes before closing Noter?",
    }
}

fn edit_timestamp(ui: &egui::Ui) -> EditTimestamp {
    let seconds = ui.input(|input| input.time);
    let elapsed = Duration::try_from_secs_f64(seconds).unwrap_or_default();
    EditTimestamp::new(elapsed)
}

fn direct_input_origin(ui: &egui::Ui, fallback: EditOrigin) -> EditOrigin {
    ui.input(|input| {
        if input
            .events
            .iter()
            .any(|event| matches!(event, egui::Event::Paste(_)))
        {
            EditOrigin::Paste
        } else {
            fallback
        }
    })
}

fn set_editor_name(ui: &egui::Ui, id: egui::Id, name: &'static str) {
    ui.ctx()
        .accesskit_node_builder(id, |node| node.set_label(name));
}

fn byte_at_or_before(source: &str, position: usize) -> usize {
    let mut position = position.min(source.len());
    while !source.is_char_boundary(position) {
        position = position.saturating_sub(1);
    }
    position
}

fn caret_line_column(source: &str, position: usize) -> (usize, usize) {
    let position = byte_at_or_before(source, position);
    let mut line = 1_usize;
    let mut column = 1_usize;
    let mut characters = source[..position].chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\r' => {
                if characters.peek() == Some(&'\n') {
                    characters.next();
                }
                line = line.saturating_add(1);
                column = 1;
            }
            '\n' => {
                line = line.saturating_add(1);
                column = 1;
            }
            _ => column = column.saturating_add(1),
        }
    }
    (line, column)
}

fn selected_character_count(source: &str, selection: Selection) -> usize {
    let range = selection.ordered_range();
    source
        .get(range.start()..range.end())
        .map_or(0, |selected| selected.chars().count())
}

fn projected_replacement_length(
    source_len: usize,
    range: TextRange,
    replacement_len: usize,
) -> Option<usize> {
    let removed = range.end().checked_sub(range.start())?;
    source_len
        .checked_sub(removed)?
        .checked_add(replacement_len)
}

const fn valid_selection_or_end(source: &str, selection: Selection) -> Selection {
    if selection_is_valid(source, selection) {
        selection
    } else {
        Selection::caret(source.len())
    }
}

const fn selection_is_valid(source: &str, selection: Selection) -> bool {
    selection.anchor() <= source.len()
        && selection.active() <= source.len()
        && source.is_char_boundary(selection.anchor())
        && source.is_char_boundary(selection.active())
}

fn markdown_limit_message(byte_len: usize, limit: MarkdownProjectionLimit) -> String {
    format!(
        "Markdown Mode is unavailable because the current bounded renderer would exceed its {}. This {byte_len}-byte source remains fully available in Text Mode and can be edited there.",
        limit.description()
    )
}

#[cfg(feature = "screenshot-qa")]
struct ScreenshotCapture {
    path: PathBuf,
    frames_remaining: u8,
    requested: bool,
    completed: std::sync::Arc<std::sync::Mutex<Option<std::sync::Arc<egui::ColorImage>>>>,
}

#[cfg(feature = "screenshot-qa")]
impl ScreenshotCapture {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            frames_remaining: 5,
            requested: false,
            completed: std::sync::Arc::new(std::sync::Mutex::new(None)),
        }
    }
}

#[cfg(feature = "screenshot-qa")]
fn write_screenshot_png(path: &std::path::Path, image: &egui::ColorImage) -> std::io::Result<()> {
    const EXPORT_WIDTH: u32 = 1200;
    const EXPORT_HEIGHT: u32 = 760;

    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    let width = u32::try_from(image.resolution()[0])
        .map_err(|_| std::io::Error::other("screenshot width exceeds PNG limits"))?;
    let height = u32::try_from(image.resolution()[1])
        .map_err(|_| std::io::Error::other("screenshot height exceeds PNG limits"))?;
    let bytes = image
        .pixels()
        .iter()
        .flat_map(egui::Color32::to_srgba_unmultiplied)
        .collect::<Vec<_>>();
    let captured = image::RgbaImage::from_raw(width, height, bytes)
        .ok_or_else(|| std::io::Error::other("screenshot pixel count is inconsistent"))?;
    let exported = image::imageops::resize(
        &captured,
        EXPORT_WIDTH,
        EXPORT_HEIGHT,
        image::imageops::FilterType::Lanczos3,
    );
    exported
        .save_with_format(path, image::ImageFormat::Png)
        .map_err(std::io::Error::other)?;
    Ok(())
}

const fn dialog_remains_open(window_open: bool, close_clicked: bool) -> bool {
    window_open && !close_clicked
}

impl eframe::App for NoterApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.refresh_linux_desktop_session(ui.ctx());
        let idle_effect = self
            .active_choice_for_render(ui.ctx().theme())
            .idle_effect();
        if !self.idle_screen.show(ui.ctx(), idle_effect) {
            self.render_frame_with_parent(ui, Some(frame));
        }
        let active_choice = self.active_choice_for_render(ui.ctx().theme()).clone();
        theme::paint_crt_overlay_for_choice(ui.ctx(), &active_choice);
        #[cfg(feature = "screenshot-qa")]
        self.advance_screenshot_capture(ui.ctx());
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.theme_prefs.save(storage);
        storage.set_string(
            WORD_WRAP_STORAGE_KEY,
            self.text_wrap.storage_value().to_owned(),
        );
        storage.set_string(ZOOM_STORAGE_KEY, self.editor_zoom.storage_value());
    }
}

#[cfg(test)]
mod tests;
