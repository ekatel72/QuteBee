// SPDX-License-Identifier: GPL-2.0-or-later

use crate::config::{ConfigStore, EditableConfig};
use eframe::egui::{self, Color32};
use qutebee_core::emu_api::{AudioVolumeConfig, PC98_DEFAULT_DIPSW, PC98_DEFAULT_MEMSW};
use qutebee_core::types::{PC98_CLOCK_MAX_MHZ, PC98_CLOCK_MIN_MHZ};
use std::path::Path;

pub const FDD_DIALOG_EXTENSIONS: &[&str] = &[
    "fdi", "FDI", "d88", "D88", "hdm", "HDM", "img", "IMG", "bin", "BIN", "flp", "FLP",
];
const ROM_DIALOG_EXTENSIONS: &[&str] = &["rom", "ROM", "bin", "BIN"];
pub const CLOCK_PRESETS_MHZ: &[f64] = &[5.0, 8.0, 10.0, 16.0, 20.0, 40.0, 100.0];
const SOUND86_IRQS: &[u8] = &[3, 10, 12, 13];

const DIPSW1_BITS: [&str; 8] = [
    "bit0: Scan freq (0=24kHz Hi-Res / 1=15kHz)",
    "bit1: BASIC / GDC mode (SW1-2)",
    "bit2: System / Printer ID bit4 (SW1-3)",
    "bit3: FDD 1MB/2HD mode (SW1-4)",
    "bit4: Bus mouse I/F (SW1-5)",
    "bit5: Bus mouse / Display (SW1-6)",
    "bit6: Display / 24kHz flag (SW1-7)",
    "bit7: GDC / Printer ID bit3 (SW1-8)",
];

const DIPSW2_BITS: [&str; 8] = [
    "bit0: Mode (1=Normal / 0=Terminal)",
    "bit1: Text columns (1=80 / 0=40)",
    "bit2: Text lines (0=25 / 1=20)",
    "bit3: Memory SW init (0=Preserve / 1=Reset)",
    "bit4: Extended BIOS / System mode (SW2-5)",
    "bit5: Fixed disk (SASI) boot enable (SW2-6)",
    "bit6: FDD mode (1=Fixed 2HD / 0=Auto)",
    "bit7: GDC clock (1=2.5MHz / 0=5.0MHz)",
];

const DIPSW3_BITS: [&str; 8] = [
    "bit0: FDD 640KB / 1MB (SW3-1)",
    "bit1: FDD motor control (SW3-2)",
    "bit2: DMA wait (SW3-3)",
    "bit3: RS-232C mode (SW3-4)",
    "bit4: System bus mode (SW3-5)",
    "bit5: Internal HDD / Mouse Port C (SW3-6)",
    "bit6: Extended ROM / BIOS (SW3-7)",
    "bit7: CPU mode (0=80286 / 1=V30)",
];

