//! Conservative Markdown diagnostics that never mutate document source.

use std::ops::Range;

use super::line_endings::logical_lines;

/// One source-based Markdown diagnostic.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MarkdownDiagnostic {
    code: &'static str,
    line: usize,
    message: &'static str,
}

/// One narrowly recoverable emphasis span whose closing marker is separated
/// from its content by horizontal whitespace.
///
/// `CommonMark` does not treat this shape as emphasis. Markdown Mode may still
/// project the intended line-wide emphasis while the diagnostic engine reports
/// `MD037`; merely viewing the document never changes these source ranges.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RecoverableEmphasis {
    opening: Range<usize>,
    content: Range<usize>,
    closing: Range<usize>,
    strong: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct FenceMarker {
    character: char,
    length: usize,
    bare: bool,
}

impl FenceMarker {
    const fn closes(self, opening: Self) -> bool {
        self.character == opening.character && self.length >= opening.length && self.bare
    }
}

impl MarkdownDiagnostic {
    /// Returns the stable diagnostic identifier.
    pub const fn code(&self) -> &'static str {
        self.code
    }

    /// Returns the one-based source line.
    pub const fn line(&self) -> usize {
        self.line
    }

    /// Returns the concise diagnostic explanation.
    pub const fn message(&self) -> &'static str {
        self.message
    }
}

impl RecoverableEmphasis {
    /// Returns the opening delimiter byte range.
    pub const fn opening(&self) -> &Range<usize> {
        &self.opening
    }

    /// Returns the non-whitespace content byte range.
    pub const fn content(&self) -> &Range<usize> {
        &self.content
    }

    /// Returns the closing delimiter byte range.
    pub const fn closing(&self) -> &Range<usize> {
        &self.closing
    }

    /// Returns whether the delimiter requests strong rather than italic text.
    pub const fn is_strong(&self) -> bool {
        self.strong
    }
}

/// Finds conservative, line-wide emphasis spacing mistakes for formatted
/// projection and diagnostics.
///
/// This intentionally recognizes only an opening `*`, `**`, `_`, or `__` at
/// the first non-indented byte, a non-empty body without another delimiter of
/// the same kind, horizontal whitespace before the matching final delimiter,
/// and at most three leading spaces. Wider malformed-input recovery would risk
/// presenting punctuation with a meaning that portable Markdown does not have.
#[must_use]
pub fn recoverable_emphasis_spans(source: &str) -> Vec<RecoverableEmphasis> {
    let mut spans = Vec::new();
    let mut line_offset = 0_usize;
    for segment in logical_lines(source) {
        if let Some(span) = recoverable_emphasis_on_line(segment.content(), line_offset) {
            spans.push(span);
        }
        line_offset = line_offset
            .saturating_add(segment.content().len())
            .saturating_add(segment.ending().map_or(0, |ending| ending.as_str().len()));
    }
    spans
}

/// Analyzes Markdown source with a deliberately small, deterministic rule set.
///
/// The initial rules report skipped ATX heading levels, spacing that prevents
/// line-wide emphasis, trailing spaces that are neither absent nor the
/// two-space hard-break form, repeated blank lines, and a missing final newline.
/// Fenced code is excluded from whitespace and heading checks because those
/// bytes may be intentional.
#[must_use]
pub fn analyze_markdown(source: &str) -> Vec<MarkdownDiagnostic> {
    let mut diagnostics = Vec::new();
    visit_markdown_diagnostics(source, |diagnostic| diagnostics.push(diagnostic));
    diagnostics
}

/// Counts diagnostics without retaining a result vector.
///
/// This follows the same deterministic rule traversal as [`analyze_markdown`]
/// and is intended for status summaries that do not display individual items.
#[must_use]
pub fn count_markdown_diagnostics(source: &str) -> usize {
    let mut count = 0_usize;
    visit_markdown_diagnostics(source, |_| count += 1);
    count
}

