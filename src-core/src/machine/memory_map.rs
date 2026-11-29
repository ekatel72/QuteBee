// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/memory.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use std::cmp::min;

pub const MEMORY_RANGE: usize = 0x100000;
pub const MEMORY_MASK: u32 = 0x0FFFFF;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MemoryError {
    InvalidAddress,
}

#[derive(Debug, Copy, Clone, Default)]
enum MemoryType {
    #[default]
    Invalid,
    Rom,
    Ram,
    Vram,
}

pub struct MemoryMap {
    memory: Box<[u8; MEMORY_RANGE]>,
    memory_types: Box<[MemoryType; MEMORY_RANGE]>,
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
        }
    }

    pub fn write(&mut self, addr32: u32, value: u8) -> Result<bool, MemoryError> {
        let addr32 = (addr32 & MEMORY_MASK) as usize;
        let mem_type = self.memory_types[addr32];
        match mem_type {
            MemoryType::Ram => {
                self.memory[addr32] = value;
                Ok(false)
            }
            MemoryType::Vram => Ok(true),
            MemoryType::Rom | MemoryType::Invalid => Err(MemoryError::InvalidAddress),
        }
    }

    pub fn read(&self, addr32: u32) -> Result<(u8, bool), MemoryError> {
        let addr32 = (addr32 & MEMORY_MASK) as usize;
        let mem_type = self.memory_types[addr32];
        match mem_type {
            MemoryType::Rom | MemoryType::Ram => {
                let val = self.memory[addr32];
                Ok((val, false))
            }
            MemoryType::Vram => Ok((0, true)),
            MemoryType::Invalid => Err(MemoryError::InvalidAddress),
        }
    }

    pub fn register_ram(&mut self, start: u32, size: u32) {
        let start = start as usize;
        let end = min(start + size as usize, MEMORY_RANGE);
        self.memory[start..end].fill(0);
        self.memory_types[start..end].fill(MemoryType::Ram);
    }

    pub fn register_memory(&mut self, memory: &[u8], start: u32, is_rom: bool) {
        let start = start as usize;
        let end = min(start + memory.len(), MEMORY_RANGE);
        let len = end - start;
        self.memory[start..end].copy_from_slice(&memory[..len]);
        let mem_type = if is_rom {
            MemoryType::Rom
        } else {
            MemoryType::Ram
        };
        self.memory_types[start..end].fill(mem_type);
    }

    pub fn register_vram_range(&mut self, start: u32, len: u32) {
        let start = start as usize;
        let end = min(start + len as usize, MEMORY_RANGE);
        for item in self.memory_types.iter_mut().take(end).skip(start) {
            *item = MemoryType::Vram;
        }
    }

    #[cfg(debug_assertions)]
    pub fn dump_memory(&self) -> &[u8] {
        &*self.memory
    }
}
