use crate::HeadlessRunUiExt;
use std::collections::HashMap;
use std::fs;

use super::*;
use noter::core::conflict::ExternalChangeKind;
use tempfile::tempdir;

#[test]
fn confirmed_retained_sibling_removal_keeps_a_replaced_name() {
    let directory = tempdir().expect("temporary directory");
    let path = directory
        .path()
        .join(".noter-save-11111111111111111111111111111111.tmp");
    fs::write(&path, b"artifact").expect("write sibling");
    let file = fs::File::open(&path).expect("open sibling");
    let facts = noter_platform::file_facts(&file).expect("sibling facts");
    let identity = match facts.identity().quality() {
        noter_platform::IdentityQuality::Preferred => {
            noter::core::save::FileIdentity::new(facts.identity().volume(), facts.identity().file())
        }
        noter_platform::IdentityQuality::Reduced => noter::core::save::FileIdentity::reduced(
            facts.identity().volume(),
            facts.identity().file(),
        ),
    };
    drop(file);
    let held = directory.path().join("held-artifact");
    fs::rename(&path, &held).expect("rename sibling");
    fs::write(&path, b"replacement").expect("write replacement");
    let mut app = NoterApp {
        retained_save_siblings: vec![RetainedSaveSibling::new(path.clone(), identity)],
        ..NoterApp::default()
    };

    app.run_retained_sibling_removal();

    assert_eq!(
        fs::read(&path).expect("replacement remains"),
        b"replacement"
    );
    assert_eq!(fs::read(&held).expect("original remains"), b"artifact");
    assert_eq!(app.retained_save_siblings.len(), 1);
}

#[test]
fn default_test_apps_use_independent_recovery_storage() {
    let first = NoterApp::default();
    let second = NoterApp::default();

    assert_eq!(
        first.crash_recovery.recovery_root_for_test(),
        first
            .test_recovery_root
            .as_ref()
            .map(|root| recovery_store_root_for_test(root.path()))
            .as_deref()
    );
    assert_eq!(
        second.crash_recovery.recovery_root_for_test(),
        second
            .test_recovery_root
            .as_ref()
            .map(|root| recovery_store_root_for_test(root.path()))
            .as_deref()
    );
    assert_ne!(
        first
            .test_recovery_root
            .as_ref()
            .map(tempfile::TempDir::path),
        second
            .test_recovery_root
            .as_ref()
            .map(tempfile::TempDir::path)
    );
    assert!(!first.crash_recovery.is_unavailable());
    assert!(!second.crash_recovery.is_unavailable());
}

fn collect_text_shapes(shape: &egui::Shape, text: &mut Vec<(String, egui::Pos2)>) {
    match shape {
        egui::Shape::Text(text_shape) => {
            text.push((text_shape.galley.job.text.clone(), text_shape.pos));
        }
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                collect_text_shapes(shape, text);
            }
        }
        _ => {}
    }
}

fn collect_text_shapes_with_rect(shape: &egui::Shape, text: &mut Vec<(String, egui::Rect)>) {
    match shape {
        egui::Shape::Text(text_shape) => {
            let rect = egui::Rect::from_min_size(text_shape.pos, text_shape.galley.size());
            text.push((text_shape.galley.job.text.clone(), rect));
        }
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                collect_text_shapes_with_rect(shape, text);
            }
        }
        _ => {}
    }
}

fn rendered_text(output: &egui::FullOutput) -> Vec<(String, egui::Pos2)> {
    let mut text = Vec::new();
    for shape in &output.shapes {
        collect_text_shapes(&shape.shape, &mut text);
    }
    text
}

/// Glyph rows of the galley whose text starts with `prefix`.
fn galley_rows(output: &egui::FullOutput, prefix: &str) -> Vec<String> {
    fn visit(shape: &egui::Shape, prefix: &str, found: &mut Option<Vec<String>>) {
        match shape {
            egui::Shape::Text(text_shape) if text_shape.galley.job.text.starts_with(prefix) => {
                *found = Some(
                    text_shape
                        .galley
                        .rows
                        .iter()
                        .map(|row| row.glyphs.iter().map(|glyph| glyph.chr).collect())
                        .collect(),
                );
            }
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    visit(shape, prefix, found);
                }
            }
            _ => {}
        }
    }

    let mut found = None;
    for shape in &output.shapes {
        visit(&shape.shape, prefix, &mut found);
    }
    found.unwrap_or_else(|| panic!("expected a galley starting with `{prefix}`"))
}

fn text_shape_font_size(shape: &egui::Shape, label: &str) -> Option<f32> {
    match shape {
        egui::Shape::Text(text_shape) if text_shape.galley.job.text == label => text_shape
            .galley
            .job
            .sections
            .first()
            .map(|section| section.format.font_id.size),
        egui::Shape::Vec(shapes) => shapes
            .iter()
            .find_map(|shape| text_shape_font_size(shape, label)),
        _ => None,
    }
}

fn rendered_font_size(output: &egui::FullOutput, label: &str) -> f32 {
    output
        .shapes
        .iter()
        .find_map(|shape| text_shape_font_size(&shape.shape, label))
        .unwrap_or_else(|| panic!("expected rendered text `{label}` with a font section"))
}

fn text_shape_color(shape: &egui::Shape, label: &str) -> Option<egui::Color32> {
    match shape {
        egui::Shape::Text(text_shape) if text_shape.galley.job.text == label => text_shape
            .galley
            .job
            .sections
            .first()
            .map(|section| section.format.color),
        egui::Shape::Vec(shapes) => shapes
            .iter()
            .find_map(|shape| text_shape_color(shape, label)),
        _ => None,
    }
}

fn accesskit_labels(output: &egui::FullOutput) -> Vec<String> {
    fn visit(
        id: egui::accesskit::NodeId,
        nodes: &HashMap<egui::accesskit::NodeId, &egui::accesskit::Node>,
        labels: &mut Vec<String>,
    ) {
        let node = nodes
            .get(&id)
            .unwrap_or_else(|| panic!("missing AccessKit node {id:?}"));
        if let Some(label) = node.label() {
            labels.push(label.to_owned());
        }
        for child in node.children() {
            visit(*child, nodes, labels);
        }
    }

    let update = output
        .platform_output
        .accesskit_update
        .as_ref()
        .expect("AccessKit must produce an update when enabled");
    let root = update
        .tree
        .as_ref()
        .expect("the first AccessKit update must include a tree")
        .root;
    let nodes = update
        .nodes
        .iter()
        .map(|(id, node)| (*id, node))
        .collect::<HashMap<_, _>>();
    let mut labels = Vec::new();
    visit(root, &nodes, &mut labels);
    labels
}

/// Names a screen reader can reach. egui stores a label widget's text as
/// the node value and a control's text as the node label.
fn accesskit_names(output: &egui::FullOutput) -> Vec<String> {
    fn visit(
        id: egui::accesskit::NodeId,
        nodes: &HashMap<egui::accesskit::NodeId, &egui::accesskit::Node>,
        names: &mut Vec<String>,
    ) {
        let node = nodes
            .get(&id)
            .unwrap_or_else(|| panic!("missing AccessKit node {id:?}"));
        if let Some(label) = node.label() {
            names.push(label.to_owned());
        }
        if let Some(value) = node.value() {
            names.push(value.to_owned());
        }
        for child in node.children() {
            visit(*child, nodes, names);
        }
    }

    let update = output
        .platform_output
        .accesskit_update
        .as_ref()
        .expect("AccessKit must produce an update when enabled");
    let root = update
        .tree
        .as_ref()
        .expect("the first AccessKit update must include a tree")
        .root;
    let nodes = update
        .nodes
        .iter()
        .map(|(id, node)| (*id, node))
        .collect::<HashMap<_, _>>();
    let mut names = Vec::new();
    visit(root, &nodes, &mut names);
    names
}

fn accesskit_bounds(output: &egui::FullOutput, label: &str) -> egui::accesskit::Rect {
    output
        .platform_output
        .accesskit_update
        .as_ref()
        .expect("AccessKit must produce an update when enabled")
        .nodes
        .iter()
        .find_map(|(_, node)| {
            (node.label() == Some(label))
                .then(|| node.bounds())
                .flatten()
        })
        .unwrap_or_else(|| panic!("expected an AccessKit node labeled `{label}` with bounds"))
}

fn accesskit_value(output: &egui::FullOutput, label: &str) -> String {
    output
        .platform_output
        .accesskit_update
        .as_ref()
        .expect("AccessKit must produce an update when enabled")
        .nodes
        .iter()
        .find_map(|(_, node)| {
            (node.label() == Some(label))
                .then(|| node.value())
                .flatten()
        })
        .unwrap_or_else(|| panic!("expected an AccessKit node labeled `{label}` with a value"))
        .to_owned()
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

fn accesskit_disabled(output: &egui::FullOutput, label: &str) -> bool {
    output
        .platform_output
        .accesskit_update
        .as_ref()
        .expect("AccessKit must produce an update when enabled")
        .nodes
        .iter()
        .find_map(|(_, node)| (node.label() == Some(label)).then(|| node.is_disabled()))
        .unwrap_or_else(|| panic!("expected an AccessKit node labeled `{label}`"))
}

fn text_position(text: &[(String, egui::Pos2)], label: &str) -> egui::Pos2 {
    text.iter()
        .find_map(|(candidate, position)| (candidate == label).then_some(*position))
        .unwrap_or_else(|| {
            let rendered = text
                .iter()
                .map(|(candidate, _)| candidate.as_str())
                .collect::<Vec<_>>();
            panic!("expected the UI to render `{label}` among {rendered:?}")
        })
}

fn ui_input(width: f32, height: f32, time: f64) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(width, height),
        )),
        time: Some(time),
        ..Default::default()
    }
}

fn ime_preedit_input(time: f64, text: &str) -> egui::RawInput {
    let mut input = ui_input(800.0, 600.0, time);
    input.events.push(egui::Event::Ime(egui::ImeEvent::Preedit {
        text: text.to_owned(),
        active_range_chars: None,
    }));
    input
}

fn ime_commit_input(time: f64, text: &str) -> egui::RawInput {
    let mut input = ui_input(800.0, 600.0, time);
    input
        .events
        .push(egui::Event::Ime(egui::ImeEvent::Commit(text.to_owned())));
    input
}

fn click_input(width: f32, height: f32, time: f64, position: egui::Pos2) -> egui::RawInput {
    let mut input = ui_input(width, height, time);
    input.events = vec![
        egui::Event::PointerMoved(position),
        egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
    ];
    input
}

fn key_press(modifiers: egui::Modifiers, key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn shortcut_input(modifiers: egui::Modifiers, key: egui::Key) -> egui::RawInput {
    egui::RawInput {
        events: vec![key_press(modifiers, key)],
        ..Default::default()
    }
}

fn repeated_shortcut_input(modifiers: egui::Modifiers, key: egui::Key) -> egui::RawInput {
    let event = key_press(modifiers, key);
    egui::RawInput {
        events: vec![event.clone(), event],
        ..Default::default()
    }
}

fn collect_shortcut_from_input(input: egui::RawInput) -> Option<FileCommand> {
    match collect_input_shortcut_from_input(input, egui::os::OperatingSystem::Nix, true, true) {
        Some(InputShortcut::File(command)) => Some(command),
        _ => None,
    }
}

fn collect_edit_shortcut_from_input(input: egui::RawInput) -> Option<EditCommand> {
    collect_edit_shortcut_from_input_with_availability(input, true, true)
}

fn collect_edit_shortcut_from_input_for_os(
    input: egui::RawInput,
    operating_system: egui::os::OperatingSystem,
) -> Option<EditCommand> {
    match collect_input_shortcut_from_input(input, operating_system, true, true) {
        Some(InputShortcut::Edit(command)) => Some(command),
        _ => None,
    }
}

fn collect_edit_shortcut_from_input_with_document_focus(
    input: egui::RawInput,
    document_shortcuts_enabled: bool,
) -> Option<EditCommand> {
    collect_edit_shortcut_from_input_with_availability(
        input,
        document_shortcuts_enabled,
        document_shortcuts_enabled,
    )
}

fn collect_edit_shortcut_from_input_with_availability(
    input: egui::RawInput,
    document_shortcuts_enabled: bool,
    go_to_line_shortcut_enabled: bool,
) -> Option<EditCommand> {
    match collect_input_shortcut_from_input(
        input,
        egui::os::OperatingSystem::Nix,
        document_shortcuts_enabled,
        go_to_line_shortcut_enabled,
    ) {
        Some(InputShortcut::Edit(command)) => Some(command),
        _ => None,
    }
}

fn collect_view_shortcut_from_input(input: egui::RawInput) -> Option<ViewCommandRequest> {
    collect_view_shortcut_from_input_with_availability(input, true)
}

fn collect_view_shortcut_from_input_with_availability(
    input: egui::RawInput,
    document_shortcuts_enabled: bool,
) -> Option<ViewCommandRequest> {
    match collect_input_shortcut_from_input(
        input,
        egui::os::OperatingSystem::Nix,
        document_shortcuts_enabled,
        document_shortcuts_enabled,
    ) {
        Some(InputShortcut::View(command)) => Some(command),
        _ => None,
    }
}

fn collect_input_shortcut_from_input(
    input: egui::RawInput,
    operating_system: egui::os::OperatingSystem,
    document_shortcuts_enabled: bool,
    go_to_line_shortcut_enabled: bool,
) -> Option<InputShortcut> {
    let context = egui::Context::default();
    context.set_os(operating_system);
    let mut app = NoterApp::default();
    let mut command = None;
    let _ = context.run_headless_ui(input, |ui| {
        command =
            app.collect_input_shortcut(ui, document_shortcuts_enabled, go_to_line_shortcut_enabled);
    });
    command
}

fn direct_origin_from_input(input: egui::RawInput, fallback: EditOrigin) -> EditOrigin {
    let context = egui::Context::default();
    let mut origin = fallback;
    let _ = context.run_headless_ui(input, |ui| origin = direct_input_origin(ui, fallback));
    origin
}

fn focus_empty_replacement_field(app: &mut NoterApp, context: &egui::Context, time: f64) {
    app.find_bar.open(true, &app.text, app.selection);
    app.find_bar.set_replacement_for_test(String::new());
    let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, time), |ui| {
        app.render_frame(ui);
    });
    let replacement_id = egui::Id::unique("noter-find-replacement");
    context.memory_mut(|memory| memory.request_focus(replacement_id));
    let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, time + 0.01), |ui| {
        app.render_frame(ui);
    });
    assert!(context.memory(|memory| memory.has_focus(replacement_id)));
}

fn show_menu_frame(
    app: &mut NoterApp,
    context: &egui::Context,
    input: egui::RawInput,
) -> egui::FullOutput {
    context.run_headless_ui(input, |ui| {
        let mut file_command = None;
        let mut edit_command = None;
        let mut view_command = None;
        app.show_menu(ui, &mut file_command, &mut edit_command, &mut view_command);
        if let Some(command) = view_command {
            app.execute_view_command(command, context);
        }
        app.apply_pending_document_view();
    })
}

fn click_menu_label(
    app: &mut NoterApp,
    context: &egui::Context,
    output: &egui::FullOutput,
    label: &str,
    viewport: egui::Vec2,
    time: f64,
) -> egui::FullOutput {
    let position = text_position(&rendered_text(output), label) + egui::vec2(4.0, 4.0);
    show_menu_frame(
        app,
        context,
        click_input(viewport.x, viewport.y, time, position),
    )
}

fn hover_menu_label(
    app: &mut NoterApp,
    context: &egui::Context,
    output: &egui::FullOutput,
    label: &str,
    viewport: egui::Vec2,
    time: f64,
) -> egui::FullOutput {
    let position = text_position(&rendered_text(output), label) + egui::vec2(4.0, 4.0);
    let mut input = ui_input(viewport.x, viewport.y, time);
    input.events.push(egui::Event::PointerMoved(position));
    show_menu_frame(app, context, input)
}

fn record_test_editor_change(app: &mut NoterApp, origin: EditOrigin) {
    let selection = Selection::caret(app.text.len());
    app.record_editor_change(EditorFrameOutcome {
        changed: true,
        selection,
        origin,
        observed_at: EditTimestamp::default(),
    });
}

fn text_mode_test_app(source: &str, selection: Selection) -> NoterApp {
    NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        selection,
        pending_selection_restore: Some(selection),
        ..NoterApp::default()
    }
}

fn show_text_test_frame(
    app: &mut NoterApp,
    context: &egui::Context,
    time: f64,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    let mut input = ui_input(800.0, 600.0, time);
    input.events = events;
    context.run_headless_ui(input, |ui| app.show_editor(ui))
}

fn document_ime_test_app(view: DocumentView) -> NoterApp {
    let source = "a\r\nbc";
    let selection = Selection::new(3, 4);
    NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        selection,
        pending_selection_restore: Some(selection),
        view,
        ..NoterApp::default()
    }
}

fn show_document_test_frame(
    app: &mut NoterApp,
    context: &egui::Context,
    time: f64,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    let mut input = ui_input(1_200.0, 760.0, time);
    input.events = events;
    context.run_headless_ui(input, |ui| app.render_frame(ui))
}

fn active_document_ime_draft(app: &NoterApp) -> Option<&str> {
    match app.view {
        DocumentView::Text => app
            .text_ime_composition
            .as_ref()
            .map(|composition| composition.draft.as_str()),
        DocumentView::Markdown => app.markdown_editor.active_ime_draft(),
    }
}

fn copied_text(output: &egui::FullOutput) -> Vec<&str> {
    output
        .platform_output
        .commands
        .iter()
        .filter_map(|command| match command {
            egui::OutputCommand::CopyText(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn active_test_recovery(path: PathBuf, message: &str) -> SaveRecovery {
    let destination_label = bounded_destination_label(&path)
        .expect("the bounded test destination should be representable");
    SaveRecovery {
        destination: path,
        destination_label,
        message: message.to_owned(),
        notice_pending: true,
    }
}

fn test_save_recovery_reservation(
    app: &mut NoterApp,
    attempt: SaveAttempt,
) -> SaveRecoveryReservation {
    app.reserve_save_recovery_slot(attempt)
        .expect("the test save should reserve a recovery slot")
}

fn record_test_unknown_save(app: &mut NoterApp, attempt: SaveAttempt, label: &str) {
    use noter::core::revision::Revision;
    use noter::core::save::{SaveStage, StorageError};

    let reservation = test_save_recovery_reservation(app, attempt);
    app.handle_save_result(
        Ok(SaveOutcome::CommitStateUnknown {
            revision: Revision::INITIAL,
            error: StorageError::new(
                SaveStage::Reconcile,
                format!("{label} destination state differs"),
            ),
            recovery_artifact: StorageError::new(
                SaveStage::Cleanup,
                format!("inspect `{label}.noter-save-recovery.tmp` before retrying"),
            ),
        }),
        reservation,
    );
}

fn arrange_pending_intent(app: &mut NoterApp, intent: PendingAbandonAction) {
    assert_eq!(
        app.lifecycle.reduce(LifecycleCommand::Request {
            intent,
            document_dirty: true,
            revision: app.document.revision(),
        }),
        LifecycleEffect::PromptDirty(intent)
    );
}

fn inspect_external_change_for_test(app: &mut NoterApp, context: &egui::Context) {
    let mut focused = egui::RawInput::default();
    focused.events.push(egui::Event::WindowFocused(true));
    let _ = context.run_headless_ui(focused, |ui| {
        app.maybe_inspect_external_change(ui.ctx());
    });
}

fn request_external_reload_for_test(app: &mut NoterApp, context: &egui::Context) {
    let effect = app
        .conflict
        .reduce(ConflictCommand::Decide(ConflictDecision::ReloadDisk));
    app.apply_conflict_effect(effect, context);
}

fn authorize_dirty_close(app: &mut NoterApp) {
    arrange_pending_intent(app, PendingAbandonAction::Quit);
    assert_eq!(
        app.lifecycle
            .reduce(LifecycleCommand::Decide(DirtyDecision::Discard)),
        LifecycleEffect::Continue(PendingAbandonAction::Quit)
    );
}

fn arrange_saving_intent(app: &mut NoterApp, intent: PendingAbandonAction) {
    arrange_pending_intent(app, intent);
    assert_eq!(
        app.lifecycle
            .reduce(LifecycleCommand::Decide(DirtyDecision::Save)),
        LifecycleEffect::StartSave
    );
}

fn app_with_dismissed_uncertain_save() -> NoterApp {
    use noter::core::revision::Revision;
    use noter::core::save::{SaveStage, StorageError};

    let mut app = NoterApp::default();
    app.document
        .replace_text("unsaved text")
        .expect("the test edit should advance the document revision");
    let reservation = test_save_recovery_reservation(
        &mut app,
        SaveAttempt::SaveAs(PathBuf::from("uncertain-save.txt")),
    );
    app.handle_save_result(
        Ok(SaveOutcome::CommitStateUnknown {
            revision: Revision::INITIAL,
            error: StorageError::new(SaveStage::Reconcile, "destination state differs"),
            recovery_artifact: StorageError::new(
                SaveStage::Cleanup,
                "inspect `.noter-save-recovery.tmp` before retrying",
            ),
        }),
        reservation,
    );
    app.error_msg = None;
    for recovery in &mut app.save_recoveries {
        recovery.notice_pending = false;
    }
    app
}

fn viewport_titles(output: &egui::FullOutput) -> Vec<String> {
    output
        .viewport_output
        .values()
        .flat_map(|viewport| viewport.commands.iter())
        .filter_map(|command| match command {
            egui::ViewportCommand::Title(title) => Some(title.clone()),
            _ => None,
        })
        .collect()
}

fn text_bounds(shape: &egui::Shape, label: &str) -> Option<egui::Rect> {
    match shape {
        egui::Shape::Text(text) if text.galley.job.text == label => {
            Some(text.visual_bounding_rect())
        }
        egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| text_bounds(shape, label)),
        _ => None,
    }
}

fn rendered_bounds(output: &egui::FullOutput, label: &str) -> egui::Rect {
    output
        .shapes
        .iter()
        .find_map(|shape| text_bounds(&shape.shape, label))
        .unwrap_or_else(|| panic!("expected the UI to render `{label}`"))
}

#[test]
fn menu_names_stay_separated_and_inside_the_narrowest_expanded_bar() {
    // The expanded bar is tightest at its own threshold width, where the
    // reserved Mode and Theme controls leave the least room for names.
    let context = egui::Context::default();
    crate::theme::configure_styles(&context);
    let names = ["File", "Edit", "View", "Help"];
    let mut expanded_widths = 0_usize;

    for width in [
        EXPANDED_TOP_CONTROLS_MIN_WIDTH,
        EXPANDED_TOP_CONTROLS_MIN_WIDTH + 40.0,
        900.0,
        1_400.0,
    ] {
        let mut app = NoterApp::default();
        let output = context.run_headless_ui(ui_input(width, 300.0, 0.0), |ui| {
            let (mut file, mut edit, mut view) = (None, None, None);
            app.show_menu(ui, &mut file, &mut edit, &mut view);
        });
        if output
            .shapes
            .iter()
            .all(|shape| text_bounds(&shape.shape, "Edit").is_none())
        {
            // Still the compact bar at this width; it shows File and More.
            continue;
        }
        expanded_widths += 1;

        let bounds = names.map(|name| rendered_bounds(&output, name));
        let controls_start = rendered_bounds(&output, "Mode").left();
        for (name, rect) in names.iter().zip(bounds) {
            assert!(
                rect.right() < controls_start,
                "`{name}` reaches {} and collides with the controls at {controls_start}",
                rect.right()
            );
        }
        for pair in bounds.windows(2) {
            assert!(
                pair[1].left() - pair[0].right() >= MENU_ITEM_SPACING,
                "menu names must keep at least {MENU_ITEM_SPACING} points of air apart"
            );
        }
    }

    assert!(
        expanded_widths > 0,
        "at least one sampled width must show the expanded menu bar"
    );
}

#[test]
fn both_document_mode_segments_share_one_width() {
    let context = egui::Context::default();
    crate::theme::configure_styles(&context);
    let mut widths = Vec::new();
    for view in [DocumentView::Text, DocumentView::Markdown] {
        let mut app = NoterApp {
            view,
            ..NoterApp::default()
        };
        let output = context.run_headless_ui(ui_input(900.0, 300.0, 0.0), |ui| {
            let (mut file, mut edit, mut view_command) = (None, None, None);
            app.show_menu(ui, &mut file, &mut edit, &mut view_command);
        });
        widths.push((
            rendered_bounds(&output, "Text"),
            rendered_bounds(&output, "Markdown"),
        ));
    }

    // The selected segment is the one that paints a background, so equal
    // label centers in both modes prove the pair does not resize.
    let (text_in_text_mode, markdown_in_text_mode) = widths[0];
    let (text_in_markdown_mode, markdown_in_markdown_mode) = widths[1];
    assert_eq!(text_in_text_mode.center(), text_in_markdown_mode.center());
    assert_eq!(
        markdown_in_text_mode.center(),
        markdown_in_markdown_mode.center()
    );
    // Equal centers alone would also hold if both segments grew with their
    // labels, so pin the step to the shared width. Glyph bearings move the
    // measured centers by a fraction of a point.
    let step = markdown_in_text_mode.center().x - text_in_text_mode.center().x;
    let expected_step = DOCUMENT_VIEW_BUTTON_WIDTH + TOP_CONTROL_SPACING;
    assert!(
        (step - expected_step).abs() < 1.0,
        "Mode segments stepped {step} apart, expected about {expected_step}; \
             a label wider than DOCUMENT_VIEW_BUTTON_WIDTH would resize its segment"
    );
}

#[test]
fn an_unchanged_window_title_is_never_resent() {
    // Every viewport command requests a repaint, so a title resent each
    // frame would keep an idle window painting at full speed.
    let mut app = NoterApp::default();
    let context = egui::Context::default();

    let first =
        context.run_headless_ui(ui_input(600.0, 400.0, 0.0), |ui| app.update_title(ui.ctx()));
    let repeat =
        context.run_headless_ui(ui_input(600.0, 400.0, 0.1), |ui| app.update_title(ui.ctx()));
    app.document
        .replace_text("unsaved text")
        .expect("the test edit should advance the document revision");
    let edited =
        context.run_headless_ui(ui_input(600.0, 400.0, 0.2), |ui| app.update_title(ui.ctx()));

    assert_eq!(viewport_titles(&first), ["Untitled - Noter"]);
    assert_eq!(viewport_titles(&repeat).len(), 0);
    assert_eq!(viewport_titles(&edited), ["Untitled* - Noter"]);
}

#[test]
fn untitled_first_frame_focuses_the_editor() {
    let mut app = NoterApp::default();
    app.request_untitled_editor_focus();
    let context = egui::Context::default();
    let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.0), |ui| app.render_frame(ui));

    assert!(context.memory(|memory| memory.has_focus(app.editor_id())));
    assert_eq!(app.pending_selection_restore, None);
}

#[test]
fn untitled_first_keystroke_does_not_require_a_pointer_click() {
    let mut app = NoterApp::default();
    app.request_untitled_editor_focus();
    let context = egui::Context::default();
    let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.0), |ui| app.render_frame(ui));
    let mut typed = ui_input(800.0, 600.0, 0.05);
    typed.events.push(egui::Event::Text("hello".to_owned()));
    let _ = context.run_headless_ui(typed, |ui| app.render_frame(ui));

    assert_eq!(app.text, "hello");
    assert!(app.document.is_dirty());
    assert_eq!(persistence_status_label(&app.document, false), "Modified");
}

#[test]
fn safety_modal_accessibility_dismissal_restores_document_focus() {
    let mut document = Document::new();
    document
        .replace_text("dirty")
        .expect("fixture edit should make the document dirty");
    let selection = Selection::caret(5);
    let mut app = NoterApp {
        text: "dirty".to_owned(),
        document,
        selection,
        pending_selection_restore: Some(selection),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    context.enable_accesskit();
    theme::configure_styles(&context);
    app.request_destructive_action(PendingAbandonAction::New, &context, None);
    let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.0), |ui| {
        app.render_frame(ui);
    });
    let modal = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.05), |ui| {
        app.render_frame(ui);
    });
    let cancel = accesskit_node_id(&modal, "Cancel");
    let mut dismiss = ui_input(1_200.0, 760.0, 0.1);
    for action in [
        egui::accesskit::Action::Focus,
        egui::accesskit::Action::Click,
    ] {
        dismiss.events.push(egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: cancel,
                data: None,
            },
        ));
    }

    let _ = context.run_headless_ui(dismiss, |ui| app.render_frame(ui));
    assert!(app.lifecycle.pending_intent().is_none());
    assert_eq!(app.pending_selection_restore, Some(selection));
    let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.2), |ui| {
        app.render_frame(ui);
    });

    assert!(context.memory(|memory| memory.has_focus(app.editor_id())));
    assert_eq!(app.selection, selection);
    assert_eq!(app.text, "dirty");
}

#[test]
fn startup_recovery_later_restores_document_focus() {
    use noter::core::recovery::{
        RecoveryDocumentId, RecoveryInstanceId, RecoverySnapshot, RecoverySnapshotParts,
        RecoveryWallTime,
    };
    use noter::core::recovery_store::{RecoveryScanDisposition, RecoveryStore};
    use noter::core::text_format::{Bom, Encoding};

    let directory = tempdir().expect("tempdir");
    let store = RecoveryStore::open(directory.path()).expect("store");
    let snapshot = RecoverySnapshot::try_new(RecoverySnapshotParts {
        document_id: RecoveryDocumentId::new([1; 16]),
        instance_id: RecoveryInstanceId::new([7; 16]),
        revision: Revision::new(1),
        created_at: RecoveryWallTime::from_unix_millis(1),
        updated_at: RecoveryWallTime::from_unix_millis(2),
        original_path: b"notes.txt".to_vec(),
        bom: Bom::Absent,
        encoding: Encoding::Utf8,
        selection: Selection::caret(0),
        content: b"recover me".to_vec(),
    })
    .expect("snapshot");
    store.persist(&snapshot).expect("persist");
    assert!(matches!(
        store.scan_startup().expect("scan")[0].disposition(),
        RecoveryScanDisposition::Offer(_)
    ));

    let mut app = NoterApp {
        crash_recovery: CrashRecoverySession::open_at(directory.path()),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    context.enable_accesskit();
    theme::configure_styles(&context);
    let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.0), |ui| {
        app.render_frame(ui);
    });
    let modal = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.05), |ui| {
        app.render_frame(ui);
    });
    let later = accesskit_node_id(&modal, "Later");
    let mut dismiss = ui_input(1_200.0, 760.0, 0.1);
    for action in [
        egui::accesskit::Action::Focus,
        egui::accesskit::Action::Click,
    ] {
        dismiss.events.push(egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: later,
                data: None,
            },
        ));
    }

    let _ = context.run_headless_ui(dismiss, |ui| app.render_frame(ui));
    assert!(app.crash_recovery.active_offer().is_none());
    assert_eq!(app.pending_selection_restore, Some(Selection::caret(0)));
    let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.2), |ui| {
        app.render_frame(ui);
    });

    assert!(context.memory(|memory| memory.has_focus(app.editor_id())));
    assert_eq!(app.text, "");
}

#[test]
fn text_input_and_custom_navigation_share_the_ordered_queue() {
    let run = |events: Vec<egui::Event>| {
        let source = "ab cd";
        let selection = Selection::caret(2);
        let mut app = NoterApp {
            text: source.to_owned(),
            document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
            selection,
            pending_selection_restore: Some(selection),
            ..NoterApp::default()
        };
        let context = egui::Context::default();
        context.set_os(egui::os::OperatingSystem::Windows);
        theme::configure_styles(&context);
        let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.0), |ui| {
            app.render_frame(ui);
        });
        let mut input = ui_input(800.0, 600.0, 0.1);
        input.events = events;
        let _ = context.run_headless_ui(input, |ui| app.render_frame(ui));
        let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.2), |ui| {
            app.render_frame(ui);
        });
        (app.text, app.selection)
    };
    let word_right = || key_press(egui::Modifiers::CTRL, egui::Key::ArrowRight);

    assert_eq!(
        run(vec![egui::Event::Text(" ".to_owned()), word_right()]),
        ("ab  cd".to_owned(), Selection::caret(4))
    );
    assert_eq!(
        run(vec![word_right(), egui::Event::Text("x".to_owned())]),
        ("ab xcd".to_owned(), Selection::caret(4))
    );
}

#[test]
fn navigation_text_and_save_keep_their_original_order() -> std::io::Result<()> {
    let directory = tempdir()?;
    let path = directory.path().join("ordered-save.txt");
    fs::write(&path, "ab cd")?;
    let selection = Selection::caret(2);
    let mut app = NoterApp {
        text: "ab cd".to_owned(),
        document: Document::from_path(&path).expect("fixture should load"),
        selection,
        pending_selection_restore: Some(selection),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    context.set_os(egui::os::OperatingSystem::Windows);
    theme::configure_styles(&context);
    let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.0), |ui| app.render_frame(ui));

    let command = egui::Modifiers {
        ctrl: true,
        command: true,
        ..egui::Modifiers::NONE
    };
    let mut input = ui_input(800.0, 600.0, 0.1);
    input.events = vec![
        key_press(egui::Modifiers::CTRL, egui::Key::ArrowRight),
        egui::Event::Text("x".to_owned()),
        key_press(command, egui::Key::S),
    ];
    let _ = context.run_headless_ui(input, |ui| app.render_frame(ui));
    assert_eq!(app.text, "ab cd");
    assert_eq!(fs::read_to_string(&path)?, "ab cd");

    let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.2), |ui| app.render_frame(ui));
    assert_eq!(app.text, "ab xcd");
    assert_eq!(fs::read_to_string(&path)?, "ab cd");

    let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.3), |ui| app.render_frame(ui));
    assert_eq!(fs::read_to_string(path)?, "ab xcd");
    assert!(!app.document.is_dirty());
    Ok(())
}

#[test]
fn navigation_text_and_mode_keep_their_original_order() {
    let selection = Selection::caret(2);
    let mut app = NoterApp {
        text: "ab cd".to_owned(),
        document: Document::from_bytes(b"ab cd").expect("fixture should load"),
        selection,
        pending_selection_restore: Some(selection),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    context.set_os(egui::os::OperatingSystem::Windows);
    theme::configure_styles(&context);
    let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.0), |ui| app.render_frame(ui));

    let mode = egui::Modifiers {
        ctrl: true,
        command: true,
        shift: true,
        ..egui::Modifiers::NONE
    };
    let mut input = ui_input(800.0, 600.0, 0.1);
    input.events = vec![
        key_press(egui::Modifiers::CTRL, egui::Key::ArrowRight),
        egui::Event::Text("x".to_owned()),
        key_press(mode, egui::Key::M),
    ];
    let _ = context.run_headless_ui(input, |ui| app.render_frame(ui));
    for time in [0.2, 0.3] {
        let _ = context.run_headless_ui(ui_input(800.0, 600.0, time), |ui| app.render_frame(ui));
    }

    assert_eq!(app.text, "ab xcd");
    assert_eq!(app.view, DocumentView::Markdown);
    assert_eq!(app.deferred_input_events.len(), 0);
}

#[test]
fn persistence_status_distinguishes_untitled_from_saved() {
    assert_eq!(persistence_status_label(&Document::new(), false), "Unsaved");

    let mut dirty = Document::new();
    dirty
        .replace_text("draft")
        .expect("fixture edit should advance the revision");
    assert_eq!(persistence_status_label(&dirty, false), "Modified");

    let directory = tempdir().expect("tempdir");
    let path = directory.path().join("notes.txt");
    fs::write(&path, "hello").expect("fixture file");
    let saved = Document::from_path(&path).expect("open fixture");
    assert_eq!(persistence_status_label(&saved, false), "Saved");
}