fn visit_markdown_diagnostics(source: &str, mut emit: impl FnMut(MarkdownDiagnostic)) {
    let mut fence = None;
    let mut previous_heading_level = None;
    let mut consecutive_blank_lines = 0_usize;
    let mut line_count = 0_usize;
    let mut final_line_has_ending = false;

    for (line_index, segment) in logical_lines(source).enumerate() {
        let line_number = line_index + 1;
        let line = segment.content();
        line_count = line_number;
        final_line_has_ending = segment.ending().is_some();
        if let Some(marker) = fence_marker(line) {
            if fence.is_some_and(|opening| marker.closes(opening)) {
                fence = None;
            } else if fence.is_none() {
                fence = Some(marker);
            } else {
                continue;
            }
            consecutive_blank_lines = 0;
            continue;
        }

        if fence.is_some() {
            continue;
        }

        if recoverable_emphasis_on_line(line, 0).is_some() {
            emit(MarkdownDiagnostic {
                code: "MD037",
                line: line_number,
                message: "Spaces inside emphasis markers prevent portable formatting",
            });
        }

        let trailing_spaces = line.len() - line.trim_end_matches(' ').len();
        let content_before_spaces = &line[..line.len() - trailing_spaces];
        let is_hard_break =
            trailing_spaces == 2 && !content_before_spaces.trim_matches([' ', '\t']).is_empty();
        if trailing_spaces != 0 && !is_hard_break {
            emit(MarkdownDiagnostic {
                code: "MD009",
                line: line_number,
                message: "Trailing spaces should be removed or use exactly two for a hard break",
            });
        }

        if line.trim_matches([' ', '\t']).is_empty() {
            consecutive_blank_lines += 1;
            if consecutive_blank_lines > 1 {
                emit(MarkdownDiagnostic {
                    code: "MD012",
                    line: line_number,
                    message: "Multiple consecutive blank lines",
                });
            }
            continue;
        }
        consecutive_blank_lines = 0;

        if let Some(level) = atx_heading_level(line)
            && previous_heading_level.is_some_and(|previous| level > previous + 1)
        {
            emit(MarkdownDiagnostic {
                code: "MD001",
                line: line_number,
                message: "Heading levels should increment by one",
            });
            previous_heading_level = Some(level);
        } else if let Some(level) = atx_heading_level(line) {
            previous_heading_level = Some(level);
        }
    }

    if !source.is_empty() && !final_line_has_ending {
        emit(MarkdownDiagnostic {
            code: "MD047",
            line: line_count,
            message: "File should end with a newline",
        });
    }
}

fn recoverable_emphasis_on_line(line: &str, line_offset: usize) -> Option<RecoverableEmphasis> {
    let content_start = line.len() - line.trim_start_matches(' ').len();
    if content_start > 3 {
        return None;
    }
    let candidate = &line[content_start..];
    let (marker, marker_length) = if candidate.starts_with("**") {
        ('*', 2)
    } else if candidate.starts_with("__") {
        ('_', 2)
    } else if candidate.starts_with('*') {
        ('*', 1)
    } else if candidate.starts_with('_') {
        ('_', 1)
    } else {
        return None;
    };
    let after_opening = candidate.get(marker_length..)?;
    if after_opening.chars().next().is_none_or(char::is_whitespace) {
        return None;
    }

    let without_outer_whitespace = candidate.trim_end_matches([' ', '\t']);
    let closing_text = if marker_length == 2 {
        match marker {
            '*' => "**",
            '_' => "__",
            _ => return None,
        }
    } else {
        match marker {
            '*' => "*",
            '_' => "_",
            _ => return None,
        }
    };
    let without_closing = without_outer_whitespace.strip_suffix(closing_text)?;
    let closing_start = content_start + without_closing.len();
    let interior_start = content_start + marker_length;
    let interior = without_closing.get(marker_length..)?;
    let content = interior.trim_end_matches([' ', '\t']);
    if content.is_empty() || content.len() == interior.len() || content.contains(marker) {
        return None;
    }
    let content_end = interior_start + content.len();
    Some(RecoverableEmphasis {
        opening: line_offset + content_start..line_offset + interior_start,
        content: line_offset + interior_start..line_offset + content_end,
        closing: line_offset + closing_start..line_offset + closing_start + marker_length,
        strong: marker_length == 2,
    })
}

fn fence_marker(line: &str) -> Option<FenceMarker> {
    let trimmed = markdown_block_start(line)?;
    let marker = trimmed.chars().next()?;
    if !matches!(marker, '`' | '~') {
        return None;
    }
    let length = trimmed
        .chars()
        .take_while(|character| *character == marker)
        .count();
    if length < 3 {
        return None;
    }
    Some(FenceMarker {
        character: marker,
        length,
        bare: trimmed[length..].trim_matches([' ', '\t']).is_empty(),
    })
}

