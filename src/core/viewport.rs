//! Rope-backed virtualized viewport vertical slice for the M5 editor gate.
//!
//! Projects only the visible logical line window (plus bounded overscan) and a
//! bounded horizontal slice per line directly from `ropey::Rope` without
//! materializing a full-document contiguous `String` or emitting whole-document
//! accessibility trees.
//!
//! This module owns pure coordinate mapping, bounded visible-window projection,
//! and bounded accessibility text-run generation. Edits, history, save, and
//! crash recovery remain exclusively owned by [`crate::core::document::Document`].

use std::ops::Range;

use ropey::Rope;

use super::edit::Selection;
use super::line_endings::LineEnding;
use super::revision::Revision;

/// Maximum logical lines projected in a single viewport slice (visible + overscan).
pub const MAX_VIEWPORT_LINES: usize = 512;
/// Default horizontal byte ceiling per projected line so 50 MiB single-line
/// files never copy or shape megabytes on one frame.
pub const DEFAULT_HORIZONTAL_WINDOW_BYTES: usize = 8_192;
/// Maximum horizontal byte window permitted for one projected line.
pub const MAX_HORIZONTAL_WINDOW_BYTES: usize = 65_536;

/// Parameters defining which portion of a rope is projected into one frame.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ViewportSpec {
    /// Zero-based first visible logical line.
    pub first_visible_line: usize,
    /// Number of visible lines that fit in the editor viewport.
    pub visible_lines: usize,
    /// Extra lines projected above and below the viewport for smooth scrolling.
    pub overscan_lines: usize,
    /// Zero-based byte offset into each logical line for horizontal scrolling.
    pub horizontal_byte_offset: usize,
    /// Maximum UTF-8 bytes materialized per logical line.
    pub horizontal_max_bytes: usize,
}

impl Default for ViewportSpec {
    fn default() -> Self {
        Self {
            first_visible_line: 0,
            visible_lines: 40,
            overscan_lines: 4,
            horizontal_byte_offset: 0,
            horizontal_max_bytes: DEFAULT_HORIZONTAL_WINDOW_BYTES,
        }
    }
}

/// One projected logical line inside a [`ViewportSlice`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ViewportLine {
    /// Zero-based logical line index in the full document rope.
    pub line_index: usize,
    /// Exact UTF-8 byte range of this logical line's content (excluding its ending).
    pub content_byte_range: Range<usize>,
    /// Exact UTF-8 byte range materialized into `display_text`.
    pub visible_byte_range: Range<usize>,
    /// Bounded UTF-8 display text (excluding the line terminator).
    pub display_text: String,
    /// Original line terminator (`\n`, `\r\n`, or `\r`), if present.
    pub line_ending: Option<LineEnding>,
    /// Whether content exists before `visible_byte_range.start`.
    pub truncated_left: bool,
    /// Whether content exists after `visible_byte_range.end`.
    pub truncated_right: bool,
}

/// One bounded visible-window accessibility text run tied to source bytes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AccessibleLineRun {
    /// Zero-based logical line index in the full document.
    pub line_index: usize,
    /// Exact UTF-8 source byte range represented by this run.
    pub source_byte_range: Range<usize>,
    /// Exact UTF-8 text exposed to assistive technology for this visible line.
    pub text: String,
}

/// One visible line's clamped portion of a document-wide selection.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct VisibleSelectionSpan {
    /// Zero-based logical line index.
    pub line_index: usize,
    /// Byte range relative to `ViewportLine::display_text`.
    pub display_byte_range: Range<usize>,
}

/// Revision-tagged virtualized viewport projection over a `ropey::Rope`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ViewportSlice {
    document_serial: u64,
    revision: Revision,
    total_lines: usize,
    total_bytes: usize,
    line_range: Range<usize>,
    lines: Vec<ViewportLine>,
}

impl ViewportSlice {
    /// Projects the bounded visible line window from `rope` in O(visible lines + log N).
    #[must_use]
    pub fn project(
        document_serial: u64,
        revision: Revision,
        rope: &Rope,
        spec: ViewportSpec,
    ) -> Self {
        let total_lines = logical_line_count(rope);
        let total_bytes = rope.len_bytes();
        let line_range = compute_line_range(total_lines, spec);
        let horizontal_cap = spec
            .horizontal_max_bytes
            .clamp(1, MAX_HORIZONTAL_WINDOW_BYTES);

        let mut lines = Vec::with_capacity(line_range.len());
        for line_index in line_range.clone() {
            lines.push(project_logical_line(
                rope,
                line_index,
                spec.horizontal_byte_offset,
                horizontal_cap,
            ));
        }

        Self {
            document_serial,
            revision,
            total_lines,
            total_bytes,
            line_range,
            lines,
        }
    }

