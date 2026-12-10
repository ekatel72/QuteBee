// SPDX-License-Identifier: GPL-2.0-or-later

use super::{SettingsUiState, CLOCK_PRESETS_MHZ};
use crate::color_map::{INACTIVE_HINT_GRAY, RESTART_REQUIRED_WARNING};
use crate::config::EditableConfig;
use eframe::egui;
use qutebee_core::emu_api::CpuModel;
use qutebee_core::types::{
    format_ext_mem_label, normalize_ext_mem_kb, PC98_CLOCK_MAX_MHZ, PC98_CLOCK_MIN_MHZ,
    PC98_EXT_MEM_14M_KB, PC98_EXT_MEM_MAX_KB, PC98_EXT_MEM_PRESETS_KB,
};

impl SettingsUiState {
    pub(super) fn draw_system_tab(ui: &mut egui::Ui, cfg: &mut EditableConfig, is_running: bool) {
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
}
