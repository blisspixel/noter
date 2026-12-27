use super::{
    ASYNC_QUALITY_THRESHOLD_BYTES, CancellationFlag, DiagnosticRowAction, Document, DocumentView,
    EditTransaction, FormatDialogState, FormatOutcome, InFlightDiagnostics,
    MAX_QUALITY_SOURCE_BYTES, MarkdownProfile, NoterApp, QualityError, QualityRule, RuleSet,
    Selection, analyze_quality, build_diagnostic_fix_transaction, dialog_remains_open, egui,
    format_markdown_document, format_quality_error, markdown_limit_message,
    markdown_projection_limit, show_format_diff_preview, show_markdown_diagnostics_list, theme,
};

impl NoterApp {
    pub(super) fn apply_quality_transaction(&mut self, transaction: &EditTransaction) {
        self.text_ime_composition = None;
        let revision_before = self.document.revision();
        self.record_editor_change_with(transaction, Document::apply_transaction);
        if self.document.revision() == revision_before {
            return;
        }
        self.text = self.document.rope().to_string();
        self.markdown_editor.reset();
        self.text_projection_cache = None;
        self.pending_selection_restore = Some(self.selection);
        self.preserve_focus_on_selection_restore = false;
        if self.view == DocumentView::Markdown
            && let Some(limit) = markdown_projection_limit(&self.text)
        {
            self.view = DocumentView::Text;
            self.error_msg = Some(markdown_limit_message(self.text.len(), limit));
        }
    }

    pub(super) fn open_format_markdown_preview(&mut self) {
        let actual_bytes = self.document.rope().len_bytes();
        if actual_bytes > MAX_QUALITY_SOURCE_BYTES {
            self.markdown_quality_ui.format_dialog =
                FormatDialogState::Failed(format_quality_error(&QualityError::SourceTooLarge {
                    actual_bytes,
                    max_bytes: MAX_QUALITY_SOURCE_BYTES,
                }));
            return;
        }
        let cancel = CancellationFlag::new();
        let source = self.document.rope().to_string();
        let outcome = format_markdown_document(
            self.document_editor_serial,
            self.document.revision(),
            &source,
            MarkdownProfile::PortableGfm,
            self.markdown_quality_ui.rules,
            self.selection,
            &cancel,
        );
        self.markdown_quality_ui.format_dialog = match outcome {
            Ok(FormatOutcome::Unchanged) => FormatDialogState::Unchanged,
            Ok(FormatOutcome::Proposed(proposal)) => FormatDialogState::Proposed(proposal),
            Err(error) => FormatDialogState::Failed(format_quality_error(&error)),
        };
    }

