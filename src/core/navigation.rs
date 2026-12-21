//! Allocation-free logical-line and UAX #29 UTF-8 caret navigation.
//!
//! Character and word movement use validated UTF-8 byte offsets. Word
//! boundaries follow Unicode Standard Annex #29 (`unicode-segmentation`),
//! matching [`crate::core::word_count`] across GUI and terminal editors without
//! altering NFC or NFD source bytes. Line endings are never split, and every
//! returned offset is a char boundary. Grapheme-cluster visual movement belongs
//! to the editor adapter (M5) and is intentionally out of scope here.

use std::ops::Range;

use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;

use super::word_count::{
    is_uax29_sync_boundary, leftmost_uax29_sync_boundary, rightmost_uax29_sync_boundary,
};

/// Fast probe size on each side of the caret before falling back to chunked
/// synchronization scanning on ropes.
const ROPE_WORD_PROBE_BYTES: usize = 256;

/// Chunk step when scanning a rope for a UAX #29 synchronization boundary.
const ROPE_WORD_SCAN_BLOCK_BYTES: usize = 4_096;

/// Maximum uncompressed rope window materialized for word navigation before
/// collapsing interior pure-ASCII letter/digit runs.
const ROPE_WORD_COMPRESS_THRESHOLD_BYTES: usize = 4_096;

/// Minimum contiguous ASCII letter or digit run collapsed to two representative
/// bytes inside [`ROPE_WORD_COMPRESS_THRESHOLD_BYTES`] fallback paths.
const ASCII_RUN_COLLAPSE_MIN_BYTES: usize = 8;

/// Direction of a pure caret move.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum MoveDirection {
    /// Toward the start of the source.
    Backward,
    /// Toward the end of the source.
    Forward,
}

/// Granularity of a pure caret move at UTF-8 byte offsets.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum MoveUnit {
    /// One Unicode scalar value.
    Character,
    /// One UAX #29 word or non-whitespace token.
    Word,
    /// Start of the current logical line, or the previous line when already there.
    ///
    /// Used for repeated Up/Down-style line steps, not the Home key.
    Line,
    /// Start of the containing logical line (Home). Stays put when already there.
    LineHome,
    /// End of the containing logical line content, before any terminator (End).
    LineEnd,
    /// Document start or end.
    Document,
}

/// A rejected one-based logical line request.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub enum LineNavigationError {
    /// Line numbers are one-based.
    #[error("line numbers begin at 1")]
    Zero,
    /// The requested line is beyond the document.
    #[error("line {requested} is outside this {maximum}-line document")]
    OutOfRange {
        /// The requested one-based line number.
        requested: usize,
        /// The document's exact logical line count.
        maximum: usize,
    },
}

/// Moves a UTF-8 byte caret by one pure navigation unit.
///
/// Offsets that are not character boundaries are snapped to the previous valid
/// boundary before the move. Empty documents always return `0`.
#[must_use]
pub fn move_caret(source: &str, offset: usize, direction: MoveDirection, unit: MoveUnit) -> usize {
    let offset = snap_to_char_boundary(source, offset);
    match unit {
        MoveUnit::Character => move_by_character(source, offset, direction),
        MoveUnit::Word => move_by_word(source, offset, direction),
        MoveUnit::Line => move_by_line(source, offset, direction),
        MoveUnit::LineHome => line_home_offset(source, offset),
        MoveUnit::LineEnd => line_end_offset(source, offset),
        MoveUnit::Document => match direction {
            MoveDirection::Backward => 0,
            MoveDirection::Forward => source.len(),
        },
    }
}

/// Returns the start of the logical line that contains `offset` (Home).
#[must_use]
pub fn line_home_offset(source: &str, offset: usize) -> usize {
    let offset = snap_to_char_boundary(source, offset);
    let line = logical_line_at(source, offset);
    line_start_offset(source, line).unwrap_or(0)
}

/// Returns the end of the logical line content that contains `offset` (End).
///
/// The caret sits just before the line terminator, or at the document end on
/// the final line when no terminator follows.
#[must_use]
pub fn line_end_offset(source: &str, offset: usize) -> usize {
    let offset = snap_to_char_boundary(source, offset);
    let line = logical_line_at(source, offset);
    match line_start_offset(source, line + 1) {
        Ok(next_start) => content_end_before_line_start(source, next_start),
        Err(LineNavigationError::OutOfRange { .. } | LineNavigationError::Zero) => source.len(),
    }
}

fn content_end_before_line_start(source: &str, next_line_start: usize) -> usize {
    if next_line_start == 0 {
        return 0;
    }
    let bytes = source.as_bytes();
    // Prefer CRLF as a single terminator, then bare CR or LF.
    match bytes.get(next_line_start - 1) {
        Some(b'\n') if next_line_start >= 2 && bytes.get(next_line_start - 2) == Some(&b'\r') => {
            next_line_start - 2
        }
        Some(b'\n' | b'\r') => next_line_start - 1,
        _ => next_line_start,
    }
}

/// Extends a directional selection by moving only the active caret.
#[must_use]
pub fn extend_selection(
    source: &str,
    selection: super::edit::Selection,
    direction: MoveDirection,
    unit: MoveUnit,
) -> super::edit::Selection {
    let active = move_caret(source, selection.active(), direction, unit);
    super::edit::Selection::new(selection.anchor(), active)
}

fn snap_to_char_boundary(source: &str, mut offset: usize) -> usize {
    if offset >= source.len() {
        return source.len();
    }
    if !source.is_char_boundary(offset) {
        // Walk backward at most the maximum UTF-8 scalar width.
        let mut snapped = 0_usize;
        for distance in 1..=3 {
            let candidate = offset.saturating_sub(distance);
            if source.is_char_boundary(candidate) {
                snapped = candidate;
                break;
            }
        }
        offset = snapped;
    }
    // Never leave the caret between CR and LF of a CRLF pair.
    if is_lf_of_crlf(source.as_bytes(), offset) {
        return offset.saturating_sub(1);
    }
    offset
}

/// True when `offset` points at the LF of a CRLF pair.
fn is_lf_of_crlf(bytes: &[u8], offset: usize) -> bool {
    let Some(start) = offset.checked_sub(1) else {
        return false;
    };
    matches!(bytes.get(start..=offset), Some([b'\r', b'\n']))
}

/// True when `offset` is the start of a CRLF pair.
fn is_crlf_start(bytes: &[u8], offset: usize) -> bool {
    matches!(
        bytes.get(offset..offset.saturating_add(2)),
        Some([b'\r', b'\n'])
    )
}

/// True when `offset` is immediately after a CRLF pair.
fn is_after_crlf(bytes: &[u8], offset: usize) -> bool {
    offset >= 2 && matches!(bytes.get(offset - 2..offset), Some([b'\r', b'\n']))
}

fn move_by_character(source: &str, offset: usize, direction: MoveDirection) -> usize {
    let bytes = source.as_bytes();
    match direction {
        MoveDirection::Backward => {
            if offset == 0 {
                return 0;
            }
            // Treat CRLF as one character step.
            if is_after_crlf(bytes, offset) {
                // Exactly two bytes: CR then LF. Using saturating_sub keeps the
                // path free of under/overflow while remaining non-equivalent to
                // division or other arithmetic rewrites under mutation.
                debug_assert!(offset >= 2);
                return offset - 2;
            }
            source[..offset]
                .char_indices()
                .next_back()
                .map_or(0, |(index, _)| index)
        }
        MoveDirection::Forward => {
            if offset >= source.len() {
                return source.len();
            }
            if is_crlf_start(bytes, offset) {
                return offset + 2;
            }
            source[offset..]
                .chars()
                .next()
                .map_or(source.len(), |ch| offset + ch.len_utf8())
        }
    }
}