    /// Returns `true` only when both document identity and revision match.
    #[must_use]
    pub const fn is_current_for(&self, document_serial: u64, revision: Revision) -> bool {
        self.document_serial == document_serial && self.revision.get() == revision.get()
    }

    /// Returns the total logical line count in the full rope.
    #[must_use]
    pub const fn total_lines(&self) -> usize {
        self.total_lines
    }

    /// Returns the total UTF-8 byte length of the full rope.
    #[must_use]
    pub const fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    /// Returns the projected zero-based logical line range.
    #[must_use]
    pub const fn line_range(&self) -> &Range<usize> {
        &self.line_range
    }

    /// Returns the projected viewport lines in order.
    #[must_use]
    pub fn lines(&self) -> &[ViewportLine] {
        &self.lines
    }

    /// Builds bounded visible-window accessibility runs (O(visible lines) nodes
    /// instead of whole-document nodes).
    #[must_use]
    pub fn accessible_runs(&self) -> Vec<AccessibleLineRun> {
        self.lines
            .iter()
            .map(|line| AccessibleLineRun {
                line_index: line.line_index,
                source_byte_range: line.visible_byte_range.clone(),
                text: line.display_text.clone(),
            })
            .collect()
    }

    /// Maps any full-document selection (including offscreen selections) onto
    /// only the visible projected lines.
    #[must_use]
    pub fn visible_selection_spans(&self, selection: Selection) -> Vec<VisibleSelectionSpan> {
        let ordered = selection.ordered_range();
        let sel_start = ordered.start();
        let sel_end = ordered.end();
        if sel_start >= sel_end {
            return Vec::new();
        }
        let mut spans = Vec::new();
        for line in &self.lines {
            let vis = &line.visible_byte_range;
            let overlap_start = sel_start.max(vis.start);
            let overlap_end = sel_end.min(vis.end);
            if overlap_start < overlap_end {
                spans.push(VisibleSelectionSpan {
                    line_index: line.line_index,
                    display_byte_range: (overlap_start - vis.start)..(overlap_end - vis.start),
                });
            }
        }
        spans
    }
}

/// Counts logical lines in `rope` treating CR, LF, and CRLF as line breaks.
#[must_use]
pub fn logical_line_count(rope: &Rope) -> usize {
    rope.len_lines().max(1)
}

/// Maps a UTF-8 source byte offset in `rope` to `(line_index, byte_offset_in_line)`.
///
/// Returns `None` if `source_byte` is out of bounds or splits a UTF-8 codepoint
/// or CRLF terminator.
#[must_use]
pub fn source_byte_to_line_col(rope: &Rope, source_byte: usize) -> Option<(usize, usize)> {
    if source_byte > rope.len_bytes() {
        return None;
    }
    let char_idx = rope.try_byte_to_char(source_byte).ok()?;
    if rope.char_to_byte(char_idx) != source_byte {
        return None;
    }
    if char_idx > 0
        && char_idx < rope.len_chars()
        && rope.char(char_idx - 1) == '\r'
        && rope.char(char_idx) == '\n'
    {
        return None;
    }
    let line_index = rope.char_to_line(char_idx);
    let line_start_byte = rope.line_to_byte(line_index);
    Some((line_index, source_byte - line_start_byte))
}

/// Maps `(line_index, byte_offset_in_line)` back to an exact UTF-8 source byte
/// offset in `rope`.
///
/// Clamps `byte_offset_in_line` to the line's content end (excluding its
/// terminator) on a valid UTF-8 character boundary.
#[must_use]
pub fn line_col_to_source_byte(
    rope: &Rope,
    line_index: usize,
    byte_offset_in_line: usize,
) -> Option<usize> {
    if line_index >= logical_line_count(rope) {
        return None;
    }
    let (content_range, _) = logical_line_content_range(rope, line_index);
    let target = content_range
        .start
        .saturating_add(byte_offset_in_line)
        .min(content_range.end);
    Some(floor_rope_char_boundary(rope, target))
}