fn atx_heading_level(line: &str) -> Option<usize> {
    let trimmed = markdown_block_start(line)?;
    let level = trimmed
        .chars()
        .take_while(|character| *character == '#')
        .count();
    if !(1..=6).contains(&level) {
        return None;
    }
    trimmed
        .as_bytes()
        .get(level)
        .is_some_and(u8::is_ascii_whitespace)
        .then_some(level)
}

fn markdown_block_start(line: &str) -> Option<&str> {
    let trimmed = line.trim_start_matches(' ');
    (line.len() - trimmed.len() <= 3).then_some(trimmed)
}

/// Inline Markdown formatting style supported by sticky formatting intent.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InlineFormatStyle {
    /// Strong emphasis (`**...**`).
    Bold,
    /// Emphasis (`*...*`).
    Italic,
    /// GFM strikethrough (`~~...~~`).
    Strikethrough,
    /// Inline code span (`` `...` ``).
    InlineCode,
}

impl InlineFormatStyle {
    /// Canonical nesting order from outermost to innermost delimiter.
    pub const ALL: [Self; 4] = [
        Self::Bold,
        Self::Italic,
        Self::Strikethrough,
        Self::InlineCode,
    ];

    const fn bit(self) -> u8 {
        match self {
            Self::Bold => 0x01,
            Self::Italic => 0x02,
            Self::Strikethrough => 0x04,
            Self::InlineCode => 0x08,
        }
    }

    /// Returns the canonical Markdown delimiter for this inline style.
    #[must_use]
    pub const fn marker(self) -> &'static str {
        match self {
            Self::Bold => "**",
            Self::Italic => "*",
            Self::Strikethrough => "~~",
            Self::InlineCode => "`",
        }
    }
}

/// Source update produced when sticky formatting intent synthesizes real
/// Markdown delimiters around newly inserted printable characters.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StickySynthesis {
    text: String,
    caret_byte: usize,
}

impl StickySynthesis {
    /// Returns the updated Markdown block source containing synthesized delimiters.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Consumes the synthesis and returns the updated Markdown source string.
    #[must_use]
    pub fn into_text(self) -> String {
        self.text
    }

    /// Returns the UTF-8 byte offset where the caret should land inside the
    /// newly synthesized span (immediately after the inserted text, before the
    /// closing delimiters).
    #[must_use]
    pub const fn caret_byte(&self) -> usize {
        self.caret_byte
    }
}

/// In-memory sticky formatting intent for empty selections in Markdown Mode
/// (FR-117).
///
/// Toggling Bold, Italic, Strikethrough, or Inline Code at a collapsed caret
/// records virtual formatting intent here without writing invalid empty marker
/// pairs (`****`) into the document. Delimiters are synthesized only when
/// printable characters are inserted, and intent carries across Enter and
/// horizontal whitespace until toggled off or the caret moves away.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ActiveFormattingState {
    mask: u8,
    anchor_byte: Option<usize>,
}

