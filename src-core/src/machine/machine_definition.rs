// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/machine.c`, `machine.h`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use super::{chipset::pc98_sys::PC98_DEFAULT_DIPSW, cpu::Cpu, data_bus::DataBus};
use crate::{speed_control::SpeedControl, types::PC98_DEFAULT_SPEED};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetKind {
    Soft,
    Hard,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pc98FddImage {
    pub data: Vec<u8>,
    pub path: Option<PathBuf>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct Pc98Config {
    pub bios_rom: Option<String>,
    pub itf_rom: Option<String>,
    pub font_rom: Option<String>,
    pub sound_rom: Option<String>,
    pub fd0: Option<String>,
    pub fd1: Option<String>,
    pub dipsw: [u8; 3],
    pub enable_sound86: bool,
    pub sound86_irq: u8,
    pub sound86_adpcm: bool,
    #[serde(skip)]
    pub bios_data: Option<Vec<u8>>,
    #[serde(skip)]
    pub itf_data: Option<Vec<u8>>,
    #[serde(skip)]
    pub font_data: Option<Vec<u8>>,
    #[serde(skip)]
    pub sound_data: Option<Vec<u8>>,
    #[serde(skip)]
    pub rhythm_wavs: [Option<Vec<u8>>; 6],
    #[serde(skip)]
    pub fd0_data: Option<Pc98FddImage>,
    #[serde(skip)]
    pub fd1_data: Option<Pc98FddImage>,
}

impl Default for Pc98Config {
    fn default() -> Self {
        Self {
            bios_rom: None,
            itf_rom: None,
            font_rom: None,
            sound_rom: None,
            fd0: None,
            fd1: None,
            dipsw: PC98_DEFAULT_DIPSW,
            enable_sound86: true,
            sound86_irq: 12,
            sound86_adpcm: false,
            bios_data: None,
            itf_data: None,
            font_data: None,
            sound_data: None,
            rhythm_wavs: [None, None, None, None, None, None],
            fd0_data: None,
            fd1_data: None,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct MachineConfig {
    pub speed: f64,
    pub pc98: Pc98Config,
}

impl Default for MachineConfig {
    fn default() -> Self {
        MachineConfig {
            speed: PC98_DEFAULT_SPEED,
            pc98: Pc98Config::default(),
        }
    }
}

pub struct Machine {
    pub data_bus: DataBus,
    pub spd_ctrl: SpeedControl,
    pub cpu: Cpu,
}

impl Default for Machine {
    fn default() -> Self {
        Self::new()
    }
}

impl Machine {
    pub fn new() -> Machine {
        Machine {
            data_bus: DataBus::new(),
            spd_ctrl: SpeedControl::new(),
            cpu: Cpu::new(),
        }
    }

    pub fn init(&mut self, config: MachineConfig) {
        self.spd_ctrl
            .set_speed(config.speed, self.data_bus.timing_mut());
        self.cpu.reset();
        self.data_bus.init(&config);
    }
}
