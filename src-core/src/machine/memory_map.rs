// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/memory.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use crate::machine::modules::disk::sasi::DEFAULT_SASI_BIOS_ROM;
use crate::types::{
    PC98_BIOS_ROM_SIZE, PC98_ITF_ROM_SIZE, PC98_SASI_ROM_SIZE, PC98_SOUND_ROM_SIZE,
};
use std::cmp::min;

pub const MEMORY_RANGE: usize = 0x100000;
pub const MEMORY_MASK: u32 = 0x0FFFFF;
pub const PC98_DEFAULT_MEMSW: [u8; 8] = [0x48, 0x05, 0x04, 0x00, 0x01, 0x00, 0x00, 0x6E];
pub const MEMORY_MASK_24: u32 = 0xFF_FFFF;
const PC98_EXT_RAM_START: u32 = 0x10_0000;
const PC98_HIGH_BIOS_MIRROR_START: u32 = 0xFE_8000;
const PC98_MAX_EXT_RAM_SIZE: usize = (PC98_HIGH_BIOS_MIRROR_START - PC98_EXT_RAM_START) as usize;

const PC98_TVRAM_START: usize = 0xA0000;
const PC98_TVRAM_ATTR_START: usize = 0xA2000;
const PC98_MSW_START: usize = 0xA3FE0;
const PC98_TVRAM_END: usize = 0xA4000;
const PC98_CGWIN_START: u32 = 0xA4000;
const PC98_CGWIN_SIZE: u32 = 0x01000;
const PC98_SOUND_ROM_START: usize = 0xCC000;
const PC98_SASI_ROM_START: usize = 0xD0000;
const PC98_GRAM_E_START: usize = 0xE0000;
const PC98_GRAM_E_SIZE: usize = 0x08000;
const PC98_BIOS_START: usize = 0xE8000;
const PC98_ITF_START: usize = 0xF8000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MemoryError {
    InvalidAddress,
}

#[derive(Debug, Copy, Clone, Default)]
enum MemoryType {
    #[default]
    Invalid,
    Ram,
    Vram,
}

pub struct MemoryMap {
    memory: Box<[u8; MEMORY_RANGE]>,
    memory_types: Box<[MemoryType; MEMORY_RANGE]>,
    itf_bank: bool,
    analog_16color: bool,
    msw_accessable: bool,
    initial_memsw: [u8; 8],
    bios_rom: Vec<u8>,
    itf_rom: Vec<u8>,
    sound_rom: Option<Vec<u8>>,
    sasi_rom: Option<Vec<u8>>,
    a20_enabled: bool,
    ext_ram: Vec<u8>,
}

impl Default for MemoryMap {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryMap {
    pub fn new() -> MemoryMap {
        let memory: Box<[u8; MEMORY_RANGE]> = vec![0u8; MEMORY_RANGE]
            .into_boxed_slice()
            .try_into()
            .unwrap();
        let memory_types: Box<[MemoryType; MEMORY_RANGE]> =
            vec![MemoryType::default(); MEMORY_RANGE]
                .into_boxed_slice()
                .try_into()
                .unwrap();
        MemoryMap {
            memory,
            memory_types,
            itf_bank: true,
            analog_16color: false,
            msw_accessable: false,
            initial_memsw: PC98_DEFAULT_MEMSW,
            bios_rom: Vec::new(),
            itf_rom: Vec::new(),
            sound_rom: None,
            sasi_rom: None,
            a20_enabled: false,
            ext_ram: Vec::new(),
        }
    }

