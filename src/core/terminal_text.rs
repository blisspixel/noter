//! Terminal-safe display of untrusted text.
//!
//! A terminal interprets control characters in its output stream. Document
//! text, file names, and typed input can all carry them, and a file that
//! reaches the terminal verbatim can move the cursor, rewrite the window
//! title, or set the system clipboard through OSC 52. Every character drawn
//! from untrusted text goes through `push_display`, which replaces anything
//! the terminal could interpret with a visible substitute.
//!
//! Columns here are terminal cells. Wide East Asian characters and emoji
//! sequences take two cells and combining marks attach to their extended
//! grapheme cluster, following Unicode Standard Annex #11 and #29 as
//! implemented by `unicode-width` and `unicode-segmentation`.

use std::ops::ControlFlow;
use std::path::Path;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Column interval between tab stops when a tab character is drawn.
pub const TAB_STOP: usize = 4;

/// The visible substitute for a character the terminal must not receive.
pub const REPLACEMENT: char = '\u{FFFD}';

// The locale clock applies this same predicate before it trims.
pub use noter_platform::is_terminal_unsafe;

/// Escapes terminal-unsafe scalars in `text` while keeping ordinary printable
/// characters readable.
pub fn escape_terminal_text(text: &str) -> String {
    let mut escaped = String::new();
    for character in text.chars() {
        if is_terminal_unsafe(character) {
            escaped.extend(character.escape_debug());
        } else {
            escaped.push(character);
        }
    }
    escaped
}

/// Escapes terminal controls in a diagnostic path while keeping ordinary
/// separators and printable characters readable.
pub fn escaped_cli_path(path: &Path) -> String {
    escape_terminal_text(&path.display().to_string())
}

/// Returns the cells `character` occupies when drawn starting at `column`.
pub fn cell_width(character: char, column: usize) -> usize {
    if character == '\t' {
        TAB_STOP - column % TAB_STOP
    } else if is_terminal_unsafe(character) {
        1
    } else {
        character.width().unwrap_or(1)
    }
}

/// Appends `character` as it is drawn at `column` and returns its width.
///
/// Tabs become spaces to the next tab stop. Other unsafe characters become
/// [`REPLACEMENT`]. Nothing that reaches `out` is a terminal control.
pub fn push_display(out: &mut String, character: char, column: usize) -> usize {
    let width = cell_width(character, column);
    if character == '\t' {
        out.extend(std::iter::repeat_n(' ', width));
    } else if is_terminal_unsafe(character) {
        out.push(REPLACEMENT);
    } else {
        out.push(character);
    }
    width
}

/// Visits `(byte_offset, cluster)` over display units of `text`.
///
/// Extended grapheme clusters are preserved intact when every scalar in the
/// cluster is terminal-safe. Any cluster containing a terminal-unsafe scalar
/// (including `\t`, C0/C1 controls, bidi controls, and line separators) is
/// split into individual scalars so no control character can hide inside a
/// cluster.
pub fn for_each_display_cluster<'a>(
    text: &'a str,
    mut visit: impl FnMut(usize, &'a str) -> ControlFlow<()>,
) {
    for (cluster_start, cluster) in text.grapheme_indices(true) {
        if cluster.chars().any(is_terminal_unsafe) {
            for (rel_offset, character) in cluster.char_indices() {
                let len = character.len_utf8();
                let scalar = &cluster[rel_offset..rel_offset + len];
                if visit(cluster_start + rel_offset, scalar).is_break() {
                    return;
                }
            }
        } else if visit(cluster_start, cluster).is_break() {
            return;
        }
    }
}

/// Returns the cells one display `cluster` occupies when drawn at `column`.
pub fn cluster_width(cluster: &str, column: usize) -> usize {
    let mut chars = cluster.chars();
    let Some(first) = chars.next() else {
        return 0;
    };
    if chars.next().is_none() {
        return cell_width(first, column);
    }
    if cluster.chars().any(is_terminal_unsafe) {
        return cluster.chars().fold(0, |width, character| {
            width + cell_width(character, column + width)
        });
    }
    cluster.width()
}

