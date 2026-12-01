// SPDX-License-Identifier: GPL-2.0-or-later
//
// NEC uPD4990A RTC emulation for PC-9801.
// Behavior referenced from NP2 (`io/upd4990.c`, `calendar.c`).

use chrono::{Datelike, Local, Timelike};

const UPD4990_REGLEN: usize = 8;

#[derive(Debug, Clone)]
pub struct Upd4990 {
    last: u8,
    serial: u8,
    parallel: u8,
    reg: [u8; UPD4990_REGLEN],
    pos: usize,
    cdat: u8,
    regsft: bool,
}

impl Default for Upd4990 {
    fn default() -> Self {
        Self::new()
    }
}

impl Upd4990 {
    pub const PC98_PORT: u16 = 0x20;

    pub fn new() -> Self {
        Self {
            last: 0,
            serial: 0,
            parallel: 0,
            reg: [0; UPD4990_REGLEN],
            pos: 0,
            cdat: 0,
            regsft: false,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    pub fn cdat(&self) -> u8 {
        self.cdat & 0x01
    }

    pub fn write_port(&mut self, value: u8) {
        let changed = value ^ self.last;
        self.last = value;

        if (value & 0x08) != 0 {
            if (changed & 0x08) != 0 {
                let mut cmd = self.parallel;
                if cmd == 7 {
                    cmd = self.serial & 0x0F;
                }
                self.execute_command(cmd);
            }
        } else if (value & 0x10) != 0 {
            if (changed & 0x10) != 0 {
                if self.parallel == 7 {
                    self.serial >>= 1;
                }
                if self.regsft && self.pos > 0 {
                    self.pos -= 1;
                }
                let byte_idx = self.pos / 8;
                let bit_shift = (!self.pos) & 7;
                self.cdat = (self.reg[byte_idx] >> bit_shift) & 1;
            }
        } else {
            self.parallel = value & 0x07;
            if self.parallel == 7 {
                self.serial &= 0x0F;
                self.serial |= (value >> 1) & 0x10;
            }
            let byte_idx = self.pos / 8;
            let mask = 0x80u8 >> (self.pos & 7);
            if (value & 0x20) != 0 {
                self.reg[byte_idx] |= mask;
            } else {
                self.reg[byte_idx] &= !mask;
            }
        }
    }

    fn execute_command(&mut self, cmd: u8) {
        match cmd {
            // 0x00: Register Hold
            0x00 => {
                self.regsft = false;
            }
            // 0x01: Register Shift
            0x01 => {
                self.regsft = true;
                self.pos = (UPD4990_REGLEN * 8) - 1;
                self.cdat = self.reg[UPD4990_REGLEN - 1] & 1;
            }
            // 0x02: Time Set / Counter Hold
            0x02 => {
                self.regsft = false;
            }
            // 0x03: Time Read
            0x03 => {
                self.regsft = false;
                self.reg = [0; UPD4990_REGLEN];
                let bcd = Self::host_time_bcd();
                self.reg[UPD4990_REGLEN - 6..UPD4990_REGLEN].copy_from_slice(&bcd);
                self.cdat = self.reg[UPD4990_REGLEN - 1] & 1;
                // NP2 Compatible: Identification Byte for uPD4990A
                self.reg[UPD4990_REGLEN - 7] = 0x01;
            }
            _ => {}
        }
    }

    fn host_time_bcd() -> [u8; 6] {
        let now = Local::now();
        let year = now.year().rem_euclid(100) as u32;
        let month = now.month(); // 1..=12
        let weekday = now.weekday().num_days_from_sunday(); // 0=Sun..6=Sat
        let day = now.day();
        let hour = now.hour();
        let minute = now.minute();
        let second = now.second();
        [
            Self::to_bcd(year),
            (((month & 0x0F) << 4) | (weekday & 0x0F)) as u8,
            Self::to_bcd(day),
            Self::to_bcd(hour),
            Self::to_bcd(minute),
            Self::to_bcd(second),
        ]
    }

    #[inline]
    fn to_bcd(v: u32) -> u8 {
        ((((v / 10) % 10) << 4) | (v % 10)) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upd4990_time_read_and_shift_out_48bits() {
        let mut rtc = Upd4990::new();
        // Command 0x03 (Time Read): DATA=0x03 -> STB=1 (0x0B) -> STB=0 (0x03)
        rtc.write_port(0x03);
        rtc.write_port(0x0B);
        rtc.write_port(0x03);

        // Command 0x01 (Register Shift): DATA=0x01 -> STB=1 (0x09) -> STB=0 (0x01)
        rtc.write_port(0x01);
        rtc.write_port(0x09);
        rtc.write_port(0x01);

        let mut bytes = [0u8; 6];
        for byte_idx in (0..6).rev() {
            let mut b = 0u8;
            for bit in 0..8 {
                b |= rtc.cdat() << bit;
                rtc.write_port(0x11); // CLK=1
                rtc.write_port(0x01); // CLK=0
            }
            bytes[byte_idx] = b;
        }
        assert!(bytes[5] <= 0x59, "invalid BCD second: {:#04X}", bytes[5]);
        assert!(bytes[4] <= 0x59, "invalid BCD minute: {:#04X}", bytes[4]);
        assert!(bytes[3] <= 0x23, "invalid BCD hour: {:#04X}", bytes[3]);
        let month = bytes[1] >> 4;
        assert!((1..=12).contains(&month), "invalid month: {month}");
    }
}
