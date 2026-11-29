// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/chipset/i8237.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use crate::machine::{PortsCalleeId, PortsPair};

#[cfg(debug_assertions)]
#[allow(unused)]
use crate::types::LOGGING_ENABLED;
#[cfg(debug_assertions)]
#[allow(unused)]
use std::sync::atomic::Ordering;

const NUM_PORTS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DmaEvent {
    ReachedTc(u8),
    Masked(u8),
    Unmasked(u8),
}

pub type I8237PortRanges = [(PortsPair, PortsPair); 3];

#[derive(Debug, Default, Copy, Clone)]
struct I8237Channel {
    page: u32,
    addr: u32,
    reloadaddr: u32,
    addrinc: i8,
    count: u16,
    reloadcount: u16,
    autoinit: u8,
    masked: u8,
    dreq: u8,
    terminal: u8,
    is_16bit: u8,
}

impl I8237Channel {
    fn new(is_16bit: bool) -> I8237Channel {
        I8237Channel {
            addrinc: 1,
            is_16bit: u8::from(is_16bit),
            ..Default::default()
        }
    }
}

pub struct I8237A {
    chan: [I8237Channel; 8usize],
    flipflop: [u8; 2], // [0] = DMA1 (ch0-3), [1] = DMA2 (ch4-7)
    pending_events: Vec<DmaEvent>,
}

impl I8237A {
    pub fn new() -> I8237A {
        I8237A {
            chan: std::array::from_fn(|ch| I8237Channel::new(ch >= 5)),
            flipflop: [0; 2],
            pending_events: Vec::new(),
        }
    }

    pub fn port_ranges() -> I8237PortRanges {
        let start1: u16 = 0x00;
        let range1 = start1..(start1 + NUM_PORTS as u16);
        let start2: u16 = 0x81;
        let range2 = start2..(start2 + (NUM_PORTS - 1) as u16);
        let start3: u16 = 0xC0;
        let range3 = start3..(start3 + (NUM_PORTS * 2) as u16);
        [
            (
                (range1.clone(), PortsCalleeId::I8237ReadPort),
                (range1, PortsCalleeId::I8237WritePort),
            ),
            (
                (range2.clone(), PortsCalleeId::I8237ReadPage),
                (range2, PortsCalleeId::I8237WritePage),
            ),
            (
                (range3.clone(), PortsCalleeId::I8237ReadPort),
                (range3, PortsCalleeId::I8237WritePort),
            ),
        ]
    }

    pub fn is_channel_masked(&self, ch: u8) -> bool {
        let ch = ch as usize;
        if ch >= self.chan.len() {
            return true;
        }
        self.chan[ch].masked != 0
    }

    pub fn init(&mut self) {
        self.reset();
    }

    pub fn next_address(&mut self, ch: u8) -> (u32, bool) {
        let ch = ch as usize;
        if ch >= self.chan.len() {
            panic!("Illegal channel");
        }
        let byte_addr = if self.chan[ch].is_16bit != 0 {
            (self.chan[ch].page & 0xFFFE_0000) | ((self.chan[ch].addr & 0xFFFF) << 1)
        } else {
            self.chan[ch].page | (self.chan[ch].addr & 0xFFFF)
        };
        let inc = self.chan[ch].addrinc as i32;
        self.chan[ch].addr = ((self.chan[ch].addr as i32).wrapping_add(inc) & 0xFFFF) as u32;
        self.chan[ch].count = self.chan[ch].count.wrapping_sub(1);

        let is_last_transfer = if self.chan[ch].count == 0xFFFF {
            self.chan[ch].terminal = 1;
            self.pending_events.push(DmaEvent::ReachedTc(ch as u8));
            if self.chan[ch].autoinit != 0 {
                self.chan[ch].count = self.chan[ch].reloadcount;
                self.chan[ch].addr = self.chan[ch].reloadaddr;
            } else {
                self.chan[ch].masked = 1;
                self.pending_events.push(DmaEvent::Masked(ch as u8));
            }
            true
        } else {
            false
        };
        (byte_addr, is_last_transfer)
    }

    pub fn set_dreq(&mut self, ch: u8, active: bool) {
        let ch = ch as usize;
        if ch < self.chan.len() {
            self.chan[ch].dreq = if active { 1 } else { 0 };
        }
    }

    pub fn can_transfer(&self, ch: u8) -> bool {
        let ch = ch as usize;
        if ch >= self.chan.len() {
            return false;
        }
        let c = &self.chan[ch];
        c.dreq != 0 && c.masked == 0
    }

    fn reset(&mut self) {
        for ch in &mut self.chan {
            ch.masked = 1;
            ch.terminal = 0;
        }
        self.flipflop = [0; 2];
    }

    pub fn read_page(&mut self, addr: u16) -> u8 {
        let ch = match addr {
            0x87 => 0,
            0x83 => 1,
            0x81 => 2,
            0x82 => 3,
            0x8B => 5,
            0x89 => 6,
            0x8A => 7,
            _ => return 0xFF,
        };
        (self.chan[ch].page >> 16) as u8
    }

    pub fn write_page(&mut self, addr: u16, value: u8) {
        let ch: usize = match addr {
            0x87 => 0,
            0x83 => 1,
            0x81 => 2,
            0x82 => 3,
            0x8B => 5,
            0x89 => 6,
            0x8A => 7,
            _ => return,
        };
        self.chan[ch].page = (value as u32) << 16;
    }