#[test]
fn a_fully_durable_save_shows_the_receipt_and_a_file_sync_does_not() {
    use noter::core::save::{
        ContentFingerprint, Durability, FileChangeToken, FileIdentity, FileObservation, SaveStage,
        SaveWarnings, StorageError,
    };

    let observation = FileObservation::new(
        FileIdentity::new(1, 2),
        ContentFingerprint::from_bytes(b"hello"),
        664,
        1,
        FileChangeToken::new(3, 4),
    );
    let mut app = NoterApp::default();
    let file_only = app
        .reserve_save_recovery_slot(SaveAttempt::Current(PathBuf::from("note.txt")))
        .expect("reservation");
    app.handle_save_result(
        Ok(SaveOutcome::Committed {
            revision: Revision::INITIAL,
            durability: Durability::FileSynced,
            observation,
            warnings: SaveWarnings::default(),
        }),
        file_only,
    );
    assert!(app.save_receipt.is_none());

    let synced = app
        .reserve_save_recovery_slot(SaveAttempt::Current(PathBuf::from("note.txt")))
        .expect("reservation");
    app.handle_save_result(
        Ok(SaveOutcome::Committed {
            revision: Revision::INITIAL,
            durability: Durability::FileAndDirectorySynced,
            observation,
            warnings: SaveWarnings::default(),
        }),
        synced,
    );
    let receipt = app
        .save_receipt
        .as_ref()
        .expect("file and directory sync")
        .text()
        .to_owned();
    assert!(
        receipt.starts_with("Saved 664 B, synced to disk "),
        "{receipt}"
    );
    assert!(!receipt.contains("Wrote"), "{receipt}");

    let directory = tempdir().expect("tempdir");
    let path = directory.path().join("notes.txt");
    fs::write(&path, "hello").expect("fixture");
    app.document = Document::from_path(&path).expect("open");
    assert!(matches!(
        app.persistence_text(Instant::now()),
        PersistenceText::Receipt { ref text, .. } if text == &receipt
    ));
    app.document.replace_text("edited").expect("edit");
    assert!(matches!(
        app.persistence_text(Instant::now()),
        PersistenceText::Steady("Modified")
    ));
    app.document = Document::from_path(&path).expect("reopen");
    let later = Instant::now() + crate::save_status::SAVE_RECEIPT_LIFETIME;
    assert!(matches!(
        app.persistence_text(later),
        PersistenceText::Steady("Saved")
    ));

    let warned = app
        .reserve_save_recovery_slot(SaveAttempt::Current(PathBuf::from("note.txt")))
        .expect("reservation");
    app.handle_save_result(
        Ok(SaveOutcome::Committed {
            revision: Revision::INITIAL,
            durability: Durability::FileAndDirectorySynced,
            observation,
            warnings: SaveWarnings::new(
                vec![StorageError::new(SaveStage::Cleanup, "kept a sibling")],
                Vec::new(),
            ),
        }),
        warned,
    );
    assert!(app.save_receipt.is_none());
    assert!(matches!(
        app.persistence_text(Instant::now()),
        PersistenceText::Steady("Saved")
    ));
}

#[test]
fn a_new_or_reloaded_document_does_not_keep_the_previous_receipt() {
    use noter::core::save::{
        ContentFingerprint, Durability, FileChangeToken, FileIdentity, FileObservation,
        SaveWarnings,
    };

    let observation = FileObservation::new(
        FileIdentity::new(1, 2),
        ContentFingerprint::from_bytes(b"hello"),
        664,
        1,
        FileChangeToken::new(3, 4),
    );
    let mut app = NoterApp::default();
    let synced = app
        .reserve_save_recovery_slot(SaveAttempt::Current(PathBuf::from("note.txt")))
        .expect("reservation");
    app.handle_save_result(
        Ok(SaveOutcome::Committed {
            revision: Revision::INITIAL,
            durability: Durability::FileAndDirectorySynced,
            observation,
            warnings: SaveWarnings::default(),
        }),
        synced,
    );
    assert!(app.save_receipt.is_some());
    app.start_new_document_unchecked();
    assert!(app.save_receipt.is_none());
    assert!(matches!(
        app.persistence_text(Instant::now()),
        PersistenceText::Steady("Unsaved")
    ));

    let synced = app
        .reserve_save_recovery_slot(SaveAttempt::Current(PathBuf::from("note.txt")))
        .expect("reservation");
    app.handle_save_result(
        Ok(SaveOutcome::Committed {
            revision: Revision::INITIAL,
            durability: Durability::FileAndDirectorySynced,
            observation,
            warnings: SaveWarnings::default(),
        }),
        synced,
    );
    let previous = app
        .save_receipt
        .as_ref()
        .expect("file and directory sync")
        .text()
        .to_owned();
    let directory = tempdir().expect("tempdir");
    let path = directory.path().join("other.txt");
    fs::write(&path, "hello").expect("fixture");
    app.document = Document::from_path(&path).expect("open");
    assert!(app.save_receipt.is_some());
    app.reload_current_path_unchecked();
    assert!(app.save_receipt.is_none(), "{previous}");
    assert!(matches!(
        app.persistence_text(Instant::now()),
        PersistenceText::Steady("Saved")
    ));
}

#[test]
fn the_receipt_uses_the_theme_color_and_the_same_accessible_sentence() {
    let directory = tempdir().expect("tempdir");
    let path = directory.path().join("notes.txt");
    fs::write(&path, "hello").expect("fixture");
    let sentence = "Saved 5 B, synced to disk 14:02";
    let mut app = NoterApp {
        document: Document::from_path(&path).expect("open"),
        save_receipt: Some(crate::save_status::SaveReceipt::new(
            sentence.to_owned(),
            Instant::now(),
        )),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    context.enable_accesskit();
    theme::configure_styles(&context);

    for theme in [AppTheme::Light, AppTheme::GreenScreen] {
        app.theme_prefs = theme.into_preferences();
        theme.apply(&context);
        let output = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.0), |ui| {
            app.show_status(ui);
        });
        let egui_theme = if theme == AppTheme::Light {
            egui::Theme::Light
        } else {
            egui::Theme::Dark
        };
        let expected = theme::save_receipt_color(theme, &context.style_of(egui_theme).visuals);
        let actual = output
            .shapes
            .iter()
            .find_map(|shape| text_shape_color(&shape.shape, sentence));
        assert_eq!(actual, Some(expected), "{theme:?}");
        let names = accesskit_names(&output);
        assert!(names.iter().any(|name| name == sentence), "{names:?}");
        assert!(!names.iter().any(|name| name == "Saved"), "{names:?}");
        if theme == AppTheme::GreenScreen {
            assert_eq!(expected, egui::Color32::from_rgb(174, 255, 181));
        }
    }
}

#[test]
fn launching_with_a_path_defers_recovery_offers_instead_of_discarding_them() {
    use crate::crash_recovery::CrashRecoverySession;
    use noter::core::recovery::{
        RecoveryDocumentId, RecoveryInstanceId, RecoverySnapshot, RecoverySnapshotParts,
        RecoveryWallTime,
    };
    use noter::core::recovery_store::{RecoveryScanDisposition, RecoveryStore};
    use noter::core::revision::Revision;
    use noter::core::text_format::{Bom, Encoding};

    let directory = tempdir().expect("tempdir");
    let store = RecoveryStore::open(directory.path()).expect("store");
    let snapshot = RecoverySnapshot::try_new(RecoverySnapshotParts {
        document_id: RecoveryDocumentId::new([1; 16]),
        instance_id: RecoveryInstanceId::new([7; 16]),
        revision: Revision::new(1),
        created_at: RecoveryWallTime::from_unix_millis(1),
        updated_at: RecoveryWallTime::from_unix_millis(2),
        original_path: b"notes.md".to_vec(),
        bom: Bom::Absent,
        encoding: Encoding::Utf8,
        selection: Selection::caret(0),
        content: b"keep me".to_vec(),
    })
    .expect("snapshot");
    store.persist(&snapshot).expect("persist");

    let mut app = NoterApp {
        crash_recovery: CrashRecoverySession::open_at(directory.path()),
        ..NoterApp::default()
    };
    assert!(app.crash_recovery.active_offer().is_some());
    app.crash_recovery.defer_startup_offers();

    assert!(app.crash_recovery.active_offer().is_none());
    let entries = store.scan_startup().expect("rescan");
    assert_eq!(entries.len(), 1);
    match entries[0].disposition() {
        RecoveryScanDisposition::Offer(offer) => {
            let record = store.load_record(offer.primary()).expect("load offer");
            assert_eq!(record.content(), b"keep me");
        }
        RecoveryScanDisposition::Quarantine(_) => {
            panic!("an explicit open must not delete a valid recovery record")
        }
    }
}

#[test]
fn an_update_session_names_its_window_until_the_status_closes() {
    let mut app = NoterApp {
        updates: UpdateStatusState::OpenedByLaunch,
        ..NoterApp::default()
    };
    assert_eq!(app.window_title(), "Update status - Noter");

    let context = egui::Context::default();
    // The floating status window settles its layout on the second pass.
    let _ = context.run_headless_ui(ui_input(600.0, 400.0, 0.0), |ui| app.show_updates(ui.ctx()));
    let opened = context.run_headless_ui(ui_input(600.0, 400.0, 0.05), |ui| {
        app.show_updates(ui.ctx());
    });
    let close = text_position(&rendered_text(&opened), "Close") + egui::vec2(4.0, 4.0);
    let _ = context.run_headless_ui(click_input(600.0, 400.0, 0.1, close), |ui| {
        app.show_updates(ui.ctx());
    });

    assert_eq!(app.updates, UpdateStatusState::Closed);
    assert_eq!(app.window_title(), "Untitled - Noter");
}

#[test]
fn about_action_opens_and_renders_the_window() {
    let mut app = NoterApp::default();
    app.open_about();

    assert!(app.about_open);
    let context = egui::Context::default();
    let output = context.run_headless_ui(egui::RawInput::default(), |ui| app.show_about(ui.ctx()));
    assert_ne!(output.shapes.len(), 0);
    assert_eq!(
        ABOUT_SUMMARY,
        "A focused editor for plain text and Markdown files."
    );
    assert_eq!(
        ABOUT_MARKDOWN_STATUS,
        "Markdown Mode provides a formatted, direct editing surface while keeping ordinary Markdown source authoritative on disk."
    );
    assert_eq!(
        ABOUT_PRIVACY,
        "Noter has no accounts, telemetry, or background network activity."
    );
    assert_eq!(
        ABOUT_LINK_BEHAVIOR,
        "The project link opens in your default browser."
    );
    assert_eq!(
        env!("CARGO_PKG_REPOSITORY"),
        "https://github.com/blisspixel/noter"
    );
    assert!(app.about_open);
}

#[test]
fn update_action_opens_and_renders_the_release_status() {
    let mut app = NoterApp::default();
    app.open_updates();

    assert!(app.updates.is_open());
    let context = egui::Context::default();
    context.enable_accesskit();
    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| app.show_updates(ui.ctx()));
    let output =
        context.run_headless_ui(egui::RawInput::default(), |ui| app.show_updates(ui.ctx()));
    let rendered = accesskit_labels(&output);

    for expected in ["Noter Updates", "Open Noter releases", "Close"] {
        assert!(
            rendered.iter().any(|text| text == expected),
            "expected the update dialog to render {expected:?} among {rendered:?}"
        );
    }
    assert_eq!(
        UPDATE_STATUS,
        "Noter does not check for updates in the background. Open the releases page to compare this version with published builds."
    );
    assert!(app.updates.is_open());
}

#[test]
fn identity_rotation_failure_surfaces_recovery_unavailability() {
    let directory = tempdir().expect("tempdir");
    let blocked_root = directory.path().join("blocked-recovery-root");
    std::fs::write(&blocked_root, b"not a directory").expect("blocking file");
    let mut app = NoterApp {
        crash_recovery: CrashRecoverySession::open_at(blocked_root),
        ..NoterApp::default()
    };
    assert!(app.crash_recovery.is_unavailable());
    app.error_msg = None;

    app.begin_fresh_recovery_identity();

    let message = app
        .recovery_off
        .message
        .as_deref()
        .expect("the unavailability is shown");
    assert!(
        message.starts_with("Recovery is off for this session:"),
        "{message}"
    );
    assert!(
        message.contains("Choose a private directory on a persistent local filesystem"),
        "{message}"
    );
    assert!(app.error_msg.is_none());
}

#[test]
fn help_menu_actions_open_their_dialogs_from_pointer_clicks() {
    let mut app = NoterApp::default();
    let context = egui::Context::default();
    let initial = context.run_headless_ui(ui_input(600.0, 300.0, 0.0), |ui| app.show_help_menu(ui));
    let text = rendered_text(&initial);
    let updates = text_position(&text, "Check for Updates...") + egui::vec2(4.0, 4.0);
    let about = text_position(&text, "About Noter") + egui::vec2(4.0, 4.0);

    let _ = context.run_headless_ui(click_input(600.0, 300.0, 0.1, updates), |ui| {
        app.show_help_menu(ui);
    });
    assert!(app.updates.is_open());
    assert!(!app.about_open);

    let _ = context.run_headless_ui(click_input(600.0, 300.0, 0.2, about), |ui| {
        app.show_help_menu(ui);
    });
    assert!(app.updates.is_open());
    assert!(app.about_open);
}

#[test]
fn dialog_state_closes_for_either_native_or_button_request() {
    assert!(dialog_remains_open(true, false));
    assert!(!dialog_remains_open(false, false));
    assert!(!dialog_remains_open(true, true));
    assert!(!dialog_remains_open(false, true));
}

#[test]
fn paste_events_are_explicit_and_other_direct_input_keeps_its_surface() {
    let mut paste = egui::RawInput::default();
    paste.events.push(egui::Event::Paste("content".to_owned()));
    assert_eq!(
        direct_origin_from_input(paste, EditOrigin::TextInput),
        EditOrigin::Paste
    );

    let mut text = egui::RawInput::default();
    text.events.push(egui::Event::Text("x".to_owned()));
    assert_eq!(
        direct_origin_from_input(text, EditOrigin::MarkdownInput),
        EditOrigin::MarkdownInput
    );
}

#[test]
fn status_position_handles_unicode_and_every_supported_line_ending() {
    let source = "a\r\né\rb\nc";
    for (position, expected) in [
        (0, (1, 1)),
        (1, (1, 2)),
        (3, (2, 1)),
        (4, (2, 1)),
        (5, (2, 2)),
        (6, (3, 1)),
        (8, (4, 1)),
        (9, (4, 2)),
        (usize::MAX, (4, 2)),
    ] {
        assert_eq!(caret_line_column(source, position), expected);
    }
    assert_eq!(selected_character_count(source, Selection::new(8, 3)), 4);
    assert_eq!(selected_character_count(source, Selection::new(4, 5)), 0);
}

#[test]
fn status_analysis_is_cached_by_document_revision_and_selection() {
    use std::cell::Cell;

    let mut app = NoterApp {
        text: "one\ntwo".to_owned(),
        selection: Selection::caret(3),
        ..NoterApp::default()
    };
    app.document
        .replace_text(&app.text)
        .expect("fixture text should become authoritative");
    let calls = Cell::new(0_usize);
    let analyze = |_: &str, _: Selection| {
        calls.set(calls.get() + 1);
        StatusSnapshot {
            line: calls.get(),
            column: 1,
            selected_characters: 0,
        }
    };

    assert_eq!(app.status_snapshot_with(analyze).line, 1);
    assert_eq!(app.status_snapshot_with(analyze).line, 1);
    assert_eq!(calls.get(), 1);

    app.selection = Selection::new(0, 3);
    assert_eq!(app.status_snapshot_with(analyze).line, 2);
    app.text.push('!');
    app.document
        .replace_text(&app.text)
        .expect("fixture edit should advance its revision");
    assert_eq!(app.status_snapshot_with(analyze).line, 3);
    app.advance_document_editor();
    assert_eq!(app.status_snapshot_with(analyze).line, 4);
    assert_eq!(calls.get(), 4);
}

#[test]
fn status_bar_shows_document_and_selection_word_counts_in_text_and_markdown_modes() {
    let source = "# Heading\n\nHello 世界 world";
    let mut app = NoterApp {
        text: source.to_owned(),
        selection: Selection::caret(0),
        view: DocumentView::Markdown,
        ..NoterApp::default()
    };
    app.document
        .replace_text(&app.text)
        .expect("fixture text should become authoritative");
    let context = egui::Context::default();
    theme::configure_styles(&context);

    let output = context.run_headless_ui(ui_input(960.0, 600.0, 0.0), |ui| app.render_frame(ui));
    let strings: Vec<String> = rendered_text(&output).into_iter().map(|(t, _)| t).collect();
    assert!(
        strings.iter().any(|s| s == "5 words"),
        "Markdown Mode status bar should count exact source words (5 words), got {strings:?}"
    );

    let sel_start = source.find("Hello").expect("Hello offset");
    app.view = DocumentView::Text;
    app.selection = Selection::new(sel_start, source.len());
    let output_sel =
        context.run_headless_ui(ui_input(960.0, 600.0, 0.1), |ui| app.render_frame(ui));
    let sel_strings: Vec<String> = rendered_text(&output_sel)
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    assert!(
        sel_strings.iter().any(|s| s == "4 of 5 words"),
        "status bar should show selection word count `4 of 5 words`, got {sel_strings:?}"
    );
}

#[test]
fn uax29_word_navigation_and_count_match_across_nfc_and_nfd_in_gui() {
    for (source, first_word_len) in [
        ("café don't", "café".len()),
        ("cafe\u{0301} don't", "cafe\u{0301}".len()),
    ] {
        let mut app = NoterApp {
            text: source.to_owned(),
            document: Document::from_bytes(source.as_bytes()).expect("fixture loads"),
            selection: Selection::caret(0),
            pending_selection_restore: Some(Selection::caret(0)),
            ..NoterApp::default()
        };
        let context = egui::Context::default();
        context.set_os(egui::os::OperatingSystem::Windows);
        theme::configure_styles(&context);

        let initial = context.run_headless_ui(ui_input(960.0, 600.0, 0.0), |ui| {
            app.render_frame(ui);
        });
        let strings: Vec<String> = rendered_text(&initial)
            .into_iter()
            .map(|(t, _)| t)
            .collect();
        assert!(
            strings.iter().any(|s| s == "2 words"),
            "expected `2 words` for {source:?}, got {strings:?}"
        );

        // Ctrl+Right across first word, then space, then contraction "don't", then Ctrl+Left.
        for (time, expected_caret) in [
            (0.1, first_word_len),
            (0.2, first_word_len + 1),
            (0.3, source.len()),
        ] {
            let mut input = ui_input(960.0, 600.0, time);
            input.events = vec![key_press(egui::Modifiers::CTRL, egui::Key::ArrowRight)];
            let _ = context.run_headless_ui(input, |ui| app.render_frame(ui));
            assert_eq!(
                app.selection,
                Selection::caret(expected_caret),
                "Ctrl+Right caret mismatch at {time} for {source:?}"
            );
        }

        let mut back_input = ui_input(960.0, 600.0, 0.4);
        back_input.events = vec![key_press(egui::Modifiers::CTRL, egui::Key::ArrowLeft)];
        let _ = context.run_headless_ui(back_input, |ui| app.render_frame(ui));
        assert_eq!(app.selection, Selection::caret(first_word_len + 1));

        // Insert at the end of "café " without normalizing existing bytes, then Undo.
        let mut edit_input = ui_input(960.0, 600.0, 0.5);
        edit_input.events = vec![egui::Event::Text("!".to_owned())];
        let _ = context.run_headless_ui(edit_input, |ui| app.render_frame(ui));
        assert!(app.text.starts_with(&source[..first_word_len]));
        assert_eq!(app.document.to_bytes(), app.text.as_bytes());

        let windows_command = egui::Modifiers {
            ctrl: true,
            command: true,
            ..egui::Modifiers::NONE
        };
        let mut undo_input = ui_input(960.0, 600.0, 0.6);
        undo_input.events = vec![key_press(windows_command, egui::Key::Z)];
        let _ = context.run_headless_ui(undo_input, |ui| app.render_frame(ui));
        assert_eq!(app.text, source);
        assert_eq!(app.document.to_bytes(), source.as_bytes());
    }
}

#[test]
fn status_bar_reflects_editor_caret_in_same_render_frame() {
    let mut app = NoterApp {
        text: "Hello\nWorld".to_owned(),
        selection: Selection::caret(0),
        ..NoterApp::default()
    };
    app.document
        .replace_text(&app.text)
        .expect("fixture text should become authoritative");
    let context = egui::Context::default();
    theme::configure_styles(&context);

    let output = context.run_headless_ui(ui_input(800.0, 600.0, 0.0), |ui| app.render_frame(ui));
    let strings: Vec<String> = rendered_text(&output).into_iter().map(|(t, _)| t).collect();
    assert!(
        strings.iter().any(|s| s.contains("Ln 1, Col 1")),
        "status bar should show initial Ln 1, Col 1, got {strings:?}"
    );

    app.selection = Selection::caret(6);
    let output2 = context.run_headless_ui(ui_input(800.0, 600.0, 0.1), |ui| app.render_frame(ui));
    let strings2: Vec<String> = rendered_text(&output2)
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    assert!(
        strings2.iter().any(|s| s.contains("Ln 2, Col 1")),
        "status bar must immediately reflect Ln 2, Col 1 in the same frame without lag, got {strings2:?}"
    );
}

#[test]
fn save_as_shortcut_is_checked_before_the_less_specific_save_shortcut() {
    let modifiers = egui::Modifiers {
        ctrl: true,
        shift: true,
        command: true,
        ..egui::Modifiers::NONE
    };

    assert!(matches!(
        collect_shortcut_from_input(shortcut_input(modifiers, egui::Key::S)),
        Some(FileCommand::SaveAs)
    ));
}

#[test]
fn file_shortcuts_accept_the_platform_command_modifier() {
    let modifiers = egui::Modifiers {
        mac_cmd: true,
        command: true,
        ..egui::Modifiers::NONE
    };

    assert!(matches!(
        collect_shortcut_from_input(shortcut_input(modifiers, egui::Key::S)),
        Some(FileCommand::Save)
    ));
}

#[test]
fn file_shortcut_labels_are_platform_correct() {
    let shortcuts = [
        FileCommand::New,
        FileCommand::Open,
        FileCommand::Save,
        FileCommand::SaveAs,
    ]
    .map(|command| {
        command
            .shortcut()
            .expect("each tested file command should have a shortcut")
    });

    assert_eq!(
        shortcuts.map(|shortcut| shortcut.format(&egui::ModifierNames::NAMES, false)),
        ["Ctrl+N", "Ctrl+O", "Ctrl+S", "Ctrl+Shift+S"]
    );
    assert_eq!(
        shortcuts.map(|shortcut| shortcut.format(&egui::ModifierNames::NAMES, true)),
        ["Cmd+N", "Cmd+O", "Cmd+S", "Shift+Cmd+S"]
    );
}

#[test]
fn rendered_file_menu_contains_every_platform_shortcut() {
    for operating_system in [
        egui::os::OperatingSystem::Windows,
        egui::os::OperatingSystem::Mac,
    ] {
        let context = egui::Context::default();
        context.set_os(operating_system);
        let mut command = None;
        let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
            ui.set_width(320.0);
            NoterApp::default().show_file_menu(ui, &mut command);
        });
        let labels = rendered_text(&output)
            .into_iter()
            .map(|(label, _)| label)
            .collect::<Vec<_>>();
        assert!(labels.contains(&"Reload from Disk".to_owned()));

        for file_command in [
            FileCommand::New,
            FileCommand::Open,
            FileCommand::Save,
            FileCommand::SaveAs,
        ] {
            let shortcut = file_command
                .shortcut()
                .expect("each rendered file command should have a shortcut");
            let expected = context.format_shortcut(&shortcut);
            assert!(
                labels.contains(&expected),
                "missing {expected:?} from {operating_system:?} menu labels {labels:?}"
            );
        }
        assert!(command.is_none());
    }
}

#[test]
fn menu_items_maintain_minimum_gap_between_label_and_shortcut() {
    let context = egui::Context::default();
    context.set_os(egui::os::OperatingSystem::Nix);
    let mut command = None;
    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        NoterApp::default().show_file_menu(ui, &mut command);
    });

    let mut rects = Vec::new();
    for shape in &output.shapes {
        collect_text_shapes_with_rect(&shape.shape, &mut rects);
    }

    let save_as = rects
        .iter()
        .find(|(text, _)| text == FileCommand::SaveAs.label())
        .expect("menu contains Save As...");
    let save_as_shortcut = rects
        .iter()
        .find(|(text, _)| text == "Ctrl+Shift+S")
        .expect("menu contains Ctrl+Shift+S");

    assert!(
        save_as_shortcut.1.min.x - save_as.1.max.x >= MENU_SHORTCUT_GAP * 2.0,
        "gap between label and shortcut should be at least {} pt, got {}",
        MENU_SHORTCUT_GAP * 2.0,
        save_as_shortcut.1.min.x - save_as.1.max.x
    );
}

#[test]
fn reload_menu_state_matches_document_path_semantics() -> Result<(), Box<dyn std::error::Error>> {
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut command = None;
    let untitled = NoterApp::default();
    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        untitled.show_file_menu(ui, &mut command);
    });

    assert!(!untitled.file_command_enabled(FileCommand::Reload));
    assert!(accesskit_disabled(&output, "Reload from Disk"));
    assert!(command.is_none());

    let directory = tempdir()?;
    let path = directory.path().join("saved.txt");
    fs::write(&path, b"saved")?;
    let saved = NoterApp {
        text: "saved".to_owned(),
        document: Document::from_path(&path)?,
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    context.enable_accesskit();
    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        saved.show_file_menu(ui, &mut command);
    });

    assert!(saved.file_command_enabled(FileCommand::Reload));
    assert!(!accesskit_disabled(&output, "Reload from Disk"));
    Ok(())
}

#[test]
fn error_banner_uses_each_standard_themes_contrast_safe_error_color() {
    for app_theme in [AppTheme::Light, AppTheme::Dark] {
        let context = egui::Context::default();
        theme::configure_styles(&context);
        app_theme.apply(&context);
        let egui_theme = match app_theme {
            AppTheme::Light => egui::Theme::Light,
            AppTheme::Dark => egui::Theme::Dark,
            _ => unreachable!("the test covers standard themes only"),
        };
        let expected = context.style_of(egui_theme).visuals.error_fg_color;
        let mut app = NoterApp {
            error_msg: Some("visible failure".to_owned()),
            ..NoterApp::default()
        };

        let output = context.run_headless_ui(egui::RawInput::default(), |ui| app.show_error(ui));
        let actual = output
            .shapes
            .iter()
            .find_map(|shape| text_shape_color(&shape.shape, "Error: visible failure"));

        assert_eq!(actual, Some(expected));
    }
}

#[test]
fn a_long_save_follow_up_wraps_and_keeps_dismiss_in_the_window() {
    let notice = format!(
        "Saved. Follow-up: {}",
        "inspect the retained sibling before removal ".repeat(8)
    );
    let mut app = NoterApp {
        save_follow_up: Some(notice.clone()),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    // The panel learns its wrapped height from the first paint.
    let _ = context.run_headless_ui(ui_input(420.0, 280.0, 0.0), |ui| {
        app.show_save_follow_up(ui);
    });
    let output = context.run_headless_ui(ui_input(420.0, 280.0, 0.1), |ui| {
        app.show_save_follow_up(ui);
    });
    let text = rendered_text(&output);
    let dismiss = text_position(&text, "Dismiss");
    assert!(
        (0.0..420.0).contains(&dismiss.x) && (0.0..280.0).contains(&dismiss.y),
        "Dismiss must stay inside the window, at {dismiss:?}"
    );
    let rows = galley_rows(&output, "Saved. Follow-up:");
    assert!(rows.len() > 1, "the note wraps: {rows:?}");
    assert_eq!(rows.concat(), notice);
    for pair in rows.windows(2) {
        assert!(
            pair[0].ends_with(' ') || pair[1].starts_with(' '),
            "wrap must break at a space: {rows:?}"
        );
    }
    let message_y = text
        .iter()
        .find(|(value, _)| value.starts_with("Saved. Follow-up:"))
        .map(|(_, position)| position.y)
        .expect("the follow-up is drawn");
    assert!(
        dismiss.y > message_y,
        "Dismiss stays under the wrapped note"
    );
    assert!(text.iter().all(|(value, _)| !value.starts_with("Error:")));

    let _ = context.run_headless_ui(click_input(420.0, 280.0, 1.0, dismiss), |ui| {
        app.show_save_follow_up(ui);
    });
    assert!(app.save_follow_up.is_none());
}

#[test]
fn recovery_off_wraps_until_dismiss_and_does_not_block_close() {
    let directory = tempdir().expect("tempdir");
    let blocked = directory.path().join("blocked-recovery-root");
    std::fs::write(&blocked, b"not a directory").expect("blocking file");
    let mut app = NoterApp {
        crash_recovery: CrashRecoverySession::open_at(&blocked),
        ..NoterApp::default()
    };
    app.surface_recovery_unavailable();
    assert!(app.crash_recovery.is_unavailable());
    assert!(app.error_msg.is_none());

    let context = egui::Context::default();
    app.request_close(&context);
    assert!(
        app.lifecycle.close_authorized(app.document.revision()),
        "recovery being off is not unsaved work"
    );

    let _ = context.run_headless_ui(ui_input(420.0, 280.0, 0.0), |ui| {
        app.show_recovery_unavailable(ui);
    });
    let output = context.run_headless_ui(ui_input(420.0, 280.0, 0.1), |ui| {
        app.show_recovery_unavailable(ui);
    });
    let rows = galley_rows(&output, "Recovery is off");
    let flat = rows.concat();
    let reason_at = flat.find("os error").expect("the refusal reason");
    let step_at = flat.find("Choose a private").expect("the next step");
    assert!(reason_at < step_at, "{flat}");
    assert!(rows.len() > 1, "the note wraps: {rows:?}");
    for pair in rows.windows(2) {
        assert!(
            pair[0].ends_with(' ') || pair[1].starts_with(' '),
            "wrap must break at a space: {rows:?}"
        );
    }
    assert!(
        rendered_text(&output)
            .iter()
            .all(|(value, _)| !value.starts_with("Error:"))
    );
    let dismiss = text_position(&rendered_text(&output), "Dismiss");
    assert!(
        (0.0..420.0).contains(&dismiss.x) && (0.0..280.0).contains(&dismiss.y),
        "Dismiss must stay inside the window, at {dismiss:?}"
    );

    let _ = context.run_headless_ui(click_input(420.0, 280.0, 0.2, dismiss), |ui| {
        app.show_recovery_unavailable(ui);
    });
    assert!(app.recovery_off.message.is_none());
    assert!(app.recovery_off.dismissed);
    assert!(app.crash_recovery.is_unavailable());
    assert!(app.error_msg.is_none());
}

#[test]
fn undo_and_redo_shortcuts_accept_platform_command_conventions() {
    let windows_command = egui::Modifiers {
        ctrl: true,
        command: true,
        ..egui::Modifiers::NONE
    };
    let mac_command = egui::Modifiers {
        mac_cmd: true,
        command: true,
        ..egui::Modifiers::NONE
    };

    assert_eq!(
        collect_edit_shortcut_from_input_for_os(
            shortcut_input(windows_command, egui::Key::Z),
            egui::os::OperatingSystem::Windows,
        ),
        Some(EditCommand::Undo)
    );
    assert_eq!(
        collect_edit_shortcut_from_input_for_os(
            shortcut_input(windows_command, egui::Key::Y),
            egui::os::OperatingSystem::Windows,
        ),
        Some(EditCommand::Redo)
    );
    assert_eq!(
        collect_edit_shortcut_from_input_for_os(
            shortcut_input(windows_command.plus(egui::Modifiers::SHIFT), egui::Key::Z,),
            egui::os::OperatingSystem::Windows,
        ),
        Some(EditCommand::Redo)
    );
    assert_eq!(
        collect_edit_shortcut_from_input_for_os(
            shortcut_input(mac_command, egui::Key::Z),
            egui::os::OperatingSystem::Mac,
        ),
        Some(EditCommand::Undo)
    );
    assert_eq!(
        collect_edit_shortcut_from_input_for_os(
            shortcut_input(mac_command.plus(egui::Modifiers::SHIFT), egui::Key::Z),
            egui::os::OperatingSystem::Mac,
        ),
        Some(EditCommand::Redo)
    );
}

#[test]
fn select_all_remains_global_when_go_to_line_is_unavailable() {
    let command = egui::Modifiers {
        ctrl: true,
        command: true,
        ..egui::Modifiers::NONE
    };

    assert_eq!(
        collect_edit_shortcut_from_input(shortcut_input(command, egui::Key::A)),
        Some(EditCommand::SelectAll)
    );
    assert_eq!(
        collect_edit_shortcut_from_input(shortcut_input(egui::Modifiers::CTRL, egui::Key::G,)),
        Some(EditCommand::GoToLine)
    );
    assert_eq!(
        collect_edit_shortcut_from_input_with_availability(
            shortcut_input(command, egui::Key::A),
            true,
            false,
        ),
        Some(EditCommand::SelectAll)
    );
    assert_eq!(
        collect_edit_shortcut_from_input_with_availability(
            shortcut_input(egui::Modifiers::CTRL, egui::Key::G),
            true,
            false,
        ),
        None
    );
}

#[test]
fn wrap_and_mode_shortcuts_are_document_gated() {
    let wrap = egui::Modifiers {
        alt: true,
        ..egui::Modifiers::NONE
    };
    let mode = egui::Modifiers {
        ctrl: true,
        command: true,
        shift: true,
        ..egui::Modifiers::NONE
    };

    assert_eq!(
        collect_view_shortcut_from_input(shortcut_input(wrap, egui::Key::Z)),
        Some(ViewCommandRequest::preserve_control(
            ViewCommand::ToggleWordWrap
        ))
    );
    assert_eq!(
        collect_view_shortcut_from_input(shortcut_input(mode, egui::Key::M)),
        Some(ViewCommandRequest::preserve_control(
            ViewCommand::ToggleDocumentView
        ))
    );
    assert_eq!(
        collect_view_shortcut_from_input_with_availability(
            shortcut_input(wrap, egui::Key::Z),
            false
        ),
        None
    );
    assert_eq!(
        collect_view_shortcut_from_input_with_availability(
            shortcut_input(mode, egui::Key::M),
            false
        ),
        None
    );
}

#[test]
fn repeated_view_shortcuts_execute_once_per_input_event() {
    let wrap = egui::Modifiers {
        alt: true,
        ..egui::Modifiers::NONE
    };
    let mode = egui::Modifiers {
        ctrl: true,
        command: true,
        shift: true,
        ..egui::Modifiers::NONE
    };
    let context = egui::Context::default();
    let mut app = NoterApp::default();
    let initially_wrapped = app.text_wrap.is_wrapped();
    let collect_next = |app: &mut NoterApp, input: egui::RawInput| {
        let mut command = None;
        let _ = context.run_headless_ui(input, |ui| {
            app.restore_deferred_input(ui);
            command = app.collect_input_shortcut(ui, true, true);
        });
        command
    };

    for input in [
        repeated_shortcut_input(wrap, egui::Key::Z),
        egui::RawInput::default(),
    ] {
        let Some(InputShortcut::View(command)) = collect_next(&mut app, input) else {
            panic!("each Wrap event should produce one command");
        };
        app.execute_view_command(command, &context);
    }
    assert_eq!(app.text_wrap.is_wrapped(), initially_wrapped);

    for input in [
        repeated_shortcut_input(mode, egui::Key::M),
        egui::RawInput::default(),
    ] {
        let Some(InputShortcut::View(command)) = collect_next(&mut app, input) else {
            panic!("each Mode event should produce one command");
        };
        app.execute_view_command(command, &context);
        app.apply_pending_document_view();
    }
    assert_eq!(app.view, DocumentView::Text);
}

#[test]
fn mode_shortcuts_serialize_with_enter_in_both_editor_directions() {
    let mode_modifiers = egui::Modifiers {
        ctrl: true,
        command: true,
        shift: true,
        ..egui::Modifiers::NONE
    };
    let run = |start_view: DocumentView, events: Vec<egui::Event>| {
        let source = "- item";
        let selection = Selection::caret(source.len());
        let mut app = NoterApp {
            text: source.to_owned(),
            document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
            selection,
            pending_selection_restore: Some(selection),
            view: start_view,
            ..NoterApp::default()
        };
        let context = egui::Context::default();
        theme::configure_styles(&context);
        let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.0), |ui| {
            app.render_frame(ui);
        });
        let mut input = ui_input(1_200.0, 760.0, 0.1);
        input.events = events;
        let _ = context.run_headless_ui(input, |ui| app.render_frame(ui));
        for (step, time) in [0.2, 0.3, 0.4].into_iter().enumerate() {
            let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, time), |ui| {
                app.render_frame(ui);
            });
            assert!(
                step < 2
                    || (app.deferred_input_events.is_empty()
                        && !app.markdown_editor.has_deferred_input()),
                "serialized input should drain within the bounded follow-up frames"
            );
        }
        (app.view, app.text)
    };
    let mode = || key_press(mode_modifiers, egui::Key::M);
    let enter = || key_press(egui::Modifiers::NONE, egui::Key::Enter);
    let default_ending = noter::core::line_endings::LineEnding::platform_default().as_str();

    assert_eq!(
        run(DocumentView::Markdown, vec![mode(), enter()]),
        (DocumentView::Text, format!("- item{default_ending}"))
    );
    assert_eq!(
        run(DocumentView::Markdown, vec![enter(), mode()]),
        (DocumentView::Text, format!("- item{default_ending}- "))
    );
    assert_eq!(
        run(DocumentView::Text, vec![mode(), enter()]),
        (DocumentView::Markdown, format!("- item{default_ending}- "))
    );
    assert_eq!(
        run(DocumentView::Text, vec![enter(), mode()]),
        (DocumentView::Markdown, format!("- item{default_ending}"))
    );
}

