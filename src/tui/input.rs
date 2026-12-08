//! Terminal input decoding.
//!
//! A read from the terminal can end anywhere: inside a UTF-8 character,
//! inside a control sequence, or inside a bracketed paste. The decoder holds
//! back an incomplete tail until the next read completes it, so no input is
//! split or garbled. Timed adapters resolve a lone ESC after a short wait;
//! adapters with blocking reads retain immediate Escape behavior.

/// A parsed terminal key event.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TuiKey {
    Char(char),
    Enter,
    Backspace,
    Delete,
    Tab,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    CtrlLeft,
    CtrlRight,
    Escape,
    Ctrl(char),
    F(u8),
}

/// A parsed mouse event from SGR mouse tracking.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TuiMouseEvent {
    Press { col: u16, row: u16 },
    ScrollUp { col: u16, row: u16 },
    ScrollDown { col: u16, row: u16 },
}

/// A parsed high-level TUI input event.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum TuiEvent {
    Key(TuiKey),
    Mouse(TuiMouseEvent),
    /// Text delivered by the terminal's bracketed paste, as one unit.
    Paste(String),
}

use std::time::{Duration, Instant};

use noter::core::limits::MAX_DOCUMENT_BYTES;

/// Bytes that open and close a bracketed paste.
const PASTE_START: &[u8] = b"\x1b[200~";
const PASTE_END: &[u8] = b"\x1b[201~";

/// Longest incomplete control sequence retained before treating it as noise.
const MAX_SEQUENCE_BYTES: usize = 64;

/// Longest incomplete control string (OSC/DCS/APC/PM) retained before dropping.
const MAX_CONTROL_STRING_BYTES: usize = 256;

/// Returns whether `bytes` is a bare 2-byte ECMA-48 control-string introducer
/// (`ESC ]`, `ESC P`, `ESC _`, or `ESC ^`) that may either start a terminal
/// reply or be an unbound Alt chord.
const fn is_bare_control_string_opener(bytes: &[u8]) -> bool {
    matches!(bytes, [0x1b, b']' | b'P' | b'_' | b'^'])
}

/// Time to distinguish a bare Escape key from a split control sequence.
const ESCAPE_TIMEOUT: Duration = Duration::from_millis(100);

/// Turns raw terminal input into events, holding back any character,
/// control sequence, or paste that a read split in two.
#[derive(Default, Debug)]
pub struct InputDecoder {
    pending: Vec<u8>,
    paste: Option<Vec<u8>>,
    escape_since: Option<Instant>,
}

/// The first complete item at the start of the pending bytes.
enum Decoded {
    Event(TuiEvent, usize),
    PasteStart(usize),
    Ignored(usize),
    Incomplete,
}

impl InputDecoder {
    /// Decodes `bytes` after anything held back from earlier reads.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<TuiEvent> {
        self.feed_at(bytes, Instant::now())
    }

    pub(super) fn feed_at(&mut self, bytes: &[u8], now: Instant) -> Vec<TuiEvent> {
        self.pending.extend_from_slice(bytes);
        let mut events = Vec::new();
        let mut index = 0;
        while index < self.pending.len() {
            let rest = &self.pending[index..];
            if let Some(paste) = &mut self.paste {
                if let Some(end) = find(rest, PASTE_END) {
                    extend_bounded(paste, &rest[..end]);
                    let text = String::from_utf8_lossy(paste).into_owned();
                    events.push(TuiEvent::Paste(text));
                    self.paste = None;
                    index += end + PASTE_END.len();
                    continue;
                }
                // Keep a possible start of the closing marker for the next read.
                let keep = partial_suffix(rest, PASTE_END);
                extend_bounded(paste, &rest[..rest.len() - keep]);
                index += rest.len() - keep;
                break;
            }
            match decode(rest) {
                Decoded::Event(event, used) => {
                    events.push(event);
                    index += used;
                }
                Decoded::PasteStart(used) => {
                    self.paste = Some(Vec::new());
                    index += used;
                }
                Decoded::Ignored(used) => index += used,
                Decoded::Incomplete => break,
            }
        }
        self.pending.drain(..index);
        if self.paste.is_none()
            && (self.pending == b"\x1b" || is_bare_control_string_opener(&self.pending))
        {
            if !bytes.is_empty() {
                self.escape_since = Some(now);
            }
        } else {
            self.escape_since = None;
        }
        events
    }

    /// Remaining wait for a lone ESC or bare control-string opener; other
    /// incomplete input has no deadline.
    pub fn escape_delay(&self, now: Instant) -> Option<Duration> {
        self.escape_since
            .map(|since| ESCAPE_TIMEOUT.saturating_sub(now.saturating_duration_since(since)))
    }

    /// Resolves a bare Escape or timed-out 2-byte control-string opener once
    /// its ambiguity interval has elapsed.
    pub fn expire_escape(&mut self, now: Instant) -> Option<TuiEvent> {
        if self.escape_delay(now) != Some(Duration::ZERO) {
            return None;
        }
        self.finish_escape()
    }

    /// Resolves a pending bare Escape for adapters without timed reads.
    /// A bare 2-byte control-string opener (`ESC ]`, `ESC P`, `ESC _`, `ESC ^`)
    /// is discarded silently so an unbound Alt chord never swallows later keys.
    pub fn finish_escape(&mut self) -> Option<TuiEvent> {
        self.escape_since.take()?;
        let is_lone_escape = self.pending == b"\x1b";
        self.pending.clear();
        is_lone_escape.then_some(TuiEvent::Key(TuiKey::Escape))
    }
}

