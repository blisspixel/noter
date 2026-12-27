//! Keystroke-path, incremental UAX #29 update, adversarial fallback, and
//! idle-scan cost of status-bar word counting.
//!
//! Run with `cargo bench --locked --bench word_count_latency`. Verifies that
//! keystroke-path incremental updates stay bounded on 1 MiB and 8 MiB files,
//! while adversarial unbroken runs beyond the context bound defer cleanly off
//! the keystroke path and report their fallback extent separately.

use std::hint::black_box;
use std::time::{Duration, Instant};

use noter::core::document::Document;
use noter::core::edit::{
    EditOrigin, EditTimestamp, EditTransaction, Selection, TextEdit, TextRange,
};
use noter::core::word_count::{
    WORD_COUNT_IDLE_DELAY, WORD_COUNT_INCREMENTAL_CONTEXT_MAX_BYTES, WordCountTracker,
    count_words_rope,
};

const KEYSTROKE_SAMPLES: usize = 200;
const ADVERSARIAL_SAMPLES: usize = 20;
const SCAN_SAMPLES: usize = 10;

fn bench_prose_incremental(mebibytes: usize) {
    let line = "The quick brown fox jumps over the lazy dog. 素早い茶色の狐。\r\n";
    let bytes = mebibytes << 20;
    let source = line.repeat(bytes / line.len());
    let mut document = Document::from_bytes(source.as_bytes()).expect("corpus loads");
    let mut tracker = WordCountTracker::default();
    let base_time = Instant::now();

    // Warm up idle count once so the tracker holds a cached baseline.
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
        tracker.apply_transaction(1, document.revision(), document.rope(), &tx);
        let snapshot = tracker.observe(
            1,
            document.revision(),
            document.rope(),
            Selection::caret(offset),
            now,
        );
        keystroke_times.push(started.elapsed());
        assert_eq!(snapshot.retry_after, None);
        black_box(snapshot);
    }
    keystroke_times.sort_unstable();

    let mut scan_times = Vec::with_capacity(SCAN_SAMPLES);
    for _ in 0..SCAN_SAMPLES {
        let started = Instant::now();
        let words = count_words_rope(black_box(document.rope()));
        scan_times.push(started.elapsed());
        black_box(words);
    }
    scan_times.sort_unstable();

    println!(
        "{mebibytes:>2} MiB prose: incremental+observe median {:>6.2} us (max {:>6.2} us); idle rope scan median {:>6.2} ms",
        keystroke_times[KEYSTROKE_SAMPLES / 2].as_secs_f64() * 1e6,
        keystroke_times[KEYSTROKE_SAMPLES - 1].as_secs_f64() * 1e6,
        scan_times[SCAN_SAMPLES / 2].as_secs_f64() * 1e3,
    );
}

fn bench_adversarial_fallback() {
    // Measure worst-case adversarial tail (dense unbroken combining/ZWJ/RI sequence
    // exceeding WORD_COUNT_INCREMENTAL_CONTEXT_MAX_BYTES on both sides) separately.
    let unit = "\u{0301}\u{200D}\u{1F1FA}\u{1F1F8}";
    let half_run = unit.repeat((WORD_COUNT_INCREMENTAL_CONTEXT_MAX_BYTES * 2) / unit.len() + 4);
    let adversarial = format!("a{half_run}{half_run}b");
    let mut adv_doc = Document::from_bytes(adversarial.as_bytes()).expect("adversarial loads");
    let mut adv_tracker = WordCountTracker::default();
    let t0 = Instant::now();
    let _ = adv_tracker.observe(
        2,
        adv_doc.revision(),
        adv_doc.rope(),
        Selection::caret(0),
        t0,
    );
    let _ = adv_tracker.observe(
        2,
        adv_doc.revision(),
        adv_doc.rope(),
        Selection::caret(0),
        t0 + WORD_COUNT_IDLE_DELAY,
    );

    let mut adv_times = Vec::with_capacity(ADVERSARIAL_SAMPLES);
    for step in 0..ADVERSARIAL_SAMPLES {
        let mid_char = adv_doc.rope().len_chars() / 2;
        let mid_byte = adv_doc.rope().char_to_byte(mid_char);
        let tx = EditTransaction::new(
            adv_doc.revision(),
            vec![TextEdit::replace(
                TextRange::new(mid_byte, mid_byte),
                "\u{0301}",
                "",
            )],
            Selection::caret(mid_byte),
            Selection::caret(mid_byte + '\u{0301}'.len_utf8()),
            EditOrigin::TextInput,
            EditTimestamp::default(),
        );
        adv_doc.apply_transaction(&tx).expect("adv edit applies");
        let now = t0 + WORD_COUNT_IDLE_DELAY + Duration::from_millis((step as u64) + 1);
        let started = Instant::now();
        adv_tracker.apply_transaction(2, adv_doc.revision(), adv_doc.rope(), &tx);
        let snapshot = adv_tracker.observe(
            2,
            adv_doc.revision(),
            adv_doc.rope(),
            Selection::caret(mid_byte),
            now,
        );
        adv_times.push(started.elapsed());
        assert_eq!(snapshot.retry_after, Some(WORD_COUNT_IDLE_DELAY));
        black_box(snapshot);
    }
    adv_times.sort_unstable();
    println!(
        "adversarial unbroken ({} B context bound): fallback median {:>6.2} us (max {:>6.2} us)",
        WORD_COUNT_INCREMENTAL_CONTEXT_MAX_BYTES,
        adv_times[ADVERSARIAL_SAMPLES / 2].as_secs_f64() * 1e6,
        adv_times[ADVERSARIAL_SAMPLES - 1].as_secs_f64() * 1e6,
    );
}

fn bench_unbroken_idle_scan(bytes: usize) {
    let rope = ropey::Rope::from_str(&"a".repeat(bytes));
    let mut elapsed = [Duration::ZERO; 5];
    for sample in &mut elapsed {
        let start = Instant::now();
        assert_eq!(black_box(count_words_rope(&rope)), 1);
        *sample = start.elapsed();
    }
    elapsed.sort_unstable();
    println!("unbroken {bytes} B: idle count median {:?}", elapsed[2]);
}

fn main() {
    for bytes in [65_536, 262_144, 1_048_576] {
        bench_unbroken_idle_scan(bytes);
    }
    for mebibytes in [1usize, 8] {
        bench_prose_incremental(mebibytes);
    }
    bench_adversarial_fallback();
}
