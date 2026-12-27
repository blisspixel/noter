//! Send only whole changed rows of ordinary editor frames. Keep rendering and
//! terminal sanitization in one place, even when output can be reused.

use std::fmt::Write as _;
use std::io::{self, Write};

const HIDE: &str = "\x1b[?25l";
const HOME: &str = "\x1b[H";
const SHOW: &str = "\x1b[?25h";
const REPAINT_INTERVAL: u8 = 64;

#[derive(Default)]
pub(super) struct FrameWriter {
    previous: Option<(u16, u16, String)>,
    partial_frames: u8,
}

// Only the editor with a visible cursor uses this exact envelope. Help,
// warnings, reviews and the small-terminal message invalidate the cache.
fn split_editor(frame: &str) -> Option<(&str, &str)> {
    let body = frame.strip_prefix(HIDE)?.strip_prefix(HOME)?;
    let without_show = body.strip_suffix(SHOW)?;
    let cursor = without_show.rfind("\x1b[")?;
    let (lines, trailer) = body.split_at(cursor);
    lines.ends_with("\x1b[0m").then_some((lines, trailer))
}

fn changed_rows(old: &str, new: &str, rows: u16) -> Option<String> {
    let (before, _) = split_editor(old)?;
    let (after, cursor) = split_editor(new)?;
    let mut before = before.split("\r\n");
    let mut after = after.split("\r\n");
    let mut output = HIDE.to_owned();
    for row in 1..=rows {
        let line = after.next()?;
        if before.next()? != line {
            let _ = write!(output, "\x1b[{row};1H{line}");
        }
    }
    if before.next().is_some() || after.next().is_some() {
        return None;
    }
    output.push_str(cursor);
    (output.len() < new.len()).then_some(output)
}

impl FrameWriter {
    pub(super) fn draw(
        &mut self,
        out: &mut impl Write,
        frame: String,
        cols: u16,
        rows: u16,
    ) -> io::Result<()> {
        // A failed write can leave any prefix on screen. Never base a later
        // patch on a frame we did not successfully send.
        let previous = self.previous.take();
        let ordinary = frame.ends_with(SHOW);
        let patch = if ordinary
            && self.partial_frames < REPAINT_INTERVAL - 1
            && let Some((width, height, old)) = previous
            && (width, height) == (cols, rows)
        {
            changed_rows(&old, &frame, rows)
        } else {
            None
        };
        if let Some(bytes) = patch {
            out.write_all(bytes.as_bytes())?;
            self.partial_frames += 1;
        } else {
            out.write_all(frame.as_bytes())?;
            self.partial_frames = 0;
        }
        out.flush()?;
        if ordinary {
            self.previous = Some((cols, rows, frame));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(value: &str, cursor: u16) -> String {
        let bar = "unchanged content with enough room for a partial update";
        format!("{HIDE}{HOME}{bar}\x1b[0m\r\n{value}\x1b[0m\r\n{bar}\x1b[0m\x1b[2;{cursor}H{SHOW}")
    }

    fn emit(writer: &mut FrameWriter, frame: &str, cols: u16) -> String {
        let mut bytes = Vec::new();
        writer.draw(&mut bytes, frame.to_owned(), cols, 3).unwrap();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn patches_replace_whole_styled_rows_and_restore_the_new_cursor() {
        let old = sample("before", 1);
        let value = "\x1b[7m界e\u{301}👩‍💻   ";
        let new = sample(value, 6);
        assert_eq!(
            changed_rows(&old, &new, 3).unwrap(),
            format!("{HIDE}\x1b[2;1H{value}\x1b[0m\x1b[2;6H{SHOW}")
        );
        let moved = sample(value, 3);
        assert_eq!(
            changed_rows(&new, &moved, 3).unwrap(),
            format!("{HIDE}\x1b[2;3H{SHOW}")
        );
        assert!(changed_rows(&old, &new, 2).is_none());
        assert!(changed_rows(&old, &new, 4).is_none());
        assert!(changed_rows(&old, &new.replace("unchanged", "changed"), 3).is_none());
    }

    #[test]
    fn resize_hidden_cursor_write_failure_and_periodic_refresh_require_full_paints() {
        let mut writer = FrameWriter::default();
        let full = sample("content", 5);
        assert_eq!(emit(&mut writer, &full, 80), full);
        for _ in 1..REPAINT_INTERVAL {
            assert_eq!(
                emit(&mut writer, &full, 80),
                format!("{HIDE}\x1b[2;5H{SHOW}")
            );
        }
        assert_eq!(emit(&mut writer, &full, 80), full);
        assert_eq!(emit(&mut writer, &full, 81), full);
        let overlay = format!("{HIDE}{HOME}help");
        assert_eq!(emit(&mut writer, &overlay, 81), overlay);
        assert_eq!(emit(&mut writer, &full, 81), full);
        assert!(
            writer
                .draw(&mut std::io::Cursor::new([0u8; 1]), full.clone(), 81, 3)
                .is_err()
        );
        assert_eq!(emit(&mut writer, &full, 81), full);
    }
}