#[test]
fn markdown_text_format_and_mode_shortcuts_share_one_ordered_queue() {
    let source = "ab";
    let selection = Selection::caret(1);
    let mut app = NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        selection,
        pending_selection_restore: Some(selection),
        view: DocumentView::Markdown,
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    theme::configure_styles(&context);
    let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.0), |ui| {
        app.render_frame(ui);
    });
    let command = egui::Modifiers {
        ctrl: true,
        command: true,
        ..egui::Modifiers::NONE
    };
    let mode = command.plus(egui::Modifiers::SHIFT);
    let mut input = ui_input(1_200.0, 760.0, 0.1);
    input.events = vec![
        egui::Event::Text("x".to_owned()),
        key_press(command, egui::Key::B),
        key_press(mode, egui::Key::M),
    ];
    let _ = context.run_headless_ui(input, |ui| app.render_frame(ui));
    for time in [0.2, 0.3, 0.4] {
        let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, time), |ui| {
            app.render_frame(ui);
        });
    }

    assert_eq!(app.view, DocumentView::Text);
    assert_eq!(app.text, "axb");
    assert_eq!(app.deferred_input_events.len(), 0);
    assert!(!app.markdown_editor.has_deferred_input());
}

#[test]
fn destructive_prompt_discards_trailing_input_and_blocks_editor_mutation() {
    let mut document = Document::new();
    document
        .replace_text("dirty")
        .expect("fixture edit should make the document dirty");
    let selection = Selection::caret(5);
    let mut app = NoterApp {
        text: "dirty".to_owned(),
        document,
        selection,
        pending_selection_restore: Some(selection),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    theme::configure_styles(&context);
    let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.0), |ui| {
        app.render_frame(ui);
    });
    let command = egui::Modifiers {
        ctrl: true,
        command: true,
        ..egui::Modifiers::NONE
    };
    let mut request_new = ui_input(1_200.0, 760.0, 0.1);
    request_new.events = vec![
        key_press(command, egui::Key::N),
        egui::Event::Text("x".to_owned()),
    ];
    let _ = context.run_headless_ui(request_new, |ui| app.render_frame(ui));

    assert_eq!(
        app.lifecycle.pending_intent(),
        Some(PendingAbandonAction::New)
    );
    assert_eq!(app.text, "dirty");
    assert_eq!(String::from(app.document.rope()), "dirty");
    assert_eq!(app.deferred_input_events.len(), 0);

    let mut typed_behind_modal = ui_input(1_200.0, 760.0, 0.2);
    typed_behind_modal.events = vec![egui::Event::Text("y".to_owned())];
    let _ = context.run_headless_ui(typed_behind_modal, |ui| app.render_frame(ui));
    assert_eq!(app.text, "dirty");
    assert_eq!(String::from(app.document.rope()), "dirty");

    app.cancel_pending_abandon();
    let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.3), |ui| {
        app.render_frame(ui);
    });
    assert_eq!(app.text, "dirty");
    assert!(app.lifecycle.pending_intent().is_none());
}

#[test]
fn closing_blocking_modal_replays_ordered_document_input_suffix() {
    let cases = [
        ("text", egui::Event::Text("x".to_owned()), "dirtyx"),
        ("paste", egui::Event::Paste("P".to_owned()), "dirtyP"),
        (
            "IME commit",
            egui::Event::Ime(egui::ImeEvent::Commit("漢".to_owned())),
            "dirty漢",
        ),
        (
            "pressed key",
            key_press(egui::Modifiers::NONE, egui::Key::Backspace),
            "dirt",
        ),
    ];

    for (label, event, expected) in cases {
        let mut document = Document::new();
        document
            .replace_text("dirty")
            .expect("fixture edit should make the document dirty");
        let selection = Selection::caret(5);
        let mut app = NoterApp {
            text: "dirty".to_owned(),
            document,
            selection,
            pending_selection_restore: Some(selection),
            ..NoterApp::default()
        };
        let context = egui::Context::default();
        theme::configure_styles(&context);
        let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.0), |ui| {
            app.render_frame(ui);
        });
        app.request_destructive_action(PendingAbandonAction::New, &context, None);
        let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.05), |ui| {
            app.render_frame(ui);
        });

        let mut close_then_edit = ui_input(1_200.0, 760.0, 0.1);
        close_then_edit.events = vec![
            egui::Event::Text("blocked".to_owned()),
            key_press(egui::Modifiers::NONE, egui::Key::Escape),
            event,
        ];
        let _ = context.run_headless_ui(close_then_edit, |ui| app.render_frame(ui));

        assert!(app.lifecycle.pending_intent().is_none(), "{label}");
        assert_eq!(app.text, "dirty", "{label}");
        assert!(!app.deferred_input_events.is_empty(), "{label}");
        let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.2), |ui| {
            app.render_frame(ui);
        });

        assert_eq!(app.text, expected, "{label}");
        assert_eq!(String::from(app.document.rope()), expected, "{label}");
        assert!(app.document.is_dirty(), "{label}");
        assert!(app.deferred_input_events.is_empty(), "{label}");
        assert!(app.deferred_blocking_modal_events.is_empty(), "{label}");
    }
}

#[test]
fn go_to_line_close_preserves_ordered_document_input_suffix() {
    let cases = [
        ("text", egui::Event::Text("x".to_owned()), "dirtyx"),
        ("paste", egui::Event::Paste("P".to_owned()), "dirtyP"),
        (
            "IME commit",
            egui::Event::Ime(egui::ImeEvent::Commit("漢".to_owned())),
            "dirty漢",
        ),
        (
            "pressed key",
            key_press(egui::Modifiers::NONE, egui::Key::Backspace),
            "dirt",
        ),
    ];

    for (label, event, expected) in cases {
        let source = "dirty";
        let selection = Selection::caret(source.len());
        let mut app = NoterApp {
            text: source.to_owned(),
            document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
            selection,
            pending_selection_restore: Some(selection),
            ..NoterApp::default()
        };
        let context = egui::Context::default();
        theme::configure_styles(&context);
        let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.0), |ui| {
            app.render_frame(ui);
        });
        app.go_to_line.open(1);
        let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.05), |ui| {
            app.render_frame(ui);
        });
        assert!(app.go_to_line.owns_text_focus(&context), "{label}");

        let mut close_then_edit = ui_input(1_200.0, 760.0, 0.1);
        close_then_edit.events = vec![
            egui::Event::Text("9".to_owned()),
            key_press(egui::Modifiers::NONE, egui::Key::Escape),
            event,
        ];
        let _ = context.run_headless_ui(close_then_edit, |ui| app.render_frame(ui));

        assert!(app.go_to_line.is_open(), "{label}");
        assert_eq!(app.text, source, "{label}");
        let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.15), |ui| {
            app.render_frame(ui);
        });

        assert!(!app.go_to_line.is_open(), "{label}");
        assert_eq!(app.text, source, "{label}");
        assert!(!app.deferred_input_events.is_empty(), "{label}");
        let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.2), |ui| {
            app.render_frame(ui);
        });

        assert_eq!(app.text, expected, "{label}");
        assert_eq!(String::from(app.document.rope()), expected, "{label}");
        assert!(app.document.is_dirty(), "{label}");
        assert!(
            context.memory(|memory| memory.has_focus(app.editor_id())),
            "{label}"
        );
    }
}

#[test]
fn go_to_line_enter_owns_its_prefix_and_defers_document_suffix() {
    let cases = [
        ("text", egui::Event::Text("x".to_owned()), "one\nxtwo"),
        ("paste", egui::Event::Paste("P".to_owned()), "one\nPtwo"),
        (
            "IME commit",
            egui::Event::Ime(egui::ImeEvent::Commit("漢".to_owned())),
            "one\n漢two",
        ),
        (
            "pressed key",
            key_press(egui::Modifiers::NONE, egui::Key::Backspace),
            "onetwo",
        ),
    ];
    let command = egui::Modifiers {
        ctrl: true,
        command: true,
        ..egui::Modifiers::NONE
    };

    for (label, event, expected) in cases {
        let source = "one\ntwo";
        let mut app = NoterApp {
            text: source.to_owned(),
            document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
            selection: Selection::caret(0),
            pending_selection_restore: Some(Selection::caret(0)),
            ..NoterApp::default()
        };
        let context = egui::Context::default();
        theme::configure_styles(&context);
        let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.0), |ui| {
            app.render_frame(ui);
        });
        app.go_to_line.open(2);
        let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.05), |ui| {
            app.render_frame(ui);
        });

        let mut navigate_then_edit = ui_input(1_200.0, 760.0, 0.1);
        navigate_then_edit.events = vec![
            key_press(command, egui::Key::A),
            egui::Event::Text("2".to_owned()),
            key_press(egui::Modifiers::NONE, egui::Key::Enter),
            event,
        ];
        let _ = context.run_headless_ui(navigate_then_edit, |ui| app.render_frame(ui));

        assert!(!app.go_to_line.is_open(), "{label}");
        assert_eq!(app.selection, Selection::caret(4), "{label}");
        assert_eq!(app.text, source, "{label}");
        assert!(!app.document.is_dirty(), "{label}");
        assert!(!app.deferred_input_events.is_empty(), "{label}");
        let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.2), |ui| {
            app.render_frame(ui);
        });

        assert_eq!(app.text, expected, "{label}");
        assert_eq!(String::from(app.document.rope()), expected, "{label}");
        assert!(app.document.is_dirty(), "{label}");
        assert!(app.deferred_input_events.is_empty(), "{label}");
    }
}

#[test]
fn go_to_line_accessibility_cancel_does_not_leak_its_prefix() {
    let source = "dirty";
    let selection = Selection::caret(source.len());
    let mut app = NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        selection,
        pending_selection_restore: Some(selection),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    context.enable_accesskit();
    theme::configure_styles(&context);
    let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.0), |ui| {
        app.render_frame(ui);
    });
    app.go_to_line.open(1);
    let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.05), |ui| {
        app.render_frame(ui);
    });
    let dialog = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.08), |ui| {
        app.render_frame(ui);
    });
    let cancel = accesskit_node_id(&dialog, "Cancel");
    let mut cancel_then_edit = ui_input(1_200.0, 760.0, 0.1);
    cancel_then_edit.events = vec![
        egui::Event::Text("9".to_owned()),
        egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Focus,
            target_tree: egui::accesskit::TreeId::ROOT,
            target_node: cancel,
            data: None,
        }),
        egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Click,
            target_tree: egui::accesskit::TreeId::ROOT,
            target_node: cancel,
            data: None,
        }),
        egui::Event::Text("x".to_owned()),
    ];
    let _ = context.run_headless_ui(cancel_then_edit, |ui| app.render_frame(ui));

    assert!(!app.go_to_line.is_open());
    assert_eq!(app.text, source);
    assert!(!app.document.is_dirty());
    assert_ne!(app.deferred_input_events.len(), 0);
    let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.2), |ui| {
        app.render_frame(ui);
    });

    assert_eq!(app.text, "dirtyx");
    assert_eq!(String::from(app.document.rope()), "dirtyx");
    assert!(app.document.is_dirty());
    assert_eq!(app.deferred_input_events.len(), 0);
}

#[test]
fn switching_mode_by_command_does_not_change_bytes() {
    let source = "# Heading\n\nParagraph";
    let mut app = NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        view: DocumentView::Text,
        ..NoterApp::default()
    };
    let ctx = egui::Context::default();
    app.execute_view_command(
        ViewCommandRequest::restore_document(ViewCommand::ToggleDocumentView),
        &ctx,
    );
    app.apply_pending_document_view();

    assert_eq!(app.view, DocumentView::Markdown);
    assert_eq!(String::from(app.document.rope()), source);
    assert!(!app.document.is_dirty());
}

#[test]
fn zoom_shortcuts_share_one_bounded_view_command_path() {
    let command = egui::Modifiers {
        ctrl: true,
        command: true,
        ..egui::Modifiers::NONE
    };

    for (key, expected) in [
        (egui::Key::Plus, ViewCommand::ZoomIn),
        (egui::Key::Equals, ViewCommand::ZoomIn),
        (egui::Key::Minus, ViewCommand::ZoomOut),
        (egui::Key::Num0, ViewCommand::ResetZoom),
    ] {
        assert_eq!(
            collect_view_shortcut_from_input(shortcut_input(command, key)),
            Some(ViewCommandRequest::preserve_control(expected))
        );
    }
}

#[test]
fn zoom_menu_commands_are_disabled_at_their_bounds() {
    let mut app = NoterApp::default();
    assert!(!app.view_command_enabled(ViewCommand::ResetZoom));
    while app.editor_zoom.zoom_in() {}
    assert!(!app.view_command_enabled(ViewCommand::ZoomIn));
    assert!(app.view_command_enabled(ViewCommand::ZoomOut));
    assert!(app.view_command_enabled(ViewCommand::ResetZoom));

    while app.editor_zoom.zoom_out() {}
    assert!(app.view_command_enabled(ViewCommand::ZoomIn));
    assert!(!app.view_command_enabled(ViewCommand::ZoomOut));
}

#[test]
fn text_and_markdown_canvases_share_the_same_editor_gutter() {
    let source = "Full-width paragraph";
    let mut markdown_app = NoterApp {
        view: DocumentView::Markdown,
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        ..NoterApp::default()
    };
    let mut text_app = NoterApp {
        view: DocumentView::Text,
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    theme::configure_styles(&context);

    let markdown_output = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.0), |ui| {
        let _ = markdown_app.show_markdown_editor(ui);
    });
    let text_output = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.1), |ui| {
        let _ = text_app.show_text_editor(ui);
    });
    let markdown_x = text_position(&rendered_text(&markdown_output), source).x;
    let text_x = text_position(&rendered_text(&text_output), source).x;

    assert!(
        (markdown_x - text_x).abs() <= 4.0,
        "Text began at x={text_x}, but Markdown began at x={markdown_x}"
    );
}

#[test]
fn zoom_wheel_direction_uses_vertical_motion_and_rejects_invalid_input() {
    assert_eq!(
        zoom_command_from_wheel_delta(egui::vec2(0.0, 12.0)),
        Some(ViewCommand::ZoomIn)
    );
    assert_eq!(
        zoom_command_from_wheel_delta(egui::vec2(0.0, -12.0)),
        Some(ViewCommand::ZoomOut)
    );
    assert_eq!(
        zoom_command_from_wheel_delta(egui::vec2(2.0, 12.0)),
        Some(ViewCommand::ZoomIn)
    );
    for delta in [
        egui::Vec2::ZERO,
        egui::vec2(12.0, 0.0),
        egui::vec2(0.0, f32::NAN),
        egui::vec2(0.0, f32::INFINITY),
    ] {
        assert_eq!(zoom_command_from_wheel_delta(delta), None);
    }
}

#[test]
fn markdown_toolbar_zoom_uses_the_shared_view_command_without_editing_source() {
    let source = "# Zoom sample";
    let mut app = NoterApp {
        view: DocumentView::Markdown,
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        ..NoterApp::default()
    };
    let revision = app.document.revision();
    let context = egui::Context::default();
    context.enable_accesskit();
    theme::configure_styles(&context);
    let initial = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.0), |ui| app.render_frame(ui));
    let zoom_out = text_position(&rendered_text(&initial), "-");
    let reset = text_position(&rendered_text(&initial), "100%");
    let zoom_in = text_position(&rendered_text(&initial), "+");
    assert!(zoom_out.x < reset.x);
    assert!(reset.x < zoom_in.x);

    let _ = context.run_headless_ui(
        click_input(1_200.0, 760.0, 0.1, zoom_in + egui::vec2(4.0, 4.0)),
        |ui| app.render_frame(ui),
    );

    assert_eq!(app.editor_zoom.percent(), 110);
    assert_eq!(app.document.revision(), revision);
    assert_eq!(String::from(app.document.rope()), source);
    assert!(!app.document.is_dirty());
}

#[test]
fn scrolling_over_the_zoom_percentage_uses_the_shared_document_zoom_path() {
    let source = "# Zoom sample";
    let mut app = NoterApp {
        view: DocumentView::Markdown,
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        ..NoterApp::default()
    };
    let revision = app.document.revision();
    let context = egui::Context::default();
    theme::configure_styles(&context);
    let initial = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.0), |ui| app.render_frame(ui));
    let reset = text_position(&rendered_text(&initial), "100%") + egui::vec2(4.0, 4.0);
    let mut wheel = ui_input(1_200.0, 760.0, 0.1);
    wheel.events.extend([
        egui::Event::PointerMoved(reset),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 12.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        },
    ]);

    let _ = context.run_headless_ui(wheel, |ui| app.render_frame(ui));

    assert_eq!(app.editor_zoom.percent(), 110);
    assert_eq!(app.document.revision(), revision);
    assert_eq!(String::from(app.document.rope()), source);
    assert!(!app.document.is_dirty());
}

#[test]
fn wheel_and_keyboard_zoom_events_execute_in_queue_order_at_the_bound() {
    let source = "# Zoom sample";
    let mut app = NoterApp {
        view: DocumentView::Markdown,
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        ..NoterApp::default()
    };
    while app.editor_zoom.zoom_in() {}
    assert_eq!(app.editor_zoom.percent(), 300);
    let revision = app.document.revision();
    let context = egui::Context::default();
    theme::configure_styles(&context);
    let initial = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.0), |ui| app.render_frame(ui));
    let reset = text_position(&rendered_text(&initial), "300%") + egui::vec2(4.0, 4.0);
    let command = egui::Modifiers {
        ctrl: true,
        command: true,
        ..egui::Modifiers::NONE
    };
    let mut input = ui_input(1_200.0, 760.0, 0.1);
    input.events = vec![
        egui::Event::PointerMoved(reset),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -12.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        },
        key_press(command, egui::Key::Plus),
    ];
    let _ = context.run_headless_ui(input, |ui| app.render_frame(ui));
    assert_eq!(app.editor_zoom.percent(), 290);
    let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.2), |ui| {
        app.render_frame(ui);
    });

    assert_eq!(app.editor_zoom.percent(), 300);
    assert_eq!(app.document.revision(), revision);
    assert_eq!(String::from(app.document.rope()), source);
}

#[test]
fn pointer_zoom_applies_only_over_the_document_and_preserves_control_type() {
    let source = "zoom sample";
    let mut app = NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        ..NoterApp::default()
    };
    let revision = app.document.revision();
    let context = egui::Context::default();
    theme::configure_styles(&context);

    let initial = context.run_headless_ui(ui_input(800.0, 600.0, 0.0), |ui| app.render_frame(ui));
    let initial_menu_size = rendered_font_size(&initial, "File");
    let initial_document_size = rendered_font_size(&initial, source);

    let mut menu_zoom = ui_input(800.0, 600.0, 0.1);
    menu_zoom.events.extend([
        egui::Event::PointerMoved(egui::pos2(20.0, 15.0)),
        egui::Event::Zoom(1.1),
    ]);
    let _ = context.run_headless_ui(menu_zoom, |ui| app.render_frame(ui));
    assert_eq!(app.editor_zoom.percent(), 100);

    let mut document_zoom = ui_input(800.0, 600.0, 0.2);
    document_zoom.events.extend([
        egui::Event::PointerMoved(egui::pos2(400.0, 300.0)),
        egui::Event::Zoom(1.1),
    ]);
    let zoomed = context.run_headless_ui(document_zoom, |ui| app.render_frame(ui));

    assert_eq!(app.editor_zoom.percent(), 110);
    assert_eq!(
        rendered_font_size(&zoomed, "File").to_bits(),
        initial_menu_size.to_bits()
    );
    assert!(rendered_font_size(&zoomed, source) > initial_document_size);
    assert_eq!(app.document.revision(), revision);
    assert_eq!(String::from(app.document.rope()), source);
}

#[test]
fn focused_find_input_retains_local_edit_shortcuts() {
    let command = egui::Modifiers {
        ctrl: true,
        command: true,
        ..egui::Modifiers::NONE
    };
    let shifted_command = command.plus(egui::Modifiers::SHIFT);

    for input in [
        shortcut_input(command, egui::Key::Z),
        shortcut_input(command, egui::Key::Y),
        shortcut_input(shifted_command, egui::Key::Z),
        shortcut_input(command, egui::Key::A),
    ] {
        assert_eq!(
            collect_edit_shortcut_from_input_with_document_focus(input, false),
            None
        );
    }
    assert_eq!(
        collect_edit_shortcut_from_input_with_document_focus(
            shortcut_input(command, egui::Key::F),
            false,
        ),
        Some(EditCommand::Find)
    );
}

#[test]
fn keyboard_zoom_preserves_find_focus_and_routes_follow_up_text_to_the_query() {
    let source = "document body";
    let mut app = NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        selection: Selection::caret(source.len()),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    theme::configure_styles(&context);
    app.find_bar.open(false, &app.text, app.selection);
    let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.0), |ui| {
        app.render_frame(ui);
    });
    assert!(app.find_bar.owns_text_focus(&context));

    let shortcut = ViewCommand::ZoomIn.shortcut();
    let mut zoom = ui_input(1_200.0, 760.0, 0.1);
    zoom.events
        .push(key_press(shortcut.modifiers, shortcut.logical_key));
    let _ = context.run_headless_ui(zoom, |ui| app.render_frame(ui));
    assert_eq!(app.editor_zoom.percent(), 110);
    assert!(app.find_bar.owns_text_focus(&context));

    let mut text = ui_input(1_200.0, 760.0, 0.2);
    text.events.push(egui::Event::Text("x".to_owned()));
    let _ = context.run_headless_ui(text, |ui| app.render_frame(ui));
    assert_eq!(app.text, source);
    assert_eq!(String::from(app.document.rope()), source);
    assert!(!app.document.is_dirty());
    assert!(app.find_bar.has_query());
}

#[test]
fn find_navigation_without_a_query_opens_find_instead_of_doing_nothing() {
    let mut app = NoterApp::default();
    app.execute_edit_command(EditCommand::FindNext, &egui::Context::default());
    assert!(app.find_bar.is_open());
    assert!(!app.find_bar.has_query());
}

#[test]
fn closing_find_restores_document_focus_for_immediate_typing() {
    let mut app = NoterApp::default();
    app.find_bar.open(false, &app.text, app.selection);
    app.execute_find_bar_action(FindBarAction::Close, EditTimestamp::default());
    let context = egui::Context::default();

    let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.0), |ui| app.render_frame(ui));

    assert!(context.memory(|memory| memory.has_focus(app.editor_id())));
}

#[test]
fn find_replace_and_app_shortcuts_share_one_ordered_queue() -> std::io::Result<()> {
    let directory = tempdir()?;
    let command = egui::Modifiers {
        ctrl: true,
        command: true,
        ..egui::Modifiers::NONE
    };
    let enter = || key_press(egui::Modifiers::NONE, egui::Key::Enter);

    let save_first = directory.path().join("save-first.txt");
    fs::write(&save_first, "one")?;
    let mut app = NoterApp {
        text: "one".to_owned(),
        document: Document::from_path(&save_first).expect("fixture should load"),
        selection: Selection::new(0, 3),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    theme::configure_styles(&context);
    focus_empty_replacement_field(&mut app, &context, 0.0);
    let mut input = ui_input(1_200.0, 760.0, 0.1);
    input.events = vec![key_press(command, egui::Key::S), enter()];
    let _ = context.run_headless_ui(input, |ui| app.render_frame(ui));
    assert_eq!(app.text, "one");
    assert_eq!(fs::read_to_string(&save_first)?, "one");
    assert!(!app.document.is_dirty());
    let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.2), |ui| {
        app.render_frame(ui);
    });
    assert_eq!(app.text, "");
    assert_eq!(fs::read_to_string(&save_first)?, "one");
    assert!(app.document.is_dirty());

    let enter_first = directory.path().join("enter-first.txt");
    fs::write(&enter_first, "one")?;
    let mut app = NoterApp {
        text: "one".to_owned(),
        document: Document::from_path(&enter_first).expect("fixture should load"),
        selection: Selection::new(0, 3),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    theme::configure_styles(&context);
    focus_empty_replacement_field(&mut app, &context, 1.0);
    let mut input = ui_input(1_200.0, 760.0, 1.1);
    input.events = vec![enter(), key_press(command, egui::Key::S)];
    let _ = context.run_headless_ui(input, |ui| app.render_frame(ui));
    assert_eq!(app.text, "");
    assert_eq!(fs::read_to_string(&enter_first)?, "one");
    assert!(app.document.is_dirty());
    let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 1.2), |ui| {
        app.render_frame(ui);
    });
    assert_eq!(fs::read_to_string(&enter_first)?, "");
    assert!(!app.document.is_dirty());

    for (find_first, expected_text, expected_selection) in [
        (false, " one", Selection::new(1, 4)),
        (true, "one ", Selection::caret(4)),
    ] {
        let source = "one one";
        let mut app = NoterApp {
            text: source.to_owned(),
            document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
            selection: Selection::new(0, 3),
            ..NoterApp::default()
        };
        let context = egui::Context::default();
        theme::configure_styles(&context);
        focus_empty_replacement_field(&mut app, &context, 2.0);
        let shortcut = EditCommand::FindNext.shortcut(context.os());
        let find_next = key_press(shortcut.modifiers, shortcut.logical_key);
        let mut input = ui_input(1_200.0, 760.0, 2.1);
        input.events = if find_first {
            vec![find_next, enter()]
        } else {
            vec![enter(), find_next]
        };
        let _ = context.run_headless_ui(input, |ui| app.render_frame(ui));
        let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 2.2), |ui| {
            app.render_frame(ui);
        });
        assert_eq!(app.text, expected_text);
        assert_eq!(app.selection, expected_selection);
    }
    Ok(())
}

#[test]
fn find_escape_never_routes_query_text_into_the_document() {
    let escape = || key_press(egui::Modifiers::NONE, egui::Key::Escape);
    for events in [
        vec![egui::Event::Text("x".to_owned()), escape()],
        vec![escape(), egui::Event::Text("x".to_owned())],
    ] {
        let source = "body";
        let mut app = NoterApp {
            text: source.to_owned(),
            document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
            selection: Selection::caret(source.len()),
            ..NoterApp::default()
        };
        let context = egui::Context::default();
        theme::configure_styles(&context);
        app.find_bar.open(false, &app.text, app.selection);
        let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.0), |ui| {
            app.render_frame(ui);
        });
        let mut input = ui_input(1_200.0, 760.0, 0.1);
        input.events = events;
        let _ = context.run_headless_ui(input, |ui| app.render_frame(ui));
        let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.2), |ui| {
            app.render_frame(ui);
        });
        assert_eq!(app.text, source);
        assert_eq!(String::from(app.document.rope()), source);
        assert!(!app.document.is_dirty());
    }
}

#[test]
fn replacement_projection_is_checked_before_mutating_ui_text() {
    assert_eq!(
        projected_replacement_length(8, TextRange::new(2, 6), 4),
        Some(8)
    );
    assert_eq!(
        projected_replacement_length(8, TextRange::new(2, 6), 5),
        Some(9)
    );
    assert_eq!(
        projected_replacement_length(8, TextRange::new(6, 2), 1),
        None
    );
    assert_eq!(
        projected_replacement_length(usize::MAX, TextRange::new(0, 0), 1),
        None
    );
}

#[test]
fn every_interactive_path_uses_the_measured_editor_ceiling() {
    let plain = NoterApp::default();
    assert_eq!(plain.interactive_text_maximum(), INTERACTIVE_TEXT_MAX_BYTES);

    let bom_document =
        Document::from_bytes(b"\xEF\xBB\xBFtext").expect("the UTF-8 BOM fixture should load");
    assert_eq!(
        NoterApp::interactive_text_maximum_for(&bom_document),
        INTERACTIVE_TEXT_MAX_BYTES
    );
}

#[test]
fn replace_cannot_grow_an_interactive_document_past_the_ceiling() {
    let source = "x".repeat(INTERACTIVE_TEXT_MAX_BYTES);
    let selection = Selection::new(source.len() - 1, source.len());
    let mut app = NoterApp {
        document: Document::from_bytes(source.as_bytes())
            .expect("the exact-boundary fixture should load"),
        text: source.clone(),
        selection,
        ..NoterApp::default()
    };
    app.execute_edit_command(EditCommand::Replace, &egui::Context::default());
    app.find_bar.set_replacement_for_test("yy".to_owned());

    app.replace_selected_match(EditTimestamp::default());

    assert_eq!(app.text, source);
    assert_eq!(app.document.rope().len_bytes(), INTERACTIVE_TEXT_MAX_BYTES);
    assert!(app.error_msg.as_deref().is_some_and(|message| {
        message.contains("Replace would create")
            && message.contains(&INTERACTIVE_TEXT_MAX_BYTES.to_string())
            && message.contains("document was not changed")
    }));

    app.find_bar.set_replacement_for_test(String::new());
    app.replace_selected_match(EditTimestamp::default());
    assert_eq!(app.text.len(), INTERACTIVE_TEXT_MAX_BYTES - 1);
    assert_eq!(
        app.document.rope().len_bytes(),
        INTERACTIVE_TEXT_MAX_BYTES - 1
    );
}

#[test]
fn replace_all_accepts_the_ceiling_and_rejects_one_byte_beyond_it() {
    let source = format!("{}z", "x".repeat(INTERACTIVE_TEXT_MAX_BYTES - 2));
    let selection = Selection::new(source.len() - 1, source.len());
    let mut app = NoterApp {
        document: Document::from_bytes(source.as_bytes())
            .expect("the near-boundary fixture should load"),
        text: source.clone(),
        selection,
        ..NoterApp::default()
    };
    app.execute_edit_command(EditCommand::Replace, &egui::Context::default());
    app.find_bar.set_replacement_for_test("zzz".to_owned());

    app.replace_all_matches(EditTimestamp::default());

    assert_eq!(app.text, source);
    assert_eq!(
        app.document.rope().len_bytes(),
        INTERACTIVE_TEXT_MAX_BYTES - 1
    );
    assert!(app.error_msg.as_deref().is_some_and(|message| {
        message.contains("Replace All could not run")
            && message.contains(&INTERACTIVE_TEXT_MAX_BYTES.to_string())
            && message.contains("document was not changed")
    }));

    app.find_bar.set_replacement_for_test("zz".to_owned());
    app.replace_all_matches(EditTimestamp::default());
    assert_eq!(app.text.len(), INTERACTIVE_TEXT_MAX_BYTES);
    assert_eq!(app.document.rope().len_bytes(), INTERACTIVE_TEXT_MAX_BYTES);
}

#[test]
fn edit_menu_uses_platform_labels_and_history_enabled_state() {
    for (operating_system, undo_label, redo_label) in [
        (egui::os::OperatingSystem::Windows, "Ctrl+Z", "Ctrl+Y"),
        (egui::os::OperatingSystem::Mac, "Cmd+Z", "Shift+Cmd+Z"),
    ] {
        let context = egui::Context::default();
        context.set_os(operating_system);
        let mut app = NoterApp::default();
        let mut command = None;
        let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
            ui.set_width(240.0);
            app.show_edit_menu(ui, &mut command);
        });
        let labels = rendered_text(&output)
            .into_iter()
            .map(|(label, _)| label)
            .collect::<Vec<_>>();
        assert!(labels.contains(&"Undo".to_owned()));
        assert!(labels.contains(&"Redo".to_owned()));
        assert!(labels.contains(&"Select All".to_owned()));
        assert!(labels.contains(&"Find...".to_owned()));
        assert!(labels.contains(&"Find Next".to_owned()));
        assert!(labels.contains(&"Find Previous".to_owned()));
        assert!(labels.contains(&"Replace...".to_owned()));
        assert!(labels.contains(&"Go To Line...".to_owned()));
        assert!(labels.contains(&undo_label.to_owned()));
        assert!(labels.contains(&redo_label.to_owned()));
        assert!(command.is_none());

        app.text = "x".to_owned();
        record_test_editor_change(&mut app, EditOrigin::TextInput);
        assert!(app.history.can_undo());
        assert!(!app.history.can_redo());
    }
}

#[test]
fn markdown_edit_menu_enables_select_all_but_not_go_to_line() {
    let app = NoterApp {
        view: DocumentView::Markdown,
        ..NoterApp::default()
    };

    assert!(app.edit_command_enabled(EditCommand::SelectAll));
    assert!(!app.edit_command_enabled(EditCommand::GoToLine));
}

#[test]
fn select_all_restores_the_exact_text_mode_source_selection() {
    let source = "one\r\n三";
    let mut app = NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        selection: Selection::caret(2),
        ..NoterApp::default()
    };

    app.execute_edit_command(EditCommand::SelectAll, &egui::Context::default());

    assert_eq!(app.selection, Selection::new(0, source.len()));
    assert_eq!(app.pending_selection_restore, Some(app.selection));
    assert_eq!(String::from(app.document.rope()), source);
    assert!(!app.document.is_dirty());
}

