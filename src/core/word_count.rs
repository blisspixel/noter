//! Shared Unicode word counting and idle-deferred status tracking.
//!
//! Both the desktop window and the terminal editor count words with the same
//! rules so their status bars agree on every document and selection:
//!
//! - Contiguous runs of alphanumeric characters (`char::is_alphanumeric`)
//!   separated by any non-alphanumeric character each count as one word.
//! - Each CJK ideograph counts as one word on its own and terminates any
//!   preceding alphanumeric run.
//! - In Markdown Mode, word count measures the exact source text.
//!
//! Documents up to [`crate::core::word_count::WORD_COUNT_IMMEDIATE_MAX_BYTES`]
//! update synchronously. Larger documents defer full scans until typing pauses
//! for [`crate::core::word_count::WORD_COUNT_IDLE_DELAY`] so keystrokes stay
//! off the scan path.

use std::ops::Range;
use std::time::{Duration, Instant};

use ropey::Rope;

use super::edit::{EditTransaction, Selection};
use super::revision::Revision;

/// Maximum byte length counted synchronously on the edit path.
pub const WORD_COUNT_IMMEDIATE_MAX_BYTES: usize = 64 * 1024;

/// Idle interval before recounting documents or selections larger than
/// [`WORD_COUNT_IMMEDIATE_MAX_BYTES`].
pub const WORD_COUNT_IDLE_DELAY: Duration = Duration::from_millis(200);

/// Returns `true` when `ch` is a Unicode CJK ideograph that counts as its own word.
#[must_use]
pub const fn is_cjk_ideograph(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3005
            | 0x3007
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x2_0000..=0x2_A6DF
            | 0x2_A700..=0x2_EE5D
            | 0x2_F800..=0x2_FA1F
            | 0x3_0000..=0x3_347F
    )
}

/// Streaming word counter shared across `&str` and chunked `Rope` traversal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct WordCounter {
    words: usize,
    in_word: bool,
}

impl WordCounter {
    fn push_str(&mut self, chunk: &str) {
        for ch in chunk.chars() {
            if is_cjk_ideograph(ch) {
                self.words += 1;
                self.in_word = false;
            } else if ch.is_alphanumeric() {
                if !self.in_word {
                    self.words += 1;
                    self.in_word = true;
                }
            } else {
                self.in_word = false;
            }
        }
    }

    const fn finish(self) -> usize {
        self.words
    }
}

/// Returns `true` when `ch` joins an adjacent non-CJK alphanumeric scalar into
/// one word run.
fn is_joining_word_scalar(ch: char) -> bool {
    ch.is_alphanumeric() && !is_cjk_ideograph(ch)
}

fn boundary_join(left: Option<char>, right: Option<char>) -> usize {
    usize::from(
        left.is_some_and(is_joining_word_scalar) && right.is_some_and(is_joining_word_scalar),
    )
}

fn segment_word_delta(left: Option<char>, segment: &str, right: Option<char>) -> (usize, usize) {
    if segment.is_empty() {
        (0, boundary_join(left, right))
    } else {
        (
            count_words_str(segment),
            boundary_join(left, segment.chars().next())
                + boundary_join(segment.chars().next_back(), right),
        )
    }
}

/// Updates an existing word count in `O(|removed| + |inserted|)` time when a
/// single edit replaces `removed` with `inserted` between `left_neighbor` and
/// `right_neighbor`.
///
/// Exact identity: `c(X M' Z) = c(X M Z) - phi(M) + phi(M')`, where
/// `phi(M) = c(M) - j(X, M) - j(M, Z)` for nonempty `M` and `phi("") = -j(X, Z)`.
#[must_use]
pub fn count_words_after_edit(
    previous_count: usize,
    left_neighbor: Option<char>,
    removed: &str,
    inserted: &str,
    right_neighbor: Option<char>,
) -> usize {
    let (add_rem, sub_rem) = segment_word_delta(left_neighbor, removed, right_neighbor);
    let (add_ins, sub_ins) = segment_word_delta(left_neighbor, inserted, right_neighbor);
    previous_count
        .saturating_add(sub_rem)
        .saturating_add(add_ins)
        .saturating_sub(add_rem)
        .saturating_sub(sub_ins)
}

/// Counts words in a string slice using Noter's shared word rules.
#[must_use]
pub fn count_words_str(text: &str) -> usize {
    let mut counter = WordCounter::default();
    counter.push_str(text);
    counter.finish()
}

/// Counts words in a rope without materializing a contiguous copy.
#[must_use]
pub fn count_words_rope(rope: &Rope) -> usize {
    let mut counter = WordCounter::default();
    for chunk in rope.chunks() {
        counter.push_str(chunk);
    }
    counter.finish()
}

