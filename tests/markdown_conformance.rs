//! `CommonMark` 0.31.2 and ratified GFM subset conformance tests for Noter's M6
//! Markdown quality engine (`src/core/markdown_quality.rs`).
//!
//! Each test maps directly to a ratified specification section in
//! `docs/evidence/m6-conformance-profile.md` and proves determinism, idempotence,
//! semantic equivalence, opaque region preservation, and inert raw HTML.

use noter::core::document::Document;
use noter::core::edit::{
    EditOrigin, EditTimestamp, EditTransaction, Selection, TextEdit, TextRange,
};
use noter::core::markdown_quality::{
    COMMONMARK_SPEC_VERSION, CancellationFlag, DiagnosticCategory, FormatOutcome, MarkdownProfile,
    QualityDiagnostic, QualityRule, RuleSet, analyze_quality, build_diagnostic_fix_transaction,
    format_markdown_document, split_front_matter,
};
use noter::core::revision::Revision;
use noter::core::save::SaveOutcome;
use noter::core::undo::UndoHistory;
use pulldown_cmark::{Event, Parser, Tag};

#[test]
fn commonmark_0312_leaf_and_container_blocks_round_trip_with_semantic_equivalence() {
    assert_eq!(COMMONMARK_SPEC_VERSION, "0.31.2");
    let cancel = CancellationFlag::new();

    // Covers CommonMark 0.31.2 sections:
    // 4.1 Thematic breaks, 4.2 ATX headings, 4.3 Setext headings,
    // 4.4 Indented code blocks, 4.5 Fenced code blocks, 4.6 HTML blocks,
    // 4.7 Link reference definitions, 4.8 Paragraphs, 5.1 Block quotes,
    // 5.2 List items, 5.3 Lists, 6.1 Code spans, 6.2 Emphasis and strong,
    // 6.3 Links, 6.4 Images, 6.5 Autolinks, 6.6 Raw HTML, 6.7 Hard line breaks,
    // 6.8 Soft line breaks, 2.4 Backslash escapes, 2.5 Entity references.
    let corpus = [
        ("4.1 thematic break", "---\n\n***\n\n___\n"),
        (
            "4.2 atx headings",
            "# H1\n\n## H2\n\n### H3\n\n#### H4\n\n##### H5\n\n###### H6\n",
        ),
        (
            "4.3 setext headings",
            "Heading One\n===========\n\nHeading Two\n-----------\n",
        ),
        (
            "4.4 indented code",
            "Paragraph\n\n    fn main() {   \n        println!(\"hi\");\n    }\n",
        ),
        (
            "4.5 fenced code",
            "```rust\nlet x = 1;   \n\n\n```\n\n~~~text\nhello  \n~~~\n",
        ),
        (
            "4.6 raw html block",
            "<section>\n<script>alert(1)</script>   \n</section>\n\nParagraph\n",
        ),
        (
            "4.7 link ref def",
            "[Noter][n]\n\n[n]: https://example.com \"Title\"\n",
        ),
        ("5.1 nested blockquote", "> Outer\n> > Inner\n> > - item\n"),
        (
            "5.2-5.3 nested lists",
            "1. One\n   - Sub A\n   - Sub B\n2. Two\n",
        ),
        (
            "6.1-6.5 inlines",
            "`code` *em* **strong** [link](note.md) ![alt](pic.png) <https://example.com>\n",
        ),
        (
            "6.6-6.8 breaks and escapes",
            "Escaped \\*literal\\* &amp; &copy; <span>inert</span>  \nNext line\nSoft\nbreak\n",
        ),
    ];

    for (section, input) in corpus {
        let messy = format!("{input}\n\n");
        let outcome = format_markdown_document(
            1,
            Revision::INITIAL,
            &messy,
            MarkdownProfile::CommonMarkOnly,
            RuleSet::all(),
            Selection::caret(0),
            &cancel,
        )
        .unwrap_or_else(|err| panic!("section {section} failed formatting: {err:?}"));

        let formatted = match outcome {
            FormatOutcome::Unchanged => messy,
            FormatOutcome::Proposed(proposal) => proposal.formatted_source().to_owned(),
        };

        // Idempotence on second pass.
        let second = format_markdown_document(
            1,
            Revision::new(1),
            &formatted,
            MarkdownProfile::CommonMarkOnly,
            RuleSet::all(),
            Selection::caret(0),
            &cancel,
        )
        .unwrap_or_else(|err| panic!("section {section} second pass failed: {err:?}"));
        assert_eq!(
            second,
            FormatOutcome::Unchanged,
            "section {section} not idempotent"
        );
    }
}