    pub fn init(&mut self, bios_rom: &[u8], itf_rom: &[u8]) {
        assert_eq!(
            bios_rom.len(),
            PC98_BIOS_ROM_SIZE,
            "bios.rom must be 96KB (0x18000 bytes)"
        );
        assert_eq!(
            itf_rom.len(),
            PC98_ITF_ROM_SIZE,
            "itf.rom must be 32KB (0x8000 bytes)"
        );

        self.memory.fill(0);
        self.memory_types.fill(MemoryType::Invalid);

        // 0x00000-0x9FFFF: main RAM 640KB
        self.register_ram(0x00000, 0xA0000);
        // 0xA0000-0xA3FFF: TVRAM (text 0xA0000-0xA1FFF + attr 0xA2000-0xA3FFF)
        self.register_ram(0xA0000, 0x04000);
        self.write_memsw(self.initial_memsw);
        // 0xA4000-0xA4FFF: CG Window 4KB (DataBus -> Pc98Video::cgrom)
        self.register_vram_range(PC98_CGWIN_START, PC98_CGWIN_SIZE);
        // 0xA8000-0xBFFFF: G-RAM planes B(0xA8000) / R(0xB0000) / G(0xB8000) (DataBus -> Pc98Video)
        self.register_vram_range(0xA8000, 0x18000);

        self.bios_rom = bios_rom.to_vec();
        self.itf_rom = itf_rom.to_vec();
        self.itf_bank = true;
        self.analog_16color = false;
        self.msw_accessable = false;
        self.sound_rom = None;
        self.sasi_rom = None;
    }

    /// Reset RAM/TVRAM and bank flags while keeping loaded BIOS/ITF/Sound ROMs.
    /// - `hard == false` (Soft Reset): preserves battery-backed Memory Switch (`0xA3FE0..0xA4000`).
    /// - `hard == true` (Hard Reset): restores configured `initial_memsw`.
    pub fn reset(&mut self, hard: bool) {
        // Clear 640KB conventional RAM and TVRAM (text + attr before MSW)
        self.memory[0x00000..PC98_MSW_START].fill(0);
        if hard {
            self.memory[PC98_MSW_START..PC98_TVRAM_END].fill(0);
            self.write_memsw(self.initial_memsw);
            self.a20_enabled = false;
            self.ext_ram.fill(0);
        }
        self.itf_bank = true;
        self.analog_16color = false;
        self.msw_accessable = false;
    }

    pub fn set_initial_memsw(&mut self, memsw: [u8; 8]) {
        self.initial_memsw = memsw;
    }

    pub fn read_memsw(&self) -> [u8; 8] {
        let mut out = [0u8; 8];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = self.memory[0xA3FE2 + i * 4];
        }
        out
    }

    pub fn write_memsw(&mut self, memsw: [u8; 8]) {
        for (i, &val) in memsw.iter().enumerate() {
            self.memory[0xA3FE2 + i * 4] = val;
        }
    }

    pub fn set_itf_bank(&mut self, enable: bool) {
        self.itf_bank = enable;
    }

    pub fn is_itf_bank(&self) -> bool {
        self.itf_bank
    }

    pub fn set_analog_16color(&mut self, enable: bool) {
        self.analog_16color = enable;
    }

    #[allow(unused)]
    pub fn is_analog_16color(&self) -> bool {
        self.analog_16color
    }

    pub fn set_msw_accessable(&mut self, enable: bool) {
        self.msw_accessable = enable;
    }

    pub fn pc98_tvram(&self) -> &[u8] {
        &self.memory[PC98_TVRAM_START..PC98_TVRAM_END]
    }

    pub fn set_a20_enabled(&mut self, enabled: bool) {
        self.a20_enabled = enabled;
    }

    pub fn a20_enabled(&self) -> bool {
        self.a20_enabled
    }

    /// Configures extended RAM above 1MB (`0x100000..`).
    /// Used by P17 protected-mode / INT 15h tests and expanded with UI/config in P18.
    pub fn set_ext_ram_size(&mut self, bytes: usize) {
        let clamped = bytes.min(PC98_MAX_EXT_RAM_SIZE);
        self.ext_ram.clear();
        self.ext_ram.resize(clamped, 0);
    }

