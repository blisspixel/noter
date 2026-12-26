//! M6 Markdown quality engine for Noter.
//!
//! Provides the ratified syntax profile, revision-tagged diagnostics, safe
//! unambiguous fixes, and semantic-equivalence `Format Document`.
//!
//! All structural parsing uses `pulldown-cmark` as the single parser. No remote
//! content is fetched, no raw HTML is executed, and no document bytes are
//! mutated without an explicit caller-applied [`crate::core::edit::EditTransaction`].

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use super::edit::{
    EditError, EditOrigin, EditTimestamp, EditTransaction, Selection, SelectionState, TextEdit,
    TextRange, validate_selection_str,
};
use super::line_endings::{LineEnding, LineEndingProfile, logical_lines};
use super::markdown::recoverable_emphasis_spans;
use super::revision::Revision;

/// Ratified `CommonMark` specification version targeted by the quality profile.
pub const COMMONMARK_SPEC_VERSION: &str = "0.31.2";
/// Maximum UTF-8 source bytes accepted by the quality engine (1 MiB).
pub const MAX_QUALITY_SOURCE_BYTES: usize = 1_048_576;
/// Maximum `pulldown-cmark` parser events processed before stopping fail-closed.
pub const MAX_QUALITY_EVENTS: usize = 262_144;
/// Maximum diagnostics retained per analysis pass.
pub const MAX_QUALITY_DIAGNOSTICS: usize = 1024;
/// UTF-8 byte order mark prefix preserved verbatim by analysis and formatting.
const UTF8_BOM: &str = "\u{feff}";

/// Supported Markdown syntax profiles.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MarkdownProfile {
    /// Strict `CommonMark` 0.31.2 with no extensions enabled.
    CommonMarkOnly,
    /// `CommonMark` 0.31.2 plus the ratified portable GFM subset
    /// (strikethrough, tables, and task lists).
    ///
    /// Optional `pulldown-cmark` extensions such as footnotes, definition
    /// lists, smart punctuation, math, and wikilinks stay disabled here so
    /// enabled parser options are never mistaken for ratified conformance.
    #[default]
    PortableGfm,
}

impl MarkdownProfile {
    /// Returns the exact `pulldown-cmark` options for this profile.
    #[must_use]
    pub const fn parser_options(self) -> Options {
        match self {
            Self::CommonMarkOnly => Options::empty(),
            Self::PortableGfm => Options::ENABLE_STRIKETHROUGH
                .union(Options::ENABLE_TABLES)
                .union(Options::ENABLE_TASKLISTS),
        }
    }

    /// Returns the stable human-readable profile identifier.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::CommonMarkOnly => "commonmark-0.31.2",
            Self::PortableGfm => "commonmark-0.31.2+gfm-subset",
        }
    }
}

/// Cooperative cancellation handle for bounded analysis and formatting work.
#[derive(Clone, Default, Debug)]
pub struct CancellationFlag {
    cancelled: Arc<AtomicBool>,
}

impl CancellationFlag {
    /// Creates an active, non-cancelled flag.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation of in-flight work sharing this handle.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    /// Reports whether cancellation was requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

/// Individual diagnostic rules that may be enabled or disabled independently.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum QualityRule {
    /// `MD001`: Heading levels should increment by one.
    HeadingIncrement,
    /// `MD009`: Trailing spaces (other than a two-space hard break).
    TrailingSpaces,
    /// `MD012`: Multiple consecutive blank lines.
    MultipleBlankLines,
    /// `MD018`: Missing space after ATX `#` heading marker.
    HeadingSpace,
    /// `MD037`: Spaces inside emphasis markers prevent portable formatting.
    EmphasisSpacing,
    /// `MD040`: Fenced code block missing a language identifier.
    FencedCodeLanguage,
    /// `MD042`: Link with an empty destination URL.
    EmptyLinkDestination,
    /// `MD047`: Non-empty file missing a trailing newline.
    FinalNewline,
}

impl QualityRule {
    /// All supported rules in stable canonical order.
    pub const ALL: [Self; 8] = [
        Self::HeadingIncrement,
        Self::TrailingSpaces,
        Self::MultipleBlankLines,
        Self::HeadingSpace,
        Self::EmphasisSpacing,
        Self::FencedCodeLanguage,
        Self::EmptyLinkDestination,
        Self::FinalNewline,
    ];

    /// Returns the stable rule identifier.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::HeadingIncrement => "MD001",
            Self::TrailingSpaces => "MD009",
            Self::MultipleBlankLines => "MD012",
            Self::HeadingSpace => "MD018",
            Self::EmphasisSpacing => "MD037",
            Self::FencedCodeLanguage => "MD040",
            Self::EmptyLinkDestination => "MD042",
            Self::FinalNewline => "MD047",
        }
    }

    /// Returns a concise human-readable description for tooltips and docs.
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::HeadingIncrement => "Heading levels should increment by one (MD001)",
            Self::TrailingSpaces => "Trailing spaces other than a two-space hard break (MD009)",
            Self::MultipleBlankLines => "Multiple consecutive blank lines (MD012)",
            Self::HeadingSpace => "Missing space after ATX '#' heading marker (MD018)",
            Self::EmphasisSpacing => "Spaces inside emphasis markers (MD037)",
            Self::FencedCodeLanguage => "Fenced code block missing a language label (MD040)",
            Self::EmptyLinkDestination => "Link with an empty destination URL (MD042)",
            Self::FinalNewline => "Non-empty file missing a trailing newline (MD047)",
        }
    }

    /// Distinguishes portable syntax defects from optional style preferences.
    #[must_use]
    pub const fn category(self) -> DiagnosticCategory {
        match self {
            Self::HeadingSpace | Self::EmphasisSpacing | Self::EmptyLinkDestination => {
                DiagnosticCategory::PortableSyntax
            }
            Self::HeadingIncrement
            | Self::TrailingSpaces
            | Self::MultipleBlankLines
            | Self::FencedCodeLanguage
            | Self::FinalNewline => DiagnosticCategory::StylePolicy,
        }
    }

    /// Returns the default severity for this rule.
    #[must_use]
    pub const fn severity(self) -> DiagnosticSeverity {
        match self {
            Self::HeadingIncrement
            | Self::HeadingSpace
            | Self::EmphasisSpacing
            | Self::EmptyLinkDestination => DiagnosticSeverity::Warning,
            Self::TrailingSpaces
            | Self::MultipleBlankLines
            | Self::FencedCodeLanguage
            | Self::FinalNewline => DiagnosticSeverity::Hint,
        }
    }

    const fn bit(self) -> u16 {
        match self {
            Self::HeadingIncrement => 0x0001,
            Self::TrailingSpaces => 0x0002,
            Self::MultipleBlankLines => 0x0004,
            Self::HeadingSpace => 0x0008,
            Self::EmphasisSpacing => 0x0010,
            Self::FencedCodeLanguage => 0x0020,
            Self::EmptyLinkDestination => 0x0040,
            Self::FinalNewline => 0x0080,
        }
    }
}

/// Independent toggle set for [`QualityRule`] entries.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RuleSet {
    mask: u16,
}

impl Default for RuleSet {
    fn default() -> Self {
        Self::all()
    }
}

impl RuleSet {
    /// Enables every supported quality rule.
    #[must_use]
    pub const fn all() -> Self {
        Self { mask: 0x00ff }
    }

    /// Disables every quality rule.
    #[must_use]
    pub const fn none() -> Self {
        Self { mask: 0 }
    }

    /// Enables only portable syntax rules and leaves style rules off.
    #[must_use]
    pub const fn portable_syntax_only() -> Self {
        Self { mask: 0x0058 }
    }

    /// Returns whether `rule` is enabled.
    #[must_use]
    pub const fn contains(self, rule: QualityRule) -> bool {
        (self.mask & rule.bit()) != 0
    }

    /// Returns a copy with `rule` enabled or disabled.
    #[must_use]
    pub const fn with(self, rule: QualityRule, enabled: bool) -> Self {
        let mask = if enabled {
            self.mask | rule.bit()
        } else {
            self.mask & !rule.bit()
        };
        Self { mask }
    }
}

/// Severity assigned to a diagnostic finding.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DiagnosticSeverity {
    /// Portable syntax or structural problem.
    Warning,
    /// Optional formatting or hygiene hint.
    Hint,
}

/// Separates portable syntax issues from optional style policy.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DiagnosticCategory {
    /// Syntax that prevents portable `CommonMark`/GFM interpretation.
    PortableSyntax,
    /// Author-configurable hygiene or consistency rule.
    StylePolicy,
}

/// An unambiguous, explicit source replacement attached to a diagnostic.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DiagnosticFix {
    byte_range: Range<usize>,
    replacement: String,
    description: &'static str,
}

impl DiagnosticFix {
    /// Returns the exact UTF-8 byte range replaced by this fix.
    #[must_use]
    pub const fn byte_range(&self) -> &Range<usize> {
        &self.byte_range
    }

    /// Returns the replacement UTF-8 source text.
    #[must_use]
    pub fn replacement(&self) -> &str {
        &self.replacement
    }

    /// Returns a concise human-readable summary of the fix.
    #[must_use]
    pub const fn description(&self) -> &'static str {
        self.description
    }
}

/// One revision-tagged Markdown diagnostic finding.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct QualityDiagnostic {
    rule: QualityRule,
    line: usize,
    byte_range: Range<usize>,
    message: &'static str,
    fix: Option<DiagnosticFix>,
}

impl QualityDiagnostic {
    /// Returns the rule that produced this finding.
    #[must_use]
    pub const fn rule(&self) -> QualityRule {
        self.rule
    }

    /// Returns the stable rule identifier.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        self.rule.code()
    }

    /// Returns whether this finding is a portable syntax defect or style policy.
    #[must_use]
    pub const fn category(&self) -> DiagnosticCategory {
        self.rule.category()
    }

    /// Returns the diagnostic severity.
    #[must_use]
    pub const fn severity(&self) -> DiagnosticSeverity {
        self.rule.severity()
    }

    /// Returns the one-based source line number.
    #[must_use]
    pub const fn line(&self) -> usize {
        self.line
    }

    /// Returns the exact UTF-8 source byte range.
    #[must_use]
    pub const fn byte_range(&self) -> &Range<usize> {
        &self.byte_range
    }

    /// Returns the concise explanation.
    #[must_use]
    pub const fn message(&self) -> &'static str {
        self.message
    }

    /// Returns the explicit safe fix when the transformation is unambiguous.
    #[must_use]
    pub const fn fix(&self) -> Option<&DiagnosticFix> {
        self.fix.as_ref()
    }
}

/// Revision-tagged diagnostic output for one document state.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct QualityAnalysis {
    document_serial: u64,
    revision: Revision,
    profile: MarkdownProfile,
    diagnostics: Vec<QualityDiagnostic>,
    truncated: bool,
}

impl QualityAnalysis {
    /// Returns the document identity this analysis was built from.
    #[must_use]
    pub const fn document_serial(&self) -> u64 {
        self.document_serial
    }

    /// Returns the source revision this analysis was built from.
    #[must_use]
    pub const fn revision(&self) -> Revision {
        self.revision
    }

    /// Returns the syntax profile used for analysis.
    #[must_use]
    pub const fn profile(&self) -> MarkdownProfile {
        self.profile
    }

    /// Returns `true` only when both document identity and revision still match.
    #[must_use]
    pub const fn is_current_for(&self, document_serial: u64, revision: Revision) -> bool {
        self.document_serial == document_serial && self.revision.get() == revision.get()
    }

    /// Returns the collected diagnostics in source order.
    #[must_use]
    pub fn diagnostics(&self) -> &[QualityDiagnostic] {
        &self.diagnostics
    }

    /// Reports whether the diagnostic cap stopped additional items from being kept.
    #[must_use]
    pub const fn is_truncated(&self) -> bool {
        self.truncated
    }
}

/// Failure modes for bounded analysis and formatting.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum QualityError {
    /// Source exceeds the bounded Markdown quality byte limit.
    SourceTooLarge {
        /// Actual UTF-8 byte length of the source.
        actual_bytes: usize,
        /// Configured byte ceiling.
        max_bytes: usize,
    },
    /// Parser event stream exceeded the bounded event budget.
    EventBudgetExceeded {
        /// Configured parser event ceiling.
        max_events: usize,
    },
    /// Caller requested cooperative cancellation before completion.
    Cancelled,
    /// Candidate formatting altered the parsed semantic tree and was rejected.
    SemanticMismatch,
    /// Diagnostic fix was absent or no longer aligned with the source bytes.
    InvalidFix(&'static str),
    /// Building the shared edit transaction failed.
    Transaction(EditError),
}

/// One changed logical line pair in a `Format Document` preview diff.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FormatDiffHunk {
    /// One-based line number in the original source.
    pub original_line: usize,
    /// Original line text (excluding line ending), if present.
    pub before: Option<String>,
    /// Candidate line text (excluding line ending), if present.
    pub after: Option<String>,
}

/// Preview diff produced by [`format_markdown_document`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FormatDiff {
    hunks: Vec<FormatDiffHunk>,
}

impl FormatDiff {
    /// Returns the changed line entries for user review.
    #[must_use]
    pub fn hunks(&self) -> &[FormatDiffHunk] {
        &self.hunks
    }

    /// Returns the number of changed entries in this diff.
    #[must_use]
    pub const fn changed_count(&self) -> usize {
        self.hunks.len()
    }
}

/// Candidate result of an explicit `Format Document` request.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FormatProposal {
    document_serial: u64,
    revision: Revision,
    profile: MarkdownProfile,
    formatted_source: String,
    diff: FormatDiff,
    transaction: EditTransaction,
}

impl FormatProposal {
    /// Returns `true` only when document identity and revision still match.
    #[must_use]
    pub const fn is_current_for(&self, document_serial: u64, revision: Revision) -> bool {
        self.document_serial == document_serial && self.revision.get() == revision.get()
    }

    /// Returns the syntax profile used to verify semantic equivalence.
    #[must_use]
    pub const fn profile(&self) -> MarkdownProfile {
        self.profile
    }