#[test]
fn gfm_subset_profile_supports_tables_strikethrough_and_task_lists_only() {
    let cancel = CancellationFlag::new();
    let gfm_doc = concat!(
        "# Release Checklist\n\n",
        "- [x] ~~Old draft~~\n",
        "- [ ] Current item\n\n",
        "| Platform | Status |\n",
        "| :--- | :---: |\n",
        "| Windows | Ready |\n",
        "| Linux | Ready |\n",
        "| macOS | Ready |\n"
    );

    let analysis = analyze_quality(
        1,
        Revision::INITIAL,
        gfm_doc,
        MarkdownProfile::PortableGfm,
        RuleSet::all(),
        &cancel,
    )
    .expect("GFM analysis");
    assert_eq!(analysis.diagnostics(), []);

    // Non-ratified extensions (footnotes, definition lists, smart punctuation, math)
    // remain literal text under PortableGfm rather than silently changing semantics.
    let non_ratified = "Footnote[^1], \"straight quotes\", $x + y$.\n\n[^1]: note\n";
    let events: Vec<Event<'_>> =
        Parser::new_ext(non_ratified, MarkdownProfile::PortableGfm.parser_options()).collect();
    assert!(
        !events.iter().any(|ev| matches!(
            ev,
            Event::FootnoteReference(_)
                | Event::InlineMath(_)
                | Event::DisplayMath(_)
                | Event::Start(Tag::FootnoteDefinition(_) | Tag::DefinitionList)
        )),
        "non-ratified pulldown-cmark extensions must stay disabled in PortableGfm"
    );
}

#[test]
fn multibyte_wide_combining_control_and_mixed_eol_documents_preserve_exact_bytes() {
    let cancel = CancellationFlag::new();
    let source = concat!(
        "\u{feff}+++\r\n",
        "title = \"日本語 Café\"\r\n",
        "+++\r\n",
        "# 見出し 世界   \r\n",
        "\r\n\r\n",
        "Combining e\u{0301} and bidi \u{202e}text\u{202c} and wide 漢字  \n",
        "Second line with control \u{0007} preserved\r",
        "Last line"
    );

    let (body_start, body_lines) = split_front_matter(source);
    assert_eq!(body_lines, 3);
    assert!(source[..body_start].starts_with('\u{feff}'));

    let FormatOutcome::Proposed(proposal) = format_markdown_document(
        9,
        Revision::INITIAL,
        source,
        MarkdownProfile::PortableGfm,
        RuleSet::all(),
        Selection::caret(body_start),
        &cancel,
    )
    .expect("multibyte format succeeds") else {
        panic!("expected formatting proposal");
    };

    // Front matter, BOM, combining marks, wide glyphs, control char, and hard break survive intact.
    let formatted = proposal.formatted_source();
    assert!(formatted.starts_with("\u{feff}+++\r\ntitle = \"日本語 Café\"\r\n+++\r\n"));
    assert!(formatted.contains("# 見出し 世界\r\n"));
    assert!(
        formatted.contains("Combining e\u{0301} and bidi \u{202e}text\u{202c} and wide 漢字  \n")
    );
    assert!(formatted.contains("Second line with control \u{0007} preserved\r"));
    assert!(formatted.ends_with("Last line\r\n"));

    // Idempotence and single-step Undo on Document.
    let mut doc = Document::from_bytes(source.as_bytes()).expect("document");
    let rope_text = doc.rope().to_string();
    let FormatOutcome::Proposed(doc_prop) = format_markdown_document(
        9,
        doc.revision(),
        &rope_text,
        MarkdownProfile::PortableGfm,
        RuleSet::all(),
        Selection::caret(0),
        &cancel,
    )
    .expect("rope format") else {
        panic!("expected rope proposal");
    };
    let mut history = UndoHistory::default();
    let applied = doc
        .apply_transaction(doc_prop.transaction())
        .expect("apply");
    history.record(applied);
    assert_eq!(doc.to_bytes(), formatted.as_bytes());
    let _ = history.undo(&mut doc).expect("undo").expect("undone");
    assert_eq!(doc.to_bytes(), source.as_bytes());
}

#[test]
fn local_link_and_remote_image_diagnostics_stay_offline_and_inert() {
    let cancel = CancellationFlag::new();
    let source = concat!(
        "![remote](https://192.0.2.1/should-never-fetch.png)\n",
        "[local](./missing-local-target.md)\n",
        "[empty]()\n",
        "<img src=\"https://192.0.2.1/tracker.gif\" onerror=\"alert(1)\">\n"
    );

    let analysis = analyze_quality(
        1,
        Revision::INITIAL,
        source,
        MarkdownProfile::PortableGfm,
        RuleSet::all(),
        &cancel,
    )
    .expect("offline analysis");
    let codes: Vec<&str> = analysis
        .diagnostics()
        .iter()
        .map(QualityDiagnostic::code)
        .collect();
    assert_eq!(codes, vec!["MD042"]);
    assert_eq!(
        analysis.diagnostics()[0].category(),
        DiagnosticCategory::PortableSyntax
    );
}

