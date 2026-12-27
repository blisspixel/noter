use super::{
    BuiltInTheme, NoterApp, ThemeAppearance, ThemeChoice, ThemePalette, ThemeSlot, UserTheme, egui,
    theme, user_themes,
};

impl NoterApp {
    pub(super) fn active_theme_label(&self, resolved: egui::Theme) -> String {
        if self.theme_prefs.appearance == ThemeAppearance::System
            && self.theme_prefs.dark_slot == ThemeChoice::BuiltIn(BuiltInTheme::Dark)
            && self.theme_prefs.light_slot == ThemeChoice::BuiltIn(BuiltInTheme::Light)
        {
            return "System".to_owned();
        }
        match self.theme_prefs.active_choice(resolved) {
            ThemeChoice::BuiltIn(built_in) => built_in.label().to_owned(),
            ThemeChoice::Omarchy => "Follow Omarchy".to_owned(),
            ThemeChoice::User(slug) => self
                .find_user_theme(slug)
                .map_or_else(|| slug.clone(), |theme| theme.name.clone()),
        }
    }

    pub(super) fn active_theme_compact_label(&self, resolved: egui::Theme) -> String {
        if self.theme_prefs.appearance == ThemeAppearance::System
            && self.theme_prefs.dark_slot == ThemeChoice::BuiltIn(BuiltInTheme::Dark)
            && self.theme_prefs.light_slot == ThemeChoice::BuiltIn(BuiltInTheme::Light)
        {
            return "System".to_owned();
        }
        match self.theme_prefs.active_choice(resolved) {
            ThemeChoice::BuiltIn(built_in) => built_in.compact_label().to_owned(),
            ThemeChoice::Omarchy => "Omarchy".to_owned(),
            // The fixed-width toolbar cannot bound an arbitrary display name.
            // The menu, tooltip and accessible label keep the full name.
            ThemeChoice::User(_) => "Custom".to_owned(),
        }
    }

    fn find_user_theme(&self, slug: &str) -> Option<&UserTheme> {
        self.user_themes.iter().find(|theme| theme.slug == slug)
    }

    pub(super) fn uses_omarchy_session(&self) -> bool {
        self.theme_prefs.uses_omarchy()
            || (self.theme_prefs.appearance == ThemeAppearance::System
                && self.theme_prefs.dark_slot == ThemeChoice::BuiltIn(BuiltInTheme::Dark)
                && self.theme_prefs.light_slot == ThemeChoice::BuiltIn(BuiltInTheme::Light))
    }

    pub(super) const fn active_choice_for_render(&self, resolved: egui::Theme) -> &ThemeChoice {
        if let Some((_, choice)) = &self.theme_menu.preview {
            return choice;
        }
        self.theme_prefs.active_choice(resolved)
    }

    pub(super) fn active_palette(&self, resolved: egui::Theme) -> ThemePalette {
        let slot = self
            .theme_menu
            .preview
            .as_ref()
            .map_or_else(|| self.theme_prefs.active_slot(resolved), |(slot, _)| *slot);
        let choice = self.active_choice_for_render(resolved);
        self.palette_for_choice(slot, choice)
    }

    fn palette_for_choice(&self, slot: ThemeSlot, choice: &ThemeChoice) -> ThemePalette {
        match choice {
            ThemeChoice::BuiltIn(built_in) => built_in.palette(),
            ThemeChoice::Omarchy => slot.fallback_built_in().palette(),
            ThemeChoice::User(slug) => self
                .find_user_theme(slug)
                .map_or_else(|| slot.fallback_built_in().palette(), |theme| theme.palette),
        }
    }

    pub(super) fn refresh_user_themes(&mut self, ctx: &egui::Context) {
        let Some(dir) = self.themes_dir.clone() else {
            return;
        };
        let scan = user_themes::scan_user_themes(&dir);
        self.user_themes = scan.themes;
        self.theme_errors = scan.errors;
        self.apply_active_themes(ctx);
    }