    /// Returns the candidate formatted UTF-8 source.
    #[must_use]
    pub fn formatted_source(&self) -> &str {
        &self.formatted_source
    }

    /// Returns the preview diff for user review before applying.
    #[must_use]
    pub const fn diff(&self) -> &FormatDiff {
        &self.diff
    }

    /// Returns the single undoable [`EditTransaction`] that commits this proposal.
    #[must_use]
    pub const fn transaction(&self) -> &EditTransaction {
        &self.transaction
    }
}

/// Outcome of an explicit `Format Document` request.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum FormatOutcome {
    /// Document already satisfies the active formatting rules.
    Unchanged,
    /// Semantic-equivalence verified proposal ready for user review and commit.
    Proposed(Box<FormatProposal>),
}

/// Splits optional leading UTF-8 BOM and top-of-file YAML (`---`) or TOML
/// (`+++`) front matter from the Markdown body.
///
/// Returns `(body_start_byte_offset, body_line_offset_zero_based)`.
/// Both the BOM and front matter bytes in `&source[..body_start]` are preserved
/// verbatim by diagnostics and formatting.
#[must_use]
pub fn split_front_matter(source: &str) -> (usize, usize) {
    let bom_len = if source.starts_with(UTF8_BOM) {
        UTF8_BOM.len()
    } else {
        0
    };
    let after_bom = &source[bom_len..];
    let mut lines = logical_lines(after_bom);
    let Some(first) = lines.next() else {
        return (bom_len, 0);
    };
    let delimiter = match first.content() {
        "---" => "---",
        "+++" => "+++",
        _ => return (bom_len, 0),
    };
    if first.ending().is_none() {
        return (bom_len, 0);
    }
    let mut offset = bom_len + segment_byte_len(first);
    let mut line_count = 1_usize;
    for segment in lines {
        offset += segment_byte_len(segment);
        line_count += 1;
        if segment.content() == delimiter {
            return (offset, line_count);
        }
    }
    (bom_len, 0)
}

const fn segment_byte_len(segment: super::line_endings::LineSegment<'_>) -> usize {
    segment.content().len()
        + match segment.ending() {
            Some(LineEnding::Lf | LineEnding::Cr) => 1,
            Some(LineEnding::CrLf) => 2,
            None => 0,
        }
}

fn parse_atx_heading(line: &str) -> Option<usize> {
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    let level = trimmed.chars().take_while(|&ch| ch == '#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    match trimmed.as_bytes().get(level) {
        None => Some(level),
        Some(byte) if byte.is_ascii_whitespace() => Some(level),
        Some(_) => None,
    }
}

fn missing_heading_space_offset(line: &str) -> Option<usize> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let trimmed = &line[indent..];
    let hashes = trimmed.chars().take_while(|&ch| ch == '#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let next = trimmed[hashes..].chars().next()?;
    if next.is_alphabetic() {
        Some(indent + hashes)
    } else {
        None
    }
}

fn compute_line_starts(source: &str) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut offset = 0_usize;
    for segment in logical_lines(source) {
        starts.push(offset);
        offset += segment_byte_len(segment);
    }
    starts
}

fn line_number_at_offset(line_starts: &[usize], byte_offset: usize) -> usize {
    line_starts
        .partition_point(|&start| start <= byte_offset)
        .max(1)
}

fn merge_ranges(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_unstable_by_key(|range| (range.start, range.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        if let Some(last) = merged.last_mut()
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    merged
}

fn advance_overlaps_opaque(
    opaque_ranges: &[Range<usize>],
    cursor: &mut usize,
    start: usize,
    end: usize,
) -> bool {
    let skipped = opaque_ranges[*cursor..].partition_point(|range| range.end <= start);
    *cursor += skipped;
    *cursor < opaque_ranges.len() && opaque_ranges[*cursor].start < end
}

/// Runs bounded, cancellable, revision-tagged Markdown quality analysis.
///
/// # Errors
///
/// Returns [`QualityError::SourceTooLarge`], [`QualityError::EventBudgetExceeded`],
/// or [`QualityError::Cancelled`] when a resource ceiling or cancellation stops
/// analysis.
pub fn analyze_quality(
    document_serial: u64,
    revision: Revision,
    source: &str,
    profile: MarkdownProfile,
    rules: RuleSet,
    cancel: &CancellationFlag,
) -> Result<QualityAnalysis, QualityError> {
    if cancel.is_cancelled() {
        return Err(QualityError::Cancelled);
    }
    if source.len() > MAX_QUALITY_SOURCE_BYTES {
        return Err(QualityError::SourceTooLarge {
            actual_bytes: source.len(),
            max_bytes: MAX_QUALITY_SOURCE_BYTES,
        });
    }

    let (body_start, body_line_offset) = split_front_matter(source);
    let body = &source[body_start..];
    let line_starts = compute_line_starts(source);
    let mut collector = DiagnosticCollector::new(
        source,
        body,
        body_start,
        body_line_offset,
        rules,
        line_starts,
    );
    collector.collect_parser(profile, cancel)?;
    collector.collect_lines(cancel)?;
    collector
        .diagnostics
        .sort_by_key(|diag| (diag.byte_range.start, diag.line, diag.code()));

    Ok(QualityAnalysis {
        document_serial,
        revision,
        profile,
        diagnostics: collector.diagnostics,
        truncated: collector.truncated,
    })
}

struct DiagnosticCollector<'a> {
    full_source: &'a str,
    body: &'a str,
    body_start: usize,
    body_line_offset: usize,
    rules: RuleSet,
    line_starts: Vec<usize>,
    block_opaque_ranges: Vec<Range<usize>>,
    inline_opaque_ranges: Vec<Range<usize>>,
    diagnostics: Vec<QualityDiagnostic>,
    truncated: bool,
}

impl<'a> DiagnosticCollector<'a> {
    const fn new(
        full_source: &'a str,
        body: &'a str,
        body_start: usize,
        body_line_offset: usize,
        rules: RuleSet,
        line_starts: Vec<usize>,
    ) -> Self {
        Self {
            full_source,
            body,
            body_start,
            body_line_offset,
            rules,
            line_starts,
            block_opaque_ranges: Vec::new(),
            inline_opaque_ranges: Vec::new(),
            diagnostics: Vec::new(),
            truncated: false,
        }
    }

    fn push(&mut self, diagnostic: QualityDiagnostic) {
        if self.diagnostics.len() >= MAX_QUALITY_DIAGNOSTICS {
            self.truncated = true;
        } else {
            self.diagnostics.push(diagnostic);
        }
    }

    fn collect_lines(&mut self, cancel: &CancellationFlag) -> Result<(), QualityError> {
        let mut previous_heading_level = None;
        let mut consecutive_blank_lines = 0_usize;
        let mut offset = self.body_start;
        let mut body_offset = 0_usize;
        let mut opaque_cursor = 0_usize;
        let mut last_line_number = self.body_line_offset;
        let mut final_line_has_ending = true;

        for (index, segment) in logical_lines(self.body).enumerate() {
            if cancel.is_cancelled() {
                return Err(QualityError::Cancelled);
            }
            let line_number = self.body_line_offset + index + 1;
            let line = segment.content();
            let line_start = offset;
            let seg_len = segment_byte_len(segment);
            let seg_body_start = body_offset;
            let seg_body_end = seg_body_start + seg_len;
            offset += seg_len;
            body_offset = seg_body_end;
            last_line_number = line_number;
            final_line_has_ending = segment.ending().is_some();

            if advance_overlaps_opaque(
                &self.block_opaque_ranges,
                &mut opaque_cursor,
                seg_body_start,
                seg_body_end,
            ) {
                consecutive_blank_lines = 0;
                continue;
            }

            self.check_trailing_spaces(line, line_number, line_start);
            if line.trim_matches([' ', '\t']).is_empty() {
                consecutive_blank_lines += 1;
                if self.rules.contains(QualityRule::MultipleBlankLines)
                    && consecutive_blank_lines > 1
                {
                    self.push(QualityDiagnostic {
                        rule: QualityRule::MultipleBlankLines,
                        line: line_number,
                        byte_range: line_start..line_start + seg_len,
                        message: "Multiple consecutive blank lines",
                        fix: Some(DiagnosticFix {
                            byte_range: line_start..line_start + seg_len,
                            replacement: String::new(),
                            description: "Remove extra blank line",
                        }),
                    });
                }
                continue;
            }
            consecutive_blank_lines = 0;
            self.check_headings(line, line_number, line_start, &mut previous_heading_level);
        }

        self.collect_emphasis_and_final_newline(last_line_number, final_line_has_ending, cancel)?;
        Ok(())
    }

    fn check_trailing_spaces(&mut self, line: &str, line_number: usize, line_start: usize) {
        if !self.rules.contains(QualityRule::TrailingSpaces) {
            return;
        }
        let trailing_spaces = line.len() - line.trim_end_matches(' ').len();
        let prefix = &line[..line.len() - trailing_spaces];
        let is_hard_break = trailing_spaces == 2 && !prefix.trim_matches([' ', '\t']).is_empty();
        if trailing_spaces != 0 && !is_hard_break {
            let trim_start = line_start + line.len() - trailing_spaces;
            let trim_end = line_start + line.len();
            self.push(QualityDiagnostic {
                rule: QualityRule::TrailingSpaces,
                line: line_number,
                byte_range: trim_start..trim_end,
                message: "Trailing spaces should be removed or use exactly two for a hard break",
                fix: Some(DiagnosticFix {
                    byte_range: trim_start..trim_end,
                    replacement: String::new(),
                    description: "Remove trailing spaces",
                }),
            });
        }
    }

    fn check_headings(
        &mut self,
        line: &str,
        line_number: usize,
        line_start: usize,
        previous_heading_level: &mut Option<usize>,
    ) {
        if self.rules.contains(QualityRule::HeadingSpace)
            && let Some(insert_col) = missing_heading_space_offset(line)
        {
            let pos = line_start + insert_col;
            self.push(QualityDiagnostic {
                rule: QualityRule::HeadingSpace,
                line: line_number,
                byte_range: line_start..pos,
                message: "Add a space after `#` to form a portable ATX heading",
                fix: Some(DiagnosticFix {
                    byte_range: pos..pos,
                    replacement: " ".to_owned(),
                    description: "Insert space after `#`",
                }),
            });
        }

        if let Some(level) = parse_atx_heading(line) {
            if self.rules.contains(QualityRule::HeadingIncrement)
                && previous_heading_level.is_some_and(|prev| level > prev + 1)
            {
                self.push(QualityDiagnostic {
                    rule: QualityRule::HeadingIncrement,
                    line: line_number,
                    byte_range: line_start..line_start + line.len(),
                    message: "Heading levels should increment by one",
                    fix: None,
                });
            }
            *previous_heading_level = Some(level);
        }
    }

    fn collect_emphasis_and_final_newline(
        &mut self,
        last_line_number: usize,
        final_line_has_ending: bool,
        cancel: &CancellationFlag,
    ) -> Result<(), QualityError> {
        if self.rules.contains(QualityRule::EmphasisSpacing) {
            let mut opaque_cursor = 0_usize;
            for span in recoverable_emphasis_spans(self.body) {
                if cancel.is_cancelled() {
                    return Err(QualityError::Cancelled);
                }
                if advance_overlaps_opaque(
                    &self.inline_opaque_ranges,
                    &mut opaque_cursor,
                    span.opening().start,
                    span.closing().end,
                ) {
                    continue;
                }
                let abs_start = self.body_start + span.opening().start;
                let abs_end = self.body_start + span.closing().end;
                let gap_start = self.body_start + span.content().end;
                let gap_end = self.body_start + span.closing().start;
                let line_number = line_number_at_offset(&self.line_starts, abs_start);
                self.push(QualityDiagnostic {
                    rule: QualityRule::EmphasisSpacing,
                    line: line_number,
                    byte_range: abs_start..abs_end,
                    message: "Spaces inside emphasis markers prevent portable formatting",
                    fix: Some(DiagnosticFix {
                        byte_range: gap_start..gap_end,
                        replacement: String::new(),
                        description: "Remove space before closing emphasis marker",
                    }),
                });
                if self.truncated {
                    break;
                }
            }
        }

        if self.rules.contains(QualityRule::FinalNewline)
            && !self.body.is_empty()
            && !final_line_has_ending
        {
            let eol = LineEndingProfile::detect(self.full_source).fallback_insertion();
            let end = self.full_source.len();
            self.push(QualityDiagnostic {
                rule: QualityRule::FinalNewline,
                line: last_line_number.max(1),
                byte_range: end..end,
                message: "File should end with a newline",
                fix: Some(DiagnosticFix {
                    byte_range: end..end,
                    replacement: eol.as_str().to_owned(),
                    description: "Append final newline",
                }),
            });
        }
        Ok(())
    }

    fn collect_parser(
        &mut self,
        profile: MarkdownProfile,
        cancel: &CancellationFlag,
    ) -> Result<(), QualityError> {
        let mut events_seen = 0_usize;
        let mut block_opaque = Vec::new();
        let mut inline_opaque = Vec::new();
        let parser = Parser::new_ext(self.body, profile.parser_options()).into_offset_iter();
        for (event, range) in parser {
            if cancel.is_cancelled() {
                return Err(QualityError::Cancelled);
            }
            advance_event_budget(&mut events_seen, MAX_QUALITY_EVENTS)?;
            match event {
                Event::Start(Tag::CodeBlock(kind)) => {
                    if self.rules.contains(QualityRule::FencedCodeLanguage)
                        && let CodeBlockKind::Fenced(info) = kind
                        && info.trim().is_empty()
                    {
                        let first_line_len = self.body[range.clone()]
                            .find(['\n', '\r'])
                            .unwrap_or_else(|| range.len());
                        let abs_start = self.body_start + range.start;
                        self.push(QualityDiagnostic {
                            rule: QualityRule::FencedCodeLanguage,
                            line: line_number_at_offset(&self.line_starts, abs_start),
                            byte_range: abs_start..abs_start + first_line_len,
                            message: "Fenced code block should specify a language",
                            fix: None,
                        });
                    }
                    block_opaque.push(range.clone());
                    inline_opaque.push(range);
                }
                Event::Start(Tag::HtmlBlock) => {
                    block_opaque.push(range.clone());
                    inline_opaque.push(range);
                }
                Event::Code(_) => {
                    if self.body[range.clone()].contains(['\n', '\r']) {
                        block_opaque.push(range.clone());
                    }
                    inline_opaque.push(range);
                }
                Event::Start(Tag::Link { dest_url, .. })
                    if self.rules.contains(QualityRule::EmptyLinkDestination)
                        && dest_url.is_empty() =>
                {
                    let abs_start = self.body_start + range.start;
                    let abs_end = self.body_start + range.end;
                    self.push(QualityDiagnostic {
                        rule: QualityRule::EmptyLinkDestination,
                        line: line_number_at_offset(&self.line_starts, abs_start),
                        byte_range: abs_start..abs_end,
                        message: "Link has an empty destination",
                        fix: None,
                    });
                }
                _ => {}
            }
        }
        self.block_opaque_ranges = merge_ranges(block_opaque);
        self.inline_opaque_ranges = merge_ranges(inline_opaque);
        Ok(())
    }
}

/// Normalized semantic event extracted from `pulldown-cmark` to verify that
/// whole-document formatting preserves document meaning exactly.
#[derive(Clone, PartialEq, Debug)]
enum SemanticEvent {
    StartParagraph,
    EndParagraph,
    StartHeading(HeadingLevel),
    EndHeading(HeadingLevel),
    StartBlockQuote,
    EndBlockQuote,
    StartCodeBlock(Option<String>),
    EndCodeBlock,
    StartHtmlBlock,
    EndHtmlBlock,
    StartList(Option<u64>),
    EndList(bool),
    StartItem,
    EndItem,
    StartTable(Vec<Alignment>),
    EndTable,
    StartTableHead,
    EndTableHead,
    StartTableRow,
    EndTableRow,
    StartTableCell,
    EndTableCell,
    StartEmphasis,
    EndEmphasis,
    StartStrong,
    EndStrong,
    StartStrikethrough,
    EndStrikethrough,
    StartLink(String, String),
    EndLink,
    StartImage(String, String),
    EndImage,
    Text(String),
    Code(String),
    Html(String),
    InlineHtml(String),
    SoftBreak,
    HardBreak,
    Rule,
    TaskListMarker(bool),
}

fn collect_semantic_events(
    body: &str,
    profile: MarkdownProfile,
    cancel: &CancellationFlag,
) -> Result<Vec<SemanticEvent>, QualityError> {
    let mut out = Vec::new();
    let mut events_seen = 0_usize;
    for event in Parser::new_ext(body, profile.parser_options()) {
        if cancel.is_cancelled() {
            return Err(QualityError::Cancelled);
        }
        advance_event_budget(&mut events_seen, MAX_QUALITY_EVENTS)?;
        if let Some(mapped) = map_semantic_event(event) {
            // Merge adjacent Text tokens so splitting a paragraph across
            // harmless source whitespace produces one canonical semantic stream.
            if let (Some(SemanticEvent::Text(prev)), SemanticEvent::Text(next)) =
                (out.last_mut(), &mapped)
            {
                prev.push_str(next);
            } else {
                out.push(mapped);
            }
        }
    }
    Ok(out)
}

fn map_semantic_event(event: Event<'_>) -> Option<SemanticEvent> {
    match event {
        Event::Start(tag) => map_start_tag(tag),
        Event::End(tag_end) => map_end_tag(tag_end),
        Event::Text(text) => Some(SemanticEvent::Text(text.into_string())),
        Event::Code(code) => Some(SemanticEvent::Code(code.into_string())),
        Event::Html(html) => Some(SemanticEvent::Html(html.into_string())),
        Event::InlineHtml(html) => Some(SemanticEvent::InlineHtml(html.into_string())),
        Event::SoftBreak => Some(SemanticEvent::SoftBreak),
        Event::HardBreak => Some(SemanticEvent::HardBreak),
        Event::Rule => Some(SemanticEvent::Rule),
        Event::TaskListMarker(checked) => Some(SemanticEvent::TaskListMarker(checked)),
        Event::FootnoteReference(_) | Event::InlineMath(_) | Event::DisplayMath(_) => None,
    }
}

fn map_start_tag(tag: Tag<'_>) -> Option<SemanticEvent> {
    match tag {
        Tag::Paragraph => Some(SemanticEvent::StartParagraph),
        Tag::Heading { level, .. } => Some(SemanticEvent::StartHeading(level)),
        Tag::BlockQuote(_) => Some(SemanticEvent::StartBlockQuote),
        Tag::CodeBlock(kind) => Some(SemanticEvent::StartCodeBlock(match kind {
            CodeBlockKind::Indented => None,
            CodeBlockKind::Fenced(info) => Some(info.into_string()),
        })),
        Tag::HtmlBlock => Some(SemanticEvent::StartHtmlBlock),
        Tag::List(start) => Some(SemanticEvent::StartList(start)),
        Tag::Item => Some(SemanticEvent::StartItem),
        Tag::Table(alignments) => Some(SemanticEvent::StartTable(alignments)),
        Tag::TableHead => Some(SemanticEvent::StartTableHead),
        Tag::TableRow => Some(SemanticEvent::StartTableRow),
        Tag::TableCell => Some(SemanticEvent::StartTableCell),
        Tag::Emphasis => Some(SemanticEvent::StartEmphasis),
        Tag::Strong => Some(SemanticEvent::StartStrong),
        Tag::Strikethrough => Some(SemanticEvent::StartStrikethrough),
        Tag::Link {
            dest_url, title, ..
        } => Some(SemanticEvent::StartLink(
            dest_url.into_string(),
            title.into_string(),
        )),
        Tag::Image {
            dest_url, title, ..
        } => Some(SemanticEvent::StartImage(
            dest_url.into_string(),
            title.into_string(),
        )),
        Tag::FootnoteDefinition(_)
        | Tag::MetadataBlock(_)
        | Tag::Superscript
        | Tag::Subscript
        | Tag::DefinitionList
        | Tag::DefinitionListTitle
        | Tag::DefinitionListDefinition => None,
    }
}

const fn map_end_tag(tag: TagEnd) -> Option<SemanticEvent> {
    match tag {
        TagEnd::Paragraph => Some(SemanticEvent::EndParagraph),
        TagEnd::Heading(level) => Some(SemanticEvent::EndHeading(level)),
        TagEnd::BlockQuote(_) => Some(SemanticEvent::EndBlockQuote),
        TagEnd::CodeBlock => Some(SemanticEvent::EndCodeBlock),
        TagEnd::HtmlBlock => Some(SemanticEvent::EndHtmlBlock),
        TagEnd::List(ordered) => Some(SemanticEvent::EndList(ordered)),
        TagEnd::Item => Some(SemanticEvent::EndItem),
        TagEnd::Table => Some(SemanticEvent::EndTable),
        TagEnd::TableHead => Some(SemanticEvent::EndTableHead),
        TagEnd::TableRow => Some(SemanticEvent::EndTableRow),
        TagEnd::TableCell => Some(SemanticEvent::EndTableCell),
        TagEnd::Emphasis => Some(SemanticEvent::EndEmphasis),
        TagEnd::Strong => Some(SemanticEvent::EndStrong),
        TagEnd::Strikethrough => Some(SemanticEvent::EndStrikethrough),
        TagEnd::Link => Some(SemanticEvent::EndLink),
        TagEnd::Image => Some(SemanticEvent::EndImage),
        TagEnd::FootnoteDefinition
        | TagEnd::MetadataBlock(_)
        | TagEnd::Superscript
        | TagEnd::Subscript
        | TagEnd::DefinitionList
        | TagEnd::DefinitionListTitle
        | TagEnd::DefinitionListDefinition => None,
    }
}

/// Collects byte ranges inside `body` that belong to opaque code blocks or
/// raw HTML blocks so the formatter leaves them byte-for-byte untouched.
fn collect_opaque_ranges(
    body: &str,
    profile: MarkdownProfile,
    cancel: &CancellationFlag,
) -> Result<Vec<Range<usize>>, QualityError> {
    let mut opaque = Vec::new();
    let mut events_seen = 0_usize;
    for (event, range) in Parser::new_ext(body, profile.parser_options()).into_offset_iter() {
        if cancel.is_cancelled() {
            return Err(QualityError::Cancelled);
        }
        advance_event_budget(&mut events_seen, MAX_QUALITY_EVENTS)?;
        if matches!(event, Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock))
            || (matches!(event, Event::Code(_)) && body[range.clone()].contains(['\n', '\r']))
        {
            opaque.push(range);
        }
    }
    Ok(merge_ranges(opaque))
}

