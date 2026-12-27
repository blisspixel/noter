use super::commands::{CommandResult, semantic_candidate_is_valid_or_requires_text_fallback};
use super::*;
use crate::HeadlessRunUiExt;

fn accesskit_bounds(output: &egui::FullOutput, label: &str) -> egui::accesskit::Rect {
    let nodes = &output
        .platform_output
        .accesskit_update
        .as_ref()
        .expect("AccessKit must produce an update when enabled")
        .nodes;
    nodes
        .iter()
        .find_map(|(_, node)| {
            (node.label() == Some(label))
                .then(|| node.bounds())
                .flatten()
        })
        .unwrap_or_else(|| {
            let labels = nodes
                .iter()
                .filter_map(|(_, node)| node.label())
                .collect::<Vec<_>>();
            panic!("expected an AccessKit node labeled `{label}` with bounds among {labels:?}")
        })
}

fn accesskit_node_id(output: &egui::FullOutput, label: &str) -> egui::accesskit::NodeId {
    output
        .platform_output
        .accesskit_update
        .as_ref()
        .expect("AccessKit must produce an update when enabled")
        .nodes
        .iter()
        .find_map(|(id, node)| (node.label() == Some(label)).then_some(*id))
        .unwrap_or_else(|| panic!("expected an AccessKit node labeled `{label}`"))
}

fn accesskit_node_id_by_value(output: &egui::FullOutput, value: &str) -> egui::accesskit::NodeId {
    output
        .platform_output
        .accesskit_update
        .as_ref()
        .expect("AccessKit must produce an update when enabled")
        .nodes
        .iter()
        .find_map(|(id, node)| {
            (node.role() == egui::accesskit::Role::Label && node.value() == Some(value))
                .then_some(*id)
        })
        .unwrap_or_else(|| panic!("expected an AccessKit node with value `{value}`"))
}

fn accesskit_bounds_starting_with(
    output: &egui::FullOutput,
    prefix: &str,
) -> egui::accesskit::Rect {
    let nodes = &output
        .platform_output
        .accesskit_update
        .as_ref()
        .expect("AccessKit must produce an update when enabled")
        .nodes;
    nodes
        .iter()
        .find_map(|(_, node)| {
            node.label()
                .is_some_and(|label| label.starts_with(prefix))
                .then(|| node.bounds())
                .flatten()
        })
        .unwrap_or_else(|| {
            let labels = nodes
                .iter()
                .filter_map(|(_, node)| node.label())
                .collect::<Vec<_>>();
            panic!(
                "expected an AccessKit node starting with `{prefix}` with bounds among {labels:?}"
            )
        })
}

fn accesskit_toggled(output: &egui::FullOutput, label: &str) -> Option<egui::accesskit::Toggled> {
    output
        .platform_output
        .accesskit_update
        .as_ref()
        .expect("AccessKit must produce an update when enabled")
        .nodes
        .iter()
        .find_map(|(_, node)| (node.label() == Some(label)).then(|| node.toggled()))
        .unwrap_or_else(|| panic!("expected an AccessKit node labeled `{label}`"))
}

fn accesskit_role_and_value(
    output: &egui::FullOutput,
    label: &str,
) -> (egui::accesskit::Role, Option<String>) {
    output
        .platform_output
        .accesskit_update
        .as_ref()
        .expect("AccessKit must produce an update when enabled")
        .nodes
        .iter()
        .find_map(|(_, node)| {
            (node.label() == Some(label)).then(|| (node.role(), node.value().map(str::to_owned)))
        })
        .unwrap_or_else(|| panic!("expected an AccessKit node labeled `{label}`"))
}

fn first_text_rect(shape: &egui::Shape) -> Option<egui::Rect> {
    match shape {
        egui::Shape::Text(text) => Some(text.visual_bounding_rect()),
        egui::Shape::Vec(shapes) => shapes.iter().find_map(first_text_rect),
        _ => None,
    }
}

fn text_rect(shape: &egui::Shape, expected: &str) -> Option<egui::Rect> {
    match shape {
        egui::Shape::Text(text) if text.galley.job.text == expected => {
            Some(text.visual_bounding_rect())
        }
        egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| text_rect(shape, expected)),
        _ => None,
    }
}

fn append_primary_click(input: &mut egui::RawInput, position: egui::Pos2) {
    input.events.push(egui::Event::PointerMoved(position));
    for pressed in [true, false] {
        input.events.push(egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
}

fn viewport_input(width: f32, height: f32) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(width, height),
        )),
        ..Default::default()
    }
}

fn pointer_input(position: egui::Pos2, pressed: Option<bool>) -> egui::RawInput {
    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::PointerMoved(position));
    if let Some(pressed) = pressed {
        input.events.push(egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    input
}

fn show_markdown_frame(
    context: &egui::Context,
    editor: &mut MarkdownEditor,
    source: &mut String,
    input: egui::RawInput,
) -> egui::FullOutput {
    context.run_headless_ui(input, |ui| {
        ui.set_width(800.0);
        let _ = editor.show(ui, source);
    })
}

fn rendered_text_rect(output: &egui::FullOutput, expected: &str) -> egui::Rect {
    output
        .shapes
        .iter()
        .find_map(|shape| text_rect(&shape.shape, expected))
        .unwrap_or_else(|| panic!("expected rendered text `{expected}`"))
}

fn origin_from_input(input: egui::RawInput) -> EditOrigin {
    let context = egui::Context::default();
    let mut origin = EditOrigin::MarkdownInput;
    let _ = context.run_headless_ui(input, |ui| origin = direct_input_origin(ui));
    origin
}

#[test]
fn markdown_paste_is_an_explicit_non_coalescing_origin() {
    let mut paste = egui::RawInput::default();
    paste.events.push(egui::Event::Paste("content".to_owned()));
    assert_eq!(origin_from_input(paste), EditOrigin::Paste);

    let mut text = egui::RawInput::default();
    text.events.push(egui::Event::Text("x".to_owned()));
    assert_eq!(origin_from_input(text), EditOrigin::MarkdownInput);
}

#[test]
fn parser_groups_nested_list_as_one_editable_block() {
    let source = "# Heading\n\n- first\n  - nested\n- second\n\nParagraph\n";
    let ranges = markdown_block_ranges(source);

    assert_eq!(
        ranges
            .iter()
            .map(|range| &source[range.clone()])
            .collect::<Vec<_>>(),
        vec!["# Heading", "- first\n  - nested\n- second", "Paragraph"]
    );
}

#[test]
fn parser_exposes_reference_definitions_as_editable_source_blocks() {
    let source = "Paragraph using [Noter].\n\n[Noter]: https://github.com/blisspixel/noter\n";
    let ranges = markdown_block_ranges(source);

    assert_eq!(
        ranges
            .iter()
            .map(|range| &source[range.clone()])
            .collect::<Vec<_>>(),
        vec![
            "Paragraph using [Noter].",
            "[Noter]: https://github.com/blisspixel/noter"
        ]
    );
    assert!(is_reference_definition(&source[ranges[1].clone()]));
}

#[test]
fn reference_definitions_use_explicit_source_typography_and_color() {
    let mut style = egui::Style::default();
    style.text_styles.insert(
        egui::TextStyle::Monospace,
        egui::FontId::new(17.0, egui::FontFamily::Monospace),
    );
    style.visuals.override_text_color = Some(egui::Color32::from_rgb(23, 47, 89));
    let source = "[Noter]: https://github.com/blisspixel/noter";

    let projection = reference_definition_projection(source, &style);
    let format = projection.job.format_at_byte(egui::text::ByteIndex(0));

    assert_eq!(projection.job.text, source);
    assert_eq!(
        format.font_id,
        style.text_styles[&egui::TextStyle::Monospace]
    );
    assert_eq!(format.color, style.visuals.text_color());
    assert!(format.line_height.is_some_and(
        |line_height| line_height > style.text_styles[&egui::TextStyle::Body].size
    ));
    assert_eq!(
        projection
            .source_map
            .source_selection(CharSelection::new(0, source.chars().count())),
        CharSelection::new(0, source.chars().count())
    );
}

#[test]
fn format_toolbar_uses_compact_layout_only_below_its_minimum() {
    for (width, expected) in [(420.0, false), (479.0, false), (480.0, true)] {
        assert_eq!(expanded_toolbar_fits(std::hint::black_box(width)), expected);
    }
}

#[test]
fn active_format_toolbar_stays_inside_compact_and_expanded_viewports() {
    let context = egui::Context::default();
    context.enable_accesskit();
    crate::theme::configure_styles(&context);
    let mut editor = MarkdownEditor::default();
    editor.activate(0..1, "x".to_owned());

    let compact = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(420.0);
        editor.toolbar(ui);
    });
    assert!(
        accesskit_bounds(&compact, "Format").x1 <= 420.0,
        "the compact Format control must stay inside the minimum viewport"
    );

    let expanded = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(EXPANDED_FORMAT_MIN_WIDTH);
        editor.toolbar(ui);
    });
    for label in [
        "Paragraph style",
        "Bold",
        "Italic",
        "Link",
        "Inline code",
        "Bulleted list",
        "Quote",
    ] {
        let bounds = accesskit_bounds(&expanded, label);
        assert!(
            bounds.x1 <= f64::from(EXPANDED_FORMAT_MIN_WIDTH),
            "`{label}` extends beyond the expanded toolbar: {bounds:?}"
        );
    }
    assert!(
        expanded
            .shapes
            .iter()
            .all(|shape| text_rect(&shape.shape, "Done").is_none()),
        "the permanent format bar must not expose a modal Done control"
    );
}

#[test]
fn compact_format_submenus_keep_every_action_inside_the_minimum_viewport() {
    const WIDTH: f32 = 420.0;
    const HEIGHT: f32 = 300.0;

    let context = egui::Context::default();
    context.enable_accesskit();
    crate::theme::configure_styles(&context);
    let mut editor = MarkdownEditor::default();
    editor.activate(0..1, "x".to_owned());

    let initial = context.run_headless_ui(viewport_input(WIDTH, HEIGHT), |ui| {
        ui.set_width(WIDTH);
        editor.toolbar(ui);
    });
    let format_position = initial
        .shapes
        .iter()
        .find_map(|shape| text_rect(&shape.shape, "Format"))
        .expect("the compact toolbar must render Format")
        .center();
    let mut open_format = viewport_input(WIDTH, HEIGHT);
    append_primary_click(&mut open_format, format_position);
    let _ = context.run_headless_ui(open_format, |ui| {
        ui.set_width(WIDTH);
        editor.toolbar(ui);
    });
    // egui 0.38 runs a sizing pass on a newly opened popup before exposing
    // its widgets to AccessKit on the rendered follow-up frame.
    let format_menu = context.run_headless_ui(viewport_input(WIDTH, HEIGHT), |ui| {
        ui.set_width(WIDTH);
        editor.toolbar(ui);
    });

    let top_level_labels = [
        "Paragraph style",
        "Bold",
        "Italic",
        "Link",
        "Inline code",
        "Bulleted list",
        "Quote",
    ];
    for label in top_level_labels {
        let bounds = accesskit_bounds_starting_with(&format_menu, label);
        assert!(
            bounds.y0 >= 0.0 && bounds.y1 <= f64::from(HEIGHT),
            "compact action `{label}` is outside the minimum viewport: {bounds:?}"
        );
    }
    assert_eq!(
        accesskit_role_and_value(&format_menu, "Paragraph style"),
        (
            egui::accesskit::Role::ComboBox,
            Some("Paragraph".to_owned())
        )
    );

    let style_node = accesskit_node_id(&format_menu, "Paragraph style");
    let mut open_style = viewport_input(WIDTH, HEIGHT);
    open_style.events.push(egui::Event::AccessKitActionRequest(
        egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Click,
            target_tree: egui::accesskit::TreeId::ROOT,
            target_node: style_node,
            data: None,
        },
    ));
    let _ = context.run_headless_ui(open_style, |ui| {
        ui.set_width(WIDTH);
        editor.toolbar(ui);
    });
    let style_menu = context.run_headless_ui(viewport_input(WIDTH, HEIGHT), |ui| {
        ui.set_width(WIDTH);
        editor.toolbar(ui);
    });
    for style in BlockStyle::ALL {
        let label = style.label();
        let bounds = accesskit_bounds(&style_menu, label);
        assert!(
            bounds.x0 >= 0.0
                && bounds.x1 <= f64::from(WIDTH)
                && bounds.y0 >= 0.0
                && bounds.y1 <= f64::from(HEIGHT),
            "compact style `{label}` is outside the minimum viewport: {bounds:?}"
        );
    }
}

#[test]
fn paragraph_style_selector_exposes_the_current_style_accessibly() {
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut editor = MarkdownEditor::default();
    editor.activate_with_selection(0..9, "# Heading".to_owned(), CharSelection::new(2, 9));

    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(EXPANDED_FORMAT_MIN_WIDTH);
        editor.toolbar(ui);
    });

    assert!(
        accesskit_bounds(&output, "Paragraph style").x1 <= f64::from(EXPANDED_FORMAT_MIN_WIDTH)
    );
    assert_eq!(
        accesskit_role_and_value(&output, "Paragraph style"),
        (
            egui::accesskit::Role::ComboBox,
            Some("Heading 1".to_owned())
        )
    );
}

#[test]
fn block_parser_uses_the_same_markdown_extensions_as_the_renderer() {
    let expected = Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_DEFINITION_LIST;

    assert_eq!(markdown_parser_options(), expected);
}

#[test]
fn projection_budget_accepts_exact_byte_boundaries_for_ascii_and_unicode() {
    let ascii = format!("{}\n\n", "x".repeat(4_094)).repeat(256);
    let unicode = format!("{}\n\n", "é".repeat(2_047)).repeat(256);

    for source in [ascii, unicode] {
        assert_eq!(source.len(), PROTOTYPE_MARKDOWN_MAX_BYTES);
        assert_eq!(markdown_projection_limit(&source), None);
    }
}

#[test]
fn projection_budget_rejects_a_source_one_byte_over_the_limit() {
    let mut source = format!("{}\n\n", "x".repeat(4_094)).repeat(256);
    source.push('x');

    assert_eq!(
        markdown_projection_limit(&source),
        Some(MarkdownProjectionLimit::SourceBytes)
    );
}

#[test]
fn inline_formatting_preflights_an_expanded_candidate_before_semantic_parsing() {
    use std::cell::Cell;

    let source = format!("{}\n\n", "x".repeat(4_094)).repeat(256);
    assert_eq!(source.len(), PROTOTYPE_MARKDOWN_MAX_BYTES);
    assert_eq!(markdown_projection_limit(&source), None);
    let end = source.chars().count();

    for command in [
        MarkdownCommand::Bold,
        MarkdownCommand::Italic,
        MarkdownCommand::InlineCode,
        MarkdownCommand::Link,
    ] {
        let result = apply_markdown_command(&source, end - 1..end, command);
        assert_eq!(
            markdown_projection_limit(&result.text),
            Some(MarkdownProjectionLimit::SourceBytes)
        );
        let semantic_parser_called = Cell::new(false);
        assert!(semantic_candidate_is_valid_or_requires_text_fallback(
            &result.text,
            || {
                semantic_parser_called.set(true);
                false
            }
        ));
        assert!(!semantic_parser_called.get());
    }
}

#[test]
fn projection_budget_bounds_lines_blocks_and_parser_events() {
    let too_many_lines = "x\n".repeat(PROTOTYPE_MARKDOWN_MAX_LOGICAL_LINES + 1);
    let overlong_line = "x".repeat(PROTOTYPE_MARKDOWN_MAX_LINE_BYTES + 1);
    let too_many_blocks = "# x\n\n".repeat(PROTOTYPE_MARKDOWN_MAX_BLOCKS + 1);
    let oversized_block = format!("{}\n", "x".repeat(1_024)).repeat(65);
    let too_many_events = "*x* ".repeat(3_000);

    assert_eq!(
        markdown_projection_limit(&too_many_lines),
        Some(MarkdownProjectionLimit::LogicalLines)
    );
    assert_eq!(
        markdown_projection_limit(&overlong_line),
        Some(MarkdownProjectionLimit::LineBytes)
    );
    assert_eq!(
        markdown_projection_limit(&too_many_blocks),
        Some(MarkdownProjectionLimit::Blocks)
    );
    assert_eq!(
        markdown_projection_limit(&oversized_block),
        Some(MarkdownProjectionLimit::BlockBytes)
    );
    assert_eq!(
        markdown_projection_limit(&too_many_events),
        Some(MarkdownProjectionLimit::ParserEvents)
    );
}

#[test]
fn toolbar_style_mutation_checks_the_complete_synchronized_document() {
    let retained_blocks = 200;
    let formatted_blocks = 400;
    let prefix = "# retained\n\n".repeat(retained_blocks);
    let draft = "plain line\n".repeat(formatted_blocks);
    let mut source = format!("{prefix}{draft}");
    let mut editor = MarkdownEditor::default();
    let draft_start = prefix.len();
    editor.activate_with_selection(
        draft_start..source.len(),
        draft.clone(),
        CharSelection::new(0, draft.chars().count()),
    );

    editor.apply_toolbar_action(Some(ToolbarAction::BlockStyle(BlockStyle::Heading1)));
    let formatted_draft = &editor.active.as_ref().expect("active block").draft;
    assert_eq!(markdown_projection_limit(formatted_draft), None);
    let context = egui::Context::default();
    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        assert_eq!(
            editor.show(ui, &mut source),
            MarkdownShowOutcome::ProjectionLimitExceeded {
                limit: MarkdownProjectionLimit::Blocks,
                origin: EditOrigin::MarkdownFormatting,
            }
        );
    });
}

#[test]
fn projection_budget_accepts_each_exact_structural_ceiling() {
    let exact_lines = "\n".repeat(PROTOTYPE_MARKDOWN_MAX_LOGICAL_LINES);
    let exact_line_bytes = "x".repeat(PROTOTYPE_MARKDOWN_MAX_LINE_BYTES);
    let exact_blocks = "# x\n\n".repeat(PROTOTYPE_MARKDOWN_MAX_BLOCKS);
    let exact_block_span = format!("{}\n", "x".repeat(1_023)).repeat(63) + &"x".repeat(1_024);
    let exact_events = "`x` ".repeat(4_095) + "\n\n---\n";

    assert_eq!(exact_block_span.len(), PROTOTYPE_MARKDOWN_MAX_BLOCK_BYTES);
    assert_eq!(
        Parser::new_ext(&exact_events, markdown_parser_options()).count(),
        PROTOTYPE_MARKDOWN_MAX_PARSER_EVENTS
    );
    for source in [
        exact_lines,
        exact_line_bytes,
        exact_blocks,
        exact_block_span,
        exact_events,
    ] {
        assert_eq!(markdown_projection_limit(&source), None);
    }
}

#[test]
fn exact_ceiling_line_renders_without_rescanning_line_prefixes() {
    let source = "x".repeat(PROTOTYPE_MARKDOWN_MAX_LINE_BYTES);

    let projection = markdown_render_projection(&source, &egui::Style::default());

    assert_eq!(projection.job.text, source);
    assert_eq!(
        projection
            .source_map
            .source_span_for_rendered_character
            .len(),
        PROTOTYPE_MARKDOWN_MAX_LINE_BYTES
    );
}