    #[inline]
    fn resolve_addr24(&self, addr32: u32) -> u32 {
        if self.a20_enabled {
            addr32 & MEMORY_MASK_24
        } else {
            addr32 & MEMORY_MASK
        }
    }

    #[inline]
    pub fn is_gram_mapped(&self, addr32: u32) -> bool {
        let addr24 = self.resolve_addr24(addr32);
        if addr24 >= PC98_EXT_RAM_START {
            return false;
        }
        let addr = addr24 as usize;
        (0xA8000..0xC0000).contains(&addr)
            || (self.analog_16color
                && (PC98_GRAM_E_START..PC98_GRAM_E_START + PC98_GRAM_E_SIZE).contains(&addr))
    }

    pub fn write(&mut self, addr32: u32, value: u8) -> Result<bool, MemoryError> {
        let addr24 = self.resolve_addr24(addr32);
        if addr24 >= PC98_EXT_RAM_START {
            if addr24 >= PC98_HIGH_BIOS_MIRROR_START {
                return Err(MemoryError::InvalidAddress);
            }
            let ext_off = (addr24 - PC98_EXT_RAM_START) as usize;
            if let Some(slot) = self.ext_ram.get_mut(ext_off) {
                *slot = value;
                return Ok(false);
            }
            return Err(MemoryError::InvalidAddress);
        }
        let addr = addr24 as usize;
        if addr >= PC98_BIOS_START {
            return Err(MemoryError::InvalidAddress);
        }
        if self.sound_rom.is_some()
            && (PC98_SOUND_ROM_START..PC98_SOUND_ROM_START + PC98_SOUND_ROM_SIZE).contains(&addr)
        {
            return Err(MemoryError::InvalidAddress);
        }
        if self.sasi_rom.is_some()
            && (PC98_SASI_ROM_START..PC98_SASI_ROM_START + PC98_SASI_ROM_SIZE).contains(&addr)
        {
            return Err(MemoryError::InvalidAddress);
        }
        if (PC98_GRAM_E_START..PC98_GRAM_E_START + PC98_GRAM_E_SIZE).contains(&addr) {
            if self.analog_16color {
                return Ok(true);
            }
            return Err(MemoryError::InvalidAddress);
        }
        if (PC98_TVRAM_ATTR_START..PC98_TVRAM_END).contains(&addr) {
            if (addr & 1) != 0 {
                return Ok(false);
            }
            if addr >= PC98_MSW_START && (addr & 2) != 0 && !self.msw_accessable {
                return Ok(false);
            }
        }
        match self.memory_types[addr] {
            MemoryType::Ram => {
                self.memory[addr] = value;
                Ok(false)
            }
            MemoryType::Vram => Ok(true),
            MemoryType::Invalid => Err(MemoryError::InvalidAddress),
        }
    }

