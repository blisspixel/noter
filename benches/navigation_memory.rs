//! Subprocess fixture for the bounded-memory backward-word regression.

use std::io::{self, BufRead, Write};

use noter::core::navigation::{MoveDirection, MoveUnit, move_caret};

fn main() {
    let hold = std::env::args().any(|argument| argument == "--hold");
    let prefix_bytes = if hold { 16 * 1024 * 1024 } else { 1024 };
    let mut source = "a".repeat(prefix_bytes);
    source.push_str("  界\u{202E}!");

    let punct_start = source.len() - '!'.len_utf8();
    let wide_start = source.len() - "界\u{202E}!".len();
    assert_eq!(
        move_caret(
            &source,
            source.len(),
            MoveDirection::Backward,
            MoveUnit::Word
        ),
        punct_start
    );
    assert_eq!(
        move_caret(
            &source,
            punct_start,
            MoveDirection::Backward,
            MoveUnit::Word
        ),
        wide_start
    );
    assert_eq!(
        move_caret(&source, wide_start, MoveDirection::Backward, MoveUnit::Word),
        0
    );

    if hold {
        println!("ready");
        io::stdout().flush().expect("fixture output should flush");
        let mut response = String::new();
        io::stdin()
            .lock()
            .read_line(&mut response)
            .expect("fixture hold should be released");
    }
}
