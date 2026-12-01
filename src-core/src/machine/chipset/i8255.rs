// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/chipset/i8255.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use crate::machine::{PortsCalleeId, PortsPair, Timing};
use crate::types::{Timer, TimerCalleeId};

const NUM_PORTS: usize = 6;

pub(crate) enum I8255Response {
    SetScancode(u8),
    PcSpeakerGate(PcSpeakerGateRequest),
}

pub(crate) struct PcSpeakerGateRequest {
    pub use_timer2: bool,
    pub direct_gate: u8,
}

#[derive(Debug, Default)]
pub struct I8255 {
    sw2: u8,
    port_b: u8,
    port_c: u8,
}

impl I8255 {
    pub fn new() -> I8255 {
        I8255::default()
    }

    pub fn port_ranges() -> (PortsPair, PortsPair) {
        let start: u16 = 0x60;
        let range = start..(start + NUM_PORTS as u16);
        let read8_pair: PortsPair = (range.clone(), PortsCalleeId::I8255ReadPort);
        let write8_pair: PortsPair = (range, PortsCalleeId::I8255WritePort);
        (read8_pair, write8_pair)
    }

    pub fn init(&mut self, timing: &mut Timing) {
        self.sw2 = 0x46;
        let timer = Timer {
            interval: 66667,
            previous: 0,
            callee_id: TimerCalleeId::I8255,
            enabled: true,
            hz: 0,
        };
        timing.add_timer(timer);
    }

    pub fn tick(&mut self) {
        //simulate DRAM refresh toggle, many BIOSes require this...
        self.port_b ^= 0x10;
    }

    pub fn read_port(&mut self, portnum: u16, pit2_out: bool) -> Option<u8> {
        match portnum & 7 {
            0 => return None,
            1 => {
                // PORT B read: bit4 = refresh toggle (kept in the port_b latch),
                // bit5 = OUT2 (PIT ch2 output), synthesized from the PIT state
                let mut value = self.port_b & !0x20;
                if pit2_out {
                    value |= 0x20;
                }
                return Some(value);
            }
            2 => {
                let upper = self.port_c & 0xF0;
                let lower = if (self.port_b & 8) != 0 {
                    self.sw2 >> 4
                } else {
                    self.sw2 & 0x0F
                };
                return Some(upper | (lower & 0x0F));
            }
            _ => {}
        }
        Some(0xFF)
    }

    pub fn write_port(&mut self, portnum: u16, value: u8) -> Vec<I8255Response> {
        match portnum & 7 {
            0 => vec![I8255Response::SetScancode(0xAA)],
            1 => {
                let mut res = vec![];
                let port_b = self.port_b;
                let use_timer2 = value & 0x01 != 0;
                let direct_gate = (value >> 1) & 1;
                res.push(I8255Response::PcSpeakerGate(PcSpeakerGateRequest {
                    use_timer2,
                    direct_gate,
                }));
                if (value & 0x40 != 0) && (port_b & 0x40) == 0 {
                    res.push(I8255Response::SetScancode(0xAA));
                }
                self.port_b = (value & 0xEF) | (port_b & 0x10);
                res
            }
            2 => {
                // Only the upper nibble (4 bits) is outputted; the lower nibble (4 bits) is ignored.
                self.port_c = (self.port_c & 0x0F) | (value & 0xF0);
                vec![]
            }
            3 => {
                if (value & 0x80) == 0 {
                    // BSR command (bit set/reset)
                    let bit_num = (value >> 1) & 0x07;
                    let mask = 1u8 << bit_num;
                    if (value & 0x01) != 0 {
                        self.port_c |= mask;
                    } else {
                        self.port_c &= !mask;
                    }
                }
                vec![]
            }
            _ => vec![],
        }
    }

    pub fn keyboard_disabled(&self) -> bool {
        (self.port_b & 0x80) != 0
    }
}

#[derive(Debug, Clone)]
pub struct Pc98SysPort8255 {
    port_c: u8,
}

impl Default for Pc98SysPort8255 {
    fn default() -> Self {
        Self::new()
    }
}

impl Pc98SysPort8255 {
    pub const PC98_PORTS: &'static [u16] = &[0x31, 0x33, 0x35, 0x37];

    pub fn new() -> Self {
        Self { port_c: 0xF9 }
    }

    pub fn reset(&mut self) {
        self.port_c = 0xF9;
    }

    #[allow(unused)]
    pub fn port_c(&self) -> u8 {
        self.port_c
    }