fn compute_line_range(total_lines: usize, spec: ViewportSpec) -> Range<usize> {
    let clamped_first = spec.first_visible_line.min(total_lines.saturating_sub(1));
    let start = clamped_first.saturating_sub(spec.overscan_lines);
    let desired = spec
        .visible_lines
        .max(1)
        .saturating_add(spec.overscan_lines.saturating_mul(2))
        .min(MAX_VIEWPORT_LINES);
    let end = start.saturating_add(desired).min(total_lines);
    start..end
}

fn logical_line_content_range(
    rope: &Rope,
    line_index: usize,
) -> (Range<usize>, Option<LineEnding>) {
    let line_start = rope.line_to_byte(line_index);
    let line_slice = rope.line(line_index);
    let raw_len = line_slice.len_bytes();
    let (ending, ending_bytes) = if raw_len >= 1 && line_slice.byte(raw_len - 1) == b'\n' {
        if raw_len >= 2 && line_slice.byte(raw_len - 2) == b'\r' {
            (Some(LineEnding::CrLf), 2)
        } else {
            (Some(LineEnding::Lf), 1)
        }
    } else if raw_len >= 1 && line_slice.byte(raw_len - 1) == b'\r' {
        (Some(LineEnding::Cr), 1)
    } else {
        (None, 0)
    };
    let content_end = line_start + raw_len - ending_bytes;
    (line_start..content_end, ending)
}

fn floor_rope_char_boundary(rope: &Rope, byte_idx: usize) -> usize {
    let clamped = byte_idx.min(rope.len_bytes());
    let char_idx = rope.byte_to_char(clamped);
    rope.char_to_byte(char_idx)
}

