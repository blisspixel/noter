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

use super::edit::Selection;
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

        let total_words = self.total.as_ref().map(|cached| cached.words);
        let selected_words = self.selection_words_for(document_serial, revision, rope, selection);
        let label = total_words.map(|total| format_word_count(total, selected_words));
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
        assert_eq!(editing.label.as_deref(), Some("32771 words"));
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
        assert_eq!(sel_pending.label.as_deref(), Some("32771 words"));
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
        assert_eq!(different_rev.label.as_deref(), Some("32771 words"));
        assert_eq!(different_rev.retry_after, Some(WORD_COUNT_IDLE_DELAY));
    }
}