    pub fn read(&self, addr32: u32) -> Result<(u8, bool), MemoryError> {
        let addr24 = self.resolve_addr24(addr32);
        let addr = if addr24 >= PC98_EXT_RAM_START {
            if addr24 >= PC98_HIGH_BIOS_MIRROR_START {
                // Top-of-16MB BIOS / ITF mirror (0xFE8000..=0xFFFFFF)
                (addr24 & MEMORY_MASK) as usize
            } else {
                let ext_off = (addr24 - PC98_EXT_RAM_START) as usize;
                return match self.ext_ram.get(ext_off) {
                    Some(&b) => Ok((b, false)),
                    None => Err(MemoryError::InvalidAddress),
                };
            }
        } else {
            addr24 as usize
        };

        if addr >= PC98_ITF_START {
            let val = if self.itf_bank {
                self.itf_rom
                    .get(addr - PC98_ITF_START)
                    .copied()
                    .unwrap_or(0xFF)
            } else {
                self.bios_rom
                    .get(addr - PC98_BIOS_START)
                    .copied()
                    .unwrap_or(0xFF)
            };
            return Ok((val, false));
        }
        if addr >= PC98_BIOS_START {
            return Ok((
                self.bios_rom
                    .get(addr - PC98_BIOS_START)
                    .copied()
                    .unwrap_or(0xFF),
                false,
            ));
        }
        if (PC98_SOUND_ROM_START..PC98_SOUND_ROM_START + PC98_SOUND_ROM_SIZE).contains(&addr) {
            if let Some(ref rom) = self.sound_rom {
                return Ok((rom[addr - PC98_SOUND_ROM_START], false));
            }
        }
        if (PC98_SASI_ROM_START..PC98_SASI_ROM_START + PC98_SASI_ROM_SIZE).contains(&addr) {
            if let Some(ref rom) = self.sasi_rom {
                return Ok((rom[addr - PC98_SASI_ROM_START], false));
            }
        }
        if (PC98_GRAM_E_START..PC98_GRAM_E_START + PC98_GRAM_E_SIZE).contains(&addr) {
            if self.analog_16color {
                return Ok((0, true));
            }
            return Err(MemoryError::InvalidAddress);
        }
        match self.memory_types[addr] {
            MemoryType::Ram => Ok((self.memory[addr], false)),
            MemoryType::Vram => Ok((0, true)),
            MemoryType::Invalid => Err(MemoryError::InvalidAddress),
        }
    }

    fn register_ram(&mut self, start: u32, size: u32) {
        let start = start as usize;
        let end = min(start + size as usize, MEMORY_RANGE);
        self.memory[start..end].fill(0);
        self.memory_types[start..end].fill(MemoryType::Ram);
    }

    fn register_vram_range(&mut self, start: u32, len: u32) {
        let start = start as usize;
        let end = min(start + len as usize, MEMORY_RANGE);
        for item in self.memory_types.iter_mut().take(end).skip(start) {
            *item = MemoryType::Vram;
        }
    }

    pub fn set_pc98_sound_rom(&mut self, sound_rom: &[u8]) {
        assert_eq!(
            sound_rom.len(),
            PC98_SOUND_ROM_SIZE,
            "sound.rom must be 16KB (0x4000 bytes)"
        );
        self.sound_rom = Some(sound_rom.to_vec());
    }

    /// Installs NP2's minimal Sound BIOS stub at 0xCC000 + 0x2E00 when no `sound.rom` is provided.
    pub fn set_pc98_default_sound_rom(&mut self) {
        const DEF_SOUND_ROM: [u8; 9] = [0x01, 0x00, 0x00, 0x00, 0xD2, 0x00, 0x08, 0x00, 0xCB];
        let mut rom = vec![0u8; PC98_SOUND_ROM_SIZE];
        rom[0x2E00..0x2E00 + DEF_SOUND_ROM.len()].copy_from_slice(&DEF_SOUND_ROM);
        self.sound_rom = Some(rom);
    }

    pub fn has_sasi_rom(&self) -> bool {
        self.sasi_rom.is_some()
    }

    pub fn set_pc98_sasi_rom(&mut self, sasi_rom: &[u8]) {
        assert_eq!(
            sasi_rom.len(),
            PC98_SASI_ROM_SIZE,
            "sasi.rom must be 4KB (0x1000 bytes)"
        );
        self.sasi_rom = Some(sasi_rom.to_vec());
    }

    /// Installs the built-in minimal SASI BIOS extension ROM stub at `0xD0000`
    /// when SASI HDD images are mounted without an external `sasi.rom`.
    pub fn set_pc98_default_sasi_rom(&mut self) {
        let mut rom = vec![0xFFu8; PC98_SASI_ROM_SIZE];
        rom[..DEFAULT_SASI_BIOS_ROM.len()].copy_from_slice(&DEFAULT_SASI_BIOS_ROM);
        self.sasi_rom = Some(rom);
    }

    #[cfg(debug_assertions)]
    pub fn dump_memory(&self) -> &[u8] {
        &*self.memory
    }
}