/// Decodes the first complete item of `bytes`.
fn decode(bytes: &[u8]) -> Decoded {
    let Some(&first) = bytes.first() else {
        return Decoded::Incomplete;
    };
    if first == 0x1b {
        return decode_escape(bytes);
    }
    if first < 0x20 || first == 0x7f {
        return control_key(first).map_or(Decoded::Ignored(1), |key| {
            Decoded::Event(TuiEvent::Key(key), 1)
        });
    }
    let length = match first {
        0x00..=0x7f => 1,
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        // A stray continuation byte or an invalid lead byte starts nothing.
        _ => return Decoded::Ignored(1),
    };
    if bytes.len() < length {
        // Wait for the rest only while every byte so far could continue it.
        return if bytes[1..].iter().all(|byte| byte & 0xc0 == 0x80) {
            Decoded::Incomplete
        } else {
            Decoded::Ignored(1)
        };
    }
    match std::str::from_utf8(&bytes[..length])
        .ok()
        .and_then(|text| text.chars().next())
    {
        Some(character) if !character.is_control() => {
            Decoded::Event(TuiEvent::Key(TuiKey::Char(character)), length)
        }
        Some(_) => Decoded::Ignored(length),
        None => Decoded::Ignored(1),
    }
}

/// Maps a C0 control byte to a key. Unbound controls produce no key, so
/// they are never inserted into the document.
const fn control_key(byte: u8) -> Option<TuiKey> {
    Some(match byte {
        0x08 | 0x7f => TuiKey::Backspace,
        0x09 => TuiKey::Tab,
        // Raw mode clears ICRNL, so Enter arrives as CR and Ctrl+J as LF.
        0x0d => TuiKey::Enter,
        0x01..=0x1a => TuiKey::Ctrl((b'a' + byte - 1) as char),
        0x1f => TuiKey::Ctrl('_'),
        _ => return None,
    })
}

/// Decodes a sequence that starts with ESC.
fn decode_escape(bytes: &[u8]) -> Decoded {
    match bytes.get(1) {
        // SS3 forms, sent for arrows and Home/End in application cursor mode
        // and for F1 to F4. Anything else after ESC O is Alt+Shift+O, and the
        // byte after it is decoded on its own.
        Some(b'O') => {
            let key = match bytes.get(2) {
                None => return Decoded::Incomplete,
                Some(b'A') => TuiKey::Up,
                Some(b'B') => TuiKey::Down,
                Some(b'C') => TuiKey::Right,
                Some(b'D') => TuiKey::Left,
                Some(b'H') => TuiKey::Home,
                Some(b'F') => TuiKey::End,
                Some(b'P') => TuiKey::F(1),
                Some(b'Q') => TuiKey::F(2),
                Some(b'R') => TuiKey::F(3),
                Some(b'S') => TuiKey::F(4),
                Some(_) => return Decoded::Ignored(2),
            };
            Decoded::Event(TuiEvent::Key(key), 3)
        }
        Some(b'[') => decode_csi(bytes),
        // ECMA-48 control strings (OSC `]`, DCS `P`, APC `_`, PM `^`) such as
        // terminal color replies must be consumed until BEL or ST so their
        // payload is never typed into the document.
        Some(b']' | b'P' | b'_' | b'^') => decode_control_string(bytes),
        // Alt with a printable key has no binding; the chord types nothing.
        Some(0x20..=0x7e) => Decoded::Ignored(2),
        // A read boundary does not distinguish Escape from a sequence prefix.
        None => Decoded::Incomplete,
        // ESC before a control or non-ASCII byte is Escape; decode that byte
        // on its own, preserving the existing non-ASCII Alt behavior.
        Some(_) => Decoded::Event(TuiEvent::Key(TuiKey::Escape), 1),
    }
}

