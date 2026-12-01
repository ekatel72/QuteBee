// SPDX-License-Identifier: GPL-2.0-or-later
//
// PC-9801 system control I/O (NMI, CPU control, DIPSW, NEC 0x0439/0x043D, ARTIC)
// and minimal P3 stubs (GDC/KBD/RS-232C/FDC) so ITF POST advances cleanly.
// Behavior referenced from NP2 (`io/nmiio.c`, `cpuio.c`, `dipsw.c`, `necio.c`, `artic.c`).

pub const PC98_DEFAULT_DIPSW: [u8; 3] = [0x3E, 0xE3, 0x7B];

#[inline]
fn has_even_parity(v: u8) -> bool {
    (v.count_ones() & 1) == 0
}

#[derive(Debug, Default, Clone)]
pub struct Pc98Nmi {
    pub enabled: bool,
}

impl Pc98Nmi {
    pub const PC98_PORTS: &'static [u16] = &[0x50, 0x52];

    pub fn reset(&mut self) {
        self.enabled = false;
    }

    pub fn write(&mut self, portnum: u16, _value: u8) {
        match portnum & 0x02 {
            0x00 => self.enabled = false, // 0x50
            _ => self.enabled = true,     // 0x52
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct Pc98CpuCtrl {
    pub a20_enabled: bool,
    reset_requested: bool,
}

impl Pc98CpuCtrl {
    pub const PC98_PORTS: &'static [u16] = &[0xF0, 0xF2];

    pub fn reset(&mut self) {
        self.a20_enabled = false;
        self.reset_requested = false;
    }

    pub fn read(&self, portnum: u16) -> u8 {
        match portnum & 0x02 {
            0x00 => 0x00,                                         // 0xF0
            _ => 0xFFu8.wrapping_sub(u8::from(self.a20_enabled)), // 0xF2: A20 OFF=0xFF, ON=0xFE
        }
    }

    pub fn write(&mut self, portnum: u16, _value: u8) {
        match portnum & 0x02 {
            0x00 => {
                self.a20_enabled = false;
                self.reset_requested = true;
            }
            _ => {
                self.a20_enabled = true;
            }
        }
    }

    pub fn take_reset_request(&mut self) -> bool {
        std::mem::take(&mut self.reset_requested)
    }
}

#[derive(Debug, Clone)]
pub struct Pc98DipSw {
    pub sw: [u8; 3],
    pub beep_vol: u8,
}

impl Default for Pc98DipSw {
    fn default() -> Self {
        Self::new(PC98_DEFAULT_DIPSW)
    }
}

impl Pc98DipSw {
    pub fn new(sw: [u8; 3]) -> Self {
        Self { sw, beep_vol: 3 }
    }

    pub fn matches_port(portnum: u16) -> bool {
        (portnum & 0xF0FF) == 0x801E
    }

    pub fn read(&self, portnum: u16) -> u8 {
        match portnum & 0x0F00 {
            0x0400 => {
                let mut ret = self.sw[0] & 0xFC;
                if has_even_parity(ret) {
                    ret |= 0x01;
                }
                ret
            }
            0x0500 => {
                let mut ret = self.sw[1] & 0xEF;
                if has_even_parity(ret) {
                    ret |= 0x10;
                }
                ret
            }
            0x0600 => {
                let mut ret = self.sw[2] & 0x7F;
                if has_even_parity(ret) {
                    ret |= 0x80;
                }
                ret
            }
            0x0700 => {
                let mut ret = ((self.sw[1] & 0x10) << 1) | ((self.beep_vol & 0x03) << 2);
                if has_even_parity(ret) {
                    ret |= 0x80;
                }
                ret
            }
            0x0E00 => {
                let mut ret = (self.sw[2] & 0x80) >> 3;
                if has_even_parity(ret) {
                    ret |= 0x80;
                }
                ret
            }
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, portnum: u16, value: u8) {
        if has_even_parity(value) {
            return;
        }
        match portnum & 0x0F00 {
            0x0400 => {
                self.sw[0] = (self.sw[0] & !0xFC) | (value & 0xFC);
            }
            0x0500 => {
                self.sw[1] = (self.sw[1] & !0xEF) | (value & 0xEF);
            }
            0x0600 => {
                self.sw[2] = (self.sw[2] & !0x7F) | (value & 0x7F);
            }
            0x0700 => {
                let b4 = (value & 0x20) >> 1;
                self.sw[1] = (self.sw[1] & !0x10) | b4;
                self.beep_vol = (value >> 2) & 0x03;
            }
            0x0E00 => {
                let b7 = (value & 0x10) << 3;
                self.sw[2] = (self.sw[2] & !0x80) | b7;
            }
            _ => {}
        }
    }
}

#[derive(Debug, Clone)]
pub struct Pc98NecIo {
    pub port0439: u8,
    pub itf_bank: bool,
}

impl Default for Pc98NecIo {
    fn default() -> Self {
        Self::new()
    }
}

impl Pc98NecIo {
    pub const PC98_PORTS: &'static [u16] = &[0x0439, 0x043D];

    pub fn new() -> Self {
        Self {
            port0439: 0xFF,
            itf_bank: true,
        }
    }

    pub fn reset(&mut self) {
        self.port0439 = 0xFF;
        self.itf_bank = true;
    }

    pub fn read(&self, portnum: u16) -> u8 {
        match portnum {
            0x0439 => self.port0439,
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, portnum: u16, value: u8) -> Option<bool> {
        match portnum {
            0x0439 => {
                self.port0439 = value;
                None
            }
            0x043D => match value {
                0x10 => {
                    self.itf_bank = true;
                    Some(true)
                }
                0x12 => {
                    self.itf_bank = false;
                    Some(false)
                }
                _ => None,
            },
            _ => None,
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct Pc98Artic;

impl Pc98Artic {
    pub const PC98_PORTS: &'static [u16] = &[0x5C, 0x5D, 0x5E, 0x5F];
    const ARTIC_HZ: f64 = 307_200.0;

    fn counter(cpu_cycles: u64, cpu_freq: u64) -> u32 {
        if cpu_freq == 0 {
            return 0;
        }
        ((cpu_cycles as f64 * Self::ARTIC_HZ) / cpu_freq as f64) as u32
    }

    pub fn read(&self, portnum: u16, cpu_cycles: u64, cpu_freq: u64) -> u8 {
        let cnt = Self::counter(cpu_cycles, cpu_freq);
        match portnum {
            0x5C => cnt as u8,
            0x5D | 0x5E => (cnt >> 8) as u8,
            0x5F => (cnt >> 16) as u8,
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, _portnum: u16, _value: u8) {}
}

/// P3 Temporary Stub Group (To be replaced by actual modules at P4 GDC / P5 FDC / P6 KBD).
/// This module retains only the minimum state necessary for the ITF POST polling to complete without hanging.
#[derive(Debug, Clone)]
pub struct Pc98P3Stubs {
    pub mode_ff1: u8,
    pub mode_ff2: u8,
    vsync_phase: u8,
    vsync_irq_armed: bool,
    kbd_cmd: u8,
    rs232c_status: u8,
    fdc_ctrl_be: u8,
}

impl Default for Pc98P3Stubs {
    fn default() -> Self {
        Self::new()
    }
}

impl Pc98P3Stubs {
    pub const GDC_STUB_PORTS: &'static [u16] = &[
        0x60, 0x62, 0x64, 0x68, 0x6A, 0x6C, 0x6E, 0xA0, 0xA2, 0xA4, 0xA6,
    ];
    pub const KBD_STUB_PORTS: &'static [u16] = &[0x41, 0x43];
    pub const RS232C_STUB_PORTS: &'static [u16] = &[0x30, 0x32];
    pub const FDC_STUB_PORTS: &'static [u16] = &[0x90, 0x92, 0x94, 0xBE, 0xC8, 0xCA, 0xCC];

    pub fn new() -> Self {
        Self {
            mode_ff1: 0x98,
            mode_ff2: 0x00,
            vsync_phase: 0,
            vsync_irq_armed: false,
            kbd_cmd: 0,
            rs232c_status: 0x05, // TxRDY | TxE
            fdc_ctrl_be: 0xFB,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    pub fn is_vsync(&self) -> bool {
        self.vsync_phase == 0
    }

    pub fn analog_16color(&self) -> bool {
        (self.mode_ff2 & 0x01) != 0
    }

    pub fn rs232c_stat(&self) -> u8 {
        0xF0
    }

    pub fn tick_vsync(&mut self) -> bool {
        self.vsync_phase = (self.vsync_phase + 1) % 10;
        if self.vsync_phase == 0 && self.vsync_irq_armed {
            self.vsync_irq_armed = false;
            return true;
        }
        false
    }

    pub fn read_gdc(&self, portnum: u16) -> u8 {
        match portnum {
            0x60 | 0xA0 => 0x84 | if self.is_vsync() { 0x20 } else { 0x00 },
            0x62 | 0xA2 => 0x00,
            _ => 0xFF,
        }
    }

    pub fn write_gdc(&mut self, portnum: u16, value: u8) -> Option<bool> {
        match portnum {
            0x64 => {
                self.vsync_irq_armed = true;
                None
            }
            0x68 => {
                let bit = 1u8 << ((value >> 1) & 0x07);
                if (value & 0x01) != 0 {
                    self.mode_ff1 |= bit;
                } else {
                    self.mode_ff1 &= !bit;
                }
                None
            }
            0x6A => {
                let bit = 1u8 << ((value >> 1) & 0x07);
                if (value & 0x01) != 0 {
                    self.mode_ff2 |= bit;
                } else {
                    self.mode_ff2 &= !bit;
                }
                Some(self.analog_16color())
            }
            _ => None,
        }
    }

    pub fn read_kbd(&self, portnum: u16) -> u8 {
        match portnum {
            0x41 => 0xFF,
            0x43 => 0x85,
            _ => 0xFF,
        }
    }

    pub fn write_kbd(&mut self, portnum: u16, value: u8) {
        if portnum == 0x43 {
            self.kbd_cmd = value;
        }
    }

    pub fn read_rs232c(&self, portnum: u16) -> u8 {
        match portnum {
            0x30 => 0xFF,
            0x32 => self.rs232c_status,
            _ => 0xFF,
        }
    }

    pub fn write_rs232c(&mut self, _portnum: u16, _value: u8) {}

    pub fn read_fdc(&self, portnum: u16) -> u8 {
        match portnum {
            0x90 | 0xC8 => 0x80,
            0x92 | 0xCA => 0x00,
            0x94 => 0x44,
            0xCC => 0x74,
            0xBE => self.fdc_ctrl_be,
            _ => 0xFF,
        }
    }

    pub fn write_fdc(&mut self, portnum: u16, value: u8) {
        if portnum == 0xBE {
            self.fdc_ctrl_be = (value & 0x03) | 0xF8;
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct Pc98SystemIo {
    pub nmi: Pc98Nmi,
    pub cpu_ctrl: Pc98CpuCtrl,
    pub dipsw: Pc98DipSw,
    pub necio: Pc98NecIo,
    pub artic: Pc98Artic,
    pub stubs: Pc98P3Stubs,
}

impl Pc98SystemIo {
    pub fn new(dipsw: [u8; 3]) -> Self {
        Self {
            nmi: Pc98Nmi::default(),
            cpu_ctrl: Pc98CpuCtrl::default(),
            dipsw: Pc98DipSw::new(dipsw),
            necio: Pc98NecIo::new(),
            artic: Pc98Artic,
            stubs: Pc98P3Stubs::new(),
        }
    }

    pub fn reset(&mut self, dipsw: [u8; 3]) {
        self.nmi.reset();
        self.cpu_ctrl.reset();
        self.dipsw = Pc98DipSw::new(dipsw);
        self.necio.reset();
        self.stubs.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pc98_dipsw_parity_and_defaults() {
        let mut dip = Pc98DipSw::default();
        assert_eq!(dip.sw, [0x3E, 0xE3, 0x7B]);
        assert!(!has_even_parity(dip.read(0x841E)));
        assert!(!has_even_parity(dip.read(0x851E)));
        assert!(!has_even_parity(dip.read(0x861E)));

        dip.write(0x841E, 0x00);
        assert_eq!(dip.sw[0], 0x3E);
        dip.write(0x841E, 0x04);
        assert_eq!(dip.sw[0], (0x3E & 0x03) | 0x04);
    }

    #[test]
    fn pc98_necio_bank_switch_and_cpu_ctrl() {
        let mut nec = Pc98NecIo::new();
        assert!(nec.itf_bank);
        assert_eq!(nec.write(0x043D, 0x12), Some(false));
        assert!(!nec.itf_bank);
        assert_eq!(nec.write(0x043D, 0x10), Some(true));
        assert!(nec.itf_bank);

        let mut cpu = Pc98CpuCtrl::default();
        assert_eq!(cpu.read(0xF2), 0xFF);
        cpu.write(0xF2, 0x00);
        assert_eq!(cpu.read(0xF2), 0xFE);
        cpu.write(0xF0, 0x00);
        assert_eq!(cpu.read(0xF2), 0xFF);
        assert!(cpu.take_reset_request());
        assert!(!cpu.take_reset_request());
    }

    #[test]
    fn pc98_gdc_stub_vsync_and_analog_mode() {
        let mut stubs = Pc98P3Stubs::new();
        assert_eq!(stubs.read_gdc(0x60) & 0xA4, 0xA4);
        assert!(!stubs.tick_vsync()); // phase 1 -> VSYNC=0
        assert_eq!(stubs.read_gdc(0x60) & 0x20, 0x00);

        stubs.write_gdc(0x64, 0x00);
        let mut fired = false;
        for _ in 0..9 {
            if stubs.tick_vsync() {
                fired = true;
            }
        }
        assert!(fired, "VSYNC IRQ2 should fire on next rising edge");

        assert_eq!(stubs.write_gdc(0x6A, 0x01), Some(true));
        assert!(stubs.analog_16color());
        assert_eq!(stubs.write_gdc(0x6A, 0x00), Some(false));
        assert!(!stubs.analog_16color());
    }
}
