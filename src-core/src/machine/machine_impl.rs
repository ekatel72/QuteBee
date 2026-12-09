// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/machine.c`, `cpu/cpu.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use super::{
    cpu::{CpuFault, REG_BP, REG_SS},
    modules::{
        audio::{pc98_mpu98ii::Mpu98iiStatus, sf2_synth::LoadedSoundFont},
        disk::{fdc::FddDriveStatus, hdd::SasiDriveStatus},
    },
    AudioVolumeConfig, Machine, ResetKind,
};
use crate::{
    machine::{cpu::BYTE_REG_TABLE, modules::disk::hdd::DiskActivityKind},
    sync_state::{EmuInputEvent, EmuInputKind},
    types::TimerCalleeId,
};
use anyhow::Result;
use std::{collections::VecDeque, path::PathBuf};

#[cfg(debug_assertions)]
use super::cpu::REG_CS;
#[cfg(debug_assertions)]
#[allow(unused)]
use crate::types::{DEBUG2_FIRED, LOGGING_ENABLED};
#[cfg(debug_assertions)]
#[allow(unused)]
use std::sync::atomic::Ordering;

impl Machine {
    pub fn insert_disk(
        &mut self,
        drive_num: usize,
        data: Vec<u8>,
        path: Option<PathBuf>,
    ) -> Result<()> {
        self.data_bus.pc98_fdc_insert(drive_num, data, path)
    }

    pub fn insert_disk_with_protect(
        &mut self,
        drive_num: usize,
        data: Vec<u8>,
        path: Option<PathBuf>,
        force_write_protect: bool,
    ) -> Result<()> {
        self.data_bus
            .pc98_fdc_insert_with_protect(drive_num, data, path, force_write_protect)
    }

    pub fn eject_disk(&mut self, drive_num: usize) -> Result<()> {
        self.data_bus.pc98_fdc_eject(drive_num)
    }

    pub fn set_disk_write_protected(&mut self, drive_num: usize, protected: bool) -> Result<()> {
        self.data_bus
            .pc98_fdc_set_write_protected(drive_num, protected)
    }

    pub fn fdd_statuses(&self) -> [FddDriveStatus; 2] {
        self.data_bus.pc98_fdd_statuses()
    }

    pub fn hdd_statuses(&self) -> [SasiDriveStatus; 2] {
        self.data_bus.pc98_hdd_statuses()
    }

    pub fn has_dirty_disk(&self) -> bool {
        self.data_bus.has_dirty_pc98_fdc() || self.data_bus.has_dirty_pc98_sasi()
    }

    pub fn flush_to_disk(&mut self) -> Result<()> {
        self.data_bus.flush_pc98_fdc_to_disk()?;
        self.data_bus.flush_pc98_sasi_to_disk()?;
        Ok(())
    }

    pub fn reset(&mut self, kind: ResetKind) -> Result<()> {
        #[cfg(debug_assertions)]
        self.debug_probe.cancel(&mut self.data_bus);
        self.cpu.hard_reset();
        self.data_bus.reset(kind == ResetKind::Hard)
    }

    pub fn execute_frame(&mut self, input_events: &mut VecDeque<EmuInputEvent>) {
        #[cfg(debug_assertions)]
        if DEBUG2_FIRED.swap(false, Ordering::Relaxed) {
            self.debug_probe.start(&self.cpu, &mut self.data_bus);
        }

        let cycles = self.cpu.cycles();
        self.data_bus.reset_cycles(cycles);
        while self.data_bus.remaining_cycles() > 0 {
            self.execute_cpu(input_events);
            let callees = self.data_bus.take_callees();
            self.tick_machine(callees);
        }
        self.data_bus.pcspeaker_tick();

        #[cfg(debug_assertions)]
        if self.debug_probe.is_active() {
            self.debug_probe.on_frame_end(&self.cpu, &mut self.data_bus);
        }
    }

    pub fn drain_audio_samples(&mut self) -> Vec<f32> {
        self.data_bus.drain_audio_samples()
    }

    pub fn set_clock_mhz(&mut self, clock_mhz: f64) -> f64 {
        let old_freq = self.spd_ctrl.max_cycles_per_sec();
        let applied = self
            .spd_ctrl
            .set_speed(clock_mhz, self.data_bus.timing_mut());
        let new_freq = self.spd_ctrl.max_cycles_per_sec();
        self.data_bus.on_cpu_freq_changed(old_freq, new_freq);
        applied
    }

    pub fn clock_mhz(&self) -> f64 {
        self.spd_ctrl.clock_mhz()
    }

    pub fn target_frame_rate_hz(&self) -> f64 {
        self.data_bus.target_frame_rate_hz()
    }