/// Appends one display `cluster` as drawn at `column` and returns its width.
pub fn push_display_cluster(out: &mut String, cluster: &str, column: usize) -> usize {
    let mut chars = cluster.chars();
    let Some(first) = chars.next() else {
        return 0;
    };
    if chars.next().is_none() {
        return push_display(out, first, column);
    }
    if cluster.chars().any(is_terminal_unsafe) {
        return cluster.chars().fold(0, |width, character| {
            width + push_display(out, character, column + width)
        });
    }
    out.push_str(cluster);
    cluster.width()
}

/// Returns `text` with every unsafe character replaced, for one-line labels
/// such as file names, status messages, and prompt input.
pub fn sanitize_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut column = 0;
    for_each_display_cluster(text, |_, cluster| {
        column += push_display_cluster(&mut out, cluster, column);
        ControlFlow::Continue(())
    });
    out
}

/// Returns `text` sanitized and cut or padded to exactly `width` cells.
///
/// A wide character or emoji cluster that would straddle the last cell is
/// replaced by spaces, so the result never draws past `width`.
pub fn fit_line(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let mut out = String::with_capacity(width);
    let mut column = 0;
    for_each_display_cluster(text, |_, cluster| {
        let cells = cluster_width(cluster, column);
        if column + cells > width || (cells == 0 && column == width) {
            return ControlFlow::Break(());
        }
        column += push_display_cluster(&mut out, cluster, column);
        ControlFlow::Continue(())
    });
    out.extend(std::iter::repeat_n(' ', width - column));
    out
}

/// Returns the cells `text` occupies when drawn from column zero.
pub fn display_width(text: &str) -> usize {
    let mut column = 0;
    for_each_display_cluster(text, |_, cluster| {
        column += cluster_width(cluster, column);
        ControlFlow::Continue(())
    });
    column
}

/// Returns the column where the character at byte `offset` of `line` starts.
///
/// An offset past the end, or inside a grapheme cluster, counts every cluster
/// that starts before it.
pub fn column_of(line: &str, offset: usize) -> usize {
    let mut column = 0;
    for_each_display_cluster(line, |start, cluster| {
        if start >= offset {
            return ControlFlow::Break(());
        }
        column += cluster_width(cluster, column);
        ControlFlow::Continue(())
    });
    column
}

