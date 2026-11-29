// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/ports.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use std::ops::Range;

#[derive(Clone, Copy, Debug)]
pub enum PortsCalleeId {
    PostRead,
    PostWrite,
    I8237ReadPort,
    I8237ReadPage,
    I8237WritePort,
    I8237WritePage,
    Pit8253Read,
    Pit8253Write,
    I8255ReadPort,
    I8255WritePort,
    Pic8259Read,
    Pic8259Write,
    UartReadPort,
    UartWritePort,
    BlasterRead1,
    BlasterWrite1,
    BlasterRead2,
    BlasterWrite2,
    Mpu401Read,
    Mpu401Write,
    AdlibRead,
    AdlibWrite,
    SbOpl2Read,
    SbOpl2Write,
    SbOpl3Read,
    SbOpl3Write,
    RtcRead,
    VgaReadPort,
    VgaWritePort,
}

pub type PortsPair = (Range<u16>, PortsCalleeId);
pub struct Ports {
    read8_ranges: Vec<PortsPair>,
    write8_ranges: Vec<PortsPair>,
}

impl Ports {
    pub fn new() -> Ports {
        Ports {
            read8_ranges: Vec::new(),
            write8_ranges: Vec::new(),
        }
    }

    pub fn register_ranges(&mut self, read8_pair: PortsPair, write8_pair: Option<PortsPair>) {
        self.read8_ranges.push(read8_pair);
        if let Some(pair) = write8_pair {
            self.write8_ranges.push(pair);
        }
    }

    pub fn callee_id_r8(&self, portnum: u16) -> Option<PortsCalleeId> {
        for (range, id) in self.read8_ranges.iter() {
            if range.contains(&portnum) {
                return Some(*id);
            }
        }
        None
    }

    pub fn callee_id_w8(&self, portnum: u16) -> Option<PortsCalleeId> {
        for (range, id) in self.write8_ranges.iter() {
            if range.contains(&portnum) {
                return Some(*id);
            }
        }
        None
    }
}