    pub fn set_io_wait_enabled(&mut self, enabled: bool) {
        self.data_bus.set_io_wait_enabled(enabled);
    }

    pub fn io_wait_enabled(&self) -> bool {
        self.data_bus.io_wait_enabled()
    }

    pub fn set_rtc_clock_source(&mut self, source: super::RtcClockSource) {
        self.data_bus.set_rtc_clock_source(source);
    }

    pub fn dipsw(&self) -> [u8; 3] {
        self.data_bus.dipsw()
    }

    pub fn set_dipsw(&mut self, dipsw: [u8; 3]) {
        self.data_bus.set_dipsw(dipsw);
    }

    pub fn memsw(&self) -> [u8; 8] {
        self.data_bus.memsw()
    }

    pub fn set_memsw(&mut self, memsw: [u8; 8]) {
        self.data_bus.set_memsw(memsw);
    }

    pub fn set_audio_volumes(&mut self, volume: AudioVolumeConfig) {
        self.data_bus.set_audio_volumes(volume);
    }

    pub fn set_midi_soundfont(
        &mut self,
        loaded: Option<LoadedSoundFont>,
    ) -> std::result::Result<(), String> {
        self.data_bus.set_midi_soundfont(loaded)
    }

    pub fn midi_sf2_error(&self) -> Option<String> {
        self.data_bus.midi_sf2_error()
    }

    pub fn mpu98ii_status(&self) -> Mpu98iiStatus {
        self.data_bus.mpu98ii_status()
    }

    pub fn take_fdd_activity(&mut self) -> [DiskActivityKind; 2] {
        self.data_bus.take_pc98_fdd_activity()
    }

    pub fn take_hdd_activity(&mut self) -> [DiskActivityKind; 2] {
        self.data_bus.take_pc98_hdd_activity()
    }