// Formatting only deletes source and may append one final line ending.
// Keep original positions until semantic verification has succeeded.
const MAX_FORMAT_EDITS: usize = 64;

#[derive(Default)]
struct FormatPlan {
    ranges: Vec<Range<usize>>,
    ending: &'static str,
}

impl FormatPlan {
    fn remove(&mut self, range: Range<usize>) {
        // One extra range acts as the overflow marker for a dense document.
        if self.ranges.len() > MAX_FORMAT_EDITS {
            return;
        }
        if let Some(last) = self.ranges.last_mut()
            && last.end == range.start
        {
            last.end = range.end;
        } else {
            self.ranges.push(range);
        }
    }

    fn sparse_edits(&self, source: &str, candidate: &str) -> Option<Vec<TextEdit>> {
        if !(2..=MAX_FORMAT_EDITS).contains(&self.ranges.len()) {
            return None;
        }
        // Count only one copy of the unchanged gaps, conservatively covering
        // edit metadata even though a single replacement retains both copies.
        let skipped: usize = self
            .ranges
            .windows(2)
            .map(|pair| pair[1].start - pair[0].end)
            .sum();
        if skipped < self.ranges.len() * size_of::<TextEdit>() {
            return None;
        }
        // Replay into the verified candidate without another document allocation.
        let mut rest = candidate;
        let mut cursor = 0;
        let mut edits = Vec::with_capacity(self.ranges.len());
        for range in &self.ranges {
            rest = rest.strip_prefix(source.get(cursor..range.start)?)?;
            let inserted = if range.end == source.len() {
                self.ending
            } else {
                ""
            };
            rest = rest.strip_prefix(inserted)?;
            edits.push(TextEdit::replace(
                TextRange::new(range.start, range.end),
                inserted,
                source.get(range.clone())?,
            ));
            cursor = range.end;
        }
        (rest == &source[cursor..]).then_some(edits)
    }
}

fn build_formatted_candidate(
    full_source: &str,
    body_start: usize,
    opaque_ranges: &[Range<usize>],
    rules: RuleSet,
    cancel: &CancellationFlag,
) -> Result<(String, FormatPlan), QualityError> {
    let mut plan = FormatPlan::default();
    let prefix = &full_source[..body_start];
    let body = &full_source[body_start..];
    let mut candidate = String::with_capacity(full_source.len() + 2);
    candidate.push_str(prefix);

    let mut body_offset = 0_usize;
    let mut opaque_cursor = 0_usize;
    let mut consecutive_blank_lines = 0_usize;
    let mut final_line_has_ending = true;
    let mut final_line_is_opaque = false;

    for segment in logical_lines(body) {
        if cancel.is_cancelled() {
            return Err(QualityError::Cancelled);
        }
        let seg_len = segment_byte_len(segment);
        let seg_start = body_offset;
        let seg_end = seg_start + seg_len;
        body_offset = seg_end;

        let line = segment.content();
        if advance_overlaps_opaque(opaque_ranges, &mut opaque_cursor, seg_start, seg_end) {
            final_line_has_ending = segment.ending().is_some();
            final_line_is_opaque = true;
            candidate.push_str(line);
            if let Some(ending) = segment.ending() {
                candidate.push_str(ending.as_str());
            }
            consecutive_blank_lines = 0;
            continue;
        }

        let cleaned_line = if rules.contains(QualityRule::TrailingSpaces) {
            let trailing_spaces = line.len() - line.trim_end_matches(' ').len();
            let before_spaces = &line[..line.len() - trailing_spaces];
            let is_hard_break =
                trailing_spaces == 2 && !before_spaces.trim_matches([' ', '\t']).is_empty();
            if trailing_spaces != 0 && !is_hard_break {
                before_spaces
            } else {
                line
            }
        } else {
            line
        };

        if cleaned_line.trim_matches([' ', '\t']).is_empty() {
            consecutive_blank_lines += 1;
            if rules.contains(QualityRule::MultipleBlankLines) && consecutive_blank_lines > 1 {
                plan.remove(body_start + seg_start..body_start + seg_end);
                continue;
            }
        } else {
            consecutive_blank_lines = 0;
        }

        final_line_has_ending = segment.ending().is_some();
        final_line_is_opaque = false;
        if cleaned_line.len() != line.len() {
            let start = body_start + seg_start;
            plan.remove(start + cleaned_line.len()..start + line.len());
        }
        candidate.push_str(cleaned_line);
        if let Some(ending) = segment.ending() {
            candidate.push_str(ending.as_str());
        }
    }

    if rules.contains(QualityRule::FinalNewline)
        && !body.is_empty()
        && !final_line_has_ending
        && !final_line_is_opaque
    {
        let eol = LineEndingProfile::detect(full_source).fallback_insertion();
        plan.remove(full_source.len()..full_source.len());
        plan.ending = eol.as_str();
        candidate.push_str(eol.as_str());
    }

    Ok((candidate, plan))
}

const MAX_MYERS_EDIT_DISTANCE: usize = 512;

