// SPDX-License-Identifier: GPL-2.0-or-later

use super::{SettingsDialogTarget, SettingsUiState};
use crate::color_map::{
    CAPTURE_PROMPT_AMBER, CUSTOM_BINDING_BLUE, DUPLICATE_KEYMAP_WARNING, STATUS_ERROR, STATUS_OK,
};
use crate::config::{ConfigStore, EditableConfig};
use crate::keymap::{KeyMapConfig, Pc98KeyCategory, PC98_KEY_CATALOG};
use eframe::egui;
use std::path::Path;

const KEYMAP_DIALOG_EXTENSIONS: &[&str] = &["toml", "TOML"];

impl SettingsUiState {
    pub(super) fn draw_keyboard_tab(
        &mut self,
        ui: &mut egui::Ui,
        config_path: &Path,
        cfg: &mut EditableConfig,
        is_running: bool,
    ) {
        ui.heading("PC-9801 Keyboard Mapping (Key Swapping)");
        if is_running {
            ui.small("Keymap changes take effect immediately on Apply.");
        }
        ui.add_space(4.0);

        let base_map = cfg.resolve_base_keymap(config_path);
        let default_map = KeyMapConfig::default_pc98();
        let mut effective = cfg.effective_keymap(config_path);
        let mut effective_changed = false;

        ui.horizontal_wrapped(|ui| {
            ui.label("Keymap file:");
            match cfg
                .ui
                .keymap_file
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(entry) => {
                    let resolved = ConfigStore::resolve_entry_path(config_path, entry);
                    ui.monospace(entry);
                    if resolved.is_file() {
                        ui.colored_label(STATUS_OK, "[OK]");
                    } else {
                        ui.colored_label(STATUS_ERROR, "[Missing]")
                            .on_hover_text(format!("Not found: {}", resolved.display()));
                    }
                }
                None => {
                    ui.small("(Built-in Default)");
                }
            }
        });

        ui.horizontal_wrapped(|ui| {
            let dialog_busy = self.pending_dialog.is_open();
            if ui
                .add_enabled(!dialog_busy, egui::Button::new("Load Keymap..."))
                .clicked()
            {
                self.capturing_pc98_id = None;
                let mut dialog = rfd::AsyncFileDialog::new()
                    .set_title("Load Keymap TOML")
                    .add_filter("Keymap TOML", KEYMAP_DIALOG_EXTENSIONS)
                    .add_filter("All Files", &["*"]);
                let dir = ConfigStore::config_base_dir(config_path);
                if dir.is_dir() {
                    dialog = dialog.set_directory(dir);
                }
                self.pending_dialog
                    .start_pick(ui.ctx(), SettingsDialogTarget::LoadKeymap, dialog);
            }

            if ui
                .add_enabled(!dialog_busy, egui::Button::new("Save Keymap..."))
                .clicked()
            {
                self.capturing_pc98_id = None;
                let mut dialog = rfd::AsyncFileDialog::new()
                    .set_title("Save Keymap TOML")
                    .set_file_name("keymap.toml")
                    .add_filter("Keymap TOML", KEYMAP_DIALOG_EXTENSIONS)
                    .add_filter("All Files", &["*"]);
                let dir = ConfigStore::config_base_dir(config_path);
                if dir.is_dir() {
                    dialog = dialog.set_directory(dir);
                }
                self.pending_dialog
                    .start_save(ui.ctx(), SettingsDialogTarget::SaveKeymap, dialog);
            }

            if ui
                .add_enabled(
                    cfg.ui.keymap_file.is_some(),
                    egui::Button::new("Detach File"),
                )
                .on_hover_text(
                    "Stop referencing external keymap file (keeps current edits inline in config.toml).",
                )
                .clicked()
            {
                self.capturing_pc98_id = None;
                cfg.ui.keymap_file = None;
                cfg.ui.keymap = effective.diff_against(&default_map);
                self.keymap_status = Some((false, "Detached keymap file (stored inline)".into()));
            }

            if ui.button("Reset All to Default").clicked() {
                self.capturing_pc98_id = None;
                cfg.ui.keymap_file = None;
                cfg.ui.keymap.clear();
                effective = KeyMapConfig::default_pc98();
                self.keymap_status = Some((false, "Restored built-in default keymap".into()));
            }
        });

        if let Some((is_err, ref msg)) = self.keymap_status {
            let color = if is_err { STATUS_ERROR } else { STATUS_OK };
            ui.colored_label(color, msg);
        }

        let conflicts = effective.find_conflicts();
        if !conflicts.is_empty() {
            ui.add_space(4.0);
            let details = conflicts
                .iter()
                .map(|(hk, owners)| format!("{hk} -> [{}]", owners.join(", ")))
                .collect::<Vec<_>>()
                .join("; ");
            ui.colored_label(
                DUPLICATE_KEYMAP_WARNING,
                format!("Duplicate host key bindings detected: {details}"),
            );
        }

