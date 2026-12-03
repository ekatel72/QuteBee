// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/machine.c`, `cpu/cpu.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use super::{
    cpu::{REG_CS, REG_DS},
    BootDrive, Machine,
};
use crate::{
    machine::cpu::BYTE_REG_TABLE,
    sync_state::{EmuInputEvent, EmuInputKind},
    types::TimerCalleeId,
};
use anyhow::Result;
use std::{collections::VecDeque, path::PathBuf};

#[cfg(debug_assertions)]
#[allow(unused)]
use crate::types::LOGGING_ENABLED;
#[cfg(debug_assertions)]
#[allow(unused)]
use std::sync::atomic::Ordering;

const MIN_KEY_SPACING_MS: f64 = 2.0;

impl Machine {
    pub fn insert_disk(
        &mut self,
        drive_num: usize,
        data: Vec<u8>,
        path: Option<PathBuf>,
    ) -> Result<()> {
        if self.data_bus.is_pc98() {
            return self.data_bus.pc98_fdc_insert(drive_num, data, path);
        }
        let res = self.data_bus.bios_disk_insert(drive_num, data, path)?;
        if let Some((addr, cnt)) = res {
            self.data_bus.write8(addr, cnt);
        }
        Ok(())
    }

    pub fn execute_frame(&mut self, input_events: &mut VecDeque<EmuInputEvent>) {
        let cycles = self.cpu.cycles();
        self.data_bus.reset_cycles(cycles);
        while self.data_bus.remaining_cycles() > 0 {
            self.execute_cpu(input_events);
            let callees = self.data_bus.take_callees();
            self.tick_machine(callees);
        }
        self.data_bus.pcspeaker_tick();
    }

    pub fn do_irq_i8259(&mut self, val: u8) {
        self.data_bus.pic8259_doirq(val);
    }

    pub fn set_baudrate(&mut self, rate: u32) {
        self.data_bus.set_baudrate(rate);
    }

    pub fn set_boot_drive(&mut self, drive: BootDrive) {
        self.data_bus.set_bios_disk_boot_drive(drive);
    }

    pub fn flush_to_disk(&self) -> Result<()> {
        if self.data_bus.is_pc98() {
            return self.data_bus.flush_pc98_fdc_to_disk();
        }
        self.data_bus.flush_bios_disk_to_disk()
    }

    pub fn drain_audio_samples(&mut self) -> Vec<f32> {
        self.data_bus.drain_audio_samples()
    }

