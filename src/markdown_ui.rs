use std::ops::Range;

use eframe::egui;
use noter::core::edit::{EditOrigin, Selection};
use noter::core::line_endings::{
    LineEnding, LineEndingInsertionContext, LineEndingProfile, logical_lines,
};
use noter::core::markdown::{ActiveFormattingState, InlineFormatStyle, recoverable_emphasis_spans};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::bounded_text_input::{
    ImeCommitFocusRestore, ImeFrameState, ProjectedTextBuffer, SourceDisplayProjection,
    focused_ime_frame_state, retain_active_ime_commit_focus, sanitize_projected_text_events,
    take_events_after_ime_terminal, truncate_to_utf8_byte_limit,
};
use crate::keyboard_nav::{
    KeyboardPlatform, consume_navigation_gestures, editor_event_may_change_focus,
    editor_event_orders_input, resolve_navigation_gesture,
};

mod commands;
use commands::{
    apply_block_style, apply_markdown_command, close_inline_run_for_line_break,
    continue_or_exit_line_prefix, inline_marker_insertion_is_ambiguous, line_prefix_at,
    markdown_command_is_active, reopen_inline_run_around_text, selected_block_style,
};

const ACTIVE_EDITOR_ID: &str = "noter-markdown-active-block";
const MARKDOWN_EDITOR_ACCESSIBLE_NAME: &str = "Markdown source editor";
const EXPANDED_FORMAT_MIN_WIDTH: f32 = 480.0;
const FORMAT_BUTTON_SIZE: egui::Vec2 = egui::vec2(32.0, 28.0);
const CODE_BUTTON_SIZE: egui::Vec2 = egui::vec2(38.0, 28.0);
const BLOCK_STYLE_BUTTON_WIDTH: f32 = 112.0;
const BLOCK_HORIZONTAL_PADDING: i8 = 0;
const BLOCK_VERTICAL_PADDING: i8 = 3;
const BLOCK_GAP: f32 = 3.0;
const DRAG_AUTOSCROLL_EDGE: f32 = 28.0;
const DRAG_AUTOSCROLL_MAX_SPEED: f32 = 1080.0;
const DRAG_AUTOSCROLL_MAX_FRAME_SECONDS: f32 = 0.1;
const MARKER_FONT_SIZE: f32 = 0.1;
const BODY_WEIGHT: f32 = 400.0;
const HEADING_WEIGHT: f32 = 600.0;
const STRONG_WEIGHT: f32 = 700.0;
const BODY_LINE_HEIGHT_RATIO: f32 = 4.0 / 3.0;
const HEADING_LINE_HEIGHT_RATIO: f32 = 1.2;
const HEADING_SIZE_RATIOS: [f32; 6] = [
    28.0 / 15.0,
    24.0 / 15.0,
    21.0 / 15.0,
    18.0 / 15.0,
    16.0 / 15.0,
    1.0,
];
pub const PROTOTYPE_MARKDOWN_MAX_BYTES: usize = 1024 * 1024;
const PROTOTYPE_MARKDOWN_MAX_LOGICAL_LINES: usize = 8192;
const PROTOTYPE_MARKDOWN_MAX_LINE_BYTES: usize = 64 * 1024;
const PROTOTYPE_MARKDOWN_MAX_BLOCKS: usize = 512;
const PROTOTYPE_MARKDOWN_MAX_BLOCK_BYTES: usize = 64 * 1024;
const PROTOTYPE_MARKDOWN_MAX_PARSER_EVENTS: usize = 8192;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MarkdownProjectionLimit {
    SourceBytes,
    LogicalLines,
    LineBytes,
    Blocks,
    BlockBytes,
    ParserEvents,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MarkdownShowOutcome {
    Unchanged,
    Changed(EditOrigin),
    ProjectionLimitExceeded {
        limit: MarkdownProjectionLimit,
        origin: EditOrigin,
    },
}

impl MarkdownShowOutcome {
    pub const fn changed(self) -> bool {
        !matches!(self, Self::Unchanged)
    }

    pub const fn projection_limit(self) -> Option<MarkdownProjectionLimit> {
        match self {
            Self::ProjectionLimitExceeded { limit, .. } => Some(limit),
            Self::Unchanged | Self::Changed(_) => None,
        }
    }

    pub const fn origin(self) -> Option<EditOrigin> {
        match self {
            Self::Changed(origin) | Self::ProjectionLimitExceeded { origin, .. } => Some(origin),
            Self::Unchanged => None,
        }
    }
}

impl MarkdownProjectionLimit {
    pub const fn description(self) -> &'static str {
        match self {
            Self::SourceBytes => "1 MiB source-size limit",
            Self::LogicalLines => "8,192-line work budget",
            Self::LineBytes => "64 KiB line-length budget",
            Self::Blocks => "512-block layout budget",
            Self::BlockBytes => "64 KiB block-layout budget",
            Self::ParserEvents => "8,192-event parser budget",
        }
    }
}

fn expanded_toolbar_fits(available_width: f32) -> bool {
    available_width >= EXPANDED_FORMAT_MIN_WIDTH
}

fn direct_input_origin(ui: &egui::Ui) -> EditOrigin {
    ui.input(|input| {
        if input
            .events
            .iter()
            .any(|event| matches!(event, egui::Event::Paste(_)))
        {
            EditOrigin::Paste
        } else {
            EditOrigin::MarkdownInput
        }
    })
}

fn set_editor_name(ui: &egui::Ui, id: egui::Id, name: &'static str) {
    ui.ctx()
        .accesskit_node_builder(id, |node| node.set_label(name));
}

/// Holds `surrender_focus_on` across a `TextEdit` call when the active editor
/// already owns focus so same-frame keyboard input commits before an outside
/// click surrenders focus (egui 0.38's `WidgetAtom` runs pointer focus
/// surrender before the `TextEdit` atom closure processes keystrokes).
fn with_preserved_same_frame_focus<F>(
    ui: &mut egui::Ui,
    editor_accepts_input: bool,
    restore_focus: bool,
    show_edit: F,
) -> (egui::text_edit::TextEditOutput, bool, Option<Selection>)
where
    F: FnOnce(&mut egui::Ui) -> (egui::text_edit::TextEditOutput, bool, Option<Selection>),
{
    let previous_surrender = editor_accepts_input.then(|| {
        ui.ctx().options_mut(|options| {
            std::mem::replace(
                &mut options.input_options.surrender_focus_on,
                egui::SurrenderFocusOn::Never,
            )
        })
    });
    let result = show_edit(ui);
    if let Some(surrender_focus_on) = previous_surrender {
        ui.ctx().options_mut(|options| {
            options.input_options.surrender_focus_on = surrender_focus_on;
        });
        let should_surrender = match surrender_focus_on {
            egui::SurrenderFocusOn::Presses => {
                ui.input(|input| input.pointer.any_pressed()) && !result.0.response.hovered()
            }
            egui::SurrenderFocusOn::Clicks => result.0.response.clicked_elsewhere(),
            egui::SurrenderFocusOn::Never => false,
        };
        if should_surrender && !restore_focus {
            result.0.response.surrender_focus();
        }
    }
    result
}

fn show_projected_markdown_text_edit(
    ui: &mut egui::Ui,
    draft: &mut String,
    editor_id: egui::Id,
    maximum_draft_bytes: usize,
    insertion_context: LineEndingInsertionContext,
    rows: usize,
    layouter: &mut dyn FnMut(&egui::Ui, &dyn egui::TextBuffer, f32) -> std::sync::Arc<egui::Galley>,
) -> (egui::text_edit::TextEditOutput, bool, Option<Selection>) {
    let mut buffer = ProjectedTextBuffer::new(draft, maximum_draft_bytes, insertion_context);
    let editor = egui::TextEdit::multiline(&mut buffer)
        .id(editor_id)
        .font(egui::TextStyle::Body)
        .desired_width(f32::INFINITY)
        .desired_rows(rows)
        .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(
            BLOCK_HORIZONTAL_PADDING,
            BLOCK_VERTICAL_PADDING,
        )))
        .layouter(layouter);
    let output = editor.show(ui);
    set_editor_name(ui, output.response.id, MARKDOWN_EDITOR_ACCESSIBLE_NAME);
    let selection = output
        .cursor_range
        .and_then(|cursor_range| buffer.selection_to_source(cursor_range));
    (output, buffer.was_limited(), selection)
}

fn markdown_parser_options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_DEFINITION_LIST
}

pub fn markdown_projection_limit(source: &str) -> Option<MarkdownProjectionLimit> {
    if source.len() > PROTOTYPE_MARKDOWN_MAX_BYTES {
        return Some(MarkdownProjectionLimit::SourceBytes);
    }

    let mut logical_line_count = 0_usize;
    for line in logical_lines(source) {
        logical_line_count += 1;
        if logical_line_count > PROTOTYPE_MARKDOWN_MAX_LOGICAL_LINES {
            return Some(MarkdownProjectionLimit::LogicalLines);
        }
        if line.content().len() > PROTOTYPE_MARKDOWN_MAX_LINE_BYTES {
            return Some(MarkdownProjectionLimit::LineBytes);
        }
    }

    let parser = Parser::new_ext(source, markdown_parser_options()).into_offset_iter();
    let mut block_count = 0_usize;
    for (_, definition) in parser.reference_definitions().iter() {
        if let Some(limit) = count_projection_block(&mut block_count, &definition.span) {
            return Some(limit);
        }
    }

    let mut event_count = 0_usize;
    let mut depth = 0_usize;
    let mut current_start = None;
    let mut current_end = 0_usize;
    for (event, range) in parser {
        event_count += 1;
        if event_count > PROTOTYPE_MARKDOWN_MAX_PARSER_EVENTS {
            return Some(MarkdownProjectionLimit::ParserEvents);
        }
        match event {
            Event::Start(_) => {
                if depth == 0 {
                    current_start = Some(range.start);
                    current_end = range.end;
                }
                depth += 1;
            }
            Event::End(_) => {
                current_end = current_end.max(range.end);
                depth = depth.saturating_sub(1);
                if depth == 0
                    && let Some(start) = current_start.take()
                    && let Some(limit) =
                        count_projection_block(&mut block_count, &(start..current_end))
                {
                    return Some(limit);
                }
            }
            _ if depth == 0 => {
                if let Some(limit) = count_projection_block(&mut block_count, &range) {
                    return Some(limit);
                }
            }
            _ => current_end = current_end.max(range.end),
        }
    }
    None
}

