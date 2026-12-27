use super::{
    BlockStyle, BlockStyleState, Event, LineEnding, MarkdownCommand, Parser, Range, Tag, TagEnd,
    bounded_char_range, byte_index_to_char, char_index_to_byte, char_range_to_byte_range,
    contains_line_break, heading_level_number, logical_lines, markdown_parser_options,
    markdown_projection_limit, ranges_overlap,
};

#[derive(PartialEq, Eq, Debug)]
pub(super) struct CommandResult {
    pub(super) text: String,
    pub(super) selection: Range<usize>,
}

pub(super) fn apply_markdown_command(
    source: &str,
    selection: Range<usize>,
    command: MarkdownCommand,
) -> CommandResult {
    match command {
        MarkdownCommand::Bold => toggle_inline_marker(source, selection, "**"),
        MarkdownCommand::Italic => toggle_inline_marker(source, selection, "*"),
        MarkdownCommand::InlineCode => toggle_inline_marker(source, selection, "`"),
        MarkdownCommand::Link => insert_link(source, selection),
        MarkdownCommand::BulletedList => toggle_line_prefix(source, selection, "- "),
        MarkdownCommand::Quote => toggle_line_prefix(source, selection, "> "),
        MarkdownCommand::Strikethrough => toggle_inline_marker(source, selection, "~~"),
    }
}

pub(super) fn apply_block_style(
    source: &str,
    selection: Range<usize>,
    style: BlockStyle,
) -> CommandResult {
    let selection = bounded_char_range(source, selection);
    let state = selected_block_style(source, selection.clone());
    if state == BlockStyleState::Uniform(style) || state == BlockStyleState::Unavailable {
        return CommandResult {
            text: source.to_owned(),
            selection,
        };
    }
    set_heading_style(source, selection, style.heading_level())
}

pub(super) fn selected_block_style(source: &str, selection: Range<usize>) -> BlockStyleState {
    if source.is_empty() {
        return BlockStyleState::Uniform(BlockStyle::Paragraph);
    }
    let lines = logical_line_ranges(source);
    let selected = selected_line_indexes(source, selection, &lines);
    let styles = styleable_line_styles(source, &lines);
    let mut current = None;
    let mut mixed = false;
    for index in selected {
        let style = match styles[index] {
            StyleableLine::Paragraph => BlockStyle::Paragraph,
            StyleableLine::Heading { style, .. } => style,
            StyleableLine::Unavailable => return BlockStyleState::Unavailable,
        };
        if current.is_some_and(|current| current != style) {
            mixed = true;
        }
        current = Some(style);
    }
    if mixed {
        BlockStyleState::Mixed
    } else {
        BlockStyleState::Uniform(current.unwrap_or(BlockStyle::Paragraph))
    }
}