#[test]
fn inline_commands_preserve_unicode_selection_boundaries() {
    let result = apply_markdown_command("caf\u{e9} cafe", 0..4, MarkdownCommand::Bold);

    assert_eq!(result.text, "**caf\u{e9}** cafe");
    assert_eq!(result.selection, 2..6);

    let after_unicode = apply_markdown_command("\u{e9}cafe", 1..5, MarkdownCommand::InlineCode);
    assert_eq!(after_unicode.text, "\u{e9}`cafe`");
    assert_eq!(after_unicode.selection, 2..6);

    let before_unicode = apply_markdown_command("cafe\u{e9}", 0..4, MarkdownCommand::InlineCode);
    assert_eq!(before_unicode.text, "`cafe`\u{e9}");
    assert_eq!(before_unicode.selection, 1..5);
}

#[test]
fn empty_inline_selection_inserts_only_markdown_delimiters() {
    let result = apply_markdown_command("Text ", 5..5, MarkdownCommand::Italic);

    assert_eq!(result.text, "Text **");
    assert_eq!(result.selection, 6..6);
}

#[test]
fn enter_at_the_end_of_an_inline_run_closes_before_the_break() {
    let closed =
        close_inline_run_for_line_break("**hello**", 7, LineEnding::Lf).expect("end of strong");
    assert_eq!(closed.text, "**hello**\n");
    assert_eq!(closed.caret_chars, 10);
    assert_eq!(closed.marker, "**");

    let italic =
        close_inline_run_for_line_break("*hello*", 6, LineEnding::Lf).expect("end of emphasis");
    assert_eq!(italic.text, "*hello*\n");
    assert_eq!(italic.marker, "*");

    let strike =
        close_inline_run_for_line_break("~~hello~~", 7, LineEnding::Lf).expect("end of strike");
    assert_eq!(strike.text, "~~hello~~\n");
    assert_eq!(strike.marker, "~~");

    let code = close_inline_run_for_line_break("`hello`", 6, LineEnding::Lf).expect("end of code");
    assert_eq!(code.text, "`hello`\n");
    assert_eq!(code.marker, "`");

    // Also closing when caret is right after closing delimiters
    let closed_after =
        close_inline_run_for_line_break("**hello**", 9, LineEnding::Lf).expect("after strong");
    assert_eq!(closed_after.text, "**hello**\n");
    assert_eq!(closed_after.caret_chars, 10);
    assert_eq!(closed_after.marker, "**");

    let italic_after =
        close_inline_run_for_line_break("*hello*", 7, LineEnding::Lf).expect("after emphasis");
    assert_eq!(italic_after.text, "*hello*\n");
    assert_eq!(italic_after.marker, "*");
}

#[test]
fn enter_inside_an_inline_run_leaves_a_legal_span() {
    assert_eq!(
        close_inline_run_for_line_break("**hello**", 4, LineEnding::Lf),
        None
    );
    assert_eq!(
        close_inline_run_for_line_break("**a\nb**", 4, LineEnding::Lf),
        None
    );
}

#[test]
fn enter_between_empty_markers_does_not_leave_an_empty_pair() {
    let closed =
        close_inline_run_for_line_break("Text ****", 7, LineEnding::Lf).expect("empty pair");
    assert_eq!(closed.text, "Text \n");
    assert_eq!(closed.caret_chars, 6);
    assert_eq!(closed.marker, "**");
}

#[test]
fn enter_policies_leave_fenced_and_indented_code_literal() {
    let fenced_markers = "```text\n****\n```";
    assert_eq!(
        close_inline_run_for_line_break(fenced_markers, 10, LineEnding::Lf),
        None
    );
    let fenced_list = "```text\n- literal\n```";
    assert_eq!(
        continue_or_exit_line_prefix(fenced_list, 17, LineEnding::Lf),
        None
    );
    let indented = "    - literal\n";
    assert_eq!(
        continue_or_exit_line_prefix(indented, 13, LineEnding::Lf),
        None
    );
}

#[test]
fn next_character_reopens_the_closed_inline_run() {
    let (text, caret) =
        reopen_inline_run_around_text("**hello**\n", 10, "**", "b").expect("reopen");
    assert_eq!(text, "**hello**\n**b**");
    assert_eq!(caret, 13);
}

#[test]
fn enter_at_span_end_continues_inline_formatting_on_next_line() {
    // When pressing Enter at the end of "**bold**" (caret 8)
    let closed = close_inline_run_for_line_break("**bold**", 8, LineEnding::Lf)
        .expect("should close inline run at end of bold span");
    assert_eq!(closed.text, "**bold**\n");
    assert_eq!(closed.caret_chars, 9);
    assert_eq!(closed.marker, "**");

    // When the user types on the next line, bold is automatically continued
    let (reopened_text, next_caret) =
        reopen_inline_run_around_text(&closed.text, closed.caret_chars, closed.marker, "next")
            .expect("should reopen bold on next line");
    assert_eq!(reopened_text, "**bold**\n**next**");
    assert_eq!(next_caret, 15);
}

#[test]
fn enter_continues_a_list_item_and_quote() {
    let (text, caret) = continue_or_exit_line_prefix("- item", 6, LineEnding::Lf).expect("list");
    assert_eq!(text, "- item\n- ");
    assert_eq!(caret, 9);

    let (text, caret) =
        continue_or_exit_line_prefix(&"- hello|there".replace('|', ""), 7, LineEnding::Lf)
            .expect("split");
    assert_eq!(text, "- hello\n- there");
    assert_eq!(caret, 10);

    let (text, caret) =
        continue_or_exit_line_prefix("> quoted\r\n", 8, LineEnding::CrLf).expect("quote crlf");
    assert_eq!(text, "> quoted\r\n> \r\n");
    assert_eq!(caret, 12);

    let (text, caret) =
        continue_or_exit_line_prefix("  - nested", 10, LineEnding::Lf).expect("indent");
    assert_eq!(text, "  - nested\n  - ");
    assert_eq!(caret, 15);

    for (source, caret) in [
        ("- item", 0),
        ("- item", 1),
        ("> quote", 0),
        ("> quote", 1),
        ("  - nested", 3),
    ] {
        assert_eq!(
            continue_or_exit_line_prefix(source, caret, LineEnding::Lf),
            None
        );
    }

    let (text, caret) =
        continue_or_exit_line_prefix("- item\nnext", 6, LineEnding::Lf).expect("following LF line");
    assert_eq!(text, "- item\n- \nnext");
    assert_eq!(caret, 9);

    let (text, caret) = continue_or_exit_line_prefix("> quoted\r\nnext", 8, LineEnding::CrLf)
        .expect("following CRLF line");
    assert_eq!(text, "> quoted\r\n> \r\nnext");
    assert_eq!(caret, 12);
}

#[test]
fn custom_enter_uses_the_chosen_ending_and_preserves_the_following_terminator() {
    let inline = close_inline_run_for_line_break("**hello**", 7, LineEnding::Cr)
        .expect("inline run should close before a CR break");
    assert_eq!(inline.text, "**hello**\r");
    assert_eq!(inline.caret_chars, 10);

    let (list, caret) = continue_or_exit_line_prefix("- item\rnext", 6, LineEnding::CrLf)
        .expect("list should continue with the chosen CRLF ending");
    assert_eq!(list, "- item\r\n- \rnext");
    assert_eq!(caret, 10);
}

#[test]
fn enter_on_an_empty_list_item_exits_the_list() {
    let (text, caret) =
        continue_or_exit_line_prefix("- item\n- ", 9, LineEnding::Lf).expect("exit");
    assert_eq!(text, "- item\n");
    assert_eq!(caret, 7);

    let (text, caret) = continue_or_exit_line_prefix("- ", 2, LineEnding::Lf).expect("empty");
    assert_eq!(text, "");
    assert_eq!(caret, 0);
}

fn enter_key() -> egui::Event {
    egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

fn platform_eol() -> &'static str {
    LineEnding::platform_default().as_str()
}

fn editor_with_active(draft: &str, caret_chars: usize) -> (MarkdownEditor, egui::Id) {
    let mut active = ActiveBlock::new(0..draft.len(), draft.to_owned(), 1);
    active.selection = CharSelection::caret(caret_chars);
    let editor_id = active.editor_id();
    let editor = MarkdownEditor {
        active: Some(active),
        finished_selection: None,
        next_editor_serial: 1,
        rendered_drag: None,
        input_was_limited: false,
        deferred_input_events: Vec::new(),
        deferred_input_owns_editor: false,
        deferred_input_restored: false,
    };
    (editor, editor_id)
}

#[test]
fn plain_enter_after_unterminated_preedit_restores_the_canonical_cursor() {
    let context = egui::Context::default();
    let (mut editor, editor_id) = editor_with_active("abcXYZ", 3);
    let mut source = "abcXYZ".to_owned();
    context.memory_mut(|memory| memory.request_focus(editor_id));
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );

    let mut preedit = egui::RawInput::default();
    preedit
        .events
        .push(egui::Event::Ime(egui::ImeEvent::Preedit {
            text: "q".to_owned(),
            active_range_chars: Some(0..1),
        }));
    let _ = show_markdown_frame(&context, &mut editor, &mut source, preedit);
    assert_eq!(source, "abcXYZ");
    assert!(editor.has_active_ime_composition());

    let mut enter = egui::RawInput::default();
    enter.events.push(enter_key());
    let _ = show_markdown_frame(&context, &mut editor, &mut source, enter);

    assert_eq!(source, format!("abc{}XYZ", platform_eol()));
    assert_eq!(
        editor.source_selection(),
        Some(Selection::caret(3 + platform_eol().len()))
    );
}

#[test]
fn markdown_enter_at_end_of_bold_reopens_on_the_next_character() {
    let context = egui::Context::default();
    let (mut editor, editor_id) = editor_with_active("**hello**", 7);
    let mut source = "**hello**".to_owned();
    context.memory_mut(|memory| memory.request_focus(editor_id));
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );

    let mut enter = egui::RawInput::default();
    enter.events.push(enter_key());
    let _ = show_markdown_frame(&context, &mut editor, &mut source, enter);
    assert_eq!(source, format!("**hello**{}", platform_eol()));

    let mut typed = egui::RawInput::default();
    typed.events.push(egui::Event::Text("b".to_owned()));
    let _ = show_markdown_frame(&context, &mut editor, &mut source, typed);
    assert_eq!(source, format!("**hello**{}**b**", platform_eol()));
    assert!(!source.contains("****"));
}

#[test]
fn markdown_enter_continues_a_list_item() {
    let context = egui::Context::default();
    let (mut editor, editor_id) = editor_with_active("- item", 6);
    let mut source = "- item".to_owned();
    context.memory_mut(|memory| memory.request_focus(editor_id));
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );

    let mut enter = egui::RawInput::default();
    enter.events.push(enter_key());
    let _ = show_markdown_frame(&context, &mut editor, &mut source, enter);
    assert_eq!(source, format!("- item{}- ", platform_eol()));
}

#[test]
fn markdown_preserves_each_batched_enter_event() {
    let context = egui::Context::default();
    let (mut editor, editor_id) = editor_with_active("- item", 6);
    let mut source = "- item".to_owned();
    context.memory_mut(|memory| memory.request_focus(editor_id));
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );

    let mut enter = egui::RawInput::default();
    enter.events.extend([enter_key(), enter_key()]);
    let _ = show_markdown_frame(&context, &mut editor, &mut source, enter);
    assert_eq!(source, format!("- item{}- ", platform_eol()));
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );

    assert_eq!(source, format!("- item{}", platform_eol()));
}

#[test]
fn markdown_preserves_edit_event_order_around_enter() {
    for (label, edit_event) in [
        ("text", egui::Event::Text("x".to_owned())),
        ("paste", egui::Event::Paste("x".to_owned())),
        (
            "IME commit",
            egui::Event::Ime(egui::ImeEvent::Commit("x".to_owned())),
        ),
    ] {
        let context = egui::Context::default();
        let (mut editor, editor_id) = editor_with_active("- item", 6);
        let mut source = "- item".to_owned();
        context.memory_mut(|memory| memory.request_focus(editor_id));
        let _ = show_markdown_frame(
            &context,
            &mut editor,
            &mut source,
            egui::RawInput::default(),
        );

        let mut input = egui::RawInput::default();
        input.events.extend([edit_event, enter_key()]);
        let _ = show_markdown_frame(&context, &mut editor, &mut source, input);
        let _ = show_markdown_frame(
            &context,
            &mut editor,
            &mut source,
            egui::RawInput::default(),
        );

        assert_eq!(source, format!("- itemx{}- ", platform_eol()), "{label}");
    }

    let context = egui::Context::default();
    let (mut editor, editor_id) = editor_with_active("- item", 6);
    let mut source = "- item".to_owned();
    context.memory_mut(|memory| memory.request_focus(editor_id));
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );
    let mut input = egui::RawInput::default();
    input
        .events
        .extend([enter_key(), egui::Event::Text("x".to_owned())]);
    let _ = show_markdown_frame(&context, &mut editor, &mut source, input);
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );

    assert_eq!(source, format!("- item{}- x", platform_eol()));
}

#[test]
fn markdown_preserves_text_before_navigation_in_the_same_frame() {
    let context = egui::Context::default();
    context.set_os(egui::os::OperatingSystem::Windows);
    let (mut editor, editor_id) = editor_with_active("ab cd", 2);
    let mut source = "ab cd".to_owned();
    context.memory_mut(|memory| memory.request_focus(editor_id));
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );

    let mut input = egui::RawInput::default();
    input.events.extend([
        egui::Event::Text(" ".to_owned()),
        egui::Event::Key {
            key: egui::Key::ArrowRight,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::CTRL,
        },
    ]);
    let _ = show_markdown_frame(&context, &mut editor, &mut source, input);
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );

    assert_eq!(source, "ab  cd");
    assert_eq!(editor.source_selection(), Some(Selection::caret(4)));

    let context = egui::Context::default();
    context.set_os(egui::os::OperatingSystem::Windows);
    let (mut editor, editor_id) = editor_with_active("ab cd", 2);
    let mut source = "ab cd".to_owned();
    context.memory_mut(|memory| memory.request_focus(editor_id));
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );
    let mut input = egui::RawInput::default();
    input.events.extend([
        egui::Event::Key {
            key: egui::Key::ArrowRight,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::CTRL,
        },
        egui::Event::Text("x".to_owned()),
    ]);
    let _ = show_markdown_frame(&context, &mut editor, &mut source, input);
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );
    assert_eq!(source, "ab xcd");
    assert_eq!(editor.source_selection(), Some(Selection::caret(4)));
}

#[test]
fn pending_inline_reopen_preserves_interleaved_event_order() {
    let prepare_pending = || {
        let context = egui::Context::default();
        let (mut editor, editor_id) = editor_with_active("**hello**", 7);
        let mut source = "**hello**".to_owned();
        context.memory_mut(|memory| memory.request_focus(editor_id));
        let _ = show_markdown_frame(
            &context,
            &mut editor,
            &mut source,
            egui::RawInput::default(),
        );
        let mut enter = egui::RawInput::default();
        enter.events.push(enter_key());
        let _ = show_markdown_frame(&context, &mut editor, &mut source, enter);
        assert_eq!(source, format!("**hello**{}", platform_eol()));
        (context, editor, source)
    };

    let (context, mut editor, mut source) = prepare_pending();
    let mut enter_then_text = egui::RawInput::default();
    enter_then_text
        .events
        .extend([enter_key(), egui::Event::Text("x".to_owned())]);
    let _ = show_markdown_frame(&context, &mut editor, &mut source, enter_then_text);
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );
    assert_eq!(source, format!("**hello**{0}{0}x", platform_eol()));

    let (context, mut editor, mut source) = prepare_pending();
    let mut text_around_enter = egui::RawInput::default();
    text_around_enter.events.extend([
        egui::Event::Text("a".to_owned()),
        enter_key(),
        egui::Event::Text("b".to_owned()),
    ]);
    let _ = show_markdown_frame(&context, &mut editor, &mut source, text_around_enter);
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );
    assert_eq!(source, format!("**hello**{0}**a**{0}**b**", platform_eol()));

    let (context, mut editor, mut source) = prepare_pending();
    let mut native_text = egui::RawInput::default();
    native_text.events.extend([
        egui::Event::Key {
            key: egui::Key::B,
            physical_key: Some(egui::Key::B),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
        egui::Event::Text("b".to_owned()),
    ]);
    let _ = show_markdown_frame(&context, &mut editor, &mut source, native_text);
    assert_eq!(source, format!("**hello**{}**b**", platform_eol()));
}

#[test]
fn markdown_format_shortcut_stays_behind_earlier_text() {
    let bold_shortcut = || egui::Event::Key {
        key: egui::Key::B,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    };
    let run = |events: Vec<egui::Event>| {
        let context = egui::Context::default();
        let (mut editor, editor_id) = editor_with_active("ab", 1);
        let mut source = "ab".to_owned();
        context.memory_mut(|memory| memory.request_focus(editor_id));
        let _ = show_markdown_frame(
            &context,
            &mut editor,
            &mut source,
            egui::RawInput::default(),
        );
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let _ = show_markdown_frame(&context, &mut editor, &mut source, input);
        for _ in 0..4 {
            if !editor.has_deferred_input() {
                break;
            }
            let _ = show_markdown_frame(
                &context,
                &mut editor,
                &mut source,
                egui::RawInput::default(),
            );
        }
        source
    };

    assert_eq!(
        run(vec![egui::Event::Text("x".to_owned()), bold_shortcut()]),
        "axb"
    );
    assert_eq!(
        run(vec![
            egui::Event::Text("x".to_owned()),
            bold_shortcut(),
            egui::Event::Text("y".to_owned()),
        ]),
        "ax**y**b"
    );
    assert_eq!(
        run(vec![bold_shortcut(), egui::Event::Text("x".to_owned())]),
        "a**x**b"
    );
    assert_eq!(
        run(vec![
            egui::Event::PointerMoved(egui::pos2(1.0, 1.0)),
            bold_shortcut(),
            egui::Event::Text("x".to_owned()),
        ]),
        "a**x**b"
    );

    let context = egui::Context::default();
    let (mut editor, editor_id) = editor_with_active("ab", 1);
    editor
        .active
        .as_mut()
        .expect("fixture should have an active editor")
        .selection = CharSelection::new(0, 2);
    let mut source = "ab".to_owned();
    context.memory_mut(|memory| memory.request_focus(editor_id));
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );
    let input = egui::RawInput {
        events: vec![bold_shortcut(), bold_shortcut()],
        ..Default::default()
    };
    let _ = show_markdown_frame(&context, &mut editor, &mut source, input);
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );
    assert_eq!(source, "**ab**");
    assert_eq!(editor.deferred_input_events.len(), 0);
}

