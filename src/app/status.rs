use super::{
    ASYNC_QUALITY_THRESHOLD_BYTES, CancellationFlag, DocumentView, Instant,
    MARKDOWN_STATUS_IDLE_DELAY, MAX_QUALITY_SOURCE_BYTES, MarkdownIssueCache, MarkdownProfile,
    NoterApp, PersistenceText, QualityError, RetainedSiblingPrompt, Revision, RuleSet, Selection,
    StatusCache, StatusSnapshot, analyze_quality, caret_line_column, egui,
    persistence_status_label, selected_character_count, theme,
};

impl NoterApp {
    fn markdown_issue_count(&mut self) -> Option<usize> {
        let serial = self.document_editor_serial;
        let revision = self.document.revision();
        let rules = self.markdown_quality_ui.rules;
        if let Some((cached_serial, cached_revision, cached_rules, cached_result)) =
            &self.markdown_quality_ui.diagnostics_cache
            && *cached_serial == serial
            && *cached_revision == revision
            && *cached_rules == rules
            && !matches!(cached_result, Err(QualityError::Cancelled))
        {
            let issue_count = cached_result
                .as_ref()
                .ok()
                .map(|analysis| analysis.diagnostics().len());
            self.markdown_issue_cache = Some(MarkdownIssueCache {
                document_serial: serial,
                revision,
                rules,
                issue_count,
            });
            return issue_count;
        }

        self.markdown_issue_count_with(|source| {
            if source.len() > MAX_QUALITY_SOURCE_BYTES {
                return None;
            }
            let cancel = CancellationFlag::new();
            analyze_quality(
                serial,
                revision,
                source,
                MarkdownProfile::PortableGfm,
                rules,
                &cancel,
            )
            .ok()
            .map(|analysis| analysis.diagnostics().len())
        })
    }

    pub(super) fn markdown_issue_count_with(
        &mut self,
        analyze: impl FnOnce(&str) -> Option<usize>,
    ) -> Option<usize> {
        let revision = self.document.revision();
        let rules = self.markdown_quality_ui.rules;
        if let Some(cache) = self.markdown_issue_cache
            && cache.document_serial == self.document_editor_serial
            && cache.revision == revision
            && cache.rules == rules
        {
            return cache.issue_count;
        }

        let issue_count = analyze(&self.text);
        self.markdown_issue_cache = Some(MarkdownIssueCache {
            document_serial: self.document_editor_serial,
            revision,
            rules,
            issue_count,
        });
        issue_count
    }

    fn observe_status_word_count(&mut self, ctx: &egui::Context, now: Instant) -> Option<String> {
        let word_count = self.word_count.observe(
            self.document_editor_serial,
            self.document.revision(),
            self.document.rope(),
            self.selection,
            now,
        );
        if let Some(delay) = word_count.retry_after {
            ctx.request_repaint_after(delay);
        }
        word_count.label
    }

    fn show_persistence_cell(&mut self, ui: &mut egui::Ui, persistence: PersistenceText) {
        match persistence {
            PersistenceText::Steady(label) => {
                ui.label(label);
            }
            PersistenceText::Receipt { text, remaining } => {
                if let Some(fonts) = &mut self.font_fallback {
                    fonts.observe(&text);
                }
                ui.ctx().request_repaint_after(remaining);
                let palette = self.active_palette(ui.ctx().theme());
                ui.colored_label(theme::save_receipt_color_for_palette(&palette), text);
            }
        }
    }

    fn show_status_markdown_checks(&mut self, ui: &mut egui::Ui, label: Option<String>) {
        let Some(label) = label else {
            return;
        };
        if ui
            .add(egui::Button::new(label).frame(false))
            .on_hover_text("Open Markdown Diagnostics")
            .clicked()
        {
            self.markdown_quality_ui.diagnostics_open = !self.markdown_quality_ui.diagnostics_open;
            if self.markdown_quality_ui.diagnostics_open {
                self.refresh_markdown_diagnostics(ui.ctx());
            }
        }
        ui.separator();
    }

    fn cached_markdown_status_check_label(
        &self,
        serial: u64,
        revision: Revision,
        rules: RuleSet,
    ) -> Option<String> {
        let (cached_serial, cached_rev, cached_rules, cached_result) =
            self.markdown_quality_ui.diagnostics_cache.as_ref()?;
        if *cached_serial != serial
            || *cached_rev != revision
            || *cached_rules != rules
            || matches!(cached_result, Err(QualityError::Cancelled))
        {
            return None;
        }
        Some(match cached_result {
            Ok(analysis) => Self::format_markdown_status_label(Some(analysis.diagnostics().len())),
            Err(QualityError::SourceTooLarge { .. }) => "Markdown checks: >1 MiB".to_owned(),
            Err(_) => "Markdown checks: limit".to_owned(),
        })
    }

    fn format_markdown_status_label(issue_count: Option<usize>) -> String {
        match issue_count {
            Some(0) => "Markdown checks: clean".to_owned(),
            Some(issue_count) => format!("Markdown checks: {issue_count}"),
            None => "Markdown checks: limit".to_owned(),
        }
    }

