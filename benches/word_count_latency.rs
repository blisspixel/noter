//! Keystroke-path and idle-scan cost of status-bar word counting.
//!
//! Run with `cargo bench --locked --bench word_count_latency`. Verifies that
//! keystroke-path observation on the 8 MiB editing limit stays O(1) while idle
//! scans run off the keystroke path.

use std::hint::black_box;
use std::time::{Duration, Instant};

use noter::core::document::Document;
use noter::core::edit::{
    EditOrigin, EditTimestamp, EditTransaction, Selection, TextEdit, TextRange,
};
use noter::core::word_count::{WORD_COUNT_IDLE_DELAY, WordCountTracker, count_words_rope};

const KEYSTROKE_SAMPLES: usize = 200;
const SCAN_SAMPLES: usize = 10;

fn main() {
    let line = "The quick brown fox jumps over the lazy dog. 素早い茶色の狐。\r\n";
    for mebibytes in [1usize, 8] {
        let bytes = mebibytes << 20;
        let source = line.repeat(bytes / line.len());
        let mut document = Document::from_bytes(source.as_bytes()).expect("corpus loads");
        let mut tracker = WordCountTracker::default();
        let base_time = Instant::now();

        // Warm up idle count once so the tracker holds a prior count.
        let _ = tracker.observe(
            1,
            document.revision(),
            document.rope(),
            Selection::caret(0),
            base_time,
        );
        let ready = tracker.observe(
            1,
            document.revision(),
            document.rope(),
            Selection::caret(0),
            base_time + WORD_COUNT_IDLE_DELAY,
        );
        assert!(ready.label.is_some());

        // Measure keystroke-path observe overhead across consecutive edits.
        let mut keystroke_times = Vec::with_capacity(KEYSTROKE_SAMPLES);
        let mut offset = source.len() / 2;
        while !source.is_char_boundary(offset) {
            offset += 1;
        }
        for step in 0..KEYSTROKE_SAMPLES {
            let tx = EditTransaction::new(
                document.revision(),
                vec![TextEdit::replace(TextRange::new(offset, offset), "a", "")],
                Selection::caret(offset),
                Selection::caret(offset + 1),
                EditOrigin::TextInput,
                EditTimestamp::default(),
            );
            document.apply_transaction(&tx).expect("edit applies");
            offset += 1;
            let now = base_time + WORD_COUNT_IDLE_DELAY + Duration::from_millis((step as u64) + 1);
            let started = Instant::now();
            let snapshot = tracker.observe(
                1,
                document.revision(),
                document.rope(),
                Selection::caret(offset),
                now,
            );
            keystroke_times.push(started.elapsed());
            assert!(snapshot.retry_after.is_some());
            black_box(snapshot);
        }
        keystroke_times.sort_unstable();

        // Measure full idle rope scan cost.
        let mut scan_times = Vec::with_capacity(SCAN_SAMPLES);
        for _ in 0..SCAN_SAMPLES {
            let started = Instant::now();
            let words = count_words_rope(black_box(document.rope()));
            scan_times.push(started.elapsed());
            black_box(words);
        }
        scan_times.sort_unstable();

        println!(
            "{mebibytes:>2} MiB: keystroke observe median {:>6.2} us (max {:>6.2} us); idle rope scan median {:>6.2} ms",
            keystroke_times[KEYSTROKE_SAMPLES / 2].as_secs_f64() * 1e6,
            keystroke_times[KEYSTROKE_SAMPLES - 1].as_secs_f64() * 1e6,
            scan_times[SCAN_SAMPLES / 2].as_secs_f64() * 1e3,
        );
    }
}