#[test]
fn globally_restored_markdown_input_keeps_editor_ownership_after_focus_loss() {
    let context = egui::Context::default();
    let (mut editor, editor_id) = editor_with_active("ab", 1);
    let mut source = "ab".to_owned();
    context.memory_mut(|memory| memory.request_focus(editor_id));
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );
    let mut input = egui::RawInput::default();
    input.events.extend([
        egui::Event::Text("x".to_owned()),
        egui::Event::Key {
            key: egui::Key::B,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        },
        egui::Event::PointerMoved(egui::pos2(1.0, 1.0)),
    ]);
    let _ = show_markdown_frame(&context, &mut editor, &mut source, input);
    assert_eq!(source, "axb");

    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        assert!(editor.restore_deferred_input(ui));
        ui.memory_mut(|memory| memory.request_focus(egui::Id::unique("other-control")));
        assert_eq!(editor.show(ui, &mut source), MarkdownShowOutcome::Unchanged);
    });

    assert_eq!(source, "axb");
    assert!(
        editor
            .active
            .as_ref()
            .expect("active block should remain open")
            .command_is_active(MarkdownCommand::Bold)
    );
    assert!(editor.has_deferred_input());
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );
    assert!(!editor.has_deferred_input());
}

#[test]
fn focus_changing_prefix_releases_a_deferred_markdown_shortcut() {
    let context = egui::Context::default();
    let (mut editor, editor_id) = editor_with_active("ab", 1);
    let mut source = "ab".to_owned();
    context.memory_mut(|memory| memory.request_focus(editor_id));
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );
    let input = egui::RawInput {
        events: vec![
            egui::Event::PointerButton {
                pos: egui::pos2(1.0, 1.0),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::Key {
                key: egui::Key::B,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            },
        ],
        ..Default::default()
    };
    let _ = context.run_headless_ui(input, |ui| editor.serialize_next_custom_input(ui));
    assert!(editor.has_deferred_input());
    assert!(!editor.deferred_input_owns_editor);

    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        assert!(!editor.restore_deferred_input(ui));
        ui.memory_mut(|memory| memory.request_focus(egui::Id::unique("other-control")));
        assert_eq!(editor.show(ui, &mut source), MarkdownShowOutcome::Unchanged);
    });

    assert_eq!(source, "ab");
}

#[test]
fn markdown_enter_then_escape_does_not_write_an_empty_marker_pair() {
    let context = egui::Context::default();
    let (mut editor, editor_id) = editor_with_active("**hello**", 7);
    let mut source = "**hello**".to_owned();
    context.memory_mut(|memory| memory.request_focus(editor_id));
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );

    let mut enter = egui::RawInput::default();
    enter.events.push(enter_key());
    let _ = show_markdown_frame(&context, &mut editor, &mut source, enter);

    let mut escape = egui::RawInput::default();
    escape.events.push(egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = show_markdown_frame(&context, &mut editor, &mut source, escape);
    assert_eq!(source, format!("**hello**{}", platform_eol()));
    assert!(!source.contains("****"));
    assert!(!editor.is_editing());
}

#[test]
fn markdown_escape_serializes_with_text_in_both_orders() {
    let escape = || egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let run = |events: Vec<egui::Event>| {
        let context = egui::Context::default();
        let (mut editor, editor_id) = editor_with_active("ab", 1);
        let mut source = "ab".to_owned();
        context.memory_mut(|memory| memory.request_focus(editor_id));
        let _ = show_markdown_frame(
            &context,
            &mut editor,
            &mut source,
            egui::RawInput::default(),
        );
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let _ = show_markdown_frame(&context, &mut editor, &mut source, input);
        let _ = show_markdown_frame(
            &context,
            &mut editor,
            &mut source,
            egui::RawInput::default(),
        );
        (source, editor.is_editing())
    };

    assert_eq!(
        run(vec![escape(), egui::Event::Text("x".to_owned())]),
        ("ab".to_owned(), false)
    );
    assert_eq!(
        run(vec![egui::Event::Text("x".to_owned()), escape()]),
        ("axb".to_owned(), false)
    );
}

#[test]
fn inline_commands_toggle_existing_markers_without_losing_the_selection() {
    let bold = apply_markdown_command("cafe", 0..4, MarkdownCommand::Bold);
    let plain = apply_markdown_command(&bold.text, bold.selection, MarkdownCommand::Bold);
    assert_eq!(plain.text, "cafe");
    assert_eq!(plain.selection, 0..4);

    let both = apply_markdown_command("**cafe**", 2..6, MarkdownCommand::Italic);
    assert_eq!(both.text, "***cafe***");
    assert_eq!(both.selection, 3..7);
    let strong = apply_markdown_command(&both.text, both.selection, MarkdownCommand::Italic);
    assert_eq!(strong.text, "**cafe**");
    assert_eq!(strong.selection, 2..6);

    let empty = apply_markdown_command("Text ", 5..5, MarkdownCommand::Bold);
    assert_eq!(empty.text, "Text ****");
    assert_eq!(empty.selection, 7..7);
    let restored =
        apply_markdown_command(&empty.text, empty.selection.clone(), MarkdownCommand::Bold);
    assert_eq!(restored, empty);
}

#[test]
fn inline_commands_do_not_remove_literal_or_malformed_marker_runs() {
    let source = "** text **";
    let selection = 2..8;

    assert!(!markdown_command_is_active(
        source,
        selection.clone(),
        MarkdownCommand::Bold,
    ));
    assert_eq!(
        apply_markdown_command(source, selection.clone(), MarkdownCommand::Bold),
        CommandResult {
            text: source.to_owned(),
            selection,
        }
    );
}

#[test]
fn inline_commands_fail_closed_for_ambiguous_delimiter_depths() {
    for (source, selection, command) in [
        ("``code``", 2..6, MarkdownCommand::InlineCode),
        ("``code`x``", 2..8, MarkdownCommand::InlineCode),
        ("`` `x` ``", 4..5, MarkdownCommand::InlineCode),
        ("****text****", 4..8, MarkdownCommand::Bold),
        ("*****text*****", 5..9, MarkdownCommand::Italic),
    ] {
        assert!(
            !markdown_command_is_active(source, selection.clone(), command,),
            "{source}"
        );
        assert_eq!(
            apply_markdown_command(source, selection.clone(), command),
            CommandResult {
                text: source.to_owned(),
                selection,
            }
        );
    }
}

#[test]
fn empty_caret_commands_never_remove_unparsed_literal_delimiters() {
    for (source, selection, command) in [
        ("**", 1..1, MarkdownCommand::Italic),
        ("****", 2..2, MarkdownCommand::Bold),
        ("``", 1..1, MarkdownCommand::InlineCode),
    ] {
        assert!(!markdown_command_is_active(
            source,
            selection.clone(),
            command,
        ));
        assert_eq!(
            apply_markdown_command(source, selection.clone(), command),
            CommandResult {
                text: source.to_owned(),
                selection,
            }
        );
    }
}

#[test]
fn empty_link_selection_inserts_blank_label_and_target() {
    let result = apply_markdown_command("before after", 7..7, MarkdownCommand::Link);

    assert_eq!(result.text, "before []()after");
    assert_eq!(result.selection, 8..8);
}

#[test]
fn paragraph_styles_are_exact_idempotent_operations() {
    let source = "one\n## two\n";
    let selection = 0..source.chars().count();

    let heading = apply_block_style(source, selection, BlockStyle::Heading1);
    assert_eq!(heading.text, "# one\n# two\n");
    let repeated = apply_block_style(
        &heading.text,
        heading.selection.clone(),
        BlockStyle::Heading1,
    );
    assert_eq!(repeated, heading);

    let paragraph = apply_block_style(&heading.text, heading.selection, BlockStyle::Paragraph);
    assert_eq!(paragraph.text, "one\ntwo\n");
    let repeated = apply_block_style(
        &paragraph.text,
        paragraph.selection.clone(),
        BlockStyle::Paragraph,
    );
    assert_eq!(repeated, paragraph);
}

#[test]
fn every_atx_heading_level_is_an_exact_idempotent_style() {
    for (level, style) in BlockStyle::ALL.iter().copied().skip(1).enumerate() {
        let level = level + 1;
        let heading = apply_block_style("plain", 0..5, style);
        assert_eq!(heading.text, format!("{} plain", "#".repeat(level)));
        assert_eq!(
            selected_block_style(&heading.text, heading.selection.clone()),
            BlockStyleState::Uniform(style)
        );

        let repeated = apply_block_style(&heading.text, heading.selection.clone(), style);
        assert_eq!(repeated, heading);
    }
}

#[test]
fn paragraph_styles_preserve_native_and_mixed_line_endings() {
    for source in ["one\r\n## two\r\n", "one\rtwo\r", "one\r\n## two\nthree\r"] {
        let selection = 0..source.chars().count();
        let heading = apply_block_style(source, selection, BlockStyle::Heading2);
        let paragraph = apply_block_style(&heading.text, heading.selection, BlockStyle::Paragraph);

        assert_eq!(paragraph.text, source.replace("## ", ""));
    }
}

#[test]
fn paragraph_style_state_is_exact_and_reports_mixed_content() {
    assert_eq!(
        selected_block_style("plain", 0..5),
        BlockStyleState::Uniform(BlockStyle::Paragraph)
    );
    assert_eq!(
        selected_block_style("# one\n# two", 0..11),
        BlockStyleState::Uniform(BlockStyle::Heading1)
    );
    assert_eq!(
        selected_block_style("### three", 0..9),
        BlockStyleState::Uniform(BlockStyle::Heading3)
    );
    assert_eq!(
        selected_block_style("###### six", 0..10),
        BlockStyleState::Uniform(BlockStyle::Heading6)
    );
    assert_eq!(
        selected_block_style("# one\ntwo", 0..9),
        BlockStyleState::Mixed
    );
    assert_eq!(
        selected_block_style("### three\n#### four", 0..19),
        BlockStyleState::Mixed
    );
    let mixed_with_code = "plain\n# heading\n```\ncode\n```";
    assert_eq!(
        selected_block_style(mixed_with_code, 0..mixed_with_code.chars().count()),
        BlockStyleState::Unavailable
    );
}

#[test]
fn mixed_style_application_preserves_existing_target_lines_byte_exact() {
    let source = " # keep\n## change";
    let result = apply_block_style(source, 0..source.chars().count(), BlockStyle::Heading1);

    assert_eq!(result.text, " # keep\n# change");
    assert_eq!(
        selected_block_style(&result.text, result.selection.clone()),
        BlockStyleState::Uniform(BlockStyle::Heading1)
    );
}

#[test]
fn choosing_the_current_paragraph_style_preserves_a_backward_selection() {
    let mut active = ActiveBlock::new(0..5, "plain".to_owned(), 1);
    active.selection = CharSelection::new(4, 1);
    active.request_focus = false;

    active.apply_block_style(BlockStyle::Paragraph);

    assert!(!active.dirty);
    assert_eq!(active.pending_origin, None);
    assert!(active.request_focus);
    assert_eq!(active.draft, "plain");
    assert_eq!(active.selection, CharSelection::new(4, 1));
}

#[test]
fn paragraph_styles_follow_parser_verified_atx_syntax() {
    let cases = [
        (" # Heading", BlockStyle::Heading1, "Heading"),
        ("#\tHeading", BlockStyle::Heading1, "Heading"),
        ("## Heading ##", BlockStyle::Heading2, "Heading"),
        ("  ####\tHeading  ### \t", BlockStyle::Heading4, "Heading"),
        ("######", BlockStyle::Heading6, ""),
    ];

    for (source, style, expected_paragraph) in cases {
        let selection = 0..source.chars().count();
        assert_eq!(
            selected_block_style(source, selection.clone()),
            BlockStyleState::Uniform(style),
            "unexpected style for {source:?}"
        );
        assert_eq!(
            apply_block_style(source, selection.clone(), style),
            CommandResult {
                text: source.to_owned(),
                selection: selection.clone(),
            },
            "reselecting {style:?} must be byte-exact for {source:?}"
        );
        assert_eq!(
            apply_block_style(source, selection, BlockStyle::Paragraph).text,
            expected_paragraph,
            "demoting {source:?} must remove only parser-owned ATX syntax"
        );
    }
}

#[test]
fn paragraph_styles_fail_closed_outside_top_level_paragraphs_and_atx_headings() {
    for (source, selection) in [
        ("```\n# keep\n```", 4..10),
        ("    # keep", 0..10),
        ("Heading\n=======", 0..15),
        ("> # keep", 0..8),
        ("x ###", 0..5),
        ("#######", 0..7),
        ("trailing ## \t", 0..13),
        ("  leading", 0..9),
    ] {
        assert_eq!(
            selected_block_style(source, selection.clone()),
            BlockStyleState::Unavailable,
            "unsupported structure must be reported for {source:?}"
        );
        assert_eq!(
            apply_block_style(source, selection.clone(), BlockStyle::Paragraph),
            CommandResult {
                text: source.to_owned(),
                selection: selection.clone(),
            },
            "unsupported structure must remain byte-exact for {source:?}"
        );
        assert_eq!(
            apply_block_style(source, selection.clone(), BlockStyle::Heading1),
            CommandResult {
                text: source.to_owned(),
                selection,
            },
            "unsafe promotion must remain byte-exact for {source:?}"
        );
    }
}

#[test]
fn line_commands_toggle_without_losing_final_newline() {
    let added = apply_markdown_command("one\ntwo\n", 0..7, MarkdownCommand::BulletedList);
    assert_eq!(added.text, "- one\n- two\n");

    let removed = apply_markdown_command(
        &added.text,
        0..added.text.chars().count(),
        MarkdownCommand::BulletedList,
    );
    assert_eq!(removed.text, "one\ntwo\n");
}

#[test]
fn line_commands_change_only_the_selected_logical_lines() {
    let result = apply_markdown_command("one\ntwo\nthree", 4..7, MarkdownCommand::Quote);

    assert_eq!(result.text, "one\n> two\nthree");
    assert_eq!(result.selection, 6..9);
}

#[test]
fn line_commands_preserve_crlf_cr_and_mixed_endings() {
    for source in ["one\r\ntwo\r\n", "one\rtwo\r", "one\r\ntwo\nthree\r"] {
        let added =
            apply_markdown_command(source, 0..source.chars().count(), MarkdownCommand::Quote);
        let removed = apply_markdown_command(
            &added.text,
            0..added.text.chars().count(),
            MarkdownCommand::Quote,
        );

        assert_eq!(removed.text, source);
    }
}

#[test]
fn selected_link_keeps_label_without_inventing_a_target_and_toggles_off() {
    let result = apply_markdown_command("Read Noter", 5..10, MarkdownCommand::Link);

    assert_eq!(result.text, "Read [Noter]()");
    assert_eq!(result.selection, 13..13);

    let plain = apply_markdown_command(&result.text, 6..11, MarkdownCommand::Link);
    assert_eq!(plain.text, "Read Noter");
    assert_eq!(plain.selection, 5..10);

    let balanced = "Read [Noter](https://example.com/a_(b))";
    let plain = apply_markdown_command(balanced, 6..11, MarkdownCommand::Link);
    assert_eq!(plain.text, "Read Noter");
    assert_eq!(plain.selection, 5..10);
}

#[test]
fn link_toggle_ignores_destination_like_text_inside_a_code_span_label() {
    for (source, selection, expected) in [
        ("[a `](` b](https://example.com)", 1..9, "a `](` b"),
        ("[a `[oops` b](https://example.com)", 1..12, "a `[oops` b"),
    ] {
        assert!(markdown_command_is_active(
            source,
            selection.clone(),
            MarkdownCommand::Link,
        ));

        let plain = apply_markdown_command(source, selection, MarkdownCommand::Link);
        assert_eq!(plain.text, expected);
        assert_eq!(plain.selection, 0..expected.chars().count());
    }
}

#[test]
fn link_command_at_an_existing_link_boundary_does_not_remove_the_link() {
    let source = "[Noter](https://example.com)";

    let before = apply_markdown_command(source, 0..0, MarkdownCommand::Link);
    assert_eq!(before.text, "[]()[Noter](https://example.com)");

    let end = source.chars().count();
    let after = apply_markdown_command(source, end..end, MarkdownCommand::Link);
    assert_eq!(after.text, "[Noter](https://example.com)[]()");
}

#[test]
fn unsupported_link_forms_do_not_claim_a_reversible_active_state() {
    let reference = "[Noter][site]\n\n[site]: https://example.com";
    assert!(!markdown_command_is_active(
        reference,
        1..6,
        MarkdownCommand::Link,
    ));
    assert_eq!(
        apply_markdown_command(reference, 1..6, MarkdownCommand::Link).text,
        reference,
    );

    let autolink = "<https://example.com>";
    assert!(!markdown_command_is_active(
        autolink,
        2..10,
        MarkdownCommand::Link,
    ));
    assert_eq!(
        apply_markdown_command(autolink, 2..10, MarkdownCommand::Link).text,
        autolink,
    );
}

#[test]
fn link_command_fails_closed_when_selected_source_breaks_the_label() {
    for source in ["a]b", "a\\"] {
        let selection = 0..source.chars().count();
        assert_eq!(
            apply_markdown_command(source, selection.clone(), MarkdownCommand::Link),
            CommandResult {
                text: source.to_owned(),
                selection,
            }
        );
    }
}

#[test]
fn selected_link_target_is_visible_while_it_is_being_edited() {
    let style = egui::Style::default();
    let source = "[Noter](https://example.com)";
    let target_start = source.find("https://").expect("fixture contains a URL");
    let selection = target_start..target_start + "https://example.com".len();
    let reveal = semantic_target_at_selection(source, &selection)
        .expect("the selected URL must be recognized as editable semantic content");

    let job = markdown_edit_layout(source, &style, Some(reveal.clone()));
    let target = job.format_at_byte(egui::text::ByteIndex(reveal.start));

    assert_ne!(target.color, egui::Color32::TRANSPARENT);
    assert!(target.font_id.size > MARKER_FONT_SIZE);
    assert_eq!(target.color, style.visuals.hyperlink_color);
    assert_ne!(target.underline, egui::Stroke::NONE);
}

#[test]
fn empty_link_target_reveals_only_its_editable_parentheses() {
    let style = egui::Style::default();
    let result = apply_markdown_command("Read Noter", 5..10, MarkdownCommand::Link);
    let selection = char_range_to_byte_range(&result.text, result.selection);
    let reveal = semantic_target_at_selection(&result.text, &selection)
        .expect("the empty destination delimiters must be editable");

    assert_eq!(&result.text[reveal.clone()], "()");
    let job = markdown_edit_layout(&result.text, &style, Some(reveal.clone()));
    let opening = job.format_at_byte(egui::text::ByteIndex(reveal.start));
    assert_ne!(opening.color, egui::Color32::TRANSPARENT);
    assert!(opening.font_id.size > MARKER_FONT_SIZE);
    assert_eq!(opening.color, style.visuals.hyperlink_color);
}

#[test]
fn formatting_active_state_matches_markers_and_selected_lines() {
    assert!(markdown_command_is_active(
        "**strong**",
        2..8,
        MarkdownCommand::Bold,
    ));
    assert!(!markdown_command_is_active(
        "**strong**",
        2..8,
        MarkdownCommand::Italic,
    ));
    assert!(markdown_command_is_active(
        "***both***",
        3..7,
        MarkdownCommand::Italic,
    ));
    assert!(markdown_command_is_active(
        "one\n- two\nthree",
        6..9,
        MarkdownCommand::BulletedList,
    ));
    assert!(markdown_command_is_active(
        "Read [Noter]()",
        6..11,
        MarkdownCommand::Link,
    ));
}