#[test]
fn cut_command_removes_selection_through_the_shared_edit_path() {
    let source = "abcdef";
    let mut app = NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        selection: Selection::new(1, 4),
        ..NoterApp::default()
    };
    assert!(app.edit_command_enabled(EditCommand::Cut));
    assert!(app.edit_command_enabled(EditCommand::Copy));
    app.execute_edit_command(EditCommand::Cut, &egui::Context::default());
    assert_eq!(String::from(app.document.rope()), "aef");
    assert!(app.document.is_dirty());
    assert_eq!(app.selection, Selection::caret(1));
}

#[test]
fn wrap_and_zoom_commands_never_change_document_bytes_or_revision() {
    let source = "a long line that remains authoritative";
    let mut app = NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        ..NoterApp::default()
    };
    let revision = app.document.revision();

    let ctx = egui::Context::default();
    app.execute_view_command(
        ViewCommandRequest::restore_document(ViewCommand::ToggleWordWrap),
        &ctx,
    );
    assert_eq!(app.text_wrap, TextWrap::Unwrapped);
    app.execute_view_command(
        ViewCommandRequest::restore_document(ViewCommand::ZoomIn),
        &ctx,
    );
    assert_eq!(app.editor_zoom.percent(), 110);
    app.execute_view_command(
        ViewCommandRequest::restore_document(ViewCommand::ResetZoom),
        &ctx,
    );

    assert_eq!(app.editor_zoom.percent(), 100);
    assert_eq!(app.document.revision(), revision);
    assert_eq!(String::from(app.document.rope()), source);
    assert!(!app.document.is_dirty());
}

#[test]
fn markdown_mode_keeps_formatted_wrapping_and_supports_select_all() {
    let source = "# One\n\nTwo";
    let mut app = NoterApp {
        view: DocumentView::Markdown,
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        text_wrap: TextWrap::Wrapped,
        selection: Selection::caret(0),
        ..NoterApp::default()
    };

    let ctx = egui::Context::default();
    app.execute_view_command(
        ViewCommandRequest::restore_document(ViewCommand::ToggleWordWrap),
        &ctx,
    );
    app.execute_edit_command(EditCommand::SelectAll, &egui::Context::default());

    assert_eq!(app.text_wrap, TextWrap::Wrapped);
    assert_eq!(app.selection, Selection::new(0, source.len()));
    assert_eq!(app.pending_selection_restore, Some(app.selection));
    assert_eq!(String::from(app.document.rope()), source);
    assert!(!app.document.is_dirty());
}

#[test]
fn markdown_select_all_shortcut_activates_the_exact_document_selection() {
    let source = "# One\r\n\r\nTwo";
    let mut app = NoterApp {
        view: DocumentView::Markdown,
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        selection: Selection::caret(2),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    let command = egui::Modifiers {
        ctrl: true,
        command: true,
        ..egui::Modifiers::NONE
    };

    let _ = context.run_headless_ui(shortcut_input(command, egui::Key::A), |ui| {
        ui.set_width(800.0);
        app.render_frame(ui);
    });

    let selection = Selection::new(0, source.len());
    assert_eq!(app.selection, selection);
    assert_eq!(app.markdown_editor.source_selection(), Some(selection));
    assert_eq!(app.text, source);
    assert_eq!(String::from(app.document.rope()), source);
    assert!(!app.document.is_dirty());
}

#[test]
fn markdown_mode_restores_a_directional_cross_block_text_selection() {
    let source = "# First\r\n\r\nSecond\rThird";
    let selection = Selection::new(source.len(), 2);
    let mut app = NoterApp {
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        text: source.to_owned(),
        selection,
        ..NoterApp::default()
    };
    let revision = app.document.revision();

    app.select_document_view(DocumentView::Markdown);
    let context = egui::Context::default();
    let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.0), |ui| {
        let _ = app.show_markdown_editor(ui);
    });

    assert_eq!(app.view, DocumentView::Markdown);
    assert_eq!(app.selection, selection);
    assert_eq!(app.pending_selection_restore, None);
    assert_eq!(app.markdown_editor.source_selection(), Some(selection));
    assert!(app.markdown_editor.is_editing());
    assert!(app.error_msg.is_none());
    assert_eq!(app.document.revision(), revision);
    assert_eq!(String::from(app.document.rope()), source);
    assert!(!app.document.is_dirty());
}

#[test]
fn markdown_mode_rejects_a_selection_outside_exact_utf8_boundaries() {
    let source = "é";
    let selection = Selection::caret(1);
    let mut app = NoterApp {
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        text: source.to_owned(),
        selection,
        ..NoterApp::default()
    };

    app.select_document_view(DocumentView::Markdown);

    assert_eq!(app.view, DocumentView::Text);
    assert_eq!(app.selection, selection);
    assert_eq!(app.pending_selection_restore, Some(selection));
    assert!(app.error_msg.as_deref().is_some_and(|message| {
        message.contains("exact UTF-8 source boundaries")
            && message.contains("kept Text Mode")
            && message.contains("preserved")
    }));
}

#[test]
fn markdown_projection_budget_precedes_cross_block_selection_mapping() {
    let source = "x\n\n".repeat(513);
    let selection = Selection::new(0, source.len());
    let mut app = NoterApp {
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        text: source,
        selection,
        ..NoterApp::default()
    };

    app.select_document_view(DocumentView::Markdown);

    assert_eq!(app.view, DocumentView::Text);
    assert_eq!(app.selection, selection);
    assert!(app.error_msg.as_deref().is_some_and(|message| {
        message.contains("512-block layout budget")
            && message.contains("remains fully available in Text Mode")
            && !message.contains("one formatted block at a time")
    }));
}

#[test]
fn markdown_mode_restores_a_same_block_text_selection_for_formatting() {
    let source = "# First\n\nSecond";
    let selection = Selection::new(2, 7);
    let mut app = NoterApp {
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        text: source.to_owned(),
        selection,
        ..NoterApp::default()
    };

    app.select_document_view(DocumentView::Markdown);
    let context = egui::Context::default();
    let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.0), |ui| {
        let _ = app.show_markdown_editor(ui);
    });

    assert_eq!(app.view, DocumentView::Markdown);
    assert_eq!(app.markdown_editor.source_selection(), Some(selection));
    assert!(app.markdown_editor.is_editing());
    assert!(app.error_msg.is_none());
}

#[test]
fn markdown_selection_restore_commits_dirty_input_first() {
    let source = "plain";
    let mut app = NoterApp {
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        text: source.to_owned(),
        selection: Selection::caret(source.len()),
        pending_selection_restore: Some(Selection::caret(source.len())),
        view: DocumentView::Markdown,
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.0), |ui| {
        let _ = app.show_markdown_editor(ui);
    });
    assert!(app.markdown_editor.is_editing());

    let mut typed = ui_input(800.0, 600.0, 0.1);
    typed.events.push(egui::Event::Text("!".to_owned()));
    let _ = context.run_headless_ui(typed, |ui| {
        let _ = app.show_markdown_editor(ui);
    });
    assert_eq!(app.text, "plain!");

    // Queue a restore while the next frame will also receive more input so
    // commit-before-restore is exercised for pending selection work.
    app.pending_selection_restore = Some(Selection::caret(0));
    app.preserve_focus_on_selection_restore = true;
    let mut more = ui_input(800.0, 600.0, 0.2);
    more.events.push(egui::Event::Text("?".to_owned()));
    let _ = context.run_headless_ui(more, |ui| {
        let outcome = app.show_markdown_editor(ui);
        assert!(
            outcome.changed || app.text.contains('!'),
            "prior committed input must remain after selection restore"
        );
    });
    assert!(
        app.text.contains('!'),
        "selection restore must not discard committed Markdown input; got {:?}",
        app.text
    );
}

#[test]
fn markdown_escape_records_the_final_caret_for_undo_and_redo() {
    let source = "abcXYZ";
    let initial_selection = Selection::new(0, 3);
    let mut app = NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        selection: initial_selection,
        pending_selection_restore: Some(initial_selection),
        view: DocumentView::Markdown,
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.0), |ui| app.show_editor(ui));
    let mut input = ui_input(800.0, 600.0, 0.1);
    input.events.push(egui::Event::Text("q".to_owned()));
    input.events.push(egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });

    let _ = context.run_headless_ui(input, |ui| app.show_editor(ui));

    assert_eq!(app.text, "qXYZ");
    assert_eq!(String::from(app.document.rope()), "qXYZ");
    assert_eq!(app.selection, Selection::caret(1));
    assert!(!app.markdown_editor.is_editing());

    app.execute_edit_command(EditCommand::Undo, &egui::Context::default());
    assert_eq!(app.text, source);
    assert_eq!(app.selection, initial_selection);
    app.execute_edit_command(EditCommand::Redo, &egui::Context::default());
    assert_eq!(app.text, "qXYZ");
    assert_eq!(app.selection, Selection::caret(1));
}

#[test]
fn find_navigation_uses_the_selected_literal_and_reports_wrap_selection() {
    let source = "one two one";
    let mut app = NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        selection: Selection::new(0, 3),
        ..NoterApp::default()
    };

    app.execute_edit_command(EditCommand::Find, &egui::Context::default());
    app.execute_edit_command(EditCommand::FindNext, &egui::Context::default());
    assert_eq!(app.selection, Selection::new(8, 11));
    assert_eq!(app.pending_selection_restore, Some(app.selection));
    assert!(app.preserve_focus_on_selection_restore);

    app.execute_edit_command(EditCommand::FindNext, &egui::Context::default());
    assert_eq!(app.selection, Selection::new(0, 3));
    app.execute_edit_command(EditCommand::FindPrevious, &egui::Context::default());
    assert_eq!(app.selection, Selection::new(8, 11));
    assert_eq!(app.document.rope().to_string(), source);
    assert!(!app.document.is_dirty());
}

#[test]
fn replace_and_replace_all_are_distinct_revision_checked_undo_steps() {
    let source = "cat cat";
    let mut app = NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        selection: Selection::new(0, 3),
        ..NoterApp::default()
    };

    app.execute_edit_command(EditCommand::Replace, &egui::Context::default());
    app.replace_selected_match(EditTimestamp::default());
    assert_eq!(app.text, " cat");
    assert_eq!(app.document.rope().to_string(), " cat");
    assert_eq!(app.history.len(), 1);
    app.execute_edit_command(EditCommand::Undo, &egui::Context::default());
    assert_eq!(app.text, source);

    app.selection = Selection::new(0, source.len());
    app.replace_all_matches(EditTimestamp::default());
    assert_eq!(app.text, " ");
    assert_eq!(app.document.rope().to_string(), " ");
    assert_eq!(app.history.len(), 1);
    assert_eq!(app.selection, Selection::new(0, 1));
    app.execute_edit_command(EditCommand::Undo, &egui::Context::default());
    assert_eq!(app.text, source);
    assert_eq!(app.selection, Selection::new(0, source.len()));
}

#[test]
fn sparse_replace_all_retains_only_matched_bytes_in_undo_history() {
    let gap = "x".repeat(100_000);
    let source = format!("cat{gap}cat");
    let mut app = NoterApp {
        text: source.clone(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        selection: Selection::new(0, 3),
        ..NoterApp::default()
    };
    app.execute_edit_command(EditCommand::Replace, &egui::Context::default());
    app.find_bar.set_replacement_for_test("dog".to_owned());
    app.selection = Selection::new(0, source.len());
    app.replace_all_matches(EditTimestamp::default());

    assert_eq!(app.text.len(), source.len());
    assert!(app.text.starts_with("dog") && app.text.ends_with("dog"));
    assert_eq!(app.document.rope().to_string(), app.text);
    assert_eq!(app.history.len(), 1);
    assert_eq!(
        app.history.retained_bytes(),
        12,
        "sparse Replace All must retain only matched + replacement bytes, not the intervening gap"
    );
    app.execute_edit_command(EditCommand::Undo, &egui::Context::default());
    assert_eq!(app.text, source);
    assert!(!app.document.is_dirty());
}

#[test]
fn app_typing_coalesces_but_paste_remains_a_separate_undo_step() {
    let mut app = NoterApp::default();
    for (text, selection, origin, time) in [
        (
            "a",
            Selection::caret(1),
            EditOrigin::TextInput,
            Duration::from_millis(0),
        ),
        (
            "ab",
            Selection::caret(2),
            EditOrigin::TextInput,
            Duration::from_millis(100),
        ),
        (
            "abc",
            Selection::caret(3),
            EditOrigin::Paste,
            Duration::from_millis(200),
        ),
    ] {
        app.text = text.to_owned();
        app.record_editor_change(EditorFrameOutcome {
            changed: true,
            selection,
            origin,
            observed_at: EditTimestamp::new(time),
        });
    }

    assert_eq!(app.history.len(), 2);
    app.execute_edit_command(EditCommand::Undo, &egui::Context::default());
    assert_eq!(app.text, "ab");
    app.execute_edit_command(EditCommand::Undo, &egui::Context::default());
    assert_eq!(app.text, "");
}

#[test]
fn app_undo_and_redo_restore_authority_selection_and_dirty_state() {
    let document = Document::from_bytes(b"abc").expect("fixture should load");
    let mut app = NoterApp {
        text: "abc".to_owned(),
        document,
        selection: Selection::new(2, 1),
        ..NoterApp::default()
    };
    app.text = "aBc".to_owned();
    app.record_editor_change(EditorFrameOutcome {
        changed: true,
        selection: Selection::new(1, 2),
        origin: EditOrigin::TextInput,
        observed_at: EditTimestamp::default(),
    });

    assert_eq!(String::from(app.document.rope()), "aBc");
    assert!(app.document.is_dirty());
    assert!(app.history.can_undo());

    app.execute_edit_command(EditCommand::Undo, &egui::Context::default());
    assert_eq!(app.text, "abc");
    assert_eq!(String::from(app.document.rope()), "abc");
    assert_eq!(app.selection, Selection::new(2, 1));
    assert!(!app.document.is_dirty());
    assert!(app.history.can_redo());

    app.execute_edit_command(EditCommand::Redo, &egui::Context::default());
    assert_eq!(app.text, "aBc");
    assert_eq!(String::from(app.document.rope()), "aBc");
    assert_eq!(app.selection, Selection::new(1, 2));
    assert!(app.document.is_dirty());
    assert!(app.history.can_undo());
}

#[test]
fn undo_persists_the_latest_dirty_recovery_revision() {
    use crate::crash_recovery::CrashRecoverySession;

    let directory = tempdir().expect("tempdir");
    let mut app = NoterApp {
        crash_recovery: CrashRecoverySession::open_at(directory.path()),
        ..NoterApp::default()
    };
    app.text = "alpha".to_owned();
    app.record_editor_change(EditorFrameOutcome {
        changed: true,
        selection: Selection::caret(5),
        origin: EditOrigin::TextInput,
        observed_at: EditTimestamp::default(),
    });
    app.text = "alpha beta".to_owned();
    app.record_editor_change(EditorFrameOutcome {
        changed: true,
        selection: Selection::caret(10),
        origin: EditOrigin::Paste,
        observed_at: EditTimestamp::default(),
    });
    app.crash_recovery
        .force_due_persist_for_test(&app.document, app.selection);

    app.execute_edit_command(EditCommand::Undo, &egui::Context::default());
    assert_eq!(app.text, "alpha");
    assert_eq!(app.selection, Selection::caret(5));
    assert!(app.document.is_dirty());
    app.crash_recovery
        .force_due_persist_for_test(&app.document, app.selection);
    drop(app);

    let recovered = CrashRecoverySession::open_at(directory.path());
    let offer = recovered
        .active_offer()
        .expect("the latest dirty history state should be recoverable");
    assert_eq!(offer.metadata().content_len(), b"alpha".len());
    assert_eq!(offer.metadata().selection(), Selection::caret(5));
}

#[test]
fn rendered_undo_shortcut_uses_shared_history_instead_of_widget_history() {
    let mut app = NoterApp {
        text: "recorded".to_owned(),
        ..NoterApp::default()
    };
    record_test_editor_change(&mut app, EditOrigin::TextInput);
    assert!(app.history.can_undo());
    let context = egui::Context::default();
    let modifiers = egui::Modifiers {
        ctrl: true,
        command: true,
        ..egui::Modifiers::NONE
    };

    let _ = context.run_headless_ui(shortcut_input(modifiers, egui::Key::Z), |ui| {
        app.render_frame(ui);
    });

    assert_eq!(app.text, "");
    assert_eq!(app.document.rope().len_bytes(), 0);
    assert!(!app.document.is_dirty());
    assert!(app.history.can_redo());
}

#[test]
fn text_ime_preedit_is_transient_until_one_committed_transaction() {
    use crate::crash_recovery::CrashRecoverySession;

    let directory = tempdir().expect("tempdir");
    let source = "abc";
    let base_selection = Selection::new(1, 2);
    let mut app = NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        selection: base_selection,
        pending_selection_restore: Some(base_selection),
        crash_recovery: CrashRecoverySession::open_at(directory.path()),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.0), |ui| app.show_editor(ui));

    let first = context.run_headless_ui(ime_preedit_input(0.1, "仮"), |ui| app.show_editor(ui));
    assert!(
        rendered_text(&first)
            .iter()
            .any(|(text, _)| text.contains("a仮c"))
    );
    assert_eq!(app.text, source);
    assert_eq!(String::from(app.document.rope()), source);
    assert_eq!(app.selection, base_selection);
    assert!(!app.document.is_dirty());
    assert!(!app.history.can_undo());
    assert!(app.crash_recovery.next_persist_delay().is_none());

    let second =
        context.run_headless_ui(ime_preedit_input(0.2, "仮名"), |ui| app.show_editor(ui));
    assert!(
        rendered_text(&second)
            .iter()
            .any(|(text, _)| text.contains("a仮名c"))
    );
    assert_eq!(app.text, source);
    assert_eq!(String::from(app.document.rope()), source);
    assert_eq!(app.history.len(), 0);
    assert!(app.crash_recovery.next_persist_delay().is_none());

    let _ = context.run_headless_ui(ime_commit_input(0.3, "漢"), |ui| app.show_editor(ui));
    assert_eq!(app.text, "a漢c");
    assert_eq!(String::from(app.document.rope()), "a漢c");
    assert_eq!(app.selection, Selection::caret(4));
    assert_eq!(app.history.len(), 1);
    assert!(app.document.is_dirty());
    assert!(app.crash_recovery.next_persist_delay().is_some());
    app.execute_edit_command(EditCommand::Undo, &context);
    assert_eq!(app.text, source);
    assert_eq!(app.selection, base_selection);
    assert!(!app.history.can_undo());
    app.execute_edit_command(EditCommand::Redo, &context);
    assert_eq!(app.text, "a漢c");
    app.crash_recovery
        .force_due_persist_for_test(&app.document, app.selection);
    drop(app);

    let mut recovered = CrashRecoverySession::open_at(directory.path());
    let (document, selection) = recovered
        .restore_active_offer()
        .expect("the committed IME transaction should be recoverable");
    assert_eq!(String::from(document.rope()), "a漢c");
    assert_eq!(selection, Selection::caret(4));
}

#[test]
fn opened_restored_typed_and_named_text_reaches_the_font_fallback() -> std::io::Result<()> {
    let directory = tempdir()?;
    let path = directory.path().join("文档.txt");
    fs::write(&path, "中文 ascii")?;
    let context = egui::Context::default();
    theme::configure_styles(&context);
    let mut app = NoterApp {
        font_fallback: Some(FontFallback::recording()),
        ..NoterApp::default()
    };
    let recorded = |app: &NoterApp| app.font_fallback.as_ref().unwrap().recorded().concat();

    app.open_path(&path, None);
    assert_eq!(recorded(&app), "中文");

    let _ = show_document_test_frame(&mut app, &context, 0.0, Vec::new());
    assert_eq!(recorded(&app), "中文档", "the status bar file name");

    app.save_receipt = Some(crate::save_status::SaveReceipt::new(
        "Saved 9 B, synced to disk 午後2:02".to_owned(),
        Instant::now(),
    ));
    let _ = show_document_test_frame(&mut app, &context, 0.05, Vec::new());
    assert!(
        recorded(&app).contains("午後"),
        "the save receipt locale clock reaches font fallback"
    );
    app.save_receipt = None;

    let _ = show_document_test_frame(
        &mut app,
        &context,
        0.1,
        vec![egui::Event::Ime(egui::ImeEvent::Preedit {
            text: "かな".to_owned(),
            active_range_chars: None,
        })],
    );
    assert!(recorded(&app).contains("かな"), "an input-method draft");

    let restored = Document::from_bytes("한국어".as_bytes()).expect("fixture should load");
    app.install_restored_document(restored, Selection::caret(0), None);
    assert!(recorded(&app).contains("한국어"));
    Ok(())
}

#[test]
fn inserted_text_reaches_the_font_fallback_through_the_edit_path() {
    let mut app = NoterApp {
        font_fallback: Some(FontFallback::recording()),
        ..NoterApp::default()
    };
    app.text = "مرحبا".to_owned();
    app.record_editor_change(EditorFrameOutcome {
        changed: true,
        selection: Selection::caret(app.text.len()),
        origin: EditOrigin::Paste,
        observed_at: EditTimestamp::default(),
    });
    assert_eq!(String::from(app.document.rope()), "مرحبا");
    assert_eq!(
        app.font_fallback.as_ref().unwrap().recorded().concat(),
        "مرحبا"
    );
}

#[test]
fn text_ime_cancellation_restores_authority_without_history_or_recovery() {
    use crate::crash_recovery::CrashRecoverySession;

    let directory = tempdir().expect("tempdir");
    let source = "abc";
    let base_selection = Selection::new(1, 2);
    let mut app = NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        selection: base_selection,
        pending_selection_restore: Some(base_selection),
        crash_recovery: CrashRecoverySession::open_at(directory.path()),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.0), |ui| app.show_editor(ui));
    let _ = context.run_headless_ui(ime_preedit_input(0.1, "仮"), |ui| app.show_editor(ui));
    let _ = context.run_headless_ui(ime_preedit_input(0.2, ""), |ui| app.show_editor(ui));
    let restored = context.run_headless_ui(ui_input(800.0, 600.0, 0.3), |ui| app.show_editor(ui));

    assert!(
        rendered_text(&restored)
            .iter()
            .any(|(text, _)| text.contains(source))
    );
    assert_eq!(app.text, source);
    assert_eq!(String::from(app.document.rope()), source);
    assert_eq!(app.selection, base_selection);
    assert!(!app.document.is_dirty());
    assert!(!app.history.can_undo());
    assert!(app.crash_recovery.next_persist_delay().is_none());
    drop(app);

    assert!(
        CrashRecoverySession::open_at(directory.path())
            .active_offer()
            .is_none()
    );
}

#[test]
fn text_ime_publishes_a_commit_before_the_next_composition() {
    let source = "abc";
    let base_selection = Selection::new(1, 2);
    let mut app = NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        selection: base_selection,
        pending_selection_restore: Some(base_selection),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.0), |ui| app.show_editor(ui));
    let mut combined = ui_input(800.0, 600.0, 0.1);
    combined.events.extend([
        egui::Event::Ime(egui::ImeEvent::Commit("漢".to_owned())),
        egui::Event::Ime(egui::ImeEvent::Preedit {
            text: "次".to_owned(),
            active_range_chars: None,
        }),
    ]);

    let _ = context.run_headless_ui(combined, |ui| app.show_editor(ui));
    assert_eq!(app.text, "a漢c");
    assert_eq!(String::from(app.document.rope()), "a漢c");
    assert_eq!(app.history.len(), 1);

    let preedit = context.run_headless_ui(ui_input(800.0, 600.0, 0.2), |ui| {
        app.restore_deferred_input(ui);
        app.show_editor(ui);
    });
    assert!(
        rendered_text(&preedit)
            .iter()
            .any(|(text, _)| text.contains("a漢次c"))
    );
    assert_eq!(app.text, "a漢c");
    assert_eq!(String::from(app.document.rope()), "a漢c");
    assert_eq!(app.history.len(), 1);

    let _ = context.run_headless_ui(ime_commit_input(0.3, ""), |ui| app.show_editor(ui));
    assert_eq!(app.text, "a漢c");
    assert_eq!(String::from(app.document.rope()), "a漢c");
    assert_eq!(app.history.len(), 1);
}

#[test]
fn active_ime_commit_survives_same_frame_focus_transfer_in_both_modes() {
    for view in [DocumentView::Text, DocumentView::Markdown] {
        let source = "abc";
        let base_selection = Selection::new(1, 2);
        let mut app = NoterApp {
            text: source.to_owned(),
            document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
            selection: base_selection,
            pending_selection_restore: Some(base_selection),
            view,
            ..NoterApp::default()
        };
        let context = egui::Context::default();
        let other_control = egui::Id::unique(("ime-focus-transfer", view.label()));
        let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.0), |ui| app.show_editor(ui));
        let _ = context.run_headless_ui(ime_preedit_input(0.1, "仮"), |ui| app.show_editor(ui));

        let _ = context.run_headless_ui(ime_commit_input(0.2, "漢"), |ui| {
            ui.memory_mut(|memory| memory.request_focus(other_control));
            app.show_editor(ui);
        });

        assert_eq!(app.text, "a漢c", "{view:?}");
        assert_eq!(String::from(app.document.rope()), "a漢c", "{view:?}");
        assert_eq!(app.selection, Selection::caret(4), "{view:?}");
        assert_eq!(app.history.len(), 1, "{view:?}");
        assert_eq!(context.memory(egui::Memory::focused), Some(other_control));
    }
}

#[test]
fn active_ime_commit_precedes_same_frame_destructive_shortcut() {
    for view in [DocumentView::Text, DocumentView::Markdown] {
        let source = "abc";
        let base_selection = Selection::new(1, 2);
        let mut app = NoterApp {
            text: source.to_owned(),
            document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
            selection: base_selection,
            pending_selection_restore: Some(base_selection),
            view,
            ..NoterApp::default()
        };
        let context = egui::Context::default();
        theme::configure_styles(&context);
        let _ = context.run_headless_ui(ui_input(1_000.0, 700.0, 0.0), |ui| {
            app.render_frame(ui);
        });
        let _ = context.run_headless_ui(ime_preedit_input(0.1, "仮"), |ui| {
            app.render_frame(ui);
        });
        let mut new_then_commit = ui_input(1_000.0, 700.0, 0.2);
        new_then_commit.events = vec![
            key_press(egui::Modifiers::COMMAND, egui::Key::N),
            egui::Event::Ime(egui::ImeEvent::Commit("漢".to_owned())),
        ];

        let _ = context.run_headless_ui(new_then_commit, |ui| app.render_frame(ui));

        assert_eq!(app.text, "a漢c", "{view:?}");
        assert_eq!(String::from(app.document.rope()), "a漢c", "{view:?}");
        assert_eq!(app.selection, Selection::caret(4), "{view:?}");
        assert_eq!(app.history.len(), 1, "{view:?}");
        assert_eq!(
            app.lifecycle.pending_intent(),
            Some(PendingAbandonAction::New),
            "{view:?}"
        );
    }
}

#[test]
fn full_render_routes_active_ime_commit_only_to_the_document() {
    use crate::crash_recovery::CrashRecoverySession;

    for view in [DocumentView::Text, DocumentView::Markdown] {
        let recovery = tempdir().expect("tempdir");
        let source = "abc";
        let base_selection = Selection::new(1, 2);
        let mut app = NoterApp {
            text: source.to_owned(),
            document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
            selection: base_selection,
            pending_selection_restore: Some(base_selection),
            view,
            crash_recovery: CrashRecoverySession::open_at(recovery.path()),
            ..NoterApp::default()
        };
        let context = egui::Context::default();
        theme::configure_styles(&context);
        let _ = context.run_headless_ui(ui_input(1_000.0, 700.0, 0.0), |ui| app.render_frame(ui));
        let _ = context.run_headless_ui(ime_preedit_input(0.1, "仮"), |ui| app.render_frame(ui));
        app.find_bar.open(false, &app.text, Selection::caret(0));

        let _ = context.run_headless_ui(ime_commit_input(0.2, "漢"), |ui| app.render_frame(ui));

        assert_eq!(app.text, "a漢c", "{view:?}");
        assert_eq!(String::from(app.document.rope()), "a漢c", "{view:?}");
        assert_eq!(app.selection, Selection::caret(4), "{view:?}");
        assert_eq!(app.history.len(), 1, "{view:?}");
        assert!(!app.find_bar.has_query(), "{view:?}");
        assert!(app.find_bar.owns_text_focus(&context), "{view:?}");
    }
}

#[test]
fn full_render_removes_ime_commit_before_later_text_controls() {
    use crate::crash_recovery::CrashRecoverySession;

    let recovery = tempdir().expect("tempdir");
    let source = "abc";
    let base_selection = Selection::new(1, 2);
    let mut app = NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        selection: base_selection,
        pending_selection_restore: Some(base_selection),
        crash_recovery: CrashRecoverySession::open_at(recovery.path()),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    theme::configure_styles(&context);
    let _ = context.run_headless_ui(ui_input(1_000.0, 700.0, 0.0), |ui| app.render_frame(ui));
    let _ = context.run_headless_ui(ime_preedit_input(0.1, "仮"), |ui| app.render_frame(ui));
    app.go_to_line.open(1);

    let _ = context.run_headless_ui(ime_commit_input(0.2, "漢"), |ui| app.render_frame(ui));

    assert_eq!(app.text, "a漢c");
    assert_eq!(String::from(app.document.rope()), "a漢c");
    assert_eq!(app.history.len(), 1);
    assert_eq!(app.go_to_line.input_for_test(), "1");
    assert!(app.go_to_line.owns_text_focus(&context));
}

#[test]
fn markdown_ime_preedit_uses_the_same_commit_boundary() {
    let source = "abc";
    let base_selection = Selection::new(1, 2);
    let mut app = NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        selection: base_selection,
        pending_selection_restore: Some(base_selection),
        view: DocumentView::Markdown,
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.0), |ui| app.show_editor(ui));

    let first = context.run_headless_ui(ime_preedit_input(0.1, "仮"), |ui| app.show_editor(ui));
    assert!(
        rendered_text(&first)
            .iter()
            .any(|(text, _)| text.contains("a仮c"))
    );
    assert_eq!(app.text, source);
    assert_eq!(String::from(app.document.rope()), source);
    assert_eq!(app.selection, base_selection);
    assert!(!app.document.is_dirty());
    assert!(!app.history.can_undo());
    assert!(app.crash_recovery.next_persist_delay().is_none());

    let second =
        context.run_headless_ui(ime_preedit_input(0.2, "仮名"), |ui| app.show_editor(ui));
    assert!(
        rendered_text(&second)
            .iter()
            .any(|(text, _)| text.contains("a仮名c"))
    );
    assert_eq!(app.text, source);
    assert_eq!(app.history.len(), 0);

    let _ = context.run_headless_ui(ime_commit_input(0.3, "漢"), |ui| app.show_editor(ui));
    assert_eq!(app.text, "a漢c");
    assert_eq!(String::from(app.document.rope()), "a漢c");
    assert_eq!(app.selection, Selection::caret(4));
    assert_eq!(app.history.len(), 1);
    app.execute_edit_command(EditCommand::Undo, &context);
    assert_eq!(app.text, source);
    assert_eq!(app.selection, base_selection);

    let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.4), |ui| app.show_editor(ui));
    let _ = context.run_headless_ui(ime_preedit_input(0.5, "仮"), |ui| app.show_editor(ui));
    let _ = context.run_headless_ui(ime_commit_input(0.6, ""), |ui| app.show_editor(ui));
    let restored = context.run_headless_ui(ui_input(800.0, 600.0, 0.7), |ui| app.show_editor(ui));
    assert!(
        rendered_text(&restored)
            .iter()
            .any(|(text, _)| text.contains(source))
    );
    assert_eq!(app.text, source);
    assert_eq!(String::from(app.document.rope()), source);
    assert_eq!(app.selection, base_selection);
    assert!(!app.history.can_undo());
    assert!(app.history.can_redo());
    assert!(!app.document.is_dirty());
    assert!(app.crash_recovery.next_persist_delay().is_none());
}

#[test]
fn text_editor_discards_widget_local_undo_snapshots() {
    let context = egui::Context::default();
    let mut app = NoterApp {
        text: "bounded history".to_owned(),
        pending_selection_restore: Some(Selection::caret("bounded history".len())),
        ..NoterApp::default()
    };
    let editor_id = app.editor_id();

    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(640.0);
        let _ = app.show_text_editor(ui);
    });
    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Text("!".to_owned()));
    let _ = context.run_headless_ui(input, |ui| {
        ui.set_width(640.0);
        let outcome = app.show_text_editor(ui);
        assert!(outcome.changed);
    });
    assert_eq!(app.text, "bounded history!");

    let state = egui::TextEdit::load_state(&context, editor_id)
        .expect("the rendered editor should persist its state");
    let cursor = state
        .cursor
        .char_range()
        .unwrap_or_else(|| egui::text::CCursorRange::one(egui::text::CCursor::new(0)));
    let current = (cursor, app.text);
    assert!(!state.undoer().has_undo(&current));
    assert!(!state.undoer().has_redo(&current));
}

#[test]
fn text_editor_has_a_stable_accessible_name() {
    let context = egui::Context::default();
    context.enable_accesskit();
    let source = "Accessible source";
    let mut app = NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        ..NoterApp::default()
    };

    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(640.0);
        assert!(!app.show_text_editor(ui).changed);
    });

    assert_eq!(
        accesskit_role_and_value(&output, "Document text editor"),
        (
            egui::accesskit::Role::MultilineTextInput,
            Some(source.to_owned())
        )
    );
}

#[test]
fn text_editor_projects_cr_only_lines_without_changing_authoritative_source() {
    let source = "one\rtwo\rthree";
    let mut app = text_mode_test_app(source, Selection::caret(0));
    let context = egui::Context::default();
    context.enable_accesskit();

    let output = context.run_headless_ui(ui_input(800.0, 600.0, 0.0), |ui| app.show_editor(ui));

    assert_eq!(
        accesskit_value(&output, TEXT_EDITOR_ACCESSIBLE_NAME),
        "one\ntwo\nthree"
    );
    assert_eq!(app.text, source);
    assert_eq!(String::from(app.document.rope()), source);
}

#[test]
fn text_editor_deletes_crlf_atomically_in_both_directions() {
    for (selection, key) in [
        (Selection::caret(3), egui::Key::Backspace),
        (Selection::caret(1), egui::Key::Delete),
    ] {
        let source = "a\r\nb";
        let mut app = text_mode_test_app(source, selection);
        let context = egui::Context::default();
        let _ = show_text_test_frame(&mut app, &context, 0.0, Vec::new());

        let _ = show_text_test_frame(
            &mut app,
            &context,
            0.1,
            vec![key_press(egui::Modifiers::NONE, key)],
        );

        assert_eq!(app.text, "ab", "{key:?}");
        assert_eq!(String::from(app.document.rope()), "ab", "{key:?}");
        assert_eq!(app.selection, Selection::caret(1), "{key:?}");
        assert_eq!(app.history.len(), 1, "{key:?}");
        app.execute_edit_command(EditCommand::Undo, &context);
        assert_eq!(app.text, source, "{key:?}");
        assert_eq!(app.selection, selection, "{key:?}");
        app.execute_edit_command(EditCommand::Redo, &context);
        assert_eq!(app.text, "ab", "{key:?}");
    }
}

#[test]
fn text_editor_canonicalizes_directional_crlf_midpoint_selections() {
    for (selection, expected) in [
        (Selection::caret(2), Selection::caret(1)),
        (Selection::new(1, 2), Selection::new(1, 3)),
        (Selection::new(3, 2), Selection::new(3, 1)),
    ] {
        let mut app = text_mode_test_app("a\r\nb", selection);
        let context = egui::Context::default();

        let _ = show_text_test_frame(&mut app, &context, 0.0, Vec::new());

        assert_eq!(app.selection, expected, "{selection:?}");
        assert_eq!(app.text, "a\r\nb");
    }
}