    pub fn write_port(&mut self, portnum: u16, value: u8) {
        let ctrl = usize::from(portnum >= 0xC0);
        let ch_offset = ctrl * 4;
        let addr = if portnum >= 0xC0 {
            ((portnum - 0xC0) >> 1) & 0x0F
        } else {
            portnum & 0x0F
        };
        match addr {
            0..=7 => {
                let ch = ((addr >> 1) & 3) as usize + ch_offset;
                if addr & 0x01 != 0 {
                    if self.flipflop[ctrl] != 0 {
                        self.chan[ch].count = (self.chan[ch].count & 0x00FF) | (value as u16) << 8;
                    } else {
                        self.chan[ch].count = (self.chan[ch].count & 0xFF00) | value as u16;
                    }
                    self.chan[ch].reloadcount = self.chan[ch].count;
                } else {
                    if self.flipflop[ctrl] != 0 {
                        self.chan[ch].addr = (self.chan[ch].addr & 0x00FF) | (value as u32) << 8;
                    } else {
                        self.chan[ch].addr = (self.chan[ch].addr & 0xFF00) | (value as u32);
                    }
                    self.chan[ch].reloadaddr = self.chan[ch].addr;
                }
                self.clear_terminal_on_start(ch);
                self.flipflop[ctrl] ^= 1;
            }
            0x08 => {
                log::debug!(
                    "write_port() 0x08: DMA controller {} command register",
                    ctrl
                );
            }
            0x09 => {
                // DMA request register
                let ch = (value & 3) as usize + ch_offset;
                self.chan[ch].dreq = (value >> 2) & 1u8;
            }
            0x0A => {
                let ch = (value & 3) as usize + ch_offset;
                let old_masked = self.chan[ch].masked;
                self.chan[ch].masked = (value >> 2) & 1u8;
                if self.chan[ch].masked == 0 {
                    self.pending_events.push(DmaEvent::Unmasked(ch as u8));
                } else if old_masked == 0 {
                    self.pending_events.push(DmaEvent::Masked(ch as u8));
                }
            }
            0x0B => {
                let idx = (value & 3) as usize + ch_offset;
                self.chan[idx].autoinit = (value >> 4) & 1u8;
                self.chan[idx].addrinc = if value & 0x20 != 0 { -1 } else { 1 };
            }
            0x0C => {
                // Clear byte pointer flip-flop for this controller only
                self.flipflop[ctrl] = 0;
            }
            0x0D => {
                // Master Clear: reset only this controller's 4 channels and flip-flop
                for i in 0..4 {
                    let ch = ch_offset + i;
                    let was_unmasked = self.chan[ch].masked == 0;
                    self.chan[ch].masked = 1;
                    self.chan[ch].terminal = 0;
                    if was_unmasked {
                        self.pending_events.push(DmaEvent::Masked(ch as u8));
                    }
                }
                self.flipflop[ctrl] = 0;
            }
            0x0E => {
                // Clear Mask Register: unmask all 4 channels on this controller
                for i in 0..4 {
                    let ch = ch_offset + i;
                    if self.chan[ch].masked != 0 {
                        self.chan[ch].masked = 0;
                        self.pending_events.push(DmaEvent::Unmasked(ch as u8));
                    }
                }
            }
            0x0F => {
                // Write All Mask Register Bits
                for i in 0..4 {
                    let ch = ch_offset + i;
                    let old_masked = self.chan[ch].masked;
                    let new_masked = (value >> i) & 1u8;
                    self.chan[ch].masked = new_masked;
                    if new_masked == 0 && old_masked != 0 {
                        self.pending_events.push(DmaEvent::Unmasked(ch as u8));
                    } else if new_masked != 0 && old_masked == 0 {
                        self.pending_events.push(DmaEvent::Masked(ch as u8));
                    }
                }
            }
            _ => {}
        }
    }

    pub fn read_port(&mut self, portnum: u16) -> u8 {
        let mut ret: u8 = 0xFF;
        let ctrl = usize::from(portnum >= 0xC0);
        let ch_offset = ctrl * 4;
        let addr = if portnum >= 0xC0 {
            ((portnum - 0xC0) >> 1) & 0x0F
        } else {
            portnum & 0x0F
        };
        match addr {
            0..=7 => {
                let ch = ((addr >> 1) & 3) as usize + ch_offset;
                ret = if addr & 1 != 0 {
                    // count
                    if self.flipflop[ctrl] != 0 {
                        (self.chan[ch].count >> 8) as u8
                    } else {
                        self.chan[ch].count as u8
                    }
                } else {
                    // address
                    let word_addr = self.chan[ch].addr;
                    if self.flipflop[ctrl] != 0 {
                        (word_addr >> 8) as u8
                    } else {
                        word_addr as u8
                    }
                };
                self.flipflop[ctrl] ^= 1;
            }
            0x08 => {
                ret = 0u8;
                let base = ch_offset;
                for i in 0..4 {
                    ret |= (self.chan[base + i].terminal & 1) << i;
                    ret |= (self.chan[base + i].dreq & 1) << (i + 4);
                }
                for i in 0..4 {
                    self.chan[base + i].terminal = 0;
                }
            }
            _ => {}
        }
        ret
    }

    pub fn drain_events(&mut self) -> Vec<DmaEvent> {
        std::mem::take(&mut self.pending_events)
    }

    fn clear_terminal_on_start(&mut self, ch: usize) {
        self.chan[ch].terminal = 0;
    }
}