    pub(super) fn markdown_status_check_label_at(
        &mut self,
        ctx: &egui::Context,
        now: Instant,
    ) -> String {
        self.poll_markdown_diagnostics_worker();
        if self.text.len() > MAX_QUALITY_SOURCE_BYTES {
            self.markdown_quality_ui.pending_status_refresh = None;
            return "Markdown checks: >1 MiB".to_owned();
        }
        let serial = self.document_editor_serial;
        let revision = self.document.revision();
        let rules = self.markdown_quality_ui.rules;
        if let Some(label) = self.cached_markdown_status_check_label(serial, revision, rules) {
            self.markdown_quality_ui.pending_status_refresh = None;
            return label;
        }
        if self.text.len() > ASYNC_QUALITY_THRESHOLD_BYTES {
            if self.markdown_quality_ui.in_flight.is_some() {
                return "Markdown checks: ...".to_owned();
            }
            if let Some((pending_serial, pending_rev, pending_rules, since)) =
                self.markdown_quality_ui.pending_status_refresh
                && pending_serial == serial
                && pending_rev == revision
                && pending_rules == rules
            {
                let elapsed = now.saturating_duration_since(since);
                if elapsed >= MARKDOWN_STATUS_IDLE_DELAY {
                    self.markdown_quality_ui.pending_status_refresh = None;
                    self.refresh_markdown_diagnostics(ctx);
                } else {
                    ctx.request_repaint_after(MARKDOWN_STATUS_IDLE_DELAY.saturating_sub(elapsed));
                }
            } else {
                self.markdown_quality_ui.pending_status_refresh =
                    Some((serial, revision, rules, now));
                ctx.request_repaint_after(MARKDOWN_STATUS_IDLE_DELAY);
            }
            return self
                .cached_markdown_status_check_label(serial, revision, rules)
                .unwrap_or_else(|| "Markdown checks: ...".to_owned());
        }
        Self::format_markdown_status_label(self.markdown_issue_count())
    }

    pub(super) fn show_status(&mut self, ui: &mut egui::Ui) {
        let now = Instant::now();
        let available_width = ui.available_width();
        let show_extended = available_width >= 680.0;
        let show_markdown_checks = available_width >= 900.0;
        let markdown_checks_label = (self.view == DocumentView::Markdown && show_markdown_checks)
            .then(|| self.markdown_status_check_label_at(ui.ctx(), now));
        let StatusSnapshot {
            line,
            column,
            selected_characters,
        } = self.status_snapshot();
        let word_count_label = self.observe_status_word_count(ui.ctx(), now);
        let persistence = self.persistence_text(now);
        egui::Frame::NONE
            .fill(ui.visuals().panel_fill)
            .stroke(egui::Stroke::new(1.0, ui.visuals().window_stroke.color))
            .inner_margin(egui::Margin::symmetric(8, 2))
            .show(ui, |ui| {
                ui.style_mut().override_text_style = Some(egui::TextStyle::Small);
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let document_label = self.document.path().map_or_else(
                        || "Untitled".to_owned(),
                        |path| {
                            path.file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned()
                        },
                    );
                    if let Some(fonts) = &mut self.font_fallback {
                        fonts.observe(&document_label);
                    }
                    let document_response = ui.label(document_label);
                    if let Some(path) = self.document.path() {
                        document_response.on_hover_text(path.display().to_string());
                    }
                    if !self.retained_save_siblings.is_empty()
                        && ui
                            .button(Self::retained_siblings_status_label(
                                self.retained_save_siblings.len(),
                                cfg!(not(windows)),
                            ))
                            .clicked()
                    {
                        self.confirm_retained_sibling_removal =
                            Some(RetainedSiblingPrompt::Confirm);
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(format!("Ln {line}, Col {column}"));
                        ui.separator();
                        if selected_characters > 0 {
                            ui.label(format!("Selected: {selected_characters}"));
                            ui.separator();
                        }
                        if let Some(words) = &word_count_label {
                            ui.label(words);
                            ui.separator();
                        }
                        self.show_persistence_cell(ui, persistence);
                        ui.separator();
                        self.show_status_markdown_checks(ui, markdown_checks_label);
                        if show_extended {
                            ui.label(format!("Zoom {}%", self.editor_zoom.percent()));
                            ui.separator();
                            if self.view == DocumentView::Text {
                                ui.label(if self.text_wrap.is_wrapped() {
                                    "Wrap"
                                } else {
                                    "No Wrap"
                                });
                                ui.separator();
                            }
                            ui.label(format!("{} Mode", self.view.label()));
                            ui.separator();
                        }
                        ui.label(self.document.line_endings().status_label());
                        ui.separator();
                        ui.label(self.document.encoding().status_label());
                        if self.document.bom().is_present() {
                            ui.separator();
                            ui.label("BOM");
                        }
                    });
                });
            });
    }

    /// The persistence cell. A fresh receipt replaces `Saved` and nothing else.
    pub(super) fn persistence_text(&self, now: Instant) -> PersistenceText {
        let label = persistence_status_label(
            &self.document,
            self.external_memory_at_risk || self.save_durability.is_at_risk(),
        );
        if label == "Saved"
            && let Some(receipt) = &self.save_receipt
            && let Some(remaining) = receipt.remaining(now)
        {
            PersistenceText::Receipt {
                text: receipt.text().to_owned(),
                remaining,
            }
        } else {
            PersistenceText::Steady(label)
        }
    }

    fn status_snapshot(&mut self) -> StatusSnapshot {
        self.status_snapshot_with(|source, selection| {
            let (line, column) = caret_line_column(source, selection.active());
            StatusSnapshot {
                line,
                column,
                selected_characters: selected_character_count(source, selection),
            }
        })
    }

    pub(super) fn status_snapshot_with(
        &mut self,
        analyze: impl FnOnce(&str, Selection) -> StatusSnapshot,
    ) -> StatusSnapshot {
        let revision = self.document.revision();
        if let Some(cache) = self.status_cache
            && cache.document_serial == self.document_editor_serial
            && cache.revision == revision
            && cache.selection == self.selection
        {
            return cache.snapshot;
        }

        let snapshot = analyze(&self.text, self.selection);
        self.status_cache = Some(StatusCache {
            document_serial: self.document_editor_serial,
            revision,
            selection: self.selection,
            snapshot,
        });
        snapshot
    }
}