#[test]
fn text_editor_enter_uses_uniform_default_and_mixed_nearest_endings() {
    let default = noter::core::line_endings::LineEnding::platform_default().as_str();
    let cases = [
        ("a\nb", Selection::caret(1), "a\n\nb".to_owned()),
        ("a\r\nb", Selection::caret(1), "a\r\n\r\nb".to_owned()),
        ("a\rb", Selection::caret(1), "a\r\rb".to_owned()),
        ("ab", Selection::caret(1), format!("a{default}b")),
        (
            "a\r\nb\nc\r",
            Selection::caret(0),
            "\r\na\r\nb\nc\r".to_owned(),
        ),
        (
            "a\r\nb\nc\r",
            Selection::caret(4),
            "a\r\nb\r\n\nc\r".to_owned(),
        ),
    ];

    for (source, selection, expected) in cases {
        let mut app = text_mode_test_app(source, selection);
        let context = egui::Context::default();
        let _ = show_text_test_frame(&mut app, &context, 0.0, Vec::new());
        let _ = show_text_test_frame(
            &mut app,
            &context,
            0.1,
            vec![key_press(egui::Modifiers::NONE, egui::Key::Enter)],
        );

        assert_eq!(app.text, expected, "source {source:?}");
        assert_eq!(
            String::from(app.document.rope()),
            expected,
            "source {source:?}"
        );
        assert_eq!(app.history.len(), 1, "source {source:?}");
    }
}

#[test]
fn text_editor_normalizes_multiline_paste_and_preserves_unrelated_endings() {
    let source = "head\r\nHERE\nkeep\rtail";
    let selection = Selection::new(6, 10);
    let expected = "head\r\nA\r\nB\r\nC\r\nD\nkeep\rtail";
    let mut app = text_mode_test_app(source, selection);
    let context = egui::Context::default();
    let _ = show_text_test_frame(&mut app, &context, 0.0, Vec::new());

    let _ = show_text_test_frame(
        &mut app,
        &context,
        0.1,
        vec![egui::Event::Paste("A\nB\r\nC\rD".to_owned())],
    );

    assert_eq!(app.text, expected);
    assert_eq!(String::from(app.document.rope()), expected);
    assert_eq!(app.history.len(), 1);
    app.execute_edit_command(EditCommand::Undo, &context);
    assert_eq!(app.text, source);
    assert_eq!(app.selection, selection);
    app.execute_edit_command(EditCommand::Redo, &context);
    assert_eq!(app.text, expected);
}

#[test]
fn text_mode_menu_paste_uses_the_same_source_projection_transaction() {
    let source = "head\r\nHERE\nkeep\rtail";
    let selection = Selection::new(6, 10);
    let expected = "head\r\nA\r\nB\r\nC\r\nD\nkeep\rtail";
    let mut app = text_mode_test_app(source, selection);
    let context = egui::Context::default();
    let mut input = ui_input(800.0, 600.0, 0.0);
    input.events = vec![egui::Event::Paste("A\nB\r\nC\rD".to_owned())];

    let _ = context.run_headless_ui(input, |ui| app.clipboard_paste(ui.ctx()));

    assert_eq!(app.text, expected);
    assert_eq!(String::from(app.document.rope()), expected);
    assert_eq!(app.history.len(), 1);
    app.execute_edit_command(EditCommand::Undo, &context);
    assert_eq!(app.text, source);
    assert_eq!(app.selection, selection);
}

#[test]
fn native_text_copy_and_cut_use_exact_source_bytes() {
    let source = "a\r\nb\rc\n";
    let selection = Selection::new(1, 3);
    for event in [egui::Event::Copy, egui::Event::Cut] {
        let mut app = text_mode_test_app(source, selection);
        let context = egui::Context::default();
        let _ = show_text_test_frame(&mut app, &context, 0.0, Vec::new());

        let output = show_text_test_frame(&mut app, &context, 0.1, vec![event.clone()]);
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
            assert_eq!(app.text, "ab\rc\n");
            assert_eq!(app.history.len(), 1);
            app.execute_edit_command(EditCommand::Undo, &context);
            assert_eq!(app.text, source);
            assert_eq!(app.selection, selection);
        } else {
            assert_eq!(app.text, source);
            assert!(!app.history.can_undo());
        }
    }
}

#[test]
fn native_text_copy_and_cut_respect_ime_terminal_order() {
    for action in [egui::Event::Copy, egui::Event::Cut] {
        for commit in [false, true] {
            for action_first in [false, true] {
                let mut app = document_ime_test_app(DocumentView::Text);
                let context = egui::Context::default();
                theme::configure_styles(&context);
                let _ = show_document_test_frame(&mut app, &context, 0.0, Vec::new());
                let _ = show_document_test_frame(
                    &mut app,
                    &context,
                    0.1,
                    vec![egui::Event::Ime(egui::ImeEvent::Preedit {
                        text: "漢".to_owned(),
                        active_range_chars: None,
                    })],
                );
                assert_eq!(active_document_ime_draft(&app), Some("a\r\n漢c"));

                let terminal = if commit {
                    egui::Event::Ime(egui::ImeEvent::Commit("漢".to_owned()))
                } else {
                    egui::Event::Ime(egui::ImeEvent::Preedit {
                        text: String::new(),
                        active_range_chars: None,
                    })
                };
                let events = if action_first {
                    vec![action.clone(), terminal]
                } else {
                    vec![terminal, action.clone()]
                };
                let first = show_document_test_frame(&mut app, &context, 0.2, events);
                assert_eq!(copied_text(&first).len(), 0);
                if action_first {
                    assert_eq!(active_document_ime_draft(&app), Some("a\r\n漢c"));
                    assert_eq!(app.text, "a\r\nbc");
                    assert_eq!(String::from(app.document.rope()), "a\r\nbc");
                    assert_eq!(app.selection, Selection::new(3, 4));
                    assert!(!app.history.can_undo());
                } else {
                    assert_eq!(active_document_ime_draft(&app), None);
                    assert_eq!(app.text, if commit { "a\r\n漢c" } else { "a\r\nbc" });
                    assert_eq!(app.history.len(), usize::from(commit));
                }

                let second = show_document_test_frame(&mut app, &context, 0.3, Vec::new());
                let copied = copied_text(&second);
                let cut_after_cancel =
                    !action_first && !commit && matches!(action, egui::Event::Cut);
                let clipboard_after_cancel = !action_first && !commit;
                let expected = if commit {
                    "a\r\n漢c"
                } else if cut_after_cancel {
                    "a\r\nc"
                } else {
                    "a\r\nbc"
                };
                assert_eq!(active_document_ime_draft(&app), None);
                assert_eq!(app.text, expected);
                assert_eq!(String::from(app.document.rope()), expected);
                assert_eq!(
                    copied,
                    if clipboard_after_cancel {
                        vec!["b"]
                    } else {
                        vec![]
                    }
                );
                assert_eq!(app.history.len(), usize::from(commit || cut_after_cancel));
                assert_eq!(
                    app.selection,
                    if commit {
                        Selection::caret(6)
                    } else if cut_after_cancel {
                        Selection::caret(3)
                    } else {
                        Selection::new(3, 4)
                    }
                );
                if commit || cut_after_cancel {
                    app.execute_edit_command(EditCommand::Undo, &context);
                    assert_eq!(app.text, "a\r\nbc");
                    assert_eq!(String::from(app.document.rope()), "a\r\nbc");
                    assert_eq!(app.selection, Selection::new(3, 4));
                }
            }
        }
    }
}

#[test]
fn menu_copy_and_cut_respect_text_and_markdown_ime_terminal_order() {
    for view in [DocumentView::Text, DocumentView::Markdown] {
        for action in [EditCommand::Copy, EditCommand::Cut] {
            for commit in [false, true] {
                for action_first in [false, true] {
                    let mut app = document_ime_test_app(view);
                    let context = egui::Context::default();
                    theme::configure_styles(&context);
                    let _ = show_document_test_frame(&mut app, &context, 0.0, Vec::new());
                    let _ = show_document_test_frame(
                        &mut app,
                        &context,
                        0.1,
                        vec![egui::Event::Ime(egui::ImeEvent::Preedit {
                            text: "漢".to_owned(),
                            active_range_chars: None,
                        })],
                    );
                    assert_eq!(active_document_ime_draft(&app), Some("a\r\n漢c"));
                    assert_eq!(app.text, "a\r\nbc");
                    assert_eq!(app.selection, Selection::new(3, 4));
                    assert!(!app.history.can_undo());

                    let terminal = if commit {
                        egui::Event::Ime(egui::ImeEvent::Commit("漢".to_owned()))
                    } else {
                        egui::Event::Ime(egui::ImeEvent::Preedit {
                            text: String::new(),
                            active_range_chars: None,
                        })
                    };
                    let mut copied = Vec::new();
                    if action_first {
                        let output = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.2), |ui| {
                            app.execute_edit_command(action, ui.ctx());
                        });
                        copied.extend(copied_text(&output).into_iter().map(str::to_owned));
                        assert_eq!(active_document_ime_draft(&app), Some("a\r\n漢c"));
                        assert_eq!(app.text, "a\r\nbc");
                        assert_eq!(String::from(app.document.rope()), "a\r\nbc");
                        assert_eq!(app.selection, Selection::new(3, 4));
                        assert!(!app.history.can_undo());
                        let output =
                            show_document_test_frame(&mut app, &context, 0.3, vec![terminal]);
                        copied.extend(copied_text(&output).into_iter().map(str::to_owned));
                    } else {
                        let output =
                            show_document_test_frame(&mut app, &context, 0.2, vec![terminal]);
                        copied.extend(copied_text(&output).into_iter().map(str::to_owned));
                        let output = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.3), |ui| {
                            app.execute_edit_command(action, ui.ctx());
                        });
                        copied.extend(copied_text(&output).into_iter().map(str::to_owned));
                    }

                    assert_eq!(active_document_ime_draft(&app), None);
                    let cut_after_cancel = !action_first && !commit && action == EditCommand::Cut;
                    let expected = if commit {
                        "a\r\n漢c"
                    } else if cut_after_cancel {
                        "a\r\nc"
                    } else {
                        "a\r\nbc"
                    };
                    assert_eq!(
                        app.text, expected,
                        "{view:?} {action:?} {commit} {action_first}"
                    );
                    assert_eq!(String::from(app.document.rope()), expected);
                    let copy_after_cancel = !action_first && !commit && action == EditCommand::Copy;
                    assert_eq!(
                        copied,
                        if copy_after_cancel || cut_after_cancel {
                            vec!["b"]
                        } else {
                            vec![]
                        }
                    );
                    let changed = commit || cut_after_cancel;
                    assert_eq!(app.history.len(), usize::from(changed));
                    if changed {
                        app.execute_edit_command(EditCommand::Undo, &context);
                        assert_eq!(app.text, "a\r\nbc");
                    }
                }
            }
        }
    }
}

#[test]
fn logical_copy_and_cut_shortcuts_respect_ime_terminal_order() {
    let command = egui::Modifiers {
        ctrl: true,
        command: true,
        ..egui::Modifiers::NONE
    };
    for view in [DocumentView::Text, DocumentView::Markdown] {
        for (action, key) in [
            (EditCommand::Copy, egui::Key::C),
            (EditCommand::Cut, egui::Key::X),
        ] {
            for commit in [false, true] {
                for action_first in [false, true] {
                    let mut app = document_ime_test_app(view);
                    let context = egui::Context::default();
                    theme::configure_styles(&context);
                    let _ = show_document_test_frame(&mut app, &context, 0.0, Vec::new());
                    let _ = show_document_test_frame(
                        &mut app,
                        &context,
                        0.1,
                        vec![egui::Event::Ime(egui::ImeEvent::Preedit {
                            text: "漢".to_owned(),
                            active_range_chars: None,
                        })],
                    );
                    let terminal = if commit {
                        egui::Event::Ime(egui::ImeEvent::Commit("漢".to_owned()))
                    } else {
                        egui::Event::Ime(egui::ImeEvent::Preedit {
                            text: String::new(),
                            active_range_chars: None,
                        })
                    };
                    let shortcut = key_press(command, key);
                    let events = if action_first {
                        vec![shortcut, terminal]
                    } else {
                        vec![terminal, shortcut]
                    };
                    let first = show_document_test_frame(&mut app, &context, 0.2, events);
                    let second = show_document_test_frame(&mut app, &context, 0.3, Vec::new());
                    let mut copied = copied_text(&first)
                        .into_iter()
                        .chain(copied_text(&second))
                        .map(str::to_owned)
                        .collect::<Vec<_>>();
                    copied.sort();

                    assert_eq!(active_document_ime_draft(&app), None);
                    let cut_after_cancel = !action_first && !commit && action == EditCommand::Cut;
                    let expected = if commit {
                        "a\r\n漢c"
                    } else if cut_after_cancel {
                        "a\r\nc"
                    } else {
                        "a\r\nbc"
                    };
                    assert_eq!(
                        app.text, expected,
                        "{view:?} {action:?} {commit} {action_first}"
                    );
                    assert_eq!(String::from(app.document.rope()), expected);
                    let clipboard_after_cancel = !action_first && !commit;
                    assert_eq!(
                        copied,
                        if clipboard_after_cancel {
                            vec!["b"]
                        } else {
                            vec![]
                        }
                    );
                    let changed = commit || cut_after_cancel;
                    assert_eq!(app.history.len(), usize::from(changed));
                    if changed {
                        app.execute_edit_command(EditCommand::Undo, &context);
                        assert_eq!(app.text, "a\r\nbc");
                    }
                }
            }
        }
    }
}

#[test]
fn native_markdown_copy_and_cut_can_defer_an_isolated_ime_terminal() {
    for action in [egui::Event::Copy, egui::Event::Cut] {
        for commit in [false, true] {
            let mut app = document_ime_test_app(DocumentView::Markdown);
            let context = egui::Context::default();
            theme::configure_styles(&context);
            let _ = show_document_test_frame(&mut app, &context, 0.0, Vec::new());
            let _ = show_document_test_frame(
                &mut app,
                &context,
                0.1,
                vec![egui::Event::Ime(egui::ImeEvent::Preedit {
                    text: "漢".to_owned(),
                    active_range_chars: None,
                })],
            );
            let terminal = if commit {
                egui::Event::Ime(egui::ImeEvent::Commit("漢".to_owned()))
            } else {
                egui::Event::Ime(egui::ImeEvent::Preedit {
                    text: String::new(),
                    active_range_chars: None,
                })
            };

            let first =
                show_document_test_frame(&mut app, &context, 0.2, vec![action.clone(), terminal]);
            assert_eq!(copied_text(&first).len(), 0);
            assert_eq!(app.text, "a\r\nbc");
            assert_eq!(active_document_ime_draft(&app), Some("a\r\n漢c"));
            assert!(!app.history.can_undo());

            let second = show_document_test_frame(&mut app, &context, 0.3, Vec::new());
            assert_eq!(copied_text(&second).len(), 0);
            assert_eq!(active_document_ime_draft(&app), None);
            let expected = if commit { "a\r\n漢c" } else { "a\r\nbc" };
            assert_eq!(app.text, expected);
            assert_eq!(String::from(app.document.rope()), expected);
            assert_eq!(app.history.len(), usize::from(commit));
        }
    }
}

#[test]
fn text_ime_normalizes_crlf_commit_and_cancel_without_leaking_a_draft() {
    let source = "a\r\nb";
    let selection = Selection::new(3, 4);
    let mut app = text_mode_test_app(source, selection);
    let context = egui::Context::default();
    let _ = show_text_test_frame(&mut app, &context, 0.0, Vec::new());

    let preedit =
        context.run_headless_ui(ime_preedit_input(0.1, "仮\n名"), |ui| app.show_editor(ui));
    assert!(
        rendered_text(&preedit)
            .iter()
            .any(|(text, _)| text.contains("a\n仮\n名"))
    );
    assert_eq!(app.text, source);
    assert_eq!(String::from(app.document.rope()), source);

    let _ = context.run_headless_ui(ime_commit_input(0.2, "漢\n字"), |ui| app.show_editor(ui));
    assert_eq!(app.text, "a\r\n漢\r\n字");
    assert_eq!(app.selection, Selection::caret(11));
    assert_eq!(app.history.len(), 1);
    app.execute_edit_command(EditCommand::Undo, &context);
    assert_eq!(app.text, source);
    assert_eq!(app.selection, selection);

    let _ = show_text_test_frame(&mut app, &context, 0.3, Vec::new());
    let _ = context.run_headless_ui(ime_preedit_input(0.4, "仮\n名"), |ui| app.show_editor(ui));
    let _ = context.run_headless_ui(ime_preedit_input(0.5, ""), |ui| app.show_editor(ui));
    let _ = show_text_test_frame(&mut app, &context, 0.6, Vec::new());
    assert_eq!(app.text, source);
    assert_eq!(String::from(app.document.rope()), source);
    assert_eq!(app.selection, selection);
    assert!(!app.history.can_undo());
    assert!(app.history.can_redo());
}

#[test]
fn text_ime_inserts_each_newline_only_commit_once_with_local_endings() {
    for (source, expected, caret) in [
        ("a\nb", "a\n\nb", 2),
        ("a\r\nb", "a\r\n\r\nb", 3),
        ("a\rb", "a\r\rb", 2),
    ] {
        for payload in ["\n", "\r", "\r\n"] {
            let mut app = text_mode_test_app(source, Selection::caret(1));
            let context = egui::Context::default();
            let _ = show_text_test_frame(&mut app, &context, 0.0, Vec::new());

            let _ = context.run_headless_ui(ime_commit_input(0.1, payload), |ui| {
                app.show_editor(ui);
            });

            assert_eq!(app.text, expected, "source {source:?}, payload {payload:?}");
            assert_eq!(
                String::from(app.document.rope()),
                expected,
                "source {source:?}, payload {payload:?}"
            );
            assert_eq!(app.selection, Selection::caret(caret));
            assert_eq!(app.history.len(), 1);
            app.execute_edit_command(EditCommand::Undo, &context);
            assert_eq!(app.text, source);
            assert_eq!(app.selection, Selection::caret(1));
        }
    }
}

#[test]
fn text_ime_deduplicates_enter_and_newline_commit_during_preedit() {
    for payload in ["\n", "\r", "\r\n"] {
        let source = "a\r\nb";
        let mut app = text_mode_test_app(source, Selection::caret(1));
        let context = egui::Context::default();
        let _ = show_text_test_frame(&mut app, &context, 0.0, Vec::new());
        let _ = context.run_headless_ui(ime_preedit_input(0.1, "draft"), |ui| {
            app.show_editor(ui);
        });
        assert!(app.text_ime_composition.is_some());

        let _ = show_text_test_frame(
            &mut app,
            &context,
            0.2,
            vec![
                key_press(egui::Modifiers::NONE, egui::Key::Enter),
                egui::Event::Ime(egui::ImeEvent::Commit(payload.to_owned())),
            ],
        );

        assert_eq!(app.text, "a\r\n\r\nb", "payload {payload:?}");
        assert_eq!(String::from(app.document.rope()), "a\r\n\r\nb");
        assert_eq!(app.selection, Selection::caret(3));
        assert!(app.text_ime_composition.is_none());
        assert_eq!(app.history.len(), 1);
    }
}

#[test]
fn text_ime_rejected_crlf_terminals_never_publish_the_preedit_draft() {
    for paired_enter in [false, true] {
        let source = "a\r\nb";
        let selection = Selection::new(3, 4);
        let mut app = text_mode_test_app(source, selection);
        let context = egui::Context::default();
        let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.0), |ui| {
            assert!(!app.show_text_editor_with_limit(ui, source.len()).changed);
        });
        let _ = context.run_headless_ui(ime_preedit_input(0.1, "x"), |ui| {
            assert!(!app.show_text_editor_with_limit(ui, source.len()).changed);
        });
        assert_eq!(
            app.text_ime_composition
                .as_ref()
                .map(|composition| composition.draft.as_str()),
            Some("a\r\nx")
        );

        let mut terminal = ime_commit_input(0.2, "\n");
        if paired_enter {
            terminal
                .events
                .insert(0, key_press(egui::Modifiers::NONE, egui::Key::Enter));
        }
        let _ = context.run_headless_ui(terminal, |ui| {
            assert!(!app.show_text_editor_with_limit(ui, source.len()).changed);
        });

        assert_eq!(app.text, source, "paired_enter={paired_enter}");
        assert_eq!(String::from(app.document.rope()), source);
        assert_eq!(app.selection, selection);
        assert!(app.text_ime_composition.is_none());
        assert!(!app.history.can_undo());
    }
}

#[test]
fn text_editor_enforces_source_byte_limits_across_crlf_projection() {
    let context = egui::Context::default();
    let mut app = text_mode_test_app("a\r\nb", Selection::new(1, 3));
    let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.0), |ui| {
        assert!(!app.show_text_editor_with_limit(ui, 4).changed);
    });
    let mut replacement = ui_input(800.0, 600.0, 0.1);
    replacement.events = vec![egui::Event::Paste("é".to_owned())];
    let _ = context.run_headless_ui(replacement, |ui| {
        assert!(app.show_text_editor_with_limit(ui, 4).changed);
    });
    assert_eq!(app.text, "aéb");

    let mut app = text_mode_test_app("a\r\nb", Selection::new(3, 4));
    let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.2), |ui| {
        assert!(!app.show_text_editor_with_limit(ui, 4).changed);
    });
    let mut newline = ui_input(800.0, 600.0, 0.3);
    newline.events = vec![egui::Event::Paste("\n".to_owned())];
    let _ = context.run_headless_ui(newline, |ui| {
        assert!(!app.show_text_editor_with_limit(ui, 4).changed);
    });
    assert_eq!(app.text, "a\r\nb");
    assert!(app.error_msg.as_deref().is_some_and(|message| {
        message.contains("4-byte safety limit")
            && message.contains("remaining budget was preserved")
    }));
}

#[test]
fn text_editor_bounds_paste_before_widget_layout_and_reports_the_limit() {
    let context = egui::Context::default();
    let mut app = NoterApp {
        text: "text".to_owned(),
        pending_selection_restore: Some(Selection::caret(4)),
        ..NoterApp::default()
    };

    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(640.0);
        assert!(!app.show_text_editor_with_limit(ui, 8).changed);
    });
    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Paste("12345é".to_owned()));
    let _ = context.run_headless_ui(input, |ui| {
        ui.set_width(640.0);
        assert!(app.show_text_editor_with_limit(ui, 8).changed);
    });

    assert_eq!(app.text, "text1234");
    assert!(app.error_msg.as_deref().is_some_and(|message| {
        message.contains("8-byte safety limit")
            && message.contains("remaining budget was preserved")
    }));
}

#[test]
fn first_keystroke_after_text_undo_replaces_the_restored_selection() {
    let document = Document::from_bytes(b"abc").expect("fixture should load");
    let mut app = NoterApp {
        text: "abc".to_owned(),
        document,
        selection: Selection::new(1, 2),
        ..NoterApp::default()
    };
    app.text = "aBc".to_owned();
    app.record_editor_change(EditorFrameOutcome {
        changed: true,
        selection: Selection::caret(2),
        origin: EditOrigin::TextInput,
        observed_at: EditTimestamp::default(),
    });
    let editor_id = app.editor_id();
    let context = egui::Context::default();
    context.memory_mut(|memory| memory.request_focus(editor_id));

    app.execute_edit_command(EditCommand::Undo, &egui::Context::default());
    assert_eq!(app.editor_id(), editor_id);
    assert_eq!(app.pending_selection_restore, Some(Selection::new(1, 2)));

    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Text("X".to_owned()));
    let _ = context.run_headless_ui(input, |ui| {
        ui.set_width(900.0);
        app.render_frame(ui);
    });

    assert_eq!(app.text, "aXc");
    assert_eq!(app.document.rope().to_string(), "aXc");
    assert!(app.history.can_undo());
    assert!(!app.history.can_redo());
}

#[test]
fn failed_editor_change_restores_the_authoritative_document() {
    let mut app = NoterApp::default();
    app.document
        .replace_text("authoritative text")
        .expect("the authoritative fixture should advance the revision");
    app.text = "unrecorded editor text".to_owned();
    app.markdown_editor.activate_first_block(&app.text);
    let previous_editor_serial = app.document_editor_serial;

    let before = String::from(app.document.rope());
    let transaction = EditTransaction::between(
        app.document.revision(),
        &before,
        &app.text,
        Selection::caret(0),
        Selection::caret(app.text.len()),
        EditOrigin::TextInput,
        EditTimestamp::default(),
    )
    .expect("fixture selections should be valid")
    .expect("fixture text should differ");
    app.record_editor_change_with(&transaction, |_, _| Err(EditError::RevisionExhausted));

    assert_eq!(app.text, "authoritative text");
    assert_eq!(
        app.document_editor_serial,
        previous_editor_serial.wrapping_add(1)
    );
    assert!(!app.markdown_editor.is_editing());
    assert!(
        app.error_msg
            .as_deref()
            .is_some_and(|message| message.contains("restored to the last authoritative text"))
    );

    let context = egui::Context::default();
    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        app.request_close(ui.ctx());
    });
    assert!(app.document.is_dirty());
    assert_eq!(
        app.lifecycle.pending_intent(),
        Some(PendingAbandonAction::Quit)
    );
    assert!(
        output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&egui::ViewportCommand::CancelClose)
    );
}

#[test]
fn top_menu_aligns_mode_and_theme_controls_opposite_the_application_menus() {
    let mut app = NoterApp {
        view: DocumentView::Markdown,
        theme_prefs: AppTheme::System.into_preferences(),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    context.enable_accesskit();
    theme::configure_styles(&context);
    let output = show_menu_frame(&mut app, &context, ui_input(1_200.0, 760.0, 0.0));
    let text = rendered_text(&output);
    let file = text_position(&text, "File");
    let edit = text_position(&text, "Edit");
    let view = text_position(&text, "View");
    let help = text_position(&text, "Help");
    let mode = text_position(&text, "Mode");
    let plain_text = text_position(&text, "Text");
    let markdown = text_position(&text, "Markdown");
    let theme = text_position(&text, "Theme");
    let system = text_position(&text, "System");
    let theme_bounds = accesskit_bounds(&output, "Theme: System");

    assert!(file.x < edit.x);
    assert!(edit.x < view.x);
    assert!(view.x < help.x);
    assert!(help.x < mode.x);
    assert!(mode.x < plain_text.x);
    assert!(plain_text.x < markdown.x);
    assert!(markdown.x < theme.x);
    assert!(theme.x < system.x);
    assert!(system.x > 1_130.0);
    assert!(
        theme_bounds.x1 <= 1_200.0,
        "Theme extends beyond the viewport: {theme_bounds:?}"
    );
    for position in [edit, view, help, mode, plain_text, markdown, theme, system] {
        assert!((file.y - position.y).abs() <= 2.0);
    }
}

#[test]
fn narrow_top_controls_use_labeled_menus_without_losing_mode_or_theme() {
    let mut app = NoterApp {
        view: DocumentView::Markdown,
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    context.enable_accesskit();
    theme::configure_styles(&context);
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(420.0, 300.0),
        )),
        ..Default::default()
    };
    let output = context.run_headless_ui(input, |ui| {
        let mut file_command = None;
        let mut edit_command = None;
        let mut view_command = None;
        app.show_menu(ui, &mut file_command, &mut edit_command, &mut view_command);
    });
    let text = rendered_text(&output);
    let file = text_position(&text, "File");
    let more_menu_position = text_position(&text, "More");
    let mode_control_position = text_position(&text, "Mode: Markdown");
    let theme = text_position(&text, "Theme: Dark");
    let more_menu_bounds = accesskit_bounds(&output, "More");
    let mode_control_bounds = accesskit_bounds(&output, "Mode: Markdown");
    let theme_bounds = accesskit_bounds(&output, "Theme: Dark");

    assert!(file.x < more_menu_position.x);
    assert!(more_menu_position.x < mode_control_position.x);
    assert!(mode_control_position.x < theme.x);
    assert!(
        more_menu_bounds.x1 <= mode_control_bounds.x0,
        "More and Mode overlap: {more_menu_bounds:?}, {mode_control_bounds:?}"
    );
    assert!(
        mode_control_bounds.x1 <= theme_bounds.x0,
        "Mode and Theme overlap: {mode_control_bounds:?}, {theme_bounds:?}"
    );
    assert!(
        theme_bounds.x1 <= 420.0,
        "Theme extends beyond the minimum viewport: {theme_bounds:?}"
    );
    for position in [more_menu_position, mode_control_position, theme] {
        assert!((file.y - position.y).abs() <= 2.0);
    }
    assert!(!text.iter().any(|(label, _)| label == "View"));
    assert!(!text.iter().any(|(label, _)| label == "Text"));
}

#[test]
fn compact_more_menu_keeps_wrap_and_zoom_pointer_reachable() {
    let mut app = NoterApp::default();
    let context = egui::Context::default();
    theme::configure_styles(&context);
    let viewport = egui::vec2(420.0, 300.0);
    let mut time = 0.0;

    let mut output = show_menu_frame(&mut app, &context, ui_input(viewport.x, viewport.y, time));
    time += 0.1;
    let _ = click_menu_label(&mut app, &context, &output, "More", viewport, time);
    time += 0.05;
    output = show_menu_frame(&mut app, &context, ui_input(viewport.x, viewport.y, time));
    time += 0.1;
    let _ = hover_menu_label(&mut app, &context, &output, "View", viewport, time);
    time += 0.5;
    output = show_menu_frame(&mut app, &context, ui_input(viewport.x, viewport.y, time));
    let labels = rendered_text(&output)
        .into_iter()
        .map(|(label, _)| label)
        .collect::<Vec<_>>();
    assert!(
        labels.iter().any(|label| label == "Word Wrap"),
        "{labels:?}"
    );
    time += 0.1;
    let _ = click_menu_label(&mut app, &context, &output, "Word Wrap", viewport, time);
    assert_eq!(app.text_wrap, TextWrap::Unwrapped);

    time += 0.05;
    output = show_menu_frame(&mut app, &context, ui_input(viewport.x, viewport.y, time));
    time += 0.1;
    let _ = click_menu_label(&mut app, &context, &output, "More", viewport, time);
    time += 0.05;
    output = show_menu_frame(&mut app, &context, ui_input(viewport.x, viewport.y, time));
    time += 0.1;
    let _ = hover_menu_label(&mut app, &context, &output, "View", viewport, time);
    time += 0.5;
    output = show_menu_frame(&mut app, &context, ui_input(viewport.x, viewport.y, time));
    time += 0.1;
    let _ = hover_menu_label(&mut app, &context, &output, "Zoom: 100%", viewport, time);
    time += 0.5;
    output = show_menu_frame(&mut app, &context, ui_input(viewport.x, viewport.y, time));
    time += 0.1;
    let _ = click_menu_label(&mut app, &context, &output, "Zoom In", viewport, time);

    assert_eq!(app.editor_zoom.percent(), 110);
}

#[test]
fn narrow_top_controls_keep_specialty_theme_labels_inside_the_viewport() {
    let mut app = NoterApp {
        view: DocumentView::Markdown,
        theme_prefs: AppTheme::AmberScreen.into_preferences(),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    context.enable_accesskit();
    theme::configure_styles(&context);
    AppTheme::AmberScreen.apply(&context);

    let output = show_menu_frame(&mut app, &context, ui_input(420.0, 300.0, 0.0));
    let text = rendered_text(&output);
    let mode_bounds = accesskit_bounds(&output, "Mode: Markdown");
    let theme_bounds = accesskit_bounds(&output, "Theme: Amber Screen");

    assert!(text.iter().any(|(label, _)| label == "Theme: Amber"));
    assert!(mode_bounds.x1 <= theme_bounds.x0);
    assert!(theme_bounds.x1 <= 420.0);
}

#[test]
fn switching_modes_carries_the_directional_source_selection() {
    let source = "# heading\n\nParagraph";
    let selection = Selection::new(9, 2);
    let mut app = NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        selection,
        ..NoterApp::default()
    };

    app.select_document_view(DocumentView::Markdown);
    assert_eq!(app.view, DocumentView::Markdown);
    assert_eq!(app.pending_selection_restore, Some(selection));

    app.pending_selection_restore = None;
    app.select_document_view(DocumentView::Text);
    assert_eq!(app.view, DocumentView::Text);
    assert_eq!(app.pending_selection_restore, Some(selection));
}

#[test]
fn requested_mode_change_commits_same_frame_markdown_input_before_reset() {
    let source = "# A";
    let selection = Selection::new(0, source.len());
    let mut app = NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        selection,
        pending_selection_restore: Some(selection),
        view: DocumentView::Markdown,
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    theme::configure_styles(&context);

    let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.0), |ui| app.render_frame(ui));
    app.request_document_view(DocumentView::Text);
    let mut input = ui_input(1_200.0, 760.0, 0.1);
    input.events.push(egui::Event::Text("x".to_owned()));

    let _ = context.run_headless_ui(input, |ui| app.render_frame(ui));

    assert_eq!(app.view, DocumentView::Text);
    assert_eq!(app.text, "x");
    assert_eq!(String::from(app.document.rope()), "x");
    assert!(app.document.is_dirty());
    assert!(app.history.can_undo());
}

