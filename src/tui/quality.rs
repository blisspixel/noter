//! Modal, revision-bound Markdown review. All mutations use the normal edit path.

use super::paint::{Paint, Role, push_bar};
use super::{TuiEvent, TuiKey, TuiSession, save_warnings};
use crate::app::{escaped_diff_line, format_quality_error};
use noter::core::edit::Selection;
use noter::core::markdown_quality::{
    CancellationFlag, FormatOutcome, FormatProposal, MAX_QUALITY_SOURCE_BYTES, MarkdownProfile,
    QualityAnalysis, QualityError, RuleSet, analyze_quality, build_diagnostic_fix_transaction,
    format_markdown_document,
};

enum Content {
    Findings(QualityAnalysis),
    Format(Box<FormatProposal>),
}

pub(super) struct Review {
    content: Content,
    position: usize,
    lines: Vec<String>,
    width: usize,
    drawn: bool,
    final_newline: bool,
}

pub(super) fn open(session: &mut TuiSession, format: bool, cols: u16) {
    let size = session.document.rope().len_bytes();
    if size > MAX_QUALITY_SOURCE_BYTES {
        session.set_status(format_quality_error(&QualityError::SourceTooLarge {
            actual_bytes: size,
            max_bytes: MAX_QUALITY_SOURCE_BYTES,
        }));
        return;
    }
    let serial = session.document_serial;
    let revision = session.document.revision();
    let source = session.text();
    let profile = MarkdownProfile::PortableGfm;
    let rules = RuleSet::all();
    let cancel = CancellationFlag::new();
    let content = if format {
        match format_markdown_document(
            serial,
            revision,
            &source,
            profile,
            rules,
            Selection::caret(session.caret_byte),
            &cancel,
        ) {
            Ok(FormatOutcome::Proposed(proposal)) => Content::Format(proposal),
            Ok(FormatOutcome::Unchanged) => {
                return session.set_status("Markdown is already formatted");
            }
            Err(error) => return session.set_status(format_quality_error(&error)),
        }
    } else {
        match analyze_quality(serial, revision, &source, profile, rules, &cancel) {
            Ok(report) if report.diagnostics().is_empty() => {
                return session.set_status("No Markdown diagnostics");
            }
            Ok(report) => Content::Findings(report),
            Err(error) => return session.set_status(format_quality_error(&error)),
        }
    };
    let final_newline = matches!(&content, Content::Format(proposal)
        if !source.ends_with(['\r', '\n']) && proposal.formatted_source().ends_with(['\r', '\n']));
    let mut review = Review {
        content,
        position: 0,
        lines: Vec::new(),
        width: 0,
        drawn: false,
        final_newline,
    };
    review.resize(cols);
    session.review = Some(review);
}

impl Review {
    pub(super) fn resize(&mut self, cols: u16) {
        let width = usize::from(cols).max(super::MIN_COLUMNS);
        if self.width == width {
            return;
        }
        self.width = width;
        self.drawn = false;
        self.lines.clear();
        match &self.content {
            Content::Findings(report) => {
                for diagnostic in report.diagnostics() {
                    self.lines.push(format!(
                        "{} L{} {}",
                        diagnostic.code(),
                        diagnostic.line(),
                        diagnostic.message()
                    ));
                }
            }
            Content::Format(proposal) => {
                self.position = 0;
                for hunk in proposal.diff().hunks() {
                    for (sign, text) in [('-', &hunk.before), ('+', &hunk.after)] {
                        if let Some(line) = text {
                            save_warnings::append_diagnostic(
                                &mut self.lines,
                                &format!(
                                    "{sign} L{} {}",
                                    hunk.original_line,
                                    escaped_diff_line(line)
                                ),
                                width,
                            );
                        }
                    }
                }
                if self.lines.is_empty() && !self.final_newline {
                    self.lines.push(" Change line endings".to_owned());
                }
                if self.final_newline {
                    self.lines.push(" Add final newline".to_owned());
                }
            }
        }
    }

    pub(super) fn mark_drawn(&mut self, cols: u16, rows: u16) {
        self.drawn =
            usize::from(cols) >= super::MIN_COLUMNS && usize::from(rows) > super::CHROME_ROWS;
    }

    // Reserve the same rows for the selected action when painting and paging.
    fn page_layout(&self, columns: usize, rows: usize) -> (usize, Vec<String>) {
        let mut details = Vec::new();
        if let Content::Findings(report) = &self.content {
            let current = &report.diagnostics()[self.position];
            let action = current
                .fix()
                .map_or("No automatic fix", |fix| fix.description());
            save_warnings::append_diagnostic(&mut details, action, columns);
            details.truncate(rows.saturating_sub(3));
        }
        let height = rows.saturating_sub(2 + details.len()).max(1);
        (height, details)
    }