/// Counts words in a valid UTF-8 byte range of a rope without allocating.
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
    let mut counter = WordCounter::default();
    for chunk in rope.slice(start_char..end_char).chunks() {
        counter.push_str(chunk);
    }
    counter.finish()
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
        total_delay.or(selection_delay)
    }

    /// Advances a cached total word count in `O(|edit|)` time after a single-edit
    /// [`EditTransaction`] has been applied to `rope`.
    ///
    /// When the tracker already holds the exact total for `(document_serial,
    /// transaction.base_revision())` and the edit payload is within
    /// [`WORD_COUNT_IMMEDIATE_MAX_BYTES`], this updates the cached count
    /// immediately so large documents avoid a 200 ms deferred full-rope scan.
    /// Multi-edit transactions, oversized edits, or uncached revisions leave
    /// the cache untouched so [`Self::observe`] falls back cleanly.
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
        let left_neighbor = if start_byte == 0 {
            None
        } else {
            let start_char = rope.byte_to_char(start_byte);
            if rope.char_to_byte(start_char) != start_byte {
                return;
            }
            Some(rope.char(start_char - 1))
        };
        let right_neighbor = if end_byte_after == rope.len_bytes() {
            None
        } else {
            let end_char = rope.byte_to_char(end_byte_after);
            if rope.char_to_byte(end_char) != end_byte_after {
                return;
            }
            Some(rope.char(end_char))
        };
        cached.words = count_words_after_edit(
            cached.words,
            left_neighbor,
            edit.removed(),
            edit.inserted(),
            right_neighbor,
        );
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
        let retry_after = total_delay.or(selection_delay);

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cjk_ideograph_boundaries_are_exact() {
        let ranges = [
            (0x3005_u32, 0x3005_u32),
            (0x3007, 0x3007),
            (0x3400, 0x4DBF),
            (0x4E00, 0x9FFF),
            (0xF900, 0xFAFF),
            (0x2_0000, 0x2_A6DF),
            (0x2_A700, 0x2_EE5D),
            (0x2_F800, 0x2_FA1F),
            (0x3_0000, 0x3_347F),
        ];
        for (start, end) in ranges {
            let first = char::from_u32(start).expect("range start is a valid char");
            let last = char::from_u32(end).expect("range end is a valid char");
            assert!(is_cjk_ideograph(first), "{start:#x} should be CJK");
            assert!(is_cjk_ideograph(last), "{end:#x} should be CJK");
            if let Some(before) = char::from_u32(start - 1) {
                assert!(
                    !is_cjk_ideograph(before),
                    "{:#x} before range must not be CJK",
                    start - 1
                );
            }
            if let Some(after) = char::from_u32(end + 1) {
                assert!(
                    !is_cjk_ideograph(after),
                    "{:#x} after range must not be CJK",
                    end + 1
                );
            }
        }
        assert!(!is_cjk_ideograph('a'));
        assert!(!is_cjk_ideograph('あ'));
        assert!(!is_cjk_ideograph('한'));
    }

    #[test]
    fn counts_latin_cjk_mixed_scripts_and_markdown_source() {
        assert_eq!(count_words_str(""), 0);
        assert_eq!(count_words_str("   \n\t --- !!! "), 0);
        assert_eq!(count_words_str("hello"), 1);
        assert_eq!(count_words_str("hello, world! 2026"), 3);
        assert_eq!(count_words_str("café naïve résumé"), 3);
        assert_eq!(count_words_str("Привет мир"), 2);
        assert_eq!(count_words_str("مرحبا بالعالم"), 2);
        // Each CJK ideograph is counted as one word, including adjacent to Latin.
        assert_eq!(count_words_str("日本語"), 3);
        assert_eq!(count_words_str("hello世界world"), 4);
        assert_eq!(count_words_str("素早い茶色の狐。"), 7);
        // Markdown source counts alphanumeric runs and CJK ideographs in source text.
        assert_eq!(
            count_words_str(
                "# Heading 1\n\n**Bold** and `inline_code` with [a link](https://example.com)."
            ),
            12
        );
    }

    #[test]
    fn rope_and_chunked_word_counts_match_string_counts_across_splits() {
        let sample =
            "alpha beta-gamma hello世界world 素早い茶色の狐 # Heading **bold** 123\n".repeat(120);
        let rope = Rope::from_str(&sample);
        assert_eq!(count_words_rope(&rope), count_words_str(&sample));

        // Verify chunk boundary splitting inside a Latin word and adjacent to CJK.
        let phrase = "hello世界world";
        for split in 0..=phrase.len() {
            if !phrase.is_char_boundary(split) {
                continue;
            }
            let mut counter = WordCounter::default();
            counter.push_str(&phrase[..split]);
            counter.push_str(&phrase[split..]);
            assert_eq!(counter.finish(), 4, "split at byte {split}");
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
    fn incremental_word_count_matches_full_scan_across_ten_thousand_random_edits() {
        let mut text = String::from("hello world café 世 𮯰 々 〇 123_456");
        let mut count = count_words_str(&text);
        let alphabet = [
            "a",
            "b",
            "7",
            " ",
            "\n",
            "_",
            ".",
            "é",
            "世",
            "\u{2EBF0}",
            "\u{323B0}",
            "\u{3005}",
            "\u{3007}",
            "ab cd",
            "",
        ];
        let mut rng: u64 = 0x1234_5678_9ABC_DEF0;
        let next_rand = |state: &mut u64| -> usize {
            *state ^= *state << 13;
            *state ^= *state >> 7;
            *state ^= *state << 17;
            usize::try_from(*state).unwrap_or(0)
        };

        for step in 0..10_000 {
            let boundaries: Vec<usize> = text
                .char_indices()
                .map(|(idx, _)| idx)
                .chain(std::iter::once(text.len()))
                .collect();
            let i = next_rand(&mut rng) % boundaries.len();
            let j = next_rand(&mut rng) % boundaries.len();
            let (start, end) = if i <= j {
                (boundaries[i], boundaries[j])
            } else {
                (boundaries[j], boundaries[i])
            };
            let inserted = if text.len() > 200 {
                ""
            } else {
                alphabet[next_rand(&mut rng) % alphabet.len()]
            };
            let left = text[..start].chars().next_back();
            let right = text[end..].chars().next();
            let removed = text[start..end].to_owned();

            count = count_words_after_edit(count, left, &removed, inserted, right);
            text.replace_range(start..end, inserted);

            assert_eq!(
                count,
                count_words_str(&text),
                "incremental word count mismatch at step {step} for text={text:?}"
            );
        }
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
}