#[test]
fn top_mode_switch_and_theme_menu_execute_from_normal_pointer_clicks() {
    let mut app = NoterApp {
        view: DocumentView::Markdown,
        theme_prefs: AppTheme::Light.into_preferences(),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    theme::configure_styles(&context);
    AppTheme::Light.apply(&context);

    let initial = show_menu_frame(&mut app, &context, ui_input(1_200.0, 760.0, 0.0));
    let initial_text = rendered_text(&initial);
    let text_button = text_position(&initial_text, "Text") + egui::vec2(4.0, 4.0);

    let mode_switched = show_menu_frame(
        &mut app,
        &context,
        click_input(1_200.0, 760.0, 0.1, text_button),
    );
    assert_eq!(app.view, DocumentView::Text);
    let light_button =
        text_position(&rendered_text(&mode_switched), "Light") + egui::vec2(4.0, 4.0);

    show_menu_frame(
        &mut app,
        &context,
        click_input(1_200.0, 760.0, 0.2, light_button),
    );
    let theme_menu = show_menu_frame(&mut app, &context, ui_input(1_200.0, 760.0, 0.25));
    let theme_choices = rendered_text(&theme_menu);
    assert!(
        theme_choices
            .iter()
            .any(|(label, _)| label == "Green Screen")
    );
    assert!(
        theme_choices
            .iter()
            .any(|(label, _)| label == "Amber Screen")
    );
    let dark_choice = text_position(&theme_choices, "Dark") + egui::vec2(4.0, 4.0);
    show_menu_frame(
        &mut app,
        &context,
        click_input(1_200.0, 760.0, 0.3, dark_choice),
    );

    assert_eq!(app.theme_prefs, AppTheme::Dark.into_preferences());
    assert_eq!(context.theme(), egui::Theme::Dark);
}

#[test]
fn paper_example_passes_validation_and_keeps_the_theme_control_visible() {
    let context = egui::Context::default();
    theme::configure_styles(&context);
    let mut app = NoterApp::default();
    let theme = user_themes::load_user_theme_file(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/themes/rain-on-paper.toml"),
    )
    .expect("the optional example must load through the public validator");
    assert_eq!(theme.palette.validate(), Ok(()));
    assert_eq!(theme.slot, ThemeSlot::Light);
    app.theme_prefs.appearance = ThemeAppearance::Light;
    app.theme_prefs.light_slot = ThemeChoice::User(theme.slug.clone());
    app.user_themes.push(theme);
    app.apply_active_themes(&context);
    assert_eq!(app.active_theme_label(context.theme()), "Rain on Paper");
    for width in [640.0, 900.0, 1200.0] {
        let output = show_menu_frame(&mut app, &context, ui_input(width, 700.0, 0.1));
        let label = app.active_theme_compact_label(context.theme());
        assert!(
            rendered_bounds(&output, &label).right() < width,
            "{label} overflows {width}"
        );
    }
}

#[test]
fn theme_slots_swap_live_user_themes_load_without_restart_and_switching_avoids_document_relayout() {
    let dir = tempdir().expect("tempdir");
    let mut app = NoterApp {
        text: "Hello theme switching".to_owned(),
        ..NoterApp::default()
    };
    app.document
        .replace_text(&app.text)
        .expect("fixture text loads");
    let initial_revision = app.document.revision();
    app.themes_dir = Some(dir.path().to_path_buf());
    let context = egui::Context::default();
    theme::configure_styles(&context);
    app.apply_active_themes(&context);
    assert_eq!(
        context.theme(),
        egui::Theme::Dark,
        "clean default must open in Dark"
    );

    // Assign Green Screen to Dark slot and Light to Light slot under System appearance.
    app.theme_prefs = ThemePreferences {
        appearance: ThemeAppearance::System,
        dark_slot: ThemeChoice::BuiltIn(BuiltInTheme::GreenScreen),
        light_slot: ThemeChoice::BuiltIn(BuiltInTheme::Light),
    };
    app.apply_active_themes(&context);
    assert_eq!(
        context
            .style_of(egui::Theme::Dark)
            .visuals
            .override_text_color,
        Some(BuiltInTheme::GreenScreen.palette().text)
    );
    assert_eq!(
        context
            .style_of(egui::Theme::Light)
            .visuals
            .override_text_color,
        Some(BuiltInTheme::Light.palette().text)
    );

    // Drop a valid user theme file after startup and verify it appears in the menu without restart.
    let user_toml = "\
schema = 1
name = \"Ocean Ink\"
slot = \"dark\"
bg = \"#0f1722\"
surface = \"#162130\"
text = \"#e6eef8\"
muted = \"#9cb0c8\"
accent = \"#74b2f0\"
success = \"#78d49a\"
warning = \"#e8c066\"
error = \"#ffb3ab\"
info = \"#7bc7e4\"
selection = \"#2b4f7a\"
";
    let theme_file = dir.path().join("ocean-ink.toml");
    fs::write(&theme_file, user_toml).expect("write user theme");

    let closed = show_menu_frame(&mut app, &context, ui_input(1_200.0, 760.0, 0.0));
    let theme_btn = text_position(&rendered_text(&closed), "Green") + egui::vec2(4.0, 4.0);
    show_menu_frame(
        &mut app,
        &context,
        click_input(1_200.0, 760.0, 0.1, theme_btn),
    );
    let menu = show_menu_frame(&mut app, &context, ui_input(1_200.0, 760.0, 0.15));
    let menu_labels = rendered_text(&menu);
    assert!(
        menu_labels.iter().any(|(label, _)| label == "Ocean Ink"),
        "user theme must appear without restart: {menu_labels:?}"
    );
    assert!(
        menu_labels
            .iter()
            .any(|(label, _)| label == "Open themes folder"),
        "Theme menu must offer Open themes folder: {menu_labels:?}"
    );

    // Clicking the user theme commits it to the dark slot without touching document revision.
    let ocean_pos = text_position(&menu_labels, "Ocean Ink") + egui::vec2(4.0, 4.0);
    show_menu_frame(
        &mut app,
        &context,
        click_input(1_200.0, 760.0, 0.2, ocean_pos),
    );
    assert_eq!(
        app.theme_prefs.dark_slot,
        ThemeChoice::User("ocean-ink".to_owned())
    );
    assert_eq!(app.document.revision(), initial_revision);

    // Removing the active user theme falls back to the slot's built-in with a notice.
    fs::remove_file(&theme_file).expect("remove user theme");
    app.refresh_user_themes(&context);
    assert_eq!(
        context
            .style_of(egui::Theme::Dark)
            .visuals
            .override_text_color,
        Some(BuiltInTheme::Dark.palette().text)
    );
    assert!(
        app.theme_notice
            .as_deref()
            .is_some_and(|notice| notice.contains("ocean-ink"))
    );
}

#[test]
fn top_menu_accessibility_order_matches_visual_order() {
    let mut app = NoterApp {
        view: DocumentView::Markdown,
        theme_prefs: AppTheme::Light.into_preferences(),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    context.enable_accesskit();
    theme::configure_styles(&context);

    let output = show_menu_frame(&mut app, &context, ui_input(1_200.0, 760.0, 0.0));
    let expected = [
        "File",
        "Edit",
        "View",
        "Help",
        "Text Mode",
        "Markdown Mode",
        "Theme: Light",
    ];
    let labels = accesskit_labels(&output);
    let relevant = labels
        .iter()
        .map(String::as_str)
        .filter(|label| expected.contains(label))
        .collect::<Vec<_>>();

    assert_eq!(relevant, expected);
}

#[test]
fn format_toolbar_is_present_only_in_markdown_mode() {
    let mut app = NoterApp::default();
    let context = egui::Context::default();
    context.enable_accesskit();
    theme::configure_styles(&context);
    let mut view_command = None;

    let text_output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(1_200.0);
        app.show_format_toolbar(ui, &mut view_command);
    });
    assert_eq!(rendered_text(&text_output).len(), 0);
    assert_eq!(view_command, None);

    app.select_document_view(DocumentView::Markdown);
    let markdown_output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        ui.set_width(1_200.0);
        app.show_format_toolbar(ui, &mut view_command);
    });
    let text = rendered_text(&markdown_output);
    let graphic_labels = ["Style", "B", "</>"];
    let visible_graphic_labels = text
        .iter()
        .map(|(label, _)| label.as_str())
        .filter(|label| graphic_labels.contains(label))
        .collect::<Vec<_>>();
    assert_eq!(visible_graphic_labels, graphic_labels);
    assert!(!text.iter().any(|(label, _)| label == "Format"));
    assert!(!text.iter().any(|(label, _)| label == "Bold"));

    let expected_accessible_labels = [
        "Paragraph style",
        "Bold",
        "Italic",
        "Link",
        "Inline code",
        "Bulleted list",
        "Quote",
        "Zoom Out",
        "100%, Reset Zoom",
        "Zoom In",
    ];
    let labels = accesskit_labels(&markdown_output);
    let relevant = labels
        .iter()
        .map(String::as_str)
        .filter(|label| expected_accessible_labels.contains(label))
        .collect::<Vec<_>>();
    assert_eq!(relevant, expected_accessible_labels);
    assert_eq!(
        accesskit_value(&markdown_output, "Paragraph style"),
        "Style"
    );
    assert!(!labels.iter().any(|label| label == "Mode"));
}

#[test]
fn compact_markdown_document_bar_keeps_format_and_zoom_inside_the_viewport() {
    let mut app = NoterApp {
        view: DocumentView::Markdown,
        ..NoterApp::default()
    };
    assert!(app.editor_zoom.zoom_in());
    let context = egui::Context::default();
    context.enable_accesskit();
    theme::configure_styles(&context);
    let mut command = None;

    let output = context.run_headless_ui(ui_input(420.0, 100.0, 0.0), |ui| {
        app.show_format_toolbar(ui, &mut command);
    });
    let format = accesskit_bounds(&output, "Format");
    let zoom_out = accesskit_bounds(&output, "Zoom Out");
    let reset_label = "110%, Reset Zoom";
    let reset = accesskit_bounds(&output, reset_label);
    let zoom_in = accesskit_bounds(&output, "Zoom In");

    assert_eq!(accesskit_value(&output, reset_label), "110%");
    assert!(format.x1 <= zoom_out.x0);
    assert!(zoom_out.x1 <= reset.x0);
    assert!(reset.x1 <= zoom_in.x0);
    assert!(zoom_in.x1 <= 420.0);
    assert_eq!(command, None);
}

#[test]
fn markdown_document_bar_zoom_preserves_control_focus_without_activating_content() {
    let source = "# Heading";
    let mut app = NoterApp {
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        text: source.to_owned(),
        selection: Selection::caret(2),
        view: DocumentView::Markdown,
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    context.enable_accesskit();
    theme::configure_styles(&context);
    let viewport = egui::vec2(420.0, 300.0);

    let initial = context.run_headless_ui(ui_input(viewport.x, viewport.y, 0.0), |ui| {
        app.render_frame(ui);
    });
    let zoom_in = accesskit_node_id(&initial, "Zoom In");
    let mut input = ui_input(viewport.x, viewport.y, 0.1);
    for action in [
        egui::accesskit::Action::Focus,
        egui::accesskit::Action::Click,
    ] {
        input.events.push(egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: zoom_in,
                data: None,
            },
        ));
    }
    let activated = context.run_headless_ui(input, |ui| app.render_frame(ui));
    let update = activated
        .platform_output
        .accesskit_update
        .as_ref()
        .expect("AccessKit must produce an update when enabled");

    assert_eq!(app.editor_zoom.percent(), 110);
    assert_eq!(update.focus, zoom_in);
    assert!(!app.markdown_editor.is_editing());
    assert_eq!(app.pending_selection_restore, None);
    assert_eq!(app.text, source);
    assert!(!app.document.is_dirty());
}

#[test]
fn oversized_markdown_files_open_safely_in_text_mode() -> std::io::Result<()> {
    let directory = tempdir()?;
    let path = directory.path().join("large.md");
    fs::write(
        &path,
        vec![b'x'; crate::markdown_ui::PROTOTYPE_MARKDOWN_MAX_BYTES + 1],
    )?;
    let mut app = NoterApp::default();

    app.open_path(&path, None);

    assert_eq!(app.view, DocumentView::Text);
    assert_eq!(
        app.text.len(),
        crate::markdown_ui::PROTOTYPE_MARKDOWN_MAX_BYTES + 1
    );
    assert_eq!(app.document.to_bytes(), app.text.as_bytes());
    assert!(
        app.error_msg
            .as_deref()
            .is_some_and(|message| message.contains("fully available in Text Mode"))
    );
    Ok(())
}

#[test]
fn file_above_interactive_limit_does_not_replace_the_open_document() -> std::io::Result<()> {
    let directory = tempdir()?;
    let path = directory.path().join("too-large.txt");
    fs::write(&path, vec![b'x'; INTERACTIVE_TEXT_MAX_BYTES + 1])?;
    let mut app = NoterApp {
        document: Document::from_bytes(b"keep this document")
            .expect("the existing document fixture should load"),
        text: "keep this document".to_owned(),
        selection: Selection::caret(4),
        ..NoterApp::default()
    };

    app.open_path(&path, None);

    assert_eq!(app.text, "keep this document");
    assert_eq!(app.document.to_bytes(), b"keep this document");
    assert_eq!(app.selection, Selection::caret(4));
    assert!(app.error_msg.as_deref().is_some_and(|message| {
        message.contains("file was not opened") && message.contains(INTERACTIVE_TEXT_MAX_LABEL)
    }));
    Ok(())
}

#[test]
fn file_at_interactive_limit_opens_normally() -> std::io::Result<()> {
    let directory = tempdir()?;
    let path = directory.path().join("interactive-limit.txt");
    fs::write(&path, vec![b'x'; INTERACTIVE_TEXT_MAX_BYTES])?;
    let mut app = NoterApp::default();

    app.open_path(&path, None);

    assert_eq!(app.text.len(), INTERACTIVE_TEXT_MAX_BYTES);
    assert_eq!(app.document.rope().len_bytes(), INTERACTIVE_TEXT_MAX_BYTES);
    assert!(app.error_msg.is_none());
    Ok(())
}

#[test]
fn exact_limit_unicode_markdown_preserves_its_utf8_bom() -> std::io::Result<()> {
    let directory = tempdir()?;
    let path = directory.path().join("unicode.md");
    let source = format!("{}\n\n", "é".repeat(2_047)).repeat(256);
    let mut bytes = Vec::with_capacity(source.len() + 3);
    bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    bytes.extend_from_slice(source.as_bytes());
    fs::write(&path, &bytes)?;
    let mut app = NoterApp::default();

    app.open_path(&path, None);

    assert_eq!(
        source.len(),
        crate::markdown_ui::PROTOTYPE_MARKDOWN_MAX_BYTES
    );
    assert_eq!(app.view, DocumentView::Markdown);
    assert_eq!(app.text, source);
    assert_eq!(app.document.to_bytes(), bytes);
    assert!(app.error_msg.is_none());
    Ok(())
}

#[test]
fn structurally_adversarial_markdown_opens_safely_in_text_mode() -> std::io::Result<()> {
    let directory = tempdir()?;
    let path = directory.path().join("many-blocks.md");
    let source = "# x\n\n".repeat(513);
    fs::write(&path, &source)?;
    let mut app = NoterApp::default();

    app.open_path(&path, None);

    assert_eq!(app.view, DocumentView::Text);
    assert_eq!(app.text, source);
    assert_eq!(app.document.to_bytes(), app.text.as_bytes());
    assert!(app.error_msg.as_deref().is_some_and(|message| {
        message.contains("512-block layout budget")
            && message.contains("fully available in Text Mode")
    }));
    Ok(())
}

#[test]
fn markdown_edits_crossing_the_prototype_limit_fall_back_to_text_mode() {
    let mut app = NoterApp {
        view: DocumentView::Markdown,
        text: "x".repeat(crate::markdown_ui::PROTOTYPE_MARKDOWN_MAX_BYTES + 1),
        ..NoterApp::default()
    };

    record_test_editor_change(&mut app, EditOrigin::MarkdownInput);

    assert_eq!(app.view, DocumentView::Text);
    assert_eq!(app.document.to_bytes(), app.text.as_bytes());
    assert!(!app.markdown_editor.is_editing());
    assert_eq!(app.pending_selection_restore, Some(app.selection));
    assert!(app.error_msg.is_some());
}

#[test]
fn markdown_edits_crossing_a_structural_budget_fall_back_to_text_mode() {
    let original = "# x\n\n".repeat(512);
    let mut app = NoterApp {
        view: DocumentView::Markdown,
        text: original.clone(),
        ..NoterApp::default()
    };
    app.document
        .replace_text(&original)
        .expect("the in-budget fixture should advance the revision");
    app.text.push_str("# x\n\n");

    record_test_editor_change(&mut app, EditOrigin::MarkdownInput);

    assert_eq!(app.view, DocumentView::Text);
    assert_eq!(app.document.to_bytes(), app.text.as_bytes());
    assert!(!app.markdown_editor.is_editing());
    assert!(app.error_msg.as_deref().is_some_and(|message| {
        message.contains("512-block layout budget")
            && message.contains("fully available in Text Mode")
    }));
}

#[test]
fn same_frame_event_heavy_markdown_paste_falls_back_after_bounded_layout() {
    let source = "text";
    let selection = Selection::caret(source.len());
    let mut app = NoterApp {
        text: source.to_owned(),
        document: Document::from_bytes(source.as_bytes()).expect("fixture should load"),
        selection,
        pending_selection_restore: Some(selection),
        view: DocumentView::Markdown,
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.0), |ui| app.show_editor(ui));
    let paste = "*x* ".repeat(3_000);
    let mut input = ui_input(800.0, 600.0, 0.1);
    input.events.push(egui::Event::Paste(paste.clone()));

    let _ = context.run_headless_ui(input, |ui| app.show_editor(ui));

    assert_eq!(app.view, DocumentView::Text);
    assert_eq!(app.text, format!("text{paste}"));
    assert_eq!(String::from(app.document.rope()), app.text);
    assert!(!app.markdown_editor.is_editing());
    assert!(app.error_msg.as_deref().is_some_and(|message| {
        message.contains("8,192-event parser budget")
            && message.contains("fully available in Text Mode")
    }));
}

#[test]
fn markdown_diagnostic_cache_is_revision_and_document_scoped() {
    use std::cell::Cell;

    let mut app = NoterApp {
        text: "# First\n\n### Third\n".to_owned(),
        ..NoterApp::default()
    };
    app.document
        .replace_text(&app.text)
        .expect("the first diagnostic fixture should advance the revision");

    let analysis_calls = Cell::new(0_usize);
    assert_eq!(
        app.markdown_issue_count_with(|_| {
            analysis_calls.set(analysis_calls.get() + 1);
            Some(1)
        }),
        Some(1)
    );
    let first_cache = app
        .markdown_issue_cache
        .expect("the analysis result should be cached");
    assert_eq!(
        app.markdown_issue_count_with(|_| {
            analysis_calls.set(analysis_calls.get() + 1);
            Some(99)
        }),
        Some(1)
    );
    assert_eq!(analysis_calls.get(), 1);
    assert_eq!(app.markdown_issue_cache, Some(first_cache));

    app.markdown_quality_ui.rules = RuleSet::portable_syntax_only();
    assert_eq!(
        app.markdown_issue_count_with(|_| {
            analysis_calls.set(analysis_calls.get() + 1);
            Some(2)
        }),
        Some(2)
    );
    assert_eq!(analysis_calls.get(), 2);

    app.text = "# First\n".to_owned();
    app.document
        .replace_text(&app.text)
        .expect("the same document edit should advance its revision");
    assert_eq!(app.document_editor_serial, first_cache.document_serial);
    assert_ne!(app.document.revision(), first_cache.revision);
    assert_eq!(
        app.markdown_issue_count_with(|_| {
            analysis_calls.set(analysis_calls.get() + 1);
            Some(0)
        }),
        Some(0)
    );
    assert_eq!(analysis_calls.get(), 3);

    app.document = Document::new();
    app.text = "# First\n\n### Third\n".to_owned();
    app.document
        .replace_text(&app.text)
        .expect("the second diagnostic fixture should advance the revision");
    app.advance_document_editor();

    assert_eq!(app.document.revision(), first_cache.revision);
    assert_eq!(
        app.markdown_issue_count_with(|_| {
            analysis_calls.set(analysis_calls.get() + 1);
            Some(1)
        }),
        Some(1)
    );
    assert_eq!(analysis_calls.get(), 4);
    assert_ne!(
        app.markdown_issue_cache
            .expect("the second analysis result should be cached")
            .document_serial,
        first_cache.document_serial
    );
}

#[test]
fn markdown_status_bar_uses_real_quality_engine_and_ignores_yaml_frontmatter() {
    let clean_source = concat!(
        "---\n",
        "title: Notes\n",
        "tags: [draft]\n",
        "---\n\n",
        "# Notes\n\n",
        "Clean body referencing [Guide](./guide.md).\n"
    );
    let mut app = NoterApp {
        text: clean_source.to_owned(),
        selection: Selection::caret(0),
        view: DocumentView::Markdown,
        ..NoterApp::default()
    };
    app.document
        .replace_text(&app.text)
        .expect("clean fixture loads");
    let context = egui::Context::default();
    theme::configure_styles(&context);

    let clean_output =
        context.run_headless_ui(ui_input(1100.0, 600.0, 0.0), |ui| app.render_frame(ui));
    let clean_strings: Vec<String> = rendered_text(&clean_output)
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    assert!(
        clean_strings.iter().any(|s| s == "Markdown checks: clean"),
        "YAML frontmatter should yield clean status bar checks, got {clean_strings:?}"
    );

    let broken_source = "#NoSpace\n\n[broken]()\n\n```\ncode\n```\n";
    app.text = broken_source.to_owned();
    app.document
        .replace_text(&app.text)
        .expect("diagnostic fixture loads");
    let broken_output =
        context.run_headless_ui(ui_input(1100.0, 600.0, 0.1), |ui| app.render_frame(ui));
    let broken_strings: Vec<String> = rendered_text(&broken_output)
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    assert!(
        broken_strings.iter().any(|s| s == "Markdown checks: 3"),
        "expected MD018+MD042+MD040 count 3 in status bar, got {broken_strings:?}"
    );

    app.markdown_quality_ui.rules = RuleSet::portable_syntax_only();
    let syntax_only_output =
        context.run_headless_ui(ui_input(1100.0, 600.0, 0.2), |ui| app.render_frame(ui));
    let syntax_strings: Vec<String> = rendered_text(&syntax_only_output)
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    assert!(
        syntax_strings.iter().any(|s| s == "Markdown checks: 2"),
        "rule toggle should immediately update count to MD018+MD042 (2), got {syntax_strings:?}"
    );
}

#[test]
fn markdown_status_bar_reports_oversized_source_beyond_one_mib_explicitly() {
    let oversized = "# Big\n\n".to_owned() + &"a".repeat(MAX_QUALITY_SOURCE_BYTES + 1);
    let mut app = NoterApp {
        text: oversized,
        selection: Selection::caret(0),
        view: DocumentView::Markdown,
        ..NoterApp::default()
    };
    app.document
        .replace_text(&app.text)
        .expect("oversized fixture loads");
    let context = egui::Context::default();
    theme::configure_styles(&context);

    let output = context.run_headless_ui(ui_input(1100.0, 600.0, 0.0), |ui| app.render_frame(ui));
    let strings: Vec<String> = rendered_text(&output).into_iter().map(|(t, _)| t).collect();
    assert!(
        strings.iter().any(|s| s == "Markdown checks: >1 MiB"),
        "oversized markdown file must report `Markdown checks: >1 MiB`, got {strings:?}"
    );
}

#[test]
fn retained_sibling_dialog_exposes_sanitized_basenames_copy_path_and_unix_inspection_only() {
    assert_eq!(
        NoterApp::retained_siblings_status_label(1, true),
        "Retained sibling (1)"
    );
    assert_eq!(
        NoterApp::retained_siblings_status_label(3, true),
        "Retained siblings (3)"
    );
    assert_eq!(
        NoterApp::retained_siblings_status_label(1, false),
        "Remove verified sibling"
    );
    assert_eq!(
        NoterApp::retained_siblings_status_label(2, false),
        "Remove verified siblings (2)"
    );

    let temp = tempfile::tempdir().expect("tempdir");
    let sibling_path = temp.path().join("notes.tmp\u{001b}bad");
    let sibling = RetainedSaveSibling::new(
        sibling_path.clone(),
        noter::core::save::FileIdentity::new(1, 42),
    );
    let mut app = NoterApp {
        retained_save_siblings: vec![sibling],
        confirm_retained_sibling_removal: Some(RetainedSiblingPrompt::Confirm),
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    theme::configure_styles(&context);

    // Unix inspection-only modal: run layout frame then read visible shapes (escaped basename + Copy path + Close, no removal CTA).
    let _ = context.run_headless_ui(ui_input(960.0, 600.0, 0.0), |ui| {
        let ctx = ui.ctx().clone();
        app.show_retained_sibling_removal_with_policy(&ctx, true);
    });
    let unix_output = context.run_headless_ui(ui_input(960.0, 600.0, 0.05), |ui| {
        let ctx = ui.ctx().clone();
        app.show_retained_sibling_removal_with_policy(&ctx, true);
    });
    let unix_strings: Vec<String> = rendered_text(&unix_output)
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    assert!(
        unix_strings.iter().any(|s| s == "Retained save siblings"),
        "missing heading in {unix_strings:?}"
    );
    assert!(unix_strings.iter().any(|s| s == "notes.tmp\\u{1b}bad"));
    assert!(unix_strings.iter().any(|s| s == "Copy path"));
    assert!(unix_strings.iter().any(|s| s == "Close"));
    assert!(!unix_strings.iter().any(|s| s == "Remove Verified Sibling"));

    let copy_pos = rendered_text(&unix_output)
        .into_iter()
        .find_map(|(text, pos)| (text == "Copy path").then(|| pos + egui::vec2(8.0, 6.0)))
        .expect("Copy path button pos");
    let copy_output = context.run_headless_ui(click_input(960.0, 600.0, 0.1, copy_pos), |ui| {
        let ctx = ui.ctx().clone();
        app.show_retained_sibling_removal_with_policy(&ctx, true);
    });
    let copied: Vec<String> = copy_output
        .platform_output
        .commands
        .iter()
        .filter_map(|cmd| match cmd {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(copied, vec![recovery_path_clipboard_text(&sibling_path)]);

    // Windows modal still exposes the verified removal confirmation button alongside the list.
    let win_context = egui::Context::default();
    theme::configure_styles(&win_context);
    let _ = win_context.run_headless_ui(ui_input(960.0, 600.0, 0.0), |ui| {
        let ctx = ui.ctx().clone();
        app.show_retained_sibling_removal_with_policy(&ctx, false);
    });
    let win_output = win_context.run_headless_ui(ui_input(960.0, 600.0, 0.05), |ui| {
        let ctx = ui.ctx().clone();
        app.show_retained_sibling_removal_with_policy(&ctx, false);
    });
    let win_strings: Vec<String> = rendered_text(&win_output)
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    assert!(
        win_strings
            .iter()
            .any(|s| s == "Remove verified retained sibling"),
        "missing Windows heading in {win_strings:?}"
    );
    assert!(win_strings.iter().any(|s| s == "Remove Verified Sibling"));
    assert!(win_strings.iter().any(|s| s == "notes.tmp\\u{1b}bad"));
}

#[test]
fn new_document_requests_an_unsaved_changes_decision() {
    let mut app = NoterApp {
        text: "unsaved text".to_owned(),
        ..NoterApp::default()
    };
    app.document
        .replace_text(&app.text)
        .expect("the test edit should advance the document revision");

    let context = egui::Context::default();
    app.request_new_document(&context);
    assert_eq!(app.text, "unsaved text");
    assert_eq!(String::from(app.document.rope()), "unsaved text");
    assert!(app.document.is_dirty());
    assert_eq!(
        app.lifecycle.pending_intent(),
        Some(PendingAbandonAction::New)
    );
    assert!(app.error_msg.is_none());
}

#[test]
fn open_requests_an_unsaved_changes_decision() {
    let mut app = NoterApp {
        text: "unsaved text".to_owned(),
        ..NoterApp::default()
    };
    app.document
        .replace_text(&app.text)
        .expect("the test edit should advance the document revision");

    let context = egui::Context::default();
    app.request_open(&context);

    assert_eq!(app.text, "unsaved text");
    assert!(app.document.is_dirty());
    assert_eq!(
        app.lifecycle.pending_intent(),
        Some(PendingAbandonAction::Open)
    );
    assert!(app.error_msg.is_none());
}

#[test]
fn reload_reads_a_clean_path_and_routes_dirty_work_through_the_same_decision()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let path = directory.path().join("reload.txt");
    fs::write(&path, b"first")?;
    let document = Document::from_path(&path)?;
    let mut app = NoterApp {
        text: "first".to_owned(),
        document,
        ..NoterApp::default()
    };
    let context = egui::Context::default();

    fs::write(&path, b"second")?;
    app.request_reload(&context);
    assert_eq!(app.text, "second");
    assert!(!app.document.is_dirty());

    app.text = "unsaved".to_owned();
    app.document.replace_text(&app.text)?;
    fs::write(&path, b"third")?;
    app.request_reload(&context);
    assert_eq!(app.text, "unsaved");
    assert_eq!(
        app.lifecycle.pending_intent(),
        Some(PendingAbandonAction::Reload)
    );

    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        app.discard_pending_abandon(ui.ctx());
    });
    assert_eq!(app.text, "third");
    assert!(!app.document.is_dirty());
    assert!(app.lifecycle.pending_intent().is_none());
    Ok(())
}

#[test]
fn new_document_replaces_a_clean_document() {
    let mut app = NoterApp {
        text: "stale view text".to_owned(),
        save_recoveries: vec![active_test_recovery(
            PathBuf::from("stale.txt"),
            "Retain recovery guidance.",
        )],
        ..NoterApp::default()
    };
    app.go_to_line.open(1);
    let previous_editor_id = app.editor_id();

    let context = egui::Context::default();
    app.request_new_document(&context);
    assert_eq!(app.text, "");
    assert_eq!(app.document.rope().len_bytes(), 0);
    assert!(!app.document.is_dirty());
    assert!(app.error_msg.is_none());
    assert_eq!(app.save_recoveries.len(), 1);
    assert!(app.save_recoveries[0].notice_pending);
    assert!(app.save_is_blocked());
    assert!(!app.go_to_line.is_open());
    assert_ne!(app.editor_id(), previous_editor_id);
}

#[test]
fn leaving_text_mode_closes_go_to_line() {
    let mut app = NoterApp::default();
    app.go_to_line.open(1);
    assert!(app.go_to_line.is_open());

    app.select_document_view(DocumentView::Markdown);

    assert_eq!(app.view, DocumentView::Markdown);
    assert!(!app.go_to_line.is_open());
}

#[test]
fn successful_open_preserves_destination_block_and_resets_go_to_line_state()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let path = directory.path().join("opened.txt");
    fs::write(&path, b"opened")?;
    let mut app = NoterApp {
        save_recoveries: vec![active_test_recovery(
            PathBuf::from("stale.txt"),
            "Retain recovery guidance.",
        )],
        ..NoterApp::default()
    };
    app.go_to_line.open(7);

    app.open_path(&path, Some(DocumentView::Text));

    assert_eq!(app.document.path(), Some(path.as_path()));
    assert_eq!(app.save_recoveries.len(), 1);
    assert!(app.save_recoveries[0].notice_pending);
    assert!(app.save_is_blocked());
    assert!(!app.go_to_line.is_open());
    Ok(())
}

#[test]
fn dirty_close_opens_a_decision_instead_of_an_error() {
    let mut app = NoterApp::default();
    app.document
        .replace_text("unsaved text")
        .expect("the test edit should advance the document revision");
    let context = egui::Context::default();

    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        app.request_close(ui.ctx());
    });
    let commands = &output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("the root viewport should have output")
        .commands;

    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(!commands.contains(&egui::ViewportCommand::Close));
    assert_eq!(
        app.lifecycle.pending_intent(),
        Some(PendingAbandonAction::Quit)
    );
    assert!(app.error_msg.is_none());
}

#[test]
fn native_dirty_close_event_is_cancelled() {
    let mut app = NoterApp::default();
    app.document
        .replace_text("unsaved text")
        .expect("the test edit should advance the document revision");
    let context = egui::Context::default();
    let mut input = egui::RawInput::default();
    input
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);

    let output = context.run_headless_ui(input, |ui| app.protect_native_close(ui.ctx()));
    let commands = &output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("the root viewport should have output")
        .commands;

    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    assert_eq!(
        app.lifecycle.pending_intent(),
        Some(PendingAbandonAction::Quit)
    );
    assert!(app.error_msg.is_none());
}

#[test]
fn native_close_guard_is_inert_without_a_close_request() {
    let mut app = NoterApp::default();
    app.document
        .replace_text("unsaved text")
        .expect("the test edit should advance the document revision");
    let context = egui::Context::default();

    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        app.protect_native_close(ui.ctx());
    });
    let commands = &output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("the root viewport should have output")
        .commands;

    assert!(!commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(app.lifecycle.pending_intent().is_none());
}

#[test]
fn native_close_guard_allows_a_clean_close_request() {
    let mut app = NoterApp::default();
    let context = egui::Context::default();
    let mut input = egui::RawInput::default();
    input
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);

    let output = context.run_headless_ui(input, |ui| app.protect_native_close(ui.ctx()));
    let commands = &output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("the root viewport should have output")
        .commands;

    assert!(!commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(app.lifecycle.pending_intent().is_none());
}

#[test]
fn native_close_guard_allows_a_confirmed_dirty_close() {
    let mut app = NoterApp::default();
    app.document
        .replace_text("discarded text")
        .expect("the test edit should advance the document revision");
    authorize_dirty_close(&mut app);
    let context = egui::Context::default();
    let mut input = egui::RawInput::default();
    input
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);

    let output = context.run_headless_ui(input, |ui| app.protect_native_close(ui.ctx()));
    let commands = &output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("the root viewport should have output")
        .commands;

    assert!(!commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(app.lifecycle.pending_intent().is_none());
}

#[test]
fn discarding_a_dirty_close_allows_the_viewport_to_close() {
    let mut app = NoterApp::default();
    app.document
        .replace_text("unsaved text")
        .expect("the test edit should advance the document revision");
    arrange_pending_intent(&mut app, PendingAbandonAction::Quit);
    let context = egui::Context::default();

    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        app.discard_pending_abandon(ui.ctx());
    });
    let commands = &output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("the root viewport should have output")
        .commands;

    assert!(commands.contains(&egui::ViewportCommand::Close));
    assert!(app.lifecycle.close_authorized(app.document.revision()));
    assert!(app.lifecycle.pending_intent().is_none());
}

#[test]
fn cancelling_a_dirty_close_keeps_the_document_and_window() {
    let mut app = NoterApp::default();
    app.document
        .replace_text("unsaved text")
        .expect("the test edit should advance the document revision");
    arrange_pending_intent(&mut app, PendingAbandonAction::Quit);

    app.cancel_pending_abandon();

    assert!(app.document.is_dirty());
    assert!(app.lifecycle.pending_intent().is_none());
    assert!(!app.lifecycle.close_authorized(app.document.revision()));
}

#[test]
fn uncertain_save_guidance_survives_every_dirty_action_cancel() {
    #[derive(Clone, Copy)]
    enum Trigger {
        New,
        Open,
        Quit,
        NativeClose,
    }

    assert_eq!(
        UNCERTAIN_SAVE_ABANDON_GUIDANCE,
        "Cancel this dialog and reconcile every uncertain save outcome before attempting another save. Your current text remains editable."
    );

    for trigger in [
        Trigger::New,
        Trigger::Open,
        Trigger::Quit,
        Trigger::NativeClose,
    ] {
        let mut app = app_with_dismissed_uncertain_save();
        let context = egui::Context::default();
        match trigger {
            Trigger::New => app.request_new_document(&context),
            Trigger::Open => app.request_open(&context),
            Trigger::Quit => {
                let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
                    app.request_close(ui.ctx());
                });
            }
            Trigger::NativeClose => {
                let mut input = egui::RawInput::default();
                input
                    .viewports
                    .entry(egui::ViewportId::ROOT)
                    .or_default()
                    .events
                    .push(egui::ViewportEvent::Close);
                let _ = context.run_headless_ui(input, |ui| app.protect_native_close(ui.ctx()));
            }
        }

        let recovery = app
            .save_recoveries
            .first()
            .expect("the uncertain save must retain recovery guidance");
        assert!(recovery.notice_pending);
        assert!(recovery.message.contains(".noter-save-recovery.tmp"));

        app.cancel_pending_abandon();

        assert!(app.lifecycle.pending_intent().is_none());
        assert!(app.save_recoveries[0].notice_pending);
    }
}

#[test]
fn uncertain_save_state_blocks_an_ordinary_retry() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let path = directory.path().join("note.txt");
    fs::write(&path, b"original")?;
    let mut document = Document::from_path(&path)?;
    document.replace_text("unsaved replacement")?;
    let mut app = NoterApp {
        text: "unsaved replacement".to_owned(),
        document,
        save_recoveries: vec![active_test_recovery(
            path.clone(),
            "Reconcile the uncertain save before retrying.",
        )],
        ..NoterApp::default()
    };

    app.do_save();

    assert_eq!(fs::read(&path)?, b"original");
    assert!(app.document.is_dirty());
    assert_eq!(app.error_msg.as_deref(), Some(SAVE_RECOVERY_BLOCK_MESSAGE));
    assert!(app.save_recoveries[0].notice_pending);
    Ok(())
}

