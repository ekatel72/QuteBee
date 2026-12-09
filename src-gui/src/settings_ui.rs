// SPDX-License-Identifier: GPL-2.0-or-later

use crate::async_dialog::PendingFileDialog;
use crate::color_map::{
    CAPTURE_PROMPT_AMBER, CUSTOM_BINDING_BLUE, DUPLICATE_KEYMAP_WARNING, INACTIVE_HINT_GRAY,
    RESTART_REQUIRED_WARNING, STATUS_ERROR, STATUS_OK,
};
use crate::config::{ConfigStore, EditableConfig};
use crate::keymap::{KeyMapConfig, Pc98KeyCategory, PC98_KEY_CATALOG};
use eframe::egui;
use qutebee_core::emu_api::{
    probe_sf2_file, AudioVolumeConfig, CpuModel, HddGeometry, HddImage, Sf2Metadata,
    PC98_DEFAULT_DIPSW, PC98_DEFAULT_MEMSW,
};
use qutebee_core::types::{
    format_ext_mem_label, normalize_ext_mem_kb, normalize_mpu98ii_irq, normalize_mpu98ii_port,
    PC98_CLOCK_MAX_MHZ, PC98_CLOCK_MIN_MHZ, PC98_EXT_MEM_14M_KB, PC98_EXT_MEM_MAX_KB,
    PC98_EXT_MEM_PRESETS_KB, PC98_MPU98II_DEFAULT_IRQ, PC98_MPU98II_DEFAULT_PORT,
    PC98_MPU98II_IRQS, PC98_MPU98II_PORTS,
};
use std::path::{Path, PathBuf};

/// PC-98 FDD image extensions.
pub const FDD_DIALOG_EXTENSIONS: &[&str] = &[
    "fdi", "FDI", "d88", "D88", "d98", "D98", "hdm", "HDM", "flp", "FLP", "bin", "BIN", "img",
    "IMG", "nfd", "NFD", "dcu", "DCU", "dcp", "DCP", "dip", "DIP", "fdd", "FDD", "fix", "FIX",
    "fim", "FIM", "tfd", "TFD", "dsk", "DSK", "2hd", "2HD", "hd5", "HD5", "hdb", "HDB",
];
/// SASI (<=40MB) PC-98 HDD image extensions.
pub const HDD_DIALOG_EXTENSIONS: &[&str] = &[
    "hdi", "HDI", "img", "IMG", "nhd", "NHD", "thd", "THD", "vhd", "VHD", "hdd", "HDD",
];
const ROM_DIALOG_EXTENSIONS: &[&str] = &["rom", "ROM", "bin", "BIN"];
pub const CLOCK_PRESETS_MHZ: &[f64] = &[5.0, 8.0, 10.0, 16.0, 20.0, 40.0, 100.0];
const SOUND86_IRQS: &[u8] = &[3, 10, 12, 13];
const KEYMAP_DIALOG_EXTENSIONS: &[&str] = &["toml", "TOML"];
const SF2_DIALOG_EXTENSIONS: &[&str] = &["sf2", "SF2"];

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
    Keyboard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsDialogTarget {
    BiosRom,
    ItfRom,
    FontRom,
    SoundRom,
    SasiRom,
    Fd0,
    Fd1,
    Hd0,
    Hd1,
    MidiSf2,
    LoadKeymap,
    SaveKeymap,
}

pub struct SettingsUiState {
    pub active_tab: SettingsTab,
    capturing_pc98_id: Option<&'static str>,
    keymap_filter: String,
    keymap_category: Option<Pc98KeyCategory>,
    swap_on_conflict: bool,
    keymap_status: Option<(bool, String)>, // (is_error, message)
    create_disk_requested: bool,
    hdd_probe_cache: [Option<(PathBuf, std::result::Result<HddGeometry, String>)>; 2],
    sf2_probe_cache: Option<(PathBuf, std::result::Result<Sf2Metadata, String>)>,
    pending_dialog: PendingFileDialog<SettingsDialogTarget>,
}

impl Default for SettingsUiState {
    fn default() -> Self {
        Self {
            active_tab: SettingsTab::System,
            capturing_pc98_id: None,
            keymap_filter: String::new(),
            keymap_category: None,
            swap_on_conflict: true,
            keymap_status: None,
            create_disk_requested: false,
            hdd_probe_cache: [None, None],
            sf2_probe_cache: None,
            pending_dialog: PendingFileDialog::new(),
        }
    }
}

impl SettingsUiState {
    pub fn reset_transient_state(&mut self) {
        self.capturing_pc98_id = None;
        self.keymap_status = None;
        self.create_disk_requested = false;
        self.hdd_probe_cache = [None, None];
        self.sf2_probe_cache = None;
        self.pending_dialog.clear();
    }

    pub fn take_create_disk_request(&mut self) -> bool {
        std::mem::take(&mut self.create_disk_requested)
    }