    pub(super) fn poll_markdown_diagnostics_worker(&mut self) {
        let current_serial = self.document_editor_serial;
        let current_rev = self.document.revision();
        let active_rules = self.markdown_quality_ui.rules;
        let Some(job) = self.markdown_quality_ui.in_flight.as_ref() else {
            return;
        };
        if job.document_serial != current_serial
            || job.revision != current_rev
            || job.rules != active_rules
        {
            job.cancel.cancel();
            self.markdown_quality_ui.in_flight = None;
            return;
        }
        match job.receiver.try_recv() {
            Ok(result) => {
                let is_current = match &result {
                    Ok(analysis) => analysis.is_current_for(current_serial, current_rev),
                    Err(QualityError::Cancelled) => false,
                    Err(_) => true,
                };
                self.markdown_quality_ui.in_flight = None;
                if is_current {
                    self.markdown_quality_ui.diagnostics_cache =
                        Some((current_serial, current_rev, active_rules, result));
                }
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.markdown_quality_ui.in_flight = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }

    pub(super) fn refresh_markdown_diagnostics(&mut self, ctx: &egui::Context) {
        self.poll_markdown_diagnostics_worker();
        self.markdown_quality_ui.pending_status_refresh = None;
        let current_serial = self.document_editor_serial;
        let current_rev = self.document.revision();
        let active_rules = self.markdown_quality_ui.rules;
        if let Some((cached_serial, cached_rev, cached_rules, cached_result)) =
            &self.markdown_quality_ui.diagnostics_cache
            && *cached_serial == current_serial
            && *cached_rev == current_rev
            && *cached_rules == active_rules
            && !matches!(cached_result, Err(QualityError::Cancelled))
        {
            return;
        }
        let actual_bytes = self.document.rope().len_bytes();
        if actual_bytes > MAX_QUALITY_SOURCE_BYTES {
            self.markdown_quality_ui.diagnostics_cache = Some((
                current_serial,
                current_rev,
                active_rules,
                Err(QualityError::SourceTooLarge {
                    actual_bytes,
                    max_bytes: MAX_QUALITY_SOURCE_BYTES,
                }),
            ));
            return;
        }
        if self.markdown_quality_ui.in_flight.is_some() {
            return;
        }
        let source = self.document.rope().to_string();
        if source.len() <= ASYNC_QUALITY_THRESHOLD_BYTES {
            let cancel = CancellationFlag::new();
            let result = analyze_quality(
                current_serial,
                current_rev,
                &source,
                MarkdownProfile::PortableGfm,
                active_rules,
                &cancel,
            );
            self.markdown_quality_ui.diagnostics_cache =
                Some((current_serial, current_rev, active_rules, result));
            return;
        }
        let cancel = CancellationFlag::new();
        let worker_cancel = cancel.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        let context = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("noter-markdown-quality".to_owned())
            .spawn(move || {
                let result = analyze_quality(
                    current_serial,
                    current_rev,
                    &source,
                    MarkdownProfile::PortableGfm,
                    active_rules,
                    &worker_cancel,
                );
                let _ = sender.send(result);
                context.request_repaint();
            });
        if spawned.is_ok() {
            self.markdown_quality_ui.in_flight = Some(InFlightDiagnostics {
                document_serial: current_serial,
                revision: current_rev,
                rules: active_rules,
                cancel,
                receiver,
            });
        }
    }

    pub(super) fn show_format_markdown_dialog(&mut self, ctx: &egui::Context) {
        if matches!(
            self.markdown_quality_ui.format_dialog,
            FormatDialogState::Closed
        ) {
            return;
        }
        let mut open = true;
        let mut close =
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let mut apply_proposal = false;
        let mut refresh_preview = false;
        let current_serial = self.document_editor_serial;
        let current_rev = self.document.revision();
        let added_color = theme::save_receipt_color_for_palette(&self.active_palette(ctx.theme()));

        egui::Window::new("Format Markdown")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(520.0)
            .show(ctx, |ui| match &self.markdown_quality_ui.format_dialog {
                FormatDialogState::Closed => {}
                FormatDialogState::Unchanged => {
                    ui.label("Document already satisfies the active Markdown formatting rules.");
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                }
                FormatDialogState::Failed(message) => {
                    ui.colored_label(ui.visuals().error_fg_color, message);
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                }
                FormatDialogState::Proposed(proposal) => {
                    let is_current = proposal.is_current_for(current_serial, current_rev);
                    let changed_count = proposal.diff().changed_count();
                    let line_word = if changed_count == 1 { "line" } else { "lines" };
                    ui.label(format!(
                        "Profile: {} ({changed_count} changed {line_word}, semantic equivalence verified)",
                        proposal.profile().name(),
                    ));
                    if !is_current {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            "Document changed since preview was generated. Refresh preview before applying.",
                        );
                    }
                    ui.separator();
                    show_format_diff_preview(ui, proposal, added_color);
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(is_current, egui::Button::new("Apply format"))
                            .clicked()
                        {
                            apply_proposal = true;
                        }
                        if !is_current && ui.button("Refresh preview").clicked() {
                            refresh_preview = true;
                        }
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                    });
                }
            });