#[test]
fn formatting_buttons_expose_stable_accessible_toggle_state() {
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut editor = MarkdownEditor::default();
    editor.activate_with_selection(0..8, "**text**".to_owned(), CharSelection::new(2, 6));

    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(800.0);
        editor.toolbar(ui);
    });

    assert_eq!(
        accesskit_toggled(&output, "Bold"),
        Some(egui::accesskit::Toggled::True)
    );
    assert_eq!(
        accesskit_toggled(&output, "Italic"),
        Some(egui::accesskit::Toggled::False)
    );
}

#[test]
fn focused_editor_shortcuts_use_the_same_reversible_formatting_path() {
    let context = egui::Context::default();
    let mut editor = MarkdownEditor::default();
    let mut source = "text".to_owned();
    editor.activate_with_selection(0..4, source.clone(), CharSelection::new(0, 4));

    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(800.0);
        assert!(!editor.show(ui, &mut source).changed());
    });
    let mut pressed = egui::RawInput::default();
    pressed.events.push(egui::Event::Key {
        key: egui::Key::B,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    });
    let _ = context.run_headless_ui(pressed, |ui| {
        ui.set_width(800.0);
        assert_eq!(
            editor.show(ui, &mut source),
            MarkdownShowOutcome::Changed(EditOrigin::MarkdownFormatting)
        );
    });
    assert_eq!(source, "**text**");

    let mut repeated = egui::RawInput::default();
    repeated.events.push(egui::Event::Key {
        key: egui::Key::B,
        physical_key: None,
        pressed: true,
        repeat: true,
        modifiers: egui::Modifiers::COMMAND,
    });
    let _ = context.run_headless_ui(repeated, |ui| {
        ui.set_width(800.0);
        assert_eq!(editor.show(ui, &mut source), MarkdownShowOutcome::Unchanged);
    });
    assert_eq!(source, "**text**");

    let mut released = egui::RawInput::default();
    released.events.push(egui::Event::Key {
        key: egui::Key::B,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    });
    let _ = context.run_headless_ui(released, |ui| {
        ui.set_width(800.0);
        assert!(!editor.show(ui, &mut source).changed());
    });

    let mut pressed_again = egui::RawInput::default();
    pressed_again.events.push(egui::Event::Key {
        key: egui::Key::B,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    });
    let _ = context.run_headless_ui(pressed_again, |ui| {
        ui.set_width(800.0);
        assert_eq!(
            editor.show(ui, &mut source),
            MarkdownShowOutcome::Changed(EditOrigin::MarkdownFormatting)
        );
    });
    assert_eq!(source, "text");
}

#[test]
fn caret_inside_link_target_reveals_the_target() {
    let source = "[label](https://example.com)";
    let start = source
        .find("https://")
        .expect("the fixture contains a link target");
    let target = start..start + "https://example.com".len();
    for caret in [target.start, target.end] {
        assert_eq!(
            semantic_target_at_selection(source, &(caret..caret)),
            Some(target.clone())
        );
    }
}

#[test]
fn link_target_hides_again_after_the_caret_leaves_it() {
    let source = "[Noter](https://example.com) after";
    let outside = source.len()..source.len();

    assert!(semantic_target_at_selection(source, &outside).is_none());

    let job = markdown_edit_layout(source, &egui::Style::default(), None);
    let target_start = source
        .find("https://")
        .expect("the fixture contains a link target");
    assert_eq!(
        job.format_at_byte(egui::text::ByteIndex(target_start))
            .color,
        egui::Color32::TRANSPARENT
    );
}

#[test]
fn formatted_view_renders_without_mutating_source() {
    let context = egui::Context::default();
    let mut editor = MarkdownEditor::default();
    let mut source = "# Heading\n\nA **formatted** paragraph.\n".to_owned();
    let original = source.clone();

    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(800.0);
        editor.toolbar(ui);
        assert!(!editor.show(ui, &mut source).changed());
    });

    assert_eq!(source, original);
    assert!(!editor.is_editing());
    assert_ne!(output.shapes.len(), 0);
}

#[test]
fn active_and_rendered_blocks_keep_identical_text_bounds_and_wrapping() {
    let source = "A deliberately long paragraph that wraps at a narrow reading width.";
    let width = 240.0;

    let context = egui::Context::default();
    let mut rendered_editor = MarkdownEditor::default();
    let mut rendered_source = source.to_owned();
    let rendered = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(width);
        assert!(!rendered_editor.show(ui, &mut rendered_source).changed());
    });
    let rendered_bounds = rendered
        .shapes
        .iter()
        .find_map(|shape| text_rect(&shape.shape, source))
        .expect("the rendered block should emit its text bounds");

    let context = egui::Context::default();
    let mut active_editor = MarkdownEditor::default();
    active_editor.activate_first_block(source);
    let mut active_source = source.to_owned();
    let active = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(width);
        assert!(!active_editor.show(ui, &mut active_source).changed());
    });
    let active_bounds = active
        .shapes
        .iter()
        .find_map(|shape| text_rect(&shape.shape, source))
        .expect("the active block should emit its text bounds");

    assert_eq!(active_source, source);
    assert!(
        (active_bounds.left() - rendered_bounds.left()).abs() <= f32::EPSILON,
        "editing shifted the block horizontally: rendered={rendered_bounds:?}, active={active_bounds:?}"
    );
    assert!(
        (active_bounds.size() - rendered_bounds.size()).length() <= f32::EPSILON,
        "editing changed the block's wrapping: rendered={rendered_bounds:?}, active={active_bounds:?}"
    );
}

#[test]
fn clicking_formatted_content_keeps_its_editor_active() {
    let context = egui::Context::default();
    let mut editor = MarkdownEditor::default();
    let mut source = "Select this text".to_owned();
    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(800.0);
        assert!(!editor.show(ui, &mut source).changed());
    });
    let position = output
        .shapes
        .iter()
        .find_map(|shape| first_text_rect(&shape.shape))
        .expect("formatted content should emit a text shape")
        .center();

    let mut press = egui::RawInput::default();
    press.events.push(egui::Event::PointerMoved(position));
    press.events.push(egui::Event::PointerButton {
        pos: position,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = context.run_headless_ui(press, |ui| {
        ui.set_width(800.0);
        let _ = editor.show(ui, &mut source);
    });

    let mut release = egui::RawInput::default();
    release.events.push(egui::Event::PointerMoved(position));
    release.events.push(egui::Event::PointerButton {
        pos: position,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = context.run_headless_ui(release, |ui| {
        ui.set_width(800.0);
        let _ = editor.show(ui, &mut source);
    });

    assert!(editor.is_editing());
    assert_eq!(source, "Select this text");
}

#[test]
fn accesskit_click_activates_the_first_rendered_source_caret() {
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut editor = MarkdownEditor::default();
    let mut source = "# Heading".to_owned();
    let rendered = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(800.0);
        assert!(!editor.show(ui, &mut source).changed());
    });
    let block = accesskit_node_id_by_value(&rendered, "Heading");

    let mut click = egui::RawInput::default();
    click.events.push(egui::Event::AccessKitActionRequest(
        egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Click,
            target_tree: egui::accesskit::TreeId::ROOT,
            target_node: block,
            data: None,
        },
    ));
    let _ = context.run_headless_ui(click, |ui| {
        ui.set_width(800.0);
        assert!(!editor.show(ui, &mut source).changed());
    });

    assert!(editor.is_editing());
    assert_eq!(editor.source_selection(), Some(Selection::caret(2)));
    assert_eq!(source, "# Heading");
}

#[test]
fn focused_formatted_content_activates_from_enter_and_space() {
    for key in [egui::Key::Enter, egui::Key::Space] {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut editor = MarkdownEditor::default();
        let mut source = "Keyboard block".to_owned();
        let rendered = context.run_headless_ui(egui::RawInput::default(), |ui| {
            ui.set_width(800.0);
            assert!(!editor.show(ui, &mut source).changed());
        });
        let block = accesskit_node_id_by_value(&rendered, "Keyboard block");

        let mut focus = egui::RawInput::default();
        focus.events.push(egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Focus,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: block,
                data: None,
            },
        ));
        let _ = context.run_headless_ui(focus, |ui| {
            ui.set_width(800.0);
            assert!(!editor.show(ui, &mut source).changed());
        });

        let mut activate = egui::RawInput::default();
        activate.events.push(egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = context.run_headless_ui(activate, |ui| {
            ui.set_width(800.0);
            assert!(!editor.show(ui, &mut source).changed());
        });

        assert!(editor.is_editing(), "{key:?} should activate the block");
        assert_eq!(editor.source_selection(), Some(Selection::caret(0)));
        assert_eq!(source, "Keyboard block");
    }
}

#[test]
fn active_markdown_editor_has_a_stable_accessible_name() {
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut editor = MarkdownEditor::default();
    let mut source = "Accessible source".to_owned();
    editor.activate_first_block(&source);

    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(800.0);
        assert!(!editor.show(ui, &mut source).changed());
    });

    assert_eq!(
        accesskit_role_and_value(&output, "Markdown source editor"),
        (
            egui::accesskit::Role::MultilineTextInput,
            Some("Accessible source".to_owned())
        )
    );
}

#[test]
fn first_drag_on_formatted_content_becomes_an_actionable_source_selection() {
    let context = egui::Context::default();
    let mut editor = MarkdownEditor::default();
    let mut source = "Select this text directly".to_owned();
    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(800.0);
        assert!(!editor.show(ui, &mut source).changed());
    });
    let rect = output
        .shapes
        .iter()
        .find_map(|shape| first_text_rect(&shape.shape))
        .expect("formatted content should emit a text shape");
    let start = egui::pos2(rect.width().mul_add(0.30, rect.left()), rect.center().y);
    let end = egui::pos2(rect.width().mul_add(0.72, rect.left()), rect.center().y);

    let mut press = egui::RawInput::default();
    press.events.push(egui::Event::PointerMoved(start));
    press.events.push(egui::Event::PointerButton {
        pos: start,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = context.run_headless_ui(press, |ui| {
        ui.set_width(800.0);
        let _ = editor.show(ui, &mut source);
    });

    let mut drag = egui::RawInput::default();
    drag.events.push(egui::Event::PointerMoved(end));
    let _ = context.run_headless_ui(drag, |ui| {
        ui.set_width(800.0);
        let _ = editor.show(ui, &mut source);
    });

    let mut release = egui::RawInput::default();
    release.events.push(egui::Event::PointerMoved(end));
    release.events.push(egui::Event::PointerButton {
        pos: end,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = context.run_headless_ui(release, |ui| {
        ui.set_width(800.0);
        let _ = editor.show(ui, &mut source);
    });

    let selection = editor
        .source_selection()
        .expect("releasing the drag should activate its source range");
    assert_ne!(selection.anchor(), selection.active());
    assert!(selection.anchor() <= source.len());
    assert!(selection.active() <= source.len());

    editor.apply_command(MarkdownCommand::Bold);
    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(800.0);
        assert_eq!(
            editor.show(ui, &mut source),
            MarkdownShowOutcome::Changed(EditOrigin::MarkdownFormatting)
        );
    });
    assert_eq!(source.matches("**").count(), 2);
}

#[test]
fn rendered_drag_selection_preserves_source_boundaries_and_direction() {
    let first = RenderedSourceCursor {
        block_start: 0,
        rendered_index: 1,
        selection_start: 2,
        selection_end: 1,
    };
    let second = RenderedSourceCursor {
        block_start: 20,
        rendered_index: 4,
        selection_start: 28,
        selection_end: 26,
    };

    let mut drag = RenderedDragSelection::new(first);
    assert_eq!(drag.source_selection(), Selection::caret(2));
    drag.active = second;
    assert_eq!(drag.source_selection(), Selection::new(2, 26));

    let mut drag = RenderedDragSelection::new(second);
    drag.active = first;
    assert_eq!(drag.source_selection(), Selection::new(26, 2));
}

#[test]
fn pointer_gone_cancels_cross_block_drag_while_primary_button_remains_down() {
    let context = egui::Context::default();
    let mut editor = MarkdownEditor::default();
    let mut source = "First\n\nSecond".to_owned();
    let original = source.clone();
    let initial = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );
    let start = rendered_text_rect(&initial, "First").center();
    let end = rendered_text_rect(&initial, "Second").center();

    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        pointer_input(start, Some(true)),
    );
    let _ = show_markdown_frame(&context, &mut editor, &mut source, pointer_input(end, None));
    let expected_cancel = Selection::caret(
        editor
            .rendered_drag
            .expect("drag should be live before cancel")
            .anchor
            .selection_start,
    );
    assert!(editor.rendered_drag.is_some());

    let mut pointer_gone = egui::RawInput::default();
    pointer_gone.events.push(egui::Event::PointerGone);
    let _ = show_markdown_frame(&context, &mut editor, &mut source, pointer_gone);

    assert!(context.input(|input| { input.pointer.button_down(egui::PointerButton::Primary) }));
    assert!(editor.rendered_drag.is_none());
    assert_eq!(
        editor.source_selection(),
        Some(expected_cancel),
        "cancel must collapse to the drag origin, not retain the aborted range"
    );
    assert_eq!(source, original);
    assert!(
        !context
            .plugin::<egui::text_selection::LabelSelectionState>()
            .lock()
            .has_selection()
    );
}

#[test]
fn window_focus_loss_cancels_cross_block_drag_while_primary_button_remains_down() {
    let context = egui::Context::default();
    let mut editor = MarkdownEditor::default();
    let mut source = "First\n\nSecond".to_owned();
    let original = source.clone();
    let initial = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );
    let start = rendered_text_rect(&initial, "First").center();
    let end = rendered_text_rect(&initial, "Second").center();

    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        pointer_input(start, Some(true)),
    );
    let _ = show_markdown_frame(&context, &mut editor, &mut source, pointer_input(end, None));
    let expected_cancel = Selection::caret(
        editor
            .rendered_drag
            .expect("drag should be live before cancel")
            .anchor
            .selection_start,
    );
    assert!(editor.rendered_drag.is_some());

    let mut focus_lost = egui::RawInput::default();
    focus_lost.events.push(egui::Event::WindowFocused(false));
    let _ = show_markdown_frame(&context, &mut editor, &mut source, focus_lost);

    assert!(context.input(|input| { input.pointer.button_down(egui::PointerButton::Primary) }));
    assert!(editor.rendered_drag.is_none());
    assert!(!editor.is_editing());
    assert_eq!(
        editor.source_selection(),
        Some(expected_cancel),
        "focus-loss cancel collapses to the drag origin"
    );
    assert_eq!(source, original);
    assert!(
        !context
            .plugin::<egui::text_selection::LabelSelectionState>()
            .lock()
            .has_selection()
    );

    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        pointer_input(end, Some(false)),
    );
    assert!(!editor.is_editing());
    // The cancel caret was reported in the previous frame; without an active
    // edit the editor itself does not retain a finished selection.
    assert_eq!(editor.source_selection(), None);
    assert_eq!(source, original);
}

#[test]
fn touch_release_followed_by_pointer_gone_activates_the_completed_selection() {
    let context = egui::Context::default();
    let mut editor = MarkdownEditor::default();
    let mut source = "First\n\nSecond".to_owned();
    let original = source.clone();
    let ranges = markdown_block_ranges(&source);
    let initial = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );
    let first = rendered_text_rect(&initial, "First");
    let second = rendered_text_rect(&initial, "Second");
    let start = egui::pos2(first.left() + 0.1, first.center().y);
    let drag_point = second.center();
    let end = egui::pos2(second.right() - 0.1, second.center().y);

    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        pointer_input(start, Some(true)),
    );
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        pointer_input(drag_point, None),
    );
    assert!(editor.rendered_drag.is_some());

    let mut touch_release = pointer_input(end, Some(false));
    touch_release.events.push(egui::Event::PointerGone);
    let _ = show_markdown_frame(&context, &mut editor, &mut source, touch_release);

    assert!(editor.rendered_drag.is_none());
    assert_eq!(source, original);
    assert_eq!(
        editor.source_selection(),
        Some(Selection::new(ranges[0].start, ranges[1].end))
    );
    assert_eq!(
        editor
            .active
            .as_ref()
            .map(|active| active.source_range.clone()),
        Some(ranges[0].start..ranges[1].end)
    );
}

#[test]
fn drag_autoscroll_is_time_based_bounded_and_directional() {
    let clip = egui::Rect::from_min_max(egui::pos2(0.0, 10.0), egui::pos2(100.0, 110.0));
    let sixty_hz = 1.0 / 60.0;
    let one_twenty_hz = 1.0 / 120.0;
    let sixty_hz_maximum = DRAG_AUTOSCROLL_MAX_SPEED * sixty_hz;
    let delayed_frame_maximum = DRAG_AUTOSCROLL_MAX_SPEED * DRAG_AUTOSCROLL_MAX_FRAME_SECONDS;

    assert!(rendered_drag_scroll_delta(60.0, clip, sixty_hz).abs() <= f32::EPSILON);
    assert!(
        (rendered_drag_scroll_delta(10.0, clip, sixty_hz) - sixty_hz_maximum).abs() <= f32::EPSILON
    );
    assert!(
        (rendered_drag_scroll_delta(110.0, clip, sixty_hz) + sixty_hz_maximum).abs()
            <= f32::EPSILON
    );
    assert!(rendered_drag_scroll_delta(20.0, clip, sixty_hz) > 0.0);
    assert!(rendered_drag_scroll_delta(100.0, clip, sixty_hz) < 0.0);
    assert!(rendered_drag_scroll_delta(f32::NAN, clip, sixty_hz).abs() <= f32::EPSILON);
    assert!(rendered_drag_scroll_delta(10.0, clip, f32::NAN).abs() <= f32::EPSILON);
    assert!(rendered_drag_scroll_delta(10.0, clip, 0.0).abs() <= f32::EPSILON);
    let doubled_fast_frame = rendered_drag_scroll_delta(10.0, clip, one_twenty_hz) * 2.0;
    assert!(
        (doubled_fast_frame - rendered_drag_scroll_delta(10.0, clip, sixty_hz)).abs()
            <= f32::EPSILON
    );
    assert!(
        (rendered_drag_scroll_delta(10.0, clip, 1.0) - delayed_frame_maximum).abs() <= f32::EPSILON
    );
}

#[test]
fn pending_activation_remap_preserves_direction_and_fails_on_overlap() {
    let replaced = 4..8;
    assert_eq!(
        remap_disjoint_selection(Selection::new(12, 2), &replaced, 7),
        Some(Selection::new(15, 2))
    );
    assert_eq!(
        remap_disjoint_selection(Selection::new(12, 2), &replaced, 1),
        Some(Selection::new(9, 2))
    );
    assert_eq!(
        remap_disjoint_selection(Selection::new(6, 2), &replaced, 4),
        None
    );
}