/// Decodes ECMA-48 control strings (`ESC ]` OSC, `ESC P` DCS, `ESC _` APC,
/// `ESC ^` PM) terminated by BEL (`0x07`), CAN/SUB (`0x18`/`0x1a`), or ST
/// (`ESC \`).
fn decode_control_string(bytes: &[u8]) -> Decoded {
    let limit = bytes.len().min(MAX_CONTROL_STRING_BYTES);
    let mut index = 2;
    while index < limit {
        match bytes[index] {
            0x07 | 0x18 | 0x1a => return Decoded::Ignored(index + 1),
            0x1b => match bytes.get(index + 1) {
                Some(b'\\') => return Decoded::Ignored(index + 2),
                // Interrupted by a new escape sequence: drop the partial string
                // and decode the new ESC on its own.
                Some(_) => return Decoded::Ignored(index),
                None if bytes.len() < MAX_CONTROL_STRING_BYTES => return Decoded::Incomplete,
                None => return Decoded::Ignored(bytes.len()),
            },
            _ => index += 1,
        }
    }
    if bytes.len() < MAX_CONTROL_STRING_BYTES {
        Decoded::Incomplete
    } else {
        Decoded::Ignored(MAX_CONTROL_STRING_BYTES)
    }
}

/// Decodes `ESC [ parameters final`.
fn decode_csi(bytes: &[u8]) -> Decoded {
    // Parameter and intermediate bytes, then one final byte (ECMA-48).
    let final_index = 2 + bytes[2..]
        .iter()
        .take_while(|byte| (0x20..=0x3f).contains(*byte))
        .count();
    match bytes.get(final_index) {
        Some(0x40..=0x7e) => {}
        // Anything else cannot continue a sequence: drop ESC [ plus any
        // orphaned parameter bytes, and decode the interrupting byte on its own.
        Some(_) => return Decoded::Ignored(final_index),
        None if bytes.len() < MAX_SEQUENCE_BYTES => return Decoded::Incomplete,
        None => return Decoded::Ignored(bytes.len()),
    }
    let used = final_index + 1;
    let Ok(parameters) = std::str::from_utf8(&bytes[2..final_index]) else {
        return Decoded::Ignored(used);
    };
    if &bytes[..used] == PASTE_START {
        return Decoded::PasteStart(used);
    }
    let final_byte = bytes[final_index];
    let event = parameters.strip_prefix('<').map_or_else(
        || csi_key(parameters, final_byte).map(TuiEvent::Key),
        |mouse| decode_sgr_mouse(mouse, final_byte).map(TuiEvent::Mouse),
    );
    event.map_or(Decoded::Ignored(used), |event| Decoded::Event(event, used))
}

/// Decodes an SGR mouse report: `code;column;row` then `M` or `m`.
fn decode_sgr_mouse(parameters: &str, final_byte: u8) -> Option<TuiMouseEvent> {
    let mut fields = parameters.split(';').map(str::parse::<u16>);
    let (Some(Ok(code)), Some(Ok(col)), Some(Ok(row)), None) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return None;
    };
    match (code, final_byte) {
        (64, b'M') => Some(TuiMouseEvent::ScrollUp { col, row }),
        (65, b'M') => Some(TuiMouseEvent::ScrollDown { col, row }),
        (0, b'M') => Some(TuiMouseEvent::Press { col, row }),
        _ => None,
    }
}

