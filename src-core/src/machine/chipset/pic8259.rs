// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/chipset/i8259.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).
// PC-98 dual 8259A cascade wiring referenced from NP2 (`io/pic.c`).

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
        self.imr = 0;
        self.irr = 0;
        self.isr = 0;
        self.icw = [0; 5];
        self.int_offset = 8;
        self.icw_step = 5;
        self.read_mode = 0;
        self.priority_base = 0;
        self.special_mask_mode = false;
        self.poll_mode = false;
    }

    pub(crate) fn init_pc98_master(&mut self) {
        self.init();
        // NP2 def_master: ICW1=0x11, ICW2=0x08, ICW3=0x80 (slave on IR7), ICW4=0x1D
        self.icw = [0, 0x11, 0x08, 0x80, 0x1D];
        self.int_offset = 0x08;
        self.imr = 0x7D;
    }

    pub(crate) fn init_pc98_slave(&mut self) {
        self.init();
        // NP2 def_slave: ICW1=0x11, ICW2=0x10, ICW3=0x07 (cascade ID=7), ICW4=0x09
        self.icw = [0, 0x11, 0x10, 0x07, 0x09];
        self.int_offset = 0x10;
        self.imr = 0x71;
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
        let irq = self.highest_pending_irq()?;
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
        self.write_reg((portnum & 1) != 0, value);
    }

    pub fn read(&mut self, portnum: u16) -> u8 {
        self.read_reg((portnum & 1) != 0)
    }

    pub(crate) fn write_reg(&mut self, is_data: bool, value: u8) {
        if !is_data {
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

    pub(crate) fn read_reg(&mut self, is_data: bool) -> u8 {
        if !is_data {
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

#[derive(Debug, Default)]
pub struct DualPic8259 {
    master: Pic8259A,
    slave: Pic8259A,
}

impl DualPic8259 {
    pub const PC98_PORTS: &'static [u16] = &[0x00, 0x02, 0x08, 0x0A];

    pub fn new() -> Self {
        let mut pic = Self::default();
        pic.init();
        pic
    }

    pub fn init(&mut self) {
        self.master.init_pc98_master();
        self.slave.init_pc98_slave();
    }

    pub fn doirq(&mut self, irqnum: u8) {
        if irqnum < 8 {
            self.master.irr |= 1u8 << irqnum;
        } else if irqnum < 16 {
            self.slave.irr |= 1u8 << (irqnum - 8);
        }
    }

    pub fn clear_irq(&mut self, irqnum: u8) {
        if irqnum < 8 {
            self.master.irr &= !(1u8 << irqnum);
        } else if irqnum < 16 {
            self.slave.irr &= !(1u8 << (irqnum - 8));
        }
    }

    pub fn is_pending(&self, irqnum: u8) -> bool {
        if irqnum < 8 {
            self.master.is_pending(irqnum)
        } else if irqnum < 16 {
            self.slave.is_pending(irqnum - 8)
        } else {
            false
        }
    }

    pub fn is_in_service(&self, irqnum: u8) -> bool {
        if irqnum < 8 {
            self.master.is_in_service(irqnum)
        } else if irqnum < 16 {
            self.slave.is_in_service(irqnum - 8)
        } else {
            false
        }
    }

    pub fn write(&mut self, portnum: u16, value: u8) {
        let is_slave = (portnum & 0x08) != 0;
        let is_data = (portnum & 0x02) != 0;
        if is_slave {
            self.slave.write_reg(is_data, value);
        } else {
            self.master.write_reg(is_data, value);
        }
    }

    pub fn read(&mut self, portnum: u16) -> u8 {
        let is_slave = (portnum & 0x08) != 0;
        let is_data = (portnum & 0x02) != 0;
        if is_slave {
            self.slave.read_reg(is_data)
        } else {
            self.master.read_reg(is_data)
        }
    }

    pub fn nextintr(&mut self) -> Option<u8> {
        let sir = self.slave.irr & !self.slave.imr;
        let slave_irq_line = self.slave.icw[3] & 7;
        let slave_bit = 1u8 << slave_irq_line;

        let mut mir = self.master.irr;
        if sir != 0 {
            mir |= slave_bit;
        }
        mir &= !self.master.imr;
        if mir == 0 {
            return None;
        }

        let master_cand = if self.master.special_mask_mode {
            mir
        } else {
            mir | self.master.isr
        };

        let mut m_num = self.master.priority_base & 7;
        for _ in 0..8 {
            let bit = 1u8 << m_num;
            if (master_cand & bit) != 0 {
                if (self.master.icw[3] & bit) != 0 {
                    if sir == 0 {
                        return None;
                    }
                    let slave_cand = if self.slave.special_mask_mode {
                        sir
                    } else {
                        sir | self.slave.isr
                    };
                    let mut s_num = self.slave.priority_base & 7;
                    for _ in 0..8 {
                        let s_bit = 1u8 << s_num;
                        if (slave_cand & s_bit) != 0 {
                            if (self.slave.isr & s_bit) != 0 {
                                return None;
                            }
                            if (self.master.icw[4] & 0x02) == 0 {
                                self.master.isr |= slave_bit;
                            }
                            self.master.irr &= !slave_bit;
                            if (self.slave.icw[4] & 0x02) == 0 {
                                self.slave.isr |= s_bit;
                            }
                            self.slave.irr &= !s_bit;
                            return Some(self.slave.int_offset.wrapping_add(s_num));
                        }
                        s_num = (s_num + 1) & 7;
                    }
                    return None;
                }
                if (self.master.isr & bit) != 0 {
                    return None;
                }
                if (self.master.icw[4] & 0x02) == 0 {
                    self.master.isr |= bit;
                }
                self.master.irr &= !bit;
                return Some(self.master.int_offset.wrapping_add(m_num));
            }
            m_num = (m_num + 1) & 7;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pc98_dual_pic_master_and_slave_cascade() {
        let mut pic = DualPic8259::new();
        pic.write(0x00, 0x11); // Master ICW1 (cascade, ICW4 needed)
        pic.write(0x02, 0x08); // Master ICW2 (INT 08h-0Fh)
        pic.write(0x02, 0x80); // Master ICW3 (slave on IR7)
        pic.write(0x02, 0x1D); // Master ICW4
        pic.write(0x02, 0x00); // Master IMR: unmask all

        pic.write(0x08, 0x11); // Slave ICW1
        pic.write(0x0A, 0x10); // Slave ICW2 (INT 10h-17h)
        pic.write(0x0A, 0x07); // Slave ICW3 (cascade ID = 7)
        pic.write(0x0A, 0x09); // Slave ICW4
        pic.write(0x0A, 0x00); // Slave IMR: unmask all

        pic.doirq(0);
        assert_eq!(pic.nextintr(), Some(0x08));
        pic.doirq(1);
        assert_eq!(pic.nextintr(), None);
        pic.write(0x00, 0x20);
        assert_eq!(pic.nextintr(), Some(0x09));
        pic.write(0x00, 0x20);

        pic.doirq(11);
        assert_eq!(pic.nextintr(), Some(0x13));
        assert!(pic.is_in_service(7));
        assert!(pic.is_in_service(11));

        pic.write(0x08, 0x20);
        pic.write(0x00, 0x20);
        pic.doirq(12); // Sound IRQ12 -> INT 14h
        assert_eq!(pic.nextintr(), Some(0x14));
    }

    #[test]
    fn pc98_dual_pic_master_ir7_mask_blocks_slave() {
        let mut pic = DualPic8259::new();
        pic.write(0x02, 0x80);
        pic.write(0x0A, 0x00);
        pic.doirq(11);
        assert_eq!(pic.nextintr(), None);
        pic.write(0x02, 0x00);
        assert_eq!(pic.nextintr(), Some(0x13));
    }
}