const MEMSW_LABELS: [(&str, &str); 8] = [
    ("MSW1 (A3FE2)", "Display / Text scroll / CRT scan"),
    ("MSW2 (A3FE6)", "RS-232C speed, parity & stop bits"),
    ("MSW3 (A3FEA)", "RAM size & NDP/FPU (bit3:V30, bit4:286+)"),
    ("MSW4 (A3FEE)", "Extended ROM / N88-BASIC options"),
    ("MSW5 (A3FF2)", "Boot device & drive priority"),
    ("MSW6 (A3FF6)", "Modem / Hardcopy / Monitor mode"),
    ("MSW7 (A3FFA)", "RAM drive / Expansion / Reserved"),
    ("MSW8 (A3FFE)", "System compatibility / Checksum"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    System,
    RomDisks,
    Switches,
    Sound,
}

pub struct SettingsUiState {
    pub active_tab: SettingsTab,
}

impl Default for SettingsUiState {
    fn default() -> Self {
        Self {
            active_tab: SettingsTab::System,
        }
    }
}

impl SettingsUiState {
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        config_path: &Path,
        cfg: &mut EditableConfig,
        is_running: bool,
    ) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.active_tab, SettingsTab::System, "System / Clock");
            ui.selectable_value(&mut self.active_tab, SettingsTab::RomDisks, "ROM & Disks");
            ui.selectable_value(
                &mut self.active_tab,
                SettingsTab::Switches,
                "DIPSW & Memory SW",
            );
            ui.selectable_value(&mut self.active_tab, SettingsTab::Sound, "Sound");
        });
        ui.separator();

        egui::ScrollArea::vertical()
            .id_salt("settings_tab_scroll")
            .show(ui, |ui| match self.active_tab {
                SettingsTab::System => Self::draw_system_tab(ui, cfg, is_running),
                SettingsTab::RomDisks => Self::draw_rom_disks_tab(ui, config_path, cfg, is_running),
                SettingsTab::Switches => Self::draw_switches_tab(ui, cfg, is_running),
                SettingsTab::Sound => Self::draw_sound_tab(ui, cfg, is_running),
            });
    }

    fn draw_system_tab(ui: &mut egui::Ui, cfg: &mut EditableConfig, is_running: bool) {
        ui.heading("CPU Clock");
        if is_running {
            ui.small("Clock changes can be applied live (range: 5.0–100.0 MHz).");
        } else {
            ui.small("Adjustable range: 5.0–100.0 MHz.");
        }
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            ui.label("Target CPU clock:");
            let mut clk = cfg
                .machine
                .clock_mhz
                .clamp(PC98_CLOCK_MIN_MHZ, PC98_CLOCK_MAX_MHZ);
            let slider = egui::Slider::new(&mut clk, PC98_CLOCK_MIN_MHZ..=PC98_CLOCK_MAX_MHZ)
                .logarithmic(true)
                .fixed_decimals(1)
                .suffix(" MHz");
            if ui.add(slider).changed() {
                clk = (clk * 10.0).round() / 10.0;
            }
            cfg.machine.clock_mhz = clk.clamp(PC98_CLOCK_MIN_MHZ, PC98_CLOCK_MAX_MHZ);
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label("Presets:");
            for &preset in CLOCK_PRESETS_MHZ {
                let selected = (cfg.machine.clock_mhz - preset).abs() < 0.05;
                let btn = egui::Button::new(format!("{preset:.0} MHz")).selected(selected);
                if ui.add(btn).clicked() {
                    cfg.machine.clock_mhz = preset;
                }
            }
        });

        ui.add_space(12.0);
        ui.separator();
        ui.heading("Input / UI");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label("Bus mouse sensitivity:");
            let mut sens = cfg.ui.mouse_sensitivity.clamp(0.1, 3.0);
            if ui
                .add(
                    egui::Slider::new(&mut sens, 0.1..=3.0)
                        .step_by(0.05)
                        .fixed_decimals(2),
                )
                .changed()
            {
                cfg.ui.mouse_sensitivity = (sens * 100.0).round() / 100.0;
            }
        });

        ui.add_space(12.0);
        ui.separator();
        ui.small("Machine architecture: NEC PC-9801VX21 (NEC V30, 640KB conventional RAM).");
    }

    fn draw_rom_disks_tab(
        ui: &mut egui::Ui,
        config_path: &Path,
        cfg: &mut EditableConfig,
        is_running: bool,
    ) {
        ui.heading("PC-9801 ROM Images");
        if is_running {
            ui.colored_label(
                Color32::from_rgb(230, 185, 90),
                "Changing ROM paths requires restarting the emulator (use 'Apply & Restart').",
            );
        }
        ui.add_space(4.0);

        Self::draw_path_row(
            ui,
            config_path,
            "BIOS ROM (96KB, required)",
            &mut cfg.machine.pc98.bios_rom,
            "Select PC-98 BIOS ROM (96KB)",
            "ROM Files",
            ROM_DIALOG_EXTENSIONS,
            true,
        );
        Self::draw_path_row(
            ui,
            config_path,
            "ITF ROM (32KB, required)",
            &mut cfg.machine.pc98.itf_rom,
            "Select PC-98 ITF ROM (32KB)",
            "ROM Files",
            ROM_DIALOG_EXTENSIONS,
            true,
        );
        Self::draw_path_row(
            ui,
            config_path,
            "Font ROM (optional)",
            &mut cfg.machine.pc98.font_rom,
            "Select PC-98 Font ROM",
            "ROM Files",
            ROM_DIALOG_EXTENSIONS,
            false,
        );
        Self::draw_path_row(
            ui,
            config_path,
            "Sound ROM (16KB, optional)",
            &mut cfg.machine.pc98.sound_rom,
            "Select PC-9801-86 Sound ROM (16KB)",
            "ROM Files",
            ROM_DIALOG_EXTENSIONS,
            false,
        );

        ui.add_space(12.0);
        ui.separator();
        ui.heading("Floppy Disk Images (FDD)");
        if is_running {
            ui.small("FDD image and write-protect changes applied here take effect immediately.");
        }
        ui.add_space(4.0);

        Self::draw_fdd_row(
            ui,
            config_path,
            "FDD1 (A:)",
            &mut cfg.machine.pc98.fd0,
            &mut cfg.machine.pc98.fd0_write_protect,
            "Select FDD1 (A:) Image",
        );
        Self::draw_fdd_row(
            ui,
            config_path,
            "FDD2 (B:)",
            &mut cfg.machine.pc98.fd1,
            &mut cfg.machine.pc98.fd1_write_protect,
            "Select FDD2 (B:) Image",
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_path_row(
        ui: &mut egui::Ui,
        config_path: &Path,
        label: &str,
        slot: &mut Option<String>,
        dialog_title: &str,
        filter_name: &str,
        extensions: &[&str],
        required: bool,
    ) {
        ui.horizontal(|ui| {
            ui.label(label);
            match slot.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(entry) => {
                    let resolved = ConfigStore::resolve_entry_path(config_path, entry);
                    if resolved.is_file() {
                        ui.colored_label(Color32::from_rgb(110, 200, 120), "[OK]");
                    } else {
                        ui.colored_label(Color32::from_rgb(235, 95, 85), "[Missing]")
                            .on_hover_text(format!("Not found: {}", resolved.display()));
                    }
                }
                None if required => {
                    ui.colored_label(Color32::from_rgb(235, 95, 85), "[Required]");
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
            }

            if ui.button("Browse...").clicked() {
                let mut dialog = rfd::FileDialog::new()
                    .set_title(dialog_title)
                    .add_filter(filter_name, extensions)
                    .add_filter("All Files", &["*"]);
                let initial_dir = slot
                    .as_deref()
                    .map(|s| ConfigStore::resolve_entry_path(config_path, s))
                    .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                    .filter(|d| d.is_dir())
                    .unwrap_or_else(|| ConfigStore::config_base_dir(config_path));
                if initial_dir.is_dir() {
                    dialog = dialog.set_directory(initial_dir);
                }
                if let Some(picked) = dialog.pick_file() {
                    *slot = Some(ConfigStore::path_to_config_string(config_path, &picked));
                }
            }

            if ui
                .add_enabled(slot.is_some(), egui::Button::new("Clear"))
                .clicked()
            {
                *slot = None;
            }
        });
        ui.add_space(4.0);
    }

    fn draw_fdd_row(
        ui: &mut egui::Ui,
        config_path: &Path,
        label: &str,
        slot: &mut Option<String>,
        write_protect: &mut bool,
        dialog_title: &str,
    ) {
        Self::draw_path_row(
            ui,
            config_path,
            label,
            slot,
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

    fn draw_switches_tab(ui: &mut egui::Ui, cfg: &mut EditableConfig, is_running: bool) {
        ui.horizontal(|ui| {
            ui.heading("DIP Switches (SW1 / SW2 / SW3)");
            if ui.button("Reset to VX21 Default").clicked() {
                cfg.machine.pc98.dipsw = PC98_DEFAULT_DIPSW;
            }
        });
        if is_running {
            ui.small("Note: BIOS reads most DIP switches at boot. Reset after applying if needed.");
        }
        ui.add_space(4.0);

        let dip_groups: [(&str, usize, &[&str; 8]); 3] = [
            ("SW1", 0, &DIPSW1_BITS),
            ("SW2", 1, &DIPSW2_BITS),
            ("SW3", 2, &DIPSW3_BITS),
        ];

        for (name, idx, labels) in dip_groups {
            let val = &mut cfg.machine.pc98.dipsw[idx];
            egui::CollapsingHeader::new(format!("{name}  [0x{:02X}]", *val))
                .default_open(idx == 0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Hex value:");
                        ui.add(
                            egui::DragValue::new(val)
                                .range(0..=0xFF)
                                .prefix("0x")
                                .hexadecimal(2, false, true),
                        );
                        ui.small(format!("binary: {:08b}", *val));
                    });
                    ui.add_space(2.0);
                    for (bit, desc) in labels.iter().enumerate() {
                        let mask = 1u8 << bit;
                        let mut is_set = (*val & mask) != 0;
                        if ui.checkbox(&mut is_set, *desc).changed() {
                            if is_set {
                                *val |= mask;
                            } else {
                                *val &= !mask;
                            }
                        }
                    }
                });
        }

        ui.add_space(12.0);
        ui.separator();
        ui.horizontal(|ui| {
            ui.heading("Memory Switch (SW1-SW8, Battery-Backed SRAM)");
            if ui.button("Reset to VX21 Default").clicked() {
                cfg.machine.pc98.memsw = PC98_DEFAULT_MEMSW;
            }
        });
        ui.small(
            "Persisted in config.toml. You can also hold End (PC-98 HELP) at boot to edit \
             Memory Switches inside the BIOS setup screen; changes made there are synced automatically.",
        );
        ui.add_space(4.0);

        // Quick toggles for common MSW1 display bits & MSW3 NDP/FPU bits
        {
            let msw1 = &mut cfg.machine.pc98.memsw[0];
            ui.horizontal_wrapped(|ui| {
                let mut line200 = (*msw1 & 0x02) != 0;
                if ui
                    .checkbox(&mut line200, "MSW1 bit1: 200-line CRT")
                    .changed()
                {
                    if line200 {
                        *msw1 |= 0x02;
                    } else {
                        *msw1 &= !0x02;
                    }
                }
                let mut smooth = (*msw1 & 0x08) != 0;
                if ui
                    .checkbox(&mut smooth, "MSW1 bit3: Smooth text scroll")
                    .changed()
                {
                    if smooth {
                        *msw1 |= 0x08;
                    } else {
                        *msw1 &= !0x08;
                    }
                }
            });

            let msw3 = &mut cfg.machine.pc98.memsw[2];
            ui.horizontal_wrapped(|ui| {
                let mut ndp_v30 = (*msw3 & 0x08) != 0;
                if ui
                    .checkbox(&mut ndp_v30, "MSW3 bit3: NDP/FPU (V30)")
                    .on_hover_text("Numeric Data Processor (8087) present flag for V30. Keep OFF if game audio breaks.")
                    .changed()
                {
                    if ndp_v30 {
                        *msw3 |= 0x08;
                    } else {
                        *msw3 &= !0x08;
                    }
                }
                let mut ndp_286 = (*msw3 & 0x10) != 0;
                if ui
                    .checkbox(&mut ndp_286, "MSW3 bit4: NDP/FPU (286/386+)")
                    .on_hover_text("Numeric Data Processor (80287/387) present flag. Keep OFF if game audio breaks.")
                    .changed()
                {
                    if ndp_286 {
                        *msw3 |= 0x10;
                    } else {
                        *msw3 &= !0x10;
                    }
                }
            });
        }
        ui.add_space(4.0);

        egui::Grid::new("memsw_grid")
            .num_columns(3)
            .striped(true)
            .spacing([10.0, 4.0])
            .show(ui, |ui| {
                for (i, (title, desc)) in MEMSW_LABELS.iter().enumerate() {
                    ui.label(*title);
                    ui.add(
                        egui::DragValue::new(&mut cfg.machine.pc98.memsw[i])
                            .range(0..=0xFF)
                            .prefix("0x")
                            .hexadecimal(2, false, true),
                    );
                    ui.small(*desc);
                    ui.end_row();
                }
            });
    }

    fn draw_sound_tab(ui: &mut egui::Ui, cfg: &mut EditableConfig, is_running: bool) {
        ui.heading("PC-9801-86 Sound Board (YM2608 OPNA + 86PCM)");
        if is_running {
            ui.colored_label(
                Color32::from_rgb(230, 185, 90),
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
                Self::draw_volume_row(ui, "PC-98 BEEP:", &mut cfg.machine.pc98.volume.beep);
            });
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
