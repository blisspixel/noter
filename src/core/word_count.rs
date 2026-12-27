//! Shared Unicode UAX #29 word counting and idle-deferred status tracking.
//!
//! Both the desktop window and the terminal editor count words with the same
//! normalization-invariant UAX #29 word boundaries (`unicode-segmentation`) so
//! their status bars and `Ctrl+Left` / `Ctrl+Right` word navigation agree on
//! every document, script, and selection:
//!
//! - Word boundaries follow Unicode Standard Annex #29 (`split_word_bounds`),
//!   and words are segments containing an alphabetic or numeric character
//!   (`unicode_words()`), preserving exact UTF-8 source bytes without rewriting
//!   NFC or NFD forms.
//! - Chunked rope scans and incremental edits synchronize strictly at proven
//!   UAX #29 reset boundaries (`is_uax29_sync_boundary`). If an adversarial
//!   edit spans more than [`crate::core::word_count::WORD_COUNT_INCREMENTAL_CONTEXT_MAX_BYTES`] without
//!   a safe boundary, incremental updates defer cleanly to the idle recount.
//! - Documents up to [`crate::core::word_count::WORD_COUNT_IMMEDIATE_MAX_BYTES`]
//!   update synchronously. Larger documents defer full scans until typing pauses
//!   for [`crate::core::word_count::WORD_COUNT_IDLE_DELAY`] so keystrokes stay
//!   off the scan path.

use std::ops::Range;
use std::time::{Duration, Instant};

use ropey::{Rope, RopeSlice};
use unicode_segmentation::UnicodeSegmentation;

use super::edit::{EditTransaction, Selection};
use super::revision::Revision;

/// Maximum byte length counted synchronously on the edit path.
pub const WORD_COUNT_IMMEDIATE_MAX_BYTES: usize = 64 * 1024;

/// Maximum context scanned on each side of an edit before falling back to an
/// idle deferred recount.
pub const WORD_COUNT_INCREMENTAL_CONTEXT_MAX_BYTES: usize = 16_384;

/// Small initial prefix/suffix probe before expanding to
/// [`WORD_COUNT_INCREMENTAL_CONTEXT_MAX_BYTES`].
const INCREMENTAL_FAST_PROBE_BYTES: usize = 256;

/// Minimum buffer size for probing a safe split. A single run can exceed it.
const ROPE_SCAN_FLUSH_THRESHOLD: usize = 8_192;

/// Idle interval before recounting documents or selections larger than
/// [`WORD_COUNT_IMMEDIATE_MAX_BYTES`].
pub const WORD_COUNT_IDLE_DELAY: Duration = Duration::from_millis(200);

/// Returns `true` when splitting between `left` (non-empty) and `right`
/// (non-empty) is a proven UAX #29 word-boundary synchronization point.
///
/// Both slices must be valid UTF-8 strings. At a sync boundary, all UAX #29
/// lookbehind/lookahead state resets (`WB3a`, `WB3b`, `WB3d`, `WB4`, `WB5..WB16`), so
/// counting or segmenting `left` and `right` independently matches
/// `format!("{left}{right}")` byte for byte.
pub(crate) fn is_uax29_sync_boundary(left: &str, right: &str) -> bool {
    let left_bytes = left.as_bytes();
    let right_bytes = right.as_bytes();
    let Some(&last_byte) = left_bytes.last() else {
        return false;
    };
    let Some(&first_byte) = right_bytes.first() else {
        return false;
    };

    // WB3a: LF and Unicode Newlines break unconditionally after themselves,
    // including before Extend/Format/ZWJ (WB4 does not attach to Newline/CR/LF).
    if is_unconditional_break_suffix(left_bytes) {
        return true;
    }

    // WB3a for CR only when not paired with a following LF (WB3: CR x LF).
    if last_byte == b'\r' {
        return first_byte != b'\n';
    }

    // WB3d/WB4: ASCII space (' ', WSegSpace) breaks before any character that
    // is neither WSegSpace nor Extend/Format/ZWJ.
    if last_byte == b' ' {
        if matches!(first_byte, 0x21..=0x7E) {
            return true;
        }
        if let Some(next_ch) = right.chars().next() {
            return space_breaks_before(next_ch);
        }
    }

    false
}

/// Checks via `unicode-segmentation` whether ASCII `' '` breaks before `next_ch`.
fn space_breaks_before(next_ch: char) -> bool {
    let mut buf = [b' ', 0, 0, 0, 0];
    let len = 1 + next_ch.encode_utf8(&mut buf[1..]).len();
    let Ok(pair) = std::str::from_utf8(&buf[..len]) else {
        return false;
    };
    pair.split_word_bounds().count() == 2
}

/// Returns the rightmost interior byte offset (`0 < pos < text.len()`) that is
/// a safe UAX #29 synchronization boundary, if any exists.
pub(crate) fn rightmost_uax29_sync_boundary(text: &str) -> Option<usize> {
    rightmost_sync_from(text, 0)
}

// Include the seam itself and keep both sides available for CRLF, Unicode
// newline suffixes and the scalar following a space.
fn rightmost_sync_from(text: &str, start: usize) -> Option<usize> {
    for (offset, _) in text[start..].char_indices().rev() {
        let pos = start + offset;
        if is_uax29_sync_boundary(&text[..pos], &text[pos..]) {
            return Some(pos);
        }
    }
    None
}

/// Returns the leftmost interior byte offset (`0 < pos < text.len()`) that is
/// a safe UAX #29 synchronization boundary, if any exists.
pub(crate) fn leftmost_uax29_sync_boundary(text: &str) -> Option<usize> {
    for (pos, _) in text.char_indices() {
        if is_uax29_sync_boundary(&text[..pos], &text[pos..]) {
            return Some(pos);
        }
    }
    None
}

/// Counts words in a string slice using UAX #29 word boundaries.
#[must_use]
pub fn count_words_str(text: &str) -> usize {
    text.unicode_words().count()
}

/// Counts words in a rope, buffering up to the next safe segmentation point.
/// With no such point the buffer can grow to the size of the slice.
#[must_use]
pub fn count_words_rope(rope: &Rope) -> usize {
    count_words_rope_slice(rope.slice(..))
}

fn count_words_rope_slice(slice: RopeSlice<'_>) -> usize {
    count_words_rope_slice_measured(slice).0
}

fn count_words_rope_slice_measured(slice: RopeSlice<'_>) -> (usize, usize) {
    count_word_chunks(slice.chunks(), rightmost_sync_from)
}

fn count_word_chunks<'a>(
    chunks: impl Iterator<Item = &'a str>,
    mut probe: impl FnMut(&str, usize) -> Option<usize>,
) -> (usize, usize) {
    let mut checked = 0;
    let mut total = 0_usize;
    let mut flushes = 0_usize;
    let mut buf = String::new();
    for chunk in chunks {
        buf.push_str(chunk);
        if buf.len() < ROPE_SCAN_FLUSH_THRESHOLD {
            continue;
        }
        if let Some(split) = probe(&buf, checked) {
            total += count_words_str(&buf[..split]);
            buf.drain(..split);
            flushes += 1;
        }
        // The rightmost search ruled out every interior split in the
        // retained suffix. Only newly appended scalars need inspection.
        checked = buf.len();
    }
    if !buf.is_empty() {
        total += count_words_str(&buf);
    }
    (total, flushes)
}

/// Counts words in a valid UTF-8 byte range of a rope without materializing
/// the whole document.
#[must_use]
pub fn count_words_rope_byte_range(rope: &Rope, range: Range<usize>) -> usize {
    let len = rope.len_bytes();
    let start = range.start.min(len);
    let end = range.end.min(len);
    if start >= end {
        return 0;
    }
    let start_char = rope.byte_to_char(start);
    let end_char = rope.byte_to_char(end);
    if start_char == end_char {
        return 0;
    }
    count_words_rope_slice(rope.slice(start_char..end_char))
}

/// Formats a status-bar word count label.
///
/// Without a selection this returns `1 word` or `N words`. With a selection it
/// returns `N of 1 word` or `N of M words`.
#[must_use]
pub fn format_word_count(total_words: usize, selected_words: Option<usize>) -> String {
    let unit = if total_words == 1 { "word" } else { "words" };
    selected_words.map_or_else(
        || format!("{total_words} {unit}"),
        |selected| format!("{selected} of {total_words} {unit}"),
    )
}