#[test]
fn pointer_drag_selects_forward_across_inactive_markdown_blocks() {
    let context = egui::Context::default();
    let mut editor = MarkdownEditor::default();
    let mut source = "Alpha\r\n\r\nBeta é\n\nGamma".to_owned();
    let original = source.clone();
    let ranges = markdown_block_ranges(&source);
    assert_eq!(ranges.len(), 3);

    let initial = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );
    let first = rendered_text_rect(&initial, "Alpha");
    let second = rendered_text_rect(&initial, "Beta é");
    let start = egui::pos2(first.left() + 0.1, first.center().y);
    let end = egui::pos2(second.right() - 0.1, second.center().y);

    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        pointer_input(start, Some(true)),
    );
    let _ = show_markdown_frame(&context, &mut editor, &mut source, pointer_input(end, None));
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        pointer_input(end, Some(false)),
    );

    assert_eq!(source, original);
    assert_eq!(
        editor.source_selection(),
        Some(Selection::new(ranges[0].start, ranges[1].end))
    );
    let active = editor
        .active
        .as_ref()
        .expect("cross-block selection should activate one native editor");
    assert_eq!(active.source_range, ranges[0].start..ranges[1].end);
    assert_eq!(active.draft, &original[ranges[0].start..ranges[1].end]);

    let mut replace = egui::RawInput::default();
    replace.events.push(egui::Event::Text("X".to_owned()));
    let _ = show_markdown_frame(&context, &mut editor, &mut source, replace);
    assert_eq!(source, format!("X{}", &original[ranges[1].end..]));
}

#[test]
fn pointer_drag_selects_backward_across_unicode_and_hidden_syntax() {
    let context = egui::Context::default();
    let mut editor = MarkdownEditor::default();
    let mut source = "**Alpha**\n\n_Béta_\r\n\rGamma".to_owned();
    let original = source.clone();
    let ranges = markdown_block_ranges(&source);
    assert_eq!(ranges.len(), 3);

    let initial = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );
    let first = rendered_text_rect(&initial, "Alpha");
    let third = rendered_text_rect(&initial, "Gamma");
    let start = egui::pos2(third.right() - 0.1, third.center().y);
    let end = egui::pos2(first.left() + 0.1, first.center().y);

    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        pointer_input(start, Some(true)),
    );
    let _ = show_markdown_frame(&context, &mut editor, &mut source, pointer_input(end, None));
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        pointer_input(end, Some(false)),
    );

    let selection = editor
        .source_selection()
        .expect("reverse cross-block drag should activate its source selection");
    assert_eq!(source, original);
    assert_eq!(selection.anchor(), ranges[2].end);
    assert_eq!(selection.active(), ranges[0].start + "**".len());
    assert!(selection.anchor() > selection.active());
    assert!(source.is_char_boundary(selection.anchor()));
    assert!(source.is_char_boundary(selection.active()));
}

#[test]
fn cross_block_drag_retires_an_older_active_edit_without_losing_input() {
    let context = egui::Context::default();
    let mut editor = MarkdownEditor::default();
    let mut source = "First\n\nSecond\n\nThird".to_owned();
    assert!(editor.restore_source_selection_with_focus(
        &source,
        Selection::caret("First".len()),
        true,
    ));

    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Text("!".to_owned()));
    let _ = show_markdown_frame(&context, &mut editor, &mut source, input);
    assert_eq!(source, "First!\n\nSecond\n\nThird");
    let ranges = markdown_block_ranges(&source);

    let rendered = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );
    let second = rendered_text_rect(&rendered, "Second");
    let third = rendered_text_rect(&rendered, "Third");
    let start = egui::pos2(second.left() + 0.1, second.center().y);
    let end = egui::pos2(third.right() - 0.1, third.center().y);

    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        pointer_input(start, Some(true)),
    );
    let _ = show_markdown_frame(&context, &mut editor, &mut source, pointer_input(end, None));
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        pointer_input(end, Some(false)),
    );

    assert_eq!(source, "First!\n\nSecond\n\nThird");
    assert_eq!(
        editor.source_selection(),
        Some(Selection::new(ranges[1].start, ranges[2].end))
    );
    assert_eq!(
        editor
            .active
            .as_ref()
            .map(|active| active.source_range.clone()),
        Some(ranges[1].start..ranges[2].end)
    );
}

#[test]
fn same_frame_text_commit_remaps_a_new_cross_block_drag() {
    let context = egui::Context::default();
    let mut editor = MarkdownEditor::default();
    let mut source = "First\n\nSecond\n\nThird".to_owned();
    assert!(editor.restore_source_selection_with_focus(
        &source,
        Selection::caret("First".len()),
        true,
    ));

    let rendered = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );
    let second = rendered_text_rect(&rendered, "Second");
    let third = rendered_text_rect(&rendered, "Third");
    let start = egui::pos2(second.left() + 0.1, second.center().y);
    let end = egui::pos2(third.right() - 0.1, third.center().y);

    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        pointer_input(start, Some(true)),
    );
    assert!(editor.rendered_drag.is_none());

    let mut commit_and_drag = pointer_input(end, None);
    commit_and_drag
        .events
        .insert(0, egui::Event::Text("é".to_owned()));
    let _ = show_markdown_frame(&context, &mut editor, &mut source, commit_and_drag);
    assert_eq!(source, "Firsté\n\nSecond\n\nThird");
    assert!(editor.rendered_drag.is_some());

    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        pointer_input(end, Some(false)),
    );

    let ranges = markdown_block_ranges(&source);
    assert_eq!(
        editor.source_selection(),
        Some(Selection::new(ranges[1].start, ranges[2].end))
    );
    assert_eq!(
        editor
            .active
            .as_ref()
            .map(|active| active.source_range.clone()),
        Some(ranges[1].start..ranges[2].end)
    );
    let selection = editor
        .source_selection()
        .expect("remapped drag should remain actionable");
    assert!(source.is_char_boundary(selection.anchor()));
    assert!(source.is_char_boundary(selection.active()));
}

#[test]
fn escape_cancels_cross_block_drag_without_residual_selection() {
    let context = egui::Context::default();
    let mut editor = MarkdownEditor::default();
    let mut source = "First\n\nSecond".to_owned();
    let original = source.clone();
    let initial = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );
    let first = rendered_text_rect(&initial, "First");
    let second = rendered_text_rect(&initial, "Second");
    let start = first.center();
    let end = second.center();

    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        pointer_input(start, Some(true)),
    );
    let _ = show_markdown_frame(&context, &mut editor, &mut source, pointer_input(end, None));
    let expected_cancel = Selection::caret(
        editor
            .rendered_drag
            .expect("drag should be live before cancel")
            .anchor
            .selection_start,
    );
    assert!(editor.rendered_drag.is_some());

    let mut cancel = pointer_input(end, None);
    cancel.events.push(egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = show_markdown_frame(&context, &mut editor, &mut source, cancel);
    assert!(editor.rendered_drag.is_none());
    assert!(!editor.is_editing());
    assert_eq!(
        editor.source_selection(),
        Some(expected_cancel),
        "Escape cancel collapses to the drag origin so lagged app selection cannot keep the aborted multi-block range"
    );
    assert_eq!(source, original);
    assert!(
        !context
            .plugin::<egui::text_selection::LabelSelectionState>()
            .lock()
            .has_selection()
    );

    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        pointer_input(end, Some(false)),
    );
    assert!(!editor.is_editing());
    assert_eq!(source, original);
}

#[test]
fn cross_block_drag_keeps_native_scroll_selection_moving() {
    let context = egui::Context::default();
    let mut editor = MarkdownEditor::default();
    let mut source = (1..=30)
        .map(|index| format!("Block {index:02}"))
        .collect::<Vec<_>>()
        .join("\n\n");
    let original = source.clone();
    let scroll_offset = std::cell::Cell::new(0.0);
    {
        let mut show = |input| {
            context.run_headless_ui(input, |ui| {
                ui.set_width(320.0);
                scroll_offset.set(
                    egui::ScrollArea::vertical()
                        .id_salt("cross-block-drag-scroll")
                        .max_height(96.0)
                        .show(ui, |ui| editor.show(ui, &mut source))
                        .state
                        .clamped_offset()
                        .y,
                );
            })
        };

        let initial = show(egui::RawInput::default());
        let first = rendered_text_rect(&initial, "Block 01");
        let start = egui::pos2(first.left() + 2.0, first.center().y);
        let end = egui::pos2(first.left() + 36.0, first.top() + 92.0);
        let _ = show(pointer_input(start, Some(true)));
        for _ in 0..6 {
            let _ = show(pointer_input(end, None));
        }

        assert!(
            scroll_offset.get() > 0.0,
            "native selection should advance the scroll area"
        );
        let _ = show(pointer_input(end, Some(false)));
    }

    let selection = editor
        .source_selection()
        .expect("scrolled drag should activate its source selection");
    assert!(selection.active() > "Block 01".len());
    assert_eq!(source, original);
}

#[test]
fn rendered_selection_mapping_excludes_hidden_markdown_delimiters() {
    let projection = markdown_render_projection("Make **this** bold", &egui::Style::default());
    assert_eq!(projection.job.text, "Make this bold");
    assert_eq!(
        projection
            .source_map
            .source_selection(CharSelection::new(9, 5)),
        CharSelection::new(11, 7)
    );
}

#[test]
fn rendered_entity_mapping_never_places_a_caret_inside_source_syntax() {
    for (source, rendered) in [
        ("&amp;", "&"),
        ("&#38;", "&"),
        ("&#x26;", "&"),
        ("&semi;", ";"),
        ("&fjlig;", "fj"),
        ("&#53;", "5"),
        ("&#x35;", "5"),
    ] {
        let projection = markdown_render_projection(source, &egui::Style::default());
        assert_eq!(projection.job.text, rendered);
        let source_end = source.chars().count();
        let rendered_end = rendered.chars().count();
        assert_eq!(
            projection
                .source_map
                .source_selection(CharSelection::caret(rendered_end)),
            CharSelection::caret(source_end)
        );
        for rendered_character in 0..rendered_end {
            assert_eq!(
                projection.source_map.source_selection(CharSelection::new(
                    rendered_character,
                    rendered_character + 1,
                )),
                CharSelection::new(0, source_end)
            );
        }
        for rendered_cursor in 0..=rendered_end {
            let source_cursor = projection
                .source_map
                .source_selection(CharSelection::caret(rendered_cursor))
                .active;
            assert!(matches!(source_cursor, 0) || source_cursor == source_end);
        }
    }

    let source = "A &semi; &fjlig; &#53; Z";
    let projection = markdown_render_projection(source, &egui::Style::default());
    assert_eq!(projection.job.text, "A ; fj 5 Z");
    for (entity, rendered) in [("&semi;", ";"), ("&fjlig;", "fj"), ("&#53;", "5")] {
        let source_byte = source.find(entity).expect("fixture entity should exist");
        let source_start = source[..source_byte].chars().count();
        let source_end = source_start + entity.chars().count();
        let rendered_byte = projection
            .job
            .text
            .find(rendered)
            .expect("rendered entity should exist");
        let rendered_start = projection.job.text[..rendered_byte].chars().count();
        let rendered_end = rendered_start + rendered.chars().count();
        assert_eq!(
            projection
                .source_map
                .source_selection(CharSelection::new(rendered_start, rendered_end)),
            CharSelection::new(source_start, source_end)
        );
    }
}

#[test]
fn synthesized_text_without_a_source_substring_remains_visible_and_editable_as_source() {
    let source = "&copy;";
    let projection = markdown_render_projection(source, &egui::Style::default());

    assert_eq!(projection.job.text, source);
    assert_eq!(
        projection
            .source_map
            .source_selection(CharSelection::new(1, 5)),
        CharSelection::new(1, 5)
    );
}

#[test]
fn formatting_a_rendered_entity_wraps_the_complete_source_entity() {
    let context = egui::Context::default();
    for (entity, rendered) in [
        ("&amp;", "&"),
        ("&semi;", ";"),
        ("&fjlig;", "fj"),
        ("&#53;", "5"),
        ("&#x35;", "5"),
    ] {
        let mut editor = MarkdownEditor::default();
        let mut source = entity.to_owned();
        let projection = markdown_render_projection(&source, &egui::Style::default());
        let selection = projection
            .source_map
            .source_selection(CharSelection::new(0, rendered.chars().count()));
        editor.activate_with_selection(0..source.len(), source.clone(), selection);
        editor.apply_command(MarkdownCommand::Bold);

        let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
            ui.set_width(800.0);
            assert_eq!(
                editor.show(ui, &mut source),
                MarkdownShowOutcome::Changed(EditOrigin::MarkdownFormatting)
            );
        });

        assert_eq!(source, format!("**{entity}**"));
    }
}

#[test]
fn typing_after_a_rendered_entity_inserts_after_its_complete_source() {
    let context = egui::Context::default();
    for (entity, rendered) in [
        ("&amp;", "&"),
        ("&semi;", ";"),
        ("&fjlig;", "fj"),
        ("&#53;", "5"),
        ("&#x35;", "5"),
    ] {
        let mut editor = MarkdownEditor::default();
        let mut source = entity.to_owned();
        let projection = markdown_render_projection(&source, &egui::Style::default());
        let selection = projection
            .source_map
            .source_selection(CharSelection::caret(rendered.chars().count()));
        editor.activate_with_selection(0..source.len(), source.clone(), selection);

        let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
            ui.set_width(800.0);
            assert!(!editor.show(ui, &mut source).changed());
        });
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Text("X".to_owned()));
        let _ = context.run_headless_ui(input, |ui| {
            ui.set_width(800.0);
            assert_eq!(
                editor.show(ui, &mut source),
                MarkdownShowOutcome::Changed(EditOrigin::MarkdownInput)
            );
        });

        assert_eq!(source, format!("{entity}X"));
    }
}

#[test]
fn text_selection_transferred_to_markdown_can_be_made_bold() {
    let context = egui::Context::default();
    let mut editor = MarkdownEditor::default();
    let mut source = "Make this bold".to_owned();
    let selected = Selection::new(5, 9);
    assert!(editor.restore_source_selection_with_focus(&source, selected, true));

    editor.apply_command(MarkdownCommand::Bold);
    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(800.0);
        assert_eq!(
            editor.show(ui, &mut source),
            MarkdownShowOutcome::Changed(EditOrigin::MarkdownFormatting)
        );
    });

    assert_ne!(output.shapes.len(), 0);
    assert_eq!(source, "Make **this** bold");
    assert_eq!(editor.source_selection(), Some(Selection::new(7, 11)));
}

#[test]
fn inactive_markdown_uses_real_heading_and_strong_weights() {
    type WeightedSections = Vec<(String, Vec<([u8; 4], f32)>)>;

    fn collect_weights(shape: &egui::Shape, weights: &mut WeightedSections) {
        match shape {
            egui::Shape::Text(text) => {
                let job = &text.galley.job;
                for section in &job.sections {
                    weights.push((
                        job.text[section.byte_range.start.0..section.byte_range.end.0].to_owned(),
                        section
                            .format
                            .coords
                            .as_ref()
                            .iter()
                            .map(|(tag, value)| (tag.to_be_bytes(), *value))
                            .collect(),
                    ));
                }
            }
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect_weights(shape, weights);
                }
            }
            _ => {}
        }
    }

    fn has_weight(weights: &WeightedSections, text: &str, expected: f32) -> bool {
        weights.iter().any(|(section, coords)| {
            section == text
                && coords
                    .iter()
                    .any(|(tag, value)| *tag == *b"wght" && value.to_bits() == expected.to_bits())
        })
    }

    let context = egui::Context::default();
    let mut editor = MarkdownEditor::default();
    let mut source = "# Heading\n\nA **bold** paragraph.\n".to_owned();
    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(800.0);
        assert!(!editor.show(ui, &mut source).changed());
    });
    let mut weights = Vec::new();
    for clipped in &output.shapes {
        collect_weights(&clipped.shape, &mut weights);
    }

    assert!(has_weight(&weights, "Heading", HEADING_WEIGHT));
    assert!(has_weight(&weights, "bold", STRONG_WEIGHT));
}

#[test]
fn rendered_markdown_strong_emphasis_uses_distinct_color_in_green_screen_theme() {
    let context = egui::Context::default();
    crate::theme::AppTheme::GreenScreen.apply(&context);
    let style = context.style_of(egui::Theme::Dark);

    let job = markdown_render_layout("plain **bold** text", &style);
    let plain_idx = job.text.find("plain").expect("contains plain text");
    let bold_idx = job.text.find("bold").expect("contains bold text");
    let plain_format = job.format_at_byte(egui::text::ByteIndex(plain_idx));
    let bold_format = job.format_at_byte(egui::text::ByteIndex(bold_idx));

    assert_eq!(plain_format.color, style.visuals.text_color());
    assert_eq!(bold_format.color, style.visuals.strong_text_color());
    assert_ne!(bold_format.color, plain_format.color);
    assert_eq!(bold_format.color, egui::Color32::WHITE);
}

#[test]
fn rendered_markdown_strong_emphasis_uses_distinct_color_in_amber_screen_theme() {
    let context = egui::Context::default();
    crate::theme::AppTheme::AmberScreen.apply(&context);
    let style = context.style_of(egui::Theme::Dark);

    let job = markdown_render_layout("plain **bold** text", &style);
    let plain_idx = job.text.find("plain").expect("contains plain text");
    let bold_idx = job.text.find("bold").expect("contains bold text");
    let plain_format = job.format_at_byte(egui::text::ByteIndex(plain_idx));
    let bold_format = job.format_at_byte(egui::text::ByteIndex(bold_idx));

    assert_eq!(plain_format.color, style.visuals.text_color());
    assert_eq!(bold_format.color, style.visuals.strong_text_color());
    assert_ne!(bold_format.color, plain_format.color);
    assert_eq!(bold_format.color, egui::Color32::WHITE);
}

#[test]
fn rendered_markdown_preserves_word_spacing_and_formats_list_markers() {
    let source = "- **Every feature** should earn its place.\n- Plain item";
    let job = markdown_render_layout(source, &egui::Style::default());

    assert_eq!(
        job.text,
        "• Every feature should earn its place.\n• Plain item"
    );
    assert!(!job.text.contains("featureshould"));
    let feature = job
        .text
        .find("feature")
        .expect("the rendered list contains the strong phrase");
    let format = job.format_at_byte(egui::text::ByteIndex(feature));
    assert!(format.coords.as_ref().iter().any(|(tag, value)| {
        tag.to_be_bytes() == *b"wght" && value.to_bits() == STRONG_WEIGHT.to_bits()
    }));
}

#[test]
fn rendered_markdown_coalesces_only_contiguous_equal_style_runs() {
    let job = markdown_render_layout("plain **bold** tail", &egui::Style::default());
    let sections = job
        .sections
        .iter()
        .map(|section| &job.text[section.byte_range.start.0..section.byte_range.end.0])
        .collect::<Vec<_>>();

    assert_eq!(job.text, "plain bold tail");
    assert_eq!(sections, ["plain ", "bold", " tail"]);
}

#[test]
fn list_marker_projection_rejects_prose_and_missing_space() {
    let style = egui::Style::default();

    assert_eq!(
        markdown_render_layout("word - text", &style).text,
        "word - text"
    );
    assert_eq!(
        markdown_render_layout("-not a list", &style).text,
        "-not a list"
    );
}

