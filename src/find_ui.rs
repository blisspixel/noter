use std::cell::OnceCell;

use eframe::egui;
use noter::core::edit::Selection;
use noter::core::revision::Revision;
use noter::core::search::{
    LiteralSearch, LiteralSearchIndex, MAX_LITERAL_QUERY_BYTES, MAX_LITERAL_REPLACEMENT_BYTES,
    MatchCase, SearchDirection, SearchError, SearchNavigation,
};

use crate::bounded_text_input::{
    BoundedTextBuffer, sanitize_bounded_text_events, truncate_to_utf8_byte_limit,
};

const FIND_QUERY_ID: &str = "noter-find-query";
const REPLACEMENT_ID: &str = "noter-find-replacement";
const EXPANDED_FIND_BAR_MIN_WIDTH: f32 = 860.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FindBarAction {
    Close,
    Next,
    Previous,
    Replace,
    ReplaceAll,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum ReplaceScope {
    Selection,
    #[default]
    Document,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FindFeedback {
    Navigation(SearchNavigation),
    Replaced { count: usize, revision: Revision },
}

struct SearchCache {
    revision: Revision,
    query: String,
    match_case: MatchCase,
    search: Result<LiteralSearch, SearchError>,
    index: OnceCell<LiteralSearchIndex>,
}

impl SearchCache {
    fn index(&self, source: &str) -> Result<&LiteralSearchIndex, SearchError> {
        let search = self.search.as_ref().map_err(Clone::clone)?;
        Ok(self.index.get_or_init(|| search.index(source)))
    }
}

#[derive(Default)]
pub struct FindBar {
    open: bool,
    replace_visible: bool,
    query: String,
    replacement: String,
    match_case: MatchCase,
    replace_scope: ReplaceScope,
    request_query_focus: bool,
    cache: Option<SearchCache>,
    feedback: Option<FindFeedback>,
    input_notice: Option<&'static str>,
    deferred_input_events: Vec<egui::Event>,
}

impl FindBar {
    pub(crate) fn open(&mut self, replace_visible: bool, source: &str, selection: Selection) {
        self.open = true;
        self.replace_visible = replace_visible;
        self.request_query_focus = true;
        if let Some(selected) = selected_query(source, selection) {
            self.query.clear();
            self.query.push_str(selected);
            self.invalidate_query();
            if replace_visible {
                self.replace_scope = ReplaceScope::Selection;
            }
        } else if selection.anchor() == selection.active() {
            self.replace_scope = ReplaceScope::Document;
        }
    }

    #[cfg(test)]
    pub(crate) const fn is_open(&self) -> bool {
        self.open
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn owns_text_focus(&self, ctx: &egui::Context) -> bool {
        self.open
            && ctx.memory(|memory| {
                memory.has_focus(egui::Id::unique(FIND_QUERY_ID))
                    || memory.has_focus(egui::Id::unique(REPLACEMENT_ID))
            })
    }

    pub(crate) const fn has_query(&self) -> bool {
        !self.query.is_empty()
    }

    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        revision: Revision,
        source: &str,
        selection: Selection,
    ) -> Option<FindBarAction> {
        if !self.open {
            return None;
        }
        self.restore_deferred_input(ui);

        let query_has_focus = ui.memory(|memory| memory.has_focus(egui::Id::unique(FIND_QUERY_ID)));
        let replacement_has_focus =
            ui.memory(|memory| memory.has_focus(egui::Id::unique(REPLACEMENT_ID)));
        let previous_focused_field = ui.memory(|memory| {
            if memory.had_focus_last_frame(egui::Id::unique(REPLACEMENT_ID)) {
                Some(egui::Id::unique(REPLACEMENT_ID))
            } else if memory.had_focus_last_frame(egui::Id::unique(FIND_QUERY_ID)) {
                Some(egui::Id::unique(FIND_QUERY_ID))
            } else {
                None
            }
        });
        let replace_on_enter = replacement_has_focus
            && self
                .prepared_search(revision)
                .is_ok_and(|search| search.matches_range(source, selection.ordered_range()));
        let mut action = self.take_key_action(
            ui,
            query_has_focus || replacement_has_focus,
            replace_on_enter,
            previous_focused_field,
        );
        egui::Panel::top("find_replace_bar").show(ui, |ui| {
            self.show_find_row(ui, revision, source, selection, &mut action);
            if self.replace_visible {
                self.show_replace_row(ui, revision, source, selection, &mut action);
            }
        });
        if action == Some(FindBarAction::Close) {
            self.open = false;
            self.deferred_input_events.clear();
        }

        action
    }

    pub(crate) fn restore_deferred_input(&mut self, ui: &egui::Ui) {
        if self.deferred_input_events.is_empty() {
            return;
        }
        ui.input_mut(|input| {
            self.deferred_input_events.append(&mut input.events);
            std::mem::swap(&mut self.deferred_input_events, &mut input.events);
        });
    }

    pub(crate) fn discard_deferred_input(&mut self) {
        self.deferred_input_events.clear();
    }

    fn take_key_action(
        &mut self,
        ui: &egui::Ui,
        accept_enter: bool,
        replace_on_enter: bool,
        previous_focused_field: Option<egui::Id>,
    ) -> Option<FindBarAction> {
        let mut deferred = Vec::new();
        let action = ui.input_mut(|input| {
            let (position, action) =
                input
                    .events
                    .iter()
                    .enumerate()
                    .find_map(|(position, event)| {
                        find_key_action(event, accept_enter, replace_on_enter)
                            .map(|action| (position, action))
                    })?;
            let prefix = &input.events[..position];
            let must_defer = if action == FindBarAction::Close {
                prefix
                    .iter()
                    .any(crate::keyboard_nav::editor_event_orders_input)
            } else {
                prefix
                    .iter()
                    .any(crate::keyboard_nav::editor_event_may_change_focus)
            };
            if must_defer {
                deferred = input.events.split_off(position);
                return None;
            }
            input.events.remove(position);
            let suffix = input.events.split_off(position);
            if action != FindBarAction::Close {
                deferred = suffix;
            }
            Some(action)
        });
        if !deferred.is_empty() {
            self.deferred_input_events = deferred;
            ui.ctx().request_repaint();
        }
        if action.is_none()
            && previous_focused_field.is_some()
            && self.deferred_input_events.iter().any(|event| {
                find_key_action(event, false, replace_on_enter) == Some(FindBarAction::Close)
            })
            && let Some(field) = previous_focused_field
        {
            ui.memory_mut(|memory| memory.request_focus(field));
        }
        action
    }

    fn show_find_row(
        &mut self,
        ui: &mut egui::Ui,
        revision: Revision,
        source: &str,
        selection: Selection,
        action: &mut Option<FindBarAction>,
    ) {
        if ui.available_width() >= EXPANDED_FIND_BAR_MIN_WIDTH {
            ui.horizontal(|ui| {
                self.show_query_field(ui);
                self.show_find_controls(ui, revision, source, selection, action);
                if ui.button("Close").on_hover_text("Close (Esc)").clicked() {
                    self.open = false;
                    *action = Some(FindBarAction::Close);
                }
            });
            return;
        }
        ui.horizontal(|ui| {
            self.show_query_field(ui);
            if ui.button("Close").on_hover_text("Close (Esc)").clicked() {
                self.open = false;
                *action = Some(FindBarAction::Close);
            }
        });
        ui.horizontal(|ui| {
            self.show_find_controls(ui, revision, source, selection, action);
        });
    }

    fn show_query_field(&mut self, ui: &mut egui::Ui) {
        let label = ui.label("Find");
        let id = egui::Id::unique(FIND_QUERY_ID);
        let query_was_clamped =
            truncate_to_utf8_byte_limit(&mut self.query, MAX_LITERAL_QUERY_BYTES);
        let accepts_input = self.request_query_focus || ui.memory(|memory| memory.has_focus(id));
        let event_was_clamped = accepts_input
            && sanitize_bounded_text_events(ui, id, &self.query, MAX_LITERAL_QUERY_BYTES);
        let (query_response, buffer_was_clamped) = {
            let mut buffer = BoundedTextBuffer::new(&mut self.query, MAX_LITERAL_QUERY_BYTES);
            let response = ui
                .add(
                    egui::TextEdit::singleline(&mut buffer)
                        .id(id)
                        .desired_width(240.0)
                        .char_limit(MAX_LITERAL_QUERY_BYTES)
                        .hint_text("Literal text"),
                )
                .labelled_by(label.id);
            (response, buffer.was_limited())
        };
        let input_was_clamped = event_was_clamped || buffer_was_clamped;
        if self.request_query_focus {
            query_response.request_focus();
            self.request_query_focus = false;
        }
        let result_was_clamped =
            truncate_to_utf8_byte_limit(&mut self.query, MAX_LITERAL_QUERY_BYTES);
        if query_response.changed() || query_was_clamped {
            self.invalidate_query();
        }
        if query_was_clamped || input_was_clamped || result_was_clamped {
            self.input_notice = Some("Find text is limited to 16 KiB");
        } else if query_response.changed() {
            self.input_notice = None;
        }
    }

    fn show_find_controls(
        &mut self,
        ui: &mut egui::Ui,
        revision: Revision,
        source: &str,
        selection: Selection,
        action: &mut Option<FindBarAction>,
    ) {
        if ui
            .button("Previous")
            .on_hover_text("Previous match (Shift+Enter)")
            .clicked()
        {
            *action = Some(FindBarAction::Previous);
        }
        if ui
            .button("Next")
            .on_hover_text("Next match (Enter)")
            .clicked()
        {
            *action = Some(FindBarAction::Next);
        }
        let mut case_sensitive = self.match_case == MatchCase::Sensitive;
        if ui
            .checkbox(&mut case_sensitive, "Match case")
            .on_hover_text(
                "When off, Find ignores simple case differences. It does not match ß to ss or combine separately typed accents.",
            )
            .changed()
        {
            self.match_case = if case_sensitive {
                MatchCase::Sensitive
            } else {
                MatchCase::Insensitive
            };
            self.invalidate_query();
        }
        let status = self.status_text(revision, source, selection);
        if status == "No matches" {
            ui.colored_label(ui.visuals().warn_fg_color, status);
        } else if status == "Enter text to find" {
            ui.colored_label(ui.visuals().weak_text_color(), status);
        } else {
            ui.label(status);
        }
    }

    fn show_replace_row(
        &mut self,
        ui: &mut egui::Ui,
        revision: Revision,
        source: &str,
        selection: Selection,
        action: &mut Option<FindBarAction>,
    ) {
        if ui.available_width() >= EXPANDED_FIND_BAR_MIN_WIDTH {
            ui.horizontal(|ui| {
                self.show_replacement_field(ui);
                self.show_replace_controls(ui, revision, source, selection, action);
            });
            return;
        }
        ui.horizontal(|ui| self.show_replacement_field(ui));
        ui.horizontal(|ui| {
            self.show_replace_controls(ui, revision, source, selection, action);
        });
    }

    fn show_replacement_field(&mut self, ui: &mut egui::Ui) {
        let label = ui.label("Replace");
        let id = egui::Id::unique(REPLACEMENT_ID);
        let replacement_was_clamped =
            truncate_to_utf8_byte_limit(&mut self.replacement, MAX_LITERAL_REPLACEMENT_BYTES);
        let event_was_clamped = ui.memory(|memory| memory.has_focus(id))
            && sanitize_bounded_text_events(
                ui,
                id,
                &self.replacement,
                MAX_LITERAL_REPLACEMENT_BYTES,
            );
        let (replacement_response, buffer_was_clamped) = {
            let mut buffer =
                BoundedTextBuffer::new(&mut self.replacement, MAX_LITERAL_REPLACEMENT_BYTES);
            let response = ui
                .add(
                    egui::TextEdit::singleline(&mut buffer)
                        .id(id)
                        .desired_width(240.0)
                        .char_limit(MAX_LITERAL_REPLACEMENT_BYTES)
                        .hint_text("Literal replacement"),
                )
                .labelled_by(label.id);
            (response, buffer.was_limited())
        };
        let input_was_clamped = event_was_clamped || buffer_was_clamped;
        let result_was_clamped =
            truncate_to_utf8_byte_limit(&mut self.replacement, MAX_LITERAL_REPLACEMENT_BYTES);
        if replacement_was_clamped || input_was_clamped || result_was_clamped {
            self.input_notice = Some("Replacement text is limited to 16 KiB");
        } else if replacement_response.changed() {
            self.input_notice = None;
        }
    }

    fn show_replace_controls(
        &mut self,
        ui: &mut egui::Ui,
        revision: Revision,
        source: &str,
        selection: Selection,
        action: &mut Option<FindBarAction>,
    ) {
        ui.label("Scope");
        ui.selectable_value(
            &mut self.replace_scope,
            ReplaceScope::Selection,
            "Selection",
        );
        ui.selectable_value(&mut self.replace_scope, ReplaceScope::Document, "Document");

        let search = self.prepared_search(revision).ok();
        let selected_match = search
            .as_ref()
            .is_some_and(|search| search.matches_range(source, selection.ordered_range()));
        if ui
            .add_enabled(selected_match, egui::Button::new("Replace"))
            .on_disabled_hover_text("Select a complete match before replacing it")
            .clicked()
        {
            *action = Some(FindBarAction::Replace);
        }
        let scope_is_available = self.replace_scope == ReplaceScope::Document
            || selection.anchor() != selection.active();
        let has_matches = self
            .cached_match_count(revision, source)
            .is_some_and(|count| count > 0);
        if ui
            .add_enabled(
                scope_is_available && has_matches,
                egui::Button::new("Replace All"),
            )
            .on_disabled_hover_text("Choose a non-empty selection or a document with matches")
            .clicked()
        {
            *action = Some(FindBarAction::ReplaceAll);
        }
    }

    pub(crate) fn prepared_search(
        &mut self,
        revision: Revision,
    ) -> Result<&LiteralSearch, SearchError> {
        self.ensure_cache(revision)
            .search
            .as_ref()
            .map_err(Clone::clone)
    }

    pub(crate) fn navigate(
        &mut self,
        revision: Revision,
        source: &str,
        selection: Selection,
        direction: SearchDirection,
    ) -> Result<Option<SearchNavigation>, SearchError> {
        let cache = self.ensure_cache(revision);
        let selected = selection.ordered_range();
        let search = cache.search.as_ref().map_err(Clone::clone)?;
        let position = match (direction, search.matches_range(source, selected)) {
            (SearchDirection::Next, true) => selected.end(),
            (SearchDirection::Previous, true) => selected.start(),
            (SearchDirection::Next | SearchDirection::Previous, false) => selection.active(),
        };
        Ok(cache.index(source)?.navigate(source, position, direction))
    }

    pub(crate) fn replacement(&self) -> &str {
        &self.replacement
    }

    #[cfg(test)]
    pub(crate) fn set_replacement_for_test(&mut self, replacement: String) {
        self.replacement = replacement;
    }

    pub(crate) const fn replace_scope(&self) -> ReplaceScope {
        self.replace_scope
    }

    pub(crate) const fn record_navigation(&mut self, navigation: SearchNavigation) {
        self.feedback = Some(FindFeedback::Navigation(navigation));
    }

    pub(crate) const fn record_replacements(
        &mut self,
        replacement_count: usize,
        revision: Revision,
    ) {
        self.feedback = Some(FindFeedback::Replaced {
            count: replacement_count,
            revision,
        });
        // ensure_cache invalidates changed revisions. A no-op replacement
        // keeps the same revision and can reuse its exact count.
    }

    fn status_text(&mut self, revision: Revision, source: &str, selection: Selection) -> String {
        if let Some(notice) = self.input_notice {
            return notice.to_owned();
        }
        if self.query.is_empty() {
            return "Enter text to find".to_owned();
        }
        let cache = self.ensure_cache(revision);
        let match_count = match cache.index(source) {
            Ok(index) => index.match_count(),
            Err(error) => return error.to_string(),
        };
        if let Some(FindFeedback::Replaced {
            count,
            revision: at,
        }) = self.feedback
            && at == revision
        {
            return format!("Replaced {count}; {match_count} remain");
        }
        if match_count == 0 {
            return "No matches".to_owned();
        }
        if let Some(FindFeedback::Navigation(navigation)) = self.feedback
            && navigation.match_count() == match_count
            && navigation.range() == selection.ordered_range()
        {
            let wrap = if navigation.wrapped() {
                ", wrapped"
            } else {
                ""
            };
            return format!(
                "{} of {}{wrap}",
                navigation.ordinal(),
                navigation.match_count()
            );
        }
        if match_count == 1 {
            "1 match".to_owned()
        } else {
            format!("{match_count} matches")
        }
    }

    fn cached_match_count(&mut self, revision: Revision, source: &str) -> Option<usize> {
        self.ensure_cache(revision)
            .index(source)
            .ok()
            .map(LiteralSearchIndex::match_count)
    }

    fn ensure_cache(&mut self, revision: Revision) -> &SearchCache {
        if let Some(cache) = &mut self.cache {
            if cache.query != self.query || cache.match_case != self.match_case {
                self.invalidate_query();
            } else if cache.revision != revision {
                // Edits invalidate positions but leave the compiled literal valid.
                cache.revision = revision;
                cache.index.take();
                if !matches!(self.feedback, Some(FindFeedback::Replaced { revision: at, .. }) if at == revision)
                {
                    self.feedback = None;
                }
            }
        }
        self.cache.get_or_insert_with(|| SearchCache {
            revision,
            search: LiteralSearch::new(&self.query, self.match_case),
            query: self.query.clone(),
            match_case: self.match_case,
            index: OnceCell::new(),
        })
    }

    fn invalidate_query(&mut self) {
        self.cache = None;
        self.feedback = None;
    }
}

fn find_key_action(
    event: &egui::Event,
    accept_enter: bool,
    replace_on_enter: bool,
) -> Option<FindBarAction> {
    let egui::Event::Key {
        key,
        pressed: true,
        modifiers,
        ..
    } = event
    else {
        return None;
    };
    if *key == egui::Key::Escape && modifiers.matches_logically(egui::Modifiers::NONE) {
        Some(FindBarAction::Close)
    } else if !accept_enter || *key != egui::Key::Enter {
        None
    } else if modifiers.matches_logically(egui::Modifiers::SHIFT) {
        Some(FindBarAction::Previous)
    } else if modifiers.matches_logically(egui::Modifiers::NONE) {
        Some(if replace_on_enter {
            FindBarAction::Replace
        } else {
            FindBarAction::Next
        })
    } else {
        None
    }
}

fn selected_query(source: &str, selection: Selection) -> Option<&str> {
    let range = selection.ordered_range();
    let selected = source.get(range.start()..range.end())?;
    (!selected.is_empty()
        && selected.len() <= MAX_LITERAL_QUERY_BYTES
        && !selected.contains('\r')
        && !selected.contains('\n'))
    .then_some(selected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HeadlessRunUiExt;

    #[test]
    fn find_and_replace_inputs_reference_their_visible_labels() {
        let source = "one two one";
        let mut bar = FindBar::default();
        bar.open(true, source, Selection::caret(0));
        let context = egui::Context::default();
        context.enable_accesskit();

        let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
            let _ = bar.show(ui, Revision::INITIAL, source, Selection::caret(0));
        });
        let update = output
            .platform_output
            .accesskit_update
            .as_ref()
            .expect("AccessKit must produce an update when enabled");
        let label_id = |label: &str| {
            update
                .nodes
                .iter()
                .find_map(|(id, node)| {
                    (node.role() == egui::accesskit::Role::Label && node.value() == Some(label))
                        .then_some(*id)
                })
                .unwrap_or_else(|| panic!("expected an AccessKit node labelled `{label}`"))
        };
        let node = |id| {
            update
                .nodes
                .iter()
                .find_map(|(candidate, node)| (*candidate == id).then_some(node))
                .unwrap_or_else(|| panic!("expected AccessKit node {id:?}"))
        };

        assert_eq!(
            node(egui::Id::unique(FIND_QUERY_ID).accesskit_id()).labelled_by(),
            &[label_id("Find")]
        );
        assert_eq!(
            node(egui::Id::unique(REPLACEMENT_ID).accesskit_id()).labelled_by(),
            &[label_id("Replace")]
        );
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

    fn focused_bar(replace_visible: bool) -> (egui::Context, FindBar) {
        let source = "one two one";
        let selection = Selection::new(0, 3);
        let context = egui::Context::default();
        let mut bar = FindBar::default();
        bar.open(replace_visible, source, selection);
        let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
            assert_eq!(bar.show(ui, Revision::INITIAL, source, selection), None);
        });
        if replace_visible {
            context.memory_mut(|memory| {
                memory.request_focus(egui::Id::unique(REPLACEMENT_ID));
            });
            let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
                assert_eq!(bar.show(ui, Revision::INITIAL, source, selection), None);
            });
        }
        (context, bar)
    }

    #[test]
    fn opening_prefills_a_bounded_single_line_selection_and_uses_safe_scope() {
        let mut bar = FindBar::default();
        bar.open(false, "one two", Selection::new(4, 7));

        assert!(bar.is_open());
        assert_eq!(bar.query, "two");
        assert_eq!(bar.replace_scope(), ReplaceScope::Document);

        bar.open(true, "one two", Selection::new(4, 7));
        assert!(bar.replace_visible);
        assert_eq!(bar.query, "two");
        assert_eq!(bar.replace_scope(), ReplaceScope::Selection);
    }

    #[test]
    fn navigation_and_status_share_one_index_while_selection_checks_stay_lazy() {
        let mut bar = FindBar {
            query: "k".to_owned(),
            ..FindBar::default()
        };
        let rev = Revision::INITIAL;
        let source = "k and \u{212A}";
        let selection = Selection::new(1, 0);
        assert!(
            bar.prepared_search(rev)
                .unwrap()
                .matches_range(source, selection.ordered_range())
        );
        assert!(bar.cache.as_ref().unwrap().index.get().is_none());
        let hit = bar
            .navigate(rev, source, selection, SearchDirection::Next)
            .unwrap()
            .unwrap();
        assert_eq!(hit.range(), noter::core::edit::TextRange::new(6, 9));
        bar.record_navigation(hit);
        let selected = Selection::new(6, 9);
        assert_eq!(bar.status_text(rev, source, selected), "2 of 2");
        let prior = bar
            .navigate(rev, source, selected, SearchDirection::Previous)
            .unwrap()
            .unwrap();
        assert_eq!(prior.range(), selection.ordered_range());
        bar.record_replacements(0, rev);
        assert!(bar.cache.as_ref().unwrap().index.get().is_some());
        assert_eq!(
            bar.status_text(rev, source, selected),
            "Replaced 0; 2 remain"
        );
        bar.query = "missing".to_owned();
        assert_eq!(bar.status_text(rev, source, selected), "No matches");
        assert!(
            bar.navigate(rev, source, selected, SearchDirection::Next)
                .unwrap()
                .is_none()
        );
        bar.reset();
        assert!(bar.cache.is_none());
    }

    #[test]
    fn cache_tracks_revision_query_and_case() {
        let mut bar = FindBar {
            query: "rust".to_owned(),
            ..FindBar::default()
        };
        let first_revision = Revision::INITIAL;

        assert_eq!(bar.cached_match_count(first_revision, "Rust rust"), Some(2));
        assert_eq!(
            bar.cache.as_ref().map(|cache| cache.revision),
            Some(first_revision)
        );
        bar.match_case = MatchCase::Sensitive;
        assert_eq!(bar.cached_match_count(first_revision, "Rust rust"), Some(1));

        let next_revision = first_revision
            .checked_next()
            .expect("fixture revision should advance");
        assert_eq!(
            bar.cached_match_count(next_revision, "rust rust rust"),
            Some(3)
        );
        assert_eq!(
            bar.cache.as_ref().map(|cache| cache.revision),
            Some(next_revision)
        );
    }

    #[test]
    fn replacement_feedback_survives_the_revision_refresh_it_caused() {
        let mut bar = FindBar {
            query: "x".to_owned(),
            ..FindBar::default()
        };
        assert_eq!(bar.cached_match_count(Revision::INITIAL, "xxx"), Some(3));
        let edited = Revision::INITIAL.checked_next().unwrap();
        bar.record_replacements(2, edited);
        let status = bar.status_text(edited, "x", Selection::caret(0));

        assert_eq!(status, "Replaced 2; 1 remain");
    }

    #[test]
    fn selected_query_rejects_empty_multiline_split_and_oversized_ranges() {
        assert_eq!(selected_query("text", Selection::caret(0)), None);
        assert_eq!(selected_query("a\nb", Selection::new(0, 3)), None);
        assert_eq!(selected_query("é", Selection::new(1, 2)), None);
        let oversized = "x".repeat(MAX_LITERAL_QUERY_BYTES + 1);
        assert_eq!(
            selected_query(&oversized, Selection::new(0, oversized.len())),
            None
        );
    }

    #[test]
    fn replace_scope_defaults_to_document_until_an_explicit_selection_is_prefilled() {
        let mut bar = FindBar::default();
        assert_eq!(bar.replace_scope(), ReplaceScope::Document);
        bar.open(true, "text", Selection::caret(0));
        assert_eq!(bar.replace_scope(), ReplaceScope::Document);
    }

    #[test]
    fn focused_find_field_handles_navigation_and_escape_before_the_editor() {
        let source = "one two one";
        let selection = Selection::new(0, 3);
        let mut bar = FindBar::default();
        bar.open(false, source, selection);
        let context = egui::Context::default();
        let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
            let action = bar.show(ui, Revision::INITIAL, source, selection);
            assert_eq!(action, None);
        });
        assert!(context.memory(|memory| memory.has_focus(egui::Id::unique(FIND_QUERY_ID))));

        let mut next = egui::RawInput::default();
        next.events.push(egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = context.run_headless_ui(next, |ui| {
            assert_eq!(
                bar.show(ui, Revision::INITIAL, source, selection),
                Some(FindBarAction::Next)
            );
        });

        let mut close = egui::RawInput::default();
        close.events.push(egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = context.run_headless_ui(close, |ui| {
            assert_eq!(
                bar.show(ui, Revision::INITIAL, source, selection),
                Some(FindBarAction::Close)
            );
        });
        assert!(!bar.is_open());
    }

    #[test]
    fn find_and_replace_enter_actions_preserve_input_event_order() {
        let source = "one two one";
        let selection = Selection::new(0, 3);

        let (context, mut bar) = focused_bar(false);
        let prefix = egui::RawInput {
            events: vec![egui::Event::Text("x".to_owned()), enter_key()],
            ..Default::default()
        };
        let _ = context.run_headless_ui(prefix, |ui| {
            assert_eq!(
                bar.show(ui, Revision::INITIAL, source, selection),
                Some(FindBarAction::Next)
            );
        });
        assert_eq!(bar.query, "onex");

        let (context, mut bar) = focused_bar(false);
        let suffix = egui::RawInput {
            events: vec![enter_key(), egui::Event::Text("x".to_owned())],
            ..Default::default()
        };
        let _ = context.run_headless_ui(suffix, |ui| {
            assert_eq!(
                bar.show(ui, Revision::INITIAL, source, selection),
                Some(FindBarAction::Next)
            );
        });
        assert_eq!(bar.query, "one");
        let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
            assert_eq!(bar.show(ui, Revision::INITIAL, source, selection), None);
        });
        assert_eq!(bar.query, "onex");

        let (context, mut bar) = focused_bar(false);
        let repeated = egui::RawInput {
            events: vec![enter_key(), enter_key()],
            ..Default::default()
        };
        let _ = context.run_headless_ui(repeated, |ui| {
            assert_eq!(
                bar.show(ui, Revision::INITIAL, source, selection),
                Some(FindBarAction::Next)
            );
        });
        let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
            assert_eq!(
                bar.show(ui, Revision::INITIAL, source, selection),
                Some(FindBarAction::Next)
            );
        });
        let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
            assert_eq!(bar.show(ui, Revision::INITIAL, source, selection), None);
        });
    }

    #[test]
    fn replacement_enter_actions_preserve_input_event_order() {
        let source = "one two one";
        let selection = Selection::new(0, 3);

        let (context, mut bar) = focused_bar(true);
        let prefix = egui::RawInput {
            events: vec![egui::Event::Text("x".to_owned()), enter_key()],
            ..Default::default()
        };
        let _ = context.run_headless_ui(prefix, |ui| {
            assert_eq!(
                bar.show(ui, Revision::INITIAL, source, selection),
                Some(FindBarAction::Replace)
            );
        });
        assert_eq!(bar.replacement, "x");

        let (context, mut bar) = focused_bar(true);
        let suffix = egui::RawInput {
            events: vec![enter_key(), egui::Event::Text("x".to_owned())],
            ..Default::default()
        };
        let _ = context.run_headless_ui(suffix, |ui| {
            assert_eq!(
                bar.show(ui, Revision::INITIAL, source, selection),
                Some(FindBarAction::Replace)
            );
        });
        assert_eq!(bar.replacement, "");
        let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
            assert_eq!(bar.show(ui, Revision::INITIAL, source, selection), None);
        });
        assert_eq!(bar.replacement, "x");

        let (context, mut bar) = focused_bar(true);
        let repeated = egui::RawInput {
            events: vec![enter_key(), enter_key()],
            ..Default::default()
        };
        let _ = context.run_headless_ui(repeated, |ui| {
            assert_eq!(
                bar.show(ui, Revision::INITIAL, source, selection),
                Some(FindBarAction::Replace)
            );
        });
        let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
            assert_eq!(
                bar.show(ui, Revision::INITIAL, source, selection),
                Some(FindBarAction::Replace)
            );
        });
        let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
            assert_eq!(bar.show(ui, Revision::INITIAL, source, selection), None);
        });
    }

    #[test]
    fn find_enter_waits_for_an_earlier_focus_change() {
        let source = "one two one";
        let selection = Selection::new(0, 3);

        let context = egui::Context::default();
        context.enable_accesskit();
        let mut bar = FindBar::default();
        bar.open(true, source, selection);
        let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
            assert_eq!(bar.show(ui, Revision::INITIAL, source, selection), None);
        });
        let focus_replacement =
            egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Focus,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: egui::Id::unique(REPLACEMENT_ID).accesskit_id(),
                data: None,
            });
        let focus_then_enter = egui::RawInput {
            events: vec![focus_replacement, enter_key()],
            ..Default::default()
        };
        let _ = context.run_headless_ui(focus_then_enter, |ui| {
            assert_eq!(bar.show(ui, Revision::INITIAL, source, selection), None);
        });
        assert!(context.memory(|memory| memory.has_focus(egui::Id::unique(REPLACEMENT_ID))));
        let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
            assert_eq!(
                bar.show(ui, Revision::INITIAL, source, selection),
                Some(FindBarAction::Replace)
            );
        });
    }

    #[test]
    fn find_escape_keeps_field_text_on_its_correct_side_of_close() {
        let source = "one two one";
        let selection = Selection::new(0, 3);
        let escape = || egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };

        let (context, mut bar) = focused_bar(false);
        let text_then_escape = egui::RawInput {
            events: vec![egui::Event::Text("x".to_owned()), escape()],
            ..Default::default()
        };
        let _ = context.run_headless_ui(text_then_escape, |ui| {
            assert_eq!(bar.show(ui, Revision::INITIAL, source, selection), None);
        });
        assert_eq!(bar.query, "onex");
        assert!(bar.is_open());
        let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
            assert_eq!(
                bar.show(ui, Revision::INITIAL, source, selection),
                Some(FindBarAction::Close)
            );
        });
        assert!(!bar.is_open());

        let (context, mut bar) = focused_bar(false);
        let escape_then_text = egui::RawInput {
            events: vec![escape(), egui::Event::Text("x".to_owned())],
            ..Default::default()
        };
        let _ = context.run_headless_ui(escape_then_text, |ui| {
            assert_eq!(
                bar.show(ui, Revision::INITIAL, source, selection),
                Some(FindBarAction::Close)
            );
        });
        assert_eq!(bar.query, "one");
        assert!(!bar.is_open());
    }

    #[test]
    fn focused_replace_field_enter_replaces_a_selected_match_otherwise_finds_next() {
        let source = "one two one";
        let selected = Selection::new(0, 3);
        let mut bar = FindBar::default();
        bar.open(true, source, selected);
        let context = egui::Context::default();
        let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
            assert_eq!(bar.show(ui, Revision::INITIAL, source, selected), None);
        });
        context.memory_mut(|memory| memory.request_focus(egui::Id::unique(REPLACEMENT_ID)));
        let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
            assert_eq!(bar.show(ui, Revision::INITIAL, source, selected), None);
        });

        let mut enter = egui::RawInput::default();
        enter.events.push(egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = context.run_headless_ui(enter, |ui| {
            assert_eq!(
                bar.show(ui, Revision::INITIAL, source, selected),
                Some(FindBarAction::Replace)
            );
        });

        context.memory_mut(|memory| memory.request_focus(egui::Id::unique(REPLACEMENT_ID)));
        let mut miss = egui::RawInput::default();
        miss.events.push(egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = context.run_headless_ui(miss, |ui| {
            assert_eq!(
                bar.show(ui, Revision::INITIAL, source, Selection::caret(4)),
                Some(FindBarAction::Next)
            );
        });
    }

    #[test]
    fn find_and_replacement_inputs_truncate_only_at_utf8_boundaries() {
        let mut exact_query = "x".repeat(MAX_LITERAL_QUERY_BYTES);
        assert!(!truncate_to_utf8_byte_limit(
            &mut exact_query,
            MAX_LITERAL_QUERY_BYTES
        ));

        let mut oversized_query = format!("{}é", "x".repeat(MAX_LITERAL_QUERY_BYTES - 1));
        assert!(truncate_to_utf8_byte_limit(
            &mut oversized_query,
            MAX_LITERAL_QUERY_BYTES
        ));
        assert_eq!(oversized_query.len(), MAX_LITERAL_QUERY_BYTES - 1);
        assert!(oversized_query.is_char_boundary(oversized_query.len()));

        let mut oversized_replacement = "y".repeat(MAX_LITERAL_REPLACEMENT_BYTES + 1);
        assert!(truncate_to_utf8_byte_limit(
            &mut oversized_replacement,
            MAX_LITERAL_REPLACEMENT_BYTES
        ));
        assert_eq!(oversized_replacement.len(), MAX_LITERAL_REPLACEMENT_BYTES);
    }

    #[test]
    fn oversized_paste_is_sanitized_before_text_edit_records_undo_state() {
        let context = egui::Context::default();
        let id = egui::Id::unique(FIND_QUERY_ID);
        context.memory_mut(|memory| memory.request_focus(id));
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Paste(format!(
            "{}é",
            "x".repeat(MAX_LITERAL_QUERY_BYTES - 1)
        )));
        let mut value = String::new();

        let _ = context.run_headless_ui(input, |ui| {
            assert!(sanitize_bounded_text_events(
                ui,
                id,
                &value,
                MAX_LITERAL_QUERY_BYTES
            ));
            let event_bytes = ui.input(|input| {
                input
                    .events
                    .iter()
                    .find_map(|event| match event {
                        egui::Event::Paste(text) => Some(text.len()),
                        _ => None,
                    })
                    .expect("the sanitized paste should remain available to the widget")
            });
            assert_eq!(event_bytes, MAX_LITERAL_QUERY_BYTES - 1);
            let mut buffer = BoundedTextBuffer::new(&mut value, MAX_LITERAL_QUERY_BYTES);
            ui.add(
                egui::TextEdit::singleline(&mut buffer)
                    .id(id)
                    .char_limit(MAX_LITERAL_QUERY_BYTES),
            );
        });

        assert_eq!(value.len(), MAX_LITERAL_QUERY_BYTES - 1);
    }
}