    pub(super) fn show_theme_choices(&mut self, ui: &mut egui::Ui) {
        self.theme_menu.open_this_frame = true;
        if !self.theme_menu.was_open {
            self.refresh_user_themes(ui.ctx());
            self.theme_menu.slot = Some(self.theme_prefs.active_slot(ui.ctx().theme()));
        }

        ui.horizontal(|ui| {
            for appearance in ThemeAppearance::ALL {
                if ui
                    .selectable_label(
                        self.theme_prefs.appearance == appearance,
                        appearance.label(),
                    )
                    .clicked()
                {
                    self.select_appearance(appearance, ui.ctx());
                    ui.close();
                }
            }
        });

        let target_slot = if self.theme_prefs.appearance == ThemeAppearance::System {
            let current_slot = self.theme_menu.selected_slot(ThemeSlot::Dark);
            ui.horizontal(|ui| {
                ui.weak("Slot");
                for slot in [ThemeSlot::Dark, ThemeSlot::Light] {
                    let label = format!("{} slot", slot.label());
                    if ui.selectable_label(current_slot == slot, label).clicked() {
                        self.theme_menu.slot = Some(slot);
                    }
                }
            });
            self.theme_menu.selected_slot(ThemeSlot::Dark)
        } else {
            self.theme_prefs.active_slot(ui.ctx().theme())
        };

        ui.separator();

        for built_in in BuiltInTheme::ALL {
            let choice = ThemeChoice::BuiltIn(built_in);
            let is_selected = self.is_choice_selected(target_slot, &choice);
            let card_slot = if self.theme_prefs.appearance == ThemeAppearance::System {
                target_slot
            } else {
                built_in.default_slot()
            };
            if self.show_theme_preview_card(
                ui,
                built_in.label(),
                built_in.palette(),
                is_selected,
                card_slot,
                choice.clone(),
            ) {
                self.commit_theme_choice(card_slot, choice, ui.ctx());
                ui.close();
            }
        }

        if cfg!(target_os = "linux") {
            let choice = ThemeChoice::Omarchy;
            let is_selected = self.theme_prefs.slot(target_slot) == &choice;
            if self.show_theme_preview_card(
                ui,
                "Follow Omarchy",
                target_slot.fallback_built_in().palette(),
                is_selected,
                target_slot,
                choice.clone(),
            ) {
                self.commit_theme_choice(target_slot, choice, ui.ctx());
                ui.close();
            }
        }

        self.show_theme_user_cards_and_footer(ui, target_slot);
    }

    fn show_theme_user_cards_and_footer(&mut self, ui: &mut egui::Ui, target_slot: ThemeSlot) {
        let user_entries: Vec<(String, String, ThemeSlot, ThemePalette)> = self
            .user_themes
            .iter()
            .map(|theme| {
                (
                    theme.slug.clone(),
                    theme.name.clone(),
                    theme.slot,
                    theme.palette,
                )
            })
            .collect();
        if !user_entries.is_empty() {
            ui.separator();
            for (slug, name, preferred_slot, palette) in user_entries {
                let choice = ThemeChoice::User(slug);
                let is_selected = self.is_choice_selected(target_slot, &choice);
                let card_slot = if self.theme_prefs.appearance == ThemeAppearance::System {
                    target_slot
                } else {
                    preferred_slot
                };
                if self.show_theme_preview_card(
                    ui,
                    &name,
                    palette,
                    is_selected,
                    card_slot,
                    choice.clone(),
                ) {
                    self.commit_theme_choice(card_slot, choice, ui.ctx());
                    ui.close();
                }
            }
        }

        if let Some(first_error) = self.theme_errors.first() {
            ui.separator();
            let suffix = if self.theme_errors.len() > 1 {
                format!(" (+{} more)", self.theme_errors.len() - 1)
            } else {
                String::new()
            };
            ui.label(
                egui::RichText::new(format!("Skipped: {first_error}{suffix}"))
                    .small()
                    .color(ui.visuals().warn_fg_color),
            );
        }

        ui.separator();
        if ui.button("Open themes folder").clicked() {
            if let Some(dir) = &self.themes_dir {
                if let Err(error) = user_themes::open_themes_folder(dir) {
                    self.theme_notice = Some(error);
                }
            } else {
                self.theme_notice = Some("Could not locate the user themes folder.".to_owned());
            }
            ui.close();
        }
    }