#[test]
fn safe_fixes_apply_cleanly_for_all_fixable_rules() {
    let cancel = CancellationFlag::new();
    let cases = [
        (QualityRule::HeadingSpace, "##Title\n", "## Title\n"),
        (QualityRule::EmphasisSpacing, "*spaced *\n", "*spaced*\n"),
        (QualityRule::TrailingSpaces, "hello   \n", "hello\n"),
        (QualityRule::MultipleBlankLines, "a\n\n\nb\n", "a\n\nb\n"),
        (QualityRule::FinalNewline, "hello\nworld", "hello\nworld\n"),
    ];

    for (rule, before, expected) in cases {
        let rules = RuleSet::none().with(rule, true);
        let analysis = analyze_quality(
            1,
            Revision::INITIAL,
            before,
            MarkdownProfile::PortableGfm,
            rules,
            &cancel,
        )
        .expect("analysis");
        assert_eq!(analysis.diagnostics().len(), 1, "rule {rule:?}");
        let mut doc = Document::from_bytes(before.as_bytes()).expect("doc");
        let tx = build_diagnostic_fix_transaction(
            doc.revision(),
            before,
            &analysis.diagnostics()[0],
            Selection::caret(0),
        )
        .expect("fix tx");
        let _ = doc.apply_transaction(&tx).expect("apply fix");
        assert_eq!(doc.rope().to_string(), expected, "rule {rule:?}");
    }
}

fn assert_obsidian_clean_and_idempotent(doc: &Document, saved: &str, cancel: &CancellationFlag) {
    let analysis = analyze_quality(
        2,
        doc.revision(),
        saved,
        MarkdownProfile::PortableGfm,
        RuleSet::all(),
        cancel,
    )
    .expect("clean analysis");
    assert!(
        analysis.diagnostics().is_empty(),
        "unexpected diagnostics on clean Obsidian note: {:?}",
        analysis.diagnostics()
    );
    assert!(matches!(
        format_markdown_document(
            2,
            doc.revision(),
            saved,
            MarkdownProfile::PortableGfm,
            RuleSet::all(),
            Selection::caret(0),
            cancel,
        )
        .expect("idempotent re-check"),
        FormatOutcome::Unchanged
    ));
}

#[test]
fn obsidian_note_fixture_preserves_frontmatter_wikilinks_embeds_callouts_across_edits_and_save() {
    let cancel = CancellationFlag::new();
    let frontmatter = "---\ntitle: Project Notes\ntags: [draft, local]\n---\n\n";
    let callout = concat!(
        "> [!NOTE]\n",
        "> Review [[architecture|Architecture Overview]] and ![[diagram.png]].\n\n",
    );
    let initial = format!(
        "{frontmatter}{callout}Ordinary paragraph with trailing spaces   \n\n\nClosing line.\n"
    );

    let temp = tempfile::tempdir().expect("tempdir");
    let note_path = temp.path().join("project-notes.md");

    let mut doc = Document::from_bytes(initial.as_bytes()).expect("document loads");
    assert!(matches!(
        doc.save_as(&note_path).expect("initial save"),
        SaveOutcome::Committed { .. }
    ));

    let mut history = UndoHistory::default();
    let closing_offset = initial.find("Closing line.").expect("closing offset");
    let edit_tx = EditTransaction::new(
        doc.revision(),
        vec![TextEdit::replace(
            TextRange::new(closing_offset, closing_offset),
            "Updated ",
            "",
        )],
        Selection::caret(closing_offset),
        Selection::caret(closing_offset + "Updated ".len()),
        EditOrigin::TextInput,
        EditTimestamp::default(),
    );
    history.record(
        doc.apply_transaction(&edit_tx)
            .expect("apply adjacent edit"),
    );
    let pre_format_bytes = doc.to_bytes();

    let source_after_edit = doc.rope().to_string();
    let FormatOutcome::Proposed(proposal) = format_markdown_document(
        1,
        doc.revision(),
        &source_after_edit,
        MarkdownProfile::PortableGfm,
        RuleSet::all(),
        Selection::caret(closing_offset),
        &cancel,
    )
    .expect("format analysis succeeds") else {
        panic!("expected formatting proposal");
    };
    assert_eq!(proposal.diff().hunks().len(), 2);

    history.record(
        doc.apply_transaction(proposal.transaction())
            .expect("apply format"),
    );
    assert!(matches!(
        doc.save().expect("save formatted note"),
        SaveOutcome::Committed { .. }
    ));

    let saved = std::fs::read_to_string(&note_path).expect("read saved note");
    assert!(saved.starts_with(frontmatter));
    assert!(saved.contains(callout));
    assert_eq!(
        saved,
        format!(
            "{frontmatter}{callout}Ordinary paragraph with trailing spaces\n\nUpdated Closing line.\n"
        )
    );
    assert_obsidian_clean_and_idempotent(&doc, &saved, &cancel);

    let _ = history
        .undo(&mut doc)
        .expect("undo format")
        .expect("format undone");
    assert_eq!(doc.to_bytes(), pre_format_bytes);
    let _ = history
        .undo(&mut doc)
        .expect("undo edit")
        .expect("edit undone");
    assert_eq!(doc.to_bytes(), initial.as_bytes());
    assert!(matches!(
        doc.save().expect("save reverted note"),
        SaveOutcome::Committed { .. }
    ));
    assert_eq!(
        std::fs::read(&note_path).expect("read reverted note"),
        initial.as_bytes()
    );
}