fn move_forward_in_window(window: &str, rel_offset: usize) -> usize {
    for (seg_start, seg) in window.split_word_bound_indices() {
        let seg_end = seg_start + seg.len();
        if rel_offset < seg_end {
            return seg_end;
        }
    }
    window.len()
}

fn move_backward_in_window(window: &str, rel_cursor: usize) -> usize {
    for (seg_start, _) in window.split_word_bound_indices().rev() {
        if seg_start < rel_cursor {
            return seg_start;
        }
    }
    0
}

fn find_left_sync_boundary_str(source: &str, pos: usize, allow_equal: bool) -> usize {
    if allow_equal && is_uax29_sync_boundary(&source[..pos], &source[pos..]) {
        return pos;
    }
    rightmost_uax29_sync_boundary(&source[..pos]).unwrap_or(0)
}

fn find_right_sync_boundary_str(source: &str, pos: usize) -> usize {
    leftmost_uax29_sync_boundary(&source[pos..]).map_or(source.len(), |rel| pos + rel)
}

fn move_by_word(source: &str, offset: usize, direction: MoveDirection) -> usize {
    match direction {
        MoveDirection::Forward => {
            let Some(first) = source.get(offset..).and_then(|rest| rest.chars().next()) else {
                return source.len();
            };
            // Skip pure whitespace so Ctrl+Right lands on the next token start.
            if first.is_whitespace() {
                for (rel, ch) in source[offset..].char_indices() {
                    if !ch.is_whitespace() {
                        return offset + rel;
                    }
                }
                return source.len();
            }
            let win_start = find_left_sync_boundary_str(source, offset, true);
            let win_end = find_right_sync_boundary_str(source, offset);
            win_start + move_forward_in_window(&source[win_start..win_end], offset - win_start)
        }
        MoveDirection::Backward => {
            if offset == 0 {
                return 0;
            }
            // Skip trailing whitespace so Ctrl+Left lands on the prior token start.
            let mut cursor = offset;
            for (idx, ch) in source[..offset].char_indices().rev() {
                if !ch.is_whitespace() {
                    break;
                }
                cursor = idx;
            }
            if cursor == 0 {
                return 0;
            }
            let win_start = find_left_sync_boundary_str(source, cursor, false);
            let win_end = find_right_sync_boundary_str(source, cursor);
            win_start + move_backward_in_window(&source[win_start..win_end], cursor - win_start)
        }
    }
}

fn floor_rope_char_byte(rope: &Rope, byte_idx: usize) -> usize {
    let clamped = byte_idx.min(rope.len_bytes());
    let char_idx = rope.byte_to_char(clamped);
    rope.char_to_byte(char_idx)
}

fn ceil_rope_char_byte(rope: &Rope, byte_idx: usize) -> usize {
    let clamped = byte_idx.min(rope.len_bytes());
    let char_idx = rope.byte_to_char(clamped);
    let floor_byte = rope.char_to_byte(char_idx);
    if floor_byte == clamped {
        floor_byte
    } else {
        rope.char_to_byte(char_idx + 1)
    }
}

fn find_rope_sync_left(rope: &Rope, cursor: usize) -> usize {
    let mut end = cursor;
    for _ in 0..=cursor {
        if end == 0 {
            break;
        }
        let block_start =
            floor_rope_char_byte(rope, end.saturating_sub(ROPE_WORD_SCAN_BLOCK_BYTES));
        let probe = rope.byte_slice(block_start..end).to_string();
        for (rel, _) in probe.char_indices().rev() {
            if is_uax29_sync_boundary(&probe[..rel], &probe[rel..]) {
                return block_start + rel;
            }
        }
        if block_start == 0 {
            break;
        }
        // Step back to 1 scalar past `block_start` so `block_start` is interior
        // on the next iteration and gets checked with its own left neighbor.
        let next_end = ceil_rope_char_byte(rope, block_start + 1);
        if next_end >= end {
            break;
        }
        end = next_end;
    }
    0
}

fn find_rope_sync_right(rope: &Rope, cursor: usize) -> usize {
    let len = rope.len_bytes();
    let mut start = cursor;
    for _ in 0..=len {
        if start >= len {
            break;
        }
        let block_end = ceil_rope_char_byte(
            rope,
            start.saturating_add(ROPE_WORD_SCAN_BLOCK_BYTES).min(len),
        );
        let probe = rope.byte_slice(start..block_end).to_string();
        for (rel, _) in probe.char_indices() {
            if is_uax29_sync_boundary(&probe[..rel], &probe[rel..]) {
                return start + rel;
            }
        }
        if block_end == len {
            break;
        }
        let next_start = floor_rope_char_byte(rope, block_end.saturating_sub(1));
        if next_start <= start {
            break;
        }
        start = next_start;
    }
    len
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AsciiRunKind {
    Alpha,
    Digit,
}

impl AsciiRunKind {
    const fn of_byte(byte: u8) -> Option<Self> {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' => Some(Self::Alpha),
            b'0'..=b'9' => Some(Self::Digit),
            _ => None,
        }
    }

    const fn pair(self) -> &'static str {
        match self {
            Self::Alpha => "aa",
            Self::Digit => "00",
        }
    }
}

struct CollapsedSegment {
    comp_start: usize,
    comp_end: usize,
    rope_start: usize,
    rope_end: usize,
    collapsed: bool,
}

enum PendingAsciiRun {
    Short {
        kind: AsciiRunKind,
        rope_start: usize,
        preview: String,
    },
    Collapsed {
        kind: AsciiRunKind,
        rope_start: usize,
        rope_end: usize,
    },
}

impl PendingAsciiRun {
    fn from_run(kind: AsciiRunKind, rope_start: usize, seg_str: &str) -> Self {
        if seg_str.len() < ASCII_RUN_COLLAPSE_MIN_BYTES {
            Self::Short {
                kind,
                rope_start,
                preview: seg_str.to_owned(),
            }
        } else {
            Self::Collapsed {
                kind,
                rope_start,
                rope_end: rope_start + seg_str.len(),
            }
        }
    }

    fn flush(self, out: &mut String, segs: &mut Vec<CollapsedSegment>) {
        let comp_start = out.len();
        match self {
            Self::Short {
                rope_start,
                preview,
                ..
            } => {
                let rope_end = rope_start + preview.len();
                out.push_str(&preview);
                segs.push(CollapsedSegment {
                    comp_start,
                    comp_end: out.len(),
                    rope_start,
                    rope_end,
                    collapsed: false,
                });
            }
            Self::Collapsed {
                kind,
                rope_start,
                rope_end,
            } => {
                out.push_str(kind.pair());
                segs.push(CollapsedSegment {
                    comp_start,
                    comp_end: out.len(),
                    rope_start,
                    rope_end,
                    collapsed: true,
                });
            }
        }
    }
}