#[test]
fn rendered_quote_uses_a_native_visual_marker_without_source_delimiters() {
    let job = markdown_render_layout(
        "> 1984 was a warning, not an instruction manual.",
        &egui::Style::default(),
    );

    assert_eq!(job.text, "1984 was a warning, not an instruction manual.");
    assert!(!job.text.contains('>'));
    assert!(is_block_quote(
        "> 1984 was a warning, not an instruction manual."
    ));
    assert!(!is_block_quote("An ordinary paragraph."));
}

#[test]
fn quote_marker_projection_respects_line_boundaries_and_required_space() {
    let source = "paragraph\n> quoted line";

    assert!(is_quote_marker('>', true, true));
    assert_eq!(
        markdown_render_layout(source, &egui::Style::default()).text,
        "paragraph\nquoted line"
    );
    assert!(!is_quote_marker('>', false, true));
    assert!(!is_quote_marker('>', true, false));
}

#[test]
fn block_marker_projection_tracks_indentation_across_native_line_endings() {
    let source = "- first\r\n  * second\rparagraph * prose\n  > nested";

    assert_eq!(
        markdown_render_layout(source, &egui::Style::default()).text,
        "• first\n  • second\nparagraph * prose\n  nested"
    );
}

#[test]
fn inactive_projection_canonicalizes_crlf_and_cr_with_atomic_source_spans() {
    let source = "one\r\ntwo\rthree";
    let projection = markdown_render_projection(source, &egui::Style::default());

    assert_eq!(projection.job.text, "one\ntwo\nthree");
    assert_eq!(
        projection.source_map.source_span_for_rendered_character,
        vec![
            0..1,
            1..2,
            2..3,
            3..5,
            5..6,
            6..7,
            7..8,
            8..9,
            9..10,
            10..11,
            11..12,
            12..13,
            13..14,
        ]
    );
    assert_eq!(
        projection
            .source_map
            .source_selection(CharSelection::new(3, 4)),
        CharSelection::new(3, 5),
        "selecting the displayed newline must select all of source CRLF"
    );
    assert_eq!(
        projection
            .source_map
            .source_selection(CharSelection::caret(4)),
        CharSelection::caret(5),
        "the cursor after CRLF must skip its unreachable midpoint"
    );
}

#[test]
fn inactive_reference_projection_uses_canonical_rows_without_mutating_source() {
    let source = "[one]: /first\r\n[two]: /second\r[three]: /third";
    let projection = reference_definition_projection(source, &egui::Style::default());

    assert_eq!(
        projection.job.text,
        "[one]: /first\n[two]: /second\n[three]: /third"
    );
    assert_eq!(
        projection
            .source_map
            .source_selection(CharSelection::new(13, 14)),
        CharSelection::new(13, 15)
    );
    assert_eq!(source, "[one]: /first\r\n[two]: /second\r[three]: /third");
}

#[test]
fn active_markdown_layout_hides_delimiters_and_styles_content() {
    let style = egui::Style::default();
    let source = "A **bold** and *italic* [link](https://example.com).";

    let job = markdown_edit_layout(source, &style, None);
    let marker = job.format_at_byte(egui::text::ByteIndex(2));
    let bold = job.format_at_byte(egui::text::ByteIndex(4));
    let italic = job.format_at_byte(egui::text::ByteIndex(17));
    let link = job.format_at_byte(egui::text::ByteIndex(27));

    assert_eq!(job.text, source);
    assert_eq!(marker.color, egui::Color32::TRANSPARENT);
    assert!(marker.font_id.size <= MARKER_FONT_SIZE);
    assert!(bold.coords.as_ref().iter().any(
        |(tag, value)| tag.to_be_bytes() == *b"wght" && value.to_bits() == 700.0_f32.to_bits()
    ));
    assert!(italic.italics);
    assert_eq!(link.color, style.visuals.hyperlink_color);
    assert_ne!(link.underline, egui::Stroke::NONE);
}

#[test]
fn recoverable_emphasis_spacing_projects_as_formatted_text_in_both_states() {
    let style = egui::Style::default();
    let source = "*The sum of the square root of any two sides. *";

    let rendered = markdown_render_layout(source, &style);
    let active = markdown_edit_layout(source, &style, None);

    assert_eq!(
        rendered.text,
        "The sum of the square root of any two sides. "
    );
    assert!(rendered.format_at_byte(egui::text::ByteIndex(0)).italics);
    assert_eq!(active.text, source);
    assert_eq!(
        active.format_at_byte(egui::text::ByteIndex(0)).color,
        egui::Color32::TRANSPARENT
    );
    assert!(active.format_at_byte(egui::text::ByteIndex(1)).italics);
    assert_eq!(
        active
            .format_at_byte(egui::text::ByteIndex(source.len() - 1))
            .color,
        egui::Color32::TRANSPARENT
    );
}

#[test]
fn source_style_state_enters_and_leaves_nested_markdown_exactly() {
    let source = "**bold** plain *first\nsecond*";
    let styles = markdown_source_styles(source);
    let bold = source.find("bold").expect("the fixture contains bold");
    let plain = source.find("plain").expect("the fixture contains plain");
    let emphasis = source.find("first").expect("the fixture contains emphasis");
    let soft_break = source
        .find('\n')
        .expect("the fixture contains a soft break");
    let second = source.find("second").expect("the fixture contains second");

    assert!(!styles[0].has(STYLE_VISIBLE));
    assert!(styles[bold].has(STYLE_VISIBLE));
    assert!(styles[bold].has(STYLE_STRONG));
    assert!(styles[plain].has(STYLE_VISIBLE));
    assert!(!styles[plain].has(STYLE_STRONG));
    assert!(styles[emphasis].has(STYLE_EMPHASIS));
    assert!(styles[soft_break].has(STYLE_EMPHASIS));
    assert!(styles[second].has(STYLE_EMPHASIS));
}

#[test]
fn event_text_reveal_offsets_the_complete_rendered_range() {
    let source = "xx[visible]yy";
    let mut styles = vec![MarkdownSourceStyle::default(); source.len()];
    let mut strong = MarkdownSourceStyle::default();
    strong.add(STYLE_STRONG);

    reveal_event_text(source, &mut styles, 2..11, "visible", strong);

    assert!(!styles[2].has(STYLE_VISIBLE));
    assert!(styles[3].has(STYLE_VISIBLE));
    assert!(styles[9].has(STYLE_VISIBLE));
    assert!(styles[9].has(STYLE_STRONG));
    assert!(!styles[10].has(STYLE_VISIBLE));
}

#[test]
fn active_heading_layout_hides_source_marker_and_uses_heading_type() {
    let style = egui::Style::default();
    let source = "## Formatted heading";

    let job = markdown_edit_layout(source, &style, None);
    let marker = job.format_at_byte(egui::text::ByteIndex(0));
    let heading = job.format_at_byte(egui::text::ByteIndex(3));

    assert_eq!(marker.color, egui::Color32::TRANSPARENT);
    assert!(heading.font_id.size > style.text_styles[&egui::TextStyle::Body].size);
}

#[test]
fn active_code_and_strikethrough_layouts_keep_their_visual_meaning() {
    let style = egui::Style::default();
    let source = "~~removed~~ and `code`";

    let job = markdown_edit_layout(source, &style, None);
    let strike_marker = job.format_at_byte(egui::text::ByteIndex(0));
    let removed = job.format_at_byte(egui::text::ByteIndex(
        source
            .find("removed")
            .expect("the fixture contains removed"),
    ));
    let code_marker = job.format_at_byte(egui::text::ByteIndex(
        source.find('`').expect("the fixture contains code markers"),
    ));
    let code = job.format_at_byte(egui::text::ByteIndex(
        source.find("code").expect("the fixture contains code"),
    ));

    assert_eq!(strike_marker.color, egui::Color32::TRANSPARENT);
    assert_ne!(removed.strikethrough, egui::Stroke::NONE);
    assert_eq!(code_marker.color, egui::Color32::TRANSPARENT);
    assert_eq!(code.font_id.family, egui::FontFamily::Monospace);
    assert_eq!(code.background, style.visuals.code.bg_color);
}

#[test]
fn active_fenced_code_hides_the_fence_and_preserves_code_styling() {
    let style = egui::Style::default();
    let source = "```rust\nlet value = 1;\n```";

    let job = markdown_edit_layout(source, &style, None);
    let fence = job.format_at_byte(egui::text::ByteIndex(0));
    let code = job.format_at_byte(egui::text::ByteIndex(
        source.find("let value").expect("the fixture contains code"),
    ));

    assert_eq!(fence.color, egui::Color32::TRANSPARENT);
    assert_eq!(code.font_id.family, egui::FontFamily::Monospace);
    assert_eq!(code.background, style.visuals.code.bg_color);
}

#[test]
fn every_heading_level_has_a_deliberate_type_size() {
    let style = egui::Style::default();
    let body_size = style.text_styles[&egui::TextStyle::Body].size;
    let expected_sizes = HEADING_SIZE_RATIOS.map(|ratio| body_size * ratio);

    for (level, expected_size) in (1..=6).zip(expected_sizes) {
        let source = format!("{} Heading", "#".repeat(level));
        let job = markdown_edit_layout(&source, &style, None);
        let marker = job.format_at_byte(egui::text::ByteIndex(0));
        let heading = job.format_at_byte(egui::text::ByteIndex(level + 1));

        assert_eq!(marker.color, egui::Color32::TRANSPARENT);
        assert_eq!(heading.font_id.size.to_bits(), expected_size.to_bits());
        assert!(
            heading
                .coords
                .as_ref()
                .iter()
                .any(|(tag, value)| tag.to_be_bytes() == *b"wght"
                    && value.to_bits() == HEADING_WEIGHT.to_bits())
        );
    }
}

#[test]
fn body_text_keeps_the_configured_body_size_and_weight() {
    let style = egui::Style::default();
    let job = markdown_edit_layout("ordinary body text", &style, None);
    let body = job.format_at_byte(egui::text::ByteIndex(0));

    assert_eq!(body.font_id, style.text_styles[&egui::TextStyle::Body]);
    assert!(body.coords.as_ref().iter().any(|(tag, value)| {
        tag.to_be_bytes() == *b"wght" && value.to_bits() == BODY_WEIGHT.to_bits()
    }));
    assert!(
        body.line_height
            .is_some_and(|line_height| line_height > body.font_id.size)
    );
}

#[test]
fn markdown_line_height_preserves_heading_hierarchy_and_code_rhythm() {
    let style = egui::Style::default();
    let heading = markdown_edit_layout("# Heading", &style, None)
        .format_at_byte(egui::text::ByteIndex(2))
        .clone();
    let body = markdown_edit_layout("Body", &style, None)
        .format_at_byte(egui::text::ByteIndex(0))
        .clone();
    let code = markdown_edit_layout("`code`", &style, None)
        .format_at_byte(egui::text::ByteIndex(1))
        .clone();

    assert!(heading.font_id.size > body.font_id.size);
    assert!(heading.line_height > body.line_height);
    assert_eq!(code.line_height, body.line_height);
}

#[cfg(feature = "screenshot-qa")]
#[test]
fn screenshot_state_opens_the_first_source_block_for_editing() {
    let mut editor = MarkdownEditor::default();
    let source = "# Heading\n\nParagraph\n";

    editor.activate_first_block(source);

    let active = editor
        .active
        .as_ref()
        .expect("first block should be active");
    assert_eq!(active.source_range, 0..9);
    assert_eq!(active.draft, "# Heading");
    assert!(!active.request_focus);

    let context = egui::Context::default();
    let editor_id = active.editor_id();
    context.memory_mut(|memory| memory.request_focus(editor_id));
    assert!(context.memory(|memory| memory.has_focus(editor_id)));
    editor.suppress_capture_focus(&context);
    assert!(!context.memory(|memory| memory.has_focus(editor_id)));
}

#[test]
fn active_block_command_updates_source_and_renders_editor() {
    let context = egui::Context::default();
    let mut active = ActiveBlock::new(0..4, "text".to_owned(), 1);
    active.selection = CharSelection::new(0, 4);
    active.apply(MarkdownCommand::Bold);
    let mut editor = MarkdownEditor {
        active: Some(active),
        finished_selection: None,
        next_editor_serial: 1,
        rendered_drag: None,
        input_was_limited: false,
        deferred_input_events: Vec::new(),
        deferred_input_owns_editor: false,
        deferred_input_restored: false,
    };
    let mut source = "text".to_owned();

    let mut outcome = MarkdownShowOutcome::Unchanged;
    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(800.0);
        editor.toolbar(ui);
        outcome = editor.show(ui, &mut source);
    });

    assert_eq!(source, "**text**");
    assert_eq!(outcome.origin(), Some(EditOrigin::MarkdownFormatting));
    assert!(editor.is_editing());
    assert_ne!(output.shapes.len(), 0);
}

#[test]
fn source_selection_restoration_preserves_unicode_boundaries_and_direction() {
    let source = "# é\n\nParagraph";
    let selection = Selection::new(4, 2);
    let mut editor = MarkdownEditor::default();

    assert!(editor.restore_source_selection_with_focus(source, selection, true));
    assert_eq!(editor.source_selection(), Some(selection));
    assert!(editor.is_editing());
    let active = editor.active.as_ref().expect("selection should be active");
    assert_eq!(active.source_range, 0.."# é".len());
    assert_eq!(active.draft, "# é");

    editor.reset();
    assert!(editor.restore_source_selection_with_focus(source, selection, false));
    assert_eq!(editor.source_selection(), Some(selection));
    assert!(
        editor
            .active
            .as_ref()
            .is_some_and(|active| !active.request_focus)
    );
}

#[test]
fn source_selection_restoration_accepts_cross_block_and_rejects_invalid_ranges() {
    let source = "# First\n\nSecond é block";
    let second_start = source
        .find("Second")
        .expect("fixture contains a second block");
    let unicode_start = source
        .find('é')
        .expect("fixture contains a multibyte character");
    let unicode_end = unicode_start + 'é'.len_utf8();
    let mut editor = MarkdownEditor::default();

    let selected = Selection::new(unicode_end, unicode_start);
    assert!(MarkdownEditor::can_restore_source_selection(
        source, selected
    ));
    assert!(editor.restore_source_selection_with_focus(source, selected, true));
    assert_eq!(editor.source_selection(), Some(selected));

    let cross_block = Selection::new(source.len(), 2);
    editor.reset();
    assert!(MarkdownEditor::can_restore_source_selection(
        source,
        cross_block
    ));
    assert!(editor.restore_source_selection_with_focus(source, cross_block, true));
    assert_eq!(editor.source_selection(), Some(cross_block));
    let active = editor.active.as_ref().expect("selection should be active");
    assert_eq!(active.source_range, 0..source.len());
    assert_eq!(active.draft, source);

    for boundary_selection in [
        Selection::new(0, second_start),
        Selection::new(second_start, 0),
    ] {
        editor.reset();
        assert!(editor.restore_source_selection_with_focus(source, boundary_selection, false,));
        assert_eq!(editor.source_selection(), Some(boundary_selection));
        let active = editor
            .active
            .as_ref()
            .expect("boundary selection should be active");
        assert_eq!(active.source_range, 0..second_start);
        assert_eq!(active.draft, &source[..second_start]);
    }

    let separator_caret = Selection::caret(second_start - 1);
    editor.reset();
    assert!(editor.restore_source_selection_with_focus(source, separator_caret, false));
    assert_eq!(editor.source_selection(), Some(separator_caret));
    let active = editor
        .active
        .as_ref()
        .expect("separator caret should be active");
    assert_eq!(active.source_range.end, separator_caret.active());
    assert!(active.source_range.end < source.len());

    for invalid in [
        Selection::new(0, source.len() + 1),
        Selection::new(unicode_start, unicode_start + 1),
        Selection::new(unicode_start + 1, unicode_end),
    ] {
        editor.reset();
        assert!(!MarkdownEditor::can_restore_source_selection(
            source, invalid
        ));
        assert!(!editor.restore_source_selection_with_focus(source, invalid, true));
        assert!(!editor.is_editing());
    }
}

#[test]
fn commit_pending_source_preserves_dirty_formatting_before_restore() {
    let mut source = "plain text".to_owned();
    let mut editor = MarkdownEditor::default();
    assert!(editor.restore_source_selection_with_focus(
        &source,
        Selection::new(0, source.len()),
        true
    ));
    editor.apply_command(MarkdownCommand::Bold);
    assert!(
        editor
            .active
            .as_ref()
            .is_some_and(|active| active.dirty && active.draft.contains("**"))
    );

    let origin = editor
        .commit_pending_source(&mut source)
        .expect("dirty formatting must commit before restore");
    assert_eq!(origin, EditOrigin::MarkdownFormatting);
    assert_eq!(source, "**plain text**");
    assert!(editor.active.as_ref().is_some_and(|active| !active.dirty));

    assert!(editor.restore_source_selection_with_focus(
        &source,
        Selection::caret(source.len()),
        false
    ));
    assert_eq!(source, "**plain text**");
    assert_eq!(
        editor.active.as_ref().map(|active| active.draft.as_str()),
        Some("**plain text**")
    );
}

#[test]
fn dirty_active_with_invalid_source_range_keeps_the_draft() {
    let mut source = "abc".to_owned();
    let mut editor = MarkdownEditor {
        active: Some(ActiveBlock {
            source_range: 0..10,
            draft: "preserved draft".to_owned(),
            selection: CharSelection::caret(0),
            editor_serial: 1,
            dirty: true,
            pending_origin: Some(EditOrigin::MarkdownFormatting),
            request_focus: false,
            pending_reopen: None,
            ime_composition: None,
            sticky_format: ActiveFormattingState::new(),
        }),
        finished_selection: None,
        rendered_drag: None,
        next_editor_serial: 2,
        input_was_limited: false,
        deferred_input_events: Vec::new(),
        deferred_input_owns_editor: false,
        deferred_input_restored: false,
    };

    assert!(editor.commit_pending_source(&mut source).is_none());
    assert_eq!(source, "abc");
    let active = editor
        .active
        .as_ref()
        .expect("invalid dirty range must keep the draft visible");
    assert!(active.dirty);
    assert_eq!(active.draft, "preserved draft");
    assert_eq!(active.source_range, 0..10);
}

#[test]
fn cross_block_selection_replacement_changes_only_selected_source() {
    let context = egui::Context::default();
    let mut editor = MarkdownEditor::default();
    let mut source = "# é\r\n\r\nSecond".to_owned();
    let selection = Selection::new(source.len(), "# ".len());
    assert!(editor.restore_source_selection_with_focus(&source, selection, true));

    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(800.0);
        assert_eq!(editor.show(ui, &mut source), MarkdownShowOutcome::Unchanged);
    });
    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Text("X".to_owned()));
    let _ = context.run_headless_ui(input, |ui| {
        ui.set_width(800.0);
        assert_eq!(
            editor.show(ui, &mut source),
            MarkdownShowOutcome::Changed(EditOrigin::MarkdownInput)
        );
    });

    assert_eq!(source, "# X");
    assert_eq!(editor.source_selection(), Some(Selection::caret(3)));
}