    fn execute_cpu(&mut self, input_events: &mut VecDeque<EmuInputEvent>) {
        let mut loop_count: u32 = 0;
        while self.data_bus.can_continue_exec() {
            if self.data_bus.take_cpu_reset_request() {
                self.cpu.reset();
            }
            if !self.cpu.hltstate() && self.cpu.trap_toggle() {
                self.cpu.deliver_hardware_int(&mut self.data_bus, 1, false);
                self.data_bus.update_timing(self.cpu.cycles());
            }
            if !self.cpu.skip_intr() && self.check_interruption() {
                self.data_bus.update_timing(self.cpu.cycles());
            }
            if loop_count.is_multiple_of(2) {
                while let Some(evt) = input_events.front() {
                    match evt.kind {
                        EmuInputKind::Key => {
                            if self.cpu.cycles() < evt.fire_cycle {
                                break;
                            }
                            let evt = input_events.pop_front().unwrap();
                            self.data_bus.pc98_key_event(evt.scan_code, evt.pressed);
                        }
                        EmuInputKind::MouseMove => {
                            let evt = input_events.pop_front().unwrap();
                            self.data_bus.pc98_mouse_move_event(evt.x_rel, evt.y_rel);
                        }
                        EmuInputKind::MouseLeft | EmuInputKind::MouseRight => {
                            let evt = input_events.pop_front().unwrap();
                            self.data_bus.pc98_mouse_button_event(
                                evt.kind == EmuInputKind::MouseLeft,
                                evt.pressed,
                            );
                        }
                        _ => {
                            input_events.pop_front();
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
                #[cfg(debug_assertions)]
                if self.debug_probe.is_active() {
                    self.debug_probe.record_hlt(skip_cycles);
                }
                self.data_bus.update_timing(self.cpu.cycles());
                loop_count += 1;
                continue;
            }

            let opcode = if let Some(resume) = self.cpu.take_rep_resume() {
                // V30 / 80286 REP continuation: execute next string iteration without
                // re-fetching from or disturbing the 6-byte prefetch queue.
                self.cpu.begin_rep_continuation(resume);
                resume.opcode
            } else {
                self.cpu.begin_instruction();
                self.cpu.refill_prefetch(&mut self.data_bus);

                const MAX_PREFIXES_V30: u8 = 16;
                let mut fetched_op = 0u8;
                let mut prefix_count: u8 = 0;
                loop {
                    let b = self.cpu.fetch_code_u8(&mut self.data_bus);
                    if self.cpu.is_faulted() {
                        break;
                    }
                    match b {
                        /* segment prefix check */
                        0x2E => self.cpu.x2E(),
                        0x3E => self.cpu.x3E(),
                        0x26 => self.cpu.x26(),
                        0x36 => self.cpu.x36(),
                        /* repetition prefix check */
                        0xF3 => self.cpu.xF3(),
                        0xF2 => self.cpu.xF2(),
                        0x64 if !self.cpu.is_i286() => self.cpu.x64(), // V30 REPNC
                        0x65 if !self.cpu.is_i286() => self.cpu.x65(), // V30 REPC
                        /* bus lock prefix */
                        0xF0 => {
                            self.cpu.xF0(&mut self.data_bus);
                            if self.cpu.is_faulted() {
                                break;
                            }
                        }
                        _ => {
                            fetched_op = b;
                            break;
                        }
                    }
                    prefix_count += 1;
                    if !self.cpu.is_i286() && prefix_count >= MAX_PREFIXES_V30 {
                        // Guard against pathological all-prefix memory regions on V30
                        fetched_op = 0x90;
                        break;
                    }
                }
                self.cpu.set_current_opcode(fetched_op);
                fetched_op
            };

            if !self.cpu.is_faulted() {
                #[cfg(debug_assertions)]
                if self.debug_probe.is_active() {
                    self.debug_probe
                        .record_instruction(&self.cpu, &self.data_bus, opcode);
                }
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
                    0x63 => {
                        if self.cpu.is_i286() {
                            self.cpu.x63_arpl(&mut self.data_bus);
                        } else {
                            self.cpu.add_cycles(2);
                        }
                    }
                    0x64 | 0x65 | 0x66 | 0x67 | 0xF1 => {
                        if self.cpu.is_i286() {
                            self.cpu.raise_fault(&mut self.data_bus, CpuFault::ud());
                        } else {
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
                    0x9B => self.cpu.x9B(&mut self.data_bus),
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
                    0xF4 => self.cpu.xF4(&mut self.data_bus),
                    0xF5 => self.cpu.xF5(),
                    0xF6 => self.cpu.xF6(&mut self.data_bus),
                    0xF7 => self.cpu.xF7(&mut self.data_bus),
                    0xF8 => self.cpu.xF8(),
                    0xF9 => self.cpu.xF9(),
                    0xFA => self.cpu.xFA(&mut self.data_bus),
                    0xFB => self.cpu.xFB(&mut self.data_bus),
                    0xFC => self.cpu.xFC(),
                    0xFD => self.cpu.xFD(),
                    0xFE => self.cpu.xFE(&mut self.data_bus),
                    0xFF => self.cpu.xFF(&mut self.data_bus),
                    _ => {
                        if self.cpu.is_i286() {
                            self.cpu.raise_fault(&mut self.data_bus, CpuFault::ud());
                        } else {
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
            }
            if self.data_bus.take_pc98_sasi_bios_trap() {
                let ss = self.cpu.seg_regs(REG_SS);
                let bp = self.cpu.reg16(REG_BP);
                self.data_bus.exec_pc98_sasi_bios(ss, bp);
            }
            let extra_bus_cycles = self.data_bus.take_pending_bus_cycles();
            if extra_bus_cycles > 0 {
                self.cpu.add_cycles(extra_bus_cycles);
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
            match callee {
                TimerCalleeId::I8253 => {
                    let res = self.data_bus.pit8253_tick();
                    if let Some(irq) = res.i8259_irq {
                        self.data_bus.pic8259_doirq(irq);
                    }
                }
                TimerCalleeId::Pc98Vsync => {
                    self.data_bus.pc98_vsync_tick();
                }
                TimerCalleeId::Pc98FdcInt => {
                    self.data_bus.pc98_fdc_int_tick();
                }
                TimerCalleeId::Pc98SasiInt => {
                    self.data_bus.pc98_sasi_int_tick();
                }
                TimerCalleeId::Pc98Kbd => {
                    self.data_bus.pc98_kbd_tick();
                }
                TimerCalleeId::Pc98Mouse => {
                    self.data_bus.pc98_mouse_tick();
                }
                TimerCalleeId::Pc98OpnaTimerA => {
                    self.data_bus.pc98_opna_timer_a_tick();
                }
                TimerCalleeId::Pc98OpnaTimerB => {
                    self.data_bus.pc98_opna_timer_b_tick();
                }
                TimerCalleeId::Pc98Pcm86Irq => {
                    self.data_bus.pc98_pcm86_irq_tick();
                }
                TimerCalleeId::Pc98Mpu98ii => {
                    self.data_bus.pc98_mpu98ii_tick();
                }
            }
        }
    }

    fn check_interruption(&mut self) -> bool {
        /* get next interrupt from the i8259, if any */
        if !self.cpu.trap_toggle() && self.cpu.ifl() != 0 {
            if let Some(nextintr) = self.data_bus.pic8259_nextintr() {
                self.cpu
                    .deliver_hardware_int(&mut self.data_bus, nextintr, true);
                return true;
            }
        }
        false
    }
}