#[test]
fn ordinary_save_preserves_the_loaded_baseline_for_a_dotted_path()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let ordinary_path = directory.path().join("note.txt");
    let dotted_path = directory.path().join(".").join("note.txt");
    fs::write(&ordinary_path, b"loaded bytes")?;
    let mut document = Document::from_path(&dotted_path)?;
    document.replace_text("unsaved replacement")?;
    let mut app = NoterApp {
        text: "unsaved replacement".to_owned(),
        document,
        ..NoterApp::default()
    };
    fs::write(&ordinary_path, b"external replacement")?;

    app.do_save();

    assert_eq!(fs::read(&ordinary_path)?, b"external replacement");
    assert_eq!(app.document.path(), Some(dotted_path.as_path()));
    assert!(app.document.is_dirty());
    assert!(
        app.error_msg
            .as_deref()
            .is_some_and(|message| message.contains("destination changed"))
    );
    Ok(())
}

#[test]
fn save_as_refuses_an_unresolved_destination_before_preparation()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let path = directory.path().join("note.txt");
    fs::write(&path, b"original")?;
    let mut document = Document::from_path(&path)?;
    document.replace_text("unsaved replacement")?;
    let mut app = NoterApp {
        text: "unsaved replacement".to_owned(),
        document,
        save_recoveries: vec![active_test_recovery(
            path.clone(),
            "Reconcile this destination before retrying.",
        )],
        ..NoterApp::default()
    };

    app.do_save_as_to(path.clone());

    assert_eq!(fs::read(&path)?, b"original");
    assert!(app.document.is_dirty());
    assert!(app.pending_hard_link_save.is_none());
    assert!(app.save_recoveries[0].notice_pending);
    Ok(())
}

#[test]
fn save_as_refuses_an_alias_of_an_unresolved_destination() -> Result<(), Box<dyn std::error::Error>>
{
    let directory = tempdir()?;
    let path = directory.path().join("note.txt");
    let alias = directory.path().join(".").join("note.txt");
    fs::write(&path, b"original")?;
    let mut document = Document::from_path(&path)?;
    document.replace_text("unsaved replacement")?;
    let mut app = NoterApp {
        text: "unsaved replacement".to_owned(),
        document,
        save_recoveries: vec![active_test_recovery(
            path.clone(),
            "Reconcile this destination before retrying.",
        )],
        ..NoterApp::default()
    };

    app.do_save_as_to(alias);

    assert_eq!(fs::read(&path)?, b"original");
    assert!(app.document.is_dirty());
    assert!(app.pending_hard_link_save.is_none());
    Ok(())
}

#[test]
fn save_as_refuses_a_blocked_hard_link_entry_before_confirmation()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let selected = directory.path().join("selected.txt");
    let other_link = directory.path().join("other.txt");
    fs::write(&selected, b"shared")?;
    fs::hard_link(&selected, &other_link)?;
    let mut document = Document::from_path(&selected)?;
    document.replace_text("unsaved replacement")?;
    let mut app = NoterApp {
        text: "unsaved replacement".to_owned(),
        document,
        save_recoveries: vec![active_test_recovery(
            selected.clone(),
            "Reconcile this directory entry before retrying.",
        )],
        ..NoterApp::default()
    };

    app.do_save_as_to(selected.clone());

    assert!(app.pending_hard_link_save.is_none());
    assert_eq!(fs::read(&selected)?, b"shared");
    assert_eq!(fs::read(&other_link)?, b"shared");
    assert!(app.document.is_dirty());
    Ok(())
}

#[test]
fn one_unknown_save_blocks_every_later_destination_before_work_begins()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let current = directory.path().join("current.txt");
    let alternate = directory.path().join("alternate.txt");
    fs::write(&current, b"original")?;
    let mut document = Document::from_path(&current)?;
    document.replace_text("unsaved replacement")?;
    let mut app = NoterApp {
        text: "unsaved replacement".to_owned(),
        document,
        ..NoterApp::default()
    };

    record_test_unknown_save(&mut app, SaveAttempt::Current(current.clone()), "current");
    app.do_save_as_to(alternate.clone());

    assert_eq!(app.save_recoveries.len(), 1);
    assert!(app.save_recoveries[0].notice_pending);
    assert!(app.save_recoveries[0].message.contains("current"));
    assert!(app.ordinary_save_is_blocked());
    assert_eq!(app.error_msg.as_deref(), Some(SAVE_RECOVERY_BLOCK_MESSAGE));
    assert!(!alternate.exists());

    app.do_save();
    assert_eq!(fs::read(&current)?, b"original");
    assert!(app.document.is_dirty());
    Ok(())
}

#[test]
fn recovery_ledger_bounds_records_messages_and_future_save_work()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let current = directory.path().join("current.txt");
    fs::write(&current, b"original")?;
    let mut document = Document::from_path(&current)?;
    document.replace_text("unsaved replacement")?;
    let mut app = NoterApp {
        text: "unsaved replacement".to_owned(),
        document,
        ..NoterApp::default()
    };

    for index in 0..MAX_SAVE_RECOVERY_RECORDS {
        let parent = directory.path().join(format!("recovery-{index}"));
        fs::create_dir(&parent)?;
        let path = parent.join("note.txt");
        fs::write(&path, b"unresolved")?;
        app.save_recoveries.push(active_test_recovery(
            path,
            &"x".repeat(MAX_SAVE_RECOVERY_MESSAGE_BYTES),
        ));
    }

    app.do_save();

    assert_eq!(fs::read(&current)?, b"original");
    assert!(app.document.is_dirty());
    assert_eq!(app.save_recoveries.len(), MAX_SAVE_RECOVERY_RECORDS);
    assert!(
        app.save_recoveries
            .iter()
            .all(|recovery| recovery.message.len() <= MAX_SAVE_RECOVERY_MESSAGE_BYTES)
    );
    assert_eq!(app.error_msg.as_deref(), Some(SAVE_RECOVERY_BLOCK_MESSAGE));
    assert!(
        app.reserve_save_recovery_slot(SaveAttempt::SaveAs(directory.path().join("another.txt")))
            .is_none()
    );
    assert_eq!(
        app.error_msg.as_deref(),
        Some(SAVE_RECOVERY_RESERVATION_FAILURE_MESSAGE)
    );
    Ok(())
}

#[test]
fn recovery_message_truncation_retains_fail_closed_guidance() {
    use noter::core::save::{SaveStage, StorageError};

    let mut output = String::new();
    output
        .try_reserve_exact(MAX_SAVE_RECOVERY_MESSAGE_BYTES)
        .expect("the bounded test buffer should reserve");
    let detail = "detail".repeat(2_000);
    let message = write_save_recovery_message(
        output,
        &StorageError::new(SaveStage::Cleanup, detail),
        &StorageError::new(SaveStage::Reconcile, "state differs"),
    );

    assert_eq!(message.len(), MAX_SAVE_RECOVERY_MESSAGE_BYTES);
    assert!(message.is_char_boundary(message.len()));
    assert!(message.contains("Do not save again"));
    assert!(message.contains(".noter-save-*.tmp"));
}

#[test]
fn recovery_reservation_preallocates_every_bounded_record_field() {
    let destination = PathBuf::from("parent").join("note.txt");
    let mut app = NoterApp::default();

    let reservation = app
        .reserve_save_recovery_slot(SaveAttempt::SaveAs(destination.clone()))
        .expect("a bounded destination should reserve before save work");

    assert_eq!(reservation.attempt.destination(), destination);
    assert!(reservation.message.capacity() >= MAX_SAVE_RECOVERY_MESSAGE_BYTES);
    assert!(reservation.destination_label.capacity() >= MAX_SAVE_RECOVERY_LABEL_BYTES);
    assert_eq!(
        reservation.destination_label,
        destination.display().to_string()
    );
}

#[test]
fn oversized_recovery_destination_is_rejected_before_save_work() {
    let oversized = PathBuf::from("x".repeat(MAX_SAVE_RECOVERY_DESTINATION_BYTES + 1));
    let mut app = NoterApp::default();

    assert!(
        app.reserve_save_recovery_slot(SaveAttempt::SaveAs(oversized))
            .is_none()
    );
    assert_eq!(app.save_recoveries.len(), 0);
    assert_eq!(
        app.error_msg.as_deref(),
        Some(SAVE_RECOVERY_PATH_LIMIT_MESSAGE)
    );
}

#[test]
fn recovery_destination_label_is_bounded_on_a_utf8_boundary() {
    let path = PathBuf::from("directory").join("leaf".repeat(1_000));
    let label = bounded_destination_label(&path)
        .expect("the bounded label buffer should reserve successfully");

    assert_eq!(label.len(), MAX_SAVE_RECOVERY_LABEL_BYTES);
    assert!(label.is_char_boundary(label.len()));
    assert!(label.ends_with("..."));
}

#[test]
fn reconciliation_removes_only_the_confirmed_record_without_writing()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let first = directory.path().join("first.txt");
    let second = directory.path().join("second.txt");
    fs::write(&first, b"first bytes")?;
    fs::write(&second, b"second bytes")?;
    let mut app = NoterApp {
        save_recoveries: vec![
            active_test_recovery(first.clone(), "Inspect first."),
            active_test_recovery(second.clone(), "Inspect second."),
        ],
        pending_recovery_reconciliation: Some(0),
        error_msg: Some(SAVE_RECOVERY_BLOCK_MESSAGE.to_owned()),
        ..NoterApp::default()
    };

    assert!(app.reconcile_save_recovery(0));

    assert_eq!(app.save_recoveries.len(), 1);
    assert_eq!(app.save_recoveries[0].destination, second);
    assert!(app.pending_recovery_reconciliation.is_none());
    assert_eq!(app.error_msg.as_deref(), Some(SAVE_RECOVERY_BLOCK_MESSAGE));
    assert_eq!(fs::read(first)?, b"first bytes");
    assert_eq!(
        fs::read(&app.save_recoveries[0].destination)?,
        b"second bytes"
    );
    assert!(app.reconcile_save_recovery(0));
    assert_eq!(app.save_recoveries.len(), 0);
    assert!(app.error_msg.is_none());
    Ok(())
}

#[cfg(unix)]
#[test]
fn non_unicode_unix_recovery_path_copy_is_exact_and_reversible() {
    use std::os::unix::ffi::OsStringExt as _;

    let path = PathBuf::from(std::ffi::OsString::from_vec(vec![
        b'n', b'o', b't', b'e', b'-', 0xff,
    ]));
    let copied = recovery_path_clipboard_text(&path);

    assert_eq!(copied, "unix-path-bytes:6e6f74652dff");
    assert!(!copied.contains('\u{fffd}'));
}

#[cfg(windows)]
#[test]
fn non_unicode_windows_recovery_path_copy_is_exact_and_reversible() {
    use std::os::windows::ffi::OsStringExt as _;

    let path = PathBuf::from(std::ffi::OsString::from_wide(&[
        0x006e, 0x006f, 0x0074, 0x0065, 0xd800,
    ]));
    let copied = recovery_path_clipboard_text(&path);

    assert_eq!(copied, "windows-path-utf16:006e006f00740065d800");
    assert!(!copied.contains('\u{fffd}'));
}

#[test]
fn recovery_notice_stays_visible_until_explicit_dismissal() {
    let mut app = NoterApp {
        save_recoveries: vec![active_test_recovery(
            PathBuf::from("uncertain.txt"),
            "Inspect the retained recovery artifact.",
        )],
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    let initial = context.run_headless_ui(ui_input(800.0, 240.0, 0.0), |ui| {
        app.show_save_recovery_notice(ui);
    });
    let dismiss_position =
        text_position(&rendered_text(&initial), "Dismiss notice") + egui::vec2(4.0, 4.0);

    let _ = context.run_headless_ui(click_input(800.0, 240.0, 1.0, dismiss_position), |ui| {
        app.show_save_recovery_notice(ui);
    });

    assert!(!app.save_recoveries[0].notice_pending);
    assert!(app.save_is_blocked());
}

#[test]
fn recovery_notice_exposes_destination_and_explicit_reconciliation() {
    let path = PathBuf::from("private-notes").join("uncertain.txt");
    let mut app = NoterApp {
        save_recoveries: vec![active_test_recovery(
            path,
            "Inspect the retained recovery artifact.",
        )],
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    let initial = context.run_headless_ui(ui_input(900.0, 320.0, 0.0), |ui| {
        let _ = show_save_recovery_records(ui, &app.save_recoveries, false);
    });
    let text = rendered_text(&initial);

    assert!(
        text.iter()
            .any(|(value, _)| value.contains("private-notes"))
    );
    assert!(
        text.iter()
            .any(|(value, _)| value == "Copy Destination Path")
    );
    let reconcile_position = text_position(&text, "Reconcile...") + egui::vec2(4.0, 4.0);

    let mut requested = None;
    let _ = context.run_headless_ui(click_input(900.0, 320.0, 1.0, reconcile_position), |ui| {
        requested = show_save_recovery_records(ui, &app.save_recoveries, false);
    });
    app.pending_recovery_reconciliation = requested;

    assert_eq!(app.pending_recovery_reconciliation, Some(0));
    assert_eq!(app.save_recoveries.len(), 1);

    let confirmation_context = egui::Context::default();
    let confirmation = confirmation_context.run_headless_ui(ui_input(900.0, 420.0, 0.0), |ui| {
        let _ = show_save_recovery_reconciliation_contents(ui, &app.save_recoveries[0]);
    });
    let modal_text = rendered_text(&confirmation);
    assert!(
        modal_text
            .iter()
            .any(|(value, _)| value == "Copy Destination Path"),
        "{modal_text:?}"
    );
    assert!(
        modal_text
            .iter()
            .any(|(value, _)| { value.contains("Inspect the retained recovery artifact.") })
    );
    assert!(
        modal_text
            .iter()
            .any(|(value, _)| { value == "I Have Reconciled This Outcome" })
    );
}

#[test]
fn discarding_before_new_replaces_the_dirty_document() {
    let mut app = NoterApp {
        text: "unsaved text".to_owned(),
        ..NoterApp::default()
    };
    app.document
        .replace_text(&app.text)
        .expect("the test edit should advance the document revision");
    arrange_pending_intent(&mut app, PendingAbandonAction::New);
    let context = egui::Context::default();

    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        app.discard_pending_abandon(ui.ctx());
    });

    assert_eq!(app.text, "");
    assert_eq!(app.document.rope().len_bytes(), 0);
    assert!(!app.document.is_dirty());
    assert!(app.lifecycle.pending_intent().is_none());
    assert!(!app.lifecycle.close_authorized(app.document.revision()));
}

#[test]
fn incomplete_open_after_discard_rearms_dirty_recovery() {
    use crate::crash_recovery::CrashRecoverySession;

    let directory = tempdir().expect("tempdir");
    let mut app = NoterApp {
        text: "unsaved text".to_owned(),
        crash_recovery: CrashRecoverySession::open_at(directory.path()),
        ..NoterApp::default()
    };
    app.document
        .replace_text(&app.text)
        .expect("the test edit should advance the document revision");
    app.crash_recovery.on_discarded();
    let context = egui::Context::default();

    app.rearm_recovery_after_incomplete_abandon(PendingAbandonAction::Open, &context);

    assert!(app.document.is_dirty());
    assert!(app.crash_recovery.next_persist_delay().is_some());
}

#[test]
fn saving_before_close_respects_platform_follow_up() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let path = directory.path().join("note.txt");
    fs::write(&path, b"saved text")?;
    let mut document = Document::from_path(&path)?;
    document.replace_text("new text")?;
    let mut app = NoterApp {
        text: "new text".to_owned(),
        document,
        ..NoterApp::default()
    };
    arrange_pending_intent(&mut app, PendingAbandonAction::Quit);
    let context = egui::Context::default();

    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        app.save_pending_abandon(ui.ctx());
    });
    let commands = &output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("the root viewport should have output")
        .commands;

    assert_eq!(fs::read(&path)?, b"new text");
    assert!(!app.document.is_dirty());
    assert!(app.lifecycle.pending_intent().is_none());
    #[cfg(windows)]
    {
        assert!(app.error_msg.is_none());
        assert!(app.lifecycle.close_authorized(app.document.revision()));
        assert!(commands.contains(&egui::ViewportCommand::Close));
    }
    #[cfg(unix)]
    {
        assert!(!app.lifecycle.close_authorized(app.document.revision()));
        assert!(!commands.contains(&egui::ViewportCommand::Close));
        assert!(app.error_msg.is_none());
        assert!(
            app.save_follow_up
                .as_deref()
                .is_some_and(|message| message.contains("displaced recovery artifact"))
        );
    }
    Ok(())
}

#[test]
fn hidden_window_does_not_schedule_periodic_external_inspection()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let path = directory.path().join("hidden.txt");
    fs::write(&path, b"initial")?;
    let mut app = NoterApp {
        document: Document::from_path(&path)?,
        ..NoterApp::default()
    };
    app.last_external_inspect_at = Some(0.0);
    let context = egui::Context::default();
    let _ = context.run_headless_ui(egui::RawInput::default(), |_| {});
    let mut input = egui::RawInput {
        time: Some(20.0),
        ..Default::default()
    };
    let info = egui::ViewportInfo {
        focused: Some(true),
        occluded: Some(true),
        ..Default::default()
    };
    input.viewports.insert(egui::ViewportId::ROOT, info);

    let _ = context.run_headless_ui(egui::RawInput::default(), |_| {});
    let output = context.run_headless_ui(input, |ui| {
        app.maybe_inspect_external_change(ui.ctx());
    });

    let delay = output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map_or(std::time::Duration::MAX, |v| v.repaint_delay);
    assert_eq!(delay, std::time::Duration::MAX);
    assert_eq!(app.last_external_inspect_at, Some(0.0));
    Ok(())
}

#[test]
fn pending_action_waits_while_the_document_is_dirty() {
    let mut app = NoterApp::default();
    app.document
        .replace_text("unsaved text")
        .expect("the test edit should advance the document revision");
    arrange_pending_intent(&mut app, PendingAbandonAction::New);
    let context = egui::Context::default();
    let _ = context.run_headless_ui(egui::RawInput::default(), |_| {});

    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        app.continue_pending_abandon_if_clean(ui.ctx(), None);
    });
    let commands = &output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("the root viewport should have output")
        .commands;

    assert_eq!(commands.len(), 0);
    assert!(app.document.is_dirty());
    assert_eq!(
        app.lifecycle.pending_intent(),
        Some(PendingAbandonAction::New)
    );
}

#[test]
fn external_rewrite_prompts_and_keep_editing_preserves_save_conflict()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let path = directory.path().join("shared.txt");
    fs::write(&path, b"original")?;
    let document = Document::from_path(&path)?;
    let mut app = NoterApp {
        text: String::from(document.rope()),
        document,
        crash_recovery: CrashRecoverySession::open_at(directory.path().join("recovery")),
        ..NoterApp::default()
    };
    fs::write(&path, b"external revision")?;

    let context = egui::Context::default();
    let mut focused = egui::RawInput::default();
    focused.events.push(egui::Event::WindowFocused(true));
    let _ = context.run_headless_ui(focused, |ui| {
        app.maybe_inspect_external_change(ui.ctx());
    });
    assert!(app.conflict.is_prompting());
    assert_eq!(
        app.conflict.prompt_kind(),
        Some(ExternalChangeKind::ContentOrIdentityChanged)
    );
    assert!(app.ordinary_save_is_blocked());
    assert!(!app.save_is_blocked());
    assert!(app.external_memory_at_risk);
    assert!(app.has_unsaved_state());
    assert_eq!(
        persistence_status_label(&app.document, app.external_memory_at_risk),
        "Modified"
    );
    assert!(app.window_title().contains("shared.txt*"));

    let close_output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        app.request_close(ui.ctx());
    });
    let close_commands = &close_output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("the root viewport should have output")
        .commands;
    assert!(close_commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(!close_commands.contains(&egui::ViewportCommand::Close));
    assert_eq!(
        app.lifecycle.pending_intent(),
        Some(PendingAbandonAction::Quit)
    );
    app.cancel_pending_abandon();

    app.crash_recovery
        .force_due_persist_for_test(&app.document, app.selection);

    let effect = app
        .conflict
        .reduce(ConflictCommand::Decide(ConflictDecision::KeepEditing));
    assert_eq!(effect, ConflictEffect::None);
    assert!(!app.conflict.is_prompting());
    assert!(!app.ordinary_save_is_blocked());

    let outcome = app.document.save()?;
    assert!(matches!(outcome, SaveOutcome::Conflict { .. }));
    assert_eq!(fs::read(&path)?, b"external revision");
    assert_eq!(app.text, "original");
    drop(app);

    let recovered = CrashRecoverySession::open_at(directory.path().join("recovery"));
    let offer = recovered
        .active_offer()
        .expect("the retained in-memory disk version should be recoverable");
    assert_eq!(offer.metadata().content_len(), b"original".len());
    Ok(())
}

#[test]
fn overwrite_confirmation_reprompts_when_disk_changes_after_review()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let path = directory.path().join("overwrite-race.txt");
    fs::write(&path, b"original")?;
    let mut document = Document::from_path(&path)?;
    document.replace_text("local revision")?;
    let trusted_target = document.saved_target();
    let mut app = NoterApp {
        text: "local revision".to_owned(),
        document,
        ..NoterApp::default()
    };
    fs::write(&path, b"external revision A")?;
    let reviewed = match inspect_target(&path, SaveStage::InspectInitial)? {
        TargetState::Regular(observation) => observation,
        state => panic!("expected a regular-file observation, got {state:?}"),
    };
    let context = egui::Context::default();

    inspect_external_change_for_test(&mut app, &context);
    let effect = app
        .conflict
        .reduce(ConflictCommand::Decide(ConflictDecision::RequestOverwrite));
    app.apply_conflict_effect(effect, &context);
    assert!(app.conflict.is_confirming_overwrite());

    fs::write(&path, b"newer external revision B")?;
    let effect = app
        .conflict
        .reduce(ConflictCommand::Decide(ConflictDecision::ConfirmOverwrite));
    assert_eq!(effect, ConflictEffect::AuthorizeOverwrite(reviewed));
    app.apply_conflict_effect(effect, &context);

    assert_eq!(fs::read(&path)?, b"newer external revision B");
    assert_eq!(app.text, "local revision");
    assert!(app.document.is_dirty());
    assert_eq!(app.document.saved_target(), trusted_target);
    assert!(app.conflict.is_prompting());
    assert!(!app.conflict.is_confirming_overwrite());
    assert_eq!(
        app.conflict.prompt_kind(),
        Some(ExternalChangeKind::ContentOrIdentityChanged)
    );
    assert!(app.external_memory_at_risk);
    assert!(
        app.error_msg
            .as_deref()
            .is_some_and(|message| { message.contains("disk version changed again") })
    );
    Ok(())
}

#[test]
fn overwrite_confirmation_commits_when_reviewed_disk_state_is_unchanged()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let path = directory.path().join("overwrite-unchanged.txt");
    fs::write(&path, b"original")?;
    let mut document = Document::from_path(&path)?;
    document.replace_text("local revision")?;
    let mut app = NoterApp {
        text: "local revision".to_owned(),
        document,
        ..NoterApp::default()
    };
    fs::write(&path, b"external revision A")?;
    let reviewed = match inspect_target(&path, SaveStage::InspectInitial)? {
        TargetState::Regular(observation) => observation,
        state => panic!("expected a regular-file observation, got {state:?}"),
    };
    let context = egui::Context::default();

    inspect_external_change_for_test(&mut app, &context);
    let effect = app
        .conflict
        .reduce(ConflictCommand::Decide(ConflictDecision::RequestOverwrite));
    app.apply_conflict_effect(effect, &context);
    let effect = app
        .conflict
        .reduce(ConflictCommand::Decide(ConflictDecision::ConfirmOverwrite));
    assert_eq!(effect, ConflictEffect::AuthorizeOverwrite(reviewed));
    app.apply_conflict_effect(effect, &context);

    assert_eq!(fs::read(&path)?, b"local revision");
    assert!(!app.document.is_dirty());
    assert!(!app.conflict.is_prompting());
    assert!(!app.external_memory_at_risk);
    Ok(())
}

#[test]
fn clean_external_reload_accepts_disk_without_dirty_lifecycle()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let recovery_path = directory.path().join("recovery");
    let path = directory.path().join("clean-reload.txt");
    fs::write(&path, b"original")?;
    let document = Document::from_path(&path)?;
    let mut app = NoterApp {
        text: String::from(document.rope()),
        document,
        crash_recovery: CrashRecoverySession::open_at(&recovery_path),
        ..NoterApp::default()
    };
    fs::write(&path, b"external revision")?;
    let context = egui::Context::default();

    inspect_external_change_for_test(&mut app, &context);
    assert!(!app.document.is_dirty());
    assert!(app.external_memory_at_risk);
    app.crash_recovery
        .force_due_persist_for_test(&app.document, app.selection);
    app.defer_input_events(vec![egui::Event::Text("stale editor input".to_owned())]);
    assert_ne!(app.deferred_input_events.len(), 0);

    request_external_reload_for_test(&mut app, &context);

    assert_eq!(app.text, "external revision");
    assert_eq!(app.deferred_input_events.len(), 0);
    assert!(!app.markdown_editor.has_deferred_input());
    assert!(!app.document.is_dirty());
    assert!(app.lifecycle.pending_intent().is_none());
    assert!(!app.conflict.is_prompting());
    assert!(!app.external_memory_at_risk);
    let _ = context.run_headless_ui(ui_input(800.0, 600.0, 0.1), |ui| {
        app.restore_deferred_input(ui);
        app.show_editor(ui);
    });
    assert_eq!(app.text, "external revision");
    assert_eq!(String::from(app.document.rope()), "external revision");
    drop(app);

    let recovered = CrashRecoverySession::open_at(&recovery_path);
    assert!(
        recovered.active_offer().is_none(),
        "successful Reload must retire the explicitly discarded retained copy"
    );
    Ok(())
}

#[test]
fn focus_regain_inspection_precedes_same_frame_destructive_shortcut()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let path = directory.path().join("focus-race.txt");
    fs::write(&path, b"retained memory")?;
    let document = Document::from_path(&path)?;
    let mut app = NoterApp {
        text: String::from(document.rope()),
        document,
        ..NoterApp::default()
    };
    fs::write(&path, b"external revision")?;
    let context = egui::Context::default();
    theme::configure_styles(&context);
    let command = egui::Modifiers {
        ctrl: true,
        command: true,
        ..egui::Modifiers::NONE
    };
    let mut input = ui_input(1_200.0, 760.0, 0.0);
    input.events = vec![
        egui::Event::WindowFocused(true),
        key_press(command, egui::Key::N),
    ];

    let _ = context.run_headless_ui(input, |ui| app.render_frame(ui));

    assert_eq!(app.text, "retained memory");
    assert_eq!(app.document.path(), Some(path.as_path()));
    assert!(app.external_memory_at_risk);
    assert!(app.conflict.is_prompting());
    assert!(app.lifecycle.pending_intent().is_none());
    Ok(())
}

#[test]
fn newly_opened_external_change_modal_defers_same_frame_document_input()
-> Result<(), Box<dyn std::error::Error>> {
    let cases = [
        ("text", egui::Event::Text("T".to_owned()), "originalT"),
        ("paste", egui::Event::Paste("P".to_owned()), "originalP"),
        (
            "IME commit",
            egui::Event::Ime(egui::ImeEvent::Commit("漢".to_owned())),
            "original漢",
        ),
    ];

    for (label, event, expected) in cases {
        let directory = tempdir()?;
        let path = directory.path().join(format!("{label}.txt"));
        fs::write(&path, b"original")?;
        let document = Document::from_path(&path)?;
        let selection = Selection::caret("original".len());
        let mut app = NoterApp {
            text: String::from(document.rope()),
            document,
            selection,
            pending_selection_restore: Some(selection),
            crash_recovery: CrashRecoverySession::open_at(directory.path().join("recovery")),
            ..NoterApp::default()
        };
        let context = egui::Context::default();
        theme::configure_styles(&context);
        let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.0), |ui| {
            app.render_frame(ui);
        });
        fs::write(&path, b"external revision")?;
        let mut input = ui_input(1_200.0, 760.0, 0.1);
        input.events = vec![egui::Event::WindowFocused(true), event];

        let _ = context.run_headless_ui(input, |ui| app.render_frame(ui));

        assert!(app.conflict.is_prompting(), "{label}");
        assert_eq!(app.text, "original", "{label}");
        assert!(!app.deferred_input_events.is_empty(), "{label}");
        let effect = app
            .conflict
            .reduce(ConflictCommand::Decide(ConflictDecision::KeepEditing));
        app.apply_conflict_effect(effect, &context);
        let _ = context.run_headless_ui(ui_input(1_200.0, 760.0, 0.2), |ui| {
            app.render_frame(ui);
        });

        assert_eq!(app.text, expected, "{label}");
        assert_eq!(String::from(app.document.rope()), expected, "{label}");
        assert!(app.document.is_dirty(), "{label}");
        assert!(app.deferred_input_events.is_empty(), "{label}");
    }
    Ok(())
}

#[test]
fn external_retention_revokes_same_revision_close_authorization()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let path = directory.path().join("closing-race.txt");
    fs::write(&path, b"retained memory")?;
    let document = Document::from_path(&path)?;
    let revision = document.revision();
    let mut app = NoterApp {
        text: String::from(document.rope()),
        document,
        ..NoterApp::default()
    };
    let context = egui::Context::default();
    let first_close = context.run_headless_ui(egui::RawInput::default(), |ui| {
        app.request_close(ui.ctx());
    });
    assert!(app.lifecycle.close_authorized(revision));
    assert!(
        first_close
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .expect("the root viewport should have output")
            .commands
            .contains(&egui::ViewportCommand::Close)
    );

    fs::write(&path, b"external revision")?;
    let mut focused = egui::RawInput::default();
    focused.events.push(egui::Event::WindowFocused(true));
    let inspected = context.run_headless_ui(focused, |ui| {
        app.maybe_inspect_external_change(ui.ctx());
    });
    let commands = &inspected
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("the root viewport should have output")
        .commands;

    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(!app.lifecycle.close_authorized(revision));
    assert_eq!(
        app.lifecycle.pending_intent(),
        Some(PendingAbandonAction::Quit)
    );
    assert!(app.external_memory_at_risk);
    Ok(())
}

#[test]
fn dirty_external_reload_requires_lifecycle_and_cancel_retains_conflict()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let path = directory.path().join("dirty-reload.txt");
    fs::write(&path, b"original")?;
    let mut document = Document::from_path(&path)?;
    document.replace_text("local edit")?;
    let mut app = NoterApp {
        text: "local edit".to_owned(),
        document,
        ..NoterApp::default()
    };
    fs::write(&path, b"external revision")?;
    let context = egui::Context::default();

    inspect_external_change_for_test(&mut app, &context);
    request_external_reload_for_test(&mut app, &context);

    assert_eq!(app.text, "local edit");
    assert_eq!(fs::read(&path)?, b"external revision");
    assert_eq!(
        app.lifecycle.pending_intent(),
        Some(PendingAbandonAction::Reload)
    );
    assert_eq!(
        app.conflict.prompt_kind(),
        Some(ExternalChangeKind::ContentOrIdentityChanged)
    );

    app.cancel_pending_abandon();

    assert!(app.lifecycle.pending_intent().is_none());
    assert!(app.document.is_dirty());
    assert_eq!(app.text, "local edit");
    assert_eq!(
        app.conflict.prompt_kind(),
        Some(ExternalChangeKind::ContentOrIdentityChanged)
    );
    assert!(app.external_memory_at_risk);
    Ok(())
}

#[test]
fn save_before_dirty_external_reload_uses_durable_conflict_check()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let path = directory.path().join("save-before-reload.txt");
    fs::write(&path, b"original")?;
    let mut document = Document::from_path(&path)?;
    document.replace_text("local edit")?;
    let mut app = NoterApp {
        text: "local edit".to_owned(),
        document,
        ..NoterApp::default()
    };
    fs::write(&path, b"external revision")?;
    let context = egui::Context::default();

    inspect_external_change_for_test(&mut app, &context);
    request_external_reload_for_test(&mut app, &context);
    assert!(!app.pending_abandon_save_is_blocked());

    app.save_pending_abandon(&context);

    assert_eq!(fs::read(&path)?, b"external revision");
    assert_eq!(app.text, "local edit");
    assert!(app.document.is_dirty());
    assert!(app.lifecycle.pending_intent().is_none());
    assert_eq!(
        app.conflict.prompt_kind(),
        Some(ExternalChangeKind::ContentOrIdentityChanged)
    );
    assert!(app.error_msg.as_deref().is_some_and(|message| {
        message.contains("Save stopped because the destination changed")
    }));
    Ok(())
}

#[test]
fn failed_dirty_external_reload_retains_conflict_text_and_recovery()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let recovery_path = directory.path().join("recovery");
    let path = directory.path().join("failed-dirty-reload.txt");
    fs::write(&path, b"original")?;
    let mut document = Document::from_path(&path)?;
    document.replace_text("local edit")?;
    let mut app = NoterApp {
        text: "local edit".to_owned(),
        document,
        crash_recovery: CrashRecoverySession::open_at(&recovery_path),
        ..NoterApp::default()
    };
    fs::remove_file(&path)?;
    let context = egui::Context::default();

    inspect_external_change_for_test(&mut app, &context);
    request_external_reload_for_test(&mut app, &context);
    app.discard_pending_abandon(&context);

    assert_eq!(app.text, "local edit");
    assert!(app.document.is_dirty());
    assert!(app.lifecycle.pending_intent().is_none());
    assert_eq!(
        app.conflict.prompt_kind(),
        Some(ExternalChangeKind::Deleted)
    );
    assert!(app.external_memory_at_risk);
    assert!(
        app.error_msg
            .as_deref()
            .is_some_and(|message| { message.contains("Failed to open file") })
    );
    app.crash_recovery
        .force_due_persist_for_test(&app.document, app.selection);
    drop(app);

    let recovered = CrashRecoverySession::open_at(&recovery_path);
    let offer = recovered
        .active_offer()
        .expect("the failed reload should keep the local edit recoverable");
    assert_eq!(offer.metadata().content_len(), b"local edit".len());
    Ok(())
}

#[test]
fn failed_external_reload_keeps_the_retained_copy_protected()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let recovery_path = directory.path().join("recovery");
    let path = directory.path().join("vanished.txt");
    fs::write(&path, b"present")?;
    let document = Document::from_path(&path)?;
    let mut app = NoterApp {
        text: String::from(document.rope()),
        document,
        crash_recovery: CrashRecoverySession::open_at(&recovery_path),
        ..NoterApp::default()
    };
    fs::remove_file(&path)?;

    let context = egui::Context::default();
    inspect_external_change_for_test(&mut app, &context);
    assert_eq!(
        app.conflict.prompt_kind(),
        Some(ExternalChangeKind::Deleted)
    );
    app.crash_recovery
        .force_due_persist_for_test(&app.document, app.selection);
    let records_dir = recovery_store_root_for_test(&recovery_path).join("records");
    let record_path = fs::read_dir(&records_dir)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|candidate| {
            candidate
                .extension()
                .is_some_and(|extension| extension == "rec")
        })
        .expect("the forced persist must create one recovery record");
    let encoded_record = fs::read(&record_path)?;

    request_external_reload_for_test(&mut app, &context);
    // Reload of a missing path surfaces an open failure and leaves recovery
    // free of a silent overwrite.
    assert_eq!(app.text, "present");
    assert_eq!(
        app.conflict.prompt_kind(),
        Some(ExternalChangeKind::Deleted)
    );
    assert!(app.external_memory_at_risk);
    assert!(app.has_unsaved_state());
    assert!(
        app.error_msg
            .as_deref()
            .is_some_and(|message| message.contains("Failed to open file"))
    );
    assert_eq!(
        fs::read(&record_path)?,
        encoded_record,
        "failed Reload must leave the already-durable exact record untouched"
    );
    drop(app);

    let recovered = CrashRecoverySession::open_at(&recovery_path);
    let offer = recovered
        .active_offer()
        .expect("failed Reload must preserve the already-durable retained clean copy");
    assert_eq!(offer.metadata().content_len(), b"present".len());
    assert_eq!(
        offer.metadata().content_checksum(),
        noter::core::save::ContentFingerprint::from_bytes(b"present")
    );
    assert_eq!(offer.metadata().selection(), Selection::caret(0));
    Ok(())
}