        if let Some(target_id) = self.capturing_pc98_id {
            let captured_key = ui.ctx().input(|i| {
                i.events.iter().find_map(|ev| match ev {
                    egui::Event::Key {
                        key,
                        physical_key,
                        pressed: true,
                        repeat: false,
                        ..
                    } => Some(physical_key.unwrap_or(*key)),
                    _ => None,
                })
            });
            if let Some(host_key) = captured_key {
                let msg = effective.assign_primary(target_id, host_key, self.swap_on_conflict);
                self.capturing_pc98_id = None;
                self.keymap_status = Some((false, msg));
                effective_changed = true;
            }
        }

        ui.add_space(6.0);
        ui.separator();

        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.keymap_category, None, "All");
            for cat in [
                Pc98KeyCategory::Main,
                Pc98KeyCategory::Function,
                Pc98KeyCategory::EditCursor,
                Pc98KeyCategory::Tenkey,
                Pc98KeyCategory::Modifier,
            ] {
                ui.selectable_value(&mut self.keymap_category, Some(cat), cat.label());
            }
        });

        ui.horizontal_wrapped(|ui| {
            ui.label("Search:");
            ui.add(
                egui::TextEdit::singleline(&mut self.keymap_filter)
                    .hint_text("e.g. HELP, XFER, Shift, F1")
                    .desired_width(180.0),
            );
            ui.checkbox(&mut self.swap_on_conflict, "Swap on conflict")
                .on_hover_text(
                    "When checked, assigning a host key already bound to another PC-98 key \
                     swaps the two bindings automatically.",
                );
        });
        ui.add_space(4.0);

        let filter_lc = self.keymap_filter.trim().to_ascii_lowercase();

        egui::Grid::new("keymap_editor_grid")
            .num_columns(4)
            .striped(true)
            .spacing([10.0, 4.0])
            .show(ui, |ui| {
                ui.strong("PC-98 Key");
                ui.strong("Scan");
                ui.strong("Host Key(s)");
                ui.strong("Actions");
                ui.end_row();

                for def in PC98_KEY_CATALOG {
                    if let Some(cat) = self.keymap_category {
                        if def.category != cat {
                            continue;
                        }
                    }

                    let bound = effective.host_keys_for(def.id);
                    let has_binding = !bound.is_empty();
                    let bound_text = if !has_binding {
                        "(Unassigned)".to_string()
                    } else {
                        bound.join(", ")
                    };

                    if !filter_lc.is_empty() {
                        let matches = def.label.to_ascii_lowercase().contains(&filter_lc)
                            || def.id.to_ascii_lowercase().contains(&filter_lc)
                            || bound_text.to_ascii_lowercase().contains(&filter_lc);
                        if !matches {
                            continue;
                        }
                    }

                    let is_custom = bound != default_map.host_keys_for(def.id);
                    let is_capturing = self.capturing_pc98_id == Some(def.id);

                    if is_custom {
                        ui.colored_label(CUSTOM_BINDING_BLUE, def.label);
                    } else {
                        ui.label(def.label);
                    }
                    ui.monospace(format!("0x{:02X}", def.scan_code));

                    if is_capturing {
                        ui.colored_label(CAPTURE_PROMPT_AMBER, "Press any host key...");
                    } else if has_binding {
                        ui.small(&bound_text);
                    } else {
                        ui.monospace(&bound_text);
                    }

                    ui.horizontal(|ui| {
                        if is_capturing {
                            if ui.small_button("Cancel").clicked() {
                                self.capturing_pc98_id = None;
                            }
                        } else if ui.small_button("Assign").clicked() {
                            self.capturing_pc98_id = Some(def.id);
                        }
                        if ui
                            .add_enabled(has_binding, egui::Button::new("Clear").small())
                            .clicked()
                        {
                            self.capturing_pc98_id = None;
                            effective.clear_binding(def.id);
                            self.keymap_status =
                                Some((false, format!("Cleared binding for '{}'", def.label)));
                            effective_changed = true;
                        }
                        if ui
                            .add_enabled(is_custom, egui::Button::new("Reset").small())
                            .clicked()
                        {
                            self.capturing_pc98_id = None;
                            effective.reset_key(def.id);
                            self.keymap_status =
                                Some((false, format!("Reset '{}' to default", def.label)));
                            effective_changed = true;
                        }
                    });
                    ui.end_row();
                }
            });

        if effective_changed {
            cfg.ui.keymap = effective.diff_against(&base_map);
        }
    }
}