/// Maps a CSI key report to a key.
fn csi_key(parameters: &str, final_byte: u8) -> Option<TuiKey> {
    Some(match (parameters, final_byte) {
        ("", b'A') => TuiKey::Up,
        ("", b'B') => TuiKey::Down,
        ("", b'C') => TuiKey::Right,
        ("", b'D') => TuiKey::Left,
        ("", b'H') | ("1" | "7", b'~') => TuiKey::Home,
        ("", b'F') | ("4" | "8", b'~') => TuiKey::End,
        ("3", b'~') => TuiKey::Delete,
        ("5", b'~') => TuiKey::PageUp,
        ("6", b'~') => TuiKey::PageDown,
        ("1;5", b'C') => TuiKey::CtrlRight,
        ("1;5", b'D') => TuiKey::CtrlLeft,
        ("11", b'~') => TuiKey::F(1),
        ("12", b'~') => TuiKey::F(2),
        ("13", b'~') => TuiKey::F(3),
        ("14", b'~') => TuiKey::F(4),
        ("15", b'~') => TuiKey::F(5),
        _ => return None,
    })
}

/// Most pasted bytes kept. One byte past the document limit is enough for
/// the insertion policy to report the paste as shortened; the rest of an
/// oversized or unterminated paste is read and dropped, so memory stays
/// bounded and pasted bytes are never run as keys.
const MAX_PASTE_BYTES: usize = MAX_DOCUMENT_BYTES + 1;

fn extend_bounded(paste: &mut Vec<u8>, bytes: &[u8]) {
    let room = MAX_PASTE_BYTES.saturating_sub(paste.len());
    paste.extend_from_slice(&bytes[..bytes.len().min(room)]);
}

