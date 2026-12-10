// SPDX-License-Identifier: GPL-2.0-or-later

use super::SettingsUiState;
use crate::config::EditableConfig;
use eframe::egui;
use qutebee_core::emu_api::{PC98_DEFAULT_DIPSW, PC98_DEFAULT_MEMSW};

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

impl SettingsUiState {
    pub(super) fn draw_switches_tab(ui: &mut egui::Ui, cfg: &mut EditableConfig, is_running: bool) {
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
                    .on_hover_text(
                        "Numeric Data Processor (8087) present flag for V30. Keep OFF if game audio breaks.",
                    )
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
                    .on_hover_text(
                        "Numeric Data Processor (80287/387) present flag. Keep OFF if game audio breaks.",
                    )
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
}