/// Returns the byte offset of the grapheme cluster drawn at `column` of `line`.
///
/// A column inside a wide character, emoji sequence, or tab resolves to that
/// cluster's start, and a column past the end resolves to the end of the line,
/// so the result is always a character boundary.
pub fn offset_at_column(line: &str, column: usize) -> usize {
    let mut start_column = 0;
    let mut found = line.len();
    for_each_display_cluster(line, |offset, cluster| {
        let width = cluster_width(cluster, start_column);
        if column < start_column + width {
            found = offset;
            return ControlFlow::Break(());
        }
        start_column += width;
        ControlFlow::Continue(())
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn diagnostic_paths_escape_terminal_commands_and_reordering() {
        let path = Path::new("notes\u{1b}]52;c;YQ==\u{7}\u{1b}\\\n\t\u{9b}\u{202e}\u{2028}.md");
        let escaped = escaped_cli_path(path);

        assert!(!escaped.chars().any(is_terminal_unsafe));
        assert!(escaped.contains("\\u{1b}]52;c;YQ==\\u{7}"));
        assert!(escaped.contains("\\n\\t\\u{9b}\\u{202e}\\u{2028}"));
        assert_eq!(
            escaped_cli_path(Path::new("a/b c/世界.md")),
            "a/b c/世界.md"
        );
    }

    #[test]
    fn control_and_reordering_characters_are_unsafe() {
        for character in [
            '\u{0}', '\u{7}', '\u{1B}', '\u{7F}', '\u{80}', '\u{9B}', '\u{9F}', '\u{2028}',
            '\u{2029}', '\u{061C}', '\u{200E}', '\u{200F}', '\u{202A}', '\u{202E}', '\u{2066}',
            '\u{2069}', '\u{206A}', '\u{206F}',
        ] {
            assert!(is_terminal_unsafe(character), "{character:?}");
        }
        for character in ['a', ' ', '\u{A0}', 'é', '世', '\u{200D}', '\u{2030}'] {
            assert!(!is_terminal_unsafe(character), "{character:?}");
        }
    }

    #[test]
    fn deprecated_format_controls_are_inert_in_terminal_output() {
        let controls = "\u{206A}\u{206B}\u{206C}\u{206D}\u{206E}\u{206F}";
        assert_eq!(sanitize_line(controls), REPLACEMENT.to_string().repeat(6));
        assert_eq!(
            fit_line(&format!("界{controls}a"), 9),
            format!("界{}a", REPLACEMENT.to_string().repeat(6))
        );
        assert_eq!(display_width(controls), 6);
        assert_eq!(
            escaped_cli_path(Path::new(controls)),
            "\\u{206a}\\u{206b}\\u{206c}\\u{206d}\\u{206e}\\u{206f}"
        );
    }

    #[test]
    fn escape_sequences_are_shown_not_executed() {
        let osc52 = "before\u{1B}]52;c;ZWNobyBvd25lZA==\u{7}after";
        let shown = sanitize_line(osc52);
        assert_eq!(shown, "before\u{FFFD}]52;c;ZWNobyBvd25lZA==\u{FFFD}after");
        assert_eq!(sanitize_line("\u{9B}31m"), "\u{FFFD}31m");
    }

    #[test]
    fn tabs_expand_to_the_next_stop() {
        assert_eq!(sanitize_line("\tx"), "    x");
        assert_eq!(sanitize_line("ab\tx"), "ab  x");
        assert_eq!(sanitize_line("abcd\tx"), "abcd    x");
        assert_eq!(display_width("ab\tx"), 5);
    }

    #[test]
    fn wide_and_combining_characters_use_their_cell_widths() {
        assert_eq!(display_width("世界"), 4);
        assert_eq!(display_width("e\u{301}"), 1);
        assert_eq!(display_width("a\u{1B}b"), 3);
        // Bidirectional controls are zero width to unicode-width, but they are
        // drawn as a one-cell replacement and must be measured that way.
        for control in ['\u{200E}', '\u{202E}', '\u{2066}', '\u{061C}'] {
            assert_eq!(display_width(&control.to_string()), 1, "{control:?}");
        }
    }

    #[test]
    fn columns_and_offsets_round_trip_on_character_boundaries() {
        let line = "a世\tb";
        assert_eq!(column_of(line, 0), 0);
        assert_eq!(column_of(line, 1), 1);
        assert_eq!(column_of(line, 4), 3);
        assert_eq!(column_of(line, 5), 4);
        assert_eq!(column_of(line, 99), 5);
        // Inside the three-byte character counts only what starts before it.
        assert_eq!(column_of(line, 2), 3);

        assert_eq!(offset_at_column(line, 0), 0);
        assert_eq!(offset_at_column(line, 1), 1);
        assert_eq!(offset_at_column(line, 2), 1);
        assert_eq!(offset_at_column(line, 3), 4);
        assert_eq!(offset_at_column(line, 4), 5);
        assert_eq!(offset_at_column(line, 5), line.len());
        assert_eq!(offset_at_column(line, 50), line.len());
    }

    #[test]
    fn extended_grapheme_clusters_use_cluster_cell_widths() {
        // Skin-tone modifier, ZWJ sequence, VS16 emoji, keycap, regional flag, combining mark.
        let thumb_light = "\u{1F44D}\u{1F3FB}";
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}";
        let heart = "\u{2764}\u{FE0F}";
        let keycap = "1\u{FE0F}\u{20E3}";
        let flag = "\u{1F1FA}\u{1F1F8}";

        assert_eq!(display_width(thumb_light), 2);
        assert_eq!(display_width(family), 2);
        assert_eq!(display_width(heart), 2);
        assert_eq!(display_width(keycap), 2);
        assert_eq!(display_width(flag), 2);
        assert_eq!(display_width("e\u{0301}"), 1);

        // Straddling a 2-cell emoji cluster pads cleanly instead of splitting it.
        assert_eq!(fit_line(&format!("a{family}b"), 2), "a ");
        assert_eq!(fit_line(&format!("a{family}b"), 3), format!("a{family}"));
        assert_eq!(fit_line(&format!("a{family}b"), 4), format!("a{family}b"));
        assert_eq!(fit_line("\u{0301}a", 0), "");

        // Column <-> offset mapping treats the whole grapheme cluster as one unit.
        let line = format!("a{family}b");
        let after_family = 1 + family.len();
        assert_eq!(column_of(&line, 1), 1);
        assert_eq!(column_of(&line, after_family), 3);
        assert_eq!(offset_at_column(&line, 1), 1);
        assert_eq!(offset_at_column(&line, 2), 1);
        assert_eq!(offset_at_column(&line, 3), after_family);

        // Unsafe characters adjacent to or inside a cluster are still replaced.
        let mut out = String::new();
        assert_eq!(push_display_cluster(&mut out, "", 0), 0);
        assert_eq!(cluster_width("", 0), 0);
        assert_eq!(cluster_width("a\u{1B}", 0), 2);
        assert_eq!(push_display_cluster(&mut out, "a\u{1B}", 0), 2);
        assert_eq!(out, "a\u{FFFD}");
        assert_eq!(display_width("\r\n"), 2);
        assert_eq!(sanitize_line("\r\n"), "\u{FFFD}\u{FFFD}");

        // Multi-scalar unsafe cluster with tab at nonzero column, nonzero offset,
        // and trailing zero-width cluster at exact width boundary.
        assert_eq!(cluster_width("a\t", 1), 3);
        let mut tab_out = String::new();
        assert_eq!(push_display_cluster(&mut tab_out, "a\t", 1), 3);
        assert_eq!(tab_out, "a  ");
        assert_eq!(column_of("a\r\nb", 2), 2);
        assert_eq!(offset_at_column("a\r\nb", 2), 2);
        assert_eq!(fit_line("a\r\nb", 2), "a\u{FFFD}");
        assert_eq!(fit_line("a\u{200B}", 1), "a");
        assert_eq!(fit_line("\u{0301}a", 1), "\u{0301}a");
    }

    #[test]
    fn fitted_lines_are_exactly_the_requested_width() {
        assert_eq!(fit_line("abc", 5), "abc  ");
        assert_eq!(fit_line("abcdef", 3), "abc");
        assert_eq!(fit_line("a世", 2), "a ");
        assert_eq!(fit_line("\u{1B}[2J", 4), "\u{FFFD}[2J");
        assert_eq!(fit_line("anything", 0), "");
    }

    proptest! {
        #[test]
        fn fitted_lines_fill_the_width_with_safe_characters(text in any::<String>(), width in 0_usize..120) {
            let fitted = fit_line(&text, width);
            prop_assert_eq!(display_width(&fitted), width);
            prop_assert!(!fitted.chars().any(is_terminal_unsafe));
        }

        #[test]
        fn sanitized_text_never_contains_unsafe_characters(text in any::<String>()) {
            let shown = sanitize_line(&text);
            prop_assert!(!shown.chars().any(is_terminal_unsafe));
            prop_assert_eq!(display_width(&shown), display_width(&text));
        }

        #[test]
        fn every_column_maps_to_a_character_boundary(text in any::<String>(), column in 0_usize..200) {
            let offset = offset_at_column(&text, column);
            prop_assert!(text.is_char_boundary(offset));
            prop_assert!(column_of(&text, offset) <= column.max(display_width(&text)));
        }
    }
}