#[test]
fn pending_format_command_is_bounded_before_projecting_the_changed_source() {
    let mut source = format!("{}\n", "x".repeat(1_023)).repeat(63) + &"x".repeat(1_024);
    assert_eq!(markdown_projection_limit(&source), None);
    let mut active = ActiveBlock::new(0..source.len(), source.clone(), 1);
    active.selection = CharSelection::new(0, source.len());
    active.apply(MarkdownCommand::Quote);
    let mut editor = MarkdownEditor {
        active: Some(active),
        finished_selection: None,
        next_editor_serial: 1,
        rendered_drag: None,
        input_was_limited: false,
        deferred_input_events: Vec::new(),
        deferred_input_owns_editor: false,
        deferred_input_restored: false,
    };
    let context = egui::Context::default();
    let mut outcome = MarkdownShowOutcome::Unchanged;

    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(800.0);
        outcome = editor.show(ui, &mut source);
    });

    assert_eq!(
        outcome,
        MarkdownShowOutcome::ProjectionLimitExceeded {
            limit: MarkdownProjectionLimit::BlockBytes,
            origin: EditOrigin::MarkdownFormatting,
        }
    );
    assert_eq!(
        markdown_projection_limit(&source),
        Some(MarkdownProjectionLimit::BlockBytes)
    );
}

#[test]
fn direct_edit_of_an_early_block_commits_after_later_blocks_render() {
    let context = egui::Context::default();
    let mut active = ActiveBlock::new(0..3, "# A".to_owned(), 1);
    active.selection = CharSelection::new(0, 3);
    let mut editor = MarkdownEditor {
        active: Some(active),
        finished_selection: None,
        next_editor_serial: 1,
        rendered_drag: None,
        input_was_limited: false,
        deferred_input_events: Vec::new(),
        deferred_input_owns_editor: false,
        deferred_input_restored: false,
    };
    let mut source = "# A\n\nParagraph\n".to_owned();

    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(800.0);
        assert!(!editor.show(ui, &mut source).changed());
    });

    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Text("x".to_owned()));
    let output = context.run_headless_ui(input, |ui| {
        ui.set_width(800.0);
        assert!(editor.show(ui, &mut source).changed());
    });

    assert_eq!(source, "x\n\nParagraph\n");
    assert_ne!(output.shapes.len(), 0);
}

#[test]
fn same_frame_input_commits_before_a_later_rendered_block_activates() {
    let context = egui::Context::default();
    let mut active = ActiveBlock::new(0..3, "# A".to_owned(), 1);
    active.selection = CharSelection::new(0, 3);
    let mut editor = MarkdownEditor {
        active: Some(active),
        finished_selection: None,
        next_editor_serial: 1,
        rendered_drag: None,
        input_was_limited: false,
        deferred_input_events: Vec::new(),
        deferred_input_owns_editor: false,
        deferred_input_restored: false,
    };
    let mut source = "# A\n\nParagraph\n".to_owned();

    let initial = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(800.0);
        assert_eq!(editor.show(ui, &mut source), MarkdownShowOutcome::Unchanged);
    });
    let paragraph = initial
        .shapes
        .iter()
        .find_map(|shape| text_rect(&shape.shape, "Paragraph"))
        .expect("the later rendered block should have a text shape")
        .center();

    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Text("x".to_owned()));
    append_primary_click(&mut input, paragraph);
    let _ = context.run_headless_ui(input, |ui| {
        ui.set_width(800.0);
        assert_eq!(
            editor.show(ui, &mut source),
            MarkdownShowOutcome::Changed(EditOrigin::MarkdownInput)
        );
    });

    assert_eq!(source, "x\n\nParagraph\n");
    let active = editor
        .active
        .as_ref()
        .expect("the clicked rendered block should become active");
    assert_eq!(active.source_range, 3..12);
    assert_eq!(active.draft, "Paragraph");
}

#[test]
fn same_frame_input_commits_before_an_earlier_rendered_block_activates() {
    let context = egui::Context::default();
    let mut active = ActiveBlock::new(11..14, "# A".to_owned(), 1);
    active.selection = CharSelection::new(0, 3);
    let mut editor = MarkdownEditor {
        active: Some(active),
        finished_selection: None,
        next_editor_serial: 1,
        rendered_drag: None,
        input_was_limited: false,
        deferred_input_events: Vec::new(),
        deferred_input_owns_editor: false,
        deferred_input_restored: false,
    };
    let mut source = "Paragraph\n\n# A".to_owned();

    let initial = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(800.0);
        assert_eq!(editor.show(ui, &mut source), MarkdownShowOutcome::Unchanged);
    });
    let paragraph = initial
        .shapes
        .iter()
        .find_map(|shape| text_rect(&shape.shape, "Paragraph"))
        .expect("the earlier rendered block should have a text shape")
        .center();

    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Text("x".to_owned()));
    append_primary_click(&mut input, paragraph);
    let _ = context.run_headless_ui(input, |ui| {
        ui.set_width(800.0);
        assert_eq!(
            editor.show(ui, &mut source),
            MarkdownShowOutcome::Changed(EditOrigin::MarkdownInput)
        );
    });

    assert_eq!(source, "Paragraph\n\nx");
    let active = editor
        .active
        .as_ref()
        .expect("the clicked rendered block should become active");
    assert_eq!(active.source_range, 0..9);
    assert_eq!(active.draft, "Paragraph");
}

#[test]
fn same_frame_input_commits_before_escape_finishes_editing() {
    let escape = || egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let cases = [
        (
            "text",
            egui::Event::Text("x".to_owned()),
            EditOrigin::MarkdownInput,
        ),
        (
            "paste",
            egui::Event::Paste("x".to_owned()),
            EditOrigin::Paste,
        ),
        (
            "IME commit",
            egui::Event::Ime(egui::ImeEvent::Commit("x".to_owned())),
            EditOrigin::MarkdownInput,
        ),
    ];

    for (label, edit_event, expected_origin) in cases {
        for escape_first in [false, true] {
            let context = egui::Context::default();
            let mut active = ActiveBlock::new(0..6, "abcXYZ".to_owned(), 1);
            active.selection = CharSelection::new(0, 3);
            let mut editor = MarkdownEditor {
                active: Some(active),
                finished_selection: None,
                next_editor_serial: 1,
                rendered_drag: None,
                input_was_limited: false,
                deferred_input_events: Vec::new(),
                deferred_input_owns_editor: false,
                deferred_input_restored: false,
            };
            let mut source = "abcXYZ".to_owned();

            let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
                ui.set_width(800.0);
                assert_eq!(editor.show(ui, &mut source), MarkdownShowOutcome::Unchanged);
            });

            let mut input = egui::RawInput::default();
            if escape_first {
                input.events.push(escape());
            }
            input.events.push(edit_event.clone());
            if !escape_first {
                input.events.push(escape());
            }
            let _ = context.run_headless_ui(input, |ui| {
                ui.set_width(800.0);
                assert_eq!(
                    editor.show(ui, &mut source),
                    MarkdownShowOutcome::Changed(expected_origin),
                    "{label} must commit regardless of same-frame event order"
                );
            });

            assert_eq!(
                source, "xXYZ",
                "{label} must reach source regardless of same-frame event order"
            );
            assert_eq!(
                editor.source_selection(),
                Some(Selection::caret(1)),
                "{label} must carry the final caret through Escape"
            );
            assert!(
                !editor.is_editing(),
                "Escape must finish editing after the {label} commit"
            );
        }
    }
}

#[test]
fn modified_escape_never_finishes_active_editing() {
    for (label, modifiers) in [
        ("Control", egui::Modifiers::CTRL),
        ("Alt", egui::Modifiers::ALT),
        ("Shift", egui::Modifiers::SHIFT),
        ("Command", egui::Modifiers::COMMAND),
        ("Mac Command", egui::Modifiers::MAC_CMD),
    ] {
        let context = egui::Context::default();
        let active = ActiveBlock::new(0..3, "# A".to_owned(), 1);
        let mut editor = MarkdownEditor {
            active: Some(active),
            finished_selection: None,
            next_editor_serial: 1,
            rendered_drag: None,
            input_was_limited: false,
            deferred_input_events: Vec::new(),
            deferred_input_owns_editor: false,
            deferred_input_restored: false,
        };
        let mut source = "# A".to_owned();

        let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
            ui.set_width(800.0);
            assert_eq!(editor.show(ui, &mut source), MarkdownShowOutcome::Unchanged);
        });

        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        });
        let _ = context.run_headless_ui(input, |ui| {
            ui.set_width(800.0);
            assert_eq!(
                editor.show(ui, &mut source),
                MarkdownShowOutcome::Unchanged,
                "{label}+Escape must not finish the active editor"
            );
        });

        assert_eq!(source, "# A");
        assert!(
            editor.is_editing(),
            "{label}+Escape must leave the active editor open"
        );
    }
}

#[test]
fn each_activated_block_gets_an_isolated_undo_identity() {
    let mut editor = MarkdownEditor::default();
    editor.activate(0..3, "one".to_owned());
    let first_id = editor
        .active
        .as_ref()
        .expect("the first block should be active")
        .editor_id();

    editor.activate(5..8, "two".to_owned());
    let second_id = editor
        .active
        .as_ref()
        .expect("the second block should be active")
        .editor_id();

    assert_ne!(first_id, second_id);
}

#[test]
fn active_editor_discards_widget_local_undo_snapshots() {
    let context = egui::Context::default();
    let mut editor = MarkdownEditor::default();
    editor.activate(0..7, "bounded".to_owned());
    let editor_id = editor
        .active
        .as_ref()
        .expect("the fixture should have an active block")
        .editor_id();
    let mut source = "bounded".to_owned();

    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(640.0);
        let _ = editor.show(ui, &mut source);
    });
    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Text("!".to_owned()));
    let _ = context.run_headless_ui(input, |ui| {
        ui.set_width(640.0);
        assert!(editor.show(ui, &mut source).changed());
    });
    assert_eq!(source, "bounded!");

    let state = egui::TextEdit::load_state(&context, editor_id)
        .expect("the rendered editor should persist its state");
    let cursor = state
        .cursor
        .char_range()
        .unwrap_or_else(|| egui::text::CCursorRange::one(egui::text::CCursor::new(0)));
    let current = (cursor, source);
    assert!(!state.undoer().has_undo(&current));
    assert!(!state.undoer().has_redo(&current));
}

#[test]
fn active_editor_applies_pure_line_home_and_end_navigation() {
    // Plain Home/End resolve on every KeyboardPlatform, so this integration
    // check is host-OS independent.
    let context = egui::Context::default();
    let mut editor = MarkdownEditor::default();
    editor.activate_with_selection(0..11, "hello world".to_owned(), CharSelection::caret(11));
    let mut source = "hello world".to_owned();

    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(640.0);
        assert_eq!(editor.show(ui, &mut source), MarkdownShowOutcome::Unchanged);
    });
    assert!(
        editor.is_editing(),
        "the first paint should leave the block active"
    );

    let mut home = egui::RawInput::default();
    home.events.push(egui::Event::Key {
        key: egui::Key::Home,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = context.run_headless_ui(home, |ui| {
        ui.set_width(640.0);
        assert_eq!(editor.show(ui, &mut source), MarkdownShowOutcome::Unchanged);
    });
    assert_eq!(
        editor.source_selection(),
        Some(Selection::caret(0)),
        "Home must move the active-block caret to the line start"
    );

    let mut end = egui::RawInput::default();
    end.events.push(egui::Event::Key {
        key: egui::Key::End,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = context.run_headless_ui(end, |ui| {
        ui.set_width(640.0);
        assert_eq!(editor.show(ui, &mut source), MarkdownShowOutcome::Unchanged);
    });
    assert_eq!(
        editor.source_selection(),
        Some(Selection::caret(11)),
        "End must move the active-block caret to the line content end"
    );
    assert_eq!(source, "hello world");
}

#[test]
fn active_editor_extends_selection_with_shift_end() {
    let context = egui::Context::default();
    let mut editor = MarkdownEditor::default();
    editor.activate_with_selection(0..11, "hello world".to_owned(), CharSelection::caret(0));
    let mut source = "hello world".to_owned();

    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(640.0);
        let _ = editor.show(ui, &mut source);
    });

    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Key {
        key: egui::Key::End,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::SHIFT,
    });
    let _ = context.run_headless_ui(input, |ui| {
        ui.set_width(640.0);
        assert_eq!(editor.show(ui, &mut source), MarkdownShowOutcome::Unchanged);
    });
    assert_eq!(
        editor.source_selection(),
        Some(Selection::new(0, 11)),
        "Shift+End must keep the anchor and extend the active caret"
    );
}

#[test]
fn active_editor_projects_cr_only_rows_and_source_selection_exactly() {
    let context = egui::Context::default();
    context.enable_accesskit();
    let source_text = "one\rtwo";
    let (mut editor, _) = editor_with_active(source_text, 4);
    let mut source = source_text.to_owned();

    let output = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );

    assert_eq!(
        accesskit_role_and_value(&output, "Markdown source editor"),
        (
            egui::accesskit::Role::MultilineTextInput,
            Some("one\ntwo".to_owned())
        )
    );
    assert_eq!(editor.source_selection(), Some(Selection::caret(4)));
    assert_eq!(source, source_text);
}

#[test]
fn active_editor_projects_crlf_for_accesskit_and_cursor_state() {
    let context = egui::Context::default();
    context.enable_accesskit();
    let source_text = "a\r\nb";
    let (mut editor, editor_id) = editor_with_active(source_text, 3);
    let mut source = source_text.to_owned();

    let output = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );

    assert_eq!(
        accesskit_role_and_value(&output, "Markdown source editor"),
        (
            egui::accesskit::Role::MultilineTextInput,
            Some("a\nb".to_owned())
        )
    );
    let cursor = egui::TextEdit::load_state(&context, editor_id)
        .and_then(|state| state.cursor.char_range())
        .expect("the active editor should retain a canonical cursor");
    assert_eq!(cursor.primary.index, egui::text::CharIndex(2));
    assert_eq!(cursor.secondary.index, egui::text::CharIndex(2));
    assert_eq!(editor.source_selection(), Some(Selection::caret(3)));
    assert_eq!(source, source_text);
}

#[test]
fn active_editor_maps_source_selection_to_canonical_display_cursors() {
    let mut active = ActiveBlock::new(0..6, "a\r\nbé".to_owned(), 1);
    active.selection = CharSelection::new(3, 5);

    let display = active
        .display_selection()
        .expect("source boundaries should map to display cursors");

    assert_eq!(usize::from(display.secondary.index), 2);
    assert_eq!(usize::from(display.primary.index), 4);
    let projection = SourceDisplayProjection::new(active.displayed_draft());
    assert_eq!(
        projection.selection_to_source(display),
        Some(Selection::new(3, 6))
    );
}

#[test]
fn active_editor_preserves_reverse_selection_across_crlf() {
    let context = egui::Context::default();
    let source_text = "a\r\nbé";
    let mut active = ActiveBlock::new(0..source_text.len(), source_text.to_owned(), 1);
    active.selection = CharSelection::new(5, 1);
    let editor_id = active.editor_id();
    let mut editor = MarkdownEditor {
        active: Some(active),
        finished_selection: None,
        next_editor_serial: 1,
        rendered_drag: None,
        input_was_limited: false,
        deferred_input_events: Vec::new(),
        deferred_input_owns_editor: false,
        deferred_input_restored: false,
    };
    let mut source = source_text.to_owned();

    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );

    assert_eq!(editor.source_selection(), Some(Selection::new(6, 1)));
    let cursor = egui::TextEdit::load_state(&context, editor_id)
        .and_then(|state| state.cursor.char_range())
        .expect("the reverse selection should remain in widget state");
    assert_eq!(cursor.secondary.index, egui::text::CharIndex(4));
    assert_eq!(cursor.primary.index, egui::text::CharIndex(1));
    assert_eq!(source, source_text);
}