impl ActiveFormattingState {
    /// Creates an empty formatting intent state.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            mask: 0,
            anchor_byte: None,
        }
    }

    /// Returns whether no virtual formatting style is armed.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.mask == 0
    }

    /// Returns the UTF-8 byte offset where virtual intent is anchored, if any.
    #[must_use]
    pub const fn anchor_byte(self) -> Option<usize> {
        self.anchor_byte
    }

    /// Returns whether `style` is currently armed.
    #[must_use]
    pub const fn contains(self, style: InlineFormatStyle) -> bool {
        (self.mask & style.bit()) != 0
    }

    /// Clears all pending virtual formatting intent.
    pub const fn clear(&mut self) {
        self.mask = 0;
        self.anchor_byte = None;
    }

    /// Toggles `style` at `caret_byte`.
    ///
    /// If intent was previously anchored at a different caret position, the
    /// stale mask is cleared before toggling `style`.
    pub fn toggle(&mut self, style: InlineFormatStyle, caret_byte: usize) {
        if self.anchor_byte != Some(caret_byte) {
            self.mask = 0;
        }
        self.mask ^= style.bit();
        self.anchor_byte = (self.mask != 0).then_some(caret_byte);
    }

    /// Clears stale virtual intent when the caret moves away from its anchor.
    pub fn reconcile_caret(&mut self, caret_byte: usize) {
        if self.anchor_byte != Some(caret_byte) {
            self.clear();
        }
    }

    /// Returns the opening delimiter sequence for all armed styles.
    #[must_use]
    pub fn opening_delimiters(self) -> String {
        let mut delimiters = String::new();
        for style in InlineFormatStyle::ALL {
            if self.contains(style) {
                delimiters.push_str(style.marker());
            }
        }
        delimiters
    }

    /// Returns the matching closing delimiter sequence in exact reverse order.
    #[must_use]
    pub fn closing_delimiters(self) -> String {
        let mut delimiters = String::new();
        for style in InlineFormatStyle::ALL.into_iter().rev() {
            if self.contains(style) {
                delimiters.push_str(style.marker());
            }
        }
        delimiters
    }

    /// Processes a completed edit from `before` to `after` while virtual intent
    /// is armed.
    ///
    /// - A pure line break (`\n`, `\r\n`, `\r`) or horizontal whitespace
    ///   insertion at the anchor advances the anchor and preserves the armed
    ///   styles without writing empty delimiters.
    /// - A pure printable insertion at the anchor synthesizes balanced opening
    ///   and closing delimiters (respecting `max_bytes`), clears virtual intent
    ///   because the caret now sits inside real delimiters, and returns the
    ///   synthesized source and caret offset.
    /// - Any other edit (deletion, out-of-anchor change, control-only input, or
    ///   size-limit overflow) clears virtual intent and returns `None`.
    pub fn apply_post_edit(
        &mut self,
        before: &str,
        after: &str,
        max_bytes: usize,
    ) -> Option<StickySynthesis> {
        let anchor = self.anchor_byte?;
        if anchor > before.len() || !before.is_char_boundary(anchor) || after.len() <= before.len()
        {
            self.clear();
            return None;
        }
        let prefix = &before[..anchor];
        let suffix = &before[anchor..];
        if !after.starts_with(prefix) || !after.ends_with(suffix) {
            self.clear();
            return None;
        }
        let inserted_end = after.len() - suffix.len();
        let inserted = &after[anchor..inserted_end];
        if is_sticky_carry_insertion(inserted) {
            self.anchor_byte = Some(inserted_end);
            return None;
        }
        if !inserted
            .chars()
            .any(|ch| !ch.is_control() && !ch.is_whitespace())
            || inserted.contains(['\n', '\r'])
            || inserted.chars().next().is_some_and(char::is_whitespace)
            || inserted
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace)
            || self.conflicts_with_inserted(inserted)
        {
            self.clear();
            return None;
        }
        let opening = self.opening_delimiters();
        let closing = self.closing_delimiters();
        let added_bytes = opening.len() + closing.len();
        if after.len().saturating_add(added_bytes) > max_bytes {
            self.clear();
            return None;
        }
        let mut text = String::with_capacity(after.len() + added_bytes);
        text.push_str(prefix);
        text.push_str(&opening);
        text.push_str(inserted);
        text.push_str(&closing);
        text.push_str(suffix);
        let caret_byte = anchor + opening.len() + inserted.len();
        self.clear();
        Some(StickySynthesis { text, caret_byte })
    }

    fn conflicts_with_inserted(&self, inserted: &str) -> bool {
        (self.contains(InlineFormatStyle::InlineCode) && inserted.contains('`'))
            || ((self.contains(InlineFormatStyle::Bold)
                || self.contains(InlineFormatStyle::Italic))
                && inserted.contains('*'))
            || (self.contains(InlineFormatStyle::Strikethrough) && inserted.contains('~'))
    }
}