pub(super) fn markdown_command_is_active(
    source: &str,
    selection: Range<usize>,
    command: MarkdownCommand,
) -> bool {
    match command {
        MarkdownCommand::Bold => {
            inline_marker_location(source, selection.clone(), "**").is_some()
                || selected_inline_source_range(source, selection, |event| {
                    matches!(event, Event::Start(Tag::Strong))
                })
                .is_some_and(|r| inline_marker_location(source, r, "**").is_some())
        }
        MarkdownCommand::Italic => {
            inline_marker_location(source, selection.clone(), "*").is_some()
                || selected_inline_source_range(source, selection, |event| {
                    matches!(event, Event::Start(Tag::Emphasis))
                })
                .is_some_and(|r| inline_marker_location(source, r, "*").is_some())
        }
        MarkdownCommand::InlineCode => {
            inline_marker_location(source, selection.clone(), "`").is_some()
                || selected_inline_source_range(source, selection, |event| {
                    matches!(event, Event::Code(_))
                })
                .is_some_and(|r| inline_marker_location(source, r, "`").is_some())
        }
        MarkdownCommand::Strikethrough => {
            inline_marker_location(source, selection.clone(), "~~").is_some()
                || selected_inline_source_range(source, selection, |event| {
                    matches!(event, Event::Start(Tag::Strikethrough))
                })
                .is_some_and(|r| inline_marker_location(source, r, "~~").is_some())
        }
        MarkdownCommand::Link => link_span_at_selection(source, selection).is_some(),
        MarkdownCommand::BulletedList => {
            selected_lines_all(source, selection, |content| content.starts_with("- "))
        }
        MarkdownCommand::Quote => {
            selected_lines_all(source, selection, |content| content.starts_with("> "))
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum InlineMarkerLocation {
    Outside {
        prefix: Range<usize>,
        suffix: Range<usize>,
    },
    Inside {
        prefix: Range<usize>,
        suffix: Range<usize>,
    },
}

fn toggle_inline_marker(source: &str, selection: Range<usize>, marker: &str) -> CommandResult {
    let selection = bounded_char_range(source, selection);
    if let Some(location) = inline_marker_location(source, selection.clone(), marker) {
        return remove_inline_markers(source, selection, marker, location);
    }
    let byte_range = char_range_to_byte_range(source, selection.clone());
    let selected = &source[byte_range.clone()];
    if inline_marker_insertion_is_ambiguous(source, &byte_range, marker) {
        return CommandResult {
            text: source.to_owned(),
            selection,
        };
    }
    let mut text = String::with_capacity(source.len() + 2 * marker.len());
    text.push_str(&source[..byte_range.start]);
    text.push_str(marker);
    text.push_str(selected);
    text.push_str(marker);
    text.push_str(&source[byte_range.end..]);
    let semantic_range = byte_range.start..byte_range.end + 2 * marker.len();
    if !selected.is_empty()
        && !semantic_candidate_is_valid_or_requires_text_fallback(&text, || {
            inline_marker_range_is_semantic(&text, marker, &semantic_range)
        })
    {
        return CommandResult {
            text: source.to_owned(),
            selection,
        };
    }
    let start = selection.start + marker.chars().count();
    CommandResult {
        text,
        selection: start..selection.end + marker.chars().count(),
    }
}

pub(super) fn inline_marker_insertion_is_ambiguous(
    source: &str,
    selected: &Range<usize>,
    marker: &str,
) -> bool {
    let marker_bytes = marker.as_bytes();
    let Some(&needle) = marker_bytes.first() else {
        return true;
    };
    if marker_bytes.iter().any(|byte| *byte != needle) {
        return true;
    }
    let bytes = source.as_bytes();
    let left_run = repeated_byte_before(bytes, selected.start, needle);
    let right_run = repeated_byte_after(bytes, selected.end, needle);
    if left_run == 0 && right_run == 0 {
        return false;
    }
    if selected.is_empty() {
        return true;
    }
    match (needle, marker.len()) {
        (b'*', 1) => left_run != 2 || right_run != 2,
        (b'*' | b'~', 2) => left_run != 1 || right_run != 1,
        _ => true,
    }
}

fn remove_inline_markers(
    source: &str,
    selection: Range<usize>,
    marker: &str,
    location: InlineMarkerLocation,
) -> CommandResult {
    let marker_characters = marker.chars().count();
    let (prefix, suffix, adjusted_selection) = match location {
        InlineMarkerLocation::Outside { prefix, suffix } => {
            let start = selection.start.saturating_sub(marker_characters);
            let end = selection.end.saturating_sub(marker_characters);
            (prefix, suffix, start..end)
        }
        InlineMarkerLocation::Inside { prefix, suffix } => (
            prefix,
            suffix,
            selection.start..selection.end.saturating_sub(2 * marker_characters),
        ),
    };
    let mut text = String::with_capacity(source.len().saturating_sub(2 * marker.len()));
    text.push_str(&source[..prefix.start]);
    text.push_str(&source[prefix.end..suffix.start]);
    text.push_str(&source[suffix.end..]);
    CommandResult {
        text,
        selection: adjusted_selection,
    }
}

fn inline_marker_location(
    source: &str,
    selection: Range<usize>,
    marker: &str,
) -> Option<InlineMarkerLocation> {
    let selection = bounded_char_range(source, selection);
    let bytes = source.as_bytes();
    let selected = char_range_to_byte_range(source, selection);
    let width = marker.len();
    if width == 0 {
        return None;
    }

    let repeated_marker = marker
        .as_bytes()
        .first()
        .is_some_and(|first| marker.as_bytes().iter().all(|byte| byte == first));
    let outside_active = if marker.as_bytes().iter().all(|byte| *byte == b'*') {
        star_marker_is_active(
            repeated_byte_before(bytes, selected.start, b'*'),
            repeated_byte_after(bytes, selected.end, b'*'),
            width,
        )
    } else if repeated_marker {
        let needle = marker.as_bytes()[0];
        repeated_byte_before(bytes, selected.start, needle) == width
            && repeated_byte_after(bytes, selected.end, needle) == width
    } else {
        selected.start >= width
            && selected.end + width <= source.len()
            && bytes.get(selected.start - width..selected.start) == Some(marker.as_bytes())
            && bytes.get(selected.end..selected.end + width) == Some(marker.as_bytes())
    };
    if outside_active {
        let location = InlineMarkerLocation::Outside {
            prefix: selected.start - width..selected.start,
            suffix: selected.end..selected.end + width,
        };
        if !selected.is_empty()
            && semantic_candidate_is_valid_or_requires_text_fallback(source, || {
                inline_marker_location_is_semantic(source, marker, &location)
            })
        {
            return Some(location);
        }
    }

    if selected.is_empty() || selected.end.saturating_sub(selected.start) < 2 * width {
        return None;
    }
    let inside_active = if marker.as_bytes().iter().all(|byte| *byte == b'*') {
        star_marker_is_active(
            repeated_byte_after(bytes, selected.start, b'*'),
            repeated_byte_before(bytes, selected.end, b'*'),
            width,
        )
    } else if repeated_marker {
        let needle = marker.as_bytes()[0];
        repeated_byte_after(bytes, selected.start, needle) == width
            && repeated_byte_before(bytes, selected.end, needle) == width
    } else {
        bytes.get(selected.start..selected.start + width) == Some(marker.as_bytes())
            && bytes.get(selected.end - width..selected.end) == Some(marker.as_bytes())
    };
    let location = InlineMarkerLocation::Inside {
        prefix: selected.start..selected.start + width,
        suffix: selected.end - width..selected.end,
    };
    (inside_active
        && semantic_candidate_is_valid_or_requires_text_fallback(source, || {
            inline_marker_location_is_semantic(source, marker, &location)
        }))
    .then_some(location)
}

fn inline_marker_location_is_semantic(
    source: &str,
    marker: &str,
    location: &InlineMarkerLocation,
) -> bool {
    let (prefix, suffix) = match location {
        InlineMarkerLocation::Outside { prefix, suffix }
        | InlineMarkerLocation::Inside { prefix, suffix } => (prefix, suffix),
    };
    inline_marker_range_is_semantic(source, marker, &(prefix.start..suffix.end))
}

fn inline_marker_range_is_semantic(
    source: &str,
    marker: &str,
    expected_range: &Range<usize>,
) -> bool {
    let Some(fragment) = source.get(expected_range.clone()) else {
        return false;
    };
    let fragment_is_semantic = Parser::new_ext(fragment, markdown_parser_options())
        .into_offset_iter()
        .any(|(event, source_range)| {
            source_range == (0..fragment.len()) && inline_event_matches_marker(marker, &event)
        });
    fragment_is_semantic
        && Parser::new_ext(source, markdown_parser_options())
            .into_offset_iter()
            .any(|(event, source_range)| {
                let range_matches = if marker == "`" {
                    source_range.start == expected_range.start
                        && source_range.end == expected_range.end
                } else {
                    source_range.start <= expected_range.start
                        && source_range.end >= expected_range.end
                };
                range_matches && inline_event_matches_marker(marker, &event)
            })
}

fn inline_event_matches_marker(marker: &str, event: &Event<'_>) -> bool {
    matches!(
        (marker, event),
        ("**", Event::Start(Tag::Strong))
            | ("*", Event::Start(Tag::Emphasis))
            | ("`", Event::Code(_))
            | ("~~", Event::Start(Tag::Strikethrough))
    )
}

const fn star_marker_is_active(left_run: usize, right_run: usize, width: usize) -> bool {
    if left_run != right_run {
        return false;
    }
    match width {
        1 => left_run == 1 || left_run == 3,
        2 => left_run == 2 || left_run == 3,
        _ => false,
    }
}

fn repeated_byte_before(bytes: &[u8], index: usize, needle: u8) -> usize {
    bytes[..index]
        .iter()
        .rev()
        .take_while(|byte| **byte == needle)
        .count()
}

fn repeated_byte_after(bytes: &[u8], index: usize, needle: u8) -> usize {
    bytes[index..]
        .iter()
        .take_while(|byte| **byte == needle)
        .count()
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct LinkSpan {
    entire: Range<usize>,
    label: Range<usize>,
}

fn insert_link(source: &str, selection: Range<usize>) -> CommandResult {
    let selection = bounded_char_range(source, selection);
    if let Some(link) = link_span_at_selection(source, selection.clone()) {
        let label = &source[link.label.clone()];
        let label_characters = label.chars().count();
        let selection_start = source[..link.entire.start].chars().count();
        let mut text = source.to_owned();
        text.replace_range(link.entire, label);
        return CommandResult {
            text,
            selection: selection_start..selection_start + label_characters,
        };
    }
    if selected_inline_source_range(source, selection.clone(), |event| {
        matches!(event, Event::Start(Tag::Link { .. }))
    })
    .is_some()
    {
        return CommandResult {
            text: source.to_owned(),
            selection,
        };
    }
    let byte_range = char_range_to_byte_range(source, selection.clone());
    let selected = &source[byte_range.clone()];
    let replacement = format!("[{selected}]()");
    let mut text = source.to_owned();
    text.replace_range(byte_range.clone(), &replacement);
    let label_start = selection.start + 1;
    let label_selection = label_start..label_start + selected.chars().count();
    let expected_entire = byte_range.start..byte_range.start + replacement.len();
    let expected_label = byte_range.start + 1..byte_range.start + 1 + selected.len();
    let candidate_is_valid = semantic_candidate_is_valid_or_requires_text_fallback(&text, || {
        link_span_at_selection(&text, label_selection)
            .is_some_and(|link| link.entire == expected_entire && link.label == expected_label)
    });
    if !candidate_is_valid {
        return CommandResult {
            text: source.to_owned(),
            selection,
        };
    }
    let selection_start = if selected.is_empty() {
        selection.start + 1
    } else {
        selection.start + selected.chars().count() + 3
    };
    CommandResult {
        text,
        selection: selection_start..selection_start,
    }
}

pub(super) fn semantic_candidate_is_valid_or_requires_text_fallback(
    source: &str,
    validate: impl FnOnce() -> bool,
) -> bool {
    markdown_projection_limit(source).is_some() || validate()
}

fn link_span_at_selection(source: &str, selection: Range<usize>) -> Option<LinkSpan> {
    let entire = selected_inline_source_range(source, selection, |event| {
        matches!(event, Event::Start(Tag::Link { .. }))
    })?;
    let raw = source.get(entire.clone())?;
    if !raw.starts_with('[') {
        return None;
    }
    let mut nested_brackets = 0_usize;
    let mut escaped = false;
    let bytes = raw.as_bytes();
    let mut protected_inline_ranges = Parser::new_ext(raw, markdown_parser_options())
        .into_offset_iter()
        .filter_map(|(event, range)| {
            matches!(event, Event::Code(_) | Event::InlineHtml(_)).then_some(range)
        })
        .collect::<Vec<_>>();
    protected_inline_ranges.sort_unstable_by_key(|range| (range.start, range.end));
    let mut protected_index = 0_usize;
    for index in 1..bytes.len().saturating_sub(1) {
        let byte = bytes[index];
        while protected_inline_ranges
            .get(protected_index)
            .is_some_and(|range| range.end <= index)
        {
            protected_index += 1;
        }
        if protected_inline_ranges
            .get(protected_index)
            .is_some_and(|range| range.start <= index && index < range.end)
        {
            continue;
        }
        if escaped {
            escaped = false;
            continue;
        }
        if byte == b'\\' {
            escaped = true;
            continue;
        }
        if byte == b'[' {
            nested_brackets += 1;
            continue;
        }
        if byte != b']' {
            continue;
        }
        if nested_brackets > 0 {
            nested_brackets -= 1;
        } else if bytes.get(index + 1) == Some(&b'(') {
            return Some(LinkSpan {
                label: entire.start + 1..entire.start + index,
                entire,
            });
        }
    }
    None
}

fn selected_inline_source_range(
    source: &str,
    selection: Range<usize>,
    is_match: impl Fn(&Event<'_>) -> bool,
) -> Option<Range<usize>> {
    let selected = char_range_to_byte_range(source, bounded_char_range(source, selection));
    Parser::new_ext(source, markdown_parser_options())
        .into_offset_iter()
        .find_map(|(event, source_range)| {
            if !is_match(&event) {
                return None;
            }
            let contained = if selected.is_empty() {
                selected.start > source_range.start && selected.end < source_range.end
            } else {
                selected.start >= source_range.start && selected.end <= source_range.end
            };
            contained.then_some(source_range)
        })
}

const INLINE_LINE_BREAK_MARKERS: [&str; 4] = ["**", "~~", "*", "`"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ClosedInlineBreak {
    pub(super) text: String,
    pub(super) caret_chars: usize,
    pub(super) marker: &'static str,
}

fn inline_marker_event_match(marker: &str) -> fn(&Event<'_>) -> bool {
    match marker {
        "**" => |event| matches!(event, Event::Start(Tag::Strong)),
        "*" => |event| matches!(event, Event::Start(Tag::Emphasis)),
        "~~" => |event| matches!(event, Event::Start(Tag::Strikethrough)),
        "`" => |event| matches!(event, Event::Code(_)),
        _ => |_| false,
    }
}

fn empty_marker_pair_at_caret(source: &str, caret_bytes: usize) -> Option<&'static str> {
    INLINE_LINE_BREAK_MARKERS.into_iter().find(|marker| {
        let width = marker.len();
        caret_bytes >= width
            && caret_bytes + width <= source.len()
            && source.get(caret_bytes - width..caret_bytes) == Some(*marker)
            && source.get(caret_bytes..caret_bytes + width) == Some(*marker)
    })
}

pub(super) fn close_inline_run_for_line_break(
    source: &str,
    caret_chars: usize,
    ending: LineEnding,
) -> Option<ClosedInlineBreak> {
    if source.is_empty() {
        return None;
    }
    let caret_bytes = char_index_to_byte(source, caret_chars);
    if !source.is_char_boundary(caret_bytes) {
        return None;
    }
    if byte_is_in_code_block(source, caret_bytes) {
        return None;
    }

    if let Some(marker) = empty_marker_pair_at_caret(source, caret_bytes) {
        let width = marker.len();
        let mut text = String::with_capacity(
            source
                .len()
                .saturating_sub(2 * width)
                .saturating_add(ending.as_str().len()),
        );
        text.push_str(&source[..caret_bytes - width]);
        text.push_str(ending.as_str());
        text.push_str(&source[caret_bytes + width..]);
        let caret = byte_index_to_char(&text, caret_bytes - width + ending.as_str().len());
        return Some(ClosedInlineBreak {
            text,
            caret_chars: caret,
            marker,
        });
    }

    for marker in INLINE_LINE_BREAK_MARKERS {
        let query_caret =
            if caret_chars >= marker.chars().count() && source[..caret_bytes].ends_with(marker) {
                caret_chars - marker.chars().count()
            } else {
                caret_chars
            };

        let Some(range) = selected_inline_source_range(
            source,
            query_caret..query_caret,
            inline_marker_event_match(marker),
        ) else {
            continue;
        };
        let closer_start = range.end.saturating_sub(marker.len());
        if (caret_bytes != closer_start && caret_bytes != range.end)
            || !source.is_char_boundary(closer_start)
            || source
                .get(closer_start..range.end)
                .is_none_or(|closer| closer != marker)
        {
            continue;
        }
        let opener_end = range.start.saturating_add(marker.len());
        if caret_bytes <= opener_end || !source.is_char_boundary(opener_end) {
            continue;
        }
        if contains_line_break(&source[opener_end..closer_start]) {
            continue;
        }
        let mut text = String::with_capacity(source.len() + ending.as_str().len());
        text.push_str(&source[..range.end]);
        text.push_str(ending.as_str());
        text.push_str(&source[range.end..]);
        let caret = byte_index_to_char(&text, range.end + ending.as_str().len());
        return Some(ClosedInlineBreak {
            text,
            caret_chars: caret,
            marker,
        });
    }
    None
}

pub(super) fn reopen_inline_run_around_text(
    source: &str,
    caret_chars: usize,
    marker: &str,
    inserted: &str,
) -> Option<(String, usize)> {
    if marker.is_empty() || inserted.is_empty() || contains_line_break(inserted) {
        return None;
    }
    let caret_bytes = char_index_to_byte(source, caret_chars);
    if !source.is_char_boundary(caret_bytes) {
        return None;
    }
    let mut text = String::with_capacity(source.len() + marker.len() * 2 + inserted.len());
    text.push_str(&source[..caret_bytes]);
    text.push_str(marker);
    text.push_str(inserted);
    text.push_str(marker);
    text.push_str(&source[caret_bytes..]);
    let caret = caret_chars + marker.chars().count() + inserted.chars().count();
    Some((text, caret))
}

pub(super) struct LinePrefix {
    pub(super) marker: String,
    pub(super) rest_is_empty: bool,
}

pub(super) fn line_prefix_at(source: &str, caret_chars: usize) -> Option<LinePrefix> {
    let caret_bytes = char_index_to_byte(source, caret_chars);
    let mut offset = 0;
    for line in logical_lines(source) {
        let content = line.content();
        let content_end = offset + content.len();
        let ending_len = line.ending().map_or(0, |ending| ending.as_str().len());
        if caret_bytes >= offset && caret_bytes <= content_end {
            return parse_list_or_quote_prefix(content);
        }
        offset = content_end + ending_len;
        if offset >= source.len() {
            break;
        }
    }
    None
}

fn parse_list_or_quote_prefix(content: &str) -> Option<LinePrefix> {
    let trimmed = content.trim_start_matches([' ', '\t']);
    let indent_len = content.len().saturating_sub(trimmed.len());
    let marker = if trimmed.starts_with("- ") {
        "- "
    } else if trimmed.starts_with("> ") {
        "> "
    } else {
        return None;
    };
    let after = trimmed.get(marker.len()..)?;
    Some(LinePrefix {
        marker: format!("{}{marker}", &content[..indent_len]),
        rest_is_empty: after.trim().is_empty(),
    })
}

pub(super) fn continue_or_exit_line_prefix(
    source: &str,
    caret_chars: usize,
    ending: LineEnding,
) -> Option<(String, usize)> {
    let caret_bytes = char_index_to_byte(source, caret_chars);
    if byte_is_in_code_block(source, caret_bytes) {
        return None;
    }
    let mut offset = 0;
    for line in logical_lines(source) {
        let content = line.content();
        let content_end = offset + content.len();
        let ending_len = line.ending().map_or(0, |ending| ending.as_str().len());
        if caret_bytes >= offset && caret_bytes <= content_end {
            let prefix = parse_list_or_quote_prefix(content)?;
            let rel = caret_bytes.saturating_sub(offset).min(content.len());
            if rel < prefix.marker.len() {
                return None;
            }
            if prefix.rest_is_empty {
                let mut text =
                    String::with_capacity(source.len().saturating_sub(prefix.marker.len()));
                text.push_str(&source[..offset]);
                text.push_str(&source[content_end..]);
                let caret = byte_index_to_char(&text, offset);
                return Some((text, caret));
            }
            let insert_ending = ending.as_str();
            let mut text =
                String::with_capacity(source.len() + insert_ending.len() + prefix.marker.len());
            text.push_str(&source[..offset + rel]);
            text.push_str(insert_ending);
            text.push_str(&prefix.marker);
            text.push_str(&source[offset + rel..]);
            let caret = byte_index_to_char(
                &text,
                offset + rel + insert_ending.len() + prefix.marker.len(),
            );
            return Some((text, caret));
        }
        offset = content_end + ending_len;
        if offset >= source.len() {
            break;
        }
    }
    None
}

fn byte_is_in_code_block(source: &str, byte: usize) -> bool {
    let mut code_start = None;
    for (event, range) in Parser::new_ext(source, markdown_parser_options()).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(_)) => code_start = Some(range.start),
            Event::End(TagEnd::CodeBlock) => {
                if code_start.is_some_and(|start| byte >= start && byte <= range.end) {
                    return true;
                }
                code_start = None;
            }
            _ => {}
        }
    }
    false
}

fn set_heading_style(source: &str, selection: Range<usize>, level: Option<usize>) -> CommandResult {
    let selection = bounded_char_range(source, selection);
    if source.is_empty() {
        let text = level.map_or_else(String::new, |level| format!("{} ", "#".repeat(level)));
        let caret = text.chars().count();
        return CommandResult {
            text,
            selection: caret..caret,
        };
    }
    let lines = logical_line_ranges(source);
    let selected = selected_line_indexes(source, selection.clone(), &lines);
    let styles = styleable_line_styles(source, &lines);
    if selected
        .iter()
        .any(|index| styles[*index] == StyleableLine::Unavailable)
    {
        return CommandResult {
            text: source.to_owned(),
            selection,
        };
    }
    let prefix = level.map_or_else(String::new, |level| format!("{} ", "#".repeat(level)));
    rewrite_selected_lines(source, selection, |index, content| {
        match (level, styles[index]) {
            (Some(level), StyleableLine::Heading { style, syntax })
                if style.heading_level() == Some(level) =>
            {
                (content.to_owned(), syntax.opening_end)
            }
            (Some(_), StyleableLine::Heading { syntax, .. }) => (
                format!("{prefix}{}", &content[syntax.opening_end..]),
                prefix.len(),
            ),
            (Some(_), StyleableLine::Paragraph) => (format!("{prefix}{content}"), prefix.len()),
            (None, StyleableLine::Heading { syntax, .. }) => {
                let content_end = syntax.closing_start.unwrap_or(content.len());
                (content[syntax.opening_end..content_end].to_owned(), 0)
            }
            (None, StyleableLine::Paragraph) => (content.to_owned(), 0),
            (_, StyleableLine::Unavailable) => {
                unreachable!("unsupported lines are rejected before rewriting")
            }
        }
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct AtxHeadingSyntax {
    level: u8,
    opening_end: usize,
    closing_start: Option<usize>,
}

fn atx_heading_syntax(content: &str) -> Option<AtxHeadingSyntax> {
    let bytes = content.as_bytes();
    let mut marker_start = 0;
    while marker_start < bytes.len() && bytes[marker_start] == b' ' {
        marker_start += 1;
    }
    if marker_start > 3 {
        return None;
    }

    let mut marker_end = marker_start;
    while marker_end < bytes.len() && bytes[marker_end] == b'#' {
        marker_end += 1;
    }
    let level = marker_end.saturating_sub(marker_start);
    if !(1..=6).contains(&level) {
        return None;
    }
    if marker_end < bytes.len() && !matches!(bytes[marker_end], b' ' | b'\t') {
        return None;
    }

    let mut opening_end = marker_end;
    while opening_end < bytes.len() && matches!(bytes[opening_end], b' ' | b'\t') {
        opening_end += 1;
    }

    let mut trimmed_end = bytes.len();
    while trimmed_end > opening_end && matches!(bytes[trimmed_end - 1], b' ' | b'\t') {
        trimmed_end -= 1;
    }
    let mut closing_hash_start = trimmed_end;
    while closing_hash_start > opening_end && bytes[closing_hash_start - 1] == b'#' {
        closing_hash_start -= 1;
    }
    let has_closing_sequence = closing_hash_start < trimmed_end
        && closing_hash_start > 0
        && matches!(bytes[closing_hash_start - 1], b' ' | b'\t');
    let closing_start = has_closing_sequence.then(|| {
        let mut start = closing_hash_start;
        while start > opening_end && matches!(bytes[start - 1], b' ' | b'\t') {
            start -= 1;
        }
        start
    });

    Some(AtxHeadingSyntax {
        level: level as u8,
        opening_end,
        closing_start,
    })
}

fn paragraph_round_trips_through_heading(content: &str) -> bool {
    let candidate = format!("# {content}");
    let Some(syntax) = atx_heading_syntax(&candidate) else {
        return false;
    };
    let content_end = syntax.closing_start.unwrap_or(candidate.len());
    candidate
        .get(syntax.opening_end..content_end)
        .is_some_and(|round_tripped| round_tripped == content)
}

fn toggle_line_prefix(source: &str, selection: Range<usize>, prefix: &str) -> CommandResult {
    let remove = selected_lines_all(source, selection.clone(), |content| {
        content.starts_with(prefix)
    });
    rewrite_selected_lines(source, selection, |_, content| {
        if content.is_empty() {
            return (String::new(), 0);
        }
        if remove {
            (
                content.strip_prefix(prefix).unwrap_or(content).to_owned(),
                0,
            )
        } else {
            (format!("{prefix}{content}"), prefix.len())
        }
    })
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct LogicalLineRange {
    content: Range<usize>,
    full: Range<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum StyleableLine {
    Paragraph,
    Heading {
        style: BlockStyle,
        syntax: AtxHeadingSyntax,
    },
    Unavailable,
}

fn logical_line_ranges(source: &str) -> Vec<LogicalLineRange> {
    let mut offset = 0;
    logical_lines(source)
        .map(|line| {
            let content = offset..offset + line.content().len();
            let ending_length = line.ending().map_or(0, |ending| ending.as_str().len());
            let full = offset..content.end + ending_length;
            offset = full.end;
            LogicalLineRange { content, full }
        })
        .collect()
}

fn styleable_line_styles(source: &str, lines: &[LogicalLineRange]) -> Vec<StyleableLine> {
    let parser = Parser::new_ext(source, markdown_parser_options()).into_offset_iter();
    let mut unsupported_ranges = parser
        .reference_definitions()
        .iter()
        .map(|(_, definition)| definition.span.clone())
        .collect::<Vec<_>>();
    let mut paragraph_ranges = Vec::new();
    let mut heading_ranges = Vec::new();
    let mut depth = 0_usize;

    for (event, range) in parser {
        match event {
            Event::Start(tag) => {
                if depth == 0 {
                    match tag {
                        Tag::Paragraph => paragraph_ranges.push(range),
                        Tag::Heading { level, .. } => {
                            let style = BlockStyle::from_heading_level(heading_level_number(level))
                                .expect(
                                    "pulldown-cmark exposes only heading levels one through six",
                                );
                            heading_ranges.push((style, range));
                        }
                        _ => unsupported_ranges.push(range),
                    }
                }
                depth += 1;
            }
            Event::End(_) => depth = depth.saturating_sub(1),
            _ if depth == 0 => unsupported_ranges.push(range),
            _ => {}
        }
    }

    lines
        .iter()
        .map(|line| {
            let content = &source[line.content.clone()];
            let probe = if content.is_empty() {
                &line.full
            } else {
                &line.content
            };
            if let Some((style, _)) = heading_ranges
                .iter()
                .find(|(_, range)| ranges_overlap(probe, range))
            {
                return match atx_heading_syntax(content) {
                    Some(syntax)
                        if BlockStyle::from_heading_level(syntax.level) == Some(*style) =>
                    {
                        StyleableLine::Heading {
                            style: *style,
                            syntax,
                        }
                    }
                    _ => StyleableLine::Unavailable,
                };
            }
            if paragraph_ranges
                .iter()
                .any(|range| ranges_overlap(probe, range))
            {
                return if paragraph_round_trips_through_heading(content) {
                    StyleableLine::Paragraph
                } else {
                    StyleableLine::Unavailable
                };
            }
            if unsupported_ranges
                .iter()
                .any(|range| ranges_overlap(probe, range))
            {
                return StyleableLine::Unavailable;
            }
            if content.is_empty() {
                StyleableLine::Paragraph
            } else {
                StyleableLine::Unavailable
            }
        })
        .collect()
}

fn selected_line_indexes(
    source: &str,
    selection: Range<usize>,
    lines: &[LogicalLineRange],
) -> Vec<usize> {
    let selected = char_range_to_byte_range(source, bounded_char_range(source, selection));
    if selected.is_empty() {
        return lines
            .iter()
            .position(|line| {
                selected.start >= line.full.start
                    && (selected.start < line.full.end
                        || (selected.start == line.full.end && line.content.end == line.full.end))
            })
            .into_iter()
            .collect();
    }
    lines
        .iter()
        .enumerate()
        .filter_map(|(index, line)| {
            (line.full.start < selected.end && selected.start < line.full.end).then_some(index)
        })
        .collect()
}

fn selected_lines_all(
    source: &str,
    selection: Range<usize>,
    predicate: impl Fn(&str) -> bool,
) -> bool {
    let lines = logical_line_ranges(source);
    let selected = selected_line_indexes(source, selection, &lines);
    let mut nonempty = 0;
    for index in selected {
        let content = &source[lines[index].content.clone()];
        if content.is_empty() {
            continue;
        }
        nonempty += 1;
        if !predicate(content) {
            return false;
        }
    }
    nonempty > 0
}

fn rewrite_selected_lines(
    source: &str,
    selection: Range<usize>,
    rewrite: impl Fn(usize, &str) -> (String, usize),
) -> CommandResult {
    let selection = bounded_char_range(source, selection);
    let lines = logical_line_ranges(source);
    let selected = selected_line_indexes(source, selection.clone(), &lines);
    if selected.is_empty() {
        return CommandResult {
            text: source.to_owned(),
            selection,
        };
    }
    let mut is_selected = vec![false; lines.len()];
    for index in selected {
        is_selected[index] = true;
    }
    let mut text = String::with_capacity(source.len());
    let mut selection_start = None;
    let mut selection_end = 0;
    for (index, line) in lines.iter().enumerate() {
        let content = &source[line.content.clone()];
        if is_selected[index] {
            let (rewritten, prefix_length) = rewrite(index, content);
            selection_start.get_or_insert_with(|| text.len() + prefix_length.min(rewritten.len()));
            text.push_str(&rewritten);
            selection_end = text.len();
        } else {
            text.push_str(content);
        }
        text.push_str(&source[line.content.end..line.full.end]);
    }
    let selection_start = selection_start.unwrap_or(0);
    let start = text[..selection_start].chars().count();
    let end = text[..selection_end].chars().count();
    CommandResult {
        text,
        selection: start..end,
    }
}
