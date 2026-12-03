// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/ports.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use crate::machine::chipset::pc98_sys::Pc98DipSw;
use std::collections::HashMap;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    Pc98PicRead,
    Pc98PicWrite,
    Pc98PitRead,
    Pc98PitWrite,
    Pc98DmacReadPort,
    Pc98DmacWritePort,
    Pc98DmacReadPage,
    Pc98DmacWritePage,
    Pc98DmacWriteBound,
    Pc98SysPortRead,
    Pc98SysPortWrite,
    Pc98PrinterRead,
    Pc98PrinterWrite,
    Pc98RtcWrite,
    Pc98NmiWrite,
    Pc98CpuCtrlRead,
    Pc98CpuCtrlWrite,
    Pc98DipSwRead,
    Pc98DipSwWrite,
    Pc98NecIoRead,
    Pc98NecIoWrite,
    Pc98ArticRead,
    Pc98ArticWrite,
    Pc98GdcRead,
    Pc98GdcWrite,
    Pc98GrcgRead,
    Pc98GrcgWrite,
    Pc98EgcWrite,
    Pc98CrtcWrite,
    Pc98CgRomRead,
    Pc98CgRomWrite,
    Pc98FdcRead,
    Pc98FdcWrite,
    Pc98KbdRead,
    Pc98KbdWrite,
    Pc98Sound86Read,
    Pc98Sound86Write,
    // --- PC-98 RS-232C stub (out of scope) ---
    Pc98Rs232cStubRead,
    Pc98Rs232cStubWrite,
}

pub type PortsPair = (Range<u16>, PortsCalleeId);

pub struct Ports {
    read8_ranges: Vec<PortsPair>,
    write8_ranges: Vec<PortsPair>,
    low_read8: [Option<PortsCalleeId>; 256],
    low_write8: [Option<PortsCalleeId>; 256],
    high_read8: HashMap<u16, PortsCalleeId>,
    high_write8: HashMap<u16, PortsCalleeId>,
    pc98_dipsw_enabled: bool,
}

impl Default for Ports {
    fn default() -> Self {
        Self::new()
    }
}

impl Ports {
    pub fn new() -> Ports {
        Ports {
            read8_ranges: Vec::new(),
            write8_ranges: Vec::new(),
            low_read8: [None; 256],
            low_write8: [None; 256],
            high_read8: HashMap::new(),
            high_write8: HashMap::new(),
            pc98_dipsw_enabled: false,
        }
    }

    pub fn clear(&mut self) {
        self.read8_ranges.clear();
        self.write8_ranges.clear();
        self.low_read8 = [None; 256];
        self.low_write8 = [None; 256];
        self.high_read8.clear();
        self.high_write8.clear();
        self.pc98_dipsw_enabled = false;
    }

    pub fn enable_pc98_dipsw(&mut self) {
        self.pc98_dipsw_enabled = true;
    }

    pub fn register_ranges(&mut self, read8_pair: PortsPair, write8_pair: Option<PortsPair>) {
        self.read8_ranges.push(read8_pair);
        if let Some(pair) = write8_pair {
            self.write8_ranges.push(pair);
        }
    }

    pub fn register_port(
        &mut self,
        portnum: u16,
        read_id: Option<PortsCalleeId>,
        write_id: Option<PortsCalleeId>,
    ) {
        if portnum < 256 {
            if let Some(id) = read_id {
                self.low_read8[portnum as usize] = Some(id);
            }
            if let Some(id) = write_id {
                self.low_write8[portnum as usize] = Some(id);
            }
        } else {
            if let Some(id) = read_id {
                self.high_read8.insert(portnum, id);
            }
            if let Some(id) = write_id {
                self.high_write8.insert(portnum, id);
            }
        }
    }

    pub fn register_ports(
        &mut self,
        ports: &[u16],
        read_id: Option<PortsCalleeId>,
        write_id: Option<PortsCalleeId>,
    ) {
        for &port in ports {
            self.register_port(port, read_id, write_id);
        }
    }

    pub fn callee_id_r8(&self, portnum: u16) -> Option<PortsCalleeId> {
        if portnum < 256 {
            if let Some(id) = self.low_read8[portnum as usize] {
                return Some(id);
            }
        } else if let Some(&id) = self.high_read8.get(&portnum) {
            return Some(id);
        } else if self.pc98_dipsw_enabled && Pc98DipSw::matches_port(portnum) {
            return Some(PortsCalleeId::Pc98DipSwRead);
        }
        for (range, id) in self.read8_ranges.iter() {
            if range.contains(&portnum) {
                return Some(*id);
            }
        }
        None
    }

    pub fn callee_id_w8(&self, portnum: u16) -> Option<PortsCalleeId> {
        if portnum < 256 {
            if let Some(id) = self.low_write8[portnum as usize] {
                return Some(id);
            }
        } else if let Some(&id) = self.high_write8.get(&portnum) {
            return Some(id);
        } else if self.pc98_dipsw_enabled && Pc98DipSw::matches_port(portnum) {
            return Some(PortsCalleeId::Pc98DipSwWrite);
        }
        for (range, id) in self.write8_ranges.iter() {
            if range.contains(&portnum) {
                return Some(*id);
            }
        }
        None
    }
}