    fn execute_cpu(&mut self, input_events: &mut VecDeque<EmuInputEvent>) {
        let mut loop_count: u32 = 0;
        let mut key_injected_this_frame = false;
        while self.data_bus.can_continue_exec() {
            if self.data_bus.take_cpu_reset_request() {
                self.cpu.reset();
            }
            if !self.cpu.hltstate() && self.cpu.trap_toggle() {
                self.cpu.int_call(&mut self.data_bus, 1);
                self.data_bus.update_timing(self.cpu.cycles());
            }
            if !self.cpu.skip_intr() && self.check_interruption() {
                self.data_bus.update_timing(self.cpu.cycles());
            }
            if loop_count % 2 == 0 {
                if self.data_bus.is_pc98() {
                    while let Some(evt) = input_events.front() {
                        match evt.kind {
                            EmuInputKind::Key => {
                                if self.cpu.cycles() < evt.fire_cycle {
                                    break;
                                }
                                let evt = input_events.pop_front().unwrap();
                                self.data_bus.pc98_key_event(evt.scan_code, evt.pressed);
                            }
                            _ => {
                                input_events.pop_front();
                            }
                        }
                    }
                } else {
                    while let Some(evt) = input_events.front() {
                        match evt.kind {
                            EmuInputKind::MouseMove
                            | EmuInputKind::MouseLeft
                            | EmuInputKind::MouseRight => {
                                let evt = input_events.pop_front().unwrap();
                                self.data_bus.handle_mouse_event(&evt);
                            }
                            EmuInputKind::Key => {
                                if key_injected_this_frame
                                    || !self.data_bus.pending_key_was_read()
                                    || self.data_bus.is_irq1_pending()
                                    || self.data_bus.is_irq1_in_service()
                                    || self
                                        .cpu
                                        .cycles()
                                        .saturating_sub(self.data_bus.last_key_read_cycle())
                                        < Self::min_cycles_between_keys(self.data_bus.timing_freq())
                                    || self.cpu.cycles() < evt.fire_cycle
                                {
                                    // Cannot inject this key yet; stop draining.
                                    break;
                                }
                                let evt = input_events.pop_front().unwrap();
                                if self.data_bus.set_scancode(evt.scan_code) {
                                    self.do_irq_i8259(1);
                                    key_injected_this_frame = true;
                                }
                            }
                            _ => {
                                input_events.pop_front();
                            }
                        }
                    }
                }
            }

            self.cpu.set_trap_toggle(self.cpu.tf() != 0);
            if self.cpu.hltstate() {
                let remaining = self.data_bus.remaining_cycles();
                let next_fire_diff = self
                    .data_bus
                    .next_fire_cycle()
                    .saturating_sub(self.cpu.cycles());
                let skip_cycles = remaining.min(next_fire_diff).max(1);
                self.cpu.add_cycles(skip_cycles);
                self.data_bus.update_timing(self.cpu.cycles());
                loop_count += 1;
                continue;
            }
            self.cpu.set_rep_type(0);
            self.cpu.set_seg_override(false);
            self.cpu.set_use_seg(self.cpu.seg_regs(REG_DS));
            self.cpu.set_first_ip(self.cpu.ip());

            const MAX_PREFIXES: u8 = 16;
            let mut opcode = 0;
            let mut prefix_count: u8 = 0;
            let mut do_continue = false;
            while !do_continue {
                opcode = self
                    .data_bus
                    .read_segment_u8(self.cpu.seg_regs(REG_CS), self.cpu.ip());

                self.cpu.step_ip(1);

                match opcode {
                    /* segment prefix check */
                    0x2E => self.cpu.x2E(),
                    0x3E => self.cpu.x3E(),
                    0x26 => self.cpu.x26(),
                    0x36 => self.cpu.x36(),
                    /* repetition prefix check */
                    0xF3 => self.cpu.xF3(),
                    0xF2 => self.cpu.xF2(),
                    0x64 => self.cpu.x64(), // V30 REPNC
                    0x65 => self.cpu.x65(), // V30 REPC
                    /* bus lock prefix */
                    0xF0 => self.cpu.xF0(),
                    _ => {
                        do_continue = true;
                        continue;
                    }
                }
                prefix_count += 1;
                if prefix_count >= MAX_PREFIXES {
                    // Guard against pathological all-prefix memory regions without raising #UD
                    opcode = 0x90;
                    do_continue = true;
                }
            }
            {
                match opcode {
                    0x0 => self.cpu.x00(&mut self.data_bus),
                    0x1 => self.cpu.x01(&mut self.data_bus),
                    0x2 => self.cpu.x02(&mut self.data_bus),
                    0x3 => self.cpu.x03(&mut self.data_bus),
                    0x4 => self.cpu.x04(&mut self.data_bus),
                    0x5 => self.cpu.x05(&mut self.data_bus),
                    0x6 => self.cpu.x06(&mut self.data_bus),
                    0x7 => self.cpu.x07(&mut self.data_bus),
                    0x8 => self.cpu.x08(&mut self.data_bus),
                    0x9 => self.cpu.x09(&mut self.data_bus),
                    0xA => self.cpu.x0A(&mut self.data_bus),
                    0xB => self.cpu.x0B(&mut self.data_bus),
                    0xC => self.cpu.x0C(&mut self.data_bus),
                    0xD => self.cpu.x0D(&mut self.data_bus),
                    0xE => self.cpu.x0E(&mut self.data_bus),
                    0x0F => self.cpu.x0F(&mut self.data_bus),
                    0x10 => self.cpu.x10(&mut self.data_bus),
                    0x11 => self.cpu.x11(&mut self.data_bus),
                    0x12 => self.cpu.x12(&mut self.data_bus),
                    0x13 => self.cpu.x13(&mut self.data_bus),
                    0x14 => self.cpu.x14(&mut self.data_bus),
                    0x15 => self.cpu.x15(&mut self.data_bus),
                    0x16 => self.cpu.x16(&mut self.data_bus),
                    0x17 => self.cpu.x17(&mut self.data_bus),
                    0x18 => self.cpu.x18(&mut self.data_bus),
                    0x19 => self.cpu.x19(&mut self.data_bus),
                    0x1A => self.cpu.x1A(&mut self.data_bus),
                    0x1B => self.cpu.x1B(&mut self.data_bus),
                    0x1C => self.cpu.x1C(&mut self.data_bus),
                    0x1D => self.cpu.x1D(&mut self.data_bus),
                    0x1E => self.cpu.x1E(&mut self.data_bus),
                    0x1F => self.cpu.x1F(&mut self.data_bus),
                    0x20 => self.cpu.x20(&mut self.data_bus),
                    0x21 => self.cpu.x21(&mut self.data_bus),
                    0x22 => self.cpu.x22(&mut self.data_bus),
                    0x23 => self.cpu.x23(&mut self.data_bus),
                    0x24 => self.cpu.x24(&mut self.data_bus),
                    0x25 => self.cpu.x25(&mut self.data_bus),
                    0x27 => self.cpu.x27(),
                    0x28 => self.cpu.x28(&mut self.data_bus),
                    0x29 => self.cpu.x29(&mut self.data_bus),
                    0x2A => self.cpu.x2A(&mut self.data_bus),
                    0x2B => self.cpu.x2B(&mut self.data_bus),
                    0x2C => self.cpu.x2C(&mut self.data_bus),
                    0x2D => self.cpu.x2D(&mut self.data_bus),
                    0x2F => self.cpu.x2F(),
                    0x30 => self.cpu.x30(&mut self.data_bus),
                    0x31 => self.cpu.x31(&mut self.data_bus),
                    0x32 => self.cpu.x32(&mut self.data_bus),
                    0x33 => self.cpu.x33(&mut self.data_bus),
                    0x34 => self.cpu.x34(&mut self.data_bus),
                    0x35 => self.cpu.x35(&mut self.data_bus),
                    0x37 => self.cpu.x37(),
                    0x38 => self.cpu.x38(&mut self.data_bus),
                    0x39 => self.cpu.x39(&mut self.data_bus),
                    0x3A => self.cpu.x3A(&mut self.data_bus),
                    0x3B => self.cpu.x3B(&mut self.data_bus),
                    0x3C => self.cpu.x3C(&mut self.data_bus),
                    0x3D => self.cpu.x3D(&mut self.data_bus),
                    0x3F => self.cpu.x3F(),

                    0x40..=0x47 => self.cpu.inc_reg16((opcode - 0x40) as usize),
                    0x48..=0x4F => self.cpu.dec_reg16((opcode - 0x48) as usize),
                    0x50..=0x57 => self
                        .cpu
                        .push_reg16(&mut self.data_bus, (opcode - 0x50) as usize),
                    0x58..=0x5F => self
                        .cpu
                        .pop_reg16(&mut self.data_bus, (opcode - 0x58) as usize),
                    0x91..=0x97 => self.cpu.xchg_ax_reg16((opcode - 0x90) as usize),
                    0xB0..=0xB7 => self.cpu.mov_reg8_imm(
                        &mut self.data_bus,
                        BYTE_REG_TABLE[(opcode - 0xB0) as usize] as usize,
                    ),
                    0xB8..=0xBF => self
                        .cpu
                        .mov_reg16_imm(&mut self.data_bus, (opcode - 0xB8) as usize),
                    0x60 => self.cpu.x60(&mut self.data_bus),
                    0x61 => self.cpu.x61(&mut self.data_bus),
                    0x62 => self.cpu.x62(&mut self.data_bus),
                    0x63 | 0x66 | 0x67 | 0xF1 => {
                        // NEC V30: reserved / undefined opcodes act as NOP (no INT 6 / #UD)
                        #[cfg(debug_assertions)]
                        if LOGGING_ENABLED.load(Ordering::Relaxed) {
                            log::warn!(
                                "V30 undefined opcode {:02X}h at {:04X}:{:04X}",
                                opcode,
                                self.cpu.seg_regs(REG_CS),
                                self.cpu.first_ip()
                            );
                        }
                        self.cpu.add_cycles(2);
                    }
                    0x68 => self.cpu.x68(&mut self.data_bus),
                    0x69 => self.cpu.x69(&mut self.data_bus),
                    0x6A => self.cpu.x6A(&mut self.data_bus),
                    0x6B => self.cpu.x6B(&mut self.data_bus),
                    0x6C => self.cpu.x6C(&mut self.data_bus),
                    0x6D => self.cpu.x6D(&mut self.data_bus),
                    0x6E => self.cpu.x6E(&mut self.data_bus),
                    0x6F => self.cpu.x6F(&mut self.data_bus),
                    0x70 => self.cpu.x70(&mut self.data_bus),
                    0x71 => self.cpu.x71(&mut self.data_bus),
                    0x72 => self.cpu.x72(&mut self.data_bus),
                    0x73 => self.cpu.x73(&mut self.data_bus),
                    0x74 => self.cpu.x74(&mut self.data_bus),
                    0x75 => self.cpu.x75(&mut self.data_bus),
                    0x76 => self.cpu.x76(&mut self.data_bus),
                    0x77 => self.cpu.x77(&mut self.data_bus),
                    0x78 => self.cpu.x78(&mut self.data_bus),
                    0x79 => self.cpu.x79(&mut self.data_bus),
                    0x7A => self.cpu.x7A(&mut self.data_bus),
                    0x7B => self.cpu.x7B(&mut self.data_bus),
                    0x7C => self.cpu.x7C(&mut self.data_bus),
                    0x7D => self.cpu.x7D(&mut self.data_bus),
                    0x7E => self.cpu.x7E(&mut self.data_bus),
                    0x7F => self.cpu.x7F(&mut self.data_bus),
                    0x80 | 0x82 => self.cpu.x8082(&mut self.data_bus),
                    0x81 => self.cpu.x81(&mut self.data_bus),
                    0x83 => self.cpu.x83(&mut self.data_bus),
                    0x84 => self.cpu.x84(&mut self.data_bus),
                    0x85 => self.cpu.x85(&mut self.data_bus),
                    0x86 => self.cpu.x86(&mut self.data_bus),
                    0x87 => self.cpu.x87(&mut self.data_bus),
                    0x88 => self.cpu.x88(&mut self.data_bus),
                    0x89 => self.cpu.x89(&mut self.data_bus),
                    0x8A => self.cpu.x8A(&mut self.data_bus),
                    0x8B => self.cpu.x8B(&mut self.data_bus),
                    0x8C => self.cpu.x8C(&mut self.data_bus),
                    0x8D => self.cpu.x8D(&mut self.data_bus),
                    0x8E => self.cpu.x8E(&mut self.data_bus),
                    0x8F => self.cpu.x8F(&mut self.data_bus),
                    0x90 => self.cpu.x90(),
                    0x98 => self.cpu.x98(),
                    0x99 => self.cpu.x99(),
                    0x9A => self.cpu.x9A(&mut self.data_bus),
                    0x9B => self.cpu.x9B(),
                    0x9C => self.cpu.x9C(&mut self.data_bus),
                    0x9D => self.cpu.x9D(&mut self.data_bus),
                    0x9E => self.cpu.x9E(),
                    0x9F => self.cpu.x9F(),
                    0xA0 => self.cpu.xA0(&mut self.data_bus),
                    0xA1 => self.cpu.xA1(&mut self.data_bus),
                    0xA2 => self.cpu.xA2(&mut self.data_bus),
                    0xA3 => self.cpu.xA3(&mut self.data_bus),
                    0xA4 => self.cpu.xA4(&mut self.data_bus),
                    0xA5 => self.cpu.xA5(&mut self.data_bus),
                    0xA6 => self.cpu.xA6(&mut self.data_bus),
                    0xA7 => self.cpu.xA7(&mut self.data_bus),
                    0xA8 => self.cpu.xA8(&mut self.data_bus),
                    0xA9 => self.cpu.xA9(&mut self.data_bus),
                    0xAA => self.cpu.xAA(&mut self.data_bus),
                    0xAB => self.cpu.xAB(&mut self.data_bus),
                    0xAC => self.cpu.xAC(&mut self.data_bus),
                    0xAD => self.cpu.xAD(&mut self.data_bus),
                    0xAE => self.cpu.xAE(&mut self.data_bus),
                    0xAF => self.cpu.xAF(&mut self.data_bus),
                    0xC0 => self.cpu.xC0(&mut self.data_bus),
                    0xC1 => self.cpu.xC1(&mut self.data_bus),
                    0xC2 => self.cpu.xC2(&mut self.data_bus),
                    0xC3 => self.cpu.xC3(&mut self.data_bus),
                    0xC4 => self.cpu.xC4(&mut self.data_bus),
                    0xC5 => self.cpu.xC5(&mut self.data_bus),
                    0xC6 => self.cpu.xC6(&mut self.data_bus),
                    0xC7 => self.cpu.xC7(&mut self.data_bus),
                    0xC8 => self.cpu.xC8(&mut self.data_bus),
                    0xC9 => self.cpu.xC9(&mut self.data_bus),
                    0xCA => self.cpu.xCA(&mut self.data_bus),
                    0xCB => self.cpu.xCB(&mut self.data_bus),
                    0xCC => self.cpu.xCC(&mut self.data_bus),
                    0xCD => self.cpu.xCD(&mut self.data_bus),
                    0xCE => self.cpu.xCE(&mut self.data_bus),
                    0xCF => self.cpu.xCF(&mut self.data_bus),
                    0xD0 => self.cpu.xD0(&mut self.data_bus),
                    0xD1 => self.cpu.xD1(&mut self.data_bus),
                    0xD2 => self.cpu.xD2(&mut self.data_bus),
                    0xD3 => self.cpu.xD3(&mut self.data_bus),
                    0xD4 => self.cpu.xD4(&mut self.data_bus),
                    0xD5 => self.cpu.xD5(&mut self.data_bus),
                    0xD6 => self.cpu.xD6(&mut self.data_bus),
                    0xD7 => self.cpu.xD7(&mut self.data_bus),
                    0xD8..=0xDF => self.cpu.xD8_DF(&mut self.data_bus),
                    0xE0 => self.cpu.xE0(&mut self.data_bus),
                    0xE1 => self.cpu.xE1(&mut self.data_bus),
                    0xE2 => self.cpu.xE2(&mut self.data_bus),
                    0xE3 => self.cpu.xE3(&mut self.data_bus),
                    0xE4 => self.cpu.xE4(&mut self.data_bus),
                    0xE5 => self.cpu.xE5(&mut self.data_bus),
                    0xE6 => self.cpu.xE6(&mut self.data_bus),
                    0xE7 => self.cpu.xE7(&mut self.data_bus),
                    0xE8 => self.cpu.xE8(&mut self.data_bus),
                    0xE9 => self.cpu.xE9(&mut self.data_bus),
                    0xEA => self.cpu.xEA(&mut self.data_bus),
                    0xEB => self.cpu.xEB(&mut self.data_bus),
                    0xEC => self.cpu.xEC(&mut self.data_bus),
                    0xED => self.cpu.xED(&mut self.data_bus),
                    0xEE => self.cpu.xEE(&mut self.data_bus),
                    0xEF => self.cpu.xEF(&mut self.data_bus),
                    0xF4 => self.cpu.xF4(),
                    0xF5 => self.cpu.xF5(),
                    0xF6 => self.cpu.xF6(&mut self.data_bus),
                    0xF7 => self.cpu.xF7(&mut self.data_bus),
                    0xF8 => self.cpu.xF8(),
                    0xF9 => self.cpu.xF9(),
                    0xFA => self.cpu.xFA(),
                    0xFB => self.cpu.xFB(),
                    0xFC => self.cpu.xFC(),
                    0xFD => self.cpu.xFD(),
                    0xFE => self.cpu.xFE(&mut self.data_bus),
                    0xFF => self.cpu.xFF(&mut self.data_bus),
                    _ => {
                        self.cpu.add_cycles(2);
                        #[cfg(debug_assertions)]
                        if LOGGING_ENABLED.load(Ordering::Relaxed) {
                            log::warn!(
                                "V30 unhandled opcode {:02X}h at {:04X}:{:04X}",
                                opcode,
                                self.cpu.seg_regs(REG_CS),
                                self.cpu.first_ip()
                            );
                        }
                    }
                }
            }
            self.data_bus.update_timing(self.cpu.cycles());
            loop_count += 1;
        }
    }