fn push_collapsed_rope_range(
    rope: &Rope,
    range: Range<usize>,
    out: &mut String,
    segs: &mut Vec<CollapsedSegment>,
) {
    if range.start >= range.end {
        return;
    }
    let start_char = rope.byte_to_char(range.start);
    let end_char = rope.byte_to_char(range.end);
    let mut rope_pos = range.start;
    let mut pending: Option<PendingAsciiRun> = None;

    for chunk in rope.slice(start_char..end_char).chunks() {
        let mut rest = chunk;
        for _ in 0..chunk.len() {
            if rest.is_empty() {
                break;
            }
            let bytes = rest.as_bytes();
            if let Some(kind) = AsciiRunKind::of_byte(bytes[0]) {
                let count = 1 + bytes[1..]
                    .iter()
                    .position(|&b| AsciiRunKind::of_byte(b) != Some(kind))
                    .unwrap_or(bytes.len() - 1);
                let (seg_str, tail) = rest.split_at(count);
                rest = tail;
                match pending.take() {
                    Some(PendingAsciiRun::Short {
                        kind: cur_kind,
                        rope_start,
                        mut preview,
                    }) if cur_kind == kind => {
                        if preview.len() + count < ASCII_RUN_COLLAPSE_MIN_BYTES {
                            preview.push_str(seg_str);
                            pending = Some(PendingAsciiRun::Short {
                                kind: cur_kind,
                                rope_start,
                                preview,
                            });
                        } else {
                            pending = Some(PendingAsciiRun::Collapsed {
                                kind: cur_kind,
                                rope_start,
                                rope_end: rope_start + preview.len() + count,
                            });
                        }
                    }
                    Some(PendingAsciiRun::Collapsed {
                        kind: cur_kind,
                        rope_start,
                        rope_end,
                    }) if cur_kind == kind => {
                        pending = Some(PendingAsciiRun::Collapsed {
                            kind: cur_kind,
                            rope_start,
                            rope_end: rope_end + count,
                        });
                    }
                    previous => {
                        if let Some(old) = previous {
                            old.flush(out, segs);
                        }
                        pending = Some(PendingAsciiRun::from_run(kind, rope_pos, seg_str));
                    }
                }
                rope_pos += count;
            } else {
                if let Some(old) = pending.take() {
                    old.flush(out, segs);
                }
                let span = 1 + bytes[1..]
                    .iter()
                    .position(|&b| AsciiRunKind::of_byte(b).is_some())
                    .unwrap_or(bytes.len() - 1);
                let (seg_str, tail) = rest.split_at(span);
                rest = tail;
                let comp_start = out.len();
                out.push_str(seg_str);
                segs.push(CollapsedSegment {
                    comp_start,
                    comp_end: out.len(),
                    rope_start: rope_pos,
                    rope_end: rope_pos + span,
                    collapsed: false,
                });
                rope_pos += span;
            }
        }
    }
    if let Some(old) = pending.take() {
        old.flush(out, segs);
    }
}

fn map_compressed_offset(segs: &[CollapsedSegment], comp_offset: usize, win_end: usize) -> usize {
    for seg in segs {
        if comp_offset == seg.comp_start {
            return seg.rope_start;
        }
        if comp_offset == seg.comp_end {
            return seg.rope_end;
        }
        if !seg.collapsed && (seg.comp_start..seg.comp_end).contains(&comp_offset) {
            return seg.rope_start + (comp_offset - seg.comp_start);
        }
    }
    win_end
}

fn move_word_in_collapsed_rope_window(
    rope: &Rope,
    win_start: usize,
    cursor: usize,
    win_end: usize,
    direction: MoveDirection,
) -> usize {
    let mut compressed = String::new();
    let mut segs = Vec::new();
    push_collapsed_rope_range(rope, win_start..cursor, &mut compressed, &mut segs);
    let comp_cursor = compressed.len();
    push_collapsed_rope_range(rope, cursor..win_end, &mut compressed, &mut segs);
    let comp_target = match direction {
        MoveDirection::Forward => move_forward_in_window(&compressed, comp_cursor),
        MoveDirection::Backward => move_backward_in_window(&compressed, comp_cursor),
    };
    map_compressed_offset(&segs, comp_target, win_end)
}

fn rope_word_probe_bounds(
    rope: &Rope,
    cursor: usize,
    direction: MoveDirection,
) -> (usize, String, Option<usize>, Option<usize>) {
    let len = rope.len_bytes();
    let probe_start = floor_rope_char_byte(rope, cursor.saturating_sub(ROPE_WORD_PROBE_BYTES));
    let probe_end =
        ceil_rope_char_byte(rope, cursor.saturating_add(ROPE_WORD_PROBE_BYTES).min(len));
    let probe = rope
        .slice(rope.byte_to_char(probe_start)..rope.byte_to_char(probe_end))
        .to_string();
    let rel_cursor = cursor - probe_start;

    let left_in_probe = match direction {
        MoveDirection::Forward
            if is_uax29_sync_boundary(&probe[..rel_cursor], &probe[rel_cursor..]) =>
        {
            Some(cursor)
        }
        _ => rightmost_uax29_sync_boundary(&probe[..rel_cursor])
            .map(|rel| probe_start + rel)
            .or_else(|| (probe_start == 0).then_some(0)),
    };
    let right_in_probe = leftmost_uax29_sync_boundary(&probe[rel_cursor..])
        .map(|rel| cursor + rel)
        .or_else(|| (probe_end == len).then_some(len));
    (probe_start, probe, left_in_probe, right_in_probe)
}

const fn should_compress_rope_word_window(win_start: usize, win_end: usize) -> bool {
    win_end - win_start > ROPE_WORD_COMPRESS_THRESHOLD_BYTES
}

/// Moves a UTF-8 byte caret by one UAX #29 word step directly on a `ropey::Rope`
/// without copying the whole document.
///
/// Matches [`move_caret`] with [`MoveUnit::Word`] byte for byte across all
/// Unicode scripts, normalization forms, CRLF boundaries, and rope splits.
#[must_use]
pub fn move_caret_rope_word(rope: &Rope, offset: usize, direction: MoveDirection) -> usize {
    let len = rope.len_bytes();
    let snapped = floor_rope_char_byte(rope, offset);
    let cursor = match direction {
        MoveDirection::Forward => {
            if snapped >= len {
                return len;
            }
            let start_char = rope.byte_to_char(snapped);
            let mut chars = rope.chars_at(start_char);
            let Some(first) = chars.next() else {
                return len;
            };
            if first.is_whitespace() {
                let mut pos = snapped + first.len_utf8();
                for ch in chars {
                    if !ch.is_whitespace() {
                        return pos;
                    }
                    pos += ch.len_utf8();
                }
                return len;
            }
            snapped
        }
        MoveDirection::Backward => {
            if snapped == 0 {
                return 0;
            }
            let mut chars = rope.chars_at(rope.byte_to_char(snapped)).reversed();
            let mut pos = snapped;
            for ch in chars.by_ref() {
                if !ch.is_whitespace() {
                    break;
                }
                pos -= ch.len_utf8();
            }
            if pos == 0 {
                return 0;
            }
            pos
        }
    };

    let (probe_start, probe, left_in_probe, right_in_probe) =
        rope_word_probe_bounds(rope, cursor, direction);
    if let (Some(win_start), Some(win_end)) = (left_in_probe, right_in_probe) {
        let local = &probe[(win_start - probe_start)..(win_end - probe_start)];
        let rel = cursor - win_start;
        return win_start
            + match direction {
                MoveDirection::Forward => move_forward_in_window(local, rel),
                MoveDirection::Backward => move_backward_in_window(local, rel),
            };
    }

    let win_start = left_in_probe.unwrap_or_else(|| find_rope_sync_left(rope, cursor));
    let win_end = right_in_probe.unwrap_or_else(|| find_rope_sync_right(rope, cursor));
    if should_compress_rope_word_window(win_start, win_end) {
        return move_word_in_collapsed_rope_window(rope, win_start, cursor, win_end, direction);
    }
    let start_c = rope.byte_to_char(win_start);
    let end_c = rope.byte_to_char(win_end);
    let window = rope.slice(start_c..end_c).to_string();
    let rel = cursor - win_start;
    win_start
        + match direction {
            MoveDirection::Forward => move_forward_in_window(&window, rel),
            MoveDirection::Backward => move_backward_in_window(&window, rel),
        }
}