fn count_projection_block(
    block_count: &mut usize,
    range: &Range<usize>,
) -> Option<MarkdownProjectionLimit> {
    if range.end.saturating_sub(range.start) > PROTOTYPE_MARKDOWN_MAX_BLOCK_BYTES {
        return Some(MarkdownProjectionLimit::BlockBytes);
    }
    *block_count += 1;
    (*block_count > PROTOTYPE_MARKDOWN_MAX_BLOCKS).then_some(MarkdownProjectionLimit::Blocks)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BlockStyle {
    Paragraph,
    Heading1,
    Heading2,
    Heading3,
    Heading4,
    Heading5,
    Heading6,
}

impl BlockStyle {
    const ALL: [Self; 7] = [
        Self::Paragraph,
        Self::Heading1,
        Self::Heading2,
        Self::Heading3,
        Self::Heading4,
        Self::Heading5,
        Self::Heading6,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Paragraph => "Paragraph",
            Self::Heading1 => "Heading 1",
            Self::Heading2 => "Heading 2",
            Self::Heading3 => "Heading 3",
            Self::Heading4 => "Heading 4",
            Self::Heading5 => "Heading 5",
            Self::Heading6 => "Heading 6",
        }
    }

    const fn heading_level(self) -> Option<usize> {
        match self {
            Self::Paragraph => None,
            Self::Heading1 => Some(1),
            Self::Heading2 => Some(2),
            Self::Heading3 => Some(3),
            Self::Heading4 => Some(4),
            Self::Heading5 => Some(5),
            Self::Heading6 => Some(6),
        }
    }

    const fn from_heading_level(level: u8) -> Option<Self> {
        match level {
            1 => Some(Self::Heading1),
            2 => Some(Self::Heading2),
            3 => Some(Self::Heading3),
            4 => Some(Self::Heading4),
            5 => Some(Self::Heading5),
            6 => Some(Self::Heading6),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BlockStyleState {
    Uniform(BlockStyle),
    Mixed,
    Unavailable,
}

impl BlockStyleState {
    const fn current(self) -> Option<BlockStyle> {
        match self {
            Self::Uniform(style) => Some(style),
            Self::Mixed | Self::Unavailable => None,
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Uniform(style) => style.label(),
            Self::Mixed => "Mixed",
            Self::Unavailable => "Unavailable",
        }
    }

    const fn is_available(self) -> bool {
        !matches!(self, Self::Unavailable)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MarkdownCommand {
    Bold,
    Italic,
    Link,
    InlineCode,
    BulletedList,
    Quote,
    Strikethrough,
}

impl MarkdownCommand {
    const WITH_SHORTCUTS: [Self; 3] = [Self::Bold, Self::Italic, Self::Link];

    const INLINE_AND_LINE: [Self; 7] = [
        Self::Bold,
        Self::Italic,
        Self::Link,
        Self::InlineCode,
        Self::Strikethrough,
        Self::BulletedList,
        Self::Quote,
    ];

    const fn description(self) -> &'static str {
        match self {
            Self::Bold => "Toggle strong emphasis on the selection",
            Self::Italic => "Toggle emphasis on the selection",
            Self::Link => "Toggle a Markdown link without inventing text or a URL",
            Self::InlineCode => "Toggle inline code on the selection",
            Self::BulletedList => "Toggle bullet markers on the active lines",
            Self::Quote => "Toggle quote markers on the active lines",
            Self::Strikethrough => "Toggle strikethrough on the selection",
        }
    }

    const fn menu_label(self) -> &'static str {
        match self {
            Self::Bold => "Bold",
            Self::Italic => "Italic",
            Self::Link => "Link",
            Self::InlineCode => "Inline code",
            Self::BulletedList => "Bulleted list",
            Self::Quote => "Quote",
            Self::Strikethrough => "Strikethrough",
        }
    }

    fn button_text(self) -> Option<egui::RichText> {
        match self {
            Self::Bold => Some(egui::RichText::new("B").strong().size(16.0)),
            Self::Strikethrough => Some(egui::RichText::new("S").strikethrough().size(16.0)),
            Self::InlineCode => Some(egui::RichText::new("</>").monospace().size(11.0)),
            Self::Italic | Self::Link | Self::BulletedList | Self::Quote => None,
        }
    }

    const fn button_size(self) -> egui::Vec2 {
        if matches!(self, Self::InlineCode) {
            CODE_BUTTON_SIZE
        } else {
            FORMAT_BUTTON_SIZE
        }
    }

    const fn sticky_inline_style(self) -> Option<InlineFormatStyle> {
        match self {
            Self::Bold => Some(InlineFormatStyle::Bold),
            Self::Italic => Some(InlineFormatStyle::Italic),
            Self::Strikethrough => Some(InlineFormatStyle::Strikethrough),
            Self::InlineCode => Some(InlineFormatStyle::InlineCode),
            Self::Link | Self::BulletedList | Self::Quote => None,
        }
    }

    const fn ends_group(self) -> bool {
        matches!(self, Self::Italic | Self::Strikethrough | Self::InlineCode)
    }

    const fn shortcut(self) -> Option<egui::KeyboardShortcut> {
        let key = match self {
            Self::Bold => egui::Key::B,
            Self::Italic => egui::Key::I,
            Self::Link => egui::Key::K,
            Self::InlineCode | Self::BulletedList | Self::Quote | Self::Strikethrough => {
                return None;
            }
        };
        Some(egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, key))
    }

    fn hover_text(self, context: &egui::Context) -> String {
        self.shortcut().map_or_else(
            || self.description().to_owned(),
            |shortcut| {
                format!(
                    "{} ({})",
                    self.description(),
                    context.format_shortcut(&shortcut)
                )
            },
        )
    }

    fn paint_icon(self, ui: &egui::Ui, response: &egui::Response, enabled: bool, selected: bool) {
        if !matches!(
            self,
            Self::Italic | Self::Link | Self::BulletedList | Self::Quote
        ) || !ui.is_rect_visible(response.rect)
        {
            return;
        }
        let color = if enabled {
            ui.style()
                .interact_selectable(response, selected)
                .fg_stroke
                .color
        } else {
            ui.visuals().widgets.noninteractive.fg_stroke.color
        };
        let painter = ui.painter();
        let center = response.rect.center();
        let stroke = egui::Stroke::new(1.6, color);
        match self {
            Self::Italic => {
                painter.line_segment(
                    [
                        center + egui::vec2(-1.0, -6.0),
                        center + egui::vec2(6.0, -6.0),
                    ],
                    stroke,
                );
                painter.line_segment(
                    [
                        center + egui::vec2(3.0, -6.0),
                        center + egui::vec2(-3.0, 6.0),
                    ],
                    stroke,
                );
                painter.line_segment(
                    [
                        center + egui::vec2(-6.0, 6.0),
                        center + egui::vec2(1.0, 6.0),
                    ],
                    stroke,
                );
            }
            Self::Link => {
                let left = center + egui::vec2(-3.5, 1.5);
                let right = center + egui::vec2(3.5, -1.5);
                painter.circle_stroke(left, 4.0, stroke);
                painter.circle_stroke(right, 4.0, stroke);
                painter.line_segment(
                    [
                        center + egui::vec2(-1.5, 0.7),
                        center + egui::vec2(1.5, -0.7),
                    ],
                    stroke,
                );
            }
            Self::BulletedList => {
                for offset in [-5.0, 0.0, 5.0] {
                    painter.circle_filled(center + egui::vec2(-6.0, offset), 1.4, color);
                    painter.line_segment(
                        [
                            center + egui::vec2(-2.0, offset),
                            center + egui::vec2(7.0, offset),
                        ],
                        stroke,
                    );
                }
            }
            Self::Quote => {
                for offset in [-3.5, 3.5] {
                    let mark = center + egui::vec2(offset, -1.5);
                    painter.circle_filled(mark, 2.1, color);
                    painter.line_segment(
                        [mark + egui::vec2(0.0, 1.0), mark + egui::vec2(-1.5, 5.0)],
                        stroke,
                    );
                }
            }
            Self::Bold | Self::InlineCode | Self::Strikethrough => {}
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingInlineReopen {
    marker: &'static str,
    caret_chars: usize,
}

#[derive(Debug)]
struct ActiveBlock {
    source_range: Range<usize>,
    draft: String,
    selection: CharSelection,
    editor_serial: u64,
    dirty: bool,
    pending_origin: Option<EditOrigin>,
    request_focus: bool,
    pending_reopen: Option<PendingInlineReopen>,
    ime_composition: Option<BlockImeComposition>,
    sticky_format: ActiveFormattingState,
}

#[derive(Debug)]
struct BlockImeComposition {
    draft: String,
    base_selection: CharSelection,
}

struct ActiveFrameCompletion<'a> {
    editor_id: egui::Id,
    changed: bool,
    sticky_before: Option<&'a str>,
    maximum_draft_bytes: usize,
    finish_requested: bool,
    input_origin: EditOrigin,
    ime_focus_restore: Option<ImeCommitFocusRestore>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum NativeClipboardAction {
    Copy,
    Cut,
}

fn closing_delimiter_step_chars(
    draft: &str,
    caret_byte: usize,
    style: InlineFormatStyle,
) -> Option<usize> {
    let rest = draft.get(caret_byte..)?;
    let (delimiter_char, expected_run) = match style {
        InlineFormatStyle::Bold => {
            if rest.starts_with("__") {
                ('_', 2)
            } else {
                ('*', 2)
            }
        }
        InlineFormatStyle::Italic => {
            if rest.starts_with('_') {
                ('_', 1)
            } else {
                ('*', 1)
            }
        }
        InlineFormatStyle::Strikethrough => ('~', 2),
        InlineFormatStyle::InlineCode => ('`', 1),
    };
    let run = rest.chars().take_while(|&ch| ch == delimiter_char).count();
    if run == expected_run
        || (run == 3
            && matches!(style, InlineFormatStyle::Bold | InlineFormatStyle::Italic)
            && matches!(delimiter_char, '*' | '_'))
    {
        Some(run)
    } else {
        None
    }
}

impl ActiveBlock {
    fn new(source_range: Range<usize>, draft: String, editor_serial: u64) -> Self {
        let end = draft.chars().count();
        Self {
            source_range,
            draft,
            selection: CharSelection::caret(end),
            editor_serial,
            dirty: false,
            pending_origin: None,
            request_focus: true,
            pending_reopen: None,
            ime_composition: None,
            sticky_format: ActiveFormattingState::new(),
        }
    }

    fn editor_id(&self) -> egui::Id {
        egui::Id::unique((ACTIVE_EDITOR_ID, self.editor_serial))
    }

    fn apply(&mut self, command: MarkdownCommand) {
        self.cancel_ime_composition();
        let range = self.selection.ordered_range();
        if range.start == range.end
            && let Some(style) = command.sticky_inline_style()
        {
            let caret_byte = self.selection.to_byte_selection(&self.draft).active();
            if markdown_command_is_active(&self.draft, range, command) {
                if let Some(step_chars) =
                    closing_delimiter_step_chars(&self.draft, caret_byte, style)
                {
                    self.selection = CharSelection::caret(self.selection.active + step_chars);
                }
                self.sticky_format.clear();
            } else if self.sticky_format.contains(style)
                || !inline_marker_insertion_is_ambiguous(
                    &self.draft,
                    &(caret_byte..caret_byte),
                    style.marker(),
                )
            {
                self.sticky_format.toggle(style, caret_byte);
            }
            self.request_focus = true;
            return;
        }
        self.sticky_format.clear();
        let result = apply_markdown_command(&self.draft, range, command);
        self.draft = result.text;
        self.selection = self.selection.with_ordered_range(result.selection);
        self.dirty = true;
        self.pending_origin = Some(EditOrigin::MarkdownFormatting);
        self.request_focus = true;
        self.pending_reopen = None;
    }

    fn apply_block_style(&mut self, style: BlockStyle) {
        self.cancel_ime_composition();
        self.sticky_format.clear();
        let result = apply_block_style(&self.draft, self.selection.ordered_range(), style);
        let changed = result.text != self.draft;
        self.draft = result.text;
        self.selection = self.selection.with_ordered_range(result.selection);
        if changed {
            self.dirty = true;
            self.pending_origin = Some(EditOrigin::MarkdownFormatting);
            self.pending_reopen = None;
        }
        self.request_focus = true;
    }

    fn command_is_active(&self, command: MarkdownCommand) -> bool {
        markdown_command_is_active(&self.draft, self.selection.ordered_range(), command)
            || command
                .sticky_inline_style()
                .is_some_and(|style| self.sticky_format.contains(style))
    }

    fn finish_active_editor_frame(
        &mut self,
        ui: &egui::Ui,
        completion: ActiveFrameCompletion<'_>,
        mut output: egui::text_edit::TextEditOutput,
    ) -> bool {
        self.apply_sticky_formatting_post_input(
            completion.sticky_before,
            completion.changed,
            completion.maximum_draft_bytes,
            &mut output.state,
        );
        if completion.finish_requested {
            ui.input_mut(|input| input.events.retain(|event| !is_plain_escape_press(event)));
        }
        if completion.changed {
            self.dirty = true;
            self.pending_origin.get_or_insert(completion.input_origin);
        }
        // Shared document history owns Undo and Redo. Discard egui's whole-string
        // snapshots so an active block cannot retain an independent history.
        output.state.clear_undoer();
        output.state.store(ui.ctx(), output.response.id);
        if let Some(restore) = completion.ime_focus_restore {
            restore.restore(ui, completion.editor_id);
        }
        completion.changed
    }

    fn apply_sticky_formatting_post_input(
        &mut self,
        before: Option<&str>,
        changed: bool,
        maximum_draft_bytes: usize,
        output_state: &mut egui::text_edit::TextEditState,
    ) {
        if self.ime_composition.is_some() {
            return;
        }
        let Some(before) = before else {
            return;
        };
        if self.selection.anchor != self.selection.active {
            self.sticky_format.clear();
            return;
        }
        if changed {
            if let Some(synthesis) =
                self.sticky_format
                    .apply_post_edit(before, &self.draft, maximum_draft_bytes)
            {
                let caret_byte = synthesis.caret_byte();
                self.draft = synthesis.into_text();
                let caret_chars = self.draft[..caret_byte].chars().count();
                self.selection = CharSelection::caret(caret_chars);
                output_state.cursor.set_char_range(self.display_selection());
            }
        } else {
            let caret_byte = self.selection.to_byte_selection(&self.draft).active();
            self.sticky_format.reconcile_caret(caret_byte);
        }
    }

    fn cancel_ime_composition(&mut self) {
        if let Some(composition) = self.ime_composition.take() {
            self.selection = composition.base_selection;
        }
    }

    fn displayed_draft(&self) -> &str {
        self.ime_composition
            .as_ref()
            .map_or(self.draft.as_str(), |composition| {
                composition.draft.as_str()
            })
    }

    fn display_selection(&self) -> Option<egui::text::CCursorRange> {
        let draft = self.displayed_draft();
        SourceDisplayProjection::new(draft)
            .selection_to_display(self.selection.to_byte_selection(draft))
    }

    fn ordered_display_range(&self) -> Range<usize> {
        self.display_selection().map_or(0..0, |selection| {
            usize::from(selection.secondary.index).min(usize::from(selection.primary.index))
                ..usize::from(selection.secondary.index).max(usize::from(selection.primary.index))
        })
    }

    fn prepare_text_edit_state(
        &mut self,
        ui: &egui::Ui,
        editor_id: egui::Id,
        restore_selection: bool,
    ) -> bool {
        let mut state = egui::TextEdit::load_state(ui.ctx(), editor_id).unwrap_or_default();
        let restore_focus = self.request_focus;
        if restore_focus || restore_selection {
            state.cursor.set_char_range(self.display_selection());
            if restore_focus {
                ui.memory_mut(|memory| memory.request_focus(editor_id));
                self.request_focus = false;
            }
        }
        state.clear_undoer();
        state.store(ui.ctx(), editor_id);
        restore_focus
    }

    fn prepare_ime_input(
        &mut self,
        ui: &egui::Ui,
        editor_id: egui::Id,
        maximum_draft_bytes: usize,
        insertion_context: LineEndingInsertionContext,
    ) -> (ImeFrameState, bool) {
        let composition_was_active = self.ime_composition.is_some();
        let state_before_sanitizing =
            focused_ime_frame_state(ui, editor_id, composition_was_active);
        if self.ime_composition.is_none() && state_before_sanitizing != ImeFrameState::None {
            self.ime_composition = Some(BlockImeComposition {
                draft: self.draft.clone(),
                base_selection: self.selection,
            });
        }
        let input_was_limited = sanitize_projected_text_events(
            ui,
            editor_id,
            self.displayed_draft(),
            maximum_draft_bytes,
            insertion_context,
        );
        (
            focused_ime_frame_state(ui, editor_id, composition_was_active),
            input_was_limited,
        )
    }

    fn editable_draft(&mut self) -> &mut String {
        self.ime_composition
            .as_mut()
            .map_or(&mut self.draft, |composition| &mut composition.draft)
    }

    fn apply_native_clipboard_action(
        &mut self,
        ui: &egui::Ui,
        action: NativeClipboardAction,
    ) -> bool {
        let selected = self
            .selection
            .to_byte_selection(&self.draft)
            .ordered_range();
        let Some(exact_source) = self.draft.get(selected.start()..selected.end()) else {
            return false;
        };
        if exact_source.is_empty() {
            return false;
        }
        ui.ctx().copy_text(exact_source.to_owned());
        if action == NativeClipboardAction::Copy {
            return false;
        }

        self.draft
            .replace_range(selected.start()..selected.end(), "");
        self.selection = CharSelection::caret(byte_index_to_char(&self.draft, selected.start()));
        self.pending_reopen = None;
        self.dirty = true;
        self.pending_origin.get_or_insert(EditOrigin::MarkdownInput);
        true
    }

    fn resolve_projected_ime_input(
        &mut self,
        ui: &egui::Ui,
        ime_state: ImeFrameState,
        widget_changed: bool,
        widget_source_selection: Option<Selection>,
        state: &mut egui::text_edit::TextEditState,
        rejected_cancelled_enter: bool,
    ) -> bool {
        let widget_selection = widget_source_selection.map_or(self.selection, |selection| {
            CharSelection::from_byte_selection(self.displayed_draft(), selection)
        });
        self.resolve_ime_input(
            ui,
            ime_state,
            widget_changed,
            widget_selection,
            state,
            rejected_cancelled_enter,
        )
    }

    fn resolve_ime_input(
        &mut self,
        ui: &egui::Ui,
        mut ime_state: ImeFrameState,
        mut widget_changed: bool,
        widget_selection: CharSelection,
        state: &mut egui::text_edit::TextEditState,
        rejected_cancelled_enter: bool,
    ) -> bool {
        if rejected_cancelled_enter {
            // TextEdit collapses a selection even when the bounded buffer
            // rejects the paired Enter. Treat that attempted terminal as a
            // cancellation so the authoritative selection is restored too.
            ime_state = ImeFrameState::Cancelled;
            widget_changed = false;
        }
        match ime_state {
            ImeFrameState::Composing => false,
            ImeFrameState::Committed => {
                if let Some(composition) = self.ime_composition.take() {
                    let changed = composition.draft != self.draft;
                    self.draft = composition.draft;
                    self.selection = widget_selection;
                    changed
                } else {
                    self.selection = widget_selection;
                    widget_changed
                }
            }
            ImeFrameState::Cancelled => {
                self.cancel_ime_composition();
                state.cursor.set_char_range(self.display_selection());
                ui.ctx().request_repaint();
                false
            }
            ImeFrameState::None => {
                if self.ime_composition.is_some() {
                    self.cancel_ime_composition();
                    false
                } else {
                    self.selection = widget_selection;
                    widget_changed
                }
            }
        }
    }

    fn apply_line_break_and_reopen_policy(
        &mut self,
        ui: &egui::Ui,
        maximum_draft_bytes: usize,
        insertion_context: LineEndingInsertionContext,
    ) -> (bool, bool) {
        if self.selection.anchor != self.selection.active {
            self.pending_reopen = None;
            return (false, false);
        }

        if let Some(pending) = self.pending_reopen
            && self.selection.active != pending.caret_chars
        {
            self.pending_reopen = None;
        }

        let (reopened, reopen_was_limited) = if let Some(pending) = self.pending_reopen
            && let Some(insert) = take_leading_nonbreak_inserts(
                ui,
                maximum_draft_bytes.saturating_sub(self.draft.len()),
            ) {
            if let Some((text, caret)) = reopen_inline_run_around_text(
                &self.draft,
                self.selection.active,
                pending.marker,
                &insert.text,
            )
            .filter(|(text, _)| text.len() <= maximum_draft_bytes)
            {
                self.draft = text;
                self.selection = CharSelection::caret(caret);
            } else if !insert.text.is_empty() {
                let byte = char_index_to_byte(&self.draft, self.selection.active);
                self.draft.insert_str(byte, &insert.text);
                self.selection =
                    CharSelection::caret(self.selection.active + insert.text.chars().count());
            }
            self.pending_reopen = None;
            let changed = !insert.text.is_empty();
            if changed {
                self.dirty = true;
                self.pending_origin.get_or_insert(insert.origin);
            }
            (changed, insert.was_limited)
        } else {
            (false, false)
        };

        let caret = self.selection.active;
        let caret_byte = char_index_to_byte(&self.draft, caret);
        let Some(ending) = insertion_context.insertion_at(&self.draft, caret_byte) else {
            return (reopened, reopen_was_limited);
        };
        let handles_enter = close_inline_run_for_line_break(&self.draft, caret, ending).is_some()
            || continue_or_exit_line_prefix(&self.draft, caret, ending).is_some();
        let enter_count = if handles_enter {
            consume_leading_plain_enters(ui)
        } else {
            0
        };
        let mut handled_break = false;
        let mut break_was_limited = false;
        for _ in 0..enter_count {
            let (changed, was_limited) =
                self.apply_consumed_enter_break(maximum_draft_bytes, insertion_context);
            handled_break |= changed;
            break_was_limited |= was_limited;
        }

        (
            reopened || handled_break,
            reopen_was_limited || break_was_limited,
        )
    }

    fn apply_consumed_enter_break(
        &mut self,
        maximum_draft_bytes: usize,
        insertion_context: LineEndingInsertionContext,
    ) -> (bool, bool) {
        let caret = self.selection.active;
        let caret_byte = char_index_to_byte(&self.draft, caret);
        let Some(ending) = insertion_context.insertion_at(&self.draft, caret_byte) else {
            return (false, false);
        };
        let prefix = line_prefix_at(&self.draft, caret);
        if let Some(closed) = close_inline_run_for_line_break(&self.draft, caret, ending) {
            let mut text = closed.text;
            let mut next_caret = closed.caret_chars;
            if let Some(prefix) = prefix.as_ref().filter(|prefix| !prefix.rest_is_empty) {
                let byte = char_index_to_byte(&text, next_caret);
                text.insert_str(byte, &prefix.marker);
                next_caret += prefix.marker.chars().count();
            }
            if text.len() > maximum_draft_bytes {
                return (false, true);
            }
            self.draft = text;
            self.selection = CharSelection::caret(next_caret);
            self.pending_reopen = Some(PendingInlineReopen {
                marker: closed.marker,
                caret_chars: next_caret,
            });
            self.dirty = true;
            self.pending_origin.get_or_insert(EditOrigin::MarkdownInput);
            return (true, false);
        }
        if let Some((text, next_caret)) = continue_or_exit_line_prefix(&self.draft, caret, ending) {
            if text.len() > maximum_draft_bytes {
                return (false, true);
            }
            self.draft = text;
            self.selection = CharSelection::caret(next_caret);
            self.pending_reopen = None;
            self.dirty = true;
            self.pending_origin.get_or_insert(EditOrigin::MarkdownInput);
            return (true, false);
        }
        if ending.as_str().len() > maximum_draft_bytes.saturating_sub(self.draft.len()) {
            return (false, true);
        }
        self.draft.insert_str(caret_byte, ending.as_str());
        self.selection = CharSelection::caret(caret + ending.as_str().chars().count());
        self.pending_reopen = None;
        self.dirty = true;
        self.pending_origin.get_or_insert(EditOrigin::MarkdownInput);
        (true, false)
    }

    fn apply_focused_editor_input(
        &mut self,
        ui: &egui::Ui,
        os: egui::os::OperatingSystem,
        maximum_draft_bytes: usize,
        insertion_context: LineEndingInsertionContext,
    ) -> (bool, bool, bool) {
        let gestures = consume_navigation_gestures(ui, KeyboardPlatform::from_egui(os));
        let restored_navigation = if gestures.is_empty() {
            false
        } else {
            self.cancel_ime_composition();
            let mut next = self.selection.to_byte_selection(&self.draft);
            for gesture in gestures {
                next = gesture.apply(&self.draft, next);
            }
            self.selection = CharSelection::from_byte_selection(&self.draft, next);
            true
        };
        let restored_ime_cancel = self.ime_composition.is_some()
            && ui.input(|input| input.events.iter().any(is_plain_enter_press))
            && {
                self.cancel_ime_composition();
                true
            };
        let (restored_break, input_was_limited) = if self.ime_composition.is_some() {
            (false, false)
        } else {
            self.apply_line_break_and_reopen_policy(ui, maximum_draft_bytes, insertion_context)
        };
        (
            restored_navigation || restored_ime_cancel || restored_break,
            input_was_limited,
            restored_ime_cancel,
        )
    }

    fn apply_pre_widget_input(
        &mut self,
        ui: &egui::Ui,
        editor_accepts_input: bool,
        maximum_draft_bytes: usize,
        insertion_context: LineEndingInsertionContext,
        native_clipboard_action: Option<NativeClipboardAction>,
    ) -> (bool, bool, bool, bool) {
        let native_cut_changed = native_clipboard_action
            .is_some_and(|action| self.apply_native_clipboard_action(ui, action));
        // Apply pure word/line-home/document policy before TextEdit so Markdown
        // shares one path with Text Mode and unit tests. Plain arrows stay with
        // egui for platform grapheme movement.
        let (policy_restored_selection, input_was_limited, cancelled_ime_for_plain_enter) =
            if editor_accepts_input {
                self.apply_focused_editor_input(
                    ui,
                    ui.ctx().os(),
                    maximum_draft_bytes,
                    insertion_context,
                )
            } else {
                (false, false, false)
            };
        (
            native_cut_changed,
            native_cut_changed || policy_restored_selection,
            input_was_limited,
            cancelled_ime_for_plain_enter,
        )
    }

    fn block_style(&self) -> BlockStyleState {
        selected_block_style(&self.draft, self.selection.ordered_range())
    }

    fn source_selection(&self) -> Option<Selection> {
        let anchor = self
            .source_range
            .start
            .checked_add(char_index_to_byte(&self.draft, self.selection.anchor))?;
        let active = self
            .source_range
            .start
            .checked_add(char_index_to_byte(&self.draft, self.selection.active))?;
        Some(Selection::new(anchor, active))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct CharSelection {
    anchor: usize,
    active: usize,
}

impl CharSelection {
    const fn new(anchor: usize, active: usize) -> Self {
        Self { anchor, active }
    }

    const fn caret(position: usize) -> Self {
        Self::new(position, position)
    }

    fn ordered_range(self) -> Range<usize> {
        self.anchor.min(self.active)..self.anchor.max(self.active)
    }

    const fn with_ordered_range(self, range: Range<usize>) -> Self {
        if self.anchor <= self.active {
            Self::new(range.start, range.end)
        } else {
            Self::new(range.end, range.start)
        }
    }

    /// Converts character indices into the pure caret byte selection.
    fn to_byte_selection(self, source: &str) -> Selection {
        Selection::new(
            char_index_to_byte(source, self.anchor),
            char_index_to_byte(source, self.active),
        )
    }

    /// Builds a character selection from a validated UTF-8 byte selection.
    fn from_byte_selection(source: &str, selection: Selection) -> Self {
        Self::new(
            byte_index_to_char(source, selection.anchor()),
            byte_index_to_char(source, selection.active()),
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct RenderedDragSelection {
    anchor: RenderedSourceCursor,
    active: RenderedSourceCursor,
}

impl RenderedDragSelection {
    const fn new(anchor: RenderedSourceCursor) -> Self {
        Self {
            anchor,
            active: anchor,
        }
    }

    fn source_selection(self) -> Selection {
        match self.anchor.order_key().cmp(&self.active.order_key()) {
            std::cmp::Ordering::Less => {
                Selection::new(self.anchor.selection_start, self.active.selection_end)
            }
            std::cmp::Ordering::Equal => Selection::caret(self.anchor.selection_start),
            std::cmp::Ordering::Greater => {
                Selection::new(self.anchor.selection_end, self.active.selection_start)
            }
        }
    }

    fn remap_after_replacement(
        self,
        replaced: &Range<usize>,
        replacement_len: usize,
    ) -> Option<Self> {
        Some(Self {
            anchor: self
                .anchor
                .remap_after_replacement(replaced, replacement_len)?,
            active: self
                .active
                .remap_after_replacement(replaced, replacement_len)?,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct RenderedSourceCursor {
    block_start: usize,
    rendered_index: usize,
    selection_start: usize,
    selection_end: usize,
}

impl RenderedSourceCursor {
    const fn order_key(self) -> (usize, usize) {
        (self.block_start, self.rendered_index)
    }

    fn remap_after_replacement(
        self,
        replaced: &Range<usize>,
        replacement_len: usize,
    ) -> Option<Self> {
        Some(Self {
            block_start: remap_disjoint_position(self.block_start, replaced, replacement_len)?,
            rendered_index: self.rendered_index,
            selection_start: remap_disjoint_position(
                self.selection_start,
                replaced,
                replacement_len,
            )?,
            selection_end: remap_disjoint_position(self.selection_end, replaced, replacement_len)?,
        })
    }
}

#[derive(Clone, Copy, Debug)]
struct RenderedPointerTarget {
    cursor: RenderedSourceCursor,
    vertical_distance: f32,
}

impl RenderedPointerTarget {
    fn replace_if_nearer(self, target: &mut Option<Self>) {
        if target.as_ref().is_none_or(|current| {
            self.vertical_distance
                .total_cmp(&current.vertical_distance)
                .is_lt()
        }) {
            *target = Some(self);
        }
    }
}

struct RenderedActivation {
    source_selection: Selection,
}

impl RenderedActivation {
    fn remap_after_replacement(
        self,
        replaced: &Range<usize>,
        replacement_len: usize,
    ) -> Option<Self> {
        Some(Self {
            source_selection: remap_disjoint_selection(
                self.source_selection,
                replaced,
                replacement_len,
            )?,
        })
    }
}

#[derive(Debug)]
struct RenderedSourceMap {
    source_span_for_rendered_character: Vec<Range<usize>>,
}

impl RenderedSourceMap {
    fn source_selection(&self, rendered: CharSelection) -> CharSelection {
        let rendered_count = self.source_span_for_rendered_character.len();
        let anchor = rendered.anchor.min(rendered_count);
        let active = rendered.active.min(rendered_count);
        match anchor.cmp(&active) {
            std::cmp::Ordering::Less => {
                CharSelection::new(self.start_boundary(anchor), self.end_boundary(active))
            }
            std::cmp::Ordering::Equal => CharSelection::caret(self.start_boundary(anchor)),
            std::cmp::Ordering::Greater => {
                CharSelection::new(self.end_boundary(anchor), self.start_boundary(active))
            }
        }
    }

    fn start_boundary(&self, rendered_cursor: usize) -> usize {
        self.source_span_for_rendered_character
            .get(rendered_cursor)
            .map(|span| span.start)
            .or_else(|| {
                self.source_span_for_rendered_character
                    .last()
                    .map(|span| span.end)
            })
            .unwrap_or(0)
    }

    fn end_boundary(&self, rendered_cursor: usize) -> usize {
        rendered_cursor
            .checked_sub(1)
            .and_then(|index| self.source_span_for_rendered_character.get(index))
            .map_or_else(|| self.start_boundary(0), |span| span.end)
    }
}

struct MarkdownRenderProjection {
    job: egui::text::LayoutJob,
    source_map: RenderedSourceMap,
}

struct RenderedBlockLabel {
    response: egui::Response,
    galley: std::sync::Arc<egui::Galley>,
    source_map: RenderedSourceMap,
}

impl RenderedBlockLabel {
    fn cursor_at(&self, position: egui::Pos2) -> usize {
        let local_position = position - self.response.rect.left_top();
        self.galley.cursor_from_pos(local_position).index.into()
    }

    fn source_cursor_at(
        &self,
        position: egui::Pos2,
        source_range: &Range<usize>,
        source: &str,
    ) -> Option<RenderedSourceCursor> {
        let rendered_count = self.source_map.source_span_for_rendered_character.len();
        let rendered_index = if position.y < self.response.rect.top() {
            0
        } else if self.response.rect.bottom() < position.y {
            rendered_count
        } else {
            let clamped = egui::pos2(
                position
                    .x
                    .clamp(self.response.rect.left(), self.response.rect.right()),
                position
                    .y
                    .clamp(self.response.rect.top(), self.response.rect.bottom()),
            );
            self.cursor_at(clamped).min(rendered_count)
        };
        let source_character_count = source.chars().count();
        let selection_start_index = self.source_map.start_boundary(rendered_index);
        let selection_end_index = self.source_map.end_boundary(rendered_index);
        if source_character_count < selection_start_index
            || source_character_count < selection_end_index
        {
            return None;
        }
        let selection_start = source_range
            .start
            .checked_add(char_index_to_byte(source, selection_start_index))?;
        let selection_end = source_range
            .start
            .checked_add(char_index_to_byte(source, selection_end_index))?;
        if source_range.end < selection_start || source_range.end < selection_end {
            return None;
        }
        Some(RenderedSourceCursor {
            block_start: source_range.start,
            rendered_index,
            selection_start,
            selection_end,
        })
    }

    fn pointer_target(
        &self,
        position: egui::Pos2,
        source_range: &Range<usize>,
        source: &str,
    ) -> Option<RenderedPointerTarget> {
        let vertical_distance = if position.y < self.response.rect.top() {
            self.response.rect.top() - position.y
        } else if self.response.rect.bottom() < position.y {
            position.y - self.response.rect.bottom()
        } else {
            0.0
        };
        Some(RenderedPointerTarget {
            cursor: self.source_cursor_at(position, source_range, source)?,
            vertical_distance,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ToolbarAction {
    BlockStyle(BlockStyle),
    Command(MarkdownCommand),
}

#[derive(Default)]
pub struct MarkdownEditor {
    active: Option<ActiveBlock>,
    finished_selection: Option<Selection>,
    next_editor_serial: u64,
    rendered_drag: Option<RenderedDragSelection>,
    input_was_limited: bool,
    deferred_input_events: Vec<egui::Event>,
    deferred_input_owns_editor: bool,
    deferred_input_restored: bool,
}

impl MarkdownEditor {
    pub fn reset(&mut self) {
        self.active = None;
        self.finished_selection = None;
        self.rendered_drag = None;
        self.input_was_limited = false;
        self.deferred_input_events.clear();
        self.deferred_input_owns_editor = false;
        self.deferred_input_restored = false;
        self.next_editor_serial = self.next_editor_serial.wrapping_add(1);
    }

    pub fn take_input_was_limited(&mut self) -> bool {
        std::mem::take(&mut self.input_was_limited)
    }

    pub fn toolbar(&mut self, ui: &mut egui::Ui) {
        if !expanded_toolbar_fits(ui.available_width()) {
            let action = self.compact_toolbar(ui);
            self.apply_toolbar_action(action);
            return;
        }

        let enabled = self.active.is_some();
        let mut requested_action = self
            .block_style_selector(ui, enabled)
            .map(ToolbarAction::BlockStyle);
        ui.add_space(8.0);
        for command in MarkdownCommand::INLINE_AND_LINE {
            let selected = self
                .active
                .as_ref()
                .is_some_and(|active| active.command_is_active(command));
            let button = command
                .button_text()
                .map_or_else(|| egui::Button::new(""), egui::Button::new)
                .selected(selected);
            let response = ui
                .add_enabled(enabled, button.min_size(command.button_size()))
                .on_hover_text(command.hover_text(ui.ctx()))
                .on_disabled_hover_text(
                    "Click, press Enter or Space, or drag in formatted text to activate formatting",
                );
            response.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::Role::Button,
                    enabled,
                    selected,
                    command.menu_label(),
                )
            });
            command.paint_icon(ui, &response, enabled, selected);
            if response.clicked() {
                requested_action.get_or_insert(ToolbarAction::Command(command));
            }
            if command.ends_group() {
                ui.add_space(8.0);
            }
        }
        self.apply_toolbar_action(requested_action);
    }

    fn block_style_selector(&self, ui: &mut egui::Ui, enabled: bool) -> Option<BlockStyle> {
        let state = self.active.as_ref().map(ActiveBlock::block_style);
        let style_enabled = state.is_some_and(BlockStyleState::is_available);
        let current = state.and_then(BlockStyleState::current);
        let visible_label = state.map_or("Style", BlockStyleState::label);
        let mut requested = None;
        let response = ui
            .add_enabled_ui(style_enabled, |ui| {
                egui::ComboBox::from_id_salt("markdown-block-style")
                    .width(BLOCK_STYLE_BUTTON_WIDTH)
                    .selected_text(visible_label)
                    .show_ui(ui, |ui| {
                        ui.set_min_width(BLOCK_STYLE_BUTTON_WIDTH);
                        requested = show_block_style_options(ui, current);
                    })
                    .response
            })
            .inner;
        response.widget_info(|| {
            let mut info =
                egui::WidgetInfo::labeled(egui::Role::ComboBox, style_enabled, "Paragraph style");
            info.current_text_value = Some(visible_label.to_owned());
            info
        });
        if style_enabled {
            response.on_hover_text("Set paragraph style");
        } else if enabled {
            response.on_disabled_hover_text(
                "Paragraph styles are unavailable for this Markdown structure",
            );
        } else {
            response.on_disabled_hover_text(
                "Click, press Enter or Space, or drag in formatted text to activate formatting",
            );
        }
        requested
    }

    fn compact_toolbar(&self, ui: &mut egui::Ui) -> Option<ToolbarAction> {
        let enabled = self.active.is_some();
        let style_state = self.active.as_ref().map(ActiveBlock::block_style);
        let current_style = style_state.and_then(BlockStyleState::current);
        let style_enabled = style_state.is_some_and(BlockStyleState::is_available);
        let style_value = style_state.map_or("Style", BlockStyleState::label);
        let style_label = format!("Paragraph style: {style_value}");
        let mut requested_style = None;
        let mut requested_command = None;
        let response = ui
            .add_enabled_ui(enabled, |ui| {
                ui.menu_button("Format", |ui| {
                    let style_response = ui
                        .add_enabled_ui(style_enabled, |ui| {
                            ui.menu_button(style_label, |ui| {
                                requested_style = show_block_style_options(ui, current_style);
                            })
                            .response
                        })
                        .inner;
                    style_response.widget_info(|| {
                        let mut info = egui::WidgetInfo::labeled(
                            egui::Role::ComboBox,
                            style_enabled,
                            "Paragraph style",
                        );
                        info.current_text_value = Some(style_value.to_owned());
                        info
                    });
                    ui.separator();
                    for command in MarkdownCommand::INLINE_AND_LINE {
                        let selected = self
                            .active
                            .as_ref()
                            .is_some_and(|active| active.command_is_active(command));
                        let mut button = egui::Button::selectable(selected, command.menu_label());
                        if let Some(shortcut) = command.shortcut() {
                            button = button
                                .shortcut_text(ui.ctx().format_shortcut(&shortcut))
                                .gap(crate::app::MENU_SHORTCUT_GAP);
                        }
                        if ui
                            .add(button)
                            .on_hover_text(command.description())
                            .clicked()
                        {
                            requested_command = Some(command);
                            ui.close();
                        }
                    }
                });
            })
            .response;
        if !enabled {
            response.on_disabled_hover_text(
                "Click, press Enter or Space, or drag in formatted text to activate formatting",
            );
        }
        requested_style
            .map(ToolbarAction::BlockStyle)
            .or_else(|| requested_command.map(ToolbarAction::Command))
    }

    fn apply_toolbar_action(&mut self, action: Option<ToolbarAction>) {
        let Some(active) = self.active.as_mut() else {
            return;
        };
        let Some(action) = action else {
            return;
        };
        match action {
            ToolbarAction::BlockStyle(style) => active.apply_block_style(style),
            ToolbarAction::Command(command) => active.apply(command),
        }
    }

    fn apply_command(&mut self, command: MarkdownCommand) {
        if let Some(active) = self.active.as_mut() {
            active.apply(command);
        }
    }

    fn activate(&mut self, source_range: Range<usize>, draft: String) {
        self.next_editor_serial = self.next_editor_serial.wrapping_add(1);
        self.rendered_drag = None;
        self.active = Some(ActiveBlock::new(
            source_range,
            draft,
            self.next_editor_serial,
        ));
    }

    fn activate_with_selection(
        &mut self,
        source_range: Range<usize>,
        draft: String,
        selection: CharSelection,
    ) {
        let character_count = draft.chars().count();
        self.activate(source_range, draft);
        if let Some(active) = self.active.as_mut() {
            active.selection = CharSelection::new(
                selection.anchor.min(character_count),
                selection.active.min(character_count),
            );
        }
    }

    #[cfg(any(test, feature = "screenshot-qa"))]
    /// Opens the first source block so release screenshots show direct editing.
    pub(crate) fn activate_first_block(&mut self, source: &str) {
        let Some(range) = markdown_block_ranges(source).into_iter().next() else {
            return;
        };
        let Some(block) = source.get(range.clone()) else {
            return;
        };
        self.activate(range, block.to_owned());
        if let Some(active) = self.active.as_mut() {
            active.request_focus = false;
        }
    }

    #[cfg(feature = "screenshot-qa")]
    pub(crate) fn suppress_capture_focus(&self, context: &egui::Context) {
        if let Some(active) = self.active.as_ref() {
            context.memory_mut(|memory| memory.surrender_focus(active.editor_id()));
        }
    }

    pub const fn is_editing(&self) -> bool {
        self.active.is_some()
    }

    pub(crate) fn has_active_ime_composition(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|active| active.ime_composition.is_some())
    }

    pub fn source_selection(&self) -> Option<Selection> {
        self.active
            .as_ref()
            .and_then(ActiveBlock::source_selection)
            .or(self.finished_selection)
    }

    pub fn can_restore_source_selection(source: &str, selection: Selection) -> bool {
        restorable_source_edit_range(source, selection).is_some()
    }

    /// Writes a dirty active draft into `source` before selection restore or
    /// any other activation that would replace the active block.
    pub fn commit_pending_source(&mut self, source: &mut String) -> Option<EditOrigin> {
        self.sync_pending_command(source)
    }

    /// Restores a source-backed selection and optionally focuses its editor.
    ///
    /// Callers that may hold a dirty active draft must run
    /// [`Self::commit_pending_source`] first so restore cannot discard uncommitted
    /// formatting or typing. Non-modal controls use `request_focus = false` so
    /// their keyboard input remains active while the selected document match
    /// stays visible.
    pub fn restore_source_selection_with_focus(
        &mut self,
        source: &str,
        selection: Selection,
        request_focus: bool,
    ) -> bool {
        let Some((range, char_selection)) = source_edit_activation(source, selection) else {
            return false;
        };
        let block = &source[range.clone()];
        self.activate(range, block.to_owned());
        if let Some(block) = self.active.as_mut() {
            block.selection = char_selection;
            block.request_focus = request_focus;
        }
        true
    }

    pub fn show(&mut self, ui: &mut egui::Ui, source: &mut String) -> MarkdownShowOutcome {
        self.show_with_source_byte_limit(ui, source, PROTOTYPE_MARKDOWN_MAX_BYTES)
    }

    fn show_with_source_byte_limit(
        &mut self,
        ui: &mut egui::Ui,
        source: &mut String,
        maximum_source_bytes: usize,
    ) -> MarkdownShowOutcome {
        self.input_was_limited = false;
        self.finished_selection = None;
        let mut finish_serial = None;
        let mut changed_origin = self.sync_pending_command(source);
        if let Some(origin) = changed_origin
            && let Some(limit) = markdown_projection_limit(source)
        {
            return MarkdownShowOutcome::ProjectionLimitExceeded { limit, origin };
        }
        let line_endings = LineEndingProfile::detect(source);
        if !self.cancel_rendered_drag_on_escape_or_input_loss(ui) && self.rendered_drag.is_some() {
            self.retire_active();
        }
        let ranges = markdown_block_ranges(source);

        if ranges.is_empty() {
            if self.active.is_none() {
                self.activate(0..0, String::new());
            }
            let maximum_draft_bytes = self.maximum_active_draft_bytes(source, maximum_source_bytes);
            let (active_changed, finish_requested, active_draft_limit) =
                self.show_active_editor(ui, source, line_endings, maximum_draft_bytes);
            if finish_requested {
                finish_serial = self.active.as_ref().map(|active| active.editor_serial);
            }
            if active_changed && let Some(origin) = self.sync_pending_command(source) {
                changed_origin.get_or_insert(origin);
                if let Some(limit) =
                    active_draft_limit.or_else(|| markdown_projection_limit(source))
                {
                    return MarkdownShowOutcome::ProjectionLimitExceeded { limit, origin };
                }
            }
            ui.add_space(BLOCK_GAP);
            self.finish_if_requested(finish_serial);
            return changed_origin
                .map_or(MarkdownShowOutcome::Unchanged, MarkdownShowOutcome::Changed);
        }

        let active_range = self
            .active
            .as_ref()
            .map(|active| active.source_range.clone());
        let mut active_shown = false;
        let mut pending_activation = None;
        let mut active_draft_limit = None;
        let mut pointer_target = None;

        for range in ranges {
            let overlaps_active = active_range
                .as_ref()
                .is_some_and(|active| ranges_overlap(active, &range));
            if overlaps_active {
                if !active_shown {
                    let maximum_draft_bytes =
                        self.maximum_active_draft_bytes(source, maximum_source_bytes);
                    let (_, finish_requested, projection_limit) =
                        self.show_active_editor(ui, source, line_endings, maximum_draft_bytes);
                    if finish_requested {
                        finish_serial = self.active.as_ref().map(|active| active.editor_serial);
                    }
                    active_draft_limit = active_draft_limit.or(projection_limit);
                    ui.add_space(BLOCK_GAP);
                    active_shown = true;
                }
                continue;
            }
            if let Some(activation) =
                self.show_rendered_block(ui, source, range, &mut pointer_target)
            {
                // The newly activated range was rendered as formatted content
                // this pass and becomes its TextEdit on the next pass.
                pending_activation = Some(activation);
            }
        }

        self.update_rendered_drag(ui, pointer_target, &mut pending_activation);

        if self.active.is_some() && !active_shown && pending_activation.is_none() {
            self.active = None;
        }
        let pending_replacement = self.active.as_ref().and_then(|active| {
            active
                .dirty
                .then(|| (active.source_range.clone(), active.draft.len()))
        });
        let synchronized = self.sync_pending_command(source);
        if synchronized.is_some()
            && let Some((replaced, replacement_len)) = pending_replacement.as_ref()
        {
            self.remap_rendered_interaction(
                ui,
                &mut pending_activation,
                replaced,
                *replacement_len,
            );
        }
        if let Some(origin) = synchronized {
            changed_origin.get_or_insert(origin);
            if let Some(limit) = active_draft_limit.or_else(|| markdown_projection_limit(source)) {
                return MarkdownShowOutcome::ProjectionLimitExceeded { limit, origin };
            }
        }
        self.apply_rendered_activation(source, pending_activation);
        self.finish_if_requested(finish_serial);
        changed_origin.map_or(MarkdownShowOutcome::Unchanged, MarkdownShowOutcome::Changed)
    }

    fn update_rendered_drag(
        &mut self,
        ui: &egui::Ui,
        pointer_target: Option<RenderedPointerTarget>,
        pending_activation: &mut Option<RenderedActivation>,
    ) {
        if self.cancel_rendered_drag_on_escape_or_input_loss(ui) {
            return;
        }
        if let Some(drag) = self.rendered_drag.as_mut() {
            if let Some(target) = pointer_target {
                drag.active = target.cursor;
            }
            self.finished_selection = Some(drag.source_selection());
        }
        let (primary_down, primary_released) = ui.input(|input| {
            (
                input.pointer.button_down(egui::PointerButton::Primary),
                input.pointer.button_released(egui::PointerButton::Primary),
            )
        });
        if primary_down
            && self.rendered_drag.is_some()
            && let Some(position) = ui.input(|input| input.pointer.latest_pos())
        {
            let frame_seconds = ui.input(|input| input.stable_dt);
            let delta = rendered_drag_scroll_delta(position.y, ui.clip_rect(), frame_seconds);
            if delta != 0.0 {
                ui.scroll_with_delta(egui::vec2(0.0, delta));
                ui.ctx().request_repaint();
            }
        }
        if primary_released {
            if let Some(drag) = self.rendered_drag.take() {
                let source_selection = drag.source_selection();
                self.finished_selection = Some(source_selection);
                *pending_activation = Some(RenderedActivation { source_selection });
                clear_label_selection(ui);
            }
        } else if !primary_down && self.rendered_drag.is_some() {
            self.collapse_rendered_drag_to_anchor();
            clear_label_selection(ui);
        }
    }

    fn cancel_rendered_drag_on_escape_or_input_loss(&mut self, ui: &egui::Ui) -> bool {
        if self.rendered_drag.is_none() {
            return false;
        }
        let (escape_pressed, interaction_lost) = ui.input(|input| {
            let pointer_lost_without_release = input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::PointerGone))
                && !input.pointer.button_released(egui::PointerButton::Primary);
            let window_focus_lost = input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::WindowFocused(false)));
            (
                input.events.iter().any(is_plain_escape_press),
                pointer_lost_without_release || window_focus_lost,
            )
        });
        if !escape_pressed && !interaction_lost {
            return false;
        }
        // Collapse to the drag origin so the application-level selection does
        // not retain the aborted multi-block range through its lagged fallback.
        self.collapse_rendered_drag_to_anchor();
        clear_label_selection(ui);
        if escape_pressed {
            ui.input_mut(|input| input.events.retain(|event| !is_plain_escape_press(event)));
        }
        true
    }

    const fn collapse_rendered_drag_to_anchor(&mut self) {
        if let Some(drag) = self.rendered_drag.take() {
            self.finished_selection = Some(Selection::caret(drag.anchor.selection_start));
        } else {
            self.finished_selection = None;
        }
    }

    fn remap_rendered_interaction(
        &mut self,
        ui: &egui::Ui,
        pending_activation: &mut Option<RenderedActivation>,
        replaced: &Range<usize>,
        replacement_len: usize,
    ) {
        let mut invalidated = false;
        if let Some(drag) = self.rendered_drag.take() {
            self.rendered_drag = drag.remap_after_replacement(replaced, replacement_len);
            if let Some(remapped) = self.rendered_drag {
                self.finished_selection = Some(remapped.source_selection());
            } else {
                self.finished_selection = None;
                invalidated = true;
            }
        }
        if let Some(activation) = pending_activation.take() {
            *pending_activation = activation.remap_after_replacement(replaced, replacement_len);
            if let Some(remapped) = pending_activation.as_ref() {
                self.finished_selection = Some(remapped.source_selection);
            } else {
                self.finished_selection = None;
                invalidated = true;
            }
        }
        if invalidated {
            clear_label_selection(ui);
        }
    }

    fn apply_rendered_activation(&mut self, source: &str, activation: Option<RenderedActivation>) {
        let Some(activation) = activation else {
            return;
        };
        let Some((source_range, selection)) =
            source_edit_activation(source, activation.source_selection)
        else {
            self.finished_selection = None;
            return;
        };
        let block = &source[source_range.clone()];
        self.finished_selection = Some(activation.source_selection);
        self.activate_with_selection(source_range, block.to_owned(), selection);
    }

    fn maximum_active_draft_bytes(&self, source: &str, maximum_source_bytes: usize) -> usize {
        self.active.as_ref().map_or(maximum_source_bytes, |active| {
            let retained_source_bytes = source.len().saturating_sub(active.source_range.len());
            maximum_source_bytes.saturating_sub(retained_source_bytes)
        })
    }

    fn finish_active(&mut self) {
        self.retire_active();
        self.rendered_drag = None;
        self.deferred_input_events.clear();
    }

    fn retire_active(&mut self) {
        self.finished_selection = self
            .active
            .take()
            .as_ref()
            .and_then(ActiveBlock::source_selection);
    }

    fn finish_if_requested(&mut self, serial: Option<u64>) {
        let Some(serial) = serial else {
            return;
        };
        // Bind Escape finish to the serial that requested it so a same-frame
        // click activation cannot be retired by the previous block's Escape.
        if self
            .active
            .as_ref()
            .is_some_and(|active| active.editor_serial == serial)
        {
            self.finish_active();
        }
    }

    fn sync_pending_command(&mut self, source: &mut String) -> Option<EditOrigin> {
        let active = self.active.as_mut().filter(|active| active.dirty)?;
        if active.source_range.end > source.len()
            || !source.is_char_boundary(active.source_range.start)
            || !source.is_char_boundary(active.source_range.end)
        {
            // Keep the dirty draft visible. Writing against an invalid range is
            // refused, but uncommitted bytes must not be silently discarded.
            return None;
        }
        source.replace_range(active.source_range.clone(), &active.draft);
        active.source_range.end = active.source_range.start + active.draft.len();
        active.dirty = false;
        Some(
            active
                .pending_origin
                .take()
                .unwrap_or(EditOrigin::MarkdownInput),
        )
    }

    fn show_rendered_block(
        &mut self,
        ui: &mut egui::Ui,
        source: &str,
        range: Range<usize>,
        pointer_target: &mut Option<RenderedPointerTarget>,
    ) -> Option<RenderedActivation> {
        let block = &source[range.clone()];
        let frame = egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(
                BLOCK_HORIZONTAL_PADDING,
                BLOCK_VERTICAL_PADDING,
            ))
            .corner_radius(4);
        let label = frame
            .show(ui, |ui| {
                let projection = if is_reference_definition(block) {
                    reference_definition_projection(block, ui.style())
                } else {
                    markdown_render_projection(block, ui.style())
                };
                if is_block_quote(block) {
                    let label = ui
                        .horizontal_top(|ui| {
                            ui.add_space(12.0);
                            show_rendered_projection(ui, projection)
                        })
                        .inner;
                    ui.painter().vline(
                        label.response.rect.left() - 8.0,
                        label.response.rect.y_range(),
                        egui::Stroke::new(2.0, ui.visuals().weak_text_color()),
                    );
                    label
                } else {
                    show_rendered_projection(ui, projection)
                }
            })
            .inner;

        label
            .response
            .clone()
            .on_hover_cursor(egui::CursorIcon::Text);

        if label.response.drag_started_by(egui::PointerButton::Primary)
            && let Some(position) = ui.input(|input| input.pointer.press_origin())
            && let Some(anchor) = label.source_cursor_at(position, &range, block)
        {
            self.rendered_drag = Some(RenderedDragSelection::new(anchor));
        }
        if self.rendered_drag.is_some()
            && let Some(position) = ui.input(|input| input.pointer.interact_pos())
            && let Some(target) = label.pointer_target(position, &range, block)
        {
            target.replace_if_nearer(pointer_target);
        }
        let rendered_selection = if label.response.clicked() {
            Some(label.response.interact_pointer_pos().map_or_else(
                // Keyboard and AccessKit clicks have no pointer coordinate.
                // Start at the first rendered source boundary so hidden syntax
                // cannot receive an inaccessible caret.
                || CharSelection::caret(0),
                |position| CharSelection::caret(label.cursor_at(position)),
            ))
        } else {
            None
        };
        let activation = rendered_selection.and_then(|selection| {
            let source_selection = label.source_map.source_selection(selection);
            absolute_source_selection(&range, block, source_selection)
                .map(|source_selection| RenderedActivation { source_selection })
        });

        ui.add_space(BLOCK_GAP);
        activation
    }

    fn prepare_active_editor_input(
        &mut self,
        ui: &egui::Ui,
    ) -> (
        Option<ImeCommitFocusRestore>,
        bool,
        Option<NativeClipboardAction>,
    ) {
        if !self.deferred_input_restored {
            let _ = self.restore_deferred_input(ui);
        }
        let restored_deferred_input = std::mem::take(&mut self.deferred_input_restored);
        let editor_id = self.active.as_ref().map(ActiveBlock::editor_id);
        let ime_focus_restore = self.capture_ime_commit_focus(ui, editor_id);
        let editor_accepts_input = editor_id.is_some_and(|editor_id| {
            restored_deferred_input || ui.memory(|memory| memory.has_focus(editor_id))
        });
        if editor_accepts_input {
            self.serialize_next_ime_composition(ui);
            self.serialize_next_custom_input(ui);
        }
        let native_clipboard_action = self.take_native_clipboard_action(ui, editor_accepts_input);
        if editor_accepts_input && let Some(command) = Self::take_format_command(ui) {
            self.apply_command(command);
        }
        (
            ime_focus_restore,
            editor_accepts_input,
            native_clipboard_action,
        )
    }

    fn show_active_editor(
        &mut self,
        ui: &mut egui::Ui,
        source: &str,
        line_endings: LineEndingProfile,
        maximum_draft_bytes: usize,
    ) -> (bool, bool, Option<MarkdownProjectionLimit>) {
        let (ime_focus_restore, editor_accepts_input, native_clipboard_action) =
            self.prepare_active_editor_input(ui);
        let Some(active) = self.active.as_mut() else {
            return (false, false, None);
        };
        let Some(insertion_context) =
            line_endings.insertion_context(source, active.source_range.clone())
        else {
            return (false, false, None);
        };
        let editor_id = active.editor_id();
        let sticky_before = (!active.sticky_format.is_empty()).then(|| active.draft.clone());
        let (
            native_cut_changed,
            restore_selection,
            policy_was_limited,
            cancelled_ime_for_plain_enter,
        ) = active.apply_pre_widget_input(
            ui,
            editor_accepts_input,
            maximum_draft_bytes,
            insertion_context,
            native_clipboard_action,
        );
        self.input_was_limited |= policy_was_limited;
        let finish_requested = prepare_escape_finish(ui, editor_id);
        let input_origin = direct_input_origin(ui);
        let selection = active.ordered_display_range();
        let restore_focus = active.prepare_text_edit_state(ui, editor_id, restore_selection);
        let (ime_state, ime_input_was_limited) =
            active.prepare_ime_input(ui, editor_id, maximum_draft_bytes, insertion_context);
        self.input_was_limited |= ime_input_was_limited;
        let rows = logical_lines(active.displayed_draft()).count().max(1) + 1;

        let mut live_projection_limit = None;
        let mut layouter = |ui: &egui::Ui, buffer: &dyn egui::TextBuffer, wrap_width: f32| {
            let source = buffer.as_str();
            let selection =
                char_range_to_byte_range(source, bounded_char_range(source, selection.clone()));
            let layout = active_edit_layout(source, ui.style(), selection, wrap_width);
            live_projection_limit = live_projection_limit.or(layout.projection_limit);
            ui.fonts_mut(|fonts| fonts.layout_job(layout.job))
        };
        let (mut output, buffer_was_limited, widget_source_selection) =
            with_preserved_same_frame_focus(ui, editor_accepts_input, restore_focus, |ui| {
                show_projected_markdown_text_edit(
                    ui,
                    active.editable_draft(),
                    editor_id,
                    maximum_draft_bytes,
                    insertion_context,
                    rows,
                    &mut layouter,
                )
            });
        self.input_was_limited |= buffer_was_limited;
        if restore_focus {
            // Toolbar and mode clicks can surrender the focus requested before
            // TextEdit processes input. Reassert it after that pointer pass.
            output.response.request_focus();
        }
        retain_escape_focus(ui, editor_id);
        let widget_changed = active.resolve_projected_ime_input(
            ui,
            ime_state,
            output.response.changed(),
            widget_source_selection,
            &mut output.state,
            cancelled_ime_for_plain_enter
                && (policy_was_limited || ime_input_was_limited || buffer_was_limited),
        );
        let changed = active.finish_active_editor_frame(
            ui,
            ActiveFrameCompletion {
                editor_id,
                changed: native_cut_changed || widget_changed,
                sticky_before: sticky_before.as_deref(),
                maximum_draft_bytes,
                finish_requested,
                input_origin,
                ime_focus_restore,
            },
            output,
        );
        (
            changed,
            finish_requested,
            changed.then_some(live_projection_limit).flatten(),
        )
    }

    pub(crate) fn restore_deferred_input(&mut self, ui: &egui::Ui) -> bool {
        if self.deferred_input_events.is_empty() {
            return false;
        }
        ui.input_mut(|input| {
            self.deferred_input_events.append(&mut input.events);
            std::mem::swap(&mut self.deferred_input_events, &mut input.events);
        });
        self.deferred_input_restored = std::mem::take(&mut self.deferred_input_owns_editor);
        self.deferred_input_restored
    }

    pub(crate) fn discard_deferred_input(&mut self) {
        self.deferred_input_events.clear();
        self.deferred_input_owns_editor = false;
        self.deferred_input_restored = false;
    }

    pub(crate) const fn finish_input_frame(&mut self) {
        self.deferred_input_restored = false;
    }

    #[cfg(test)]
    pub(crate) const fn has_deferred_input(&self) -> bool {
        !self.deferred_input_events.is_empty()
    }

    pub(crate) fn owns_deferred_ime_commit(&self) -> bool {
        self.deferred_input_events
            .iter()
            .any(|event| matches!(event, egui::Event::Ime(egui::ImeEvent::Commit(_))))
    }

    #[cfg(test)]
    pub(crate) fn active_ime_draft(&self) -> Option<&str> {
        self.active
            .as_ref()?
            .ime_composition
            .as_ref()
            .map(|composition| composition.draft.as_str())
    }

    fn take_format_command(ui: &egui::Ui) -> Option<MarkdownCommand> {
        ui.input_mut(|input| {
            let (position, command) =
                input
                    .events
                    .iter()
                    .enumerate()
                    .find_map(|(position, event)| {
                        format_command_for_event(event).map(|command| (position, command))
                    })?;
            input.events.remove(position);
            Some(command)
        })
    }

    fn defer_editor_input(&mut self, deferred: &mut Vec<egui::Event>, owns_editor: bool) {
        let previous_was_empty = self.deferred_input_events.is_empty();
        let previous_owns_editor = self.deferred_input_owns_editor;
        deferred.append(&mut self.deferred_input_events);
        std::mem::swap(deferred, &mut self.deferred_input_events);
        self.deferred_input_owns_editor =
            owns_editor && (previous_was_empty || previous_owns_editor);
    }

    fn take_native_clipboard_action(
        &mut self,
        ui: &egui::Ui,
        editor_accepts_input: bool,
    ) -> Option<NativeClipboardAction> {
        if !editor_accepts_input {
            return None;
        }
        let composition_active = self
            .active
            .as_ref()
            .is_some_and(|active| active.ime_composition.is_some());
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
            // A preedit draft has no stable authoritative-source selection:
            // copying its canonical display could rewrite native endings, while
            // cutting it would mutate transient state that commit or cancel may
            // later replace. Consume the action without clipboard or document
            // effects until the composition reaches its ordered terminal event.
            (!composition_active).then_some(action)
        });
        if !deferred.is_empty() {
            self.defer_editor_input(&mut deferred, true);
            ui.ctx().request_repaint();
        }
        action
    }

    fn serialize_next_ime_composition(&mut self, ui: &egui::Ui) {
        let composition_was_active = self
            .active
            .as_ref()
            .is_some_and(|active| active.ime_composition.is_some());
        let mut deferred = take_events_after_ime_terminal(ui, true, composition_was_active);
        if !deferred.is_empty() {
            self.defer_editor_input(&mut deferred, true);
            ui.ctx().request_repaint();
        }
    }

    fn capture_ime_commit_focus(
        &self,
        ui: &egui::Ui,
        editor_id: Option<egui::Id>,
    ) -> Option<ImeCommitFocusRestore> {
        let composition_was_active = self
            .active
            .as_ref()
            .is_some_and(|active| active.ime_composition.is_some());
        editor_id.and_then(|editor_id| {
            retain_active_ime_commit_focus(ui, editor_id, composition_was_active)
        })
    }

    fn serialize_next_custom_input(&mut self, ui: &egui::Ui) {
        let mut deferred = Vec::new();
        let mut deferred_owns_editor = false;
        let platform = KeyboardPlatform::from_egui(ui.ctx().os());
        ui.input_mut(|input| {
            let Some(position) = input
                .events
                .iter()
                .position(|event| markdown_custom_input_event(event, platform))
            else {
                return;
            };
            if input.events[..position]
                .iter()
                .any(editor_event_orders_input)
            {
                deferred_owns_editor = !input.events[..position]
                    .iter()
                    .any(editor_event_may_change_focus);
                deferred = input.events.split_off(position);
            } else if position + 1 < input.events.len() {
                deferred_owns_editor = true;
                deferred = input.events.split_off(position + 1);
            }
        });
        if !deferred.is_empty() {
            self.defer_editor_input(&mut deferred, deferred_owns_editor);
            ui.ctx().request_repaint();
        }
    }
}

struct ActiveEditLayout {
    job: egui::text::LayoutJob,
    projection_limit: Option<MarkdownProjectionLimit>,
}

fn active_edit_layout(
    source: &str,
    style: &egui::Style,
    selection: Range<usize>,
    wrap_width: f32,
) -> ActiveEditLayout {
    if let Some(limit) = markdown_projection_limit(source) {
        let font_id = egui::TextStyle::Body.resolve(style);
        let text_color = style
            .visuals
            .override_text_color
            .unwrap_or_else(|| style.visuals.widgets.inactive.text_color());
        let mut job =
            egui::text::LayoutJob::simple(source.to_owned(), font_id, text_color, wrap_width);
        job.keep_trailing_whitespace = true;
        return ActiveEditLayout {
            job,
            projection_limit: Some(limit),
        };
    }

    let reveal = semantic_target_at_selection(source, &selection);
    let mut job = markdown_edit_layout(source, style, reveal);
    job.wrap.max_width = wrap_width;
    ActiveEditLayout {
        job,
        projection_limit: None,
    }
}

fn show_block_style_options(ui: &mut egui::Ui, current: Option<BlockStyle>) -> Option<BlockStyle> {
    for style in BlockStyle::ALL {
        if ui
            .add(egui::Button::selectable(
                current == Some(style),
                style.label(),
            ))
            .on_hover_text(match style {
                BlockStyle::Paragraph => "Remove an ATX heading marker from the selected lines",
                BlockStyle::Heading1 => "Set the selected lines to level-one headings",
                BlockStyle::Heading2 => "Set the selected lines to level-two headings",
                BlockStyle::Heading3 => "Set the selected lines to level-three headings",
                BlockStyle::Heading4 => "Set the selected lines to level-four headings",
                BlockStyle::Heading5 => "Set the selected lines to level-five headings",
                BlockStyle::Heading6 => "Set the selected lines to level-six headings",
            })
            .clicked()
        {
            ui.close();
            return Some(style);
        }
    }
    None
}

fn prepare_escape_finish(ui: &egui::Ui, editor_id: egui::Id) -> bool {
    let finish_requested = ui.input(|input| input.events.iter().any(is_plain_escape_press))
        && ui.memory(|memory| memory.had_focus_last_frame(editor_id));
    if finish_requested && !ui.memory(|memory| memory.has_focus(editor_id)) {
        // egui normally releases focus at the start of an Escape frame, before
        // TextEdit can consume text, paste, or IME commit events delivered in
        // that frame. Restore it for one pass so every pending event reaches
        // the backing source before the active range is finished.
        ui.memory_mut(|memory| memory.request_focus(editor_id));
    }
    finish_requested
}

fn retain_escape_focus(ui: &egui::Ui, editor_id: egui::Id) {
    if ui.memory(|memory| memory.has_focus(editor_id)) {
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                editor_id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                    ..Default::default()
                },
            );
        });
    }
}

fn is_plain_escape_press(event: &egui::Event) -> bool {
    matches!(
        event,
        egui::Event::Key {
            key: egui::Key::Escape,
            pressed: true,
            modifiers,
            ..
        } if !modifiers.any()
    )
}

fn is_plain_enter_press(event: &egui::Event) -> bool {
    matches!(
        event,
        egui::Event::Key {
            key: egui::Key::Enter,
            pressed: true,
            modifiers,
            ..
        } if !modifiers.any()
    )
}

fn consume_leading_plain_enters(ui: &egui::Ui) -> usize {
    let mut count = 0;
    ui.input_mut(|input| {
        let mut blocked = false;
        input.events.retain(|event| {
            if blocked {
                return true;
            }
            if is_plain_enter_press(event) {
                count += 1;
                false
            } else {
                blocked = editor_event_orders_input(event);
                true
            }
        });
    });
    count
}

fn contains_line_break(text: &str) -> bool {
    text.as_bytes()
        .iter()
        .any(|byte| *byte == b'\n' || *byte == b'\r')
}

struct NonbreakInsert {
    text: String,
    origin: EditOrigin,
    was_limited: bool,
}

fn take_leading_nonbreak_inserts(ui: &egui::Ui, maximum_bytes: usize) -> Option<NonbreakInsert> {
    let mut collected = String::new();
    let mut origin = EditOrigin::MarkdownInput;
    let mut consumed = false;
    let mut was_limited = false;
    ui.input_mut(|input| {
        let mut remaining = Vec::with_capacity(input.events.len());
        let mut blocked = false;
        let mut events = std::mem::take(&mut input.events).into_iter().peekable();
        while let Some(event) = events.next() {
            if blocked {
                remaining.push(event);
                continue;
            }
            if is_text_key_precursor(&event, events.peek()) {
                continue;
            }
            let inserted = match event {
                egui::Event::Text(text) | egui::Event::Ime(egui::ImeEvent::Commit(text))
                    if !contains_line_break(&text) =>
                {
                    consumed = true;
                    Some(text)
                }
                egui::Event::Paste(text) if !contains_line_break(&text) => {
                    consumed = true;
                    origin = EditOrigin::Paste;
                    Some(text)
                }
                event => {
                    blocked = editor_event_orders_input(&event);
                    remaining.push(event);
                    None
                }
            };
            if let Some(mut inserted) = inserted {
                let available = maximum_bytes.saturating_sub(collected.len());
                was_limited |= truncate_to_utf8_byte_limit(&mut inserted, available);
                collected.push_str(&inserted);
            }
        }
        input.events = remaining;
    });
    consumed.then_some(NonbreakInsert {
        text: collected,
        origin,
        was_limited,
    })
}

fn is_text_key_precursor(event: &egui::Event, next: Option<&egui::Event>) -> bool {
    let egui::Event::Key {
        key, pressed: true, ..
    } = event
    else {
        return false;
    };
    printable_text_key(*key) && next.is_some_and(is_nonbreak_insert_event)
}

fn is_nonbreak_insert_event(event: &egui::Event) -> bool {
    match event {
        egui::Event::Text(text)
        | egui::Event::Paste(text)
        | egui::Event::Ime(egui::ImeEvent::Commit(text)) => !contains_line_break(text),
        _ => false,
    }
}

const fn printable_text_key(key: egui::Key) -> bool {
    matches!(
        key,
        egui::Key::Space
            | egui::Key::Colon
            | egui::Key::Comma
            | egui::Key::Backslash
            | egui::Key::Slash
            | egui::Key::Pipe
            | egui::Key::Questionmark
            | egui::Key::Exclamationmark
            | egui::Key::OpenBracket
            | egui::Key::CloseBracket
            | egui::Key::OpenCurlyBracket
            | egui::Key::CloseCurlyBracket
            | egui::Key::Backtick
            | egui::Key::Minus
            | egui::Key::Period
            | egui::Key::Plus
            | egui::Key::Equals
            | egui::Key::Semicolon
            | egui::Key::Quote
            | egui::Key::Num0
            | egui::Key::Num1
            | egui::Key::Num2
            | egui::Key::Num3
            | egui::Key::Num4
            | egui::Key::Num5
            | egui::Key::Num6
            | egui::Key::Num7
            | egui::Key::Num8
            | egui::Key::Num9
            | egui::Key::A
            | egui::Key::B
            | egui::Key::C
            | egui::Key::D
            | egui::Key::E
            | egui::Key::F
            | egui::Key::G
            | egui::Key::H
            | egui::Key::I
            | egui::Key::J
            | egui::Key::K
            | egui::Key::L
            | egui::Key::M
            | egui::Key::N
            | egui::Key::O
            | egui::Key::P
            | egui::Key::Q
            | egui::Key::R
            | egui::Key::S
            | egui::Key::T
            | egui::Key::U
            | egui::Key::V
            | egui::Key::W
            | egui::Key::X
            | egui::Key::Y
            | egui::Key::Z
            | egui::Key::IntlBackslash
    )
}

fn format_command_for_event(event: &egui::Event) -> Option<MarkdownCommand> {
    let egui::Event::Key {
        key,
        pressed: true,
        repeat: false,
        modifiers,
        ..
    } = event
    else {
        return None;
    };
    MarkdownCommand::WITH_SHORTCUTS.into_iter().find(|command| {
        command.shortcut().is_some_and(|shortcut| {
            *key == shortcut.logical_key && modifiers.matches_logically(shortcut.modifiers)
        })
    })
}

fn markdown_custom_input_event(event: &egui::Event, platform: KeyboardPlatform) -> bool {
    if format_command_for_event(event).is_some()
        || is_plain_enter_press(event)
        || is_plain_escape_press(event)
    {
        return true;
    }
    matches!(
        event,
        egui::Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } if resolve_navigation_gesture(*key, *modifiers, platform).is_some()
    )
}

fn restorable_source_edit_range(source: &str, selection: Selection) -> Option<Range<usize>> {
    if selection.anchor() > source.len()
        || selection.active() > source.len()
        || !source.is_char_boundary(selection.anchor())
        || !source.is_char_boundary(selection.active())
    {
        return None;
    }
    let selected = selection.ordered_range();
    let ranges = markdown_block_ranges(source);
    if ranges.is_empty() {
        return Some(0..source.len());
    }

    if selection.anchor() == selection.active()
        && let Some(block) = ranges
            .iter()
            .find(|range| range.start <= selected.start() && selected.start() <= range.end)
    {
        return Some(block.clone());
    }

    let mut related = ranges
        .iter()
        .filter(|range| range.start < selected.end() && selected.start() < range.end);
    if let Some(first) = related.next() {
        let last = related.next_back().unwrap_or(first);
        return Some(selected.start().min(first.start)..selected.end().max(last.end));
    }
    if let Some(previous) = ranges
        .iter()
        .rev()
        .find(|range| range.end <= selected.start())
    {
        return Some(previous.start..selected.end().max(previous.end));
    }
    let next = ranges.iter().find(|range| selected.end() <= range.start)?;
    Some(selected.start().min(next.start)..next.end)
}

fn source_edit_activation(
    source: &str,
    selection: Selection,
) -> Option<(Range<usize>, CharSelection)> {
    let range = restorable_source_edit_range(source, selection)?;
    let block = source.get(range.clone())?;
    let anchor_byte = selection.anchor().checked_sub(range.start)?;
    let active_byte = selection.active().checked_sub(range.start)?;
    if anchor_byte > block.len()
        || active_byte > block.len()
        || !block.is_char_boundary(anchor_byte)
        || !block.is_char_boundary(active_byte)
    {
        return None;
    }
    Some((
        range,
        CharSelection::new(
            block[..anchor_byte].chars().count(),
            block[..active_byte].chars().count(),
        ),
    ))
}

fn absolute_source_selection(
    source_range: &Range<usize>,
    source: &str,
    selection: CharSelection,
) -> Option<Selection> {
    let character_count = source.chars().count();
    if character_count < selection.anchor || character_count < selection.active {
        return None;
    }
    let anchor = source_range
        .start
        .checked_add(char_index_to_byte(source, selection.anchor))?;
    let active = source_range
        .start
        .checked_add(char_index_to_byte(source, selection.active))?;
    if source_range.end < anchor || source_range.end < active {
        return None;
    }
    Some(Selection::new(anchor, active))
}

fn clear_label_selection(ui: &egui::Ui) {
    ui.ctx()
        .plugin::<egui::text_selection::LabelSelectionState>()
        .lock()
        .clear_selection();
}

fn rendered_drag_scroll_delta(pointer_y: f32, clip_rect: egui::Rect, frame_seconds: f32) -> f32 {
    if !pointer_y.is_finite()
        || !clip_rect.is_finite()
        || clip_rect.height() <= 0.0
        || !frame_seconds.is_finite()
        || frame_seconds <= 0.0
    {
        return 0.0;
    }
    let edge = DRAG_AUTOSCROLL_EDGE.min(clip_rect.height() / 2.0);
    if edge <= 0.0 {
        return 0.0;
    }
    let maximum_delta =
        DRAG_AUTOSCROLL_MAX_SPEED * frame_seconds.min(DRAG_AUTOSCROLL_MAX_FRAME_SECONDS);
    if pointer_y < clip_rect.top() + edge {
        let intensity = ((clip_rect.top() + edge - pointer_y) / edge).clamp(0.0, 1.0);
        return maximum_delta * intensity;
    }
    if clip_rect.bottom() - edge < pointer_y {
        let intensity = ((pointer_y - (clip_rect.bottom() - edge)) / edge).clamp(0.0, 1.0);
        return -maximum_delta * intensity;
    }
    0.0
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct MarkdownSourceStyle {
    flags: u8,
    heading_level: u8,
}

struct SynthesizedTextSpan {
    source_bytes: Range<usize>,
    rendered: String,
}

struct MarkdownSourceAnalysis {
    styles: Vec<MarkdownSourceStyle>,
    synthesized_text: Vec<SynthesizedTextSpan>,
}

const STYLE_VISIBLE: u8 = 1 << 0;
const STYLE_STRONG: u8 = 1 << 1;
const STYLE_EMPHASIS: u8 = 1 << 2;
const STYLE_CODE: u8 = 1 << 3;
const STYLE_LINK: u8 = 1 << 4;
const STYLE_STRIKETHROUGH: u8 = 1 << 5;

impl MarkdownSourceStyle {
    const fn has(self, flag: u8) -> bool {
        self.flags & flag != 0
    }

    const fn add(&mut self, flag: u8) {
        self.flags |= flag;
    }
}

impl Default for MarkdownSourceStyle {
    fn default() -> Self {
        Self {
            flags: STYLE_VISIBLE,
            heading_level: 0,
        }
    }
}

fn markdown_edit_layout(
    source: &str,
    style: &egui::Style,
    revealed_semantic_target: Option<Range<usize>>,
) -> egui::text::LayoutJob {
    let mut source_styles = markdown_source_styles(source);
    if let Some(range) = revealed_semantic_target {
        let mut target_style = MarkdownSourceStyle::default();
        target_style.add(STYLE_LINK);
        set_source_style(&mut source_styles, range, target_style);
    }
    let mut job = egui::text::LayoutJob::default();
    let mut section_start = 0_usize;
    let mut section_style = source_styles.first().copied().unwrap_or_default();

    for (index, _) in source.char_indices().skip(1) {
        let current_style = source_styles[index];
        if current_style != section_style {
            job.append(
                &source[section_start..index],
                0.0,
                markdown_text_format(section_style, style),
            );
            section_start = index;
            section_style = current_style;
        }
    }
    if !source.is_empty() {
        job.append(
            &source[section_start..],
            0.0,
            markdown_text_format(section_style, style),
        );
    }
    job
}

#[cfg(test)]
fn markdown_render_layout(source: &str, style: &egui::Style) -> egui::text::LayoutJob {
    markdown_render_projection(source, style).job
}

fn markdown_render_projection(source: &str, style: &egui::Style) -> MarkdownRenderProjection {
    let analysis = markdown_source_analysis(source);
    let source_styles = analysis.styles;
    let mut job = egui::text::LayoutJob::default();
    let mut run = String::new();
    let mut run_style = None;
    let mut suppress_quote_space = false;
    let mut source_span_for_rendered_character = Vec::new();
    let mut line_prefix_is_indentation = true;

    let mut source_characters = source.char_indices().enumerate().peekable();
    while let Some((source_character, (index, source_character_value))) = source_characters.next() {
        let mut source_span_end = source_character + 1;
        let mut source_byte_end = index + source_character_value.len_utf8();
        let character = if source_character_value == '\r' {
            if source_characters
                .peek()
                .is_some_and(|(_, (_, next))| *next == '\n')
            {
                source_characters.next();
                source_span_end += 1;
                source_byte_end += 1;
            }
            '\n'
        } else {
            source_character_value
        };
        let at_indented_line_start = line_prefix_is_indentation;
        let followed_by_space = source[source_byte_end..].starts_with(' ');
        line_prefix_is_indentation = match character {
            '\n' | '\r' => true,
            ' ' | '\t' => line_prefix_is_indentation,
            _ => false,
        };
        let source_style = source_styles[index];
        if !source_style.has(STYLE_VISIBLE) {
            append_render_run(&mut job, &mut run, run_style.take(), style);
            continue;
        }
        if is_quote_marker(character, at_indented_line_start, followed_by_space) {
            append_render_run(&mut job, &mut run, run_style.take(), style);
            suppress_quote_space = true;
            continue;
        }
        if suppress_quote_space {
            suppress_quote_space = false;
            if character == ' ' {
                continue;
            }
        }
        if run_style.is_some_and(|current| current != source_style) {
            append_render_run(&mut job, &mut run, run_style.take(), style);
        }
        run_style = Some(source_style);
        run.push(formatted_block_marker(
            character,
            at_indented_line_start,
            followed_by_space,
        ));
        source_span_for_rendered_character.push(source_character..source_span_end);
    }
    append_render_run(&mut job, &mut run, run_style, style);
    extend_synthesized_source_spans(
        source,
        &mut source_span_for_rendered_character,
        &analysis.synthesized_text,
    );
    debug_assert_eq!(
        job.text.chars().count(),
        source_span_for_rendered_character.len()
    );
    MarkdownRenderProjection {
        job,
        source_map: RenderedSourceMap {
            source_span_for_rendered_character,
        },
    }
}

fn reference_definition_projection(source: &str, style: &egui::Style) -> MarkdownRenderProjection {
    let mut job = egui::text::LayoutJob::default();
    let format = egui::TextFormat {
        font_id: style.text_styles[&egui::TextStyle::Monospace].clone(),
        line_height: Some(markdown_line_height(
            style.text_styles[&egui::TextStyle::Body].size,
            false,
        )),
        color: style.visuals.text_color(),
        ..Default::default()
    };
    let (display, source_span_for_rendered_character) = canonical_source_projection(source);
    job.append(&display, 0.0, format);
    MarkdownRenderProjection {
        job,
        source_map: RenderedSourceMap {
            source_span_for_rendered_character,
        },
    }
}

fn canonical_source_projection(source: &str) -> (String, Vec<Range<usize>>) {
    let mut display = String::with_capacity(source.len());
    let mut spans = Vec::with_capacity(source.chars().count());
    let mut characters = source.chars().enumerate().peekable();
    while let Some((source_character, character)) = characters.next() {
        if character == '\r' {
            let mut source_end = source_character + 1;
            if characters.peek().is_some_and(|(_, next)| *next == '\n') {
                characters.next();
                source_end += 1;
            }
            display.push('\n');
            spans.push(source_character..source_end);
        } else {
            display.push(character);
            spans.push(source_character..source_character + 1);
        }
    }
    (display, spans)
}

fn extend_synthesized_source_spans(
    source: &str,
    spans: &mut [Range<usize>],
    synthesized_text: &[SynthesizedTextSpan],
) {
    let characters = source.chars().collect::<Vec<_>>();
    let source_boundaries = source
        .char_indices()
        .map(|(byte, _)| byte)
        .chain(std::iter::once(source.len()))
        .collect::<Vec<_>>();
    let mut visible = vec![false; characters.len()];
    for span in spans.iter() {
        if let Some(is_visible) = visible.get_mut(span.start) {
            *is_visible = true;
        }
    }

    for synthesized in synthesized_text {
        let (Ok(source_start), Ok(source_end)) = (
            source_boundaries.binary_search(&synthesized.source_bytes.start),
            source_boundaries.binary_search(&synthesized.source_bytes.end),
        ) else {
            continue;
        };
        let rendered_start = spans.partition_point(|span| span.start < source_start);
        let rendered_end = spans.partition_point(|span| span.start < source_end);
        let projected = spans[rendered_start..rendered_end]
            .iter()
            .filter_map(|span| characters.get(span.start))
            .collect::<String>();
        if projected == synthesized.rendered.as_str() {
            for span in &mut spans[rendered_start..rendered_end] {
                *span = source_start..source_end;
            }
        }
    }

    for span in spans {
        if span.start > 0
            && characters.get(span.start - 1) == Some(&'\\')
            && !visible[span.start - 1]
        {
            span.start -= 1;
        }
    }
}

fn show_rendered_projection(
    ui: &mut egui::Ui,
    projection: MarkdownRenderProjection,
) -> RenderedBlockLabel {
    let MarkdownRenderProjection {
        mut job,
        source_map,
    } = projection;
    job.wrap.max_width = ui.available_width();
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let response = ui.add(
        egui::Label::new(galley.clone())
            .selectable(true)
            .sense(egui::Sense::click_and_drag()),
    );
    RenderedBlockLabel {
        response,
        galley,
        source_map,
    }
}

fn append_render_run(
    job: &mut egui::text::LayoutJob,
    run: &mut String,
    source_style: Option<MarkdownSourceStyle>,
    style: &egui::Style,
) {
    if let Some(source_style) = source_style
        && !run.is_empty()
    {
        job.append(run, 0.0, markdown_text_format(source_style, style));
    }
    run.clear();
}

const fn formatted_block_marker(
    character: char,
    at_indented_line_start: bool,
    followed_by_space: bool,
) -> char {
    if at_indented_line_start && followed_by_space && matches!(character, '-' | '+' | '*') {
        '•'
    } else {
        character
    }
}

const fn is_quote_marker(
    character: char,
    at_indented_line_start: bool,
    followed_by_space: bool,
) -> bool {
    character == '>' && at_indented_line_start && followed_by_space
}

fn semantic_target_at_selection(source: &str, selection: &Range<usize>) -> Option<Range<usize>> {
    Parser::new_ext(source, markdown_parser_options())
        .into_offset_iter()
        .find_map(|(event, source_range)| {
            let Event::Start(
                Tag::Link {
                    dest_url: destination,
                    ..
                }
                | Tag::Image {
                    dest_url: destination,
                    ..
                },
            ) = event
            else {
                return None;
            };
            let raw = source.get(source_range.clone())?;
            let target = if destination.is_empty() {
                let opening = raw.rfind("](")? + 1;
                if raw.as_bytes().get(opening + 1) != Some(&b')') {
                    return None;
                }
                source_range.start + opening..source_range.start + opening + 2
            } else {
                let offset = raw.rfind(destination.as_ref())?;
                source_range.start + offset..source_range.start + offset + destination.len()
            };
            let selected = if selection.start == selection.end {
                (target.start..=target.end).contains(&selection.start)
            } else {
                ranges_overlap(selection, &target)
            };
            selected.then_some(target)
        })
}

fn markdown_source_styles(source: &str) -> Vec<MarkdownSourceStyle> {
    markdown_source_analysis(source).styles
}

fn markdown_source_analysis(source: &str) -> MarkdownSourceAnalysis {
    let mut styles = vec![MarkdownSourceStyle::default(); source.len()];
    let mut synthesized_text = Vec::new();
    let mut current = MarkdownSourceStyle::default();
    let mut stack = Vec::new();

    for (event, range) in Parser::new_ext(source, markdown_parser_options()).into_offset_iter() {
        match event {
            Event::Start(tag) => {
                stack.push(current);
                apply_markdown_tag(&mut current, &tag);
                if tag_hides_source_markup(&tag) {
                    set_source_style(&mut styles, range, hidden_source_style());
                }
            }
            Event::End(_) => {
                current = stack.pop().unwrap_or_default();
            }
            Event::Text(text) => {
                if source
                    .get(range.clone())
                    .is_some_and(|raw| raw != text.as_ref())
                {
                    synthesized_text.push(SynthesizedTextSpan {
                        source_bytes: range.clone(),
                        rendered: text.to_string(),
                    });
                }
                reveal_event_text(source, &mut styles, range, text.as_ref(), current);
            }
            Event::Code(code) => {
                let mut code_style = current;
                code_style.add(STYLE_CODE);
                reveal_event_text(source, &mut styles, range, code.as_ref(), code_style);
            }
            Event::SoftBreak | Event::HardBreak => {
                set_source_style(&mut styles, range, current);
            }
            _ => {}
        }
    }
    apply_recoverable_emphasis_styles(source, &mut styles);
    MarkdownSourceAnalysis {
        styles,
        synthesized_text,
    }
}

fn apply_recoverable_emphasis_styles(source: &str, styles: &mut [MarkdownSourceStyle]) {
    for span in recoverable_emphasis_spans(source) {
        let untouched = span
            .opening()
            .clone()
            .chain(span.content().clone())
            .chain(span.closing().clone())
            .all(|index| {
                styles
                    .get(index)
                    .is_some_and(|style| *style == MarkdownSourceStyle::default())
            });
        if !untouched {
            continue;
        }
        let mut content_style = MarkdownSourceStyle::default();
        content_style.add(if span.is_strong() {
            STYLE_STRONG
        } else {
            STYLE_EMPHASIS
        });
        set_source_style(styles, span.opening().clone(), hidden_source_style());
        set_source_style(styles, span.content().clone(), content_style);
        set_source_style(styles, span.closing().clone(), hidden_source_style());
    }
}

const fn apply_markdown_tag(style: &mut MarkdownSourceStyle, tag: &Tag<'_>) {
    match tag {
        Tag::Heading { level, .. } => style.heading_level = heading_level_number(*level),
        Tag::CodeBlock(_) => style.add(STYLE_CODE),
        Tag::Emphasis => style.add(STYLE_EMPHASIS),
        Tag::Strong => style.add(STYLE_STRONG),
        Tag::Strikethrough => style.add(STYLE_STRIKETHROUGH),
        Tag::Link { .. } | Tag::Image { .. } => style.add(STYLE_LINK),
        _ => {}
    }
}

const fn tag_hides_source_markup(tag: &Tag<'_>) -> bool {
    matches!(
        tag,
        Tag::Heading { .. }
            | Tag::CodeBlock(_)
            | Tag::Emphasis
            | Tag::Strong
            | Tag::Strikethrough
            | Tag::Superscript
            | Tag::Subscript
            | Tag::Link { .. }
            | Tag::Image { .. }
    )
}

const fn heading_level_number(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn reveal_event_text(
    source: &str,
    styles: &mut [MarkdownSourceStyle],
    range: Range<usize>,
    rendered: &str,
    style: MarkdownSourceStyle,
) {
    set_source_style(styles, range.clone(), hidden_source_style());
    let Some(raw) = source.get(range.clone()) else {
        return;
    };
    let visible = raw.find(rendered).map_or_else(
        || range.clone(),
        |offset| range.start + offset..range.start + offset + rendered.len(),
    );
    set_source_style(styles, visible, style);
}

fn set_source_style(
    styles: &mut [MarkdownSourceStyle],
    range: Range<usize>,
    style: MarkdownSourceStyle,
) {
    if range.start <= range.end && range.end <= styles.len() {
        styles[range].fill(style);
    }
}

const fn hidden_source_style() -> MarkdownSourceStyle {
    MarkdownSourceStyle {
        flags: 0,
        heading_level: 0,
    }
}

fn markdown_text_format(
    source_style: MarkdownSourceStyle,
    style: &egui::Style,
) -> egui::TextFormat {
    if !source_style.has(STYLE_VISIBLE) {
        return egui::TextFormat {
            font_id: egui::FontId::new(MARKER_FONT_SIZE, egui::FontFamily::Proportional),
            line_height: Some(markdown_line_height(
                style.text_styles[&egui::TextStyle::Body].size,
                false,
            )),
            color: egui::Color32::TRANSPARENT,
            ..Default::default()
        };
    }

    let mut font_id = style.text_styles[&egui::TextStyle::Body].clone();
    let is_heading = source_style.heading_level > 0;
    let heading_weight = if is_heading {
        let ratio = HEADING_SIZE_RATIOS
            .get(usize::from(source_style.heading_level.saturating_sub(1)))
            .copied()
            .unwrap_or(1.0);
        font_id.size *= ratio;
        HEADING_WEIGHT
    } else {
        BODY_WEIGHT
    };
    let line_height = markdown_line_height(font_id.size, is_heading);
    if source_style.has(STYLE_CODE) {
        font_id = style.text_styles[&egui::TextStyle::Monospace].clone();
    }
    let weight = if source_style.has(STYLE_STRONG) {
        STRONG_WEIGHT
    } else {
        heading_weight
    };

    let color = if source_style.has(STYLE_LINK) {
        style.visuals.hyperlink_color
    } else if source_style.has(STYLE_STRONG) {
        style.visuals.strong_text_color()
    } else {
        style.visuals.text_color()
    };
    let mut format = egui::TextFormat {
        font_id,
        line_height: Some(line_height),
        color,
        background: if source_style.has(STYLE_CODE) {
            style.visuals.code.bg_color
        } else {
            egui::Color32::TRANSPARENT
        },
        italics: source_style.has(STYLE_EMPHASIS),
        underline: if source_style.has(STYLE_LINK) {
            egui::Stroke::new(1.0, style.visuals.hyperlink_color)
        } else {
            egui::Stroke::NONE
        },
        strikethrough: if source_style.has(STYLE_STRIKETHROUGH) {
            egui::Stroke::new(1.0, color)
        } else {
            egui::Stroke::NONE
        },
        ..Default::default()
    };
    format.coords.push("wght", weight);
    format
}

fn markdown_line_height(font_size: f32, is_heading: bool) -> f32 {
    let ratio = if is_heading {
        HEADING_LINE_HEIGHT_RATIO
    } else {
        BODY_LINE_HEIGHT_RATIO
    };
    (font_size * ratio).round()
}

const fn ranges_overlap(left: &Range<usize>, right: &Range<usize>) -> bool {
    left.start < right.end && right.start < left.end
}

fn markdown_block_ranges(source: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut current_start = None;
    let mut current_end = 0_usize;
    let mut depth = 0_usize;
    let parser = Parser::new_ext(source, markdown_parser_options()).into_offset_iter();
    let source_only_ranges = parser
        .reference_definitions()
        .iter()
        .map(|(_, definition)| definition.span.clone())
        .collect::<Vec<_>>();
    ranges.extend(source_only_ranges.iter().cloned());

    for (event, range) in parser {
        match event {
            Event::Start(_) => {
                if depth == 0 {
                    current_start = Some(range.start);
                    current_end = range.end;
                }
                depth += 1;
            }
            Event::End(_) => {
                current_end = current_end.max(range.end);
                depth = depth.saturating_sub(1);
                if depth == 0
                    && let Some(start) = current_start.take()
                {
                    ranges.push(start..current_end);
                }
            }
            _ if depth == 0 => ranges.push(range),
            _ => current_end = current_end.max(range.end),
        }
    }

    ranges.sort_by_key(|range| range.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for mut range in ranges.into_iter().filter(|range| range.start < range.end) {
        while range.end > range.start && matches!(source.as_bytes()[range.end - 1], b'\r' | b'\n') {
            range.end -= 1;
        }
        if range.start == range.end {
            continue;
        }
        if let Some(previous) = merged.last_mut()
            && range.start < previous.end
        {
            previous.end = previous.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    merged
}

fn is_reference_definition(source: &str) -> bool {
    Parser::new_ext(source, markdown_parser_options())
        .reference_definitions()
        .iter()
        .next()
        .is_some()
}

fn is_block_quote(source: &str) -> bool {
    Parser::new_ext(source, markdown_parser_options())
        .any(|event| matches!(event, Event::Start(Tag::BlockQuote(_))))
}

fn bounded_char_range(source: &str, range: Range<usize>) -> Range<usize> {
    let char_count = source.chars().count();
    range.start.min(char_count)..range.end.max(range.start).min(char_count)
}

fn char_range_to_byte_range(source: &str, range: Range<usize>) -> Range<usize> {
    char_index_to_byte(source, range.start)..char_index_to_byte(source, range.end)
}

fn char_index_to_byte(source: &str, char_index: usize) -> usize {
    source
        .char_indices()
        .nth(char_index)
        .map_or(source.len(), |(index, _)| index)
}

fn byte_index_to_char(source: &str, byte_index: usize) -> usize {
    // Pure navigation always returns char boundaries. Snap mid-codepoint
    // offsets rather than panic if a caller ever hands a bad offset.
    let mut end = byte_index.min(source.len());
    while end > 0 && !source.is_char_boundary(end) {
        end -= 1;
    }
    source[..end].chars().count()
}

fn remap_disjoint_selection(
    selection: Selection,
    replaced: &Range<usize>,
    replacement_len: usize,
) -> Option<Selection> {
    Some(Selection::new(
        remap_disjoint_position(selection.anchor(), replaced, replacement_len)?,
        remap_disjoint_position(selection.active(), replaced, replacement_len)?,
    ))
}

fn remap_disjoint_position(
    position: usize,
    replaced: &Range<usize>,
    replacement_len: usize,
) -> Option<usize> {
    if position <= replaced.start {
        return Some(position);
    }
    if replaced.end <= position {
        let removed_len = replaced.end.checked_sub(replaced.start)?;
        return if replacement_len >= removed_len {
            position.checked_add(replacement_len - removed_len)
        } else {
            position.checked_sub(removed_len - replacement_len)
        };
    }
    None
}

#[cfg(test)]
mod tests;