        if refresh_preview {
            self.open_format_markdown_preview();
            return;
        }
        if apply_proposal {
            if let FormatDialogState::Proposed(proposal) =
                std::mem::take(&mut self.markdown_quality_ui.format_dialog)
                && proposal.is_current_for(self.document_editor_serial, self.document.revision())
            {
                self.apply_quality_transaction(proposal.transaction());
            }
            close = true;
        }
        if !dialog_remains_open(open, close) {
            self.markdown_quality_ui.format_dialog = FormatDialogState::Closed;
            self.pending_selection_restore = Some(self.selection);
            self.preserve_focus_on_selection_restore = false;
        }
    }

    pub(super) fn show_markdown_diagnostics_dialog(&mut self, ctx: &egui::Context) {
        if !self.markdown_quality_ui.diagnostics_open {
            return;
        }
        self.refresh_markdown_diagnostics(ctx);
        let mut open = true;
        let mut close =
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let mut open_format = false;
        let mut next_rules = self.markdown_quality_ui.rules;
        let mut row_action: Option<DiagnosticRowAction> = None;
        let analyzing = self.markdown_quality_ui.in_flight.is_some();

        egui::Window::new("Markdown Diagnostics")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(580.0)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .selectable_label(next_rules == RuleSet::all(), "All rules")
                        .clicked()
                    {
                        next_rules = RuleSet::all();
                    }
                    if ui
                        .selectable_label(
                            next_rules == RuleSet::portable_syntax_only(),
                            "Syntax only",
                        )
                        .clicked()
                    {
                        next_rules = RuleSet::portable_syntax_only();
                    }
                    for rule in QualityRule::ALL {
                        let enabled = next_rules.contains(rule);
                        if ui
                            .selectable_label(enabled, rule.code())
                            .on_hover_text(rule.description())
                            .clicked()
                        {
                            next_rules = next_rules.with(rule, !enabled);
                        }
                    }
                });
                ui.separator();

                if analyzing {
                    ui.label("Analyzing Markdown in background...");
                } else {
                    match self
                        .markdown_quality_ui
                        .diagnostics_cache
                        .as_ref()
                        .map(|(_, _, _, res)| res)
                    {
                        None => {
                            ui.label("No analysis available.");
                        }
                        Some(Err(error)) => {
                            ui.colored_label(
                                ui.visuals().error_fg_color,
                                format_quality_error(error),
                            );
                        }
                        Some(Ok(analysis)) => {
                            row_action = show_markdown_diagnostics_list(ui, analysis);
                        }
                    }
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Format Markdown...").clicked() {
                        open_format = true;
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });

        if next_rules != self.markdown_quality_ui.rules {
            self.markdown_quality_ui.rules = next_rules;
            self.markdown_quality_ui.diagnostics_cache = None;
            self.refresh_markdown_diagnostics(ctx);
        }
        if open_format {
            self.open_format_markdown_preview();
        }
        if let Some(action) = row_action {
            self.handle_diagnostic_row_action(action);
        }
        if !dialog_remains_open(open, close) {
            self.markdown_quality_ui.diagnostics_open = false;
            self.markdown_quality_ui.cancel_in_flight();
            self.pending_selection_restore = Some(self.selection);
            self.preserve_focus_on_selection_restore = false;
        }
    }

    fn handle_diagnostic_row_action(&mut self, action: DiagnosticRowAction) {
        match action {
            DiagnosticRowAction::JumpTo(range) => {
                self.jump_to_diagnostic_range(range);
            }
            DiagnosticRowAction::ApplyFix(diag) => {
                let source = self.document.rope().to_string();
                match build_diagnostic_fix_transaction(
                    self.document.revision(),
                    &source,
                    &diag,
                    self.selection,
                ) {
                    Ok(tx) => {
                        self.apply_quality_transaction(&tx);
                        self.markdown_quality_ui.diagnostics_cache = None;
                    }
                    Err(error) => {
                        self.error_msg = Some(format_quality_error(&error));
                    }
                }
            }
        }
    }

    pub(super) fn jump_to_diagnostic_range(&mut self, range: std::ops::Range<usize>) {
        if range.start > range.end
            || range.end > self.text.len()
            || !self.text.is_char_boundary(range.start)
            || !self.text.is_char_boundary(range.end)
        {
            return;
        }
        let target = Selection::new(range.start, range.end);
        self.selection = target;
        self.pending_selection_restore = Some(target);
        self.preserve_focus_on_selection_restore = false;
    }
}