    fn tick_machine(&mut self, callees: Vec<TimerCalleeId>) {
        if callees.is_empty() {
            return;
        }
        for callee in callees {
            let req = match callee {
                TimerCalleeId::Blaster => {
                    self.data_bus.tick_blaster();
                    None
                }
                TimerCalleeId::I8253 => {
                    let res = self.data_bus.pit8253_tick();
                    if let Some(irq) = res.i8259_irq {
                        self.data_bus.pic8259_doirq(irq);
                    }
                    None
                }
                TimerCalleeId::I8255 => {
                    self.data_bus.i8255_tick();
                    None
                }
                TimerCalleeId::Mouse => {
                    let res = self.data_bus.mouse_tick();
                    let cycles = self.data_bus.timing_cycles();
                    if let Some(uidx) = res.rxdata_uart_index {
                        self.data_bus.uart_rxfifo_push(uidx, res.rxdata_value);
                    }
                    for i in 0..2 {
                        if let Some(irq) = self.data_bus.uart_receive_tick(i, cycles) {
                            self.data_bus.pic8259_doirq(irq);
                        }
                    }
                    None
                }
                TimerCalleeId::VgaBlink => {
                    self.data_bus.vga_blink_callback();
                    None
                }
                TimerCalleeId::VgaDraw => {
                    self.data_bus.vga_draw_callback();
                    None
                }
                TimerCalleeId::VgaHBlank => self.data_bus.vga_hblank_callback(),
                TimerCalleeId::VgaHBlankEnd => self.data_bus.vga_hblank_end_callback(),
                TimerCalleeId::Pc98Vsync => {
                    self.data_bus.pc98_vsync_tick();
                    None
                }
                TimerCalleeId::Pc98FdcInt => {
                    self.data_bus.pc98_fdc_int_tick();
                    None
                }
                TimerCalleeId::Pc98Kbd => {
                    self.data_bus.pc98_kbd_tick();
                    None
                }
                TimerCalleeId::Pc98OpnaTimerA => {
                    self.data_bus.pc98_opna_timer_a_tick();
                    None
                }
                TimerCalleeId::Pc98OpnaTimerB => {
                    self.data_bus.pc98_opna_timer_b_tick();
                    None
                }
                TimerCalleeId::Pc98Pcm86Irq => {
                    self.data_bus.pc98_pcm86_irq_tick();
                    None
                }
            };
            if let Some(req) = req {
                if req.enabled {
                    self.data_bus.timing_timer_enable(req.id);
                } else {
                    self.data_bus.timing_timer_disable(req.id);
                }
            }
        }
    }

    fn check_interruption(&mut self) -> bool {
        /* get next interrupt from the i8259, if any */
        if !self.cpu.trap_toggle() && self.cpu.ifl() != 0 {
            if let Some(nextintr) = self.data_bus.pic8259_nextintr() {
                self.cpu.set_hlt_state(false);
                self.cpu.int_call(&mut self.data_bus, nextintr);
                return true;
            }
        }
        false
    }

    fn min_cycles_between_keys(freq: u64) -> u64 {
        (MIN_KEY_SPACING_MS / 1000.0 * freq as f64) as u64
    }
}
