// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/modules/input/mouse.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use crate::sync_state::{EmuInputEvent, EmuInputKind};

const MOUSE_BUFFER_LEN: usize = 60;

pub struct MouseResponse {
    pub rxdata_uart_index: Option<usize>,
    pub rxdata_value: u8,
}

pub struct Mouse {
    left_pressed: bool,
    right_pressed: bool,
    last_left_pressed: bool,
    last_right_pressed: bool,
    uart_index: Option<usize>,
    buf: [u8; MOUSE_BUFFER_LEN],
    bufpos: u8,
    lasttoggle: u8,
    delta_x: f32,
    delta_y: f32,
}

impl Default for Mouse {
    fn default() -> Self {
        Self::new()
    }
}

impl Mouse {
    pub fn new() -> Mouse {
        Mouse {
            left_pressed: false,
            right_pressed: false,
            last_left_pressed: false,
            last_right_pressed: false,
            uart_index: None,
            buf: [0; MOUSE_BUFFER_LEN],
            bufpos: 0,
            lasttoggle: 0,
            delta_x: 0.0,
            delta_y: 0.0,
        }
    }

    pub fn init(&mut self, uart_index: usize) {
        self.uart_index = Some(uart_index);
    }

    pub fn toggle_reset(&mut self, value: u8) {
        let prev_powered = (self.lasttoggle & 0x03) == 0x03;
        let now_powered = (value & 0x03) == 0x03;
        if !prev_powered && now_powered {
            self.bufpos = 0;
            self.delta_x = 0.0;
            self.delta_y = 0.0;
            self.addbuf(b'M');
        }
        self.lasttoggle = value & 0x03;
    }

    pub fn action(&mut self, mouse_evt: &EmuInputEvent) {
        if self.uart_index.is_none() {
            return;
        }
        match mouse_evt.kind {
            EmuInputKind::MouseLeft => {
                self.left_pressed = mouse_evt.pressed;
            }
            EmuInputKind::MouseRight => {
                self.right_pressed = mouse_evt.pressed;
            }
            EmuInputKind::MouseMove => {
                self.delta_x += mouse_evt.x_rel as f32;
                self.delta_y += mouse_evt.y_rel as f32;
            }
            _ => {}
        }
    }

    pub fn update_msr(&self, mcr: u8) -> u8 {
        // DTR (MCR bit0) -> DSR, CD, RI (MSR bits 5,7,6)
        // RTS (MCR bit1) -> CTS (MSR bit4)
        let mut msr = 0u8;
        if mcr & 0x01 != 0 {
            msr |= 0xA0; // DSR(0x20) | CD(0x80)
                         // Some drivers also expect RI(0x40) tied to DTR:
            msr |= 0x40; // RI
        }
        if mcr & 0x02 != 0 {
            msr |= 0x10; // CTS
        }
        msr
    }

    pub fn uart_index(&self) -> Option<usize> {
        self.uart_index
    }

    pub fn tick(&mut self) -> MouseResponse {
        if self.bufpos == 0 {
            self.build_packets();
        }
        if self.bufpos == 0 {
            return MouseResponse {
                rxdata_uart_index: None,
                rxdata_value: 0,
            };
        }
        let value = self.buf[0];
        self.buf.copy_within(1..self.bufpos as usize, 0);
        self.bufpos -= 1;
        MouseResponse {
            rxdata_uart_index: self.uart_index,
            rxdata_value: value,
        }
    }

    fn build_packets(&mut self) {
        if self.uart_index.is_none() {
            return;
        }
        // Clamp delta to i8 range (-128..127) to match reference behavior.
        let ix = self.delta_x.clamp(-127.0, 127.0) as i8;
        let iy = self.delta_y.clamp(-127.0, 127.0) as i8;
        let buttons_changed = self.left_pressed != self.last_left_pressed
            || self.right_pressed != self.last_right_pressed;
        if ix == 0 && iy == 0 && !buttons_changed {
            return;
        }

        self.delta_x -= ix as f32;
        self.delta_y -= iy as f32;
        self.last_left_pressed = self.left_pressed;
        self.last_right_pressed = self.right_pressed;

        // Microsoft Serial Mouse 3-byte packet format (7-bit mode)
        let ix_u8 = ix as u8;
        let iy_u8 = iy as u8;
        let x_data = ix_u8 & 0x3F;
        let y_data = iy_u8 & 0x3F;
        let byte0 = 0x40
            | ((iy_u8 & 0xC0) >> 4)
            | ((ix_u8 & 0xC0) >> 6)
            | if self.left_pressed { 0x20 } else { 0x00 }
            | if self.right_pressed { 0x10 } else { 0x00 };

        self.addbuf(byte0);
        self.addbuf(x_data);
        self.addbuf(y_data);
    }

    fn addbuf(&mut self, value: u8) {
        if self.bufpos >= MOUSE_BUFFER_LEN as u8 {
            return;
        }
        let pos = self.bufpos as usize;
        self.buf[pos] = value;
        self.bufpos += 1;
    }
}