    fn poll_pending_dialog(
        &mut self,
        ctx: &egui::Context,
        config_path: &Path,
        cfg: &mut EditableConfig,
    ) {
        let Some((target, Some(picked))) = self.pending_dialog.poll(ctx) else {
            return;
        };
        match target {
            SettingsDialogTarget::BiosRom => {
                cfg.machine.pc98.bios_rom =
                    Some(ConfigStore::path_to_config_string(config_path, &picked));
            }
            SettingsDialogTarget::ItfRom => {
                cfg.machine.pc98.itf_rom =
                    Some(ConfigStore::path_to_config_string(config_path, &picked));
            }
            SettingsDialogTarget::FontRom => {
                cfg.machine.pc98.font_rom =
                    Some(ConfigStore::path_to_config_string(config_path, &picked));
            }
            SettingsDialogTarget::SoundRom => {
                cfg.machine.pc98.sound_rom =
                    Some(ConfigStore::path_to_config_string(config_path, &picked));
            }
            SettingsDialogTarget::MidiSf2 => {
                cfg.machine.pc98.midi_sf2 =
                    Some(ConfigStore::path_to_config_string(config_path, &picked));
                self.sf2_probe_cache = None;
            }
            SettingsDialogTarget::SasiRom => {
                cfg.machine.pc98.sasi_rom =
                    Some(ConfigStore::path_to_config_string(config_path, &picked));
            }
            SettingsDialogTarget::Fd0 => {
                cfg.machine.pc98.fd0 =
                    Some(ConfigStore::path_to_config_string(config_path, &picked));
            }
            SettingsDialogTarget::Fd1 => {
                cfg.machine.pc98.fd1 =
                    Some(ConfigStore::path_to_config_string(config_path, &picked));
            }
            SettingsDialogTarget::Hd0 => {
                cfg.machine.pc98.hd0 =
                    Some(ConfigStore::path_to_config_string(config_path, &picked));
            }
            SettingsDialogTarget::Hd1 => {
                cfg.machine.pc98.hd1 =
                    Some(ConfigStore::path_to_config_string(config_path, &picked));
            }
            SettingsDialogTarget::LoadKeymap => match KeyMapConfig::load_from_file(&picked) {
                Ok(_loaded) => {
                    let rel = ConfigStore::path_to_config_string(config_path, &picked);
                    cfg.ui.keymap_file = Some(rel.clone());
                    cfg.ui.keymap.clear();
                    self.keymap_status = Some((false, format!("Loaded keymap: {rel}")));
                }
                Err(err) => {
                    self.keymap_status = Some((true, format!("Load failed: {err:#}")));
                }
            },
            SettingsDialogTarget::SaveKeymap => {
                let effective = cfg.effective_keymap(config_path);
                match effective.save_to_file(&picked) {
                    Ok(()) => {
                        let rel = ConfigStore::path_to_config_string(config_path, &picked);
                        cfg.ui.keymap_file = Some(rel.clone());
                        cfg.ui.keymap.clear();
                        self.keymap_status = Some((false, format!("Saved keymap: {rel}")));
                    }
                    Err(err) => {
                        self.keymap_status = Some((true, format!("Save failed: {err:#}")));
                    }
                }
            }
        }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        config_path: &Path,
        cfg: &mut EditableConfig,
        is_running: bool,
    ) {
        self.poll_pending_dialog(ui.ctx(), config_path, cfg);

        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.active_tab, SettingsTab::System, "System / Clock");
            ui.selectable_value(&mut self.active_tab, SettingsTab::RomDisks, "ROM & Disks");
            ui.selectable_value(
                &mut self.active_tab,
                SettingsTab::Switches,
                "DIPSW & Memory SW",
            );
            ui.selectable_value(&mut self.active_tab, SettingsTab::Sound, "Sound");
            ui.selectable_value(&mut self.active_tab, SettingsTab::Keyboard, "Keyboard");
        });
        if self.active_tab != SettingsTab::Keyboard {
            self.capturing_pc98_id = None;
        }
        ui.separator();

        let mut scroll = egui::ScrollArea::vertical().id_salt("settings_tab_scroll");
        if is_running {
            let max_h = (ui.available_height() - 80.0).max(140.0);
            scroll = scroll.max_height(max_h);
        }
        scroll.show(ui, |ui| match self.active_tab {
            SettingsTab::System => Self::draw_system_tab(ui, cfg, is_running),
            SettingsTab::RomDisks => self.draw_rom_disks_tab(ui, config_path, cfg, is_running),
            SettingsTab::Switches => Self::draw_switches_tab(ui, cfg, is_running),
            SettingsTab::Sound => self.draw_sound_tab(ui, config_path, cfg, is_running),
            SettingsTab::Keyboard => self.draw_keyboard_tab(ui, config_path, cfg, is_running),
        });
    }

    fn draw_system_tab(ui: &mut egui::Ui, cfg: &mut EditableConfig, is_running: bool) {
        ui.heading("CPU Model");
        if is_running {
            ui.colored_label(
                RESTART_REQUIRED_WARNING,
                "Changing the CPU model requires restarting the emulator (use 'Apply & Restart').",
            );
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.radio_value(
                &mut cfg.machine.pc98.cpu,
                CpuModel::V30,
                "NEC V30 (uPD70116 — 16-bit Real Mode)",
            );
            ui.radio_value(
                &mut cfg.machine.pc98.cpu,
                CpuModel::I286,
                "Intel 80286 (6-byte Prefetch Queue, Protected Mode)",
            );
        });
        ui.small(
            "Port 0x42 bit1 (V30=1 / 80286=0) and A20 control port 0xF6 follow this selection.",
        );

        ui.add_space(12.0);
        ui.separator();
        ui.heading("Extended Memory (Protected RAM)");
        let is_i286 = cfg.machine.pc98.cpu == CpuModel::I286;
        if is_running {
            ui.colored_label(
                RESTART_REQUIRED_WARNING,
                "Changing extended memory requires restarting the emulator (use 'Apply & Restart').",
            );
        }
        if !is_i286 {
            ui.colored_label(
                INACTIVE_HINT_GRAY,
                "Extended memory (>1MB) is only active when Intel 80286 is selected.",
            );
        }
        ui.add_space(4.0);

        cfg.machine.pc98.ext_mem_kb = normalize_ext_mem_kb(cfg.machine.pc98.ext_mem_kb);
        ui.add_enabled_ui(is_i286, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Capacity:");
                for &preset_kb in PC98_EXT_MEM_PRESETS_KB {
                    let selected = cfg.machine.pc98.ext_mem_kb == preset_kb;
                    let btn = egui::Button::new(format_ext_mem_label(preset_kb)).selected(selected);
                    if ui.add(btn).clicked() {
                        cfg.machine.pc98.ext_mem_kb = preset_kb;
                    }
                }
            });
            ui.add_space(4.0);
            ui.checkbox(
                &mut cfg.machine.pc98.mem_hole_15m,
                "Enable 15MB–16MB memory hole (port 0x043B bit2=1; caps extended RAM at 14.0 MB)",
            );
        });
        let effective_kb = if !is_i286 {
            0
        } else if cfg.machine.pc98.mem_hole_15m {
            cfg.machine.pc98.ext_mem_kb.min(PC98_EXT_MEM_14M_KB)
        } else {
            cfg.machine.pc98.ext_mem_kb.min(PC98_EXT_MEM_MAX_KB)
        };
        ui.small(format!(
            "Effective extended RAM: {} ({} KB, BIOS 0000:0401h = 0x{:02X} × 128KB).",
            format_ext_mem_label(effective_kb),
            effective_kb,
            effective_kb / 128
        ));

        ui.add_space(12.0);
        ui.separator();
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
        ui.heading("Timing & Hardware Accuracy");
        ui.checkbox(
            &mut cfg.machine.pc98.io_wait_enabled,
            "Enable PC-9801 I/O wait states (OUT 5Fh ~0.6us, C-Bus wait, DMA bus hold)",
        );
        ui.small("Can be toggled live to test timing-sensitive software.");
        ui.add_space(4.0);
        ui.checkbox(
            &mut cfg.machine.pc98.pit_clock_8mhz,
            "Use 8MHz-series PIT base clock (1.9968 MHz, port 0x42 bit5=1; restart required)",
        );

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
        let cpu_desc = match cfg.machine.pc98.cpu {
            CpuModel::V30 => "NEC V30 (uPD70116), 640KB conventional RAM".to_string(),
            CpuModel::I286 if effective_kb > 0 => format!(
                "Intel 80286 (6-byte PIQ + Protected Mode), 640KB + {} extended RAM",
                format_ext_mem_label(effective_kb)
            ),
            CpuModel::I286 => {
                "Intel 80286 (6-byte PIQ + Protected Mode), 640KB conventional RAM".to_string()
            }
        };
        ui.small(format!(
            "Machine architecture: NEC PC-9801VX21 ({cpu_desc})."
        ));
    }

    fn draw_rom_disks_tab(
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
    fn draw_path_row(
        &mut self,
        ui: &mut egui::Ui,
        config_path: &Path,
        label: &str,
        slot: &mut Option<String>,
        target: SettingsDialogTarget,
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
                        ui.colored_label(STATUS_OK, "[OK]");
                    } else {
                        ui.colored_label(STATUS_ERROR, "[Missing]")
                            .on_hover_text(format!("Not found: {}", resolved.display()));
                    }
                }
                None if required => {
                    ui.colored_label(STATUS_ERROR, "[Required]");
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

            if ui
                .add_enabled(
                    !self.pending_dialog.is_open(),
                    egui::Button::new("Browse..."),
                )
                .clicked()
            {
                let mut dialog = rfd::AsyncFileDialog::new()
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
                self.pending_dialog.start_pick(ui.ctx(), target, dialog);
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

    fn draw_sound_tab(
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

        // Fast header-only probe (<1 ms even on 400MB SF2 files)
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

    fn draw_keyboard_tab(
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

        // Keymap file reference & Import/Export/Reset buttons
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
                .on_hover_text("Stop referencing external keymap file (keeps current edits inline in config.toml).")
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

        // Duplicate host-key conflict banner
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

        // Active key-capture intercept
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

        // Filter & swap options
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