fn is_sticky_carry_insertion(inserted: &str) -> bool {
    matches!(inserted, "\n" | "\r\n" | "\r")
        || (!inserted.is_empty() && inserted.chars().all(|ch| ch == ' ' || ch == '\t'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_document_has_no_diagnostics() {
        let source =
            "# Noter\n\nA focused **Markdown** editor.\n\n## Details\n\n- Fast\n- Private\n";

        assert_eq!(analyze_markdown(source).len(), 0);
    }

    #[test]
    fn line_wide_emphasis_spacing_has_exact_recovery_ranges_and_diagnostic() {
        let source = "Hello World.\n*The sum of the square root of any two sides. *\n";

        let spans = recoverable_emphasis_spans(source);

        assert_eq!(spans.len(), 1);
        let span = &spans[0];
        assert_eq!(&source[span.opening().clone()], "*");
        assert_eq!(
            &source[span.content().clone()],
            "The sum of the square root of any two sides."
        );
        assert_eq!(&source[span.closing().clone()], "*");
        assert!(!span.is_strong());
        assert_eq!(
            analyze_markdown(source)
                .iter()
                .map(|diagnostic| (diagnostic.code(), diagnostic.line()))
                .collect::<Vec<_>>(),
            vec![("MD037", 2)]
        );
    }

    #[test]
    fn strong_and_underscore_spacing_are_recoverable_without_guessing_broadly() {
        let source = "**strong **\r\n   _italic _\r__strong __";
        let spans = recoverable_emphasis_spans(source);

        assert_eq!(spans.len(), 3);
        assert!(spans[0].is_strong());
        assert!(!spans[1].is_strong());
        assert!(spans[2].is_strong());
        assert_eq!(&source[spans[1].opening().clone()], "_");
        assert_eq!(&source[spans[1].content().clone()], "italic");
        assert_eq!(&source[spans[1].closing().clone()], "_");
    }

    #[test]
    fn emphasis_recovery_rejects_ambiguous_or_structural_punctuation() {
        for source in [
            "* valid list item *\n",
            "four * three *\n",
            "*nested * marker *\n",
            "    *indented *\n",
            "*already-valid*\n",
            "*mismatched _\n",
            "`*code *`\n",
            "***\n",
        ] {
            assert!(
                recoverable_emphasis_spans(source).is_empty(),
                "unexpected recovery for {source:?}"
            );
        }
    }

    #[test]
    fn diagnostics_have_stable_codes_and_lines() {
        let source = "# Heading \n\n\n### Skipped\nNo final newline";

        let diagnostics = analyze_markdown(source);

        assert_eq!(
            diagnostics
                .iter()
                .map(|diagnostic| { (diagnostic.code(), diagnostic.line(), diagnostic.message(),) })
                .collect::<Vec<_>>(),
            vec![
                (
                    "MD009",
                    1,
                    "Trailing spaces should be removed or use exactly two for a hard break",
                ),
                ("MD012", 3, "Multiple consecutive blank lines"),
                ("MD001", 4, "Heading levels should increment by one"),
                ("MD047", 5, "File should end with a newline"),
            ]
        );
    }

    #[test]
    fn count_uses_the_exact_diagnostic_traversal_without_retaining_items() {
        for source in [
            "",
            "# Clean\n",
            "# Heading \n\n\n### Skipped\nNo final newline",
            "```text\nintentional  \n```\n",
        ] {
            assert_eq!(
                count_markdown_diagnostics(source),
                analyze_markdown(source).len()
            );
        }
    }

    #[test]
    fn fenced_code_preserves_intentional_whitespace_and_heading_text() {
        let source = "# Heading\n\n```text\n### Not a heading   \n\n\n```\n\n## Next\n";

        assert_eq!(analyze_markdown(source).len(), 0);
    }

    #[test]
    fn two_space_hard_break_is_not_reported() {
        assert_eq!(
            analyze_markdown("# Heading\n\nFirst line  \nSecond line\n").len(),
            0
        );
    }

    #[test]
    fn closing_fence_must_use_the_opening_marker() {
        let source =
            "# Heading\n\n```text\n### Hidden\n~~~\n#### Still hidden\n```\n\n## Visible\n";

        assert_eq!(analyze_markdown(source).len(), 0);
    }

    #[test]
    fn fence_closer_must_be_bare_and_at_least_as_long_as_the_opener() {
        let source = "# Heading\n\n````text\n```\n### Hidden\n````still code\n#### Hidden too\n````\n\n## Visible\n";

        assert_eq!(analyze_markdown(source).len(), 0);
        assert_eq!(
            fence_marker("````text"),
            Some(FenceMarker {
                character: '`',
                length: 4,
                bare: false,
            })
        );
        assert!(fence_marker("``").is_none());
    }

    #[test]
    fn a_valid_fence_closer_restores_diagnostics() {
        let source = "# Heading\n\n```text\n### Hidden\n```\n\n### Visible skip\n";

        assert_eq!(
            analyze_markdown(source)
                .iter()
                .map(|diagnostic| (diagnostic.code(), diagnostic.line()))
                .collect::<Vec<_>>(),
            vec![("MD001", 7)]
        );
    }

    #[test]
    fn invalid_and_code_indented_atx_markers_are_ignored() {
        let source = "# Heading\n\n####### Too deep\n\n###No separator\n\n    ### Indented code\n\n## Visible\n";

        assert_eq!(analyze_markdown(source).len(), 0);
    }

    #[test]
    fn whitespace_only_lines_are_blank_and_not_hard_breaks() {
        let source = "# Heading\n \n  \n## Visible\n";

        assert_eq!(
            analyze_markdown(source)
                .iter()
                .map(|diagnostic| (diagnostic.code(), diagnostic.line()))
                .collect::<Vec<_>>(),
            vec![("MD009", 2), ("MD009", 3), ("MD012", 3)]
        );
    }

    #[test]
    fn cr_and_mixed_endings_have_exact_line_numbers_and_final_newline_state() {
        let source = "# Heading\r\r\r### Skipped\rLast line\r";

        assert_eq!(
            analyze_markdown(source)
                .iter()
                .map(|diagnostic| (diagnostic.code(), diagnostic.line()))
                .collect::<Vec<_>>(),
            vec![("MD012", 3), ("MD001", 4)]
        );

        let mixed_without_final_ending = "# Heading\r\n\r### Skipped\nLast line";
        assert_eq!(
            analyze_markdown(mixed_without_final_ending)
                .iter()
                .map(|diagnostic| (diagnostic.code(), diagnostic.line()))
                .collect::<Vec<_>>(),
            vec![("MD001", 3), ("MD047", 4)]
        );
    }

    #[test]
    fn sticky_formatting_toggles_combines_carries_across_enter_and_synthesizes_delimiters() {
        let mut state = ActiveFormattingState::new();
        assert!(state.is_empty());
        assert_eq!(state.anchor_byte(), None);
        assert!(!state.contains(InlineFormatStyle::Bold));

        // Toggling Bold then off leaves state empty and writes nothing.
        state.toggle(InlineFormatStyle::Bold, 6);
        assert!(!state.is_empty());
        assert!(state.contains(InlineFormatStyle::Bold));
        assert_eq!(state.anchor_byte(), Some(6));
        state.toggle(InlineFormatStyle::Bold, 6);
        assert!(state.is_empty());
        assert_eq!(state.anchor_byte(), None);

        // Combine Bold + Italic + Strikethrough + InlineCode at byte 6.
        state.toggle(InlineFormatStyle::Bold, 6);
        state.toggle(InlineFormatStyle::Italic, 6);
        state.toggle(InlineFormatStyle::Strikethrough, 6);
        state.toggle(InlineFormatStyle::InlineCode, 6);
        assert_eq!(state.opening_delimiters(), "***~~`");
        assert_eq!(state.closing_delimiters(), "`~~***");

        // Toggling at a new caret position resets stale styles first.
        state.toggle(InlineFormatStyle::Bold, 2);
        assert!(state.contains(InlineFormatStyle::Bold));
        assert!(!state.contains(InlineFormatStyle::Italic));
        assert_eq!(state.anchor_byte(), Some(2));

        // Carry across LF, CRLF, CR, and horizontal spaces without writing empty markers.
        state.clear();
        state.toggle(InlineFormatStyle::Bold, 5);
        state.toggle(InlineFormatStyle::Italic, 5);
        assert_eq!(state.apply_post_edit("Hello", "Hello\n", 1024), None);
        assert_eq!(state.anchor_byte(), Some(6));
        assert_eq!(state.apply_post_edit("Hello\n", "Hello\n\r\n", 1024), None);
        assert_eq!(state.anchor_byte(), Some(8));
        assert_eq!(
            state.apply_post_edit("Hello\n\r\n", "Hello\n\r\n\r", 1024),
            None
        );
        assert_eq!(state.anchor_byte(), Some(9));
        assert_eq!(
            state.apply_post_edit("Hello\n\r\n\r", "Hello\n\r\n\r \t", 1024),
            None
        );
        assert_eq!(state.anchor_byte(), Some(11));
        assert!(state.contains(InlineFormatStyle::Bold));
        assert!(state.contains(InlineFormatStyle::Italic));

        // Typing printable text synthesizes balanced delimiters and places caret inside.
        let synth = state
            .apply_post_edit("Hello\n\r\n\r \t", "Hello\n\r\n\r \tcafé", 1024)
            .expect("printable insertion should synthesize delimiters");
        assert_eq!(synth.text(), "Hello\n\r\n\r \t***café***");
        assert_eq!(synth.caret_byte(), 11 + 3 + "café".len());
        assert_eq!(synth.into_text(), "Hello\n\r\n\r \t***café***");
        assert!(state.is_empty());
        assert_eq!(state.anchor_byte(), None);
    }

    #[test]
    fn sticky_formatting_reconciles_caret_and_fails_closed_on_invalid_or_oversized_edits() {
        let mut state = ActiveFormattingState::new();
        state.toggle(InlineFormatStyle::Bold, 4);
        state.reconcile_caret(4);
        assert!(state.contains(InlineFormatStyle::Bold));
        state.reconcile_caret(5);
        assert!(state.is_empty());

        // Mid-string insertion with InlineCode (1 + 1 = 2 != 1 * 1 = 1) tests
        // exact `max_bytes` arithmetic and preserves prefix and suffix cleanly.
        state.toggle(InlineFormatStyle::InlineCode, 2);
        let mid = state
            .apply_post_edit("abXY", "ab!XY", 7)
            .expect("exact max_bytes boundary must succeed");
        assert_eq!(mid.text(), "ab`!`XY");
        assert_eq!(mid.caret_byte(), 4);

        // Exceeding max_bytes by 1 clears state and returns None.
        state.toggle(InlineFormatStyle::InlineCode, 2);
        assert_eq!(state.apply_post_edit("abXY", "ab!XY", 6), None);
        assert!(state.is_empty());

        // Deletion, out-of-anchor edit, mid-UTF-8 anchor, out-of-bounds anchor, and control-only input all clear cleanly.
        state.toggle(InlineFormatStyle::InlineCode, 2);
        assert_eq!(state.apply_post_edit("abcd", "abc", 64), None);
        assert!(state.is_empty());

        state.toggle(InlineFormatStyle::InlineCode, 2);
        assert_eq!(state.apply_post_edit("abcd", "Xabcd", 64), None);
        assert!(state.is_empty());

        state.toggle(InlineFormatStyle::InlineCode, 2);
        assert_eq!(state.apply_post_edit("abcd", "abcdX", 64), None);
        assert!(state.is_empty());

        state.toggle(InlineFormatStyle::InlineCode, 1);
        assert_eq!(state.apply_post_edit("é", "éx", 64), None);
        assert!(state.is_empty());

        state.toggle(InlineFormatStyle::InlineCode, 10);
        assert_eq!(state.apply_post_edit("ab", "abx", 64), None);
        assert!(state.is_empty());

        state.toggle(InlineFormatStyle::InlineCode, 2);
        assert_eq!(state.apply_post_edit("ab", "ab\u{0007}", 64), None);
        assert!(state.is_empty());

        // Multiline, leading/trailing whitespace, and delimiter-conflicting insertions
        // clear virtual state rather than synthesizing invalid CommonMark.
        for (style, inserted) in [
            (InlineFormatStyle::Bold, "a\nb"),
            (InlineFormatStyle::Bold, " world"),
            (InlineFormatStyle::Bold, "world "),
            (InlineFormatStyle::Bold, "a*b"),
            (InlineFormatStyle::Italic, "*"),
            (InlineFormatStyle::InlineCode, "`"),
            (InlineFormatStyle::Strikethrough, "~"),
        ] {
            state.toggle(style, 2);
            let after = format!("ab{inserted}");
            assert_eq!(
                state.apply_post_edit("ab", &after, 64),
                None,
                "style={style:?} inserted={inserted:?}"
            );
            assert!(state.is_empty());
        }

        // Happy-path Strikethrough synthesis verifies `conflicts_with_inserted`
        // only rejects `~` and wraps ordinary text cleanly.
        state.toggle(InlineFormatStyle::Strikethrough, 2);
        let strike = state
            .apply_post_edit("ab", "abx", 64)
            .expect("strikethrough synthesis");
        assert_eq!(strike.into_text(), "ab~~x~~");

        // No-op when anchor is unset.
        assert_eq!(state.apply_post_edit("ab", "abx", 64), None);
    }
}