fn move_by_line(source: &str, offset: usize, direction: MoveDirection) -> usize {
    match direction {
        MoveDirection::Backward => {
            if offset == 0 {
                return 0;
            }
            let line = logical_line_at(source, offset);
            let line_start = line_start_offset(source, line).unwrap_or(0);
            if offset == line_start {
                if line == 1 {
                    return 0;
                }
                line_start_offset(source, line - 1).unwrap_or(0)
            } else {
                line_start
            }
        }
        MoveDirection::Forward => {
            let line = logical_line_at(source, offset);
            match line_start_offset(source, line + 1) {
                Ok(next_start) => next_start,
                Err(LineNavigationError::OutOfRange { .. } | LineNavigationError::Zero) => {
                    source.len()
                }
            }
        }
    }
}

/// One-based logical line of the caret at `offset`.
///
/// Counts terminators that end strictly before `offset`. A CRLF pair counts as
/// one terminator. The scan is a single forward pass over the prefix bytes so
/// it always terminates under mutation.
fn logical_line_at(source: &str, offset: usize) -> usize {
    let prefix = &source.as_bytes()[..offset.min(source.len())];
    let mut line = 1_usize;
    let mut pending_cr = false;
    for &byte in prefix {
        if pending_cr {
            pending_cr = false;
            if byte == b'\n' {
                // Second half of CRLF: already counted with the CR.
                continue;
            }
            // Bare CR was already counted; still process this byte.
        }
        match byte {
            b'\r' => {
                line += 1;
                pending_cr = true;
            }
            b'\n' => line += 1,
            _ => {}
        }
    }
    line
}