/// Returns where `needle` first occurs in `haystack`.
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Returns the length of the longest suffix of `bytes` that begins `marker`.
fn partial_suffix(bytes: &[u8], marker: &[u8]) -> usize {
    (1..marker.len().min(bytes.len() + 1))
        .rev()
        .find(|&length| bytes.ends_with(&marker[..length]))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_all(bytes: &[u8]) -> Vec<TuiEvent> {
        InputDecoder::default().feed(bytes)
    }

    #[test]
    fn parse_input_bytes_recognizes_printable_ascii_and_unicode() {
        let events = decode_all("Hello, 世界!".as_bytes());
        assert_eq!(
            events,
            vec![
                TuiEvent::Key(TuiKey::Char('H')),
                TuiEvent::Key(TuiKey::Char('e')),
                TuiEvent::Key(TuiKey::Char('l')),
                TuiEvent::Key(TuiKey::Char('l')),
                TuiEvent::Key(TuiKey::Char('o')),
                TuiEvent::Key(TuiKey::Char(',')),
                TuiEvent::Key(TuiKey::Char(' ')),
                TuiEvent::Key(TuiKey::Char('世')),
                TuiEvent::Key(TuiKey::Char('界')),
                TuiEvent::Key(TuiKey::Char('!')),
            ]
        );
    }

    #[test]
    fn parse_input_bytes_recognizes_dual_shortcuts() {
        // Ctrl+O, Ctrl+S, Ctrl+X, Ctrl+Q, Ctrl+Z, Ctrl+K
        let events = decode_all(&[0x0f, 0x13, 0x18, 0x11, 0x1a, 0x0b]);
        assert_eq!(
            events,
            vec![
                TuiEvent::Key(TuiKey::Ctrl('o')),
                TuiEvent::Key(TuiKey::Ctrl('s')),
                TuiEvent::Key(TuiKey::Ctrl('x')),
                TuiEvent::Key(TuiKey::Ctrl('q')),
                TuiEvent::Key(TuiKey::Ctrl('z')),
                TuiEvent::Key(TuiKey::Ctrl('k')),
            ]
        );
    }

    #[test]
    fn parse_input_bytes_recognizes_csi_navigation_arrows_and_keys() {
        // Up (\x1b[A), Down (\x1b[B), Home (\x1b[H), Delete (\x1b[3~)
        let events = decode_all(b"\x1b[A\x1b[B\x1b[H\x1b[3~");
        assert_eq!(
            events,
            vec![
                TuiEvent::Key(TuiKey::Up),
                TuiEvent::Key(TuiKey::Down),
                TuiEvent::Key(TuiKey::Home),
                TuiEvent::Key(TuiKey::Delete),
            ]
        );
    }

    #[test]
    fn parse_input_bytes_recognizes_sgr_mouse_events() {
        // Left click at col 10, row 5: \x1b[<0;10;5M
        // Scroll up at col 20, row 8: \x1b[<64;20;8M
        // Scroll down at col 20, row 8: \x1b[<65;20;8M
        let events = decode_all(b"\x1b[<0;10;5M\x1b[<64;20;8M\x1b[<65;20;8M");
        assert_eq!(
            events,
            vec![
                TuiEvent::Mouse(TuiMouseEvent::Press { col: 10, row: 5 }),
                TuiEvent::Mouse(TuiMouseEvent::ScrollUp { col: 20, row: 8 }),
                TuiEvent::Mouse(TuiMouseEvent::ScrollDown { col: 20, row: 8 }),
            ]
        );
    }

    fn key(key: TuiKey) -> TuiEvent {
        TuiEvent::Key(key)
    }

    #[test]
    fn characters_split_across_reads_are_joined() {
        let mut decoder = InputDecoder::default();
        let bytes = "é世😀".as_bytes();
        let mut events = Vec::new();
        for byte in bytes {
            events.extend(decoder.feed(std::slice::from_ref(byte)));
        }
        assert_eq!(
            events,
            vec![
                key(TuiKey::Char('é')),
                key(TuiKey::Char('世')),
                key(TuiKey::Char('😀')),
            ]
        );
    }

    #[test]
    fn sequences_split_across_reads_are_joined() {
        let mut decoder = InputDecoder::default();
        assert_eq!(decoder.feed(b"\x1b[3").len(), 0);
        assert_eq!(decoder.feed(b"~"), vec![key(TuiKey::Delete)]);
        assert_eq!(decoder.feed(b"\x1b[<0;12").len(), 0);
        assert_eq!(
            decoder.feed(b";4M"),
            vec![TuiEvent::Mouse(TuiMouseEvent::Press { col: 12, row: 4 })]
        );
    }

    #[test]
    fn every_sequence_split_including_after_escape_is_joined() {
        let sequences: &[(&[u8], TuiEvent)] = &[
            (b"\x1b[A", key(TuiKey::Up)),
            (b"\x1b[B", key(TuiKey::Down)),
            (b"\x1b[C", key(TuiKey::Right)),
            (b"\x1b[D", key(TuiKey::Left)),
            (b"\x1bOA", key(TuiKey::Up)),
            (b"\x1bOB", key(TuiKey::Down)),
            (b"\x1bOC", key(TuiKey::Right)),
            (b"\x1bOD", key(TuiKey::Left)),
            (b"\x1b[3~", key(TuiKey::Delete)),
            (b"\x1b[1;5D", key(TuiKey::CtrlLeft)),
            (b"\x1bOP", key(TuiKey::F(1))),
            (
                b"\x1b[<0;12;4M",
                TuiEvent::Mouse(TuiMouseEvent::Press { col: 12, row: 4 }),
            ),
            (
                b"\x1b[<64;12;4M",
                TuiEvent::Mouse(TuiMouseEvent::ScrollUp { col: 12, row: 4 }),
            ),
            (
                b"\x1b[<65;12;4M",
                TuiEvent::Mouse(TuiMouseEvent::ScrollDown { col: 12, row: 4 }),
            ),
        ];
        let now = Instant::now();
        for (bytes, expected) in sequences {
            for split in 1..bytes.len() {
                let mut decoder = InputDecoder::default();
                assert_eq!(decoder.feed_at(&bytes[..split], now), Vec::new());
                assert_eq!(decoder.expire_escape(now + ESCAPE_TIMEOUT / 2), None);
                assert_eq!(
                    decoder.feed_at(&bytes[split..], now + ESCAPE_TIMEOUT / 2),
                    vec![expected.clone()],
                    "split {split} in {bytes:?}"
                );
                assert_eq!(decoder.expire_escape(now + ESCAPE_TIMEOUT), None);
            }
            let mut decoder = InputDecoder::default();
            let mut events = Vec::new();
            for byte in *bytes {
                events.extend(decoder.feed_at(std::slice::from_ref(byte), now));
            }
            assert_eq!(events, vec![expected.clone()]);
        }
    }

    #[test]
    fn bare_escape_expires_once_and_empty_reads_do_not_restart_it() {
        let mut decoder = InputDecoder::default();
        let now = Instant::now();
        assert_eq!(decoder.feed_at(b"\x1b", now), Vec::new());
        assert_eq!(decoder.escape_delay(now), Some(ESCAPE_TIMEOUT));
        assert_eq!(decoder.feed_at(b"", now + ESCAPE_TIMEOUT / 2), Vec::new());
        assert_eq!(
            decoder.escape_delay(now + ESCAPE_TIMEOUT / 2),
            Some(ESCAPE_TIMEOUT / 2)
        );
        assert_eq!(
            decoder.expire_escape(
                (now + ESCAPE_TIMEOUT)
                    .checked_sub(Duration::from_nanos(1))
                    .expect("one nanosecond fits in the timeout"),
            ),
            None
        );
        assert_eq!(
            decoder.expire_escape(now + ESCAPE_TIMEOUT),
            Some(key(TuiKey::Escape))
        );
        assert_eq!(decoder.expire_escape(now + ESCAPE_TIMEOUT), None);
        assert_eq!(decoder.escape_delay(now + ESCAPE_TIMEOUT), None);
        assert_eq!(
            decoder.feed_at(b"x", now + ESCAPE_TIMEOUT),
            vec![key(TuiKey::Char('x'))]
        );
    }

    #[test]
    fn escape_timeout_never_flushes_utf8_sequences_or_paste() {
        let now = Instant::now();
        for bytes in ["é世😀".as_bytes(), b"\x1b[200~a\x1b[201~"] {
            let expected = decode_all(bytes);
            for split in 1..bytes.len() {
                let mut decoder = InputDecoder::default();
                let mut events = decoder.feed_at(&bytes[..split], now);
                // Only the bare ESC before a sequence has a deadline.
                if split != 1 || bytes[0] != 0x1b {
                    assert_eq!(decoder.expire_escape(now + ESCAPE_TIMEOUT), None);
                }
                let continuation = if split == 1 && bytes[0] == 0x1b {
                    now + ESCAPE_TIMEOUT / 2
                } else {
                    now + ESCAPE_TIMEOUT * 2
                };
                events.extend(decoder.feed_at(&bytes[split..], continuation));
                assert_eq!(events, expected, "split {split} in {bytes:?}");
            }
        }
        let mut decoder = InputDecoder::default();
        assert_eq!(decoder.feed_at(b"\x1b[", now), Vec::new());
        assert_eq!(decoder.expire_escape(now + ESCAPE_TIMEOUT), None);
        assert_eq!(
            decoder.feed_at(b"A", now + ESCAPE_TIMEOUT),
            vec![key(TuiKey::Up)]
        );
    }

    #[test]
    fn a_new_trailing_escape_gets_its_own_deadline() {
        let mut decoder = InputDecoder::default();
        let now = Instant::now();
        assert_eq!(decoder.feed_at(b"\x1b", now), Vec::new());
        let later = now + ESCAPE_TIMEOUT / 2;
        assert_eq!(decoder.feed_at(b"\x1b", later), vec![key(TuiKey::Escape)]);
        assert_eq!(decoder.expire_escape(now + ESCAPE_TIMEOUT), None);
        assert_eq!(
            decoder.expire_escape(later + ESCAPE_TIMEOUT),
            Some(key(TuiKey::Escape))
        );
    }

    #[test]
    fn ready_continuation_wins_over_expiry_but_idle_expiry_separates_keys() {
        let now = Instant::now();
        let deadline = now + ESCAPE_TIMEOUT;
        let mut decoder = InputDecoder::default();
        assert_eq!(decoder.feed_at(b"\x1b", now), Vec::new());
        assert_eq!(decoder.feed_at(b"[A", deadline), vec![key(TuiKey::Up)]);
        assert_eq!(decoder.expire_escape(deadline), None);

        assert_eq!(decoder.feed_at(b"\x1b", deadline), Vec::new());
        assert_eq!(
            decoder.expire_escape(deadline + ESCAPE_TIMEOUT),
            Some(key(TuiKey::Escape))
        );
        assert_eq!(
            decoder.feed_at(b"x", deadline + ESCAPE_TIMEOUT),
            vec![key(TuiKey::Char('x'))]
        );
    }

    #[test]
    fn untimed_adapter_can_preserve_immediate_escape() {
        let mut decoder = InputDecoder::default();
        assert_eq!(decoder.feed(b"\x1b"), Vec::new());
        assert_eq!(decoder.finish_escape(), Some(key(TuiKey::Escape)));
        assert_eq!(decoder.finish_escape(), None);
        assert_eq!(decoder.feed(b"\x1b["), Vec::new());
        assert_eq!(decoder.finish_escape(), None);
        assert_eq!(decoder.feed(b"A"), vec![key(TuiKey::Up)]);
    }

    #[test]
    fn alt_chords_type_nothing() {
        assert_eq!(decode_all(b"\x1bxy"), vec![key(TuiKey::Char('y'))]);
        assert_eq!(
            decode_all(b"\x1bOxy"),
            vec![key(TuiKey::Char('x')), key(TuiKey::Char('y'))]
        );
        assert_eq!(
            decode_all("\x1bé".as_bytes()),
            vec![key(TuiKey::Escape), key(TuiKey::Char('é'))]
        );
        // Alt+[ followed by a real sequence keeps the sequence.
        assert_eq!(decode_all(b"\x1b[\x1b[A"), vec![key(TuiKey::Up)]);
    }

    #[test]
    fn application_mode_arrows_are_keys() {
        assert_eq!(
            decode_all(b"\x1bOA\x1bOB\x1bOC\x1bOD\x1bOH\x1bOF"),
            vec![
                key(TuiKey::Up),
                key(TuiKey::Down),
                key(TuiKey::Right),
                key(TuiKey::Left),
                key(TuiKey::Home),
                key(TuiKey::End),
            ]
        );
    }

    #[test]
    fn an_unterminated_paste_keeps_bounded_memory() {
        let mut decoder = InputDecoder::default();
        assert_eq!(decoder.feed(PASTE_START).len(), 0);
        let chunk = vec![b'x'; 1 << 20];
        for _ in 0..70 {
            assert_eq!(decoder.feed(&chunk).len(), 0);
        }
        assert_eq!(decoder.paste.as_ref().map(Vec::len), Some(MAX_PASTE_BYTES));
        let events = decoder.feed(PASTE_END);
        assert!(matches!(&events[..], [TuiEvent::Paste(text)] if text.len() == MAX_PASTE_BYTES));
    }

    #[test]
    fn bracketed_paste_is_one_event_even_across_reads() {
        let mut decoder = InputDecoder::default();
        assert_eq!(decoder.feed(b"\x1b[200~line one\r\nline \x0f").len(), 0);
        assert_eq!(decoder.feed(b"two\x1b[20").len(), 0);
        assert_eq!(
            decoder.feed(b"1~x"),
            vec![
                TuiEvent::Paste("line one\r\nline \u{f}two".to_owned()),
                key(TuiKey::Char('x')),
            ]
        );
    }

    #[test]
    fn enter_and_ctrl_j_are_distinct_and_unbound_controls_are_dropped() {
        assert_eq!(
            decode_all(b"\r\n\x00\x1c\x04\x7f\x08\t"),
            vec![
                key(TuiKey::Enter),
                key(TuiKey::Ctrl('j')),
                key(TuiKey::Ctrl('d')),
                key(TuiKey::Backspace),
                key(TuiKey::Backspace),
                key(TuiKey::Tab),
            ]
        );
    }

    #[test]
    fn invalid_bytes_and_typed_c1_controls_insert_nothing() {
        assert_eq!(
            decode_all(b"a\x80\xffb\xc2\x85c"),
            vec![
                key(TuiKey::Char('a')),
                key(TuiKey::Char('b')),
                key(TuiKey::Char('c')),
            ]
        );
        // A lead byte followed by a non-continuation byte is dropped at once.
        assert_eq!(decode_all(b"\xe4a"), vec![key(TuiKey::Char('a'))]);
    }

    #[test]
    fn overlong_unterminated_sequences_are_dropped() {
        let mut decoder = InputDecoder::default();
        let mut noise = b"\x1b[".to_vec();
        noise.extend(std::iter::repeat_n(b'1', MAX_SEQUENCE_BYTES));
        assert_eq!(decoder.feed(&noise).len(), 0);
        assert_eq!(decoder.feed(b"z"), vec![key(TuiKey::Char('z'))]);
    }

    #[test]
    fn interrupted_csi_sequence_drops_parameter_bytes() {
        assert_eq!(decode_all(b"\x1b[1;5\x1b[A"), vec![key(TuiKey::Up)]);
        assert_eq!(decode_all(b"\x1b[\x1b[A"), vec![key(TuiKey::Up)]);
    }

    #[test]
    fn osc_dcs_apc_pm_replies_do_not_leak_into_document_and_bare_alt_times_out() {
        // BEL-terminated OSC 11 reply leaves following text intact.
        assert_eq!(
            decode_all(b"\x1b]11;rgb:1e1e/1e1e/2e2e\x07a"),
            vec![key(TuiKey::Char('a'))]
        );
        // ST-terminated OSC, DCS, APC, PM replies split across reads leak nothing.
        let mut decoder = InputDecoder::default();
        assert_eq!(decoder.feed(b"\x1b]11;rgb:1e1e/1e1e\x1b"), Vec::new());
        assert_eq!(decoder.feed(b"\\b"), vec![key(TuiKey::Char('b'))]);
        assert_eq!(
            decode_all(b"\x1bP>|kitty(0.35)\x1b\\\x1b_Gi=1;OK\x1b\\\x1b^pm\x1b\\c"),
            vec![key(TuiKey::Char('c'))]
        );
        // Interrupted OSC hands control cleanly to the next escape sequence.
        assert_eq!(decode_all(b"\x1b]11;partial\x1b[A"), vec![key(TuiKey::Up)]);
        // Bare Alt+] times out silently without swallowing the next typed key.
        let now = Instant::now();
        let mut alt_decoder = InputDecoder::default();
        assert_eq!(alt_decoder.feed_at(b"\x1b]", now), Vec::new());
        assert_eq!(alt_decoder.escape_delay(now), Some(ESCAPE_TIMEOUT));
        assert_eq!(alt_decoder.expire_escape(now + ESCAPE_TIMEOUT), None);
        assert_eq!(
            alt_decoder.feed_at(b"z", now + ESCAPE_TIMEOUT),
            vec![key(TuiKey::Char('z'))]
        );
    }

    #[test]
    fn sgr_mouse_wheel_only_triggers_on_press_final_byte_m() {
        assert_eq!(
            decode_all(b"\x1b[<64;3;4M\x1b[<64;3;4m\x1b[<65;3;4M\x1b[<65;3;4m\x1b[<64;1;1A"),
            vec![
                TuiEvent::Mouse(TuiMouseEvent::ScrollUp { col: 3, row: 4 }),
                TuiEvent::Mouse(TuiMouseEvent::ScrollDown { col: 3, row: 4 }),
            ]
        );
    }

    proptest::proptest! {
        #[test]
        fn chunking_never_changes_the_decoded_events(
            text in "[a-zé世😀\\x1b\\[0-9;<~MAPr\\n]{0,40}",
            cuts in proptest::collection::vec(0_usize..64, 0..6),
        ) {
            let bytes = text.as_bytes();
            let whole = InputDecoder::default().feed(bytes);
            let mut decoder = InputDecoder::default();
            let mut pieces = Vec::new();
            let mut start = 0;
            let mut boundaries: Vec<usize> =
                cuts.iter().map(|cut| cut % (bytes.len() + 1)).collect();
            boundaries.sort_unstable();
            for boundary in boundaries {
                pieces.extend(decoder.feed(&bytes[start..boundary]));
                start = boundary;
            }
            pieces.extend(decoder.feed(&bytes[start..]));
            proptest::prop_assert_eq!(pieces, whole);
        }

        #[test]
        fn decoding_never_panics(bytes in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..200)) {
            let mut decoder = InputDecoder::default();
            let _ = decoder.feed(&bytes[..bytes.len() / 2]);
            let _ = decoder.feed(&bytes[bytes.len() / 2..]);
        }
    }
}
