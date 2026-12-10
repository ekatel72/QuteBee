// SPDX-License-Identifier: GPL-2.0-or-later

use super::{SettingsDialogTarget, SettingsUiState};
use crate::color_map::{INACTIVE_HINT_GRAY, RESTART_REQUIRED_WARNING, STATUS_ERROR, STATUS_OK};
use crate::config::{ConfigStore, EditableConfig};
use eframe::egui;
use qutebee_core::emu_api::{probe_sf2_file, AudioVolumeConfig};
use qutebee_core::types::{
    normalize_mpu98ii_irq, normalize_mpu98ii_port, PC98_MPU98II_DEFAULT_IRQ,
    PC98_MPU98II_DEFAULT_PORT, PC98_MPU98II_IRQS, PC98_MPU98II_PORTS,
};
use std::path::Path;

const SOUND86_IRQS: &[u8] = &[3, 10, 12, 13];
const SF2_DIALOG_EXTENSIONS: &[&str] = &["sf2", "SF2"];

impl SettingsUiState {
    pub(super) fn draw_sound_tab(
        &mut self,
        ui: &mut egui::Ui,
        config_path: &Path,
        cfg: &mut EditableConfig,
        is_running: bool,
    ) {
        ui.horizontal(|ui| {
            ui.heading("Volume Balance");
            if ui.button("Reset (100%)").clicked() {
                cfg.machine.pc98.volume = AudioVolumeConfig::default();
            }
        });
        if is_running {
            ui.small("Volume sliders take effect immediately on Apply.");
        }
        ui.add_space(4.0);

        egui::Grid::new("volume_balance_grid")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                Self::draw_volume_row(ui, "Master:", &mut cfg.machine.pc98.volume.master);
                Self::draw_volume_row(
                    ui,
                    "FM / SSG / Rhythm (OPNA):",
                    &mut cfg.machine.pc98.volume.opna,
                );
                Self::draw_volume_row(ui, "86PCM (FIFO PCM):", &mut cfg.machine.pc98.volume.pcm86);
                Self::draw_volume_row(ui, "MIDI (SF2 Synth):", &mut cfg.machine.pc98.volume.midi);
                Self::draw_volume_row(ui, "PC-98 BEEP:", &mut cfg.machine.pc98.volume.beep);
            });

        ui.add_space(12.0);
        ui.separator();
        ui.heading("PC-9801-86 Sound Board (YM2608 OPNA + 86PCM)");
        if is_running {
            ui.colored_label(
                RESTART_REQUIRED_WARNING,
                "Changing Sound86 enable/IRQ/ADPCM requires restarting the emulator ('Apply & Restart').",
            );
        }
        ui.add_space(4.0);

        ui.checkbox(
            &mut cfg.machine.pc98.enable_sound86,
            "Enable PC-9801-86 Sound Board",
        );

        ui.add_enabled_ui(cfg.machine.pc98.enable_sound86, |ui| {
            ui.horizontal(|ui| {
                ui.label("Sound86 IRQ:");
                let current_irq = cfg.machine.pc98.sound86_irq;
                egui::ComboBox::from_id_salt("sound86_irq_combo")
                    .selected_text(format!(
                        "IRQ {current_irq}{}",
                        if current_irq == 12 { " (Default)" } else { "" }
                    ))
                    .show_ui(ui, |ui| {
                        for &irq in SOUND86_IRQS {
                            let label = if irq == 12 {
                                "IRQ 12 (Default)".to_string()
                            } else {
                                format!("IRQ {irq}")
                            };
                            ui.selectable_value(&mut cfg.machine.pc98.sound86_irq, irq, label);
                        }
                    });
            });

            ui.checkbox(
                &mut cfg.machine.pc98.sound86_adpcm,
                "Enable OPNA ADPCM (256KB RAM)",
            );
        });

        ui.add_space(12.0);
        ui.separator();
        ui.heading("Roland MPU-PC98II MIDI & SoundFont 2 (GM / GS / XG)");
        if is_running {
            ui.colored_label(
                RESTART_REQUIRED_WARNING,
                "Changing MPU-PC98II enable/port/IRQ requires restarting ('Apply & Restart'). \
                 Changing the SoundFont (.sf2) file applies live without restart.",
            );
        }
        ui.add_space(4.0);

        ui.checkbox(
            &mut cfg.machine.pc98.enable_mpu98ii,
            "Enable MPU-PC98II MIDI Board (C-Bus Slot 3)",
        );

        cfg.machine.pc98.mpu98ii_port = normalize_mpu98ii_port(cfg.machine.pc98.mpu98ii_port);
        cfg.machine.pc98.mpu98ii_irq = normalize_mpu98ii_irq(cfg.machine.pc98.mpu98ii_irq);

        ui.add_enabled_ui(cfg.machine.pc98.enable_mpu98ii, |ui| {
            ui.horizontal(|ui| {
                ui.label("Base I/O Port:");
                let cur_port = cfg.machine.pc98.mpu98ii_port;
                egui::ComboBox::from_id_salt("mpu98ii_port_combo")
                    .selected_text(format!(
                        "0x{cur_port:04X} / 0x{:04X}{}",
                        cur_port.wrapping_add(2),
                        if cur_port == PC98_MPU98II_DEFAULT_PORT {
                            " (Default)"
                        } else {
                            ""
                        }
                    ))
                    .show_ui(ui, |ui| {
                        for &port in PC98_MPU98II_PORTS {
                            let label = if port == PC98_MPU98II_DEFAULT_PORT {
                                format!("0x{port:04X} / 0x{:04X} (Default)", port.wrapping_add(2))
                            } else {
                                format!("0x{port:04X} / 0x{:04X}", port.wrapping_add(2))
                            };
                            ui.selectable_value(&mut cfg.machine.pc98.mpu98ii_port, port, label);
                        }
                    });

                ui.add_space(12.0);
                ui.label("MPU IRQ:");
                let cur_irq = cfg.machine.pc98.mpu98ii_irq;
                egui::ComboBox::from_id_salt("mpu98ii_irq_combo")
                    .selected_text(format!(
                        "IRQ {cur_irq}{}",
                        if cur_irq == PC98_MPU98II_DEFAULT_IRQ {
                            " (Default)"
                        } else {
                            ""
                        }
                    ))
                    .show_ui(ui, |ui| {
                        for &irq in PC98_MPU98II_IRQS {
                            let label = if irq == PC98_MPU98II_DEFAULT_IRQ {
                                format!("IRQ {irq} (Default)")
                            } else {
                                format!("IRQ {irq}")
                            };
                            ui.selectable_value(&mut cfg.machine.pc98.mpu98ii_irq, irq, label);
                        }
                    });
            });

            ui.add_space(4.0);
            self.draw_sf2_row(ui, config_path, &mut cfg.machine.pc98.midi_sf2);
            if cfg.machine.pc98.midi_sf2.is_none() {
                ui.colored_label(
                    INACTIVE_HINT_GRAY,
                    "No SoundFont (.sf2) selected: MPU-PC98II I/O will respond, but MIDI audio will be silent.",
                );
            }
        });
    }

    fn draw_sf2_row(&mut self, ui: &mut egui::Ui, config_path: &Path, slot: &mut Option<String>) {
        ui.horizontal(|ui| {
            ui.label("SoundFont 2 (.sf2):");
            match slot.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(entry) => {
                    let resolved = ConfigStore::resolve_entry_path(config_path, entry);
                    if resolved.is_file() {
                        ui.colored_label(STATUS_OK, "[OK]");
                    } else {
                        ui.colored_label(STATUS_ERROR, "[Missing]")
                            .on_hover_text(format!("Not found: {}", resolved.display()));
                    }
                }
                None => {
                    ui.small("(None)");
                }
            }
        });

        ui.horizontal(|ui| {
            let mut text = slot.clone().unwrap_or_default();
            let resp = ui.add(
                egui::TextEdit::singleline(&mut text)
                    .desired_width((ui.available_width() - 130.0).max(160.0)),
            );
            if resp.changed() {
                let trimmed = text.trim();
                *slot = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                };
                self.sf2_probe_cache = None;
            }

            if ui
                .add_enabled(
                    !self.pending_dialog.is_open(),
                    egui::Button::new("Browse..."),
                )
                .clicked()
            {
                let mut dialog = rfd::AsyncFileDialog::new()
                    .set_title("Select SoundFont 2 (.sf2) File")
                    .add_filter("SoundFont 2 Files", SF2_DIALOG_EXTENSIONS)
                    .add_filter("All Files", &["*"]);
                let default_sf2_dir =
                    ConfigStore::config_base_dir(config_path).join("bin98/sound_font2");
                let initial_dir = slot
                    .as_deref()
                    .map(|s| ConfigStore::resolve_entry_path(config_path, s))
                    .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                    .filter(|d| d.is_dir())
                    .or_else(|| default_sf2_dir.is_dir().then_some(default_sf2_dir))
                    .unwrap_or_else(|| ConfigStore::config_base_dir(config_path));
                if initial_dir.is_dir() {
                    dialog = dialog.set_directory(initial_dir);
                }
                self.pending_dialog
                    .start_pick(ui.ctx(), SettingsDialogTarget::MidiSf2, dialog);
            }

            if ui
                .add_enabled(slot.is_some(), egui::Button::new("Clear"))
                .clicked()
            {
                *slot = None;
                self.sf2_probe_cache = None;
            }
        });

        // Header-only probe (<1 ms even on 400MB SF2 files)
        if let Some(entry) = slot.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let resolved = ConfigStore::resolve_entry_path(config_path, entry);
            if resolved.is_file() {
                let needs_probe = self
                    .sf2_probe_cache
                    .as_ref()
                    .is_none_or(|(cached_path, _)| cached_path != &resolved);
                if needs_probe {
                    let res = probe_sf2_file(&resolved);
                    self.sf2_probe_cache = Some((resolved.clone(), res));
                }
                if let Some((_, ref probe_res)) = self.sf2_probe_cache {
                    ui.horizontal(|ui| {
                        ui.add_space(16.0);
                        match probe_res {
                            Ok(meta) => {
                                let sm24_note = if meta.has_sm24 {
                                    " [24-bit -> 16-bit stream]"
                                } else {
                                    ""
                                };
                                ui.colored_label(
                                    STATUS_OK,
                                    format!(
                                        "SF2 v{}.{} OK: \"{}\" ({}, {} presets, {} banks){}",
                                        meta.version_major,
                                        meta.version_minor,
                                        meta.name,
                                        meta.size_label(),
                                        meta.preset_count,
                                        meta.bank_count,
                                        sm24_note
                                    ),
                                );
                            }
                            Err(err) => {
                                ui.colored_label(STATUS_ERROR, format!("SF2 invalid: {err}"));
                            }
                        }
                    });
                }
            } else {
                self.sf2_probe_cache = None;
            }
        } else {
            self.sf2_probe_cache = None;
        }
        ui.add_space(4.0);
    }

    fn draw_volume_row(ui: &mut egui::Ui, label: &str, value: &mut f32) {
        ui.label(label);
        let mut pct = (*value * 100.0).round().clamp(0.0, 100.0);
        if ui
            .add(
                egui::Slider::new(&mut pct, 0.0..=100.0)
                    .step_by(1.0)
                    .fixed_decimals(0)
                    .suffix("%"),
            )
            .changed()
        {
            *value = pct / 100.0;
        }
        ui.end_row();
    }
}
