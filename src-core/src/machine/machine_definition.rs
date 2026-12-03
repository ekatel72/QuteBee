// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/machine.c`, `machine.h`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use super::{chipset::pc98_sys::PC98_DEFAULT_DIPSW, cpu::Cpu, data_bus::DataBus};
use crate::{
    machine::modules::disk::BiosDisk,
    speed_control::SpeedControl,
    types::{DEFAULT_SPEED, MOUSE_BAUDRATE},
};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, str::FromStr};

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum MachineKind {
    #[default]
    Xt,
    Pc98,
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
#[serde(rename_all = "snake_case")]
pub enum MachineAttribute {
    HasOpl,
    HasBlaster,
    HasMouseUart0,
    HasMouseUart1,
    HasRtc,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum MemoryType {
    Ram,
    Rom,
    VideoRam,
    VideoRom,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct MemoryConfig {
    pub memtype: MemoryType,
    pub start: u32,
    pub size: u32,
    pub filename: Option<String>,
    #[serde(skip)]
    pub data: Option<Vec<u8>>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct SoundBlasterConfig {
    pub base_port: u16,
    pub mpu_base_port: u16,
    pub irq: u8,
    pub dma: u8,
    pub dma16: u8,
}

impl Default for SoundBlasterConfig {
    fn default() -> Self {
        SoundBlasterConfig {
            base_port: 0x220,
            mpu_base_port: 0x330,
            irq: 5,
            dma: 1,
            dma16: 5,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct MachineConfig {
    pub kind: MachineKind,
    pub speed: f64,
    pub baudrate: u32,
    pub attributes: Vec<MachineAttribute>,
    #[serde(rename = "memory")]
    pub mem_configs: Vec<MemoryConfig>,
    #[serde(rename = "sound_blaster")]
    pub sound_blaster: SoundBlasterConfig,
    pub pc98: Pc98Config,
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

    pub fn init(&mut self, config: MachineConfig, bios_disk: BiosDisk) {
        self.spd_ctrl
            .set_speed(config.speed, self.data_bus.timing_mut());
        if (300..=115200).contains(&config.baudrate) {
            self.set_baudrate(config.baudrate);
        }
        self.cpu.reset();
        self.data_bus.init(&config, bios_disk);
    }
}

impl Default for MachineConfig {
    fn default() -> Self {
        let mem_configs = vec![
            MemoryConfig {
                memtype: MemoryType::Ram,
                start: 0x00000,
                size: 0xA0000,
                filename: None,
                data: None,
            },
            MemoryConfig {
                memtype: MemoryType::VideoRam,
                start: 0xA0000,
                size: 0x20000,
                filename: None,
                data: None,
            },
            MemoryConfig {
                memtype: MemoryType::VideoRom,
                start: 0xC0000,
                size: 0x08000,
                filename: Some(String::from_str("roms/video/et4000.bin").unwrap()),
                data: None,
            },
            MemoryConfig {
                memtype: MemoryType::Rom,
                start: 0xD0000,
                size: 0x02000,
                filename: Some(String::from_str("roms/disk/ide_xt.bin").unwrap()),
                data: None,
            },
            MemoryConfig {
                memtype: MemoryType::Rom,
                start: 0xFE000,
                size: 0x02000,
                filename: Some(String::from_str("roms/machine/generic_xt/pcxtbios.bin").unwrap()),
                data: None,
            },
        ];
        MachineConfig {
            kind: MachineKind::Xt,
            speed: DEFAULT_SPEED,
            baudrate: MOUSE_BAUDRATE,
            mem_configs,
            attributes: vec![
                MachineAttribute::HasBlaster,
                MachineAttribute::HasMouseUart1,
                MachineAttribute::HasRtc,
            ],
            sound_blaster: SoundBlasterConfig::default(),
            pc98: Pc98Config::default(),
        }
    }
}
