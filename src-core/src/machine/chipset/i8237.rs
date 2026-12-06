// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/chipset/i8237.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).
// PC-98 DMAC port/page mapping referenced from NP2 (`io/dmac.c`).

#[derive(Debug, Default, Copy, Clone)]
struct I8237Channel {
    page: u32,
    addr: u32,
    reloadaddr: u32,
    addrinc: i8,
    count: u16,
    reloadcount: u16,
    mode: u8,
    autoinit: u8,
    masked: u8,
    dreq: u8,
    terminal: u8,
}

impl I8237Channel {
    fn new() -> I8237Channel {
        I8237Channel {
            addrinc: 1,
            ..Default::default()
        }
    }
}

pub struct I8237A {
    chan: [I8237Channel; 4usize],
    flipflop: u8,
    bound: [u8; 4],
    dma_1mb_boundary: bool,
}

impl I8237A {
    pub const PC98_DMAC_PORTS: &'static [u16] = &[
        0x01, 0x03, 0x05, 0x07, 0x09, 0x0B, 0x0D, 0x0F, 0x11, 0x13, 0x15, 0x17, 0x19, 0x1B, 0x1D,
        0x1F,
    ];
    pub const PC98_PAGE_PORTS: &'static [u16] = &[0x21, 0x23, 0x25, 0x27];
    pub const PC98_BOUND_PORT: u16 = 0x29;

    pub fn new() -> I8237A {
        I8237A {
            chan: std::array::from_fn(|_| I8237Channel::new()),
            flipflop: 0,
            bound: [0; 4],
            dma_1mb_boundary: true,
        }
    }

    pub fn init(&mut self) {
        self.chan = std::array::from_fn(|_| I8237Channel::new());
        self.bound = [0; 4];
        self.dma_1mb_boundary = true;
        self.reset();
    }

    pub fn set_1mb_boundary(&mut self, enable_1mb: bool) {
        self.dma_1mb_boundary = enable_1mb;
    }

    #[cfg(test)]
    pub fn is_1mb_boundary(&self) -> bool {
        self.dma_1mb_boundary
    }

    pub fn next_address(&mut self, ch: u8) -> (u32, bool) {
        let ch = ch as usize;
        if ch >= self.chan.len() {
            panic!("Illegal DMA channel: {ch}");
        }
        let page_mask = if self.dma_1mb_boundary {
            0x0F_0000
        } else {
            0xFF_0000
        };
        let byte_addr = (self.chan[ch].page & page_mask) | (self.chan[ch].addr & 0xFFFF);
        let inc = self.chan[ch].addrinc as i32;
        self.chan[ch].addr = ((self.chan[ch].addr as i32).wrapping_add(inc) & 0xFFFF) as u32;
        self.chan[ch].count = self.chan[ch].count.wrapping_sub(1);

        let is_last_transfer = if self.chan[ch].count == 0xFFFF {
            self.chan[ch].terminal = 1;
            if self.chan[ch].autoinit != 0 {
                self.chan[ch].count = self.chan[ch].reloadcount;
                self.chan[ch].addr = self.chan[ch].reloadaddr;
            } else {
                self.chan[ch].masked = 1;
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
            self.chan[ch].dreq = u8::from(active);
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

    pub fn channel_mode(&self, ch: u8) -> u8 {
        let ch = ch as usize;
        if ch >= self.chan.len() {
            return 0;
        }
        self.chan[ch].mode
    }

    fn reset(&mut self) {
        for ch in &mut self.chan {
            ch.masked = 1;
            ch.terminal = 0;
        }
        self.flipflop = 0;
    }

    pub fn read_page(&self, addr: u16) -> u8 {
        let ch = match addr {
            0x21 => 1,
            0x23 => 2,
            0x25 => 3,
            0x27 => 0,
            _ => return 0xFF,
        };
        (self.chan[ch].page >> 16) as u8
    }

    pub fn write_page(&mut self, addr: u16, value: u8) {
        let ch = match addr {
            0x21 => 1,
            0x23 => 2,
            0x25 => 3,
            0x27 => 0,
            _ => return,
        };
        self.chan[ch].page = (value as u32) << 16;
    }

    pub fn write_bound(&mut self, value: u8) {
        self.bound[(value & 3) as usize] = value;
    }

    pub fn write_port(&mut self, portnum: u16, value: u8) {
        if (portnum & 1) == 0 {
            return;
        }
        let addr = ((portnum - 1) >> 1) & 0x0F;
        match addr {
            0..=7 => {
                let ch = ((addr >> 1) & 3) as usize;
                if addr & 0x01 != 0 {
                    if self.flipflop != 0 {
                        self.chan[ch].count =
                            (self.chan[ch].count & 0x00FF) | ((value as u16) << 8);
                    } else {
                        self.chan[ch].count = (self.chan[ch].count & 0xFF00) | value as u16;
                    }
                    self.chan[ch].reloadcount = self.chan[ch].count;
                } else {
                    if self.flipflop != 0 {
                        self.chan[ch].addr = (self.chan[ch].addr & 0x00FF) | ((value as u32) << 8);
                    } else {
                        self.chan[ch].addr = (self.chan[ch].addr & 0xFF00) | (value as u32);
                    }
                    self.chan[ch].reloadaddr = self.chan[ch].addr;
                }
                self.chan[ch].terminal = 0;
                self.flipflop ^= 1;
            }
            0x08 => {
                log::debug!("DMAC command register = {:#04X}", value);
            }
            0x09 => {
                let ch = (value & 3) as usize;
                self.chan[ch].dreq = (value >> 2) & 1u8;
            }
            0x0A => {
                let ch = (value & 3) as usize;
                self.chan[ch].masked = (value >> 2) & 1u8;
            }
            0x0B => {
                let idx = (value & 3) as usize;
                self.chan[idx].mode = value;
                self.chan[idx].autoinit = (value >> 4) & 1u8;
                self.chan[idx].addrinc = if value & 0x20 != 0 { -1 } else { 1 };
            }
            0x0C => {
                self.flipflop = 0;
            }
            0x0D => {
                self.reset();
            }
            0x0E => {
                for ch in &mut self.chan {
                    ch.masked = 0;
                }
            }
            0x0F => {
                for (i, ch) in self.chan.iter_mut().enumerate() {
                    ch.masked = (value >> i) & 1u8;
                }
            }
            _ => {}
        }
    }

    pub fn read_port(&mut self, portnum: u16) -> u8 {
        if (portnum & 1) == 0 {
            return 0xFF;
        }
        let addr = ((portnum - 1) >> 1) & 0x0F;
        let mut ret: u8 = 0xFF;
        match addr {
            0..=7 => {
                let ch = ((addr >> 1) & 3) as usize;
                ret = if addr & 1 != 0 {
                    if self.flipflop != 0 {
                        (self.chan[ch].count >> 8) as u8
                    } else {
                        self.chan[ch].count as u8
                    }
                } else if self.flipflop != 0 {
                    (self.chan[ch].addr >> 8) as u8
                } else {
                    self.chan[ch].addr as u8
                };
                self.flipflop ^= 1;
            }
            0x08 => {
                ret = 0u8;
                for (i, ch) in self.chan.iter().enumerate() {
                    ret |= (ch.terminal & 1) << i;
                    ret |= (ch.dreq & 1) << (i + 4);
                }
                for ch in &mut self.chan {
                    ch.terminal = 0;
                }
            }
            _ => {}
        }
        ret
    }

    #[cfg(debug_assertions)]
    pub fn debug_summary(&self) -> String {
        let mut s = format!("1mb_bound={} ff={}", self.dma_1mb_boundary, self.flipflop);
        for (i, ch) in self.chan.iter().enumerate() {
            s.push_str(&format!(
                " | ch{}(pg={:06X} addr={:04X} cnt={:04X} mode={:02X} mask={} dreq={} tc={})",
                i, ch.page, ch.addr, ch.count, ch.mode, ch.masked, ch.dreq, ch.terminal
            ));
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pc98_dmac_odd_ports_and_page_order() {
        let mut dma = I8237A::new();
        dma.init();

        // 0x21=ch1, 0x23=ch2, 0x25=ch3, 0x27=ch0
        dma.write_page(0x21, 0x01);
        dma.write_page(0x23, 0x02);
        dma.write_page(0x25, 0x03);
        dma.write_page(0x27, 0x04);
        assert_eq!(dma.read_page(0x21), 0x01);
        assert_eq!(dma.read_page(0x23), 0x02);
        assert_eq!(dma.read_page(0x25), 0x03);
        assert_eq!(dma.read_page(0x27), 0x04);

        // ch2 (1MB FDD): addr port=0x09, count port=0x0B, flipflop clear=0x19, mask=0x15
        dma.write_port(0x19, 0x00); // clear flip-flop
        dma.write_port(0x09, 0x34); // addr lo
        dma.write_port(0x09, 0x12); // addr hi -> 0x1234
        dma.write_port(0x0B, 0x01); // count lo
        dma.write_port(0x0B, 0x00); // count hi -> 2 bytes (count=1)
        dma.write_port(0x15, 0x02); // unmask ch2
        dma.set_dreq(2, true);
        assert!(dma.can_transfer(2));

        let (addr0, last0) = dma.next_address(2);
        assert_eq!(addr0, 0x21234);
        assert!(!last0);
        let (addr1, last1) = dma.next_address(2);
        assert_eq!(addr1, 0x21235);
        assert!(last1);
    }

    #[test]
    fn pc98_dmac_24bit_page_mode_controlled_by_port_0439() {
        let mut dma = I8237A::new();
        dma.init();
        dma.write_page(0x27, 0x15); // ch0 page = 0x15 (0x150000)
        dma.write_port(0x19, 0x00);
        dma.write_port(0x01, 0x34);
        dma.write_port(0x01, 0x12);
        dma.write_port(0x03, 0x03);
        dma.write_port(0x03, 0x00);

        // Default: 1MB boundary mode (0x0439 bit2 = 1) masks page to 0x05
        assert!(dma.is_1mb_boundary());
        let (addr_1m, _) = dma.next_address(0);
        assert_eq!(addr_1m, 0x05_1234);

        // 16MB 24-bit mode (0x0439 bit2 = 0) exposes full 0x15 page
        dma.set_1mb_boundary(false);
        let (addr_24, _) = dma.next_address(0);
        assert_eq!(addr_24, 0x15_1235);
    }
}