fn push_diff_gap(
    hunks: &mut Vec<FormatDiffHunk>,
    prefix: usize,
    b_mid: &[&str],
    b_range: std::ops::Range<usize>,
    a_mid: &[&str],
    a_range: std::ops::Range<usize>,
) {
    let gap_b = b_range.len();
    let gap_a = a_range.len();
    let paired = gap_b.min(gap_a);
    for offset in 0..paired {
        hunks.push(FormatDiffHunk {
            original_line: prefix + b_range.start + offset + 1,
            before: Some(b_mid[b_range.start + offset].to_owned()),
            after: Some(a_mid[a_range.start + offset].to_owned()),
        });
    }
    for offset in paired..gap_b {
        hunks.push(FormatDiffHunk {
            original_line: prefix + b_range.start + offset + 1,
            before: Some(b_mid[b_range.start + offset].to_owned()),
            after: None,
        });
    }
    for offset in paired..gap_a {
        hunks.push(FormatDiffHunk {
            original_line: prefix + b_range.end + 1,
            before: None,
            after: Some(a_mid[a_range.start + offset].to_owned()),
        });
    }
}

const fn myers_step_down(prev_round: &[usize], u: usize, d: usize) -> bool {
    u == 0 || (u < d && prev_round[u - 1] < prev_round[u])
}

fn myers_backtrack_anchors(
    trace: &[usize],
    n: usize,
    m: usize,
    d_hit: usize,
    u_hit: usize,
) -> Vec<(usize, usize)> {
    let mut rev_anchors = Vec::new();
    let mut x = n;
    let mut y = m;
    let mut cur_u = u_hit;

    for d in (1..=d_hit).rev() {
        let prev_start = (d - 1) * d / 2;
        let prev_round = &trace[prev_start..prev_start + d];
        let down = myers_step_down(prev_round, cur_u, d);
        let (prev_u, x_start) = if down {
            (cur_u, prev_round[cur_u])
        } else {
            (cur_u - 1, prev_round[cur_u - 1] + 1)
        };
        let snake_len = x - x_start;
        for _ in 0..snake_len {
            x -= 1;
            y -= 1;
            rev_anchors.push((x, y));
        }
        if down {
            y -= 1;
        } else {
            x -= 1;
        }
        cur_u = prev_u;
    }

    for idx in (0..x).rev() {
        rev_anchors.push((idx, idx));
    }
    rev_anchors.reverse();
    rev_anchors
}

/// Computes optimal LCS anchor pairs in `O((N + M) * D)` time and `O(D^2)`
/// triangular trace space using Eugene Myers' greedy shortest edit script
/// algorithm, returning `None` when edit distance exceeds [`MAX_MYERS_EDIT_DISTANCE`].
fn myers_lcs_anchors(b_mid: &[&str], a_mid: &[&str]) -> Option<Vec<(usize, usize)>> {
    let n = b_mid.len();
    let m = a_mid.len();

    let snake0 = b_mid
        .iter()
        .zip(a_mid.iter())
        .take_while(|(left, right)| left == right)
        .count();
    if snake0 == n || snake0 == m {
        return Some((0..snake0).map(|idx| (idx, idx)).collect());
    }

    // Store active diagonals `u in 0..=d` (`k = 2*u - d`) in a flat triangular buffer
    // so only rounds `0..=D` allocate space and `while`-loop timeout risk is avoided.
    let mut trace = Vec::with_capacity(64);
    trace.push(snake0);

    for d in 1..=MAX_MYERS_EDIT_DISTANCE {
        let prev_start = (d - 1) * d / 2;
        for u in 0..=d {
            let x_start = {
                let prev_round = &trace[prev_start..prev_start + d];
                if myers_step_down(prev_round, u, d) {
                    prev_round[u]
                } else {
                    prev_round[u - 1] + 1
                }
            };
            let y_start = x_start + d - 2 * u;
            let snake = if let (Some(b_tail), Some(a_tail)) =
                (b_mid.get(x_start..), a_mid.get(y_start..))
            {
                b_tail
                    .iter()
                    .zip(a_tail.iter())
                    .take_while(|(left, right)| left == right)
                    .count()
            } else {
                0
            };
            let x = x_start + snake;
            let y = y_start + snake;
            if x == n && y == m {
                return Some(myers_backtrack_anchors(&trace, n, m, d, u));
            }
            trace.push(x);
        }
    }

    None
}

fn compute_line_diff(before: &str, after: &str) -> FormatDiff {
    let before_lines: Vec<&str> = logical_lines(before)
        .map(super::line_endings::LineSegment::content)
        .collect();
    let after_lines: Vec<&str> = logical_lines(after)
        .map(super::line_endings::LineSegment::content)
        .collect();

    let prefix = before_lines
        .iter()
        .zip(&after_lines)
        .take_while(|(left, right)| left == right)
        .count();

    let suffix = before_lines[prefix..]
        .iter()
        .rev()
        .zip(after_lines[prefix..].iter().rev())
        .take_while(|(left, right)| left == right)
        .count();

    let b_mid = &before_lines[prefix..before_lines.len() - suffix];
    let a_mid = &after_lines[prefix..after_lines.len() - suffix];
    let mut hunks = Vec::new();

    if let Some(anchors) = myers_lcs_anchors(b_mid, a_mid) {
        let mut bi = 0;
        let mut ai = 0;
        for (next_b, next_a) in anchors
            .into_iter()
            .chain(std::iter::once((b_mid.len(), a_mid.len())))
        {
            push_diff_gap(&mut hunks, prefix, b_mid, bi..next_b, a_mid, ai..next_a);
            bi = next_b + 1;
            ai = next_a + 1;
        }
    } else {
        for idx in 0..b_mid.len().max(a_mid.len()) {
            let left = b_mid.get(idx).copied();
            let right = a_mid.get(idx).copied();
            if left != right {
                hunks.push(FormatDiffHunk {
                    original_line: prefix + idx.min(b_mid.len()) + 1,
                    before: left.map(str::to_owned),
                    after: right.map(str::to_owned),
                });
            }
        }
    }

    if hunks.is_empty() && before != after {
        // Only a final newline or line-ending difference occurred on the last line.
        let last_line = before_lines.len().max(1);
        hunks.push(FormatDiffHunk {
            original_line: last_line,
            before: before_lines.last().map(|line| (*line).to_owned()),
            after: after_lines.last().map(|line| format!("{line}\\n")),
        });
    }
    FormatDiff { hunks }
}

/// Runs explicit, deterministic, semantic-equivalence-verified `Format Document`.
///
/// Preserves UTF-8 BOM, native and mixed line endings, YAML/TOML front matter,
/// code blocks, and raw HTML blocks. Parses both original and candidate with
/// `pulldown-cmark` under `profile` and fails closed with
/// [`QualityError::SemanticMismatch`] if supported semantics would change.
///
/// # Errors
///
/// Returns [`QualityError`] on size/event limits, cancellation, semantic
/// divergence, or edit transaction error.
pub fn format_markdown_document(
    document_serial: u64,
    revision: Revision,
    source: &str,
    profile: MarkdownProfile,
    rules: RuleSet,
    selection_before: Selection,
    cancel: &CancellationFlag,
) -> Result<FormatOutcome, QualityError> {
    if cancel.is_cancelled() {
        return Err(QualityError::Cancelled);
    }
    if source.len() > MAX_QUALITY_SOURCE_BYTES {
        return Err(QualityError::SourceTooLarge {
            actual_bytes: source.len(),
            max_bytes: MAX_QUALITY_SOURCE_BYTES,
        });
    }

    let (body_start, _) = split_front_matter(source);
    let original_body = &source[body_start..];
    let opaque_ranges = collect_opaque_ranges(original_body, profile, cancel)?;
    let (candidate, plan) =
        build_formatted_candidate(source, body_start, &opaque_ranges, rules, cancel)?;

    if candidate == source {
        return Ok(FormatOutcome::Unchanged);
    }

    verify_semantic_equivalence(original_body, &candidate[body_start..], profile, cancel)?;

    finalize_format_proposal(
        document_serial,
        revision,
        source,
        candidate,
        &plan,
        profile,
        selection_before,
    )
}

fn verify_semantic_equivalence(
    original_body: &str,
    candidate_body: &str,
    profile: MarkdownProfile,
    cancel: &CancellationFlag,
) -> Result<(), QualityError> {
    let original_semantics = collect_semantic_events(original_body, profile, cancel)?;
    let candidate_semantics = collect_semantic_events(candidate_body, profile, cancel)?;
    if original_semantics != candidate_semantics {
        return Err(QualityError::SemanticMismatch);
    }
    Ok(())
}

fn finalize_format_proposal(
    document_serial: u64,
    revision: Revision,
    source: &str,
    candidate: String,
    plan: &FormatPlan,
    profile: MarkdownProfile,
    selection_before: Selection,
) -> Result<FormatOutcome, QualityError> {
    let clamped_caret = selection_before.active().min(candidate.len());
    let selection_after = Selection::caret(candidate.floor_char_boundary(clamped_caret));
    let diff = compute_line_diff(source, &candidate);
    let transaction = if let Some(edits) = plan.sparse_edits(source, &candidate) {
        validate_selection_str(selection_before, source, SelectionState::Before)
            .map_err(QualityError::Transaction)?;
        Some(EditTransaction::new(
            revision,
            edits,
            selection_before,
            selection_after,
            EditOrigin::Replace,
            EditTimestamp::default(),
        ))
    } else {
        EditTransaction::between(
            revision,
            source,
            &candidate,
            selection_before,
            selection_after,
            EditOrigin::Replace,
            EditTimestamp::default(),
        )
        .map_err(QualityError::Transaction)?
    };

    Ok(transaction.map_or(FormatOutcome::Unchanged, |transaction| {
        FormatOutcome::Proposed(Box::new(FormatProposal {
            document_serial,
            revision,
            profile,
            formatted_source: candidate,
            diff,
            transaction,
        }))
    }))
}

/// Builds a single undoable [`EditTransaction`] for one diagnostic's explicit
/// safe fix.
///
/// # Errors
///
/// Returns [`QualityError::InvalidFix`] when the diagnostic has no safe fix or
/// its byte range is out of bounds or not on UTF-8 character boundaries.
pub fn build_diagnostic_fix_transaction(
    revision: Revision,
    source: &str,
    diagnostic: &QualityDiagnostic,
    selection_before: Selection,
) -> Result<EditTransaction, QualityError> {
    let Some(fix) = diagnostic.fix() else {
        return Err(QualityError::InvalidFix(
            "diagnostic does not have an unambiguous safe fix",
        ));
    };
    let range = fix.byte_range();
    if range.start > range.end
        || range.end > source.len()
        || !source.is_char_boundary(range.start)
        || !source.is_char_boundary(range.end)
    {
        return Err(QualityError::InvalidFix(
            "diagnostic fix range does not align with source UTF-8 boundaries",
        ));
    }
    let mut after = String::with_capacity(
        source.len().saturating_sub(range.end - range.start) + fix.replacement().len(),
    );
    after.push_str(&source[..range.start]);
    after.push_str(fix.replacement());
    after.push_str(&source[range.end..]);

    let after_caret = after.floor_char_boundary(range.start + fix.replacement().len());
    EditTransaction::between(
        revision,
        source,
        &after,
        selection_before,
        Selection::caret(after_caret),
        EditOrigin::Replace,
        EditTimestamp::default(),
    )
    .map_err(QualityError::Transaction)?
    .ok_or(QualityError::InvalidFix(
        "diagnostic fix produced no source change",
    ))
}