    pub(super) fn render(&self, columns: usize, rows: usize, paint: Paint) -> String {
        let mut out = String::from("\x1b[?25l\x1b[H");
        let (height, details) = self.page_layout(columns, rows);
        let start = match self.content {
            Content::Findings(_) => self.position.saturating_sub(height / 2),
            Content::Format(_) => self.position,
        }
        .min(self.lines.len().saturating_sub(height));
        let (title, hint) = match &self.content {
            Content::Findings(report) => {
                let suffix = if report.is_truncated() {
                    " (truncated)"
                } else {
                    ""
                };
                let hint = if report.diagnostics()[self.position].fix().is_some() {
                    " Enter jump | f fix | Esc close | Up/Down select"
                } else {
                    " Enter jump | Esc close | Up/Down select"
                };
                (
                    format!(
                        " Diagnostics {} / {}{suffix}",
                        self.position + 1,
                        self.lines.len()
                    ),
                    hint,
                )
            }
            Content::Format(_) => (
                format!(" Format Markdown  {} / {}", start + 1, self.lines.len()),
                " a apply | Esc cancel | Up/Down scroll | PgUp/PgDn",
            ),
        };
        push_bar(&mut out, &title, columns, paint, Role::BarStrong);
        for row in start..start + height {
            out.push_str("\r\n");
            let text = self.lines.get(row).map_or("", String::as_str);
            if matches!(self.content, Content::Findings(_)) {
                let (marker, role) = if row == self.position {
                    ("> ", Role::Match)
                } else {
                    ("  ", Role::Text)
                };
                push_bar(&mut out, &format!("{marker}{text}"), columns, paint, role);
            } else {
                let role = if text.starts_with(" +") {
                    Role::Success
                } else if text.starts_with(" -") {
                    Role::Warning
                } else {
                    Role::Text
                };
                push_bar(&mut out, text, columns, paint, role);
            }
        }
        for line in details {
            out.push_str("\r\n");
            push_bar(&mut out, &line, columns, paint, Role::Accent);
        }
        out.push_str("\r\n");
        push_bar(&mut out, hint, columns, paint, Role::BarMuted);
        out
    }

    pub(super) fn handle(
        mut self,
        session: &mut TuiSession,
        event: &TuiEvent,
        cols: u16,
        rows: u16,
    ) {
        if *event == TuiEvent::Key(TuiKey::Escape) {
            return;
        }
        let serial = session.document_serial;
        let revision = session.document.revision();
        let current = match &self.content {
            Content::Findings(report) => report.is_current_for(serial, revision),
            Content::Format(proposal) => proposal.is_current_for(serial, revision),
        };
        if !current {
            session.set_status("Document changed. Reopen Markdown review.");
            return;
        }
        let (page, _) = self.page_layout(usize::from(cols), usize::from(rows));
        let last = match self.content {
            Content::Findings(_) => self.lines.len() - 1,
            Content::Format(_) => self.lines.len().saturating_sub(page),
        };
        self.position = self.position.min(last);
        let visible = self.drawn
            && usize::from(cols) >= super::MIN_COLUMNS
            && usize::from(rows) > super::CHROME_ROWS;
        let prior = self.position;
        match event {
            TuiEvent::Key(TuiKey::Up) => self.position = self.position.saturating_sub(1),
            TuiEvent::Key(TuiKey::Down) => self.position = (self.position + 1).min(last),
            TuiEvent::Key(TuiKey::PageUp) => self.position = self.position.saturating_sub(page),
            TuiEvent::Key(TuiKey::PageDown) => self.position = (self.position + page).min(last),
            TuiEvent::Key(TuiKey::Home) => self.position = 0,
            TuiEvent::Key(TuiKey::End) => self.position = last,
            TuiEvent::Key(TuiKey::Enter) => {
                if let Content::Findings(report) = &self.content {
                    session.jump_to_line(report.diagnostics()[self.position].line());
                    session.follow_caret = true;
                    return;
                }
            }
            TuiEvent::Key(TuiKey::Char('f')) if visible => {
                if let Content::Findings(report) = &self.content {
                    let diagnostic = &report.diagnostics()[self.position];
                    if diagnostic.fix().is_some() {
                        match build_diagnostic_fix_transaction(
                            revision,
                            &session.text(),
                            diagnostic,
                            Selection::caret(session.caret_byte),
                        ) {
                            Ok(tx) => {
                                if session.commit_edit(&tx) && session.history.can_undo() {
                                    session.set_status(format!(
                                        "Fixed {} on line {}",
                                        diagnostic.code(),
                                        diagnostic.line()
                                    ));
                                }
                            }
                            Err(error) => session.set_status(format_quality_error(&error)),
                        }
                        return;
                    }
                }
            }
            TuiEvent::Key(TuiKey::Char('a')) if visible => {
                if let Content::Format(proposal) = &self.content {
                    if session.commit_edit(proposal.transaction()) && session.history.can_undo() {
                        session.set_status("Formatted Markdown. Ctrl+Z to undo.");
                    }
                    return;
                }
            }
            _ => {}
        }
        self.drawn &= self.position == prior;
        session.review = Some(self);
    }
}