/// Status-bar output from [`WordCountTracker::observe`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordCountSnapshot {
    /// Formatted label to show in the status bar, if a count is ready.
    pub label: Option<String>,
    /// Delay until the next idle recount should run, if one is pending.
    pub retry_after: Option<Duration>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CachedTotal {
    document_serial: u64,
    revision: Revision,
    words: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CachedSelection {
    document_serial: u64,
    revision: Revision,
    range: Range<usize>,
    words: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingTotal {
    document_serial: u64,
    revision: Revision,
    since: Instant,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingSelection {
    document_serial: u64,
    revision: Revision,
    range: Range<usize>,
    since: Instant,
}

/// Revision-keyed, idle-deferred word count tracker shared by the GUI and TUI.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WordCountTracker {
    total: Option<CachedTotal>,
    pending_total: Option<PendingTotal>,
    selection: Option<CachedSelection>,
    pending_selection: Option<PendingSelection>,
}

fn shortest_delay(first: Option<Duration>, second: Option<Duration>) -> Option<Duration> {
    match (first, second) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

impl WordCountTracker {
    /// Clears all cached counts and pending timers.
    pub const fn reset(&mut self) {
        self.total = None;
        self.pending_total = None;
        self.selection = None;
        self.pending_selection = None;
    }

    /// Returns the shortest remaining delay for any pending idle recount.
    #[must_use]
    pub fn pending_delay(&self, now: Instant) -> Option<Duration> {
        let total_delay = self.pending_total.map(|pending| {
            WORD_COUNT_IDLE_DELAY.saturating_sub(now.saturating_duration_since(pending.since))
        });
        let selection_delay = self.pending_selection.as_ref().map(|pending| {
            WORD_COUNT_IDLE_DELAY.saturating_sub(now.saturating_duration_since(pending.since))
        });
        shortest_delay(total_delay, selection_delay)
    }

    /// Advances a cached total word count incrementally after a single-edit
    /// [`EditTransaction`] has been applied to `rope`.
    ///
    /// When the tracker already holds the exact total for `(document_serial,
    /// transaction.base_revision())`, the edit payload fits within
    /// [`WORD_COUNT_IMMEDIATE_MAX_BYTES`], and invariant UAX #29 sync
    /// boundaries exist within [`WORD_COUNT_INCREMENTAL_CONTEXT_MAX_BYTES`]
    /// on both sides of the edit, this updates the cached count immediately.
    /// Multi-edit transactions, oversized edits, adversarial unbroken runs, or
    /// uncached revisions leave the cache untouched so [`Self::observe`] falls
    /// back cleanly to the idle recount.
    pub fn apply_transaction(
        &mut self,
        document_serial: u64,
        new_revision: Revision,
        rope: &Rope,
        transaction: &EditTransaction,
    ) {
        let Some(cached) = self.total.as_mut() else {
            return;
        };
        if cached.document_serial != document_serial
            || cached.revision != transaction.base_revision()
        {
            return;
        }
        let [edit] = transaction.edits() else {
            return;
        };
        if edit.removed().len().saturating_add(edit.inserted().len())
            > WORD_COUNT_IMMEDIATE_MAX_BYTES
        {
            return;
        }
        let start_byte = edit.range().start();
        let Some(end_byte_after) = start_byte.checked_add(edit.inserted().len()) else {
            return;
        };
        if end_byte_after > rope.len_bytes() {
            return;
        }
        let Some(left_ctx) = find_left_invariant_context(rope, start_byte) else {
            return;
        };
        let Some(right_ctx) = find_right_invariant_context(rope, end_byte_after) else {
            return;
        };
        let mut scratch = String::with_capacity(
            left_ctx.len() + edit.removed().len().max(edit.inserted().len()) + right_ctx.len(),
        );
        scratch.push_str(&left_ctx);
        scratch.push_str(edit.removed());
        scratch.push_str(&right_ctx);
        let old_words = count_words_str(&scratch);

        scratch.clear();
        scratch.push_str(&left_ctx);
        scratch.push_str(edit.inserted());
        scratch.push_str(&right_ctx);
        let new_words = count_words_str(&scratch);

        cached.words = cached
            .words
            .saturating_sub(old_words)
            .saturating_add(new_words);
        cached.revision = new_revision;
        self.pending_total = None;
    }

    /// Observes the active document and selection, recounting synchronously for
    /// small inputs and deferring large scans until typing pauses.
    pub fn observe(
        &mut self,
        document_serial: u64,
        revision: Revision,
        rope: &Rope,
        selection: Selection,
        now: Instant,
    ) -> WordCountSnapshot {
        if self
            .total
            .as_ref()
            .is_some_and(|cached| cached.document_serial != document_serial)
        {
            self.reset();
        }

        let total_delay = self.observe_total(document_serial, revision, rope, now);
        let selection_delay =
            self.observe_selection(document_serial, revision, rope, selection, now);

        let label = self.total.as_ref().map(|cached| {
            if cached.revision != revision {
                return format!("Previously {}", format_word_count(cached.words, None));
            }
            let selected = self.selection_words_for(document_serial, revision, rope, selection);
            format_word_count(cached.words, selected)
        });
        let retry_after = shortest_delay(total_delay, selection_delay);

        WordCountSnapshot { label, retry_after }
    }

    fn observe_total(
        &mut self,
        document_serial: u64,
        revision: Revision,
        rope: &Rope,
        now: Instant,
    ) -> Option<Duration> {
        if self.total.as_ref().is_some_and(|cached| {
            cached.document_serial == document_serial && cached.revision == revision
        }) {
            self.pending_total = None;
            return None;
        }

        if rope.len_bytes() <= WORD_COUNT_IMMEDIATE_MAX_BYTES {
            self.total = Some(CachedTotal {
                document_serial,
                revision,
                words: count_words_rope(rope),
            });
            self.pending_total = None;
            return None;
        }

        if let Some(pending) = self.pending_total
            && pending.document_serial == document_serial
            && pending.revision == revision
        {
            let elapsed = now.saturating_duration_since(pending.since);
            if elapsed >= WORD_COUNT_IDLE_DELAY {
                self.total = Some(CachedTotal {
                    document_serial,
                    revision,
                    words: count_words_rope(rope),
                });
                self.pending_total = None;
                return None;
            }
            return Some(WORD_COUNT_IDLE_DELAY.saturating_sub(elapsed));
        }

        self.pending_total = Some(PendingTotal {
            document_serial,
            revision,
            since: now,
        });
        Some(WORD_COUNT_IDLE_DELAY)
    }

    fn observe_selection(
        &mut self,
        document_serial: u64,
        revision: Revision,
        rope: &Rope,
        selection: Selection,
        now: Instant,
    ) -> Option<Duration> {
        let ordered = selection.ordered_range();
        let range = ordered.start()..ordered.end();
        if range.is_empty() {
            self.selection = None;
            self.pending_selection = None;
            return None;
        }

        if range.start == 0 && range.end == rope.len_bytes() {
            self.selection = None;
            self.pending_selection = None;
            return None;
        }

        if self.selection.as_ref().is_some_and(|cached| {
            cached.document_serial == document_serial
                && cached.revision == revision
                && cached.range == range
        }) {
            self.pending_selection = None;
            return None;
        }

        if range.len() <= WORD_COUNT_IMMEDIATE_MAX_BYTES {
            let words = count_words_rope_byte_range(rope, range.clone());
            self.selection = Some(CachedSelection {
                document_serial,
                revision,
                range,
                words,
            });
            self.pending_selection = None;
            return None;
        }

        if let Some(pending) = &self.pending_selection
            && pending.document_serial == document_serial
            && pending.revision == revision
            && pending.range == range
        {
            let elapsed = now.saturating_duration_since(pending.since);
            if elapsed >= WORD_COUNT_IDLE_DELAY {
                let words = count_words_rope_byte_range(rope, range.clone());
                self.selection = Some(CachedSelection {
                    document_serial,
                    revision,
                    range,
                    words,
                });
                self.pending_selection = None;
                return None;
            }
            return Some(WORD_COUNT_IDLE_DELAY.saturating_sub(elapsed));
        }

        self.pending_selection = Some(PendingSelection {
            document_serial,
            revision,
            range,
            since: now,
        });
        Some(WORD_COUNT_IDLE_DELAY)
    }

    fn selection_words_for(
        &self,
        document_serial: u64,
        revision: Revision,
        rope: &Rope,
        selection: Selection,
    ) -> Option<usize> {
        let ordered = selection.ordered_range();
        let range = ordered.start()..ordered.end();
        if range.is_empty() {
            return None;
        }
        if range.start == 0 && range.end == rope.len_bytes() {
            return self.total.as_ref().map(|cached| cached.words);
        }
        self.selection
            .as_ref()
            .filter(|cached| {
                cached.document_serial == document_serial
                    && cached.revision == revision
                    && cached.range == range
            })
            .map(|cached| cached.words)
    }
}

fn is_unconditional_break_suffix(left_bytes: &[u8]) -> bool {
    left_bytes.last() == Some(&b'\n')
        || matches!(
            left_bytes,
            [.., b'\x0B' | b'\x0C'] | [.., 0xC2, 0x85] | [.., 0xE2, 0x80, 0xA8 | 0xA9]
        )
}

fn find_left_invariant_context(rope: &Rope, start_byte: usize) -> Option<String> {
    if start_byte == 0 {
        return Some(String::new());
    }
    let start_char = rope.byte_to_char(start_byte);
    if rope.char_to_byte(start_char) != start_byte {
        return None;
    }
    for probe_limit in [
        INCREMENTAL_FAST_PROBE_BYTES,
        WORD_COUNT_INCREMENTAL_CONTEXT_MAX_BYTES,
    ] {
        let win_start_raw = start_byte.saturating_sub(probe_limit);
        let win_start_char = rope.byte_to_char(win_start_raw);
        let win_start = rope.char_to_byte(win_start_char);
        let window = rope.slice(win_start_char..start_char).to_string();
        if is_unconditional_break_suffix(window.as_bytes()) {
            return Some(String::new());
        }
        if let Some(rel) = rightmost_uax29_sync_boundary(&window) {
            return Some(window[rel..].to_owned());
        }
        if win_start == 0 {
            return Some(window);
        }
    }
    None
}

fn find_right_invariant_context(rope: &Rope, end_byte_after: usize) -> Option<String> {
    let len = rope.len_bytes();
    if end_byte_after == len {
        return Some(String::new());
    }
    let end_char = rope.byte_to_char(end_byte_after);
    if rope.char_to_byte(end_char) != end_byte_after {
        return None;
    }
    for probe_limit in [
        INCREMENTAL_FAST_PROBE_BYTES,
        WORD_COUNT_INCREMENTAL_CONTEXT_MAX_BYTES,
    ] {
        let win_end_raw = end_byte_after.saturating_add(probe_limit).min(len);
        let win_end_char = rope.byte_to_char(win_end_raw);
        let win_end = rope.char_to_byte(win_end_char);
        let window = rope.slice(end_char..win_end_char).to_string();
        if let Some(rel) = leftmost_uax29_sync_boundary(&window) {
            return Some(window[..rel].to_owned());
        }
        if win_end == len {
            return Some(window);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uax29_sync_boundary_recognizes_newlines_spaces_and_rejects_unsafe_splits() {
        assert!(!is_uax29_sync_boundary("", "abc"));
        assert!(!is_uax29_sync_boundary("abc", ""));
        assert!(is_uax29_sync_boundary("a\n", "b"));
        assert!(is_uax29_sync_boundary("a\n", "\u{0301}b"));
        assert!(is_uax29_sync_boundary("a\r", "b"));
        assert!(!is_uax29_sync_boundary("a\r", "\nb"));
        assert!(is_uax29_sync_boundary("a\x0b", "b"));
        assert!(is_uax29_sync_boundary("a\x0c", "b"));
        assert!(is_uax29_sync_boundary("a\u{0085}", "b"));
        assert!(is_uax29_sync_boundary("a\u{2028}", "b"));
        assert!(is_uax29_sync_boundary("a\u{2029}", "b"));
        assert!(is_uax29_sync_boundary("a ", "b"));
        assert!(is_uax29_sync_boundary("a ", "мир"));
        assert!(is_uax29_sync_boundary("a ", "世界"));
        assert!(!is_uax29_sync_boundary("a ", " b"));
        assert!(!is_uax29_sync_boundary("a ", "\u{093E}"));
        assert!(!is_uax29_sync_boundary("a ", "\u{200D}🚀"));
        assert!(!is_uax29_sync_boundary("a", "b"));
        assert_eq!(rightmost_uax29_sync_boundary("hello\nworld"), Some(6));
        assert_eq!(leftmost_uax29_sync_boundary("hello\nworld"), Some(6));
        assert_eq!(rightmost_uax29_sync_boundary("ab"), None);
        assert_eq!(leftmost_uax29_sync_boundary("ab"), None);
    }

    #[test]
    fn counts_latin_cjk_mixed_scripts_and_normalization_equivalent_forms() {
        assert_eq!(count_words_str(""), 0);
        assert_eq!(count_words_str("   \n\t --- !!! "), 0);
        assert_eq!(count_words_str("hello"), 1);
        assert_eq!(count_words_str("hello, world! 2026"), 3);
        assert_eq!(count_words_str("café naïve résumé"), 3);
        assert_eq!(count_words_str("Привет мир"), 2);
        assert_eq!(count_words_str("مرحبا بالعالم"), 2);
        // UAX #29 treats each CJK ideograph and kana scalar independently while joining
        // underscores (ExtendNumLet) and dots/apostrophes inside words.
        assert_eq!(count_words_str("日本語"), 3);
        assert_eq!(count_words_str("hello世界world"), 4);
        assert_eq!(count_words_str("素早い茶色の狐。"), 7);
        assert_eq!(
            count_words_str(
                "# Heading 1\n\n**Bold** and `inline_code` with [a link](https://example.com)."
            ),
            10
        );
        // Contractions and underscores match UAX #29 (`foo_bar` = 1, `don't` = 1, `don’t` = 1).
        assert_eq!(count_words_str("foo_bar don't don\u{2019}t"), 3);

        // NFC vs NFD canonical equivalence across German, Vietnamese, Greek, Devanagari, Thai.
        let pairs = [
            // German
            (
                "Übung für schöne Grüße mit Öl",
                "U\u{0308}bung fu\u{0308}r scho\u{0308}ne Gru\u{0308}ße mit O\u{0308}l",
                6,
            ),
            // Vietnamese
            (
                "Tiếng Việt rất đẹp và giàu thanh điệu",
                "Tie\u{0302}\u{0301}ng Vie\u{0323}\u{0302}t ra\u{0302}\u{0301}t đe\u{0323}p va\u{0300} gia\u{0300}u thanh đie\u{0323}\u{0302}u",
                8,
            ),
            // Greek
            (
                "Αθήνα Ελλάδα κώδικας έλεγχος λύση",
                "Αθη\u{0301}να Ελλα\u{0301}δα κω\u{0301}δικας ε\u{0301}λεγχος λυ\u{0301}ση",
                5,
            ),
            // Devanagari with virama/vowel signs and Thai with tone marks do not split syllables on combining marks.
            ("नमस्ते हिन्दी भाषा भारत", "नमस्ते हिन्दी भाषा भारत", 4),
            ("ภาษาไทย สวัสดี ครับ", "ภาษาไทย สวัสดี ครับ", 14),
        ];
        for (nfc, nfd, expected) in pairs {
            assert_eq!(count_words_str(nfc), expected, "NFC mismatch for {nfc:?}");
            assert_eq!(count_words_str(nfd), expected, "NFD mismatch for {nfd:?}");
        }
        // Thai tone marks and combining vowel marks attach without splitting the syllable,
        // while spacing vowel SARA AM acts as its own spacing character in generic UAX #29.
        assert_eq!(count_words_str("สวัสดี"), 4);
        assert_eq!(count_words_str("ก\u{0E49}"), 1);
        assert_eq!(count_words_str("วั"), 1);
        assert_eq!(count_words_str("น้ำ"), 2);
    }

    fn assert_uax29_sync_sound_if_accepted(
        left: &str,
        right: &str,
        accepted: &mut usize,
        rejected: &mut usize,
    ) {
        use unicode_segmentation::UnicodeSegmentation;

        if !is_uax29_sync_boundary(left, right) {
            *rejected += 1;
            return;
        }
        *accepted += 1;
        let mut concat = String::with_capacity(left.len() + right.len());
        concat.push_str(left);
        concat.push_str(right);
        let whole_bounds: Vec<&str> = concat.split_word_bounds().collect();
        let split_bounds: Vec<&str> = left
            .split_word_bounds()
            .chain(right.split_word_bounds())
            .collect();
        assert_eq!(
            whole_bounds, split_bounds,
            "UAX #29 sync boundary unsound for bounds: left={left:?}, right={right:?}"
        );
        assert_eq!(
            count_words_str(&concat),
            count_words_str(left) + count_words_str(right),
            "UAX #29 sync boundary unsound for word count: left={left:?}, right={right:?}"
        );
    }

    #[test]
    fn uax29_sync_boundary_is_sound_across_all_word_break_property_classes() {
        // Representative characters spanning all 20 UAX #29 Word_Break property classes:
        // CR, LF, Newline, Extend, ZWJ, Regional_Indicator, Format, Katakana,
        // Hebrew_Letter, ALetter, Single_Quote, Double_Quote, MidNumLet,
        // MidLetter, MidNum, Numeric, ExtendNumLet, WSegSpace,
        // Extended_Pictographic, Other.
        const CLASSES: [&str; 20] = [
            "\r",        // CR
            "\n",        // LF
            "\u{0085}",  // Newline (NEL)
            "\u{0301}",  // Extend (COMBINING ACUTE ACCENT)
            "\u{200D}",  // ZWJ
            "\u{1F1FA}", // Regional_Indicator ('U')
            "\u{0600}",  // Format (ARABIC NUMBER SIGN)
            "ア",        // Katakana
            "א",         // Hebrew_Letter
            "a",         // ALetter
            "'",         // Single_Quote
            "\"",        // Double_Quote
            ".",         // MidNumLet
            ":",         // MidLetter
            ",",         // MidNum
            "0",         // Numeric
            "_",         // ExtendNumLet
            " ",         // WSegSpace
            "😀",        // Extended_Pictographic
            "!",         // Other
        ];

        let mut accepted = 0usize;
        let mut rejected = 0usize;

        // Exhaustive check over all 20^3 = 8,000 triples across both cut points (ab | c and a | bc).
        let mut pairs = Vec::with_capacity(CLASSES.len() * CLASSES.len());
        for a in CLASSES {
            for b in CLASSES {
                pairs.push(format!("{a}{b}"));
            }
        }
        for (a_idx, &a) in CLASSES.iter().enumerate() {
            for (b_idx, &b) in CLASSES.iter().enumerate() {
                let ab = &pairs[a_idx * CLASSES.len() + b_idx];
                for c in CLASSES {
                    assert_uax29_sync_sound_if_accepted(ab, c, &mut accepted, &mut rejected);
                    assert_uax29_sync_sound_if_accepted(
                        a,
                        &format!("{b}{c}"),
                        &mut accepted,
                        &mut rejected,
                    );
                }
            }
        }

        // Targeted multi-character quads for rules spanning 3+ codepoints:
        // Regional_Indicator parity, WB6/WB7/WB7a/WB7b/WB7c lookahead across Extend/Format,
        // WB3c/WB4 ZWJ emoji sequences, WB3 CR+LF, and WB3d WSegSpace runs.
        let quad_lefts = [
            "\u{1F1FA}",
            "\u{1F1FA}\u{1F1F8}",
            "\u{1F1FA}\u{1F1F8}\u{1F1FA}",
            "a\u{0301}",
            "a\u{0600}",
            "a:",
            "a.\u{0301}",
            "0,",
            "0.\u{0600}",
            "א'",
            "א\"",
            "😀\u{0301}",
            "😀\u{200D}",
            " ",
            "  ",
            "\r",
            "a\r",
        ];
        let quad_rights = [
            "\u{1F1F8}",
            "\u{1F1FA}\u{1F1F8}",
            "\u{0301}\u{1F1F8}",
            "\u{200D}\u{1F1F8}",
            "b",
            ":b",
            "'b",
            "0",
            ",0",
            "\"א",
            "😀",
            "\u{200D}😀",
            " ",
            "\t",
            "\n",
            "\nb",
            "!",
        ];
        for left in quad_lefts {
            for right in quad_rights {
                assert_uax29_sync_sound_if_accepted(left, right, &mut accepted, &mut rejected);
            }
        }

        // Non-vacuity: verify accepted vs rejected boundaries cleanly.
        assert!(accepted > 100 && rejected > 100);
        assert!(is_uax29_sync_boundary("hello\n", "world"));
        assert!(is_uax29_sync_boundary("hello\r\n", "world"));
        assert!(is_uax29_sync_boundary("hello ", "world"));
        assert!(!is_uax29_sync_boundary(
            "\u{1F1FA}\u{1F1F8}",
            "\u{1F1FA}\u{1F1F8}"
        ));
        assert!(!is_uax29_sync_boundary("\u{1F1FA}", "\u{1F1F8}"));
        assert!(!is_uax29_sync_boundary("don'", "t"));
        assert!(!is_uax29_sync_boundary("a\r", "\nb"));
    }

    #[test]
    fn rope_and_chunked_word_counts_match_string_counts_across_large_buffers_and_splits() {
        assert_eq!(WORD_COUNT_INCREMENTAL_CONTEXT_MAX_BYTES, 16_384);
        assert_eq!(ROPE_SCAN_FLUSH_THRESHOLD, 8_192);

        let sample =
            "alpha beta-gamma hello世界world 素早い茶色の狐 # Heading **bold** 123\n".repeat(400);
        assert!(sample.len() > ROPE_SCAN_FLUSH_THRESHOLD * 2);
        let rope = Rope::from_str(&sample);
        let (measured_count, flushes) = count_words_rope_slice_measured(rope.slice(..));
        assert_eq!(measured_count, count_words_str(&sample));
        assert!(
            (2..=6).contains(&flushes),
            "expected bounded flushes, got {flushes}"
        );

        // Cyrillic/CJK-only buffer spanning flush threshold without ASCII graphics syncs via space+script.
        let non_ascii_sample = "Привет мир 世界 α\u{0301} ".repeat(700);
        assert!(non_ascii_sample.len() > ROPE_SCAN_FLUSH_THRESHOLD * 2);
        let non_ascii_rope = Rope::from_str(&non_ascii_sample);
        assert_eq!(
            count_words_rope(&non_ascii_rope),
            count_words_str(&non_ascii_sample)
        );

        // Unbroken combining-mark run larger than ROPE_SCAN_FLUSH_THRESHOLD without syncs.
        let unbroken = format!("a{}b", "\u{0301}".repeat(ROPE_SCAN_FLUSH_THRESHOLD + 64));
        let unbroken_rope = Rope::from_str(&unbroken);
        assert_eq!(count_words_rope(&unbroken_rope), 1);
    }

    #[test]
    fn long_runs_probe_each_byte_once_and_include_new_chunk_seams() {
        let run = "a".repeat(ROPE_SCAN_FLUSH_THRESHOLD);
        for (left, right, flushes) in [
            (" ", "x", 1),
            (" ", "\u{301}", 0),
            ("\r", "\n", 1),
            ("\r", "x", 1),
            ("\u{2028}", "\u{301}", 1),
            ("a", "b", 0),
        ] {
            let chunks = [run.as_str(), &run, left, right, &run];
            let source = chunks.concat();
            let mut probed = Vec::new();
            let actual = count_word_chunks(chunks.into_iter(), |text, start| {
                probed.push(text.len() - start);
                rightmost_sync_from(text, start)
            });
            assert_eq!(actual, (count_words_str(&source), flushes));
            assert_eq!(probed, chunks.map(str::len));
        }
    }

    #[test]
    fn rope_byte_range_counts_exact_slice_and_clamps_invalid_bounds() {
        let rope = Rope::from_str("one two 世界 three");
        assert_eq!(count_words_rope_byte_range(&rope, 0..0), 0);
        let reversed_start = 8;
        assert_eq!(count_words_rope_byte_range(&rope, reversed_start..4), 0);
        assert_eq!(count_words_rope_byte_range(&rope, 4..7), 1);
        assert_eq!(count_words_rope_byte_range(&rope, 4..14), 3);
        assert_eq!(count_words_rope_byte_range(&rope, 0..999), 5);
        // A range inside a single multi-byte character resolves to empty.
        let cjk_start = "one two ".len();
        assert_eq!(
            count_words_rope_byte_range(&rope, cjk_start..cjk_start + 1),
            0
        );
    }

    #[test]
    fn format_word_count_uses_singular_and_plural_cleanly() {
        assert_eq!(format_word_count(0, None), "0 words");
        assert_eq!(format_word_count(1, None), "1 word");
        assert_eq!(format_word_count(42, None), "42 words");
        assert_eq!(format_word_count(1, Some(1)), "1 of 1 word");
        assert_eq!(format_word_count(10, Some(3)), "3 of 10 words");
    }

    #[test]
    fn tracker_counts_small_documents_immediately_and_switches_serials_cleanly() {
        let start = Instant::now();
        let mut tracker = WordCountTracker::default();
        let boundary_text = "a ".repeat(WORD_COUNT_IMMEDIATE_MAX_BYTES / 2);
        assert_eq!(boundary_text.len(), WORD_COUNT_IMMEDIATE_MAX_BYTES);
        let rope = Rope::from_str(&boundary_text);

        let snap = tracker.observe(1, Revision::INITIAL, &rope, Selection::caret(0), start);
        assert_eq!(snap.label.as_deref(), Some("32768 words"));
        assert_eq!(snap.retry_after, None);
        assert_eq!(tracker.pending_delay(start), None);

        // Selection inside the document counts immediately.
        let selected = tracker.observe(1, Revision::INITIAL, &rope, Selection::new(0, 6), start);
        assert_eq!(selected.label.as_deref(), Some("3 of 32768 words"));
        assert_eq!(selected.retry_after, None);

        // Full-document selection reuses the cached total without rescanning.
        let full = tracker.observe(
            1,
            Revision::INITIAL,
            &rope,
            Selection::new(0, rope.len_bytes()),
            start,
        );
        assert_eq!(full.label.as_deref(), Some("32768 of 32768 words"));
        assert_eq!(full.retry_after, None);

        // Switching to a new document serial clears the prior document's count even at Revision::INITIAL.
        let second_rope = Rope::from_str("solo");
        let second = tracker.observe(
            2,
            Revision::INITIAL,
            &second_rope,
            Selection::caret(0),
            start,
        );
        assert_eq!(second.label.as_deref(), Some("1 word"));
    }

    #[test]
    fn tracker_defers_large_documents_and_selections_until_idle() {
        let start = Instant::now();
        let mut tracker = WordCountTracker::default();
        let large_text = format!("{}z y x", "a ".repeat(WORD_COUNT_IMMEDIATE_MAX_BYTES / 2));
        assert!(large_text.len() > WORD_COUNT_IMMEDIATE_MAX_BYTES + 2);
        let rope = Rope::from_str(&large_text);

        // Initial observation of a large document defers counting.
        let first = tracker.observe(1, Revision::INITIAL, &rope, Selection::caret(0), start);
        assert_eq!(first.label, None);
        assert_eq!(first.retry_after, Some(WORD_COUNT_IDLE_DELAY));
        assert_eq!(
            tracker.pending_delay(start + Duration::from_millis(50)),
            Some(WORD_COUNT_IDLE_DELAY.saturating_sub(Duration::from_millis(50)))
        );

        // Before the idle delay elapses, it returns the remaining time without counting.
        let midway = tracker.observe(
            1,
            Revision::INITIAL,
            &rope,
            Selection::caret(0),
            start + Duration::from_millis(80),
        );
        assert_eq!(midway.label, None);
        assert_eq!(
            midway.retry_after,
            Some(WORD_COUNT_IDLE_DELAY.saturating_sub(Duration::from_millis(80)))
        );

        // At the exact idle deadline, the total is computed.
        let ready = tracker.observe(
            1,
            Revision::INITIAL,
            &rope,
            Selection::caret(0),
            start + WORD_COUNT_IDLE_DELAY,
        );
        assert_eq!(ready.label.as_deref(), Some("32771 words"));
        assert_eq!(ready.retry_after, None);
        assert_eq!(tracker.pending_delay(start + WORD_COUNT_IDLE_DELAY), None);

        // An edit bumps the revision, retains the previous total while typing, and schedules a fresh delay.
        let rev2 = Revision::new(1);
        let edit_time = start + Duration::from_millis(300);
        let editing = tracker.observe(1, rev2, &rope, Selection::caret(0), edit_time);
        assert_eq!(editing.label.as_deref(), Some("Previously 32771 words"));
        assert_eq!(editing.retry_after, Some(WORD_COUNT_IDLE_DELAY));

        // Large partial selection (> 64 KiB) also defers until idle and computes at its deadline.
        let large_sel = Selection::new(0, WORD_COUNT_IMMEDIATE_MAX_BYTES + 1);
        let sel_pending = tracker.observe(
            1,
            rev2,
            &rope,
            large_sel,
            edit_time + Duration::from_millis(50),
        );
        assert_eq!(sel_pending.label.as_deref(), Some("Previously 32771 words"));
        assert_eq!(
            sel_pending.retry_after,
            Some(WORD_COUNT_IDLE_DELAY.saturating_sub(Duration::from_millis(50)))
        );
        assert_eq!(
            tracker.pending_delay(edit_time + Duration::from_millis(50)),
            Some(WORD_COUNT_IDLE_DELAY.saturating_sub(Duration::from_millis(50)))
        );

        // After the total resolves, only the selection delay remains.
        let total_done =
            tracker.observe(1, rev2, &rope, large_sel, edit_time + WORD_COUNT_IDLE_DELAY);
        assert_eq!(total_done.label.as_deref(), Some("32771 words"));
        assert_eq!(total_done.retry_after, Some(Duration::from_millis(50)));
        assert_eq!(
            tracker.pending_delay(edit_time + WORD_COUNT_IDLE_DELAY),
            Some(Duration::from_millis(50))
        );

        // Once the selection's idle deadline arrives, both counts appear and retry clears.
        let sel_done = tracker.observe(
            1,
            rev2,
            &rope,
            large_sel,
            edit_time + WORD_COUNT_IDLE_DELAY + Duration::from_millis(50),
        );
        assert_eq!(sel_done.label.as_deref(), Some("32769 of 32771 words"));
        assert_eq!(sel_done.retry_after, None);
        assert_eq!(
            tracker.pending_delay(edit_time + WORD_COUNT_IDLE_DELAY + Duration::from_millis(50)),
            None
        );
    }

    #[test]
    fn tracker_resets_caches_and_handles_boundary_selections() {
        let start = Instant::now();
        let mut tracker = WordCountTracker::default();
        let large_text = format!("{}z y x", "a ".repeat(WORD_COUNT_IMMEDIATE_MAX_BYTES / 2));
        let rope = Rope::from_str(&large_text);
        let rev2 = Revision::new(1);
        let rev3 = Revision::new(2);

        // Compute rev2 total so subsequent selection boundary tests run on cached total.
        let _ = tracker.observe(1, rev2, &rope, Selection::caret(0), start);
        let ready = tracker.observe(
            1,
            rev2,
            &rope,
            Selection::caret(0),
            start + WORD_COUNT_IDLE_DELAY,
        );
        assert_eq!(ready.label.as_deref(), Some("32771 words"));

        // Partial selections near the start or end (not the exact full document) count only the slice.
        let trim_start = tracker.observe(
            1,
            rev2,
            &rope,
            Selection::new(2, rope.len_bytes()),
            start + Duration::from_millis(500),
        );
        assert_eq!(trim_start.retry_after, Some(WORD_COUNT_IDLE_DELAY));
        let trim_start_done = tracker.observe(
            1,
            rev2,
            &rope,
            Selection::new(2, rope.len_bytes()),
            start + Duration::from_millis(500) + WORD_COUNT_IDLE_DELAY,
        );
        assert_eq!(
            trim_start_done.label.as_deref(),
            Some("32770 of 32771 words")
        );

        let trim_end = tracker.observe(
            1,
            rev2,
            &rope,
            Selection::new(0, rope.len_bytes() - 1),
            start + Duration::from_millis(800),
        );
        assert_eq!(trim_end.retry_after, Some(WORD_COUNT_IDLE_DELAY));
        let trim_end_done = tracker.observe(
            1,
            rev2,
            &rope,
            Selection::new(0, rope.len_bytes() - 1),
            start + Duration::from_millis(800) + WORD_COUNT_IDLE_DELAY,
        );
        assert_eq!(trim_end_done.label.as_deref(), Some("32770 of 32771 words"));

        // Reverting to cached rev2 clears pending_total and pending_selection.
        let t0 = start + Duration::from_millis(1200);
        let _ = tracker.observe(
            1,
            rev3,
            &rope,
            Selection::new(0, WORD_COUNT_IMMEDIATE_MAX_BYTES + 2),
            t0,
        );
        let reverted = tracker.observe(
            1,
            rev2,
            &rope,
            Selection::new(0, rope.len_bytes() - 1),
            t0 + Duration::from_millis(120),
        );
        assert_eq!(reverted.retry_after, None);
        assert_eq!(tracker.pending_delay(t0 + Duration::from_millis(120)), None);

        // Switching to a new large document serial resets stale total/selection caches instead of leaking them.
        let new_doc = tracker.observe(
            2,
            Revision::INITIAL,
            &rope,
            Selection::caret(0),
            t0 + Duration::from_millis(150),
        );
        assert_eq!(new_doc.label, None);
        assert_eq!(new_doc.retry_after, Some(WORD_COUNT_IDLE_DELAY));

        // Explicit reset clears pending timers and cached counts.
        tracker.reset();
        assert_eq!(tracker.pending_delay(t0 + Duration::from_millis(150)), None);
        let after_reset = tracker.observe(
            2,
            Revision::INITIAL,
            &rope,
            Selection::caret(0),
            t0 + Duration::from_millis(160),
        );
        assert_eq!(after_reset.label, None);
        assert_eq!(after_reset.retry_after, Some(WORD_COUNT_IDLE_DELAY));
    }

    #[test]
    fn selection_cache_rejects_mismatched_serial_revision_and_range() {
        let start = Instant::now();
        let mut tracker = WordCountTracker::default();
        let large_text = format!("{}z y x", "a ".repeat(WORD_COUNT_IMMEDIATE_MAX_BYTES / 2));
        let rope = Rope::from_str(&large_text);
        let rev1 = Revision::new(1);
        let rev2 = Revision::new(2);
        let range_a = Selection::new(0, WORD_COUNT_IMMEDIATE_MAX_BYTES + 1);
        let range_b = Selection::new(2, WORD_COUNT_IMMEDIATE_MAX_BYTES + 3);

        // Populate cached total and cached large selection for (serial=1, rev1, range_a).
        let _ = tracker.observe(1, rev1, &rope, range_a, start);
        let ready = tracker.observe(1, rev1, &rope, range_a, start + WORD_COUNT_IDLE_DELAY);
        assert_eq!(ready.label.as_deref(), Some("32769 of 32771 words"));

        // Exact key hits the cached selection count; each single-field mismatch must return None.
        assert_eq!(
            tracker.selection_words_for(1, rev1, &rope, range_a),
            Some(32769)
        );
        assert_eq!(tracker.selection_words_for(2, rev1, &rope, range_a), None);
        assert_eq!(tracker.selection_words_for(1, rev2, &rope, range_a), None);
        assert_eq!(tracker.selection_words_for(1, rev1, &rope, range_b), None);

        // Observing a new large selection range hides the stale count while pending.
        let different_range = tracker.observe(
            1,
            rev1,
            &rope,
            range_b,
            start + WORD_COUNT_IDLE_DELAY + Duration::from_millis(10),
        );
        assert_eq!(different_range.label.as_deref(), Some("32771 words"));
        assert_eq!(different_range.retry_after, Some(WORD_COUNT_IDLE_DELAY));

        // Observing a new revision on the same range also hides the stale count while pending.
        let different_rev = tracker.observe(
            1,
            rev2,
            &rope,
            range_a,
            start + WORD_COUNT_IDLE_DELAY + Duration::from_millis(20),
        );
        assert_eq!(
            different_rev.label.as_deref(),
            Some("Previously 32771 words")
        );
        assert_eq!(different_rev.retry_after, Some(WORD_COUNT_IDLE_DELAY));
    }

    #[test]
    fn incremental_tracker_matches_full_uax29_oracle_across_five_thousand_random_edits() {
        use super::super::document::Document;
        use super::super::edit::{EditOrigin, EditTimestamp, TextEdit, TextRange};

        // Start above WORD_COUNT_IMMEDIATE_MAX_BYTES so every edit exercises
        // the incremental Rope context path (and multi-leaf Rope splits).
        let repeated_prefix = "ab cd\r\n".repeat(12_000);
        let prefix_len = repeated_prefix.len();
        let prefix_words = count_words_str(&repeated_prefix);
        let seed_doc = format!(
            "{repeated_prefix}hello world cafe\u{0301} don't don\u{2019}t foo_bar 世 𮯰 々 〇 🇺🇳 👨‍👩‍👧 "
        );
        let mut doc = Document::from_bytes(seed_doc.as_bytes()).expect("load");
        let mut tracker = WordCountTracker::default();
        let start = Instant::now();
        let ready = start + WORD_COUNT_IDLE_DELAY;
        let _ = tracker.observe(1, doc.revision(), doc.rope(), Selection::caret(0), start);
        let _ = tracker.observe(1, doc.revision(), doc.rope(), Selection::caret(0), ready);
        let mut tail = doc.rope().byte_slice(prefix_len..).to_string();

        let alphabet = [
            "a",
            "0",
            " ",
            "\n",
            "\r",
            "\r\n",
            "\u{2028}",
            "_",
            ".",
            "'",
            "\u{2019}",
            "\u{0301}",
            "\u{200D}",
            "\u{200C}",
            "e\u{0301}",
            "é",
            "世",
            "\u{1F1FA}",
            "\u{1F1F8}",
            "👨\u{200D}👩\u{200D}👧",
            "ab cd",
            "",
        ];
        let mut rng: u64 = 0x1234_5678_9ABC_DEF0;
        let mut next_rand = || -> usize {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            usize::try_from(rng).unwrap_or(0)
        };

        for step in 0..2_000 {
            let boundaries: Vec<usize> = tail
                .char_indices()
                .map(|(idx, _)| idx)
                .chain(std::iter::once(tail.len()))
                .collect();
            let i = next_rand() % boundaries.len();
            let j = next_rand() % boundaries.len();
            let (rel_start, rel_end) = if i <= j {
                (boundaries[i], boundaries[j])
            } else {
                (boundaries[j], boundaries[i])
            };
            let abs_start = prefix_len + rel_start;
            let abs_end = prefix_len + rel_end;
            let removed = tail[rel_start..rel_end].to_owned();
            let inserted = if tail.len() > 400 {
                ""
            } else {
                alphabet[next_rand() % alphabet.len()]
            };
            if removed == inserted {
                continue;
            }

            let tx = EditTransaction::new(
                doc.revision(),
                vec![TextEdit::replace(
                    TextRange::new(abs_start, abs_end),
                    inserted,
                    &removed,
                )],
                Selection::caret(abs_end),
                Selection::caret(abs_start + inserted.len()),
                EditOrigin::TextInput,
                EditTimestamp::default(),
            );
            doc.apply_transaction(&tx).expect("apply edit");
            tracker.apply_transaction(1, doc.revision(), doc.rope(), &tx);

            tail.replace_range(rel_start..rel_end, inserted);
            let expected_total = prefix_words + count_words_str(&tail);
            let cached = tracker.total.as_ref().expect("cached total");
            assert_eq!(
                cached.revision,
                doc.revision(),
                "unexpected fallback at step {step}"
            );
            assert_eq!(
                cached.words, expected_total,
                "incremental UAX #29 mismatch at step {step} for tail={tail:?}"
            );
            if step % 250 == 0 || step == 1_999 {
                assert_eq!(cached.words, count_words_rope(doc.rope()));
            }
        }
    }

    #[test]
    fn adversarial_unbroken_run_beyond_context_bound_falls_back_to_idle_recount() {
        use super::super::document::Document;
        use super::super::edit::{EditOrigin, EditTimestamp, TextEdit, TextRange};

        // 70 KiB unbroken combining-mark run with no UAX #29 sync boundaries exceeds
        // WORD_COUNT_INCREMENTAL_CONTEXT_MAX_BYTES on both sides of a mid-run edit.
        let unbroken = format!(
            "a{}b",
            "\u{0301}".repeat(WORD_COUNT_IMMEDIATE_MAX_BYTES / 2 + 1_000)
        );
        let mut doc = Document::from_bytes(unbroken.as_bytes()).expect("load");
        let mut tracker = WordCountTracker::default();
        let start = Instant::now();
        let ready = start + WORD_COUNT_IDLE_DELAY;
        let _ = tracker.observe(1, doc.revision(), doc.rope(), Selection::caret(0), start);
        let initial = tracker.observe(1, doc.revision(), doc.rope(), Selection::caret(0), ready);
        assert_eq!(initial.label.as_deref(), Some("1 word"));

        let mid_char = doc.rope().len_chars() / 2;
        let mid_byte = doc.rope().char_to_byte(mid_char);
        let tx = EditTransaction::new(
            doc.revision(),
            vec![TextEdit::replace(
                TextRange::new(mid_byte, mid_byte),
                " x ",
                "",
            )],
            Selection::caret(mid_byte),
            Selection::caret(mid_byte + 3),
            EditOrigin::TextInput,
            EditTimestamp::default(),
        );
        doc.apply_transaction(&tx).expect("insert split");
        tracker.apply_transaction(1, doc.revision(), doc.rope(), &tx);

        // Exceeded context bound -> stays on old revision ("Previously 1 word") until idle.
        let deferred = tracker.observe(1, doc.revision(), doc.rope(), Selection::caret(0), ready);
        assert_eq!(deferred.label.as_deref(), Some("Previously 1 word"));
        assert_eq!(deferred.retry_after, Some(WORD_COUNT_IDLE_DELAY));
        let recounted = tracker.observe(
            1,
            doc.revision(),
            doc.rope(),
            Selection::caret(0),
            ready + WORD_COUNT_IDLE_DELAY,
        );
        assert_eq!(recounted.label.as_deref(), Some("3 words"));
        assert_eq!(recounted.retry_after, None);
    }

    #[test]
    fn incremental_context_probe_expands_past_fast_probe_up_to_context_limit() {
        use super::super::document::Document;
        use super::super::edit::{EditOrigin, EditTimestamp, TextEdit, TextRange};

        // Sync boundary is > 256 bytes away on both sides (<= 16 KiB limit),
        // with combining marks attaching inside a single ALetter word under WB4/WB5.
        let gap = "\u{0301}".repeat(200); // 400 bytes of combining marks
        let source = format!("{} alpha{gap}beta{gap}gamma", "x ".repeat(34 * 1024));
        let mut doc = Document::from_bytes(source.as_bytes()).expect("load");
        let mut tracker = WordCountTracker::default();
        let start = Instant::now();
        let ready = start + WORD_COUNT_IDLE_DELAY;
        let _ = tracker.observe(1, doc.revision(), doc.rope(), Selection::caret(0), start);
        let initial_words = count_words_rope(doc.rope());
        assert_eq!(
            tracker
                .observe(1, doc.revision(), doc.rope(), Selection::caret(0), ready)
                .label
                .as_deref(),
            Some(format!("{initial_words} words").as_str())
        );

        let beta_pos = source.find("beta").expect("beta");
        let tx = EditTransaction::new(
            doc.revision(),
            vec![TextEdit::replace(
                TextRange::new(beta_pos, beta_pos),
                " ",
                "",
            )],
            Selection::caret(beta_pos),
            Selection::caret(beta_pos + 1),
            EditOrigin::TextInput,
            EditTimestamp::default(),
        );
        doc.apply_transaction(&tx).expect("split around beta");
        tracker.apply_transaction(1, doc.revision(), doc.rope(), &tx);
        let updated = tracker.observe(1, doc.revision(), doc.rope(), Selection::caret(0), ready);
        assert_eq!(updated.retry_after, None);
        assert_eq!(
            updated.label.as_deref(),
            Some(format!("{} words", initial_words + 1).as_str())
        );
    }

    #[test]
    fn incremental_context_limit_boundary_accepts_exact_cap_and_defers_one_past() {
        use super::super::document::Document;
        use super::super::edit::{EditOrigin, EditTimestamp, TextEdit, TextRange};

        // Keep total size above WORD_COUNT_IMMEDIATE_MAX_BYTES with a trailing space-separated tail.
        let tail = " tail".repeat(20_000);
        // Combining run of `WORD_COUNT_INCREMENTAL_CONTEXT_MAX_BYTES - 2` bytes on left
        // (plus 'a' at byte 0 = WORD_COUNT_INCREMENTAL_CONTEXT_MAX_BYTES - 1 before edit)
        // keeps win_start == 0 inside the 16 KiB limit, and a space just inside 16 KiB
        // on the right succeeds immediately.
        let left_marks = "\u{0301}".repeat((WORD_COUNT_INCREMENTAL_CONTEXT_MAX_BYTES - 4) / 2);
        let right_marks = "\u{0301}".repeat((WORD_COUNT_INCREMENTAL_CONTEXT_MAX_BYTES - 4) / 2);
        let at_limit = format!("a{left_marks}{right_marks} {tail}");
        let mut doc = Document::from_bytes(at_limit.as_bytes()).expect("load");
        let mut tracker = WordCountTracker::default();
        let start = Instant::now();
        let ready = start + WORD_COUNT_IDLE_DELAY;
        let _ = tracker.observe(1, doc.revision(), doc.rope(), Selection::caret(0), start);
        let _ = tracker.observe(1, doc.revision(), doc.rope(), Selection::caret(0), ready);
        let base_words = count_words_rope(doc.rope());

        let edit_pos = 1 + left_marks.len();
        assert!(edit_pos <= WORD_COUNT_INCREMENTAL_CONTEXT_MAX_BYTES);
        let tx_ok = EditTransaction::new(
            doc.revision(),
            vec![TextEdit::replace(
                TextRange::new(edit_pos, edit_pos),
                "\u{0301}",
                "",
            )],
            Selection::caret(edit_pos),
            Selection::caret(edit_pos + 2),
            EditOrigin::TextInput,
            EditTimestamp::default(),
        );
        doc.apply_transaction(&tx_ok).expect("apply within bound");
        tracker.apply_transaction(1, doc.revision(), doc.rope(), &tx_ok);
        let snap_ok = tracker.observe(1, doc.revision(), doc.rope(), Selection::caret(0), ready);
        assert_eq!(snap_ok.retry_after, None);
        assert_eq!(
            snap_ok.label.as_deref(),
            Some(format!("{base_words} words").as_str())
        );

        // Now place > WORD_COUNT_INCREMENTAL_CONTEXT_MAX_BYTES of unbroken combining marks
        // strictly after a sync boundary on the left AND strictly before the space on the right.
        let over_marks = "\u{0301}".repeat(WORD_COUNT_INCREMENTAL_CONTEXT_MAX_BYTES / 2 + 4);
        let over_limit = format!("seed {over_marks}{over_marks} {tail}");
        let mut doc_over = Document::from_bytes(over_limit.as_bytes()).expect("load over");
        let mut tracker_over = WordCountTracker::default();
        let _ = tracker_over.observe(
            2,
            doc_over.revision(),
            doc_over.rope(),
            Selection::caret(0),
            start,
        );
        let _ = tracker_over.observe(
            2,
            doc_over.revision(),
            doc_over.rope(),
            Selection::caret(0),
            ready,
        );
        let mid_pos = "seed ".len() + over_marks.len();
        let tx_over = EditTransaction::new(
            doc_over.revision(),
            vec![TextEdit::replace(
                TextRange::new(mid_pos, mid_pos),
                "\u{0301}",
                "",
            )],
            Selection::caret(mid_pos),
            Selection::caret(mid_pos + 2),
            EditOrigin::TextInput,
            EditTimestamp::default(),
        );
        doc_over.apply_transaction(&tx_over).expect("apply over");
        tracker_over.apply_transaction(2, doc_over.revision(), doc_over.rope(), &tx_over);
        let snap_over = tracker_over.observe(
            2,
            doc_over.revision(),
            doc_over.rope(),
            Selection::caret(0),
            ready,
        );
        assert_eq!(snap_over.retry_after, Some(WORD_COUNT_IDLE_DELAY));
    }

    #[test]
    fn scoped_replace_and_undo_never_mix_word_count_revisions() {
        use super::super::document::Document;
        use super::super::edit::{EditOrigin, EditTimestamp, TextEdit, TextRange};
        use super::super::undo::UndoHistory;

        let source = format!("aa aa\n{}", " ".repeat(70 * 1024));
        let mut doc = Document::from_bytes(source.as_bytes()).expect("load");
        let mut history = UndoHistory::default();
        let mut tracker = WordCountTracker::default();
        let before = Selection::new(0, 5);
        let after = Selection::new(0, 17);
        let start = Instant::now();
        let ready = start + WORD_COUNT_IDLE_DELAY;
        let _ = tracker.observe(1, doc.revision(), doc.rope(), before, start);
        assert_eq!(
            tracker
                .observe(1, doc.revision(), doc.rope(), before, ready)
                .label
                .as_deref(),
            Some("2 of 2 words")
        );

        for undo_early in [true, false] {
            let tx = EditTransaction::new(
                doc.revision(),
                vec![
                    TextEdit::replace(TextRange::new(0, 2), "red blue", "aa"),
                    TextEdit::replace(TextRange::new(3, 5), "red blue", "aa"),
                ],
                before,
                after,
                EditOrigin::Replace,
                EditTimestamp::default(),
            );
            history.record(doc.apply_transaction(&tx).expect("replace both matches"));
            tracker.apply_transaction(1, doc.revision(), doc.rope(), &tx);
            let edited = if undo_early {
                ready
            } else {
                ready + WORD_COUNT_IDLE_DELAY * 2
            };
            let pending = tracker.observe(1, doc.revision(), doc.rope(), after, edited);
            assert_eq!(pending.label.as_deref(), Some("Previously 2 words"));
            assert_eq!(pending.retry_after, Some(WORD_COUNT_IDLE_DELAY));
            let all = Selection::new(doc.rope().len_bytes(), 0);
            let observe = |tracker: &mut WordCountTracker, selection, at| {
                tracker
                    .observe(1, doc.revision(), doc.rope(), selection, at)
                    .label
            };
            assert_eq!(
                observe(&mut tracker, all, edited).as_deref(),
                Some("Previously 2 words")
            );
            let deadline = edited + WORD_COUNT_IDLE_DELAY;
            if undo_early {
                let restored = history.undo(&mut doc).expect("undo").expect("entry");
                assert_eq!(restored.selection(), before);
                assert_eq!(doc.rope().to_string(), source);
                let undo_time = edited + WORD_COUNT_IDLE_DELAY / 2;
                let _ = tracker.observe(1, doc.revision(), doc.rope(), before, undo_time);
                let old_deadline = tracker.observe(1, doc.revision(), doc.rope(), before, deadline);
                assert_eq!(old_deadline.label.as_deref(), Some("Previously 2 words"));
                assert_eq!(old_deadline.retry_after, Some(WORD_COUNT_IDLE_DELAY / 2));
                let settled = tracker.observe(
                    1,
                    doc.revision(),
                    doc.rope(),
                    before,
                    undo_time + WORD_COUNT_IDLE_DELAY,
                );
                assert_eq!(settled.label.as_deref(), Some("2 of 2 words"));
            } else {
                assert_eq!(
                    observe(&mut tracker, after, deadline).as_deref(),
                    Some("4 of 4 words")
                );
                assert_eq!(
                    observe(&mut tracker, all, deadline).as_deref(),
                    Some("4 of 4 words")
                );
            }
        }
    }

    #[test]
    fn tracker_apply_transaction_updates_large_document_immediately() {
        use super::super::document::Document;
        use super::super::edit::{EditOrigin, EditTimestamp, TextEdit, TextRange};

        let large_text = format!(
            "{}alpha beta",
            "a ".repeat(WORD_COUNT_IMMEDIATE_MAX_BYTES / 2)
        );
        let mut doc = Document::from_bytes(large_text.as_bytes()).expect("load");
        let initial_words = count_words_rope(doc.rope());
        let mut tracker = WordCountTracker::default();
        let start = Instant::now();
        let ready_at = start + WORD_COUNT_IDLE_DELAY;

        let first = tracker.observe(1, doc.revision(), doc.rope(), Selection::caret(0), start);
        assert_eq!(first.retry_after, Some(WORD_COUNT_IDLE_DELAY));
        let ready = tracker.observe(1, doc.revision(), doc.rope(), Selection::caret(0), ready_at);
        assert_eq!(
            ready.label.as_deref(),
            Some(format!("{initial_words} words").as_str())
        );

        let apply_single = |doc: &mut Document, start_byte, end_byte, ins: &str, rem: &str| {
            let tx = EditTransaction::new(
                doc.revision(),
                vec![TextEdit::replace(
                    TextRange::new(start_byte, end_byte),
                    ins,
                    rem,
                )],
                Selection::caret(end_byte),
                Selection::caret(start_byte + ins.len()),
                EditOrigin::TextInput,
                EditTimestamp::default(),
            );
            doc.apply_transaction(&tx).expect("apply edit");
            tx
        };

        // Start of file (left = None, right = Some('a')).
        let tx_start = apply_single(&mut doc, 0, 0, "pre", "");
        tracker.apply_transaction(1, doc.revision(), doc.rope(), &tx_start);
        let after_start =
            tracker.observe(1, doc.revision(), doc.rope(), Selection::caret(3), ready_at);
        assert_eq!(after_start.retry_after, None);
        assert_eq!(
            after_start.label.as_deref(),
            Some(format!("{initial_words} words").as_str())
        );

        // Insert "zz" after a space before another space (left = ' ', right = ' ',
        // while char(start_char) and char(start_char + 1) are both 'z').
        let space_pos = doc.rope().len_bytes() - 5;
        let tx_extra_space = apply_single(&mut doc, space_pos, space_pos, " ", "");
        tracker.apply_transaction(1, doc.revision(), doc.rope(), &tx_extra_space);
        let tx_between_spaces = apply_single(&mut doc, space_pos + 1, space_pos + 1, "zz", "");
        tracker.apply_transaction(1, doc.revision(), doc.rope(), &tx_between_spaces);
        let after_between = tracker.observe(
            1,
            doc.revision(),
            doc.rope(),
            Selection::caret(space_pos + 3),
            ready_at,
        );
        assert_eq!(after_between.retry_after, None);
        assert_eq!(
            after_between.label.as_deref(),
            Some(format!("{} words", initial_words + 1).as_str())
        );

        // Middle of file: removing space between 'alpha' and 'zz' joins them.
        let tx_mid = apply_single(&mut doc, space_pos, space_pos + 1, "", " ");
        tracker.apply_transaction(1, doc.revision(), doc.rope(), &tx_mid);
        let after_mid = tracker.observe(
            1,
            doc.revision(),
            doc.rope(),
            Selection::caret(space_pos),
            ready_at,
        );
        assert_eq!(after_mid.retry_after, None);
        assert_eq!(
            after_mid.label.as_deref(),
            Some(format!("{initial_words} words").as_str())
        );

        // End of file (right = None); wrong serial is ignored before valid serial applies.
        let end_pos = doc.rope().len_bytes();
        let tx_end = apply_single(&mut doc, end_pos, end_pos, " gamma", "");
        tracker.apply_transaction(2, doc.revision(), doc.rope(), &tx_end);
        assert_eq!(tracker.total.as_ref().map(|c| c.words), Some(initial_words));
        tracker.apply_transaction(1, doc.revision(), doc.rope(), &tx_end);
        let after_end = tracker.observe(
            1,
            doc.revision(),
            doc.rope(),
            Selection::caret(end_pos + 6),
            ready_at,
        );
        assert_eq!(after_end.retry_after, None);
        assert_eq!(
            after_end.label.as_deref(),
            Some(format!("{} words", initial_words + 1).as_str())
        );
    }

    #[test]
    fn tracker_apply_transaction_respects_immediate_size_threshold() {
        use super::super::document::Document;
        use super::super::edit::{EditOrigin, EditTimestamp, TextEdit, TextRange};

        let large_text = format!("{}alpha", "a ".repeat(WORD_COUNT_IMMEDIATE_MAX_BYTES / 2));
        let mut doc = Document::from_bytes(large_text.as_bytes()).expect("load");
        let initial_words = count_words_rope(doc.rope());
        let mut tracker = WordCountTracker::default();
        let start = Instant::now();

        let _ = tracker.observe(1, doc.revision(), doc.rope(), Selection::caret(0), start);
        let _ = tracker.observe(
            1,
            doc.revision(),
            doc.rope(),
            Selection::caret(0),
            start + WORD_COUNT_IDLE_DELAY,
        );

        let exact_payload = "x".repeat(WORD_COUNT_IMMEDIATE_MAX_BYTES);
        let pos = doc.rope().len_bytes();
        let tx_exact = EditTransaction::new(
            doc.revision(),
            vec![TextEdit::replace(
                TextRange::new(pos, pos),
                &exact_payload,
                "",
            )],
            Selection::caret(pos),
            Selection::caret(pos + exact_payload.len()),
            EditOrigin::Paste,
            EditTimestamp::default(),
        );
        doc.apply_transaction(&tx_exact)
            .expect("exact threshold paste");
        tracker.apply_transaction(1, doc.revision(), doc.rope(), &tx_exact);
        let after_exact = tracker.observe(
            1,
            doc.revision(),
            doc.rope(),
            Selection::caret(pos + exact_payload.len()),
            start + WORD_COUNT_IDLE_DELAY,
        );
        assert_eq!(after_exact.retry_after, None);
        assert_eq!(
            after_exact.label.as_deref(),
            Some(format!("{initial_words} words").as_str())
        );

        let oversized_payload = "y".repeat(WORD_COUNT_IMMEDIATE_MAX_BYTES + 1);
        let pos = doc.rope().len_bytes();
        let tx_over = EditTransaction::new(
            doc.revision(),
            vec![TextEdit::replace(
                TextRange::new(pos, pos),
                &oversized_payload,
                "",
            )],
            Selection::caret(pos),
            Selection::caret(pos + oversized_payload.len()),
            EditOrigin::Paste,
            EditTimestamp::default(),
        );
        doc.apply_transaction(&tx_over).expect("oversized paste");
        tracker.apply_transaction(1, doc.revision(), doc.rope(), &tx_over);
        let after_over = tracker.observe(
            1,
            doc.revision(),
            doc.rope(),
            Selection::caret(pos + oversized_payload.len()),
            start + WORD_COUNT_IDLE_DELAY,
        );
        assert_eq!(after_over.retry_after, Some(WORD_COUNT_IDLE_DELAY));
    }

    #[test]
    fn tracker_apply_transaction_ignores_misaligned_utf8_offsets_without_panicking() {
        use super::super::edit::{EditOrigin, EditTimestamp, TextEdit, TextRange};

        let rope = Rope::from_str("世a");
        let mut tracker = WordCountTracker::default();
        let now = Instant::now();
        let _ = tracker.observe(1, Revision::INITIAL, &rope, Selection::caret(0), now);
        let initial = tracker.total.as_ref().map(|c| c.words);

        // Byte offset 1 splits the 3-byte char '世' (`byte_to_char(1) == 0`).
        let bad_tx = EditTransaction::new(
            Revision::INITIAL,
            vec![TextEdit::replace(TextRange::new(1, 1), "x", "")],
            Selection::caret(1),
            Selection::caret(2),
            EditOrigin::TextInput,
            EditTimestamp::default(),
        );
        tracker.apply_transaction(1, Revision::new(1), &rope, &bad_tx);
        assert_eq!(tracker.total.as_ref().map(|c| c.words), initial);
        assert_eq!(
            tracker.total.as_ref().map(|c| c.revision),
            Some(Revision::INITIAL)
        );

        // Second-character misaligned start_byte (`start_char == 1 > 0`).
        let rope2 = Rope::from_str("a世");
        let _ = tracker.observe(2, Revision::INITIAL, &rope2, Selection::caret(0), now);
        let bad_tx2 = EditTransaction::new(
            Revision::INITIAL,
            vec![TextEdit::replace(TextRange::new(2, 2), "x", "")],
            Selection::caret(2),
            Selection::caret(3),
            EditOrigin::TextInput,
            EditTimestamp::default(),
        );
        tracker.apply_transaction(2, Revision::new(1), &rope2, &bad_tx2);
        assert_eq!(
            tracker.total.as_ref().map(|c| c.revision),
            Some(Revision::INITIAL)
        );

        // Misaligned end_byte_after (`start_byte == 0`, `inserted.len() == 1` inside 3-byte '世').
        let rope3 = Rope::from_str("世");
        let _ = tracker.observe(3, Revision::INITIAL, &rope3, Selection::caret(0), now);
        let bad_tx3 = EditTransaction::new(
            Revision::INITIAL,
            vec![TextEdit::replace(TextRange::new(0, 0), "a", "")],
            Selection::caret(0),
            Selection::caret(1),
            EditOrigin::TextInput,
            EditTimestamp::default(),
        );
        tracker.apply_transaction(3, Revision::new(1), &rope3, &bad_tx3);
        assert_eq!(
            tracker.total.as_ref().map(|c| c.revision),
            Some(Revision::INITIAL)
        );
    }

    #[test]
    fn shortest_delay_and_pending_timers_pick_earliest_deadline() {
        assert_eq!(shortest_delay(None, None), None);
        assert_eq!(
            shortest_delay(Some(Duration::from_millis(50)), None),
            Some(Duration::from_millis(50))
        );
        assert_eq!(
            shortest_delay(None, Some(Duration::from_millis(80))),
            Some(Duration::from_millis(80))
        );
        assert_eq!(
            shortest_delay(
                Some(Duration::from_millis(150)),
                Some(Duration::from_millis(40))
            ),
            Some(Duration::from_millis(40))
        );
        assert_eq!(
            shortest_delay(
                Some(Duration::from_millis(30)),
                Some(Duration::from_millis(140))
            ),
            Some(Duration::from_millis(30))
        );

        let large_text = "alpha beta gamma delta ".repeat(4000);
        let rope = Rope::from_str(&large_text);
        let selection = Selection::new(0, rope.len_bytes() - 8);
        let t0 = Instant::now();
        let rev1 = Revision::new(1);

        // Selection starts 60 ms later than total -> total expires first (140 ms remaining).
        let mut tracker = WordCountTracker {
            pending_total: Some(PendingTotal {
                document_serial: 1,
                revision: rev1,
                since: t0,
            }),
            pending_selection: Some(PendingSelection {
                document_serial: 1,
                revision: rev1,
                range: selection.ordered_range().start()..selection.ordered_range().end(),
                since: t0 + Duration::from_millis(60),
            }),
            ..WordCountTracker::default()
        };
        let observe_at = t0 + Duration::from_millis(60);
        assert_eq!(
            tracker.pending_delay(observe_at),
            Some(WORD_COUNT_IDLE_DELAY.saturating_sub(Duration::from_millis(60)))
        );
        let snapshot = tracker.observe(1, rev1, &rope, selection, observe_at);
        assert_eq!(
            snapshot.retry_after,
            Some(WORD_COUNT_IDLE_DELAY.saturating_sub(Duration::from_millis(60)))
        );

        // Swap so selection started earlier -> selection expires first (120 ms remaining).
        let mut selection_first = WordCountTracker {
            pending_total: Some(PendingTotal {
                document_serial: 1,
                revision: rev1,
                since: t0 + Duration::from_millis(80),
            }),
            pending_selection: Some(PendingSelection {
                document_serial: 1,
                revision: rev1,
                range: selection.ordered_range().start()..selection.ordered_range().end(),
                since: t0,
            }),
            ..WordCountTracker::default()
        };
        assert_eq!(
            selection_first.pending_delay(t0 + Duration::from_millis(80)),
            Some(WORD_COUNT_IDLE_DELAY.saturating_sub(Duration::from_millis(80)))
        );
        let snap2 =
            selection_first.observe(1, rev1, &rope, selection, t0 + Duration::from_millis(80));
        assert_eq!(
            snap2.retry_after,
            Some(WORD_COUNT_IDLE_DELAY.saturating_sub(Duration::from_millis(80)))
        );
    }
}