    #[allow(unused)]
    pub fn beep_muted(&self) -> bool {
        (self.port_c & 0x08) != 0
    }

    pub fn read_port(&self, portnum: u16, dipsw: &[u8; 3], rtc_cdat: u8, rs232c_stat: u8) -> u8 {
        match (portnum >> 1) & 3 {
            // 0x31: Port A (DIPSW2)
            0 => dipsw[1],
            // 0x33: Port B (bit0=RTC CDAT, bit3=DIPSW1-1反転, bit4-7=RS-232C)
            1 => {
                let sw1_b0_inv = ((!dipsw[0]) & 0x01) << 3;
                sw1_b0_inv | (rs232c_stat & 0xF0) | (rtc_cdat & 0x01)
            }
            // 0x35: Port C
            2 => self.port_c,
            _ => 0xFF,
        }
    }

    pub fn write_port(&mut self, portnum: u16, value: u8) {
        match (portnum >> 1) & 3 {
            // 0x35: Port C direct write
            2 => {
                self.port_c = value;
            }
            // 0x37: Control Word
            3 => {
                if (value & 0x80) == 0 {
                    let bit = 1u8 << ((value >> 1) & 0x07);
                    if (value & 0x01) != 0 {
                        self.port_c |= bit;
                    } else {
                        self.port_c &= !bit;
                    }
                }
            }
            _ => {}
        }
    }
}

#[derive(Debug, Clone)]
pub struct Pc98Printer8255 {
    data_latch: u8,
    port_c: u8,
    is_8mhz: bool,
    is_v30: bool,
}

impl Default for Pc98Printer8255 {
    fn default() -> Self {
        Self::new()
    }
}

impl Pc98Printer8255 {
    pub const PC98_PORTS: &'static [u16] = &[0x40, 0x42, 0x44, 0x46];

    pub fn new() -> Self {
        Self {
            data_latch: 0,
            port_c: 0,
            is_8mhz: false, // V30 10MHz (5/10MHz)
            is_v30: true,   // NEC V30
        }
    }

    pub fn reset(&mut self) {
        self.data_latch = 0;
        self.port_c = 0;
    }

    pub fn read_port(&self, portnum: u16, dipsw: &[u8; 3]) -> u8 {
        match (portnum >> 1) & 3 {
            // 0x40: Port A
            0 => self.data_latch,
            // 0x42: Port B  — NP2 `prt_i42`
            1 => {
                let mut ret = 0x84u8;
                if self.is_8mhz {
                    ret |= 0x20;
                }
                if (dipsw[0] & 0x04) != 0 {
                    ret |= 0x10;
                }
                if (dipsw[0] & 0x80) != 0 {
                    ret |= 0x08;
                }
                if self.is_v30 {
                    ret |= 0x02;
                }
                ret
            }
            // 0x44: Port C
            2 => self.port_c,
            _ => 0xFF,
        }
    }

    pub fn write_port(&mut self, portnum: u16, value: u8) {
        match (portnum >> 1) & 3 {
            0 => self.data_latch = value,
            2 => self.port_c = value,
            3 => {
                if (value & 0x80) == 0 {
                    let bit = 1u8 << ((value >> 1) & 0x07);
                    if (value & 0x01) != 0 {
                        self.port_c |= bit;
                    } else {
                        self.port_c &= !bit;
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod pc98_tests {
    use super::*;

    #[test]
    fn pc98_sysport_reset_bsr_and_reads() {
        let mut sys = Pc98SysPort8255::new();
        let dipsw = [0x3E, 0xE3, 0x7B];

        assert_eq!(sys.read_port(0x31, &dipsw, 0, 0xF0), 0xE3);
        assert_eq!(sys.read_port(0x35, &dipsw, 0, 0xF0), 0xF9);
        assert!(sys.beep_muted());

        assert_eq!(sys.read_port(0x33, &dipsw, 1, 0xF0), 0xF9);
        assert_eq!(sys.read_port(0x33, &dipsw, 0, 0xF0), 0xF8);

        sys.write_port(0x37, 0x06);
        assert!(!sys.beep_muted());
        sys.write_port(0x37, 0x0A);
        assert_eq!(sys.read_port(0x35, &dipsw, 0, 0xF0), 0xD1);
    }

    #[test]
    fn pc98_printer_port42_returns_v30_10mhz_id() {
        let prt = Pc98Printer8255::new();
        let dipsw = [0x3E, 0xE3, 0x7B];
        assert_eq!(prt.read_port(0x42, &dipsw), 0x96);
    }
}