#[test]
fn active_editor_copy_and_cut_use_exact_crlf_source() {
    let source_text = "a\r\nb";
    for event in [egui::Event::Copy, egui::Event::Cut] {
        let context = egui::Context::default();
        let mut active = ActiveBlock::new(0..source_text.len(), source_text.to_owned(), 1);
        active.selection = CharSelection::new(1, 3);
        let editor_id = active.editor_id();
        let mut editor = MarkdownEditor {
            active: Some(active),
            finished_selection: None,
            next_editor_serial: 1,
            rendered_drag: None,
            input_was_limited: false,
            deferred_input_events: Vec::new(),
            deferred_input_owns_editor: false,
            deferred_input_restored: false,
        };
        let mut source = source_text.to_owned();
        context.memory_mut(|memory| memory.request_focus(editor_id));
        let _ = show_markdown_frame(
            &context,
            &mut editor,
            &mut source,
            egui::RawInput::default(),
        );

        let input = egui::RawInput {
            events: vec![event.clone()],
            ..Default::default()
        };
        let output = show_markdown_frame(&context, &mut editor, &mut source, input);
        let copied = output
            .platform_output
            .commands
            .iter()
            .filter_map(|command| match command {
                egui::OutputCommand::CopyText(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(copied, ["\r\n"], "{event:?}");

        if matches!(event, egui::Event::Cut) {
            assert_eq!(source, "ab");
            assert_eq!(editor.source_selection(), Some(Selection::caret(1)));
        } else {
            assert_eq!(source, source_text);
            assert_eq!(editor.source_selection(), Some(Selection::new(1, 3)));
        }
    }
}

#[test]
fn active_editor_consumes_copy_and_cut_until_crlf_or_cr_preedit_terminates() {
    for ending in ["\r\n", "\r"] {
        for clipboard in [egui::Event::Copy, egui::Event::Cut] {
            for commit in [false, true] {
                let context = egui::Context::default();
                let source_text = format!("a{ending}bc");
                let selected_start = 1 + ending.chars().count();
                let mut active = ActiveBlock::new(0..source_text.len(), source_text.clone(), 1);
                active.selection = CharSelection::new(selected_start, selected_start + 1);
                let editor_id = active.editor_id();
                let mut editor = MarkdownEditor {
                    active: Some(active),
                    finished_selection: None,
                    next_editor_serial: 1,
                    rendered_drag: None,
                    input_was_limited: false,
                    deferred_input_events: Vec::new(),
                    deferred_input_owns_editor: false,
                    deferred_input_restored: false,
                };
                let mut source = source_text.clone();
                context.memory_mut(|memory| memory.request_focus(editor_id));
                let _ = show_markdown_frame(
                    &context,
                    &mut editor,
                    &mut source,
                    egui::RawInput::default(),
                );

                let preedit = egui::RawInput {
                    events: vec![egui::Event::Ime(egui::ImeEvent::Preedit {
                        text: "漢".to_owned(),
                        active_range_chars: Some(0..1),
                    })],
                    ..Default::default()
                };
                let _ = show_markdown_frame(&context, &mut editor, &mut source, preedit);
                let preedit_draft = editor
                    .active
                    .as_ref()
                    .and_then(|active| active.ime_composition.as_ref())
                    .map(|composition| composition.draft.clone())
                    .expect("the preedit draft should remain transient");
                assert_eq!(preedit_draft, format!("a{ending}漢c"));
                assert_eq!(source, source_text);

                let terminal = if commit {
                    egui::Event::Ime(egui::ImeEvent::Commit("漢".to_owned()))
                } else {
                    egui::Event::Ime(egui::ImeEvent::Preedit {
                        text: String::new(),
                        active_range_chars: None,
                    })
                };
                let action = egui::RawInput {
                    events: vec![clipboard.clone(), terminal],
                    ..Default::default()
                };
                let output = show_markdown_frame(&context, &mut editor, &mut source, action);
                assert!(
                    output
                        .platform_output
                        .commands
                        .iter()
                        .all(|command| !matches!(command, egui::OutputCommand::CopyText(_))),
                    "{ending:?} {clipboard:?} commit={commit}"
                );
                assert_eq!(source, source_text);
                assert_eq!(
                    editor
                        .active
                        .as_ref()
                        .and_then(|active| active.ime_composition.as_ref())
                        .map(|composition| composition.draft.as_str()),
                    Some(preedit_draft.as_str()),
                    "{ending:?} {clipboard:?} commit={commit}"
                );

                let _ = show_markdown_frame(
                    &context,
                    &mut editor,
                    &mut source,
                    egui::RawInput::default(),
                );
                assert!(!editor.has_active_ime_composition());
                if commit {
                    assert_eq!(source, preedit_draft);
                    assert_eq!(
                        editor.source_selection(),
                        Some(Selection::caret(1 + ending.len() + "漢".len()))
                    );
                } else {
                    assert_eq!(source, source_text);
                    assert_eq!(
                        editor.source_selection(),
                        Some(Selection::new(1 + ending.len(), 1 + ending.len() + 1))
                    );
                }
            }
        }
    }
}

#[test]
fn active_editor_deletes_crlf_as_one_display_character() {
    let context = egui::Context::default();
    let (mut editor, editor_id) = editor_with_active("a\r\nb", 3);
    let mut source = "a\r\nb".to_owned();
    context.memory_mut(|memory| memory.request_focus(editor_id));
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );

    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Key {
        key: egui::Key::Backspace,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = show_markdown_frame(&context, &mut editor, &mut source, input);

    assert_eq!(source, "ab");
    assert_eq!(editor.source_selection(), Some(Selection::caret(1)));
}

#[test]
fn active_editor_uses_external_mixed_context_and_preserves_the_next_ending() {
    let context = egui::Context::default();
    let mut source = "head\r\n- item\rnext\n".to_owned();
    let (mut editor, editor_id) = editor_with_active("- item", 6);
    editor
        .active
        .as_mut()
        .expect("fixture should remain active")
        .source_range = 6..12;
    context.memory_mut(|memory| memory.request_focus(editor_id));
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );

    let mut input = egui::RawInput::default();
    input.events.push(enter_key());
    let _ = show_markdown_frame(&context, &mut editor, &mut source, input);

    assert_eq!(source, "head\r\n- item\r\n- \rnext\n");
    assert_eq!(editor.source_selection(), Some(Selection::caret(16)));
}

#[test]
fn active_editor_normalizes_multiline_paste_to_the_local_ending() {
    let context = egui::Context::default();
    let source_text = "one\r\ntwo";
    let (mut editor, editor_id) = editor_with_active(source_text, source_text.chars().count());
    let mut source = source_text.to_owned();
    context.memory_mut(|memory| memory.request_focus(editor_id));
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );

    let mut input = egui::RawInput::default();
    input
        .events
        .push(egui::Event::Paste("A\nB\rC\r\nD".to_owned()));
    let _ = show_markdown_frame(&context, &mut editor, &mut source, input);

    assert_eq!(source, "one\r\ntwoA\r\nB\r\nC\r\nD");
    assert!(!editor.take_input_was_limited());
}

#[test]
fn active_editor_enforces_source_bytes_after_crlf_normalization() {
    let context = egui::Context::default();
    let source_text = "a\r\nb";
    let maximum = source_text.len() + 2;
    let (mut editor, editor_id) = editor_with_active(source_text, source_text.chars().count());
    let mut source = source_text.to_owned();
    context.memory_mut(|memory| memory.request_focus(editor_id));
    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(640.0);
        let _ = editor.show_with_source_byte_limit(ui, &mut source, maximum);
    });

    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Paste("\nX".to_owned()));
    let _ = context.run_headless_ui(input, |ui| {
        ui.set_width(640.0);
        let _ = editor.show_with_source_byte_limit(ui, &mut source, maximum);
    });

    assert_eq!(source, "a\r\nb\r\n");
    assert_eq!(source.len(), maximum);
    assert!(editor.take_input_was_limited());
}

#[test]
fn active_editor_rejected_crlf_terminals_never_publish_the_preedit_draft() {
    for paired_enter in [false, true] {
        let context = egui::Context::default();
        let source_text = "a\r\nb";
        let mut active = ActiveBlock::new(0..source_text.len(), source_text.to_owned(), 1);
        active.selection = CharSelection::new(3, 4);
        let editor_id = active.editor_id();
        let mut editor = MarkdownEditor {
            active: Some(active),
            finished_selection: None,
            next_editor_serial: 1,
            rendered_drag: None,
            input_was_limited: false,
            deferred_input_events: Vec::new(),
            deferred_input_owns_editor: false,
            deferred_input_restored: false,
        };
        let mut source = source_text.to_owned();
        context.memory_mut(|memory| memory.request_focus(editor_id));
        let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
            ui.set_width(640.0);
            assert!(
                !editor
                    .show_with_source_byte_limit(ui, &mut source, source_text.len())
                    .changed()
            );
        });
        let preedit = egui::RawInput {
            events: vec![egui::Event::Ime(egui::ImeEvent::Preedit {
                text: "x".to_owned(),
                active_range_chars: None,
            })],
            ..Default::default()
        };
        let _ = context.run_headless_ui(preedit, |ui| {
            ui.set_width(640.0);
            assert!(
                !editor
                    .show_with_source_byte_limit(ui, &mut source, source_text.len())
                    .changed()
            );
        });
        assert_eq!(editor.active_ime_draft(), Some("a\r\nx"));

        let mut events = vec![egui::Event::Ime(egui::ImeEvent::Commit("\n".to_owned()))];
        if paired_enter {
            events.insert(0, enter_key());
        }
        let terminal = egui::RawInput {
            events,
            ..Default::default()
        };
        let _ = context.run_headless_ui(terminal, |ui| {
            ui.set_width(640.0);
            assert!(
                !editor
                    .show_with_source_byte_limit(ui, &mut source, source_text.len())
                    .changed()
            );
        });

        assert_eq!(source, source_text, "paired_enter={paired_enter}");
        assert_eq!(editor.source_selection(), Some(Selection::new(3, 4)));
        assert!(!editor.has_active_ime_composition());
        assert!(editor.take_input_was_limited());
    }
}

#[test]
fn active_editor_normalizes_multiline_ime_commit_to_cr() {
    let context = egui::Context::default();
    let source_text = "a\rb";
    let (mut editor, editor_id) = editor_with_active(source_text, source_text.chars().count());
    let mut source = source_text.to_owned();
    context.memory_mut(|memory| memory.request_focus(editor_id));
    let _ = show_markdown_frame(
        &context,
        &mut editor,
        &mut source,
        egui::RawInput::default(),
    );

    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Ime(egui::ImeEvent::Commit(
        "X\nY\r\nZ".to_owned(),
    )));
    let _ = show_markdown_frame(&context, &mut editor, &mut source, input);

    assert_eq!(source, "a\rbX\rY\rZ");
    assert_eq!(
        editor.source_selection(),
        Some(Selection::caret(source.len()))
    );
}

#[test]
fn active_editor_projects_crlf_preedit_ranges_before_across_and_after_newline() {
    for (original, expected) in [(0..1, 0..1), (1..3, 1..2), (3..5, 2..4)] {
        let context = egui::Context::default();
        let source_text = "x\r\n";
        let (mut editor, editor_id) = editor_with_active(source_text, 0);
        let mut source = source_text.to_owned();
        context.memory_mut(|memory| memory.request_focus(editor_id));
        let _ = show_markdown_frame(
            &context,
            &mut editor,
            &mut source,
            egui::RawInput::default(),
        );

        let input = egui::RawInput {
            events: vec![egui::Event::Ime(egui::ImeEvent::Preedit {
                text: "a\r\nbc".to_owned(),
                active_range_chars: Some(original.clone()),
            })],
            ..Default::default()
        };
        let mut sanitized = None;
        let _ = context.run_headless_ui(input, |ui| {
            ui.set_width(800.0);
            let _ = editor.show_with_source_byte_limit(ui, &mut source, 64);
            sanitized = ui.input(|input| match &input.events[0] {
                egui::Event::Ime(egui::ImeEvent::Preedit {
                    text,
                    active_range_chars,
                }) => Some((text.clone(), active_range_chars.clone())),
                _ => None,
            });
        });

        assert_eq!(sanitized, Some(("a\nbc".to_owned(), Some(expected))));
        assert_eq!(source, source_text);
        assert_eq!(
            editor
                .active
                .as_ref()
                .and_then(|active| active.ime_composition.as_ref())
                .map(|composition| composition.draft.as_str()),
            Some("a\r\nbcx\r\n"),
            "{original:?}"
        );
        assert!(!editor.take_input_was_limited(), "{original:?}");
    }
}

#[test]
fn active_editor_clears_a_truncated_crlf_preedit_range_at_the_source_ceiling() {
    let context = egui::Context::default();
    let source_text = "x\r\n";
    let (mut editor, editor_id) = editor_with_active(source_text, 0);
    let mut source = source_text.to_owned();
    context.memory_mut(|memory| memory.request_focus(editor_id));
    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(800.0);
        let _ = editor.show_with_source_byte_limit(ui, &mut source, 7);
    });

    let input = egui::RawInput {
        events: vec![egui::Event::Ime(egui::ImeEvent::Preedit {
            text: "a\r\nbc".to_owned(),
            active_range_chars: Some(3..5),
        })],
        ..Default::default()
    };
    let mut sanitized = None;
    let _ = context.run_headless_ui(input, |ui| {
        ui.set_width(800.0);
        let _ = editor.show_with_source_byte_limit(ui, &mut source, 7);
        sanitized = ui.input(|input| match &input.events[0] {
            egui::Event::Ime(egui::ImeEvent::Preedit {
                text,
                active_range_chars,
            }) => Some((text.clone(), active_range_chars.clone())),
            _ => None,
        });
    });

    assert_eq!(sanitized, Some(("a\nb".to_owned(), None)));
    assert_eq!(source, source_text);
    assert_eq!(
        editor
            .active
            .as_ref()
            .and_then(|active| active.ime_composition.as_ref())
            .map(|composition| composition.draft.as_str()),
        Some("a\r\nbx\r\n")
    );
    assert!(editor.take_input_was_limited());
}

#[test]
fn char_and_byte_selection_round_trip_multibyte() {
    let source = "café world";
    // "café" is 5 bytes (é is 2); caret after é is char index 4, byte 5.
    let chars = CharSelection::new(0, 4);
    let bytes = chars.to_byte_selection(source);
    assert_eq!(bytes, Selection::new(0, 5));
    assert_eq!(CharSelection::from_byte_selection(source, bytes), chars);
}

#[test]
fn active_editor_bounds_paste_before_layout_and_reports_the_limit() {
    let context = egui::Context::default();
    let mut editor = MarkdownEditor::default();
    editor.activate(0..4, "text".to_owned());
    let mut source = "text".to_owned();

    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(640.0);
        assert!(
            !editor
                .show_with_source_byte_limit(ui, &mut source, 8)
                .changed()
        );
    });
    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Paste("12345é".to_owned()));
    let _ = context.run_headless_ui(input, |ui| {
        ui.set_width(640.0);
        assert!(
            editor
                .show_with_source_byte_limit(ui, &mut source, 8)
                .changed()
        );
    });

    assert_eq!(source, "text1234");
    assert!(editor.take_input_was_limited());
    assert!(!editor.take_input_was_limited());
}

#[test]
fn bounded_inline_reopen_never_truncates_existing_suffix() {
    let context = egui::Context::default();
    let mut source = "**hi** TAIL".to_owned();
    let maximum = source.len() + platform_eol().len();
    let (mut editor, editor_id) = editor_with_active(&source, 4);
    context.memory_mut(|memory| memory.request_focus(editor_id));

    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(640.0);
        let _ = editor.show_with_source_byte_limit(ui, &mut source, maximum);
    });
    let mut enter = egui::RawInput::default();
    enter.events.push(enter_key());
    let _ = context.run_headless_ui(enter, |ui| {
        ui.set_width(640.0);
        assert!(
            editor
                .show_with_source_byte_limit(ui, &mut source, maximum)
                .changed()
        );
    });
    assert_eq!(source, format!("**hi**{} TAIL", platform_eol()));

    let mut paste = egui::RawInput::default();
    paste.events.push(egui::Event::Paste("ABCDE".to_owned()));
    let _ = context.run_headless_ui(paste, |ui| {
        ui.set_width(640.0);
        assert_eq!(
            editor.show_with_source_byte_limit(ui, &mut source, maximum),
            MarkdownShowOutcome::Unchanged
        );
    });

    assert_eq!(source, format!("**hi**{} TAIL", platform_eol()));
    assert!(editor.take_input_was_limited());
}

#[test]
fn bounded_list_continuation_never_truncates_existing_suffix() {
    let context = egui::Context::default();
    let mut source = "- itemTAIL".to_owned();
    let maximum = source.len();
    let (mut editor, editor_id) = editor_with_active(&source, 6);
    context.memory_mut(|memory| memory.request_focus(editor_id));

    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(640.0);
        let _ = editor.show_with_source_byte_limit(ui, &mut source, maximum);
    });
    let mut enter = egui::RawInput::default();
    enter.events.push(enter_key());
    let _ = context.run_headless_ui(enter, |ui| {
        ui.set_width(640.0);
        assert_eq!(
            editor.show_with_source_byte_limit(ui, &mut source, maximum),
            MarkdownShowOutcome::Unchanged
        );
    });

    assert_eq!(source, "- itemTAIL");
    assert!(editor.take_input_was_limited());
}

#[test]
fn bounded_inline_enter_never_truncates_existing_suffix() {
    let context = egui::Context::default();
    let mut source = "**hi** TAIL".to_owned();
    let maximum = source.len();
    let (mut editor, editor_id) = editor_with_active(&source, 4);
    context.memory_mut(|memory| memory.request_focus(editor_id));

    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(640.0);
        let _ = editor.show_with_source_byte_limit(ui, &mut source, maximum);
    });
    let mut enter = egui::RawInput::default();
    enter.events.push(enter_key());
    let _ = context.run_headless_ui(enter, |ui| {
        ui.set_width(640.0);
        assert_eq!(
            editor.show_with_source_byte_limit(ui, &mut source, maximum),
            MarkdownShowOutcome::Unchanged
        );
    });

    assert_eq!(source, "**hi** TAIL");
    assert!(editor.take_input_was_limited());
}

#[test]
fn over_budget_active_layout_fails_closed_to_one_plain_text_section() {
    let source = "*x* ".repeat(3_000);
    assert_eq!(
        markdown_projection_limit(&source),
        Some(MarkdownProjectionLimit::ParserEvents)
    );

    let layout = active_edit_layout(
        &source,
        &egui::Style::default(),
        source.len()..source.len(),
        640.0,
    );

    assert_eq!(
        layout.projection_limit,
        Some(MarkdownProjectionLimit::ParserEvents)
    );
    assert_eq!(layout.job.text, source);
    assert_eq!(layout.job.sections.len(), 1);
}

#[test]
fn same_frame_adversarial_paste_reports_the_limit_after_bounded_layout() {
    let context = egui::Context::default();
    let mut editor = MarkdownEditor::default();
    editor.activate(0..4, "text".to_owned());
    let mut source = "text".to_owned();

    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(640.0);
        assert_eq!(editor.show(ui, &mut source), MarkdownShowOutcome::Unchanged);
    });
    let paste = "*x* ".repeat(3_000);
    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Paste(paste.clone()));
    let mut outcome = MarkdownShowOutcome::Unchanged;
    let _ = context.run_headless_ui(input, |ui| {
        ui.set_width(640.0);
        outcome = editor.show(ui, &mut source);
    });

    assert_eq!(
        outcome,
        MarkdownShowOutcome::ProjectionLimitExceeded {
            limit: MarkdownProjectionLimit::ParserEvents,
            origin: EditOrigin::Paste,
        }
    );
    assert_eq!(source, format!("text{paste}"));
}

#[test]
fn sticky_formatting_avoids_empty_markers_carries_across_enter_and_exits_span() {
    let context = egui::Context::default();
    let (mut editor, editor_id) = editor_with_active("Hello ", 6);
    let mut source = "Hello ".to_owned();
    context.memory_mut(|memory| memory.request_focus(editor_id));
    let send = |editor: &mut MarkdownEditor, source: &mut String, events: Vec<egui::Event>| {
        let _ = show_markdown_frame(
            &context,
            editor,
            source,
            egui::RawInput {
                events,
                ..Default::default()
            },
        );
    };
    send(&mut editor, &mut source, Vec::new());

    let bold_key = egui::Event::Key {
        key: egui::Key::B,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    };
    let bold_release = egui::Event::Key {
        key: egui::Key::B,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    };
    let enter_key = egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };

    // Toggle Bold on empty selection: no `****` written, Bold toolbar state active.
    send(&mut editor, &mut source, vec![bold_key.clone()]);
    send(&mut editor, &mut source, vec![bold_release]);
    assert_eq!(source, "Hello ");
    assert!(
        editor
            .active
            .as_ref()
            .expect("active")
            .command_is_active(MarkdownCommand::Bold)
    );

    // Press Enter: intent carries across the newline without emitting `****`.
    let eol = LineEndingProfile::detect(&source)
        .fallback_insertion()
        .as_str();
    send(&mut editor, &mut source, vec![enter_key]);
    assert_eq!(source, format!("Hello {eol}"));
    assert!(
        editor
            .active
            .as_ref()
            .expect("active")
            .command_is_active(MarkdownCommand::Bold)
    );

    // Typing printable text synthesizes balanced delimiters and places caret inside.
    send(
        &mut editor,
        &mut source,
        vec![egui::Event::Text("world".to_owned())],
    );
    assert_eq!(source, format!("Hello {eol}**world**"));
    assert!(
        editor
            .active
            .as_ref()
            .expect("active")
            .command_is_active(MarkdownCommand::Bold)
    );

    // Toggling Bold off right before closing `**` exits past `**` without deleting markers.
    send(&mut editor, &mut source, vec![bold_key]);
    let after_exit = editor.active.as_ref().expect("active");
    assert_eq!(source, format!("Hello {eol}**world**"));
    assert_eq!(
        after_exit.selection,
        CharSelection::caret(source.chars().count())
    );
    assert!(!after_exit.command_is_active(MarkdownCommand::Bold));

    // Typing after exiting produces unformatted text outside `**world**`.
    send(
        &mut editor,
        &mut source,
        vec![egui::Event::Text("!".to_owned())],
    );
    assert_eq!(source, format!("Hello {eol}**world**!"));
}