    fn is_choice_selected(&self, target_slot: ThemeSlot, choice: &ThemeChoice) -> bool {
        if self.theme_prefs.appearance == ThemeAppearance::System {
            self.theme_prefs.slot(target_slot) == choice
        } else {
            self.theme_prefs.slot(target_slot) == choice
                && match choice {
                    ThemeChoice::BuiltIn(built_in) => built_in.default_slot() == target_slot,
                    ThemeChoice::Omarchy | ThemeChoice::User(_) => true,
                }
        }
    }

    fn show_theme_preview_card(
        &mut self,
        ui: &mut egui::Ui,
        label: &str,
        palette: ThemePalette,
        selected: bool,
        preview_slot: ThemeSlot,
        choice: ThemeChoice,
    ) -> bool {
        let mut clicked = false;
        let row = ui
            .horizontal(|ui| {
                let swatch_size = egui::vec2(54.0, 20.0);
                let (rect, swatch_response) =
                    ui.allocate_exact_size(swatch_size, egui::Sense::click());
                let painter = ui.painter();
                painter.rect_filled(rect, 3.0, palette.surface);
                painter.rect_stroke(
                    rect,
                    3.0,
                    egui::Stroke::new(1.0, palette.outline),
                    egui::StrokeKind::Inside,
                );
                painter.text(
                    egui::pos2(rect.left() + 6.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    "Aa",
                    egui::FontId::proportional(11.0),
                    palette.text,
                );
                for (index, dot_color) in [
                    palette.accent,
                    palette.success,
                    palette.warning,
                    palette.error,
                ]
                .into_iter()
                .enumerate()
                {
                    let cx = (index as f32).mul_add(7.0, rect.left() + 27.0);
                    painter.circle_filled(egui::pos2(cx, rect.center().y), 2.5, dot_color);
                }

                let button = ui.selectable_label(selected, label);
                if swatch_response.clicked() || button.clicked() {
                    clicked = true;
                }
                if swatch_response.hovered() || button.hovered() || button.has_focus() {
                    self.theme_menu.hovered_this_frame = Some((preview_slot, choice));
                }
            })
            .response;
        let _ = row;
        clicked
    }

    fn select_appearance(&mut self, appearance: ThemeAppearance, context: &egui::Context) {
        self.theme_prefs.appearance = appearance;
        self.theme_menu.preview = None;
        self.theme_menu.hovered_this_frame = None;
        self.theme_menu.open_this_frame = false;
        if cfg!(target_os = "linux")
            && self.uses_omarchy_session()
            && !self.desktop_session.hold_session
        {
            self.desktop_session.palette_stamp = None;
            self.refresh_session_palette(context, true);
            return;
        }
        self.desktop_session.palette_applied = false;
        self.apply_active_themes(context);
    }

    fn commit_theme_choice(
        &mut self,
        slot: ThemeSlot,
        choice: ThemeChoice,
        context: &egui::Context,
    ) {
        if self.theme_prefs.appearance != ThemeAppearance::System {
            self.theme_prefs.appearance = match slot {
                ThemeSlot::Dark => ThemeAppearance::Dark,
                ThemeSlot::Light => ThemeAppearance::Light,
            };
        }
        *self.theme_prefs.slot_mut(slot) = choice;
        self.theme_menu.preview = None;
        self.theme_menu.hovered_this_frame = None;
        self.theme_menu.open_this_frame = false;
        if cfg!(target_os = "linux")
            && self.uses_omarchy_session()
            && !self.desktop_session.hold_session
        {
            self.desktop_session.palette_stamp = None;
            self.refresh_session_palette(context, true);
            return;
        }
        self.desktop_session.palette_applied = false;
        self.apply_active_themes(context);
    }

    pub(super) fn finish_theme_menu_frame(&mut self, ctx: &egui::Context) {
        self.theme_menu.was_open = self.theme_menu.open_this_frame;
        if !self.theme_menu.open_this_frame {
            if self.theme_menu.preview.take().is_some() {
                self.apply_active_themes(ctx);
            }
        } else if self.theme_menu.preview != self.theme_menu.hovered_this_frame {
            self.theme_menu.preview = self.theme_menu.hovered_this_frame.clone();
            self.apply_active_themes(ctx);
        }
        self.sync_active_ui_font(ctx);
    }

    pub(super) fn apply_active_themes(&mut self, context: &egui::Context) {
        let mut missing_notice = None;
        for slot in [ThemeSlot::Dark, ThemeSlot::Light] {
            let choice = match &self.theme_menu.preview {
                Some((preview_slot, preview_choice)) if *preview_slot == slot => {
                    preview_choice.clone()
                }
                _ => self.theme_prefs.slot(slot).clone(),
            };
            self.apply_choice_to_slot(context, slot, &choice, &mut missing_notice);
        }
        if self.theme_menu.preview.is_none() {
            if let Some(notice) = missing_notice {
                self.theme_notice = Some(notice);
            }
            let preference = match self.theme_prefs.appearance {
                ThemeAppearance::System => egui::ThemePreference::System,
                ThemeAppearance::Dark => egui::ThemePreference::Dark,
                ThemeAppearance::Light => egui::ThemePreference::Light,
            };
            context.set_theme(preference);
        } else if let Some((preview_slot, _)) = &self.theme_menu.preview {
            context.set_theme(match preview_slot {
                ThemeSlot::Dark => egui::ThemePreference::Dark,
                ThemeSlot::Light => egui::ThemePreference::Light,
            });
        }
        self.sync_active_ui_font(context);
    }

    fn apply_choice_to_slot(
        &self,
        context: &egui::Context,
        slot: ThemeSlot,
        choice: &ThemeChoice,
        missing_notice: &mut Option<String>,
    ) {
        match choice {
            ThemeChoice::BuiltIn(built_in) => {
                theme::apply_built_in_to_slot(context, slot, *built_in);
            }
            ThemeChoice::Omarchy => {
                if let Some(colors) = &self.omarchy_colors {
                    theme::apply_session_palette_to_slot(context, slot, colors);
                } else {
                    theme::apply_built_in_to_slot(context, slot, slot.fallback_built_in());
                }
            }
            ThemeChoice::User(slug) => {
                if let Some(user_theme) = self.find_user_theme(slug) {
                    theme::apply_palette_to_slot(context, slot, user_theme.palette, false);
                } else {
                    theme::apply_built_in_to_slot(context, slot, slot.fallback_built_in());
                    if missing_notice.is_none() {
                        *missing_notice = Some(format!(
                            "Theme `{slug}` is unavailable; using {} default.",
                            slot.fallback_built_in().label()
                        ));
                    }
                }
            }
        }
    }

    fn sync_active_ui_font(&mut self, ctx: &egui::Context) {
        let crt = self.active_choice_for_render(ctx.theme()).uses_crt_chrome();
        if self.applied_crt_font != Some(crt) {
            theme::apply_ui_font_family(ctx, crt);
            self.applied_crt_font = Some(crt);
        }
    }

    pub(super) fn show_theme_notice(&mut self, ui: &mut egui::Ui) {
        let Some(notice) = self.theme_notice.clone() else {
            return;
        };
        let mut dismiss = false;
        egui::Frame::NONE
            .fill(ui.visuals().faint_bg_color)
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(notice);
                    if ui.button("Dismiss").clicked() {
                        dismiss = true;
                    }
                });
            });
        if dismiss {
            self.theme_notice = None;
        }
    }
}