const fn advance_event_budget(
    events_seen: &mut usize,
    max_events: usize,
) -> Result<(), QualityError> {
    *events_seen += 1;
    if *events_seen > max_events {
        return Err(QualityError::EventBudgetExceeded { max_events });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::document::Document;
    use crate::core::undo::UndoHistory;

    #[test]
    fn ratified_profile_enables_only_commonmark_plus_gfm_subset() {
        assert_eq!(COMMONMARK_SPEC_VERSION, "0.31.2");
        assert_eq!(MarkdownProfile::CommonMarkOnly.name(), "commonmark-0.31.2");
        assert_eq!(
            MarkdownProfile::PortableGfm.name(),
            "commonmark-0.31.2+gfm-subset"
        );
        assert_eq!(
            MarkdownProfile::CommonMarkOnly.parser_options(),
            Options::empty()
        );
        let gfm = MarkdownProfile::PortableGfm.parser_options();
        assert!(gfm.contains(Options::ENABLE_STRIKETHROUGH));
        assert!(gfm.contains(Options::ENABLE_TABLES));
        assert!(gfm.contains(Options::ENABLE_TASKLISTS));
        assert!(!gfm.contains(Options::ENABLE_FOOTNOTES));
        assert!(!gfm.contains(Options::ENABLE_DEFINITION_LIST));
        assert!(!gfm.contains(Options::ENABLE_SMART_PUNCTUATION));
        assert!(!gfm.contains(Options::ENABLE_MATH));
        assert!(!gfm.contains(Options::ENABLE_WIKILINKS));
    }

    #[test]
    fn commonmark_and_gfm_conformance_fixtures_produce_exact_semantic_trees() {
        let cancel = CancellationFlag::new();
        let fixture = concat!(
            "# Heading 1\n\n",
            "Paragraph with *em*, **strong**, ~~strike~~, `code`, ",
            "[link](https://example.com \"t\"), ![img](local.png), and escaped \\*star\\* &amp;.\n",
            "Hard break  \nnext line\n\n",
            "> Quoted line\n\n",
            "- [x] Done task\n- [ ] Open task\n\n",
            "1. First\n2. Second\n\n",
            "| Col A | Col B |\n| :--- | ---: |\n| 1 | 2 |\n\n",
            "```rust\nlet x = 1;\n```\n\n",
            "<div>inert raw html</div>\n\n",
            "---\n"
        );

        let gfm_events = collect_semantic_events(fixture, MarkdownProfile::PortableGfm, &cancel)
            .expect("GFM parse");
        assert!(gfm_events.contains(&SemanticEvent::StartHeading(HeadingLevel::H1)));
        assert!(gfm_events.contains(&SemanticEvent::StartEmphasis));
        assert!(gfm_events.contains(&SemanticEvent::StartStrong));
        assert!(gfm_events.contains(&SemanticEvent::StartStrikethrough));
        assert!(gfm_events.contains(&SemanticEvent::Code("code".to_owned())));
        assert!(gfm_events.contains(&SemanticEvent::StartLink(
            "https://example.com".to_owned(),
            "t".to_owned()
        )));
        assert!(gfm_events.contains(&SemanticEvent::StartImage(
            "local.png".to_owned(),
            String::new()
        )));
        assert!(gfm_events.contains(&SemanticEvent::HardBreak));
        assert!(gfm_events.contains(&SemanticEvent::StartBlockQuote));
        assert!(gfm_events.contains(&SemanticEvent::TaskListMarker(true)));
        assert!(gfm_events.contains(&SemanticEvent::TaskListMarker(false)));
        assert!(gfm_events.contains(&SemanticEvent::StartList(Some(1))));
        assert!(gfm_events.contains(&SemanticEvent::StartTable(vec![
            Alignment::Left,
            Alignment::Right
        ])));
        assert!(gfm_events.contains(&SemanticEvent::StartCodeBlock(Some("rust".to_owned()))));
        assert!(gfm_events.contains(&SemanticEvent::StartHtmlBlock));
        assert!(gfm_events.contains(&SemanticEvent::Rule));

        // CommonMarkOnly keeps strikethrough, tables, and task lists as literal text.
        let cm_events = collect_semantic_events(fixture, MarkdownProfile::CommonMarkOnly, &cancel)
            .expect("CommonMark parse");
        assert!(!cm_events.contains(&SemanticEvent::StartStrikethrough));
        assert!(!cm_events.contains(&SemanticEvent::StartTable(vec![
            Alignment::Left,
            Alignment::Right
        ])));
        assert!(!cm_events.contains(&SemanticEvent::TaskListMarker(true)));
    }

    #[test]
    fn front_matter_and_bom_are_split_and_preserved_verbatim() {
        let yaml = "\u{feff}---\r\ntitle: Note\r\n---\r\n# Body\r\n";
        let (body_start, line_offset) = split_front_matter(yaml);
        assert_eq!(&yaml[body_start..], "# Body\r\n");
        assert_eq!(line_offset, 3);

        let toml = "+++\ntitle = \"Note\"\n+++\nBody\n";
        let (toml_start, toml_lines) = split_front_matter(toml);
        assert_eq!(&toml[toml_start..], "Body\n");
        assert_eq!(toml_lines, 3);

        // Unclosed fence or bare thematic break without closing marker stays in body.
        assert_eq!(split_front_matter("---\nNo closing line"), (0, 0));
        assert_eq!(split_front_matter("---"), (0, 0));
        assert_eq!(split_front_matter("\u{feff}# Just heading\n"), (3, 0));
    }

    #[test]
    fn analysis_separates_portable_syntax_from_style_and_isolates_rules() {
        let cancel = CancellationFlag::new();
        let source = concat!(
            "# Title \n",
            "\n\n",
            "### Skipped\n",
            "##MissingSpace\n",
            "*bad emphasis *\n",
            "```\nplain code\n```\n",
            "[broken]()\n",
            "end without newline"
        );

        let full = analyze_quality(
            7,
            Revision::new(3),
            source,
            MarkdownProfile::PortableGfm,
            RuleSet::all(),
            &cancel,
        )
        .expect("analysis succeeds");
        assert!(full.is_current_for(7, Revision::new(3)));
        assert!(!full.is_current_for(8, Revision::new(3)));
        assert!(!full.is_current_for(7, Revision::new(4)));
        assert_eq!(full.document_serial(), 7);
        assert_eq!(full.revision(), Revision::new(3));
        assert_eq!(full.profile(), MarkdownProfile::PortableGfm);
        assert!(!full.is_truncated());

        let codes: Vec<&str> = full
            .diagnostics()
            .iter()
            .map(QualityDiagnostic::code)
            .collect();
        assert_eq!(
            codes,
            vec![
                "MD009", "MD012", "MD001", "MD018", "MD037", "MD040", "MD042", "MD047"
            ]
        );

        // Verify rule category & severity separation (FR-115).
        let syntax_only = analyze_quality(
            7,
            Revision::new(3),
            source,
            MarkdownProfile::PortableGfm,
            RuleSet::portable_syntax_only(),
            &cancel,
        )
        .expect("syntax-only analysis succeeds");
        assert_eq!(
            syntax_only
                .diagnostics()
                .iter()
                .map(|d| (d.code(), d.category(), d.severity()))
                .collect::<Vec<_>>(),
            vec![
                (
                    "MD018",
                    DiagnosticCategory::PortableSyntax,
                    DiagnosticSeverity::Warning
                ),
                (
                    "MD037",
                    DiagnosticCategory::PortableSyntax,
                    DiagnosticSeverity::Warning
                ),
                (
                    "MD042",
                    DiagnosticCategory::PortableSyntax,
                    DiagnosticSeverity::Warning
                ),
            ]
        );

        // Rule isolation: toggling one rule off removes only that rule.
        let without_md009 = analyze_quality(
            7,
            Revision::new(3),
            source,
            MarkdownProfile::PortableGfm,
            RuleSet::all().with(QualityRule::TrailingSpaces, false),
            &cancel,
        )
        .expect("rule-isolated analysis");
        assert!(
            !without_md009
                .diagnostics()
                .iter()
                .any(|d| d.code() == "MD009")
        );
        assert_eq!(without_md009.diagnostics().len(), 7);

        let none = analyze_quality(
            7,
            Revision::new(3),
            source,
            MarkdownProfile::PortableGfm,
            RuleSet::none(),
            &cancel,
        )
        .expect("empty ruleset analysis");
        assert_eq!(none.diagnostics(), []);
    }

    #[test]
    fn explicit_diagnostic_fix_commits_and_undoes_in_one_step() {
        let cancel = CancellationFlag::new();
        let source = "##Heading\n*spaced *\n";
        let analysis = analyze_quality(
            1,
            Revision::INITIAL,
            source,
            MarkdownProfile::PortableGfm,
            RuleSet::portable_syntax_only(),
            &cancel,
        )
        .expect("analysis");
        assert_eq!(analysis.diagnostics().len(), 2);

        let mut doc = Document::from_bytes(source.as_bytes()).expect("document");
        let mut history = UndoHistory::default();
        let md018 = &analysis.diagnostics()[0];
        assert_eq!(md018.code(), "MD018");
        assert_eq!(
            md018.fix().expect("fix").description(),
            "Insert space after `#`"
        );
        let tx = build_diagnostic_fix_transaction(
            doc.revision(),
            &doc.rope().to_string(),
            md018,
            Selection::caret(0),
        )
        .expect("build fix tx");
        let applied = doc.apply_transaction(&tx).expect("apply fix");
        history.record(applied);
        assert_eq!(doc.rope().to_string(), "## Heading\n*spaced *\n");

        // Single-step Undo restores exact source.
        let undone = history.undo(&mut doc).expect("undo").expect("undone");
        assert_eq!(undone.selection(), Selection::caret(0));
        assert_eq!(doc.rope().to_string(), source);

        // Diagnostics without safe fixes fail closed.
        let no_fix_analysis = analyze_quality(
            1,
            Revision::INITIAL,
            "[empty]()\n",
            MarkdownProfile::PortableGfm,
            RuleSet::portable_syntax_only(),
            &cancel,
        )
        .expect("empty link analysis");
        assert!(matches!(
            build_diagnostic_fix_transaction(
                Revision::INITIAL,
                "[empty]()\n",
                &no_fix_analysis.diagnostics()[0],
                Selection::caret(0)
            ),
            Err(QualityError::InvalidFix(_))
        ));
    }

    #[test]
    fn sparse_format_bounds_metadata_and_requires_exact_replay() {
        let threshold = 2 * size_of::<TextEdit>();
        for gap in [threshold - 1, threshold, threshold + 1] {
            let middle = "x".repeat(gap);
            let source = format!(" {middle} \n");
            let expected = format!("{middle}\n");
            let mut plan = FormatPlan::default();
            plan.remove(0..1);
            plan.remove(gap + 1..gap + 2);
            assert_eq!(
                plan.sparse_edits(&source, &expected).is_some(),
                gap >= threshold
            );
            assert!(plan.sparse_edits(&source, "wrong prefix").is_none());
            assert!(plan.sparse_edits(&source, &middle).is_none());
        }
        let mut plan = FormatPlan::default();
        let line = "x".repeat(256);
        let mut source = String::new();
        let mut expected = String::new();
        for count in 1..=70 {
            source.push_str(&line);
            expected.push_str(&line);
            plan.remove(source.len()..source.len() + 1);
            source.push(' ');
            assert_eq!(plan.ranges.len(), count.min(65));
            assert_eq!(
                plan.sparse_edits(&source, &expected).is_some(),
                (2..=64).contains(&count)
            );
        }
    }

    #[test]
    fn sparse_format_evicts_only_the_oldest_edit_when_history_is_full() {
        use crate::core::undo::HistoryLimits;
        let middle = "x".repeat(65_536);
        let before = format!("first \n{middle}\nlast");
        let mut doc = Document::from_bytes(before.as_bytes()).unwrap();
        let mut history = UndoHistory::new(
            HistoryLimits {
                max_transactions: 8,
                max_bytes: 10,
            },
            doc.revision(),
        );
        for added in ["12345", "6789"] {
            let offset = doc.rope().len_bytes();
            let tx = EditTransaction::new(
                doc.revision(),
                vec![TextEdit::replace(TextRange::new(offset, offset), added, "")],
                Selection::caret(offset),
                Selection::caret(offset + added.len()),
                EditOrigin::Replace,
                EditTimestamp::default(),
            );
            history.record(doc.apply_transaction(&tx).unwrap());
        }
        assert_eq!(history.retained_bytes(), 9);
        let source = doc.rope().to_string();
        let FormatOutcome::Proposed(proposal) = format_markdown_document(
            1,
            doc.revision(),
            &source,
            MarkdownProfile::PortableGfm,
            RuleSet::all(),
            Selection::caret(0),
            &CancellationFlag::new(),
        )
        .unwrap() else {
            panic!("expected format proposal")
        };
        assert_eq!(proposal.transaction().retained_bytes(), 2);
        assert_eq!(proposal.transaction().edits()[1].inserted(), "\n");
        history.record(doc.apply_transaction(proposal.transaction()).unwrap());
        assert_eq!(
            doc.to_bytes(),
            format!("first\n{middle}\nlast123456789\n").as_bytes()
        );
        assert_eq!(history.retained_bytes(), 6);
        history.undo(&mut doc).unwrap().unwrap();
        assert_eq!(doc.to_bytes(), source.as_bytes());
        history.undo(&mut doc).unwrap().unwrap();
        assert_eq!(doc.to_bytes(), format!("{before}12345").as_bytes());
        assert!(!history.can_undo());
    }

    #[test]
    fn sparse_format_preserves_direction_history_and_exact_bytes() {
        let middle = "é界 repeated text\r\n".repeat(512);
        let source = format!(
            "---\ntitle: keep   \n---\nfirst \r\n\n\n\n{middle}```\ncode   \n```\nhard  \nlast "
        );
        let expected = format!(
            "---\ntitle: keep   \n---\nfirst\r\n\n{middle}```\ncode   \n```\nhard  \nlast\r\n"
        );
        let mut doc = Document::from_bytes(source.as_bytes()).unwrap();
        let selection = Selection::new(source.len(), 3);
        let format = |text: &str, selection| {
            format_markdown_document(
                9,
                Revision::INITIAL,
                text,
                MarkdownProfile::PortableGfm,
                RuleSet::all(),
                selection,
                &CancellationFlag::new(),
            )
        };
        let FormatOutcome::Proposed(proposal) = format(&source, selection).unwrap() else {
            panic!("expected sparse proposal");
        };
        assert_eq!(proposal.formatted_source(), expected);
        let tx = proposal.transaction();
        assert_eq!(tx.retained_bytes(), 6);
        assert_eq!(tx.edits().len(), 3);
        assert_eq!(tx.edits()[1].removed(), "\n\n");
        assert_eq!(tx.edits()[2].inserted(), "\r\n");
        assert_eq!(tx.selection_after(), Selection::caret(3));
        let mut history = UndoHistory::default();
        history.record(doc.apply_transaction(tx).unwrap());
        assert!(doc.apply_transaction(tx).is_err());
        assert_eq!(doc.to_bytes(), expected.as_bytes());
        assert_eq!(history.retained_bytes(), 6);
        assert_eq!(
            history.undo(&mut doc).unwrap().unwrap().selection(),
            selection
        );
        assert_eq!(doc.to_bytes(), source.as_bytes());
        assert_eq!(
            history.redo(&mut doc).unwrap().unwrap().selection(),
            Selection::caret(3)
        );
        assert_eq!(doc.to_bytes(), expected.as_bytes());
        assert_eq!(
            format(&expected, Selection::caret(0)).unwrap(),
            FormatOutcome::Unchanged
        );
        assert!(matches!(
            format(&source, Selection::caret(source.find('é').unwrap() + 1)),
            Err(QualityError::Transaction(_))
        ));
    }

    #[test]
    fn format_document_is_deterministic_idempotent_preserves_opaque_regions_and_undoes() {
        let cancel = CancellationFlag::new();
        let source = concat!(
            "\u{feff}---\r\n",
            "title: Café 世界   \r\n",
            "---\r\n",
            "# Heading   \r\n",
            "\r\n\r\n",
            "Line with hard break  \r\n",
            "next line with combining e\u{0301}   \n",
            "```rust\r\n",
            "let trailing = 1;   \r\n",
            "\r\n\r\n",
            "```\r\n",
            "<div>\r\n",
            "raw html   \r\n",
            "</div>\r\n",
            "\r\n",
            "    indented code   \r\n",
            "\r\n",
            "Final paragraph"
        );

        let outcome = format_markdown_document(
            42,
            Revision::INITIAL,
            source,
            MarkdownProfile::PortableGfm,
            RuleSet::all(),
            Selection::caret(source.len()),
            &cancel,
        )
        .expect("format succeeds");

        let FormatOutcome::Proposed(proposal) = outcome else {
            panic!("expected proposed formatting change");
        };
        assert!(proposal.is_current_for(42, Revision::INITIAL));
        assert!(!proposal.is_current_for(42, Revision::new(1)));
        assert_eq!(proposal.profile(), MarkdownProfile::PortableGfm);
        assert!(proposal.diff().changed_count() >= 3);
        assert_ne!(proposal.diff().hunks(), []);

        let expected = concat!(
            "\u{feff}---\r\n",
            "title: Café 世界   \r\n",
            "---\r\n",
            "# Heading\r\n",
            "\r\n",
            "Line with hard break  \r\n",
            "next line with combining e\u{0301}\n",
            "```rust\r\n",
            "let trailing = 1;   \r\n",
            "\r\n\r\n",
            "```\r\n",
            "<div>\r\n",
            "raw html   \r\n",
            "</div>\r\n",
            "\r\n",
            "    indented code   \r\n",
            "\r\n",
            "Final paragraph\r\n"
        );
        assert_eq!(proposal.formatted_source(), expected);

        // Apply through Document (which stores BOM in metadata) + single-step Undo.
        let mut doc = Document::from_bytes(source.as_bytes()).expect("document");
        let doc_source = doc.rope().to_string();
        let FormatOutcome::Proposed(doc_proposal) = format_markdown_document(
            42,
            doc.revision(),
            &doc_source,
            MarkdownProfile::PortableGfm,
            RuleSet::all(),
            Selection::caret(doc_source.len()),
            &cancel,
        )
        .expect("format document rope") else {
            panic!("expected document proposal");
        };
        let mut history = UndoHistory::default();
        let applied = doc
            .apply_transaction(doc_proposal.transaction())
            .expect("apply format tx");
        history.record(applied);
        assert_eq!(doc.to_bytes(), expected.as_bytes());

        // Idempotence: formatting the formatted result returns Unchanged.
        let second = format_markdown_document(
            42,
            doc.revision(),
            &doc.rope().to_string(),
            MarkdownProfile::PortableGfm,
            RuleSet::all(),
            Selection::caret(0),
            &cancel,
        )
        .expect("second format pass");
        assert_eq!(second, FormatOutcome::Unchanged);

        // Single-step Undo restores every original byte including BOM and mixed EOLs.
        let _ = history.undo(&mut doc).expect("undo").expect("undone");
        assert_eq!(doc.to_bytes(), source.as_bytes());
    }

    #[test]
    fn resource_ceilings_cancellation_and_truncation_fail_closed() {
        let cancelled = CancellationFlag::new();
        cancelled.cancel();
        assert!(cancelled.is_cancelled());
        assert_eq!(
            analyze_quality(
                1,
                Revision::INITIAL,
                "# Hi\n",
                MarkdownProfile::PortableGfm,
                RuleSet::all(),
                &cancelled,
            ),
            Err(QualityError::Cancelled)
        );
        assert_eq!(
            format_markdown_document(
                1,
                Revision::INITIAL,
                "# Hi   \n",
                MarkdownProfile::PortableGfm,
                RuleSet::all(),
                Selection::caret(0),
                &cancelled,
            ),
            Err(QualityError::Cancelled)
        );

        let active = CancellationFlag::new();
        let oversized = "a".repeat(MAX_QUALITY_SOURCE_BYTES + 1);
        assert_eq!(
            analyze_quality(
                1,
                Revision::INITIAL,
                &oversized,
                MarkdownProfile::PortableGfm,
                RuleSet::all(),
                &active,
            ),
            Err(QualityError::SourceTooLarge {
                actual_bytes: MAX_QUALITY_SOURCE_BYTES + 1,
                max_bytes: MAX_QUALITY_SOURCE_BYTES,
            })
        );
        assert_eq!(
            format_markdown_document(
                1,
                Revision::INITIAL,
                &oversized,
                MarkdownProfile::PortableGfm,
                RuleSet::all(),
                Selection::caret(0),
                &active,
            ),
            Err(QualityError::SourceTooLarge {
                actual_bytes: MAX_QUALITY_SOURCE_BYTES + 1,
                max_bytes: MAX_QUALITY_SOURCE_BYTES,
            })
        );

        // Diagnostic cap truncates deterministically instead of growing unbounded.
        let many_issues = "line   \n".repeat(MAX_QUALITY_DIAGNOSTICS + 20);
        let bounded = analyze_quality(
            1,
            Revision::INITIAL,
            &many_issues,
            MarkdownProfile::PortableGfm,
            RuleSet::all(),
            &active,
        )
        .expect("bounded analysis");
        assert_eq!(bounded.diagnostics().len(), MAX_QUALITY_DIAGNOSTICS);
        assert!(bounded.is_truncated());

        // Adversarial dense inline syntax trips the bounded parser event budget fail-closed.
        let event_bomb = "*a* ".repeat(70_000);
        assert!(event_bomb.len() <= MAX_QUALITY_SOURCE_BYTES);
        assert_eq!(
            analyze_quality(
                1,
                Revision::INITIAL,
                &event_bomb,
                MarkdownProfile::PortableGfm,
                RuleSet::all(),
                &active,
            ),
            Err(QualityError::EventBudgetExceeded {
                max_events: MAX_QUALITY_EVENTS,
            })
        );
    }

    #[test]
    fn semantic_equivalence_gate_rejects_meaning_changes_and_validates_fix_boundaries() {
        let cancel = CancellationFlag::new();
        assert_eq!(
            verify_semantic_equivalence(
                "# Heading\n\n*italic*\n",
                "# Heading\n\n**bold**\n",
                MarkdownProfile::PortableGfm,
                &cancel
            ),
            Err(QualityError::SemanticMismatch)
        );
        assert_eq!(
            verify_semantic_equivalence(
                "# Heading   \n\n\nParagraph\n",
                "# Heading\n\nParagraph\n",
                MarkdownProfile::PortableGfm,
                &cancel
            ),
            Ok(())
        );

        // std str::floor_char_boundary clamps mid-UTF-8 and out-of-bounds indices safely.
        assert_eq!("a世b".floor_char_boundary(0), 0);
        assert_eq!("a世b".floor_char_boundary(2), 1);
        assert_eq!("a世b".floor_char_boundary(3), 1);
        assert_eq!("a世b".floor_char_boundary(4), 4);
        assert_eq!("a世b".floor_char_boundary(99), 5);

        // Malformed fix ranges fail closed without mutating source.
        let bad_diag = QualityDiagnostic {
            rule: QualityRule::TrailingSpaces,
            line: 1,
            byte_range: 1..2,
            message: "test",
            fix: Some(DiagnosticFix {
                byte_range: 1..2,
                replacement: String::new(),
                description: "mid-utf8",
            }),
        };
        assert!(matches!(
            build_diagnostic_fix_transaction(
                Revision::INITIAL,
                "世",
                &bad_diag,
                Selection::caret(0)
            ),
            Err(QualityError::InvalidFix(_))
        ));

        // QualityRule::ALL covers all 8 distinct rules cleanly.
        assert_eq!(QualityRule::ALL.len(), 8);
        let mut set = RuleSet::none();
        for rule in QualityRule::ALL {
            assert!(!set.contains(rule));
            set = set.with(rule, true);
            assert!(set.contains(rule));
        }
        assert_eq!(set, RuleSet::all());
    }

    #[test]
    fn parser_helpers_diff_and_opaque_final_line_boundaries_are_exact() {
        // Range merging handles unsorted, overlapping, nested, and adjacent spans.
        assert_eq!(
            merge_ranges(vec![10..15, 0..5, 5..8, 2..4, 14..20]),
            vec![0..8, 10..20]
        );
        // Advancing across multiple ranges kills `+= -> *=` on cursor updates.
        let mut cursor = 0;
        let multi = [0..3, 5..8, 10..15];
        assert!(advance_overlaps_opaque(&multi, &mut cursor, 11, 12));
        assert_eq!(cursor, 2);

        // ATX heading and missing-space boundaries.
        assert_eq!(parse_atx_heading("   #"), Some(1));
        assert_eq!(parse_atx_heading("###### Heading"), Some(6));
        assert_eq!(parse_atx_heading("####### Seven"), None);
        assert_eq!(parse_atx_heading("    # Indented"), None);
        assert_eq!(parse_atx_heading("#NoSpace"), None);
        assert_eq!(missing_heading_space_offset("   ##Heading"), Some(5));
        assert_eq!(missing_heading_space_offset("    ##Indented"), None);
        assert_eq!(missing_heading_space_offset("#######TooDeep"), None);
        assert_eq!(missing_heading_space_offset("#123"), None);

        // Line-number lookup at start, middle, and EOF.
        let starts = compute_line_starts("a\nb\nc");
        assert_eq!(line_number_at_offset(&starts, 0), 1);
        assert_eq!(line_number_at_offset(&starts, 2), 2);
        assert_eq!(line_number_at_offset(&starts, 99), 3);

        // Final-newline-only format produces a non-empty diff hunk.
        let cancel = CancellationFlag::new();
        let FormatOutcome::Proposed(eol_only) = format_markdown_document(
            1,
            Revision::INITIAL,
            "single line",
            MarkdownProfile::PortableGfm,
            RuleSet::all(),
            Selection::caret(0),
            &cancel,
        )
        .expect("final newline format") else {
            panic!("expected proposal for missing final newline");
        };
        assert_eq!(eol_only.diff().changed_count(), 1);
        assert_eq!(eol_only.diff().hunks()[0].original_line, 1);

        // Opaque trailing HTML block without trailing newline is not mutated.
        assert_eq!(
            format_markdown_document(
                1,
                Revision::INITIAL,
                "<div>raw</div>",
                MarkdownProfile::PortableGfm,
                RuleSet::all(),
                Selection::caret(0),
                &cancel,
            )
            .expect("opaque tail stays unchanged"),
            FormatOutcome::Unchanged
        );

        // RuleSet::none() leaves even messy documents unchanged.
        assert_eq!(
            format_markdown_document(
                1,
                Revision::INITIAL,
                "# Messy   \n\n\nno eol",
                MarkdownProfile::PortableGfm,
                RuleSet::none(),
                Selection::caret(0),
                &cancel,
            )
            .expect("no rules means unchanged"),
            FormatOutcome::Unchanged
        );
    }

    #[test]
    fn rule_set_re_enabling_an_enabled_rule_stays_idempotent() {
        for rule in QualityRule::ALL {
            let set = RuleSet::all().with(rule, true);
            assert!(set.contains(rule));
            assert_eq!(set, RuleSet::all());
        }
    }

    #[test]
    fn exact_size_limit_and_event_budget_boundaries_succeed_and_overflow_fails() {
        let cancel = CancellationFlag::new();
        let mut exact_max = "a".repeat(MAX_QUALITY_SOURCE_BYTES - 1);
        exact_max.push('\n');
        assert_eq!(exact_max.len(), MAX_QUALITY_SOURCE_BYTES);

        let analysis = analyze_quality(
            1,
            Revision::INITIAL,
            &exact_max,
            MarkdownProfile::PortableGfm,
            RuleSet::all(),
            &cancel,
        )
        .expect("exact MAX_QUALITY_SOURCE_BYTES must be accepted by analyze_quality");
        assert_eq!(analysis.diagnostics(), []);

        let outcome = format_markdown_document(
            1,
            Revision::INITIAL,
            &exact_max,
            MarkdownProfile::PortableGfm,
            RuleSet::all(),
            Selection::caret(0),
            &cancel,
        )
        .expect("exact MAX_QUALITY_SOURCE_BYTES must be accepted by format_markdown_document");
        assert_eq!(outcome, FormatOutcome::Unchanged);

        let mut seen = 0_usize;
        for step in 1..=3 {
            advance_event_budget(&mut seen, 3).expect("within exact event budget");
            assert_eq!(seen, step);
        }
        assert_eq!(
            advance_event_budget(&mut seen, 3),
            Err(QualityError::EventBudgetExceeded { max_events: 3 })
        );
    }

    #[test]
    fn diagnostics_report_exact_lines_byte_ranges_messages_and_multi_blank_lines() {
        let source = concat!(
            "---\n",
            "title: demo\n",
            "---\n",
            "# Heading 1\n",
            "## Heading 2\n",
            "### Heading 3\n",
            "##### Skipped Heading\n",
            "body  \n",
            "  \n",
            "trailing   \n",
            "\n",
            "\n",
            "\n",
            "```\n",
            "code\n",
            "```\n",
            "*bad emphasis *\n",
            "[empty]()\n",
        );
        let cancel = CancellationFlag::new();
        let analysis = analyze_quality(
            1,
            Revision::INITIAL,
            source,
            MarkdownProfile::PortableGfm,
            RuleSet::all(),
            &cancel,
        )
        .expect("analysis should succeed");

        let find = |rule: QualityRule| -> Vec<&QualityDiagnostic> {
            analysis
                .diagnostics()
                .iter()
                .filter(|d| d.rule() == rule)
                .collect()
        };

        // MD001: # -> ## -> ### are valid increments; ### -> ##### skips level 4 on line 7.
        let md001 = find(QualityRule::HeadingIncrement);
        assert_eq!(md001.len(), 1);
        assert_eq!(md001[0].line(), 7);
        assert_eq!(
            &source[md001[0].byte_range().clone()],
            "##### Skipped Heading"
        );
        assert_eq!(md001[0].message(), "Heading levels should increment by one");

        // MD009: "body  " is a hard break (allowed), "  " (whitespace-only) and "trailing   " fail.
        let md009 = find(QualityRule::TrailingSpaces);
        assert_eq!(md009.len(), 2);
        assert_eq!(md009[0].line(), 9);
        assert_eq!(&source[md009[0].byte_range().clone()], "  ");
        assert_eq!(md009[1].line(), 10);
        assert_eq!(&source[md009[1].byte_range().clone()], "   ");
        assert_eq!(
            md009[1].fix().expect("md009 fix").byte_range(),
            md009[1].byte_range()
        );
        assert_eq!(
            md009[1].message(),
            "Trailing spaces should be removed or use exactly two for a hard break"
        );

        // MD012: 3 consecutive blank lines after "trailing   \n" produce 2 diagnostics (lines 12 and 13).
        let md012 = find(QualityRule::MultipleBlankLines);
        assert_eq!(md012.len(), 2);
        assert_eq!(md012[0].line(), 12);
        assert_eq!(&source[md012[0].byte_range().clone()], "\n");
        assert_eq!(
            md012[0].fix().expect("md012 fix").byte_range(),
            md012[0].byte_range()
        );
        assert_eq!(md012[1].line(), 13);
        assert_eq!(&source[md012[1].byte_range().clone()], "\n");

        // MD040: bare fence on line 14.
        let md040 = find(QualityRule::FencedCodeLanguage);
        assert_eq!(md040.len(), 1);
        assert_eq!(md040[0].line(), 14);
        assert_eq!(&source[md040[0].byte_range().clone()], "```");

        // MD037: recoverable emphasis spacing after front matter on line 17.
        let md037 = find(QualityRule::EmphasisSpacing);
        assert_eq!(md037.len(), 1);
        assert_eq!(md037[0].line(), 17);
        assert_eq!(&source[md037[0].byte_range().clone()], "*bad emphasis *");
        let md037_fix = md037[0].fix().expect("md037 fix");
        assert_eq!(&source[md037_fix.byte_range().clone()], " ");

        // MD042: empty link destination after front matter on line 18.
        let md042 = find(QualityRule::EmptyLinkDestination);
        assert_eq!(md042.len(), 1);
        assert_eq!(md042[0].line(), 18);
        assert_eq!(&source[md042[0].byte_range().clone()], "[empty]()");
    }

    #[test]
    fn semantic_equivalence_detects_end_tag_reordering_and_opaque_adjacent_line_formats() {
        let cancel = CancellationFlag::new();
        // End tags distinguish `*a*b` from `*ab*` because adjacent Text tokens
        // cannot merge across `EndEmphasis`.
        assert_eq!(
            verify_semantic_equivalence("*a*b\n", "*ab*\n", MarkdownProfile::PortableGfm, &cancel),
            Err(QualityError::SemanticMismatch)
        );

        // A line starting immediately at `opaque.end` is NOT opaque and must be formatted.
        assert!(!advance_overlaps_opaque(
            std::slice::from_ref(&(0..10)),
            &mut 0,
            10,
            15
        ));
        assert!(advance_overlaps_opaque(
            std::slice::from_ref(&(0..10)),
            &mut 0,
            9,
            15
        ));
        assert!(!advance_overlaps_opaque(
            std::slice::from_ref(&(5..10)),
            &mut 0,
            0,
            5
        ));
        assert!(advance_overlaps_opaque(
            std::slice::from_ref(&(5..10)),
            &mut 0,
            0,
            6
        ));

        let source = "```rust\nlet x = 1;   \n```\nafter   \n";
        let FormatOutcome::Proposed(proposal) = format_markdown_document(
            1,
            Revision::INITIAL,
            source,
            MarkdownProfile::PortableGfm,
            RuleSet::all(),
            Selection::caret(0),
            &cancel,
        )
        .expect("format adjacent to code block") else {
            panic!("expected proposal");
        };
        assert_eq!(
            proposal.formatted_source(),
            "```rust\nlet x = 1;   \n```\nafter\n"
        );
        // Exactly one line changed (line 4), and no spurious extra diff hunk is appended.
        assert_eq!(proposal.diff().hunks().len(), 1);
        assert_eq!(proposal.diff().hunks()[0].original_line, 4);
        assert_eq!(
            proposal.diff().hunks()[0].before.as_deref(),
            Some("after   ")
        );
        assert_eq!(proposal.diff().hunks()[0].after.as_deref(), Some("after"));
    }

    #[test]
    fn build_diagnostic_fix_validates_all_range_boundaries_and_computes_after_caret() {
        let source = "héllo";
        let make_diag = |range: Range<usize>, replacement: &str| QualityDiagnostic {
            rule: QualityRule::HeadingSpace,
            line: 1,
            byte_range: range.clone(),
            message: "test",
            fix: Some(DiagnosticFix {
                byte_range: range,
                replacement: replacement.to_owned(),
                description: "test",
            }),
        };

        // Inverted range.
        assert!(matches!(
            build_diagnostic_fix_transaction(
                Revision::INITIAL,
                source,
                &make_diag(Range { start: 4, end: 3 }, "x"),
                Selection::caret(0),
            ),
            Err(QualityError::InvalidFix(_))
        ));
        // End beyond source length.
        assert!(matches!(
            build_diagnostic_fix_transaction(
                Revision::INITIAL,
                source,
                &make_diag(0..source.len() + 1, "x"),
                Selection::caret(0),
            ),
            Err(QualityError::InvalidFix(_))
        ));
        // Mid-UTF-8 start (`é` occupies bytes 1..3).
        assert!(matches!(
            build_diagnostic_fix_transaction(
                Revision::INITIAL,
                source,
                &make_diag(2..3, "e"),
                Selection::caret(0),
            ),
            Err(QualityError::InvalidFix(_))
        ));
        // Mid-UTF-8 end.
        assert!(matches!(
            build_diagnostic_fix_transaction(
                Revision::INITIAL,
                source,
                &make_diag(1..2, "e"),
                Selection::caret(0),
            ),
            Err(QualityError::InvalidFix(_))
        ));
        // Valid EOF insertion (`range.end == source.len()`) succeeds, and a
        // mid-string insertion (`3 + 2 = 5 < after.len()`, distinct from `3 * 2 = 6`
        // and `3 - 2 = 1`) verifies exact `after_caret = range.start + replacement.len()`.
        let eof = source.len();
        let tx = build_diagnostic_fix_transaction(
            Revision::INITIAL,
            source,
            &make_diag(eof..eof, "!!\n"),
            Selection::caret(0),
        )
        .expect("valid EOF fix must succeed");
        assert_eq!(tx.selection_after(), Selection::caret(eof + 3));

        let mid_source = "héllo world";
        let mid_tx = build_diagnostic_fix_transaction(
            Revision::INITIAL,
            mid_source,
            &make_diag(3..3, "!!"),
            Selection::caret(0),
        )
        .expect("valid mid-string fix must succeed");
        assert_eq!(mid_tx.selection_after(), Selection::caret(5));
    }

    #[test]
    fn diagnostics_skip_code_and_html_and_formatter_is_idempotent_on_trailing_blank() {
        let cancel = CancellationFlag::new();
        // Fenced code, indented code, raw HTML, and multiline inline code must not
        // emit MD009, MD012, MD018, or MD037.
        let source = "```text\n*foo *\n##NoSpace\n\n\n```\n\n    indented   \n\n\n    more\n\n<pre>\n##HtmlHeading\n\n\n</pre>\n\n`inline   \nspan`\n";
        let analysis = analyze_quality(
            1,
            Revision::INITIAL,
            source,
            MarkdownProfile::PortableGfm,
            RuleSet::all(),
            &cancel,
        )
        .expect("analysis succeeds");
        assert!(
            analysis.diagnostics.is_empty(),
            "opaque code/HTML must emit no diagnostics: {:?}",
            analysis.diagnostics
        );

        // Trailing unterminated blank line formats idempotently without introducing MD012.
        for trailing in ["a\n\n ", "a\n\n\t"] {
            let pass1 = format_markdown_document(
                1,
                Revision::INITIAL,
                trailing,
                MarkdownProfile::PortableGfm,
                RuleSet::all(),
                Selection::caret(0),
                &cancel,
            )
            .expect("pass1");
            let FormatOutcome::Proposed(proposal) = pass1 else {
                panic!("expected proposal for {trailing:?}");
            };
            assert_eq!(proposal.formatted_source(), "a\n\n");
            let pass2 = format_markdown_document(
                1,
                Revision::INITIAL,
                proposal.formatted_source(),
                MarkdownProfile::PortableGfm,
                RuleSet::all(),
                Selection::caret(0),
                &cancel,
            )
            .expect("pass2");
            assert_eq!(pass2, FormatOutcome::Unchanged);
        }

        // Single-line inline code inside a heading must not skip heading tracking or
        // cause a false-positive MD001 on the following heading; fences inside HTML
        // blocks must not emit MD040 or suppress later diagnostics.
        let inline_code_headings = "# Intro\n## Using `noter`\n### Options\n";
        let analysis = analyze_quality(
            1,
            Revision::INITIAL,
            inline_code_headings,
            MarkdownProfile::PortableGfm,
            RuleSet::all(),
            &cancel,
        )
        .expect("analysis");
        assert!(
            analysis.diagnostics.is_empty(),
            "inline code in heading must not trigger false MD001: {:?}",
            analysis.diagnostics
        );

        let html_with_fence = "<pre>\n```\n</pre>\n\n# H1\n### H3\n";
        let analysis = analyze_quality(
            1,
            Revision::INITIAL,
            html_with_fence,
            MarkdownProfile::PortableGfm,
            RuleSet::all(),
            &cancel,
        )
        .expect("analysis");
        assert_eq!(analysis.diagnostics.len(), 1);
        assert_eq!(analysis.diagnostics[0].rule, QualityRule::HeadingIncrement);

        for rule in QualityRule::ALL {
            assert!(
                rule.description().contains(rule.code()),
                "description for {:?} must identify {}",
                rule,
                rule.code()
            );
        }
    }

    #[test]
    fn line_diff_resynchronizes_single_blank_line_deletion_without_trailing_drift() {
        let mut before_lines = vec![
            "# Heading".to_owned(),
            String::new(),
            "Intro paragraph.".to_owned(),
            String::new(),
            String::new(),
        ];
        before_lines.extend((6..=50).map(|n| format!("Line {n} stays identical.")));
        let before = format!("{}\n", before_lines.join("\n"));

        let mut after_lines = before_lines.clone();
        after_lines.remove(4);
        let after = format!("{}\n", after_lines.join("\n"));

        let diff = compute_line_diff(&before, &after);
        assert_eq!(diff.hunks.len(), 1);
        assert_eq!(
            diff.hunks[0],
            FormatDiffHunk {
                original_line: 5,
                before: Some(String::new()),
                after: None,
            }
        );
    }

    #[test]
    fn line_diff_tracks_combined_blank_line_deletion_and_trailing_space_trim() {
        let before = "# Title\n\nParagraph.\n\n\nAnchor stays.\nNext body   \nTail line\n";
        let after = "# Title\n\nParagraph.\n\nAnchor stays.\nNext body\nTail line\n";
        let diff = compute_line_diff(before, after);
        assert_eq!(
            diff.hunks,
            vec![
                FormatDiffHunk {
                    original_line: 5,
                    before: Some(String::new()),
                    after: None,
                },
                FormatDiffHunk {
                    original_line: 7,
                    before: Some("Next body   ".to_owned()),
                    after: Some("Next body".to_owned()),
                },
            ]
        );
    }

    #[test]
    fn line_diff_handles_insertions_deletions_mixed_gaps_and_tie_breaks() {
        // Pure insertion at end uses 1-based line past the last original line.
        let inserted = compute_line_diff("a\nb\n", "a\nb\nc\n");
        assert_eq!(
            inserted.hunks,
            vec![FormatDiffHunk {
                original_line: 3,
                before: None,
                after: Some("c".to_owned()),
            }]
        );

        // Final-newline-only difference preserves final newline hunk.
        let final_nl = compute_line_diff("only line", "only line\n");
        assert_eq!(final_nl.hunks.len(), 1);
        assert_eq!(final_nl.hunks[0].original_line, 1);

        // Swap tie-break prefers advancing before_mid first (`>=`).
        let swapped = compute_line_diff("x\na\n", "a\nx\n");
        assert_eq!(
            swapped.hunks,
            vec![
                FormatDiffHunk {
                    original_line: 1,
                    before: Some("x".to_owned()),
                    after: None,
                },
                FormatDiffHunk {
                    original_line: 3,
                    before: None,
                    after: Some("x".to_owned()),
                },
            ]
        );

        // Duplicate boundary prefix/suffix lines prove strict `<` termination.
        let dup_insert = compute_line_diff("a\n", "a\na\n");
        assert_eq!(
            dup_insert.hunks,
            vec![FormatDiffHunk {
                original_line: 2,
                before: None,
                after: Some("a".to_owned()),
            }]
        );
        let dup_delete = compute_line_diff("a\na\n", "a\n");
        assert_eq!(
            dup_delete.hunks,
            vec![FormatDiffHunk {
                original_line: 2,
                before: Some("a".to_owned()),
                after: None,
            }]
        );

        // Mixed 2-to-1 and 1-to-2 gaps verify paired modification + deletion/insertion offsets.
        let two_to_one = compute_line_diff("keep\nx1\nx2\ntail\n", "keep\ny1\ntail\n");
        assert_eq!(
            two_to_one.hunks,
            vec![
                FormatDiffHunk {
                    original_line: 2,
                    before: Some("x1".to_owned()),
                    after: Some("y1".to_owned()),
                },
                FormatDiffHunk {
                    original_line: 3,
                    before: Some("x2".to_owned()),
                    after: None,
                },
            ]
        );
        let one_to_two = compute_line_diff("keep\nx1\ntail\n", "keep\ny1\ny2\ntail\n");
        assert_eq!(
            one_to_two.hunks,
            vec![
                FormatDiffHunk {
                    original_line: 2,
                    before: Some("x1".to_owned()),
                    after: Some("y1".to_owned()),
                },
                FormatDiffHunk {
                    original_line: 3,
                    before: None,
                    after: Some("y2".to_owned()),
                },
            ]
        );
    }

    #[test]
    fn line_diff_handles_multi_anchor_offsets_and_lcs_subsequence() {
        // Non-zero prefix (`3`) + suffix (`2`) with middle anchors and 3-to-2 / 1-to-3 gaps
        // exercises non-zero gap offsets (`b_range.start > 0`, `a_range.start > 0`, `offset > 0` in all loops)
        // plus LCS subsequence selection (`u, v` over single `w`).
        let multi_before = "p1\np2\np3\nold1\na1\nw\nu\nv\na2\nb1\nb2\nb3\na3\nb4\ns1\ns2\n";
        let multi_after = "p1\np2\np3\nnew1\na1\nu\nv\nw\na2\ny1\ny2\na3\ny3\ny4\ny5\ns1\ns2\n";
        let multi = compute_line_diff(multi_before, multi_after);
        assert_eq!(
            multi.hunks,
            vec![
                FormatDiffHunk {
                    original_line: 4,
                    before: Some("old1".to_owned()),
                    after: Some("new1".to_owned()),
                },
                FormatDiffHunk {
                    original_line: 6,
                    before: Some("w".to_owned()),
                    after: None,
                },
                FormatDiffHunk {
                    original_line: 9,
                    before: None,
                    after: Some("w".to_owned()),
                },
                FormatDiffHunk {
                    original_line: 10,
                    before: Some("b1".to_owned()),
                    after: Some("y1".to_owned()),
                },
                FormatDiffHunk {
                    original_line: 11,
                    before: Some("b2".to_owned()),
                    after: Some("y2".to_owned()),
                },
                FormatDiffHunk {
                    original_line: 12,
                    before: Some("b3".to_owned()),
                    after: None,
                },
                FormatDiffHunk {
                    original_line: 14,
                    before: Some("b4".to_owned()),
                    after: Some("y3".to_owned()),
                },
                FormatDiffHunk {
                    original_line: 15,
                    before: None,
                    after: Some("y4".to_owned()),
                },
                FormatDiffHunk {
                    original_line: 15,
                    before: None,
                    after: Some("y5".to_owned()),
                },
            ]
        );
    }

    #[test]
    fn line_diff_resynchronizes_repeated_lines_with_deterministic_tie_breaks() {
        // Repeated identical lines after an anchor distinguish `+= 1` vs `*= 1` in LCS backtrack
        // and verify DP indexing at `(i >= 2, j >= 2)` across asymmetric subsequence choices.
        let rep_a = compute_line_diff("d\nu\nv\nend_a\n", "x\nu\nu\ny\nend_b\n");
        assert_eq!(
            rep_a.hunks,
            vec![
                FormatDiffHunk {
                    original_line: 1,
                    before: Some("d".to_owned()),
                    after: Some("x".to_owned()),
                },
                FormatDiffHunk {
                    original_line: 3,
                    before: Some("v".to_owned()),
                    after: Some("u".to_owned()),
                },
                FormatDiffHunk {
                    original_line: 4,
                    before: Some("end_a".to_owned()),
                    after: Some("y".to_owned()),
                },
                FormatDiffHunk {
                    original_line: 5,
                    before: None,
                    after: Some("end_b".to_owned()),
                },
            ]
        );
        let rep_b = compute_line_diff("d\nq\nq\nend_a\n", "x\nq\nq\nend_b\n");
        assert_eq!(
            rep_b.hunks,
            vec![
                FormatDiffHunk {
                    original_line: 1,
                    before: Some("d".to_owned()),
                    after: Some("x".to_owned()),
                },
                FormatDiffHunk {
                    original_line: 4,
                    before: Some("end_a".to_owned()),
                    after: Some("end_b".to_owned()),
                },
            ]
        );
        // Distinct endings force choosing advancing `j` (`dp[i+1][j] < dp[i][j+1]`) at i=2, j=2.
        let dp_choose_j = compute_line_diff("d0\nd1\nu\nv\ny\n", "x0\nx1\ny\nu\nv\n");
        assert_eq!(
            dp_choose_j.hunks,
            vec![
                FormatDiffHunk {
                    original_line: 1,
                    before: Some("d0".to_owned()),
                    after: Some("x0".to_owned()),
                },
                FormatDiffHunk {
                    original_line: 2,
                    before: Some("d1".to_owned()),
                    after: Some("x1".to_owned()),
                },
                FormatDiffHunk {
                    original_line: 3,
                    before: None,
                    after: Some("y".to_owned()),
                },
                FormatDiffHunk {
                    original_line: 5,
                    before: Some("y".to_owned()),
                    after: None,
                },
            ]
        );
    }

    #[test]
    fn line_diff_prefix_suffix_stripping_and_myers_ses_bounds() {
        use std::fmt::Write as _;

        assert_eq!(MAX_MYERS_EDIT_DISTANCE, 512);

        // Common prefix/suffix stripping handles >501-line documents cleanly in 1 hunk.
        let mut common_510 = String::new();
        for i in 1..=510 {
            let _ = writeln!(common_510, "same-{i}");
        }
        let prefix_stripped = compute_line_diff(&format!("{common_510}removed\n"), &common_510);
        assert_eq!(
            prefix_stripped.hunks,
            vec![FormatDiffHunk {
                original_line: 511,
                before: Some("removed".to_owned()),
                after: None,
            }]
        );
        let suffix_stripped = compute_line_diff(&format!("removed\n{common_510}"), &common_510);
        assert_eq!(
            suffix_stripped.hunks,
            vec![FormatDiffHunk {
                original_line: 1,
                before: Some("removed".to_owned()),
                after: None,
            }]
        );

        // Direct Myers tests cover `d = 0` snake fast-paths, diagonal tie-break (`<`),
        // and O(1) empty-slice fast-paths above MAX_MYERS_EDIT_DISTANCE.
        assert_eq!(
            myers_lcs_anchors(&["p", "q"], &["p", "q"]),
            Some(vec![(0, 0), (1, 1)])
        );
        assert_eq!(
            myers_lcs_anchors(&["p", "q"], &["p", "q", "r"]),
            Some(vec![(0, 0), (1, 1)])
        );
        assert_eq!(
            myers_lcs_anchors(&["p", "q", "r"], &["p", "q"]),
            Some(vec![(0, 0), (1, 1)])
        );
        let mut extended_right = vec!["p", "q"];
        extended_right.extend(std::iter::repeat_n("x", 600));
        assert_eq!(
            myers_lcs_anchors(&["p", "q"], &extended_right),
            Some(vec![(0, 0), (1, 1)])
        );
        assert_eq!(
            myers_lcs_anchors(&extended_right, &["p", "q"]),
            Some(vec![(0, 0), (1, 1)])
        );
        assert_eq!(
            myers_lcs_anchors(&["p", "x"], &["p", "y"]),
            Some(vec![(0, 0)])
        );
        assert_eq!(
            myers_lcs_anchors(&["a", "y"], &["z", "a"]),
            Some(vec![(0, 1)])
        );
        assert_eq!(myers_lcs_anchors(&[], &["x"; 600]), Some(Vec::new()));
        assert_eq!(myers_lcs_anchors(&["x"; 600], &[]), Some(Vec::new()));

        let mut pure_insert_600 = String::new();
        for i in 1..=600 {
            let _ = writeln!(pure_insert_600, "ins-{i}");
        }
        let inserted_diff = compute_line_diff("", &pure_insert_600);
        assert_eq!(inserted_diff.hunks.len(), 600);
        assert!(inserted_diff.hunks.iter().all(|h| h.original_line == 1));
        let deleted_diff = compute_line_diff(&pure_insert_600, "");
        assert_eq!(deleted_diff.hunks.len(), 600);
        assert_eq!(deleted_diff.hunks[599].original_line, 600);
    }

    #[test]
    fn line_diff_myers_ses_handles_6k_sparse_docs_and_exact_512_513_bounds() {
        use std::fmt::Write as _;

        // 6,000-line document (R * C > 34M cells) with 2 distant single-line edits
        // resolves in O((N + M) * D) without quadratic DP truncation.
        let mut before_6k = String::new();
        let mut after_6k = String::new();
        for i in 1..=6_000 {
            if i != 50 {
                let _ = writeln!(before_6k, "line-{i}");
            }
            let _ = writeln!(after_6k, "line-{i}");
            if i == 5_950 {
                after_6k.push_str("inserted-tail-note\n");
            }
        }
        let sparse_6k = compute_line_diff(&before_6k, &after_6k);
        assert_eq!(
            sparse_6k.hunks,
            vec![
                FormatDiffHunk {
                    original_line: 50,
                    before: None,
                    after: Some("line-50".to_owned()),
                },
                FormatDiffHunk {
                    original_line: 5_950,
                    before: None,
                    after: Some("inserted-tail-note".to_owned()),
                },
            ]
        );

        // Exact D == 512 succeeds via Myers and resynchronizes around shifted + same-index lines.
        let build_boundary_pair = |extra_after_tail: bool| {
            let mut b = String::new();
            let mut a = String::new();
            for i in 0..128 {
                let _ = writeln!(b, "b-head-{i}");
            }
            for i in 0..129 {
                let _ = writeln!(a, "a-head-{i}");
            }
            b.push_str("shifted\n");
            a.push_str("shifted\n");
            for i in 0..71 {
                let _ = writeln!(b, "b-mid-{i}");
            }
            for i in 0..70 {
                let _ = writeln!(a, "a-mid-{i}");
            }
            b.push_str("same-idx\n");
            a.push_str("same-idx\n");
            for i in 0..56 {
                let _ = writeln!(b, "b-tail-{i}");
            }
            let tail_a = if extra_after_tail { 59 } else { 58 };
            for i in 0..tail_a {
                let _ = writeln!(a, "a-tail-{i}");
            }
            (b, a)
        };

        let (before_512, after_512) = build_boundary_pair(false);
        let at_limit = compute_line_diff(&before_512, &after_512);
        assert!(!at_limit.hunks.iter().any(|h| {
            matches!(h.before.as_deref(), Some("shifted" | "same-idx"))
                || matches!(h.after.as_deref(), Some("shifted" | "same-idx"))
        }));

        // D == 513 exceeds MAX_MYERS_EDIT_DISTANCE and falls back to linear diffing:
        // shifted lines appear in hunks while same-index identical lines are omitted.
        let (before_513, after_513) = build_boundary_pair(true);
        let above_limit = compute_line_diff(&before_513, &after_513);
        assert!(above_limit.hunks.iter().any(|h| {
            h.original_line == 129
                && h.before.as_deref() == Some("shifted")
                && h.after.as_deref() == Some("a-head-128")
        }));
        assert!(above_limit.hunks.iter().any(|h| {
            h.original_line == 130
                && h.before.as_deref() == Some("b-mid-0")
                && h.after.as_deref() == Some("shifted")
        }));
        assert!(!above_limit.hunks.iter().any(|h| {
            h.before.as_deref() == Some("same-idx") || h.after.as_deref() == Some("same-idx")
        }));
        let before_line_count = before_513.lines().count();
        assert!(
            above_limit
                .hunks
                .iter()
                .all(|h| h.original_line <= before_line_count + 1)
        );
    }

    mod line_diff_proptests {
        use proptest::prelude::*;

        use super::super::*;

        fn encode_lines(lines: &[String]) -> String {
            if lines.is_empty() {
                String::new()
            } else {
                format!("{}\n", lines.join("\n"))
            }
        }

        fn reconstruct_after_lines(
            before_lines: &[String],
            hunks: &[FormatDiffHunk],
        ) -> Vec<String> {
            let mut rebuilt = Vec::new();
            let mut b_idx = 0usize;
            for hunk in hunks {
                let target_idx = hunk
                    .original_line
                    .checked_sub(1)
                    .expect("1-based hunk line number");
                assert!(target_idx >= b_idx, "hunks must advance monotonically");
                assert!(target_idx <= before_lines.len());
                while b_idx < target_idx {
                    rebuilt.push(before_lines[b_idx].clone());
                    b_idx += 1;
                }
                match (&hunk.before, &hunk.after) {
                    (Some(b_line), Some(a_line)) => {
                        assert_eq!(&before_lines[b_idx], b_line);
                        b_idx += 1;
                        rebuilt.push(a_line.clone());
                    }
                    (Some(b_line), None) => {
                        assert_eq!(&before_lines[b_idx], b_line);
                        b_idx += 1;
                    }
                    (None, Some(a_line)) => {
                        assert_eq!(target_idx, b_idx);
                        rebuilt.push(a_line.clone());
                    }
                    (None, None) => panic!("diff hunk cannot have both None"),
                }
            }
            while b_idx < before_lines.len() {
                rebuilt.push(before_lines[b_idx].clone());
                b_idx += 1;
            }
            rebuilt
        }

        fn reference_dp_lcs_len(before_lines: &[String], after_lines: &[String]) -> usize {
            let cols = after_lines.len();
            let mut prev = vec![0usize; cols + 1];
            let mut curr = vec![0usize; cols + 1];
            for b_line in before_lines {
                for (j, a_line) in after_lines.iter().enumerate() {
                    curr[j + 1] = if b_line == a_line {
                        prev[j] + 1
                    } else {
                        prev[j + 1].max(curr[j])
                    };
                }
                std::mem::swap(&mut prev, &mut curr);
                curr.fill(0);
            }
            prev[cols]
        }

        proptest! {
            #[test]
            fn compute_line_diff_is_reconstructive_optimal_and_deterministic(
                before_lines in prop::collection::vec(prop_oneof!["", "a", "b", "c", "d", "e"], 0..48),
                after_lines in prop::collection::vec(prop_oneof!["", "a", "b", "c", "d", "e"], 0..48),
            ) {
                let before = encode_lines(&before_lines);
                let after = encode_lines(&after_lines);
                let diff = compute_line_diff(&before, &after);
                let diff_again = compute_line_diff(&before, &after);
                prop_assert_eq!(&diff, &diff_again);

                let rebuilt = reconstruct_after_lines(&before_lines, &diff.hunks);
                prop_assert_eq!(&rebuilt, &after_lines);

                let ses_cost: usize = diff
                    .hunks
                    .iter()
                    .map(|h| match (&h.before, &h.after) {
                        (Some(_), Some(_)) => 2,
                        (Some(_), None) | (None, Some(_)) => 1,
                        (None, None) => 0,
                    })
                    .sum();
                let lcs_len = reference_dp_lcs_len(&before_lines, &after_lines);
                let expected_cost = before_lines.len() + after_lines.len() - 2 * lcs_len;
                prop_assert_eq!(ses_cost, expected_cost);

                let reverse = compute_line_diff(&after, &before);
                let reverse_cost: usize = reverse
                    .hunks
                    .iter()
                    .map(|h| match (&h.before, &h.after) {
                        (Some(_), Some(_)) => 2,
                        (Some(_), None) | (None, Some(_)) => 1,
                        (None, None) => 0,
                    })
                    .sum();
                prop_assert_eq!(reverse_cost, expected_cost);
            }
        }
    }
}
