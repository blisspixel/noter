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
