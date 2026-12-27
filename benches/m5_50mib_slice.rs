//! M5 vertical-slice benchmark: measures rope-backed viewport projection,
//! bounded visible-window accessibility run generation, core edits and literal Find across
//! 1 MiB, 8 MiB, and 50 MiB documents (prose, short-lines, and single long-line).

use std::hint::black_box;
use std::time::Instant;

use noter::core::document::Document;
use noter::core::edit::{
    EditOrigin, EditTimestamp, EditTransaction, Selection, TextEdit, TextRange,
};
use noter::core::search::{LiteralSearch, MatchCase, SearchDirection};
use noter::core::viewport::{
    DEFAULT_HORIZONTAL_WINDOW_BYTES, ViewportSlice, ViewportSpec, line_col_to_source_byte,
};

fn build_repeated(pattern: &str, target_bytes: usize) -> String {
    let mut out = String::with_capacity(target_bytes + pattern.len());
    while out.len() < target_bytes {
        out.push_str(pattern);
    }
    out.truncate(target_bytes);
    while !out.is_char_boundary(out.len()) {
        out.pop();
    }
    out
}

fn measure_median_us(iterations: usize, mut f: impl FnMut()) -> f64 {
    let mut samples = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let start = Instant::now();
        f();
        samples.push(start.elapsed().as_secs_f64() * 1_000_000.0);
    }
    samples.sort_by(f64::total_cmp);
    samples[samples.len() / 2]
}

fn bench_profile(label: &str, source: &str) {
    let mut doc = Document::from_bytes(source.as_bytes()).expect("document");
    let total_lines = doc.rope().len_lines();
    let mid_line = total_lines / 2;
    let spec = ViewportSpec {
        first_visible_line: mid_line,
        visible_lines: 40,
        overscan_lines: 4,
        horizontal_byte_offset: if total_lines <= 2 {
            source.len() / 2
        } else {
            0
        },
        horizontal_max_bytes: DEFAULT_HORIZONTAL_WINDOW_BYTES,
    };

    let mut run_count = 0_usize;
    let project_us = measure_median_us(31, || {
        let slice = ViewportSlice::project(1, doc.revision(), doc.rope(), spec);
        let runs = slice.accessible_runs();
        run_count = runs.len();
        black_box(runs);
    });

    let edit_byte = line_col_to_source_byte(doc.rope(), mid_line, 0).expect("mid byte");
    let insert_and_project_us = measure_median_us(31, || {
        let tx = EditTransaction::new(
            doc.revision(),
            vec![TextEdit::replace(
                TextRange::new(edit_byte, edit_byte),
                "a",
                "",
            )],
            Selection::caret(edit_byte),
            Selection::caret(edit_byte + 1),
            EditOrigin::TextInput,
            EditTimestamp::default(),
        );
        let _ = doc.apply_transaction(&tx).expect("apply insert");
        let slice = ViewportSlice::project(1, doc.revision(), doc.rope(), spec);
        let runs = slice.accessible_runs();
        black_box(runs);
    });

    println!(
        "{label:<22}: project+a11y {project_us:7.1} us | insert+project+a11y {insert_and_project_us:7.1} us | a11y runs={run_count}"
    );
}

// Compare the old TUI snapshot and streaming paths with the same precompiled
// folded query and exact totals. Include snapshot creation in the old path.
fn bench_find(label: &str, bytes: usize) {
    let mut source = build_repeated("A short line of Markdown.\r\n", bytes);
    source.replace_range(bytes - "\u{212A}elvin".len().., "\u{212A}elvin");
    let rope = ropey::Rope::from_str(&source);
    let search = LiteralSearch::new("kelvin", MatchCase::Insensitive).expect("valid literal");
    let expected = search.navigate(&source, 1, SearchDirection::Next);
    assert_eq!(expected.expect("late match").range().end(), bytes);
    let snapshot_us = measure_median_us(11, || {
        let text = black_box(&rope).to_string();
        assert_eq!(search.navigate(&text, 1, SearchDirection::Next), expected);
    });
    let streaming_us = measure_median_us(11, || {
        let slice = black_box(&rope).slice(..);
        assert_eq!(
            search.navigate_rope(slice, 1, SearchDirection::Next),
            expected
        );
    });
    println!("{label} Find: snapshot {snapshot_us:.1} us | streaming {streaming_us:.1} us");
}

// The desktop keeps a contiguous source mirror. Compare its former count +
// navigation path with building checkpoints, then reuse the same query and
// revision for a warm navigation in each implementation.
fn bench_desktop_find(label: &str, source: &str, query: &str) {
    let search = LiteralSearch::new(query, MatchCase::Insensitive).expect("valid literal");
    let position = source.len() / 2;
    let expected = search.navigate(source, position, SearchDirection::Next);
    let count = expected.map_or(0, noter::core::search::SearchNavigation::match_count);
    let index = search.index(source);
    assert_eq!(index.match_count(), count);
    let baseline = measure_median_us(31, || {
        assert_eq!(search.match_count(black_box(source)), count);
        assert_eq!(
            search.navigate(black_box(source), position, SearchDirection::Next),
            expected
        );
    });
    let build = measure_median_us(31, || {
        let fresh = search.index(black_box(source));
        assert_eq!(
            fresh.navigate(source, position, SearchDirection::Next),
            expected
        );
    });
    let rescan = measure_median_us(31, || {
        assert_eq!(
            search.navigate(black_box(source), position, SearchDirection::Next),
            expected
        );
    });
    // A cached miss can finish within one timer tick. Batch warm lookups
    // and report their median per-call cost.
    let batch = 64;
    let reuse = measure_median_us(31, || {
        for _ in 0..batch {
            assert_eq!(
                black_box(&index).navigate(black_box(source), position, SearchDirection::Next),
                expected
            );
        }
    }) / f64::from(batch);
    println!(
        "{label} desktop Find ({count} matches): first {baseline:.3}/{build:.3} us | repeat {rescan:.3}/{reuse:.3} us"
    );
}

fn main() {
    let prose_line =
        "Noter keeps ordinary plain text and Markdown files local, fast, and byte-exact.\n";
    let short_line = "short\n";
    let long_chunk = "abcdefghij0123456789";

    for (size_label, bytes) in [
        ("1 MiB", 1024 * 1024),
        ("8 MiB", 8 * 1024 * 1024),
        ("50 MiB", 50 * 1024 * 1024),
    ] {
        bench_find(size_label, bytes);
        if bytes <= 8 * 1024 * 1024 {
            let prose = build_repeated(prose_line, bytes);
            bench_desktop_find(size_label, &prose, "Markdown");
            bench_desktop_find(size_label, &prose, "absent");
        }
        bench_profile(
            &format!("{size_label} prose"),
            &build_repeated(prose_line, bytes),
        );
        bench_profile(
            &format!("{size_label} short-lines"),
            &build_repeated(short_line, bytes),
        );
        bench_profile(
            &format!("{size_label} long-line"),
            &build_repeated(long_chunk, bytes),
        );
    }
}