fn project_logical_line(
    rope: &Rope,
    line_index: usize,
    horizontal_byte_offset: usize,
    horizontal_cap: usize,
) -> ViewportLine {
    let (content_byte_range, line_ending) = logical_line_content_range(rope, line_index);
    let content_len = content_byte_range.len();
    let raw_vis_start = content_byte_range
        .start
        .saturating_add(horizontal_byte_offset.min(content_len));
    let vis_start = floor_rope_char_boundary(rope, raw_vis_start);
    let raw_vis_end = vis_start
        .saturating_add(horizontal_cap)
        .min(content_byte_range.end);
    let mut vis_end = floor_rope_char_boundary(rope, raw_vis_end);
    // If a single multi-byte character starts at vis_start and exceeds horizontal_cap,
    // advance by one scalar so display_text still exposes valid UTF-8 progress.
    if vis_end == vis_start && vis_start < content_byte_range.end {
        let next_char = rope.byte_to_char(vis_start) + 1;
        vis_end = rope.char_to_byte(next_char).min(content_byte_range.end);
    }

    let start_char = rope.byte_to_char(vis_start);
    let end_char = rope.byte_to_char(vis_end);
    let display_text = rope.slice(start_char..end_char).to_string();

    ViewportLine {
        line_index,
        content_byte_range: content_byte_range.clone(),
        visible_byte_range: vis_start..vis_end,
        display_text,
        line_ending,
        truncated_left: vis_start > content_byte_range.start,
        truncated_right: vis_end < content_byte_range.end,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::document::Document;
    use crate::core::edit::{EditOrigin, EditTimestamp, EditTransaction};
    use crate::core::undo::UndoHistory;

    #[test]
    fn viewport_slice_bounds_visible_lines_and_accessibility_runs() {
        use std::fmt::Write as _;
        let mut text = String::new();
        for i in 0..2_000 {
            let _ = writeln!(text, "Line {i:04} sample prose");
        }
        let rope = Rope::from_str(&text);
        let spec = ViewportSpec {
            first_visible_line: 500,
            visible_lines: 30,
            overscan_lines: 5,
            horizontal_byte_offset: 0,
            horizontal_max_bytes: DEFAULT_HORIZONTAL_WINDOW_BYTES,
        };
        let slice = ViewportSlice::project(7, Revision::new(2), &rope, spec);

        assert!(slice.is_current_for(7, Revision::new(2)));
        assert!(!slice.is_current_for(8, Revision::new(2)));
        assert!(!slice.is_current_for(7, Revision::new(3)));
        assert_eq!(slice.total_lines(), 2_001);
        assert_eq!(slice.total_bytes(), text.len());
        assert_eq!(slice.line_range(), &(495..535));
        assert_eq!(slice.lines().len(), 40);
        assert_eq!(slice.lines()[0].display_text, "Line 0495 sample prose");
        assert_eq!(slice.lines()[0].line_ending, Some(LineEnding::Lf));
        assert!(!slice.lines()[0].truncated_left);
        assert!(!slice.lines()[0].truncated_right);

        // Bounded AccessKit runs match only the visible window (40 runs, not 2,001).
        let runs = slice.accessible_runs();
        assert_eq!(runs.len(), 40);
        assert_eq!(runs[0].line_index, 495);
        assert_eq!(
            &text[runs[0].source_byte_range.clone()],
            runs[0].text.as_str()
        );
    }

    #[test]
    fn long_single_line_slices_horizontally_on_utf8_boundaries() {
        let single_line = "αβγ世界".repeat(4_000);
        let rope = Rope::from_str(&single_line);
        let spec = ViewportSpec {
            first_visible_line: 0,
            visible_lines: 10,
            overscan_lines: 0,
            horizontal_byte_offset: 101,
            horizontal_max_bytes: 256,
        };
        let slice = ViewportSlice::project(1, Revision::INITIAL, &rope, spec);
        assert_eq!(slice.lines().len(), 1);
        let line = &slice.lines()[0];
        assert!(line.truncated_left);
        assert!(line.truncated_right);
        assert!(line.display_text.len() <= 256);
        assert_eq!(
            &single_line[line.visible_byte_range.clone()],
            line.display_text.as_str()
        );

        // A multi-byte character wider than horizontal_max_bytes still makes 1-scalar progress.
        let cjk_rope = Rope::from_str("世界");
        let narrow = ViewportSlice::project(
            1,
            Revision::INITIAL,
            &cjk_rope,
            ViewportSpec {
                first_visible_line: 0,
                visible_lines: 1,
                overscan_lines: 0,
                horizontal_byte_offset: 0,
                horizontal_max_bytes: 1,
            },
        );
        assert_eq!(narrow.lines()[0].display_text, "世");
        assert!(!narrow.lines()[0].truncated_left);
        assert!(narrow.lines()[0].truncated_right);
        assert_eq!(DEFAULT_HORIZONTAL_WINDOW_BYTES, 8_192);
        assert_eq!(MAX_HORIZONTAL_WINDOW_BYTES, 65_536);
    }

    #[test]
    fn coordinate_mapping_and_selection_match_reference_across_mixed_eols_and_unicode() {
        let source = "alpha\r\nβeta 世界\rgamma e\u{0301}\nfinal";
        let rope = Rope::from_str(source);

        // Every valid non-CRLF-split UTF-8 byte boundary round-trips through line/col mapping.
        for (byte_idx, _) in source.char_indices() {
            let splits_crlf = byte_idx > 0
                && source.as_bytes()[byte_idx - 1] == b'\r'
                && source.as_bytes()[byte_idx] == b'\n';
            let mapped = source_byte_to_line_col(&rope, byte_idx);
            if splits_crlf {
                assert_eq!(mapped, None, "must reject CRLF split at {byte_idx}");
                continue;
            }
            let (line, col) = mapped.expect("valid UTF-8 boundary must map");
            let back = line_col_to_source_byte(&rope, line, col).expect("round trip");
            let line_content_len = logical_line_content_range(&rope, line).0.len();
            if col <= line_content_len {
                assert_eq!(back, byte_idx, "mismatch at byte {byte_idx}");
            }
        }
        assert_eq!(source_byte_to_line_col(&rope, source.len()), Some((3, 5)));
        assert_eq!(source_byte_to_line_col(&rope, 7), Some((1, 0)));
        assert_eq!(source_byte_to_line_col(&rope, 10), Some((1, 3)));
        assert_eq!(source_byte_to_line_col(&rope, source.len() + 1), None);
        assert_eq!(line_col_to_source_byte(&rope, 99, 0), None);

        // Trailing CR at EOF must map cleanly without indexing past len_chars().
        let trailing_cr = Rope::from_str("end\r");
        assert_eq!(source_byte_to_line_col(&trailing_cr, 4), Some((1, 0)));

        // Odd-length CRLF line ("abc\r\n", raw_len=5) distinguishes raw_len - 2 from raw_len / 2.
        let crlf_rope = Rope::from_str("abc\r\n");
        let crlf_slice =
            ViewportSlice::project(1, Revision::INITIAL, &crlf_rope, ViewportSpec::default());
        assert_eq!(crlf_slice.lines()[0].display_text, "abc");
        assert_eq!(crlf_slice.lines()[0].line_ending, Some(LineEnding::CrLf));

        // Document-wide selection spanning multiple lines projects onto visible lines accurately.
        let slice = ViewportSlice::project(
            1,
            Revision::INITIAL,
            &rope,
            ViewportSpec {
                first_visible_line: 1,
                visible_lines: 2,
                overscan_lines: 0,
                horizontal_byte_offset: 0,
                horizontal_max_bytes: DEFAULT_HORIZONTAL_WINDOW_BYTES,
            },
        );
        assert_eq!(slice.lines()[0].line_ending, Some(LineEnding::Cr));
        assert_eq!(slice.lines()[1].line_ending, Some(LineEnding::Lf));
        let sel = Selection::new(2, source.len() - 2);
        let spans = slice.visible_selection_spans(sel);
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].line_index, 1);
        assert_eq!(
            &slice.lines()[0].display_text[spans[0].display_byte_range.clone()],
            "βeta 世界"
        );
        assert_eq!(spans[1].line_index, 2);
        assert_eq!(
            &slice.lines()[1].display_text[spans[1].display_byte_range.clone()],
            "gamma e\u{0301}"
        );
        assert_eq!(slice.visible_selection_spans(Selection::caret(0)), []);
        // Selection ending exactly at line 1's start must not include line 1.
        let line1_start = slice.lines()[0].visible_byte_range.start;
        assert_eq!(
            slice.visible_selection_spans(Selection::new(0, line1_start)),
            []
        );
        // Selection starting exactly at line 2's end must not include line 2.
        let line2_end = slice.lines()[1].visible_byte_range.end;
        assert_eq!(
            slice.visible_selection_spans(Selection::new(line2_end, source.len())),
            []
        );
    }

    #[test]
    fn viewport_slice_integrates_with_document_transactions_and_single_step_undo() {
        let initial = "line 0\nline 1\nline 2\nline 3\n";
        let mut doc = Document::from_bytes(initial.as_bytes()).expect("document");
        let mut history = UndoHistory::default();

        let target_byte = line_col_to_source_byte(doc.rope(), 2, 5).expect("line 2 col 5");
        let mut edited = doc.rope().to_string();
        edited.insert_str(target_byte, " edited");
        let tx = EditTransaction::between(
            doc.revision(),
            &doc.rope().to_string(),
            &edited,
            Selection::caret(target_byte),
            Selection::caret(target_byte + 7),
            EditOrigin::TextInput,
            EditTimestamp::default(),
        )
        .expect("tx")
        .expect("non-empty tx");
        let applied = doc.apply_transaction(&tx).expect("apply");
        history.record(applied);

        let slice = ViewportSlice::project(1, doc.revision(), doc.rope(), ViewportSpec::default());
        assert_eq!(slice.lines()[2].display_text, "line  edited2");

        let _ = history.undo(&mut doc).expect("undo").expect("undone");
        let restored =
            ViewportSlice::project(1, doc.revision(), doc.rope(), ViewportSpec::default());
        assert_eq!(restored.lines()[2].display_text, "line 2");
    }

    #[test]
    fn unicode_line_separators_and_form_feeds_do_not_split_logical_lines() {
        for sample in ["a\u{2028}b", "a\u{2029}b", "a\x0Cb", "a\x0Bb", "a\u{0085}b"] {
            let rope = Rope::from_str(sample);
            assert_eq!(
                logical_line_count(&rope),
                1,
                "{sample:?} must remain one logical line"
            );
            let slice =
                ViewportSlice::project(1, Revision::INITIAL, &rope, ViewportSpec::default());
            assert_eq!(slice.lines().len(), 1);
            assert_eq!(slice.lines()[0].display_text, sample);
            for offset in 0..=sample.len() {
                if !sample.is_char_boundary(offset) {
                    continue;
                }
                let (line, col) = source_byte_to_line_col(&rope, offset).expect("round trip");
                assert_eq!(line, 0);
                assert_eq!(line_col_to_source_byte(&rope, line, col), Some(offset));
            }
        }
    }
}