/// Returns the UTF-8 byte offset at the start of a one-based logical line.
///
/// LF, CRLF, CR, and mixed documents are handled without normalizing source
/// bytes. An empty document has one logical line, and a final terminator starts
/// a trailing empty line.
///
/// # Errors
///
/// Returns [`LineNavigationError::Zero`] for line zero or
/// [`LineNavigationError::OutOfRange`] when the requested line does not exist.
pub fn line_start_offset(source: &str, requested: usize) -> Result<usize, LineNavigationError> {
    if requested == 0 {
        return Err(LineNavigationError::Zero);
    }
    if requested == 1 {
        return Ok(0);
    }

    let mut bytes = source.bytes().enumerate().peekable();
    let mut current_line = 1_usize;
    while let Some((_, byte)) = bytes.next() {
        if byte == b'\r' && bytes.peek().is_some_and(|(_, next)| *next == b'\n') {
            bytes.next();
        } else if byte != b'\r' && byte != b'\n' {
            continue;
        }

        current_line += 1;
        if current_line == requested {
            return Ok(bytes.peek().map_or(source.len(), |(offset, _)| *offset));
        }
    }

    Err(LineNavigationError::OutOfRange {
        requested,
        maximum: current_line,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_single_line_documents_have_one_addressable_line() {
        assert_eq!(line_start_offset("", 1), Ok(0));
        assert_eq!(line_start_offset("hello", 1), Ok(0));
        assert_eq!(
            line_start_offset("hello", 2),
            Err(LineNavigationError::OutOfRange {
                requested: 2,
                maximum: 1,
            })
        );
    }

    #[test]
    fn mixed_line_endings_and_unicode_return_exact_utf8_boundaries() {
        let source = "é\r\ntwo\r三\nfour";

        assert_eq!(line_start_offset(source, 1), Ok(0));
        assert_eq!(line_start_offset(source, 2), Ok("é\r\n".len()));
        assert_eq!(line_start_offset(source, 3), Ok("é\r\ntwo\r".len()));
        assert_eq!(line_start_offset(source, 4), Ok("é\r\ntwo\r三\n".len()));
        assert!(source.is_char_boundary(line_start_offset(source, 4).unwrap()));
    }

    #[test]
    fn crlf_counts_as_one_terminator_and_trailing_empty_lines_are_addressable() {
        assert_eq!(line_start_offset("a\r\n", 2), Ok(3));
        assert_eq!(
            line_start_offset("a\r\n", 3),
            Err(LineNavigationError::OutOfRange {
                requested: 3,
                maximum: 2,
            })
        );
        assert_eq!(line_start_offset("\n\n", 3), Ok(2));
    }

    #[test]
    fn zero_is_rejected_without_scanning_the_document() {
        assert_eq!(
            line_start_offset("anything", 0),
            Err(LineNavigationError::Zero)
        );
    }

    #[test]
    fn character_moves_respect_utf8_scalar_boundaries() {
        let source = "aé你";
        assert_eq!(
            move_caret(source, 0, MoveDirection::Forward, MoveUnit::Character),
            1
        );
        assert_eq!(
            move_caret(source, 1, MoveDirection::Forward, MoveUnit::Character),
            "aé".len()
        );
        assert_eq!(
            move_caret(
                source,
                "aé".len(),
                MoveDirection::Forward,
                MoveUnit::Character
            ),
            source.len()
        );
        assert_eq!(
            move_caret(
                source,
                source.len(),
                MoveDirection::Backward,
                MoveUnit::Character
            ),
            "aé".len()
        );
        // Mid-scalar offset snaps to the previous boundary before the move.
        assert_eq!(
            move_caret(source, 2, MoveDirection::Backward, MoveUnit::Character),
            0
        );
        assert_eq!(
            move_caret(source, 2, MoveDirection::Forward, MoveUnit::Character),
            "aé".len()
        );
    }

    #[test]
    fn character_moves_never_split_crlf() {
        let source = "a\r\nb";
        // Forward from CR jumps past the full CRLF pair.
        assert_eq!(
            move_caret(source, 1, MoveDirection::Forward, MoveUnit::Character),
            3
        );
        // Backward from after CRLF jumps over the pair.
        assert_eq!(
            move_caret(source, 3, MoveDirection::Backward, MoveUnit::Character),
            1
        );
        // Mid-CRLF (LF index) snaps to CR before the move.
        assert_eq!(snap_to_char_boundary(source, 2), 1);
        assert!(is_lf_of_crlf(source.as_bytes(), 2));
        assert!(!is_lf_of_crlf(source.as_bytes(), 0));
        assert!(!is_lf_of_crlf(b"\n", 0));
        assert!(is_crlf_start(source.as_bytes(), 1));
        assert!(!is_crlf_start(source.as_bytes(), 0));
        assert!(!is_crlf_start(b"\r", 0));
        assert!(is_after_crlf(source.as_bytes(), 3));
        assert!(!is_after_crlf(source.as_bytes(), 2));
        assert!(!is_after_crlf(source.as_bytes(), 1));
        assert_eq!(
            move_caret(source, 2, MoveDirection::Forward, MoveUnit::Character),
            3
        );
        assert_eq!(
            move_caret(source, 2, MoveDirection::Backward, MoveUnit::Character),
            0
        );
        // Line backward from mid-CRLF must not move forward.
        assert_eq!(
            move_caret(source, 2, MoveDirection::Backward, MoveUnit::Line),
            0
        );
        // Lone CR / LF are ordinary character steps.
        assert_eq!(
            move_caret("a\rb", 1, MoveDirection::Forward, MoveUnit::Character),
            2
        );
        assert_eq!(
            move_caret("a\nb", 1, MoveDirection::Forward, MoveUnit::Character),
            2
        );
        assert_eq!(
            move_caret("a\rb", 2, MoveDirection::Backward, MoveUnit::Character),
            1
        );
        // Longer prefix so offset-2 is not accidentally equal to offset/2.
        assert_eq!(
            move_caret("hello\r\n", 7, MoveDirection::Backward, MoveUnit::Character),
            5
        );
        assert_eq!(
            move_caret(
                "hello\r\nx",
                7,
                MoveDirection::Backward,
                MoveUnit::Character
            ),
            5
        );
        assert!(!is_lf_of_crlf(b"\nonly", 0));
        assert!(!is_lf_of_crlf(b"\r\n", 0));
        assert!(is_lf_of_crlf(b"\r\n", 1));
    }

    #[test]
    fn word_moves_use_classic_token_classes() {
        let source = "hello,  world_1!";
        assert_eq!(
            move_caret(source, 0, MoveDirection::Forward, MoveUnit::Word),
            5
        );
        assert_eq!(
            move_caret(source, 5, MoveDirection::Forward, MoveUnit::Word),
            6
        );
        assert_eq!(
            move_caret(source, 6, MoveDirection::Forward, MoveUnit::Word),
            8
        );
        assert_eq!(
            move_caret(source, 8, MoveDirection::Forward, MoveUnit::Word),
            15
        );
        assert_eq!(
            move_caret(source, 15, MoveDirection::Forward, MoveUnit::Word),
            16
        );
        assert_eq!(
            move_caret(source, 16, MoveDirection::Backward, MoveUnit::Word),
            15
        );
        assert_eq!(
            move_caret(source, 15, MoveDirection::Backward, MoveUnit::Word),
            8
        );
        // Backward from start of "world_1" skips spaces and lands on ",".
        assert_eq!(
            move_caret(source, 8, MoveDirection::Backward, MoveUnit::Word),
            5
        );
        // One more step lands on "hello".
        assert_eq!(
            move_caret(source, 5, MoveDirection::Backward, MoveUnit::Word),
            0
        );
    }

    #[test]
    fn uax29_word_navigation_handles_contractions_cjk_emoji_and_nfc_nfd_invariance() {
        // Contractions, decimal numbers, and underscores stay whole words.
        let phrase = "don't foo_bar 32.3!";
        assert_eq!(
            move_caret(phrase, 0, MoveDirection::Forward, MoveUnit::Word),
            5
        );
        assert_eq!(
            move_caret(phrase, 5, MoveDirection::Forward, MoveUnit::Word),
            6
        );
        assert_eq!(
            move_caret(phrase, 6, MoveDirection::Forward, MoveUnit::Word),
            13
        );
        assert_eq!(
            move_caret(phrase, 14, MoveDirection::Forward, MoveUnit::Word),
            18
        );
        assert_eq!(
            move_caret(phrase, 4, MoveDirection::Backward, MoveUnit::Word),
            0
        );
        assert_eq!(
            move_caret(phrase, 13, MoveDirection::Backward, MoveUnit::Word),
            6
        );

        // CJK ideographs step individually; ZWJ emoji and Regional Indicator pairs stay whole.
        let mixed = "hello世界 🇺🇸 👨‍👩‍👧";
        assert_eq!(
            move_caret(mixed, 0, MoveDirection::Forward, MoveUnit::Word),
            5
        );
        assert_eq!(
            move_caret(mixed, 5, MoveDirection::Forward, MoveUnit::Word),
            8
        );
        assert_eq!(
            move_caret(mixed, 8, MoveDirection::Forward, MoveUnit::Word),
            11
        );
        let flag_start = mixed.find("🇺🇸").expect("flag");
        let family_start = mixed.find("👨").expect("family");
        assert_eq!(
            move_caret(mixed, flag_start, MoveDirection::Forward, MoveUnit::Word),
            flag_start + "🇺🇸".len()
        );
        assert_eq!(
            move_caret(mixed, mixed.len(), MoveDirection::Backward, MoveUnit::Word),
            family_start
        );
        assert_eq!(
            move_caret(mixed, family_start, MoveDirection::Backward, MoveUnit::Word),
            flag_start
        );

        // NFC and NFD keep identical logical stops while preserving original source bytes.
        let nfc = "café naïve";
        let nfd = "cafe\u{0301} nai\u{0308}ve";
        assert_eq!(
            &nfc[..move_caret(nfc, 0, MoveDirection::Forward, MoveUnit::Word)],
            "café"
        );
        assert_eq!(
            &nfd[..move_caret(nfd, 0, MoveDirection::Forward, MoveUnit::Word)],
            "cafe\u{0301}"
        );
        let nfd_second = move_caret(
            nfd,
            "cafe\u{0301}".len(),
            MoveDirection::Forward,
            MoveUnit::Word,
        );
        assert_eq!(&nfd[nfd_second..], "nai\u{0308}ve");
        assert_eq!(
            move_caret(nfd, nfd.len(), MoveDirection::Backward, MoveUnit::Word),
            nfd_second
        );
    }

    #[test]
    fn rope_word_navigation_matches_string_reference_including_collapsed_large_runs() {
        let samples = [
            "",
            "   ",
            "hello, world_1! don't 32.3 café cafe\u{0301} 世界 🇺🇸 👨‍👩‍👧\r\nnext\rthird\n",
            &format!("prefix.{}mid{}suffix", "a".repeat(5_000), "0".repeat(5_000)),
            &format!("foo, {} bar", "x".repeat(6_000)),
            &format!("alpha {} beta", "\u{0301}".repeat(5_000)),
        ];
        for sample in samples {
            let rope = Rope::from_str(sample);
            // Sample key positions + interior points across collapsed runs and char boundaries.
            let mut offsets: Vec<usize> = sample.char_indices().map(|(i, _)| i).collect();
            offsets.push(sample.len());
            let step = (offsets.len() / 64).max(1);
            for (idx, &offset) in offsets.iter().enumerate() {
                if sample.len() > 512
                    && idx % step != 0
                    && offset > 32
                    && offset + 32 < sample.len()
                {
                    continue;
                }
                for dir in [MoveDirection::Forward, MoveDirection::Backward] {
                    assert_eq!(
                        move_caret_rope_word(&rope, offset, dir),
                        move_caret(sample, offset, dir, MoveUnit::Word),
                        "rope vs str mismatch at offset {offset}, dir {dir:?}, len {}",
                        sample.len()
                    );
                }
            }
        }
        // Verify unaligned offset inside CRLF or multi-byte scalar snaps identically to move_caret.
        let crlf_rope = Rope::from_str("ab\r\ncd");
        assert_eq!(
            move_caret_rope_word(&crlf_rope, 3, MoveDirection::Backward),
            move_caret("ab\r\ncd", 3, MoveDirection::Backward, MoveUnit::Word)
        );
        let utf8_rope = Rope::from_str("a世b");
        assert_eq!(
            move_caret_rope_word(&utf8_rope, 2, MoveDirection::Forward),
            move_caret("a世b", 2, MoveDirection::Forward, MoveUnit::Word)
        );

        // Multi-block >4096-byte scans (covering find_rope_sync_left / find_rope_sync_right
        // multi-iteration steps, Alpha+Digit collapsed runs, and uncollapsed interior offsets).
        let huge_left = format!(
            "lead {}mid!{} tail",
            "\u{0301}".repeat(5_000),
            "x".repeat(5_000)
        );
        let huge_left_rope = Rope::from_str(&huge_left);
        let mid_bang = huge_left.find('!').expect("bang");
        let tail_start = huge_left.find("tail").expect("tail");
        for offset in [
            5,
            mid_bang - 1,
            mid_bang,
            mid_bang + 1,
            mid_bang + 2_500,
            tail_start,
            huge_left.len(),
        ] {
            for dir in [MoveDirection::Forward, MoveDirection::Backward] {
                assert_eq!(
                    move_caret_rope_word(&huge_left_rope, offset, dir),
                    move_caret(&huge_left, offset, dir, MoveUnit::Word),
                    "multi-block mismatch at offset {offset} dir {dir:?}"
                );
            }
        }
    }

    #[test]
    fn line_and_document_moves_honor_mixed_endings() {
        let source = "one\r\ntwo\nthree";
        assert_eq!(
            move_caret(source, 2, MoveDirection::Backward, MoveUnit::Line),
            0
        );
        assert_eq!(
            move_caret(source, 0, MoveDirection::Backward, MoveUnit::Line),
            0
        );
        assert_eq!(
            move_caret(source, 0, MoveDirection::Forward, MoveUnit::Line),
            5
        );
        assert_eq!(
            move_caret(source, 5, MoveDirection::Forward, MoveUnit::Line),
            9
        );
        assert_eq!(
            move_caret(source, 5, MoveDirection::Backward, MoveUnit::Document),
            0
        );
        assert_eq!(
            move_caret(source, 5, MoveDirection::Forward, MoveUnit::Document),
            source.len()
        );
    }

    #[test]
    fn line_home_and_end_respect_terminators() {
        let source = "one\r\ntwo\nthree";
        // "one" is bytes 0..3, CRLF at 3..5, "two" at 5..8, LF at 8, "three" at 9..
        assert_eq!(line_home_offset(source, 2), 0);
        assert_eq!(line_end_offset(source, 2), 3);
        assert_eq!(
            move_caret(source, 2, MoveDirection::Backward, MoveUnit::LineHome),
            0
        );
        assert_eq!(
            move_caret(source, 2, MoveDirection::Forward, MoveUnit::LineEnd),
            3
        );
        // Already at line start: Home stays.
        assert_eq!(line_home_offset(source, 0), 0);
        // Second line.
        assert_eq!(line_home_offset(source, 6), 5);
        assert_eq!(line_end_offset(source, 6), 8);
        // Final line without trailing terminator.
        assert_eq!(line_home_offset(source, 10), 9);
        assert_eq!(line_end_offset(source, 10), source.len());
        // CR-only terminator.
        assert_eq!(line_end_offset("a\rb", 1), 1);
        assert_eq!(line_home_offset("a\rb", 2), 2);
        assert_eq!(line_end_offset("a\rb", 2), 3);
        // Bare LF and document without terminator.
        assert_eq!(line_end_offset("a\nb", 1), 1);
        assert_eq!(line_end_offset("solo", 2), 4);
        assert_eq!(content_end_before_line_start("", 0), 0);
        assert_eq!(content_end_before_line_start("x", 0), 0);
        assert_eq!(content_end_before_line_start("a\r\nb", 3), 1);
        assert_eq!(content_end_before_line_start("a\nb", 2), 1);
    }

    #[test]
    fn extend_selection_keeps_anchor() {
        use super::super::edit::Selection;
        let source = "abcdef";
        let selection = Selection::new(1, 1);
        let extended = extend_selection(source, selection, MoveDirection::Forward, MoveUnit::Word);
        assert_eq!(extended.anchor(), 1);
        assert_eq!(extended.active(), 6);
    }

    #[test]
    fn snap_to_char_boundary_handles_exact_and_interior_offsets() {
        let source = "aé你"; // 1 + 2 + 3 bytes
        assert_eq!(snap_to_char_boundary(source, 0), 0);
        assert_eq!(snap_to_char_boundary(source, 1), 1);
        assert_eq!(snap_to_char_boundary(source, 2), 1); // mid é
        assert_eq!(snap_to_char_boundary(source, 3), 3); // start of 你
        assert_eq!(snap_to_char_boundary(source, 4), 3); // mid 你
        assert_eq!(snap_to_char_boundary(source, 5), 3); // mid 你
        assert_eq!(snap_to_char_boundary(source, source.len()), source.len());
        assert_eq!(
            snap_to_char_boundary(source, source.len() + 10),
            source.len()
        );
        assert_eq!(snap_to_char_boundary("", 0), 0);
        assert_eq!(snap_to_char_boundary("", 3), 0);
    }

    #[test]
    fn word_moves_skip_whitespace_and_land_on_token_starts() {
        let source = "ab  cd!";
        // Forward from start of spaces lands on "cd".
        assert_eq!(
            move_caret(source, 2, MoveDirection::Forward, MoveUnit::Word),
            4
        );
        // Forward from trailing punctuation.
        assert_eq!(
            move_caret(source, 6, MoveDirection::Forward, MoveUnit::Word),
            7
        );
        // Backward from spaces lands at start of "ab".
        assert_eq!(
            move_caret(source, 3, MoveDirection::Backward, MoveUnit::Word),
            0
        );
        // Backward from end of "cd" lands at start of "cd".
        assert_eq!(
            move_caret(source, 6, MoveDirection::Backward, MoveUnit::Word),
            4
        );
        // Backward from document end over punctuation.
        assert_eq!(
            move_caret(source, 7, MoveDirection::Backward, MoveUnit::Word),
            6
        );
        assert_eq!(
            move_caret(source, 0, MoveDirection::Backward, MoveUnit::Word),
            0
        );
        assert_eq!(
            move_caret(source, source.len(), MoveDirection::Forward, MoveUnit::Word),
            source.len()
        );
        // Trailing whitespace only: forward reaches end; backward reaches 0.
        assert_eq!(
            move_caret("  ", 0, MoveDirection::Forward, MoveUnit::Word),
            2
        );
        assert_eq!(
            move_caret("  ", 2, MoveDirection::Backward, MoveUnit::Word),
            0
        );
    }

    #[test]
    fn line_moves_from_start_middle_and_mixed_terminators() {
        let source = "a\r\nb\nc\rd";
        // Line starts: 0, 3 ("b"), 5 ("c"), 7 ("d")
        assert_eq!(line_start_offset(source, 1), Ok(0));
        assert_eq!(line_start_offset(source, 2), Ok(3));
        assert_eq!(line_start_offset(source, 3), Ok(5));
        assert_eq!(line_start_offset(source, 4), Ok(7));

        // Middle of line 1 -> line start.
        assert_eq!(
            move_caret(source, 1, MoveDirection::Backward, MoveUnit::Line),
            0
        );
        // Already at line 2 start -> previous line start.
        assert_eq!(
            move_caret(source, 3, MoveDirection::Backward, MoveUnit::Line),
            0
        );
        // Forward from line 1 middle -> line 2 start.
        assert_eq!(
            move_caret(source, 1, MoveDirection::Forward, MoveUnit::Line),
            3
        );
        // Forward from last line -> document end.
        assert_eq!(
            move_caret(source, 7, MoveDirection::Forward, MoveUnit::Line),
            source.len()
        );
        // Backward from first line start stays put.
        assert_eq!(
            move_caret(source, 0, MoveDirection::Backward, MoveUnit::Line),
            0
        );
        // CR-only boundary.
        assert_eq!(
            move_caret(source, 6, MoveDirection::Forward, MoveUnit::Line),
            7
        );
        assert_eq!(
            move_caret(source, 7, MoveDirection::Backward, MoveUnit::Line),
            5
        );
        // Empty and single-line documents.
        assert_eq!(move_caret("", 0, MoveDirection::Forward, MoveUnit::Line), 0);
        assert_eq!(
            move_caret("solo", 2, MoveDirection::Forward, MoveUnit::Line),
            4
        );
        assert_eq!(
            move_caret("solo", 2, MoveDirection::Backward, MoveUnit::Line),
            0
        );
    }

    #[test]
    fn logical_line_at_matches_line_start_table() {
        let source = "a\r\nb\nc\rd";
        // a \r \n b \n c \r d
        // 0 1  2  3 4  5 6  7
        assert_eq!(logical_line_at(source, 0), 1);
        assert_eq!(logical_line_at(source, 1), 1);
        // Mid-CRLF counts CR alone once CR is strictly before offset.
        assert_eq!(logical_line_at(source, 2), 2);
        assert_eq!(logical_line_at(source, 3), 2);
        assert_eq!(logical_line_at(source, 4), 2);
        assert_eq!(logical_line_at(source, 5), 3);
        assert_eq!(logical_line_at(source, 6), 3);
        assert_eq!(logical_line_at(source, 7), 4);
        assert_eq!(logical_line_at(source, source.len()), 4);
        assert_eq!(logical_line_at(source, source.len() + 5), 4);
        assert_eq!(logical_line_at("", 0), 1);
        assert_eq!(logical_line_at("\n\n", 0), 1);
        assert_eq!(logical_line_at("\n\n", 1), 2);
        assert_eq!(logical_line_at("\n\n", 2), 3);
        assert_eq!(logical_line_at("\r\n", 1), 2);
        // CRLF is one terminator: double-counting would yield 3.
        assert_eq!(logical_line_at("\r\n", 2), 2);
        assert_eq!(logical_line_at("\r\n\n", 3), 3);
        assert_eq!(logical_line_at("\r\rx", 3), 3);
        assert_eq!(logical_line_at("solo", 4), 1);
    }

    #[test]
    fn word_sync_probe_block_and_collapse_helpers_enforce_exact_boundaries() {
        assert_eq!(ROPE_WORD_PROBE_BYTES, 256);
        assert_eq!(ROPE_WORD_SCAN_BLOCK_BYTES, 4_096);
        assert_eq!(ROPE_WORD_COMPRESS_THRESHOLD_BYTES, 4_096);
        assert_eq!(ASCII_RUN_COLLAPSE_MIN_BYTES, 8);

        // String sync boundary helpers find exact interior sync offsets (not falling back to 0/len).
        assert_eq!(find_left_sync_boundary_str("alpha beta'gamma", 11, true), 6);
        assert_eq!(find_right_sync_boundary_str("alpha'beta gamma", 6), 11);

        // floor/ceil UTF-8 scalar boundary snapping across multi-byte characters and past-end bounds.
        let utf8 = Rope::from_str("aé你");
        assert_eq!(floor_rope_char_byte(&utf8, 2), 1);
        assert_eq!(floor_rope_char_byte(&utf8, 99), 6);
        assert_eq!(ceil_rope_char_byte(&utf8, 0), 0);
        assert_eq!(ceil_rope_char_byte(&utf8, 1), 1);
        assert_eq!(ceil_rope_char_byte(&utf8, 2), 3);
        assert_eq!(ceil_rope_char_byte(&utf8, 6), 6);
        assert_eq!(ceil_rope_char_byte(&utf8, 99), 6);

        // Multi-block find_rope_sync_left / find_rope_sync_right locate exact interior boundaries
        // across unbreakable `x + combining_marks` runs > ROPE_WORD_SCAN_BLOCK_BYTES (4096 B).
        let marks_2200 = "\u{0301}".repeat(2_200);
        let mid_space_block = format!("lead x{marks_2200} y{marks_2200} tail");
        let block_rope = Rope::from_str(&mid_space_block);
        let y_pos = mid_space_block.find(" y").expect("y boundary") + 1;
        let tail_pos = mid_space_block.find(" tail").expect("tail boundary") + 1;
        assert_eq!(find_rope_sync_left(&block_rope, tail_pos + 1), tail_pos);
        assert_eq!(find_rope_sync_left(&block_rope, tail_pos), y_pos);
        assert_eq!(find_rope_sync_right(&block_rope, 5), y_pos);
        assert_eq!(find_rope_sync_right(&block_rope, y_pos), tail_pos);
        assert_eq!(
            find_rope_sync_right(&block_rope, block_rope.len_bytes()),
            block_rope.len_bytes()
        );

        // Space right at byte 4096 exercises exact boundary step (`block_start == 4096`).
        let exact_4k = format!(
            "x{} yz{} end",
            "\u{0301}".repeat(2_047),
            "\u{0301}".repeat(2_047)
        );
        let exact_y = exact_4k.find(" y").expect("exact 4096 boundary") + 1;
        assert_eq!(exact_y, 4_096);
        assert_eq!(exact_y + 4_096, 8_192);
        let exact_rope = Rope::from_str(&exact_4k);
        assert_eq!(
            find_rope_sync_left(&exact_rope, exact_4k.len() - 4),
            exact_y
        );
        assert_eq!(find_rope_sync_left(&exact_rope, 8_192), exact_y);
        assert_eq!(find_rope_sync_right(&exact_rope, 0), exact_y);

        // Fast probe succeeds within 256 bytes and misses when >256 bytes away.
        let small = Rope::from_str("first second third");
        let (_, _, l_small, r_small) = rope_word_probe_bounds(&small, 7, MoveDirection::Forward);
        assert_eq!((l_small, r_small), (Some(6), Some(13)));

        let wide_word = format!("start {} end", "w".repeat(600));
        let wide_rope = Rope::from_str(&wide_word);
        let (_, _, l_wide, r_wide) =
            rope_word_probe_bounds(&wide_rope, 306, MoveDirection::Forward);
        assert_eq!((l_wide, r_wide), (None, None));
    }

    #[test]
    fn push_collapsed_rope_range_enforces_thresholds_chunks_and_mapping() {
        // Cross-chunk <8-byte ASCII run (`abcdef`) proves preview accumulation across ropey chunks.
        let mut chunk_str = "~".repeat(1_020);
        chunk_str.push_str("-abcdef");
        chunk_str.push('-');
        chunk_str.push_str(&"~".repeat(128));
        let chunk_rope = Rope::from_str(&chunk_str);
        assert!(chunk_rope.chunks().count() >= 2);
        let mut out_chunk = String::new();
        let mut segs_chunk = Vec::new();
        push_collapsed_rope_range(&chunk_rope, 1_018..1_032, &mut out_chunk, &mut segs_chunk);
        assert_eq!(out_chunk, "~~-abcdef-~~~~");

        // Exact collapse threshold 7 (kept literal) vs 8 (collapsed to 2 chars) + offset start (`-----abc`).
        let mut out_offset = String::new();
        let mut segs_offset = Vec::new();
        push_collapsed_rope_range(
            &Rope::from_str("-----abc"),
            0..8,
            &mut out_offset,
            &mut segs_offset,
        );
        assert_eq!(out_offset, "-----abc");
        assert!(!segs_offset[1].collapsed);

        let mut out_short = String::new();
        let mut segs_short = Vec::new();
        push_collapsed_rope_range(
            &Rope::from_str("abcdefg-12345678"),
            0..16,
            &mut out_short,
            &mut segs_short,
        );
        assert_eq!(out_short, "abcdefg-00");
        assert!(!segs_short[0].collapsed);
        assert!(segs_short[2].collapsed);
        assert_eq!(map_compressed_offset(&segs_short, 0, 16), 0);
        assert_eq!(map_compressed_offset(&segs_short, 3, 16), 3);
        assert_eq!(map_compressed_offset(&segs_short, 10, 16), 16);

        let exact_8 = Rope::from_str("abcdefgh");
        let mut out_8 = String::new();
        let mut segs_8 = Vec::new();
        push_collapsed_rope_range(&exact_8, 0..8, &mut out_8, &mut segs_8);
        assert_eq!(out_8, "aa");
        assert!(segs_8[0].collapsed);
        assert_eq!(map_compressed_offset(&segs_8, 2, 8), 8);
    }

    #[test]
    fn push_collapsed_rope_range_handles_distinct_collapsed_kinds_and_chunk_splits() {
        // Adjacent distinct ASCII run kinds (`Alpha` then `Digit`), both short and collapsed, stay separate.
        let mixed_kinds = Rope::from_str("aaaaaa000000");
        let mut out_mixed = String::new();
        let mut segs_mixed = Vec::new();
        push_collapsed_rope_range(&mixed_kinds, 0..12, &mut out_mixed, &mut segs_mixed);
        assert_eq!(out_mixed, "aaaaaa000000");
        assert_eq!(segs_mixed.len(), 2);
        assert!(!segs_mixed[0].collapsed && !segs_mixed[1].collapsed);

        let collapsed_mixed = Rope::from_str("aaaaaaaa000000");
        let mut out_collapsed_mixed = String::new();
        let mut segs_collapsed_mixed = Vec::new();
        push_collapsed_rope_range(
            &collapsed_mixed,
            0..14,
            &mut out_collapsed_mixed,
            &mut segs_collapsed_mixed,
        );
        assert_eq!(out_collapsed_mixed, "aa000000");
        assert_eq!(segs_collapsed_mixed.len(), 2);
        assert!(segs_collapsed_mixed[0].collapsed && !segs_collapsed_mixed[1].collapsed);

        // Straddle a rope chunk split at exact <8 (3 + 4 = 7), exact ==8 (3 + 5 = 8),
        // and Collapsed continuation (>8 in chunk 0 + continuation in chunk 1).
        let c0 = Rope::from_str(&"!".repeat(2_048))
            .chunks()
            .next()
            .expect("first chunk")
            .len();
        assert!((8..=2_038).contains(&c0), "unexpected first chunk len {c0}");
        let run_start = c0 - 3;
        let split_text = format!(
            "{}aaabbbbbccccc{}",
            "!".repeat(run_start),
            "!".repeat(2_048 - c0 - 10)
        );
        let split_rope = Rope::from_str(&split_text);
        let first_chunk = split_rope.chunks().next().expect("first chunk");
        assert!(
            first_chunk.ends_with("aaa"),
            "unexpected split: {first_chunk:?}"
        );

        let mut out_7 = String::new();
        let mut segs_7 = Vec::new();
        push_collapsed_rope_range(
            &split_rope,
            run_start..run_start + 7,
            &mut out_7,
            &mut segs_7,
        );
        assert_eq!(out_7, "aaabbbb");
        assert!(!segs_7[0].collapsed);
        assert_eq!(segs_7[0].rope_end, run_start + 7);

        let mut out_8 = String::new();
        let mut segs_8 = Vec::new();
        push_collapsed_rope_range(
            &split_rope,
            run_start..run_start + 8,
            &mut out_8,
            &mut segs_8,
        );
        assert_eq!(out_8, "aa");
        assert!(segs_8[0].collapsed);
        assert_eq!(segs_8[0].rope_end, run_start + 8);
        assert_eq!(
            map_compressed_offset(&segs_8, 2, run_start + 8),
            run_start + 8
        );

        let long_start = c0 - 8;
        let long_text = format!(
            "{}aaaaaaaabbbbb{}",
            "!".repeat(long_start),
            "!".repeat(2_048 - c0 - 5)
        );
        let long_rope = Rope::from_str(&long_text);
        let mut out_13 = String::new();
        let mut segs_13 = Vec::new();
        push_collapsed_rope_range(
            &long_rope,
            long_start..long_start + 13,
            &mut out_13,
            &mut segs_13,
        );
        assert_eq!(out_13, "aa");
        assert!(segs_13[0].collapsed);
        assert_eq!(segs_13[0].rope_end, long_start + 13);
    }

    #[test]
    fn rope_word_probe_window_bounds_cover_sync_fast_path_and_uncompressed_fallback() {
        assert!(!should_compress_rope_word_window(
            0,
            ROPE_WORD_COMPRESS_THRESHOLD_BYTES
        ));
        assert!(!should_compress_rope_word_window(3_000, 6_000));
        assert!(!should_compress_rope_word_window(
            4_000,
            4_000 + ROPE_WORD_COMPRESS_THRESHOLD_BYTES
        ));
        assert!(should_compress_rope_word_window(
            4_000,
            4_000 + ROPE_WORD_COMPRESS_THRESHOLD_BYTES + 1
        ));

        // Forward probe starting right after an isolated `\r` hits the direct sync boundary guard.
        let cr_probe = Rope::from_str(&format!("{}\rword", "x".repeat(400)));
        let (_, _, left_in_probe, _) =
            rope_word_probe_bounds(&cr_probe, 401, MoveDirection::Forward);
        assert_eq!(left_in_probe, Some(401));

        // Window > 2 * ROPE_WORD_PROBE_BYTES and <= ROPE_WORD_COMPRESS_THRESHOLD_BYTES with non-zero
        // `win_start > 0` and 8-byte flag pairs forces distinct targets for `-`, `+`, and `/` on `rel`.
        let ri_window_text = format!("alpha {}", "\u{1F1FA}".repeat(400));
        let ri_window = Rope::from_str(&ri_window_text);
        assert_eq!(
            move_caret_rope_word(&ri_window, 6 + 800, MoveDirection::Forward),
            6 + 808
        );
        assert_eq!(
            move_caret_rope_word(&ri_window, 6 + 804, MoveDirection::Backward),
            6 + 800
        );
    }
}
