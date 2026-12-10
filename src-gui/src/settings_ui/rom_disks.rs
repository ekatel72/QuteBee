// SPDX-License-Identifier: GPL-2.0-or-later

use super::{SettingsDialogTarget, SettingsUiState, FDD_DIALOG_EXTENSIONS, HDD_DIALOG_EXTENSIONS};
use crate::color_map::{RESTART_REQUIRED_WARNING, STATUS_ERROR, STATUS_OK};
use crate::config::{ConfigStore, EditableConfig};
use eframe::egui;
use qutebee_core::emu_api::HddImage;
use std::path::Path;

const ROM_DIALOG_EXTENSIONS: &[&str] = &["rom", "ROM", "bin", "BIN"];

impl SettingsUiState {
    pub(super) fn draw_rom_disks_tab(
        &mut self,
        ui: &mut egui::Ui,
        config_path: &Path,
        cfg: &mut EditableConfig,
        is_running: bool,
    ) {
        ui.add_space(12.0);
        ui.separator();
        ui.horizontal(|ui| {
            ui.heading("Floppy Disk Images (FDD)");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Create Blank Disk Image (*.img)...").clicked() {
                    self.create_disk_requested = true;
                }
            });
        });
        ui.small(
            "Supported formats: FDI, D88/D98, NFD (R0/R1), FDD (VFD), FIX, FIM, DCU/DCP, DIP, \
             HDM, FLP, BIN, IMG, TFD, DSK, 2HD (raw), HD5, HDB.",
        );
        if is_running {
            ui.small("FDD image and write-protect changes applied here take effect immediately.");
        }
        ui.add_space(4.0);

        self.draw_fdd_row(
            ui,
            config_path,
            "FDD1 (A:)",
            &mut cfg.machine.pc98.fd0,
            &mut cfg.machine.pc98.fd0_write_protect,
            SettingsDialogTarget::Fd0,
            "Select FDD1 (A:) Image",
        );
        self.draw_fdd_row(
            ui,
            config_path,
            "FDD2 (B:)",
            &mut cfg.machine.pc98.fd1,
            &mut cfg.machine.pc98.fd1_write_protect,
            SettingsDialogTarget::Fd1,
            "Select FDD2 (B:) Image",
        );

        ui.add_space(12.0);
        ui.separator();
        ui.heading("Hard Disk Images (SASI <=40MB / IDE >40MB..=2GB)");
        ui.small(
            "Supported formats: HDI, NHD, THD, VHD/HDD, IMG (SASI 256B/sec or IDE 256B/512B/sec up to 2GB).",
        );
        if is_running {
            ui.colored_label(
                RESTART_REQUIRED_WARNING,
                "Changing HDD images requires restarting the emulator (use 'Apply & Restart').",
            );
        }
        ui.add_space(4.0);

        self.draw_hdd_row(
            ui,
            config_path,
            0,
            "HDD1 (SASI #0)",
            &mut cfg.machine.pc98.hd0,
            SettingsDialogTarget::Hd0,
            "Select HDD1 (SASI #0) Image",
        );
        self.draw_hdd_row(
            ui,
            config_path,
            1,
            "HDD2 (SASI #1)",
            &mut cfg.machine.pc98.hd1,
            SettingsDialogTarget::Hd1,
            "Select HDD2 (SASI #1) Image",
        );

        ui.heading("PC-9801 ROM Images");
        if is_running {
            ui.colored_label(
                RESTART_REQUIRED_WARNING,
                "Changing ROM paths requires restarting the emulator (use 'Apply & Restart').",
            );
        }
        ui.add_space(4.0);

        self.draw_path_row(
            ui,
            config_path,
            "BIOS ROM (96KB, required)",
            &mut cfg.machine.pc98.bios_rom,
            SettingsDialogTarget::BiosRom,
            "Select PC-98 BIOS ROM (96KB)",
            "ROM Files",
            ROM_DIALOG_EXTENSIONS,
            true,
        );
        self.draw_path_row(
            ui,
            config_path,
            "ITF ROM (32KB, required)",
            &mut cfg.machine.pc98.itf_rom,
            SettingsDialogTarget::ItfRom,
            "Select PC-98 ITF ROM (32KB)",
            "ROM Files",
            ROM_DIALOG_EXTENSIONS,
            true,
        );
        self.draw_path_row(
            ui,
            config_path,
            "Font ROM (optional)",
            &mut cfg.machine.pc98.font_rom,
            SettingsDialogTarget::FontRom,
            "Select PC-98 Font ROM",
            "ROM Files",
            ROM_DIALOG_EXTENSIONS,
            false,
        );
        self.draw_path_row(
            ui,
            config_path,
            "Sound ROM (16KB, optional)",
            &mut cfg.machine.pc98.sound_rom,
            SettingsDialogTarget::SoundRom,
            "Select PC-9801-86 Sound ROM (16KB)",
            "ROM Files",
            ROM_DIALOG_EXTENSIONS,
            false,
        );
        self.draw_path_row(
            ui,
            config_path,
            "SASI BIOS ROM (4KB, optional — built-in stub used when omitted)",
            &mut cfg.machine.pc98.sasi_rom,
            SettingsDialogTarget::SasiRom,
            "Select PC-98 SASI Extension BIOS ROM (4KB)",
            "ROM Files",
            ROM_DIALOG_EXTENSIONS,
            false,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_fdd_row(
        &mut self,
        ui: &mut egui::Ui,
        config_path: &Path,
        label: &str,
        slot: &mut Option<String>,
        write_protect: &mut bool,
        target: SettingsDialogTarget,
        dialog_title: &str,
    ) {
        self.draw_path_row(
            ui,
            config_path,
            label,
            slot,
            target,
            dialog_title,
            "PC-98 Floppy Images",
            FDD_DIALOG_EXTENSIONS,
            false,
        );
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            ui.checkbox(write_protect, "Write Protect (read-only)")
                .on_hover_text(
                    "Prevents the guest OS/software from writing to this floppy image. \
                     Host read-only files and D88 header flags are also respected.",
                );
        });
        ui.add_space(4.0);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_hdd_row(
        &mut self,
        ui: &mut egui::Ui,
        config_path: &Path,
        unit: usize,
        label: &str,
        slot: &mut Option<String>,
        target: SettingsDialogTarget,
        dialog_title: &str,
    ) {
        self.draw_path_row(
            ui,
            config_path,
            label,
            slot,
            target,
            dialog_title,
            "PC-98 SASI HDD Images",
            HDD_DIALOG_EXTENSIONS,
            false,
        );
        if let Some(entry) = slot.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let resolved = ConfigStore::resolve_entry_path(config_path, entry);
            if resolved.is_file() {
                let needs_probe = self.hdd_probe_cache[unit]
                    .as_ref()
                    .is_none_or(|(cached_path, _)| cached_path != &resolved);
                if needs_probe {
                    let res = HddImage::probe(&resolved).map_err(|e| format!("{e}"));
                    self.hdd_probe_cache[unit] = Some((resolved.clone(), res));
                }
                if let Some((_, ref probe_res)) = self.hdd_probe_cache[unit] {
                    ui.horizontal(|ui| {
                        ui.add_space(16.0);
                        match probe_res {
                            Ok(geom) => {
                                ui.colored_label(
                                    STATUS_OK,
                                    format!(
                                        "{} OK: {} {} ({}C x {}H x {}S x {}B)",
                                        geom.interface.label(),
                                        geom.format.label(),
                                        geom.capacity_label(),
                                        geom.cylinders,
                                        geom.surfaces,
                                        geom.sectors,
                                        geom.sector_size
                                    ),
                                );
                            }
                            Err(err) => {
                                ui.colored_label(STATUS_ERROR, format!("HDD incompatible: {err}"));
                            }
                        }
                    });
                }
            } else {
                self.hdd_probe_cache[unit] = None;
            }
        } else {
            self.hdd_probe_cache[unit] = None;
        }
        ui.add_space(4.0);
    }
}
