//! Latency measurement for M6 Markdown quality analysis, cancellation, and
//! Format Document across 64 KiB and 1 MiB inputs.

use std::hint::black_box;
use std::time::Instant;

use noter::core::edit::Selection;
use noter::core::markdown_quality::{
    CancellationFlag, MarkdownProfile, RuleSet, analyze_quality, format_markdown_document,
};
use noter::core::revision::Revision;

fn build_markdown_sample(target_bytes: usize) -> String {
    let block = concat!(
        "## Section Heading   \n\n\n",
        "Paragraph with **strong**, *emphasis*, ~~strike~~, `code`, and [link](note.md).\n",
        "Hard break line  \ncontinued here.\n\n",
        "- [x] Completed item\n",
        "- [ ] Pending item\n\n",
        "| Key | Value |\n| :--- | ---: |\n| alpha | 1 |\n\n",
        "```rust\nlet preserved = 42;   \n```\n\n"
    );
    let mut out = String::with_capacity(target_bytes + block.len());
    out.push_str("# Document Title\n\n");
    while out.len() < target_bytes {
        out.push_str(block);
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

fn main() {
    if std::env::args().any(|arg| arg == "--sparse") {
        return sparse_format_cases();
    }
    let cancel = CancellationFlag::new();
    for (label, size) in [("64 KiB", 64 * 1024), ("512 KiB", 512 * 1024)] {
        let sample = build_markdown_sample(size);
        let analyze_us = measure_median_us(15, || {
            let result = analyze_quality(
                1,
                Revision::INITIAL,
                &sample,
                MarkdownProfile::PortableGfm,
                RuleSet::all(),
                &cancel,
            )
            .expect("analysis should succeed");
            black_box(result.diagnostics().len());
        });
        let format_us = measure_median_us(7, || {
            let result = format_markdown_document(
                1,
                Revision::INITIAL,
                &sample,
                MarkdownProfile::PortableGfm,
                RuleSet::all(),
                Selection::caret(0),
                &cancel,
            )
            .expect("format should succeed");
            black_box(result);
        });
        println!(
            "{label:>7}: analyze median {analyze_us:9.1} us, format+semantic-verify median {format_us:9.1} us"
        );
    }

    let cancelled = CancellationFlag::new();
    cancelled.cancel();
    let sample_1m = build_markdown_sample(1024 * 1024);
    let cancel_us = measure_median_us(50, || {
        let res = analyze_quality(
            1,
            Revision::INITIAL,
            &sample_1m,
            MarkdownProfile::PortableGfm,
            RuleSet::all(),
            &cancelled,
        );
        black_box(res.is_err());
    });
    println!("  1 MiB: pre-cancelled reject median {cancel_us:7.2} us");
}

// Opt in so workspace all-target tests do not time 945 formatting operations.
fn sparse_format_cases() {
    for lines in [16, 1024, 16_380] {
        let middle = ("x".repeat(63) + "\n").repeat(lines);
        measure_format(
            "repeated",
            &format!("first \n{middle}last \n"),
            &format!("first\n{middle}last\n"),
        );
    }
    for count in [2, 8, 32, 1024] {
        let mut seed = 163_u32;
        let mut source = String::new();
        let mut expected = String::new();
        for index in 0..1024 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let line = format!("{seed:08x}{}", "x".repeat(55));
            source.push_str(&line);
            if index % (1024 / count) == 0 {
                source.push(' ');
            }
            source.push('\n');
            expected.push_str(&line);
            expected.push('\n');
        }
        measure_format(&format!("seed-{count}"), &source, &expected);
    }
    let clean = ("x".repeat(63) + "\n").repeat(1024);
    measure_format(
        "adjacent",
        &format!("{clean}last "),
        &format!("{clean}last\n"),
    );
    measure_format("unchanged", &clean, &clean);
}

fn measure_format(label: &str, source: &str, expected: &str) {
    use noter::core::{document::Document, markdown_quality::FormatOutcome, undo::UndoHistory};
    let selection = Selection::new(source.len(), 0);
    let mut proposal_ns = Vec::with_capacity(100);
    let mut apply_ns = Vec::with_capacity(100);
    let mut retained = 0;
    let mut edits = 0;
    for trial in 0..105 {
        let mut doc = Document::from_bytes(source.as_bytes()).unwrap();
        let mut history = UndoHistory::default();
        let start = Instant::now();
        let result = format_markdown_document(
            1,
            Revision::INITIAL,
            source,
            MarkdownProfile::PortableGfm,
            RuleSet::all(),
            selection,
            &CancellationFlag::new(),
        )
        .unwrap();
        let elapsed = start.elapsed().as_nanos();
        if trial >= 5 {
            proposal_ns.push(elapsed);
        }
        let FormatOutcome::Proposed(proposal) = result else {
            assert_eq!(source, expected);
            continue;
        };
        assert_eq!(proposal.formatted_source(), expected);
        let tx = proposal.transaction();
        retained = tx.retained_bytes();
        edits = tx.edits().len();
        let start = Instant::now();
        history.record(doc.apply_transaction(tx).unwrap());
        let elapsed = start.elapsed().as_nanos();
        if trial >= 5 {
            apply_ns.push(elapsed);
        }
        assert_eq!(doc.to_bytes(), expected.as_bytes());
        assert_eq!(
            history.undo(&mut doc).unwrap().unwrap().selection(),
            selection
        );
        assert_eq!(doc.to_bytes(), source.as_bytes());
        history.redo(&mut doc).unwrap().unwrap();
        assert_eq!(doc.to_bytes(), expected.as_bytes());
    }
    proposal_ns.sort_unstable();
    apply_ns.sort_unstable();
    println!(
        "{label} input={} edits={edits} retained={retained} proposal_p95_ns={} apply_p95_ns={:?}",
        source.len(),
        proposal_ns[94],
        apply_ns.get(94)
    );
}
