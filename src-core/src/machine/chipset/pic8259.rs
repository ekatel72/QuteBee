// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/chipset/i8259.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use crate::machine::{PortsCalleeId, PortsPair};
#[allow(unused)]
#[cfg(debug_assertions)]
use crate::types::LOGGING_ENABLED;
#[allow(unused)]
#[cfg(debug_assertions)]
use std::sync::atomic::Ordering;

const NUM_PORTS: usize = 2;

#[derive(Debug, Default)]

pub struct Pic8259A {
    imr: u8,
    irr: u8,
    isr: u8,
    icw_step: u8,
    icw: [u8; 5usize],
    int_offset: u8,
    read_mode: u8,
    priority_base: u8,
    special_mask_mode: bool,
    poll_mode: bool,
}

impl Pic8259A {
    pub fn new() -> Pic8259A {
        Pic8259A::default()
    }

    pub fn port_ranges() -> (PortsPair, PortsPair) {
        let start: u16 = 0x20;
        let range = start..(start + NUM_PORTS as u16);
        let read8_pair: PortsPair = (range.clone(), PortsCalleeId::Pic8259Read);
        let write8_pair: PortsPair = (range, PortsCalleeId::Pic8259Write);
        (read8_pair, write8_pair)
    }

    pub fn init(&mut self) {
        self.int_offset = 8;
        self.icw_step = 5;
        self.priority_base = 0;
        self.special_mask_mode = false;
        self.poll_mode = false;
    }

    fn highest_pending_irq(&self) -> Option<u8> {
        let pending = self.irr & !self.imr;
        if pending == 0 {
            return None;
        }
        for offset in 0..8u8 {
            let irq = (self.priority_base + offset) & 7;
            let bit = 1u8 << irq;
            if (self.isr & bit) != 0 {
                if self.special_mask_mode {
                    continue;
                } else {
                    return None;
                }
            }
            if (pending & bit) != 0 {
                return Some(irq);
            }
        }
        None
    }

    fn highest_in_service_irq(&self) -> Option<u8> {
        if self.isr == 0 {
            return None;
        }
        for offset in 0..8u8 {
            let irq = (self.priority_base + offset) & 7;
            if (self.isr & (1u8 << irq)) != 0 {
                return Some(irq);
            }
        }
        None
    }

    pub fn nextintr(&mut self) -> Option<u8> {
        let irq = match self.highest_pending_irq() {
            Some(irq) => irq,
            None => {
                return None;
            }
        };
        let bit = 1u8 << irq;
        self.irr &= !bit;
        if (self.icw[4] & 0x02) == 0 {
            self.isr |= bit;
        }
        let vec = self.int_offset.wrapping_add(irq);
        Some(vec)
    }

    pub fn doirq(&mut self, irqnum: u8) {
        if irqnum >= 8 {
            log::warn!("PIC8259: IRQ {} ignored (>= 8, no slave PIC)", irqnum);
            return;
        }
        self.irr |= 1 << irqnum;
    }

    pub fn clear_irq(&mut self, irqnum: u8) {
        if irqnum >= 8 {
            return;
        }
        self.irr &= !(1 << irqnum);
    }

    pub fn is_pending(&self, irqnum: u8) -> bool {
        irqnum < 8 && (self.irr >> irqnum) & 1 != 0
    }

    pub fn is_in_service(&self, irqnum: u8) -> bool {
        irqnum < 8 && (self.isr >> irqnum) & 1 != 0
    }

    pub fn write(&mut self, portnum: u16, value: u8) {
        if (portnum & 1) == 0 {
            if (value & 0x10) != 0 {
                // ICW1
                self.imr = 0x00;
                self.irr = 0x00;
                self.isr = 0x00;
                self.icw[1] = value;
                self.icw[4] = 0x00;
                self.icw_step = 2;
                self.read_mode = 0;
                self.priority_base = 0;
                self.special_mask_mode = false;
                self.poll_mode = false;
            } else if (value & 0x08) == 0 {
                // OCW2
                match value & 0xE0 {
                    0x20 => {
                        if let Some(highest) = self.highest_in_service_irq() {
                            self.isr &= !(1 << highest);
                        }
                    }
                    0x60 => {
                        self.isr &= !(1 << (value & 0x07));
                    }
                    0xA0 => {
                        if let Some(highest) = self.highest_in_service_irq() {
                            self.isr &= !(1 << highest);
                            self.priority_base = (highest + 1) & 7;
                        }
                    }
                    0xC0 => {
                        self.priority_base = ((value & 0x07) + 1) & 7;
                    }
                    0xE0 => {
                        let lvl = value & 0x07;
                        self.isr &= !(1 << lvl);
                        self.priority_base = (lvl + 1) & 7;
                    }
                    _ => {}
                }
            } else {
                // OCW3
                if (value & 0x04) != 0 {
                    self.poll_mode = true;
                }
                if (value & 0x40) != 0 {
                    self.special_mask_mode = (value & 0x20) != 0;
                }
                if (value & 0x02) != 0 {
                    self.read_mode = value & 1;
                }
            }
            return;
        }
        match self.icw_step {
            2 => {
                self.icw[2] = value;
                self.int_offset = value & 0xF8;
                if (self.icw[1] & 0x02) != 0 {
                    self.icw_step = if (self.icw[1] & 0x01) != 0 { 4 } else { 5 };
                } else {
                    self.icw_step = 3;
                }
            }
            3 => {
                self.icw[3] = value;
                self.icw_step = if (self.icw[1] & 0x01) != 0 { 4 } else { 5 };
            }
            4 => {
                self.icw[4] = value;
                self.icw_step = 5;
            }
            5 => {
                self.imr = value;
            }
            _ => {}
        }
    }

    pub fn read(&mut self, portnum: u16) -> u8 {
        if (portnum & 1) == 0 {
            if self.poll_mode {
                self.poll_mode = false;
                if let Some(irq) = self.highest_pending_irq() {
                    let bit = 1u8 << irq;
                    self.irr &= !bit;
                    if (self.icw[4] & 0x02) == 0 {
                        self.isr |= bit;
                    }
                    return 0x80 | irq;
                }
                return 0x00;
            }
            if self.read_mode == 0 {
                self.irr
            } else {
                self.isr
            }
        } else {
            self.imr
        }
    }
}
