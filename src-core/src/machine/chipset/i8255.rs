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