#[test]
fn failed_reload_error_survives_recovery_unavailability() -> Result<(), Box<dyn std::error::Error>>
{
    let directory = tempdir()?;
    let path = directory.path().join("missing-on-reload.txt");
    fs::write(&path, b"saved")?;
    let mut document = Document::from_path(&path)?;
    document.replace_text("local edit")?;
    let blocked_recovery = directory.path().join("blocked-recovery-root");
    fs::write(&blocked_recovery, b"not a directory")?;
    let mut app = NoterApp {
        text: "local edit".to_owned(),
        document,
        crash_recovery: CrashRecoverySession::open_at(blocked_recovery),
        ..NoterApp::default()
    };
    assert!(app.crash_recovery.is_unavailable());
    fs::remove_file(&path)?;
    let context = egui::Context::default();

    app.request_reload(&context);
    app.discard_pending_abandon(&context);

    assert_eq!(app.text, "local edit");
    assert!(app.document.is_dirty());
    assert!(app.error_msg.as_deref().is_some_and(|message| {
        message.contains("Failed to open file") && message != RECOVERY_UNAVAILABLE_MESSAGE
    }));
    Ok(())
}

#[test]
fn untitled_documents_skip_external_inspection() {
    let mut app = NoterApp::default();
    app.document
        .replace_text("scratch")
        .expect("fixture edit should advance the revision");
    app.text = "scratch".to_owned();
    let context = egui::Context::default();
    let _ = context.run_headless_ui(egui::RawInput::default(), |ui| {
        app.maybe_inspect_external_change(ui.ctx());
    });
    assert!(!app.conflict.is_prompting());
    assert!(!app.ordinary_save_is_blocked());
}

#[test]
fn post_save_warning_stops_the_pending_action_for_review() {
    let mut app = NoterApp {
        save_follow_up: Some("Saved. Follow-up: inspect retained artifact".to_owned()),
        ..NoterApp::default()
    };
    arrange_saving_intent(&mut app, PendingAbandonAction::Quit);
    let context = egui::Context::default();
    let _ = context.run_headless_ui(egui::RawInput::default(), |_| {});

    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        app.continue_pending_abandon_if_clean(ui.ctx(), None);
    });
    let commands = &output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("the root viewport should have output")
        .commands;

    assert_eq!(commands.len(), 0);
    assert!(app.lifecycle.pending_intent().is_none());
    assert!(!app.lifecycle.close_authorized(app.document.revision()));
    assert!(app.save_follow_up.is_some());
    assert!(app.error_msg.is_none());
}

#[test]
fn pending_quit_waits_for_a_roaming_offer_revealed_by_save()
-> Result<(), Box<dyn std::error::Error>> {
    use noter::core::recovery::{
        RecoveryDocumentId, RecoveryInstanceId, RecoveryLineageGeneration, RecoverySnapshot,
        RecoverySnapshotParts, RecoveryWallTime,
    };
    use noter::core::recovery_store::RecoveryStore;
    use noter::core::revision::Revision;
    use noter::core::save::{Durability, SaveWarnings};
    use noter::core::text_format::{Bom, Encoding};

    let root = tempdir()?;
    let local_state = root.path().join("local");
    let legacy_state = root.path().join("legacy");
    let local_store = RecoveryStore::open_in_state(&local_state)?;
    let legacy_store = RecoveryStore::open_in_state(&legacy_state)?;
    let parts = |instance, timestamp, content: &[u8]| RecoverySnapshotParts {
        document_id: RecoveryDocumentId::new([91; 16]),
        instance_id: RecoveryInstanceId::new([instance; 16]),
        revision: Revision::new(1),
        created_at: RecoveryWallTime::from_unix_millis(timestamp),
        updated_at: RecoveryWallTime::from_unix_millis(timestamp + 1),
        original_path: b"safe.txt".to_vec(),
        bom: Bom::Absent,
        encoding: Encoding::Utf8,
        selection: Selection::caret(0),
        content: content.to_vec(),
    };
    let old =
        RecoverySnapshot::try_new(parts(91, 1, b"roaming work")).expect("legacy fixture snapshot");
    legacy_store.persist(&old)?;
    let local = RecoverySnapshot::try_new_with_lineage(
        parts(92, 3, b"local work"),
        RecoveryLineageGeneration::new(2),
        Some(old.instance_id()),
    )
    .expect("local fixture snapshot");
    local_store.persist(&local)?;
    let mut recovery =
        CrashRecoverySession::open_with_legacy_state(&local_state, Some(&legacy_state));
    let _ = recovery.restore_active_offer().expect("restore local work");
    recovery.defer_startup_offers();
    assert!(recovery.has_pending_legacy_review());

    let path = root.path().join("safe.txt");
    fs::write(&path, b"local work")?;
    let document = Document::from_path(&path)?;
    let observation = match inspect_target(&path, SaveStage::InspectInitial)? {
        TargetState::Regular(observation) => observation,
        state => panic!("expected a regular file, got {state:?}"),
    };
    let mut app = NoterApp {
        text: "local work".to_owned(),
        document,
        crash_recovery: recovery,
        ..NoterApp::default()
    };
    arrange_saving_intent(&mut app, PendingAbandonAction::Quit);
    let reservation = test_save_recovery_reservation(&mut app, SaveAttempt::Current(path));
    app.handle_save_result(
        Ok(SaveOutcome::Committed {
            revision: app.document.revision(),
            durability: Durability::FileAndDirectorySynced,
            observation,
            warnings: SaveWarnings::default(),
        }),
        reservation,
    );
    assert!(app.crash_recovery.active_offer().is_some());
    assert!(app.error_msg.is_none());

    let context = egui::Context::default();
    let _ = context.run_headless_ui(egui::RawInput::default(), |_| {});
    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        app.continue_pending_abandon_if_clean(ui.ctx(), None);
    });
    assert_eq!(
        output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .expect("root viewport")
            .commands
            .len(),
        0
    );
    assert!(app.lifecycle.pending_intent().is_none());
    assert!(!app.lifecycle.close_authorized(app.document.revision()));
    assert!(legacy_store.record_path(old.instance_id()).exists());
    Ok(())
}

#[test]
fn same_frame_editor_input_is_recorded_before_native_close_decision() {
    let mut app = NoterApp::default();
    let context = egui::Context::default();
    context.memory_mut(|memory| memory.request_focus(app.editor_id()));
    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Text("unsaved".to_owned()));
    input
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);

    let output = context.run_headless_ui(input, |ui| app.render_frame(ui));
    let commands = &output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("the root viewport should have output")
        .commands;

    assert_eq!(app.text, "unsaved");
    assert_eq!(String::from(app.document.rope()), "unsaved");
    assert!(app.document.is_dirty());
    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(!commands.contains(&egui::ViewportCommand::Close));
    assert_eq!(
        app.lifecycle.pending_intent(),
        Some(PendingAbandonAction::Quit)
    );
}

#[test]
fn noncommitted_cleanup_failure_is_visible() {
    use noter::core::revision::Revision;
    use noter::core::save::{SaveStage, StorageError};

    let mut app = NoterApp::default();
    let reservation =
        test_save_recovery_reservation(&mut app, SaveAttempt::SaveAs(PathBuf::from("new.txt")));
    app.handle_save_result(
        Ok(SaveOutcome::NotCommitted {
            revision: Revision::INITIAL,
            error: StorageError::new(SaveStage::Write, "primary failure"),
            cleanup_error: Some(StorageError::new(
                SaveStage::Cleanup,
                "private artifact was preserved",
            )),
        }),
        reservation,
    );

    let message = app.error_msg.expect("the failure must be visible");
    assert!(message.contains("could not write in the current directory"));
    assert!(message.contains("This text is still open"));
    assert!(!message.contains("primary failure"));
    assert!(message.contains("Cleanup also failed"));
    assert!(message.contains("private artifact was preserved"));
    assert_eq!(app.save_recoveries.len(), 0);
}

#[test]
fn a_failed_save_names_the_folder_instead_of_the_engine_diagnostic() {
    use noter::core::revision::Revision;
    use noter::core::save::{SaveStage, StorageError};

    let mut app = NoterApp::default();
    let before = String::from(app.document.rope());
    let reservation = test_save_recovery_reservation(
        &mut app,
        SaveAttempt::SaveAs(PathBuf::from("readonly").join("note.txt")),
    );
    app.handle_save_result(
        Ok(SaveOutcome::NotCommitted {
            revision: Revision::INITIAL,
            error: StorageError::new(
                SaveStage::CreateTemporary,
                "create private sibling failed with PermissionDenied, OS code 13",
            ),
            cleanup_error: None,
        }),
        reservation,
    );

    let message = app.error_msg.expect("the failure must be visible");
    assert!(message.contains("could not write in `readonly`"));
    assert!(message.contains("the file on disk was not changed"));
    assert!(message.contains("Choose another location"));
    assert!(!message.contains("PermissionDenied"));
    assert!(!message.contains("OS code"));
    assert!(!message.contains("create private sibling"));
    assert_eq!(String::from(app.document.rope()), before);
    assert_eq!(app.save_recoveries.len(), 0);
}

#[test]
fn unknown_commit_recovery_artifact_is_visible() {
    use noter::core::revision::Revision;
    use noter::core::save::{SaveStage, StorageError};

    let mut app = NoterApp::default();
    let reservation =
        test_save_recovery_reservation(&mut app, SaveAttempt::Current(PathBuf::from("note.txt")));
    app.handle_save_result(
        Ok(SaveOutcome::CommitStateUnknown {
            revision: Revision::INITIAL,
            error: StorageError::new(SaveStage::Reconcile, "destination state differs"),
            recovery_artifact: StorageError::new(
                SaveStage::Cleanup,
                "inspect `.noter-save-recovery.tmp` before retrying",
            ),
        }),
        reservation,
    );

    assert!(app.error_msg.is_none());
    let recovery = app
        .save_recoveries
        .first()
        .expect("the recovery action must be retained");
    let message = &recovery.message;
    assert!(message.contains("destination state differs"));
    assert!(message.contains(".noter-save-recovery.tmp"));
    assert!(message.contains("before retrying"));
    assert!(recovery.notice_pending);
    assert_eq!(recovery.destination, PathBuf::from("note.txt"));
    assert_eq!(recovery.destination_label, "note.txt");
}

#[test]
fn committed_save_warnings_remain_visible() {
    use noter::core::revision::Revision;
    use noter::core::save::{
        ContentFingerprint, Durability, FileChangeToken, FileIdentity, FileObservation, SaveStage,
        SaveWarnings, StorageError,
    };

    let warning = StorageError::new(SaveStage::SyncParent, "directory sync failed");
    let observation = FileObservation::new(
        FileIdentity::new(1, 2),
        ContentFingerprint::from_bytes(b"saved"),
        5,
        1,
        FileChangeToken::new(3, 4),
    );
    let mut app = NoterApp::default();
    let reservation =
        test_save_recovery_reservation(&mut app, SaveAttempt::Current(PathBuf::from("note.txt")));

    app.handle_save_result(
        Ok(SaveOutcome::Committed {
            revision: Revision::INITIAL,
            durability: Durability::FileSynced,
            observation,
            warnings: SaveWarnings::new(Vec::new(), vec![warning]),
        }),
        reservation,
    );

    assert!(app.error_msg.is_none());
    assert_eq!(
        app.save_follow_up.as_deref(),
        Some(
            "Keep this window open and Save again. Saved, but storage durability is uncertain. directory sync failed"
        )
    );
    assert!(app.save_durability.is_at_risk());
    assert!(app.has_unsaved_state());
    assert!(app.crash_recovery.next_persist_delay().is_some());
    app.crash_recovery
        .force_due_persist_for_test(&app.document, app.selection);
    let state_root = app.test_recovery_root.as_ref().expect("test recovery root");
    let records_dir = recovery_store_root_for_test(state_root.path()).join("records");
    assert!(
        fs::read_dir(records_dir)
            .expect("recovery records")
            .filter_map(Result::ok)
            .any(|entry| entry.path().extension().is_some_and(|ext| ext == "rec"))
    );
    let context = egui::Context::default();
    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        app.request_close(ui.ctx());
    });
    assert!(
        output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .expect("root viewport")
            .commands
            .contains(&egui::ViewportCommand::CancelClose)
    );
    app.cancel_pending_abandon();

    let reservation =
        test_save_recovery_reservation(&mut app, SaveAttempt::Current(PathBuf::from("note.txt")));
    app.handle_save_result(
        Ok(SaveOutcome::Committed {
            revision: Revision::INITIAL,
            durability: Durability::FileAndDirectorySynced,
            observation,
            warnings: SaveWarnings::default(),
        }),
        reservation,
    );
    assert!(!app.save_durability.is_at_risk());
    assert!(!app.has_unsaved_state());

    let reservation =
        test_save_recovery_reservation(&mut app, SaveAttempt::Current(PathBuf::from("note.txt")));
    app.handle_save_result(
        Ok(SaveOutcome::Committed {
            revision: Revision::INITIAL,
            durability: Durability::FileAndDirectorySynced,
            observation,
            warnings: SaveWarnings::new(
                vec![StorageError::new(SaveStage::Cleanup, "backup remains")],
                Vec::new(),
            ),
        }),
        reservation,
    );
    assert!(!app.save_durability.is_at_risk());
    assert!(!app.has_unsaved_state());
    assert!(app.error_msg.is_none());
    assert!(app.save_follow_up.as_deref().is_some_and(|text| {
        text.starts_with("Saved. Follow-up:") && text.contains("backup remains")
    }));
}

#[test]
fn clean_close_is_forwarded_to_the_viewport() {
    let mut app = NoterApp::default();
    let context = egui::Context::default();

    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        app.request_close(ui.ctx());
    });
    let commands = &output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("the root viewport should have output")
        .commands;

    assert!(commands.contains(&egui::ViewportCommand::Close));
    assert!(!commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(app.error_msg.is_none());
}

#[test]
fn hard_link_save_is_available_only_after_gui_confirmation()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let selected = directory.path().join("selected.txt");
    let other_link = directory.path().join("other.txt");
    fs::write(&selected, b"shared original")?;
    fs::hard_link(&selected, &other_link)?;

    let mut document = Document::from_path(&selected)?;
    document.replace_text("selected replacement")?;
    let mut app = NoterApp {
        text: "selected replacement".to_owned(),
        document,
        ..NoterApp::default()
    };

    app.do_save();

    assert!(matches!(
        app.pending_hard_link_save,
        Some(PendingHardLinkSave::Current { link_count, .. }) if link_count >= 2
    ));
    assert_eq!(fs::read(&selected)?, b"shared original");
    assert_eq!(fs::read(&other_link)?, b"shared original");

    let context = egui::Context::default();
    let output = context.run_headless_ui(egui::RawInput::default(), |ui| {
        app.show_hard_link_confirmation(ui.ctx(), None);
    });
    assert_ne!(output.shapes.len(), 0);

    app.confirm_pending_hard_link_save();

    assert!(app.pending_hard_link_save.is_none());
    assert_eq!(fs::read(&selected)?, b"selected replacement");
    assert_eq!(fs::read(&other_link)?, b"shared original");
    assert!(!app.document.is_dirty());
    Ok(())
}

#[test]
fn hard_link_save_as_confirmation_adopts_only_the_selected_entry()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let selected = directory.path().join("selected.txt");
    let other_link = directory.path().join("other.txt");
    fs::write(&selected, b"shared original")?;
    fs::hard_link(&selected, &other_link)?;

    let mut app = NoterApp {
        text: "new document".to_owned(),
        ..NoterApp::default()
    };
    app.document.replace_text(&app.text)?;

    app.do_save_as_to(selected.clone());

    assert!(matches!(
        app.pending_hard_link_save,
        Some(PendingHardLinkSave::SaveAs { link_count, .. }) if link_count >= 2
    ));
    assert!(app.document.path().is_none());

    app.confirm_pending_hard_link_save();

    assert!(app.pending_hard_link_save.is_none());
    assert_eq!(app.document.path(), Some(selected.as_path()));
    assert_eq!(fs::read(&selected)?, b"new document");
    assert_eq!(fs::read(&other_link)?, b"shared original");
    assert!(!app.document.is_dirty());
    Ok(())
}

#[test]
fn hard_link_save_as_confirmation_rejects_a_rebound_selected_entry()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let selected = directory.path().join("selected.txt");
    let other_link = directory.path().join("other.txt");
    fs::write(&selected, b"shared original")?;
    fs::hard_link(&selected, &other_link)?;

    let mut app = NoterApp {
        text: "new document".to_owned(),
        ..NoterApp::default()
    };
    app.document.replace_text(&app.text)?;
    app.do_save_as_to(selected.clone());
    assert!(app.pending_hard_link_save.is_some());

    fs::remove_file(&selected)?;
    fs::write(&selected, b"external replacement")?;
    app.confirm_pending_hard_link_save();

    assert!(app.pending_hard_link_save.is_none());
    assert_eq!(fs::read(&selected)?, b"external replacement");
    assert_eq!(fs::read(&other_link)?, b"shared original");
    assert!(app.document.path().is_none());
    assert!(app.document.is_dirty());
    assert!(
        app.error_msg
            .as_deref()
            .is_some_and(|message| message.contains("destination changed"))
    );
    Ok(())
}

#[test]
fn save_as_to_single_link_destination_commits_without_confirmation()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let selected = directory.path().join("selected.txt");
    fs::write(&selected, b"previous document")?;

    let mut app = NoterApp {
        text: "replacement document".to_owned(),
        ..NoterApp::default()
    };
    app.document.replace_text(&app.text)?;

    app.do_save_as_to(selected.clone());

    assert!(app.pending_hard_link_save.is_none());
    assert_eq!(app.document.path(), Some(selected.as_path()));
    assert_eq!(fs::read(&selected)?, b"replacement document");
    assert!(!app.document.is_dirty());
    #[cfg(windows)]
    assert!(app.error_msg.is_none());
    #[cfg(unix)]
    {
        assert!(app.error_msg.is_none());
        assert!(
            app.save_follow_up
                .as_deref()
                .is_some_and(|message| message.contains("displaced recovery artifact")
                    && message.starts_with("Saved."))
        );
    }
    Ok(())
}

#[test]
fn explicit_reconciliation_is_required_before_saving_to_any_destination()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let original = directory.path().join("original.txt");
    let preserved = directory.path().join("preserved.txt");
    fs::write(&original, b"original")?;
    let mut document = Document::from_path(&original)?;
    document.replace_text("first preserved revision")?;
    let mut app = NoterApp {
        text: "first preserved revision".to_owned(),
        document,
        save_recoveries: vec![active_test_recovery(
            original.clone(),
            "Inspect the retained recovery artifact.",
        )],
        ..NoterApp::default()
    };

    app.do_save_as_to(preserved.clone());

    assert_eq!(app.document.path(), Some(original.as_path()));
    assert_eq!(app.save_recoveries.len(), 1);
    assert!(app.save_recoveries[0].notice_pending);
    assert!(!preserved.exists());
    assert_eq!(fs::read(&original)?, b"original");
    assert!(app.document.is_dirty());
    assert_eq!(app.error_msg.as_deref(), Some(SAVE_RECOVERY_BLOCK_MESSAGE));

    assert!(app.reconcile_save_recovery(0));
    app.do_save_as_to(preserved.clone());

    assert_eq!(app.document.path(), Some(preserved.as_path()));
    assert_eq!(fs::read(&preserved)?, b"first preserved revision");
    assert_eq!(fs::read(&original)?, b"original");
    assert!(!app.document.is_dirty());
    Ok(())
}

#[test]
fn unresolved_recovery_blocks_hard_link_save_before_confirmation()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let original = directory.path().join("original.txt");
    let selected = directory.path().join("selected.txt");
    let other_link = directory.path().join("other.txt");
    fs::write(&original, b"original")?;
    fs::write(&selected, b"shared")?;
    fs::hard_link(&selected, &other_link)?;
    let mut document = Document::from_path(&original)?;
    document.replace_text("first preserved revision")?;
    let mut app = NoterApp {
        text: "first preserved revision".to_owned(),
        document,
        save_recoveries: vec![active_test_recovery(
            original.clone(),
            "Inspect the retained recovery artifact.",
        )],
        ..NoterApp::default()
    };

    app.do_save_as_to(selected.clone());
    assert!(app.pending_hard_link_save.is_none());
    assert_eq!(app.document.path(), Some(original.as_path()));
    assert_eq!(fs::read(&selected)?, b"shared");
    assert_eq!(fs::read(&other_link)?, b"shared");
    assert!(app.document.is_dirty());

    assert!(app.reconcile_save_recovery(0));
    app.do_save_as_to(selected.clone());
    assert!(matches!(
        app.pending_hard_link_save,
        Some(PendingHardLinkSave::SaveAs { .. })
    ));
    app.confirm_pending_hard_link_save();

    assert_eq!(app.document.path(), Some(selected.as_path()));
    assert_eq!(fs::read(&selected)?, b"first preserved revision");
    assert_eq!(fs::read(&other_link)?, b"shared");
    assert_eq!(app.save_recoveries.len(), 0);
    assert!(!app.document.is_dirty());
    Ok(())
}

fn sample_update_report(
    availability: UpdateAvailability,
    managed_by: Option<crate::updater::PackageManager>,
) -> UpdateCheckReport {
    UpdateCheckReport {
        current_version: "0.1.0-beta.2.2".to_owned(),
        latest: crate::updater::ReleaseInfo {
            tag: "v0.1.0-beta.2.3".to_owned(),
            version: "0.1.0-beta.2.3".to_owned(),
            release_notes_url: "https://github.com/blisspixel/noter/releases/tag/v0.1.0-beta.2.3"
                .to_owned(),
        },
        availability,
        managed_by,
        asset: crate::updater::platform_asset_for("windows", "x86_64"),
    }
}

fn render_updates_dialog_names(app: &mut NoterApp) -> Vec<String> {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let _ = ctx.run_headless_ui(egui::RawInput::default(), |ui| {
        app.show_updates(ui.ctx());
    });
    let output = ctx.run_headless_ui(egui::RawInput::default(), |ui| {
        app.show_updates(ui.ctx());
    });
    accesskit_names(&output)
}

#[test]
fn updates_dialog_opens_idle_without_starting_a_network_check() {
    let mut app = NoterApp {
        updates: UpdateStatusState::Open,
        ..NoterApp::default()
    };
    let labels = render_updates_dialog_names(&mut app);
    assert!(matches!(app.update_action, UpdateActionState::Idle));
    assert!(app.updates.is_open());
    assert!(labels.iter().any(|name| name == "Check for updates"));
}

#[test]
fn updates_dialog_blocks_install_while_document_is_dirty_and_supports_confirm_cancel() {
    let report = sample_update_report(UpdateAvailability::UpdateAvailable, None);
    let mut app = NoterApp {
        updates: UpdateStatusState::Open,
        update_action: UpdateActionState::Ready(report.clone()),
        ..NoterApp::default()
    };
    app.document
        .replace_text("dirty unsaved edit")
        .expect("dirty document");
    assert!(app.document.is_dirty());

    let dirty_names = render_updates_dialog_names(&mut app);
    assert!(
        dirty_names
            .iter()
            .any(|name| name.contains("Save or discard unsaved changes"))
    );
    assert!(
        !dirty_names
            .iter()
            .any(|name| name == "Install v0.1.0-beta.2.3...")
    );

    // Clean document exposes the install button and confirm/cancel two-step gate.
    let mut clean_app = NoterApp {
        updates: UpdateStatusState::Open,
        update_action: UpdateActionState::Ready(report.clone()),
        ..NoterApp::default()
    };
    let clean_names = render_updates_dialog_names(&mut clean_app);
    assert!(
        clean_names
            .iter()
            .any(|name| name == "Install v0.1.0-beta.2.3...")
    );

    // Confirm state displays archive + Confirm install + Cancel.
    clean_app.update_action = UpdateActionState::ConfirmInstall(report);
    let confirm_names = render_updates_dialog_names(&mut clean_app);
    assert!(confirm_names.iter().any(|name| name == "Confirm install"));
    assert!(confirm_names.iter().any(|name| name == "Cancel"));

    // Package-manager deferral hides direct install and shows manager guidance.
    clean_app.update_action = UpdateActionState::Ready(sample_update_report(
        UpdateAvailability::UpdateAvailable,
        Some(crate::updater::PackageManager::Homebrew),
    ));
    let brew_names = render_updates_dialog_names(&mut clean_app);
    assert!(
        brew_names
            .iter()
            .any(|name| name.contains("brew upgrade noter"))
    );
    assert!(
        !brew_names
            .iter()
            .any(|name| name == "Install v0.1.0-beta.2.3...")
    );
}

#[test]
fn poll_update_action_transitions_checking_and_installing_channels() {
    let mut app = NoterApp::default();
    let (check_tx, check_rx) = std::sync::mpsc::channel();
    app.update_action = UpdateActionState::Checking(check_rx);
    check_tx
        .send(Ok(sample_update_report(
            UpdateAvailability::AlreadyCurrent,
            None,
        )))
        .expect("send check report");
    app.poll_update_action();
    assert!(matches!(app.update_action, UpdateActionState::Ready(_)));

    let (install_tx, install_rx) = std::sync::mpsc::channel();
    app.update_action = UpdateActionState::Installing(install_rx);
    install_tx
        .send(Err("checksum mismatch".to_owned()))
        .expect("send install failure");
    app.poll_update_action();
    assert!(matches!(
        app.update_action,
        UpdateActionState::Failed(ref msg) if msg == "checksum mismatch"
    ));

    let (install_tx, install_rx) = std::sync::mpsc::channel();
    app.update_action = UpdateActionState::Installing(install_rx);
    drop(install_tx);
    app.poll_update_action();
    assert!(matches!(
        app.update_action,
        UpdateActionState::Failed(ref msg) if msg.contains("Check the installed version")
    ));
}

#[test]
fn format_markdown_dialog_previews_diff_applies_and_undoes_in_one_step() {
    let mut app = NoterApp::default();
    let messy = "# Heading   \n\n\nBody without eol";
    app.text = messy.to_owned();
    app.document.replace_text(messy).expect("set messy text");
    app.open_format_markdown_preview();

    let FormatDialogState::Proposed(ref proposal) = app.markdown_quality_ui.format_dialog else {
        panic!("expected FormatDialogState::Proposed");
    };
    let tx = proposal.transaction().clone();

    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let _ = ctx.run_headless_ui(egui::RawInput::default(), |ui| {
        app.show_format_markdown_dialog(ui.ctx());
    });
    let output = ctx.run_headless_ui(egui::RawInput::default(), |ui| {
        app.show_format_markdown_dialog(ui.ctx());
    });
    let names = accesskit_names(&output);
    assert!(names.iter().any(|name| name == "Apply format"));
    assert!(names.iter().any(|name| name == "Cancel"));

    // Apply via canonical path and verify single-step Undo restores exact bytes.
    app.apply_quality_transaction(&tx);
    assert_eq!(
        app.document.rope().to_string(),
        format!(
            "# Heading\n\nBody without eol{}",
            noter::core::line_endings::LineEnding::Lf.as_str()
        )
    );
    app.execute_edit_command(EditCommand::Undo, &ctx);
    assert_eq!(app.document.rope().to_string(), messy);
}

#[test]
fn markdown_diagnostics_dialog_lists_findings_without_mutating_source() {
    let mut app = NoterApp::default();
    let source = "##Heading\n[empty]()\n";
    app.text = source.to_owned();
    app.document.replace_text(source).expect("set source");
    app.markdown_quality_ui.diagnostics_open = true;

    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let _ = ctx.run_headless_ui(egui::RawInput::default(), |ui| {
        app.show_markdown_diagnostics_dialog(ui.ctx());
    });
    let output = ctx.run_headless_ui(egui::RawInput::default(), |ui| {
        app.show_markdown_diagnostics_dialog(ui.ctx());
    });
    let names = accesskit_names(&output);
    assert!(names.iter().any(|name| name.contains("MD018")));
    assert!(names.iter().any(|name| name.contains("MD042")));
    assert!(names.iter().any(|name| name == "Insert space after `#`"));
    // Viewing diagnostics never mutates document bytes.
    assert_eq!(app.document.rope().to_string(), source);
}

#[test]
fn stale_async_markdown_diagnostics_worker_is_cancelled_and_discarded() {
    let mut app = NoterApp::default();
    let cancel = CancellationFlag::new();
    let (tx, rx) = std::sync::mpsc::channel();
    app.markdown_quality_ui.in_flight = Some(InFlightDiagnostics {
        document_serial: app.document_editor_serial,
        revision: app.document.revision(),
        rules: RuleSet::all(),
        cancel: cancel.clone(),
        receiver: rx,
    });

    // Editing the document advances the revision; polling must cancel and drop the stale worker.
    app.document.replace_text("# Newer\n").expect("advance rev");
    let stale_analysis = analyze_quality(
        app.document_editor_serial,
        Revision::INITIAL,
        "",
        MarkdownProfile::PortableGfm,
        RuleSet::all(),
        &CancellationFlag::new(),
    )
    .expect("stale analysis");
    tx.send(Ok(stale_analysis)).expect("send stale");

    app.poll_markdown_diagnostics_worker();
    assert!(cancel.is_cancelled());
    assert!(app.markdown_quality_ui.in_flight.is_none());
    assert!(app.markdown_quality_ui.diagnostics_cache.is_none());
}

#[test]
fn diagnostic_jump_selects_valid_utf8_range_and_ignores_invalid_bounds() {
    let mut app = NoterApp {
        text: "café ##Missing".to_owned(),
        selection: Selection::caret(0),
        pending_selection_restore: None,
        ..NoterApp::default()
    };

    // Valid range selects exact UTF-8 boundaries and schedules selection restore.
    app.jump_to_diagnostic_range(6..15);
    assert_eq!(app.selection, Selection::new(6, 15));
    assert_eq!(app.pending_selection_restore, Some(Selection::new(6, 15)));

    // Mid-UTF-8 (`é` is bytes 3..5), inverted, and out-of-bounds ranges leave selection untouched.
    app.jump_to_diagnostic_range(4..6);
    app.jump_to_diagnostic_range(std::ops::Range { start: 8, end: 6 });
    app.jump_to_diagnostic_range(0..999);
    assert_eq!(app.selection, Selection::new(6, 15));
}

#[test]
fn format_diff_preview_line_visualizes_trailing_whitespace_escapes_controls_and_truncates() {
    assert_eq!(format_diff_preview_line(""), "(blank line)");
    assert_eq!(format_diff_preview_line("   "), "\u{00B7}\u{00B7}\u{00B7}");
    assert_eq!(
        format_diff_preview_line("  kept\tmid  \t "),
        "  kept\\tmid\u{00B7}\u{00B7}\u{2192}\u{00B7}"
    );
    assert_eq!(
        format_diff_preview_line("safe\u{001b}[31m\u{202E} "),
        "safe\\u{1b}[31m\\u{202e}\u{00B7}"
    );

    let long_utf8 = "é".repeat(300);
    let truncated = format_diff_preview_line(&long_utf8);
    assert_eq!(truncated.chars().count(), MAX_FORMAT_DIFF_PREVIEW_CHARS);
    assert!(truncated.ends_with("..."));

    let mut app = NoterApp::default();
    let tricky = "# Heading\u{001b}   \n\n\nBody\n";
    app.text = tricky.to_owned();
    app.document.replace_text(tricky).expect("set tricky");
    app.open_format_markdown_preview();
    let FormatDialogState::Proposed(ref proposal) = app.markdown_quality_ui.format_dialog else {
        panic!("expected FormatDialogState::Proposed");
    };
    let proposal = proposal.clone();
    let ctx = egui::Context::default();
    theme::configure_styles(&ctx);
    let _ = ctx.run_headless_ui(ui_input(960.0, 600.0, 0.0), |ui| {
        show_format_diff_preview(ui, &proposal, egui::Color32::GREEN);
    });
    let output = ctx.run_headless_ui(ui_input(960.0, 600.0, 0.05), |ui| {
        show_format_diff_preview(ui, &proposal, egui::Color32::GREEN);
    });
    let lines: Vec<String> = rendered_text(&output).into_iter().map(|(t, _)| t).collect();
    assert!(
        lines
            .iter()
            .any(|line| line == "  - # Heading\\u{1b}\u{00B7}\u{00B7}\u{00B7}"),
        "missing sanitized trailing-space preview in {lines:?}"
    );
    assert!(
        lines.iter().any(|line| line == "  - (blank line)"),
        "missing explicit blank-line marker in {lines:?}"
    );
}

#[test]
fn status_bar_markdown_checks_offload_above_async_threshold_without_blocking() {
    let mut large_source = String::from("##Heading\n\n");
    let paragraph = "Steady Markdown prose line for async status checks.\n";
    while large_source.len() <= ASYNC_QUALITY_THRESHOLD_BYTES + 2048 {
        large_source.push_str(paragraph);
    }

    let mut app = NoterApp {
        view: DocumentView::Markdown,
        text: large_source.clone(),
        ..NoterApp::default()
    };
    app.document
        .replace_text(&large_source)
        .expect("load large markdown source");

    let ctx = egui::Context::default();
    theme::configure_styles(&ctx);
    let t0 = Instant::now();
    let debounced_label = app.markdown_status_check_label_at(&ctx, t0);
    assert_eq!(debounced_label, "Markdown checks: ...");
    assert!(app.markdown_quality_ui.in_flight.is_none());
    assert!(app.markdown_quality_ui.pending_status_refresh.is_some());

    let after_debounce = t0 + MARKDOWN_STATUS_IDLE_DELAY + Duration::from_millis(50);
    let initial_label = app.markdown_status_check_label_at(&ctx, after_debounce);
    assert_eq!(initial_label, "Markdown checks: ...");
    assert!(app.markdown_quality_ui.in_flight.is_some());
    assert!(app.markdown_quality_ui.pending_status_refresh.is_none());

    let mut final_label = initial_label;
    for _ in 0..1_000 {
        if app.markdown_quality_ui.in_flight.is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        final_label = app.markdown_status_check_label_at(&ctx, after_debounce);
    }
    assert!(app.markdown_quality_ui.in_flight.is_none());
    assert_eq!(final_label, "Markdown checks: 1");

    // Above MAX_QUALITY_SOURCE_BYTES reports the size limit directly without cloning or spawning.
    let huge = "a".repeat(MAX_QUALITY_SOURCE_BYTES + 16);
    app.document
        .replace_text(&huge)
        .expect("load oversized markdown source");
    app.text = huge;
    assert_eq!(
        app.markdown_status_check_label_at(&ctx, after_debounce),
        "Markdown checks: >1 MiB"
    );
    app.markdown_quality_ui.diagnostics_cache = None;
    app.refresh_markdown_diagnostics(&ctx);
    assert!(app.markdown_quality_ui.in_flight.is_none());
    assert!(matches!(
        app.markdown_quality_ui.diagnostics_cache,
        Some((_, _, _, Err(QualityError::SourceTooLarge { .. })))
    ));
    app.open_format_markdown_preview();
    assert!(matches!(
        &app.markdown_quality_ui.format_dialog,
        FormatDialogState::Failed(msg) if msg.contains("byte Markdown quality limit")
    ));
}
