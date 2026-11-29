// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from Nuked OPL3 (`opl3.c`).
// Original work: Copyright (C) 2013-2020 Nuke.YKT (LGPL-2.1-or-later).
// Integrated into QuteBee under the GNU General Public License v2.0 or later.

use crate::types::SAMPLE_RATE;
use crate::{
    machine::{
        modules::audio::envelope::Envelope,
        ports::{PortsCalleeId, PortsPair},
    },
    types::DEFAULT_FREQUENCY,
};
use core::cmp::{max, min};

#[cfg(debug_assertions)]
#[allow(unused)]
use crate::types::LOGGING_ENABLED;
#[cfg(debug_assertions)]
#[allow(unused)]
use std::sync::atomic::Ordering;

pub const OPL3_NUM_PORTS: usize = 4;
pub const OPL2_NUM_PORTS: usize = 2;
pub const SB_OPL2_BASE_OFFSET: u16 = 0x8;
const ADLIB_BASE_PORT: u16 = 0x388;
const NUM_SLOTS: usize = 36;
const NUM_CHANNELS: usize = 18;
const OPL_CYCLES_PER_SAMPLE: u64 = 288;

#[repr(u8)]
#[derive(Copy, Default, Clone, Debug, PartialEq)]
enum EnvelopeGenNum {
    #[default]
    Attack = 0,
    Decay = 1,
    Sustain = 2,
    Release = 3,
}

#[repr(u8)]
#[derive(Default, Copy, Clone, Debug, PartialEq)]
enum ChType {
    #[default]
    Op2 = 0,
    Op4 = 1,
    Op4_2 = 2,
    Drum = 3,
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, PartialEq)]
enum Egk {
    Norm = 0x01,
    Drum = 0x02,
}

const OPL_WRITEBUF_SIZE: u32 = 1024;
const OPL_WRITEBUF_DELAY: u64 = 2;
const RSM_FRAC: u32 = 10;
const KSLSHIFT: [u8; 4] = [8, 1, 2, 0];
const KSLROM: [u8; 16] = [
    0, 32, 40, 45, 48, 51, 53, 55, 56, 58, 59, 60, 61, 62, 63, 64,
];

const EG_INCSTEP: [[u8; 4]; 4] = [[0, 0, 0, 0], [1, 0, 0, 0], [1, 0, 1, 0], [1, 1, 1, 0]];

const MT: [u8; 16] = [1, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 20, 24, 24, 30, 30];

const CH_SLOT: [u8; NUM_CHANNELS] = [
    0, 1, 2, 6, 7, 8, 12, 13, 14, 18, 19, 20, 24, 25, 26, 30, 31, 32,
];

const AD_SLOT: [i8; 0x20] = [
    0, 1, 2, 3, 4, 5, -1, -1, 6, 7, 8, 9, 10, 11, -1, -1, 12, 13, 14, 15, 16, 17, -1, -1, -1, -1,
    -1, -1, -1, -1, -1, -1,
];

type SinFunc = fn(phase: u16, envelope: u16) -> i16;
const ENVELOPE_SIN: [SinFunc; 8] = [
    Envelope::calc_sin0,
    Envelope::calc_sin1,
    Envelope::calc_sin2,
    Envelope::calc_sin3,
    Envelope::calc_sin4,
    Envelope::calc_sin5,
    Envelope::calc_sin6,
    Envelope::calc_sin7,
];

#[derive(Debug, Copy, Clone, Default)]
enum TargetField {
    #[default]
    Zero,
    SlotOut,
    SlotFbmod,
    Tremolo,
}

#[derive(Debug, Default, Clone, Copy)]
struct AudioSource {
    field: TargetField,
    slot_index: usize,
}

impl AudioSource {
    #[inline]
    const fn zero() -> Self {
        Self {
            field: TargetField::Zero,
            slot_index: 0,
        }
    }

    #[inline]
    const fn slot_out(slot_index: usize) -> Self {
        Self {
            field: TargetField::SlotOut,
            slot_index,
        }
    }

    #[inline]
    const fn slot_fbmod(slot_index: usize) -> Self {
        Self {
            field: TargetField::SlotFbmod,
            slot_index,
        }
    }

    #[inline]
    const fn tremolo() -> Self {
        Self {
            field: TargetField::Tremolo,
            slot_index: 0,
        }
    }
}

#[derive(Debug, Default)]
struct Opl3Writebuf {
    time: u64,
    reg: u16,
    data: u8,
}

#[derive(Debug, Default)]
struct Opl3Slot {
    ch_index: usize,
    out: i16,
    fbmod: i16,
    mod_: AudioSource,
    prout: i16,
    eg_rout: u16,
    eg_out: u16,
    eg_gen: EnvelopeGenNum,
    eg_ksl: u8,
    trem: AudioSource,
    reg_vib: bool,
    reg_type: bool,
    reg_ksr: u8,
    reg_mult: u8,
    reg_ksl: u8,
    reg_tl: u8,
    reg_ar: u8,
    reg_dr: u8,
    reg_sl: u8,
    reg_rr: u8,
    reg_wf: u8,
    key: u8,
    pg_reset: u32,
    pg_phase: u32,
    pg_phase_out: u16,
    slot_num: u8,
}

#[derive(Debug, Default)]
struct Opl3Channel {
    slot_indices: [usize; 2usize],
    pair_ch_index: usize,
    out: [AudioSource; 4usize],
    chtype: ChType,
    f_num: u16,
    f_num_reg: u16,
    block: u8,
    block_reg: u8,
    fb: u8,
    con: u8,
    alg: u8,
    ksv: u8,
    cha: u16,
    chb: u16,
    chc: u16,
    chd: u16,
    ch_num: u8,
}

pub struct Opl3 {
    channel: [Opl3Channel; 18usize],
    slot: [Opl3Slot; 36usize],
    timer: u16,
    eg_timer: u64,
    eg_timerrem: u8,
    eg_state: u8,
    eg_add: u8,
    eg_timer_lo: u8,
    newm: bool,
    nts: u8,
    rhy: u8,
    vibpos: u8,
    vibshift: u8,
    tremolo: u8,
    tremolopos: u8,
    tremoloshift: u8,
    noise: u32,
    mixbuff: [i32; 4usize],
    rm_hh_bit2: u8,
    rm_hh_bit3: u8,
    rm_hh_bit7: u8,
    rm_hh_bit8: u8,
    rm_tc_bit3: u8,
    rm_tc_bit5: u8,
    rateratio: i32,
    samplecnt: i32,
    oldsamples: [i16; 4usize],
    samples: [i16; 4usize],
    writebuf_samplecnt: u64,
    writebuf_cur: u32,
    writebuf_last: u32,
    writebuf_lasttime: u64,
    writebuf: [Opl3Writebuf; OPL_WRITEBUF_SIZE as usize],
    port: u16,
    sb_base_port: u16,
    // Timer state
    timer1_preset: u8,
    timer2_preset: u8,
    timer1_counter: u64,
    timer2_counter: u64,
    timer1_overflow: bool,
    timer2_overflow: bool,
    timer1_enabled: bool,
    timer2_enabled: bool,
    timer1_masked: bool,
    timer2_masked: bool,
    last_cpu_cycles: u64,
    timer1_cycle_accum: u64,
    timer2_cycle_accum: u64,
    opl_cycle_rem: u64,
    io_wait_cycles: u64,
    cpu_freq_hz_cache: u64,
}

impl Default for Opl3 {
    fn default() -> Self {
        Self::new()
    }
}

impl Opl3 {
    pub fn new() -> Opl3 {
        Opl3 {
            channel: std::array::from_fn(|_| Opl3Channel::default()),
            slot: std::array::from_fn(|_| Opl3Slot::default()),
            timer: 0,
            eg_timer: 0,
            eg_timerrem: 0,
            eg_state: 0,
            eg_add: 0,
            eg_timer_lo: 0,
            newm: false,
            nts: 0,
            rhy: 0,
            vibpos: 0,
            vibshift: 0,
            tremolo: 0,
            tremolopos: 0,
            tremoloshift: 0,
            noise: 0,
            mixbuff: [0; 4usize],
            rm_hh_bit2: 0,
            rm_hh_bit3: 0,
            rm_hh_bit7: 0,
            rm_hh_bit8: 0,
            rm_tc_bit3: 0,
            rm_tc_bit5: 0,
            rateratio: 0,
            samplecnt: 0,
            oldsamples: [0; 4usize],
            samples: [0; 4usize],
            writebuf_samplecnt: 0,
            writebuf_cur: 0,
            writebuf_last: 0,
            writebuf_lasttime: 0,
            writebuf: std::array::from_fn(|_| Opl3Writebuf::default()),
            port: 0,
            sb_base_port: ADLIB_BASE_PORT,
            timer1_preset: 0,
            timer2_preset: 0,
            timer1_counter: 0,
            timer2_counter: 0,
            timer1_overflow: false,
            timer2_overflow: false,
            timer1_enabled: false,
            timer2_enabled: false,
            timer1_masked: false,
            timer2_masked: false,
            last_cpu_cycles: 0,
            timer1_cycle_accum: 0,
            timer2_cycle_accum: 0,
            opl_cycle_rem: 0,
            io_wait_cycles: 0,
            cpu_freq_hz_cache: 0,
        }
    }

    pub fn adlib_port_ranges() -> (PortsPair, PortsPair) {
        let start: u16 = ADLIB_BASE_PORT;
        let range = start..(start + OPL3_NUM_PORTS as u16);
        let read8_pair: PortsPair = (range.clone(), PortsCalleeId::AdlibRead);
        let write8_pair: PortsPair = (range, PortsCalleeId::AdlibWrite);
        (read8_pair, write8_pair)
    }

    pub fn sb_port_ranges(base: u16) -> ((PortsPair, PortsPair), (PortsPair, PortsPair)) {
        let start: u16 = base;
        let range = start..(start + OPL3_NUM_PORTS as u16);
        let opl3_read8_pair: PortsPair = (range.clone(), PortsCalleeId::SbOpl3Read);
        let opl3_write8_pair: PortsPair = (range, PortsCalleeId::SbOpl3Write);
        let start = base + SB_OPL2_BASE_OFFSET;
        let range = start..(start + OPL2_NUM_PORTS as u16);
        let opl2_read8_pair: PortsPair = (range.clone(), PortsCalleeId::SbOpl2Read);
        let opl2_write8_pair: PortsPair = (range, PortsCalleeId::SbOpl2Write);
        (
            (opl3_read8_pair, opl3_write8_pair),
            (opl2_read8_pair, opl2_write8_pair),
        )
    }

    pub fn init(&mut self, sb_base_port: Option<u16>) {
        if let Some(port) = sb_base_port {
            self.sb_base_port = port;
        }
        self.reset(SAMPLE_RATE as u32);
    }

    pub fn write(&mut self, portnum: u16, value: u8) {
        let offset = if portnum >= ADLIB_BASE_PORT {
            portnum - ADLIB_BASE_PORT
        } else {
            let mut offset = portnum - self.sb_base_port;
            if offset >= SB_OPL2_BASE_OFFSET
                && offset < (SB_OPL2_BASE_OFFSET + OPL2_NUM_PORTS as u16)
            {
                offset -= SB_OPL2_BASE_OFFSET;
            }
            offset
        };
        match offset {
            0 | 2 => {
                self.port = (value as u16) | if offset == 2 { 0x100 } else { 0 };
            }
            1 | 3 => {
                let port = self.port;
                // Timer  control registers should take effect immediately for detection routines
                if port == 0x02 || port == 0x03 || port == 0x04 {
                    self.write_reg(port, value);
                } else {
                    self.write_reg_buffered(value);
                }
            }
            _ => {}
        }
    }

    pub fn read(&mut self, portnum: u16) -> u8 {
        self.io_wait_cycles = self
            .io_wait_cycles
            .saturating_add(self.adlib_io_wait_cycles());
        if (portnum & 1) != 0 {
            return 0xFF;
        }
        // Status port
        let mut ret = 0x00;
        // Timer 1 overflow flag (bit 6 == 0x40)
        if self.timer1_overflow && !self.timer1_masked {
            ret |= 0x40;
        }
        // Timer 2 overflow flag (bit 5 == 0x20)
        if self.timer2_overflow && !self.timer2_masked {
            ret |= 0x20;
        }
        // Either timer overflow sets bit 7
        if ret != 0 {
            ret |= 0x80;
        }
        ret
    }

    pub fn update_timer(&mut self, cpu_cycles: u64, cpu_freq_hz: u64) {
        self.cpu_freq_hz_cache = cpu_freq_hz;
        // Effective guest time = raw CPU cycles + accumulated OPL-read waits.
        let cpu_cycles = cpu_cycles.saturating_add(self.io_wait_cycles);
        let delta_cycles = cpu_cycles.saturating_sub(self.last_cpu_cycles);
        self.last_cpu_cycles = cpu_cycles;
        if delta_cycles == 0 || cpu_freq_hz == 0 {
            return;
        }
        self.opl_cycle_rem = self
            .opl_cycle_rem
            .saturating_add(delta_cycles.saturating_mul(DEFAULT_FREQUENCY));
        let adjusted_cycles = self.opl_cycle_rem / cpu_freq_hz;
        self.opl_cycle_rem %= cpu_freq_hz;

        // Timer 1
        if self.timer1_enabled {
            self.timer1_cycle_accum += adjusted_cycles;
            let timer1_tick_cycles = OPL_CYCLES_PER_SAMPLE * 4;
            while self.timer1_cycle_accum >= timer1_tick_cycles {
                self.timer1_cycle_accum -= timer1_tick_cycles;
                if self.timer1_counter > 1 {
                    self.timer1_counter -= 1;
                } else {
                    self.timer1_overflow = true;
                    self.timer1_counter = 256 - self.timer1_preset as u64;
                }
            }
        }

        // Timer 2
        if self.timer2_enabled {
            self.timer2_cycle_accum += adjusted_cycles;
            let timer2_tick_cycles = OPL_CYCLES_PER_SAMPLE * 16;
            while self.timer2_cycle_accum >= timer2_tick_cycles {
                self.timer2_cycle_accum -= timer2_tick_cycles;
                if self.timer2_counter > 1 {
                    self.timer2_counter -= 1;
                } else {
                    self.timer2_overflow = true;
                    self.timer2_counter = 256 - self.timer2_preset as u64;
                }
            }
        }
    }

    #[allow(unused)]
    pub fn generate_4ch_stream(&mut self, buf1: &mut [f32], buf2: &mut [f32]) {
        let mut samples: [i16; 4] = [0, 0, 0, 0];
        for (c1, c2) in buf1.chunks_exact_mut(2).zip(buf2.chunks_exact_mut(2)) {
            self.generate_4ch_resampled(&mut samples);
            c1[0] = samples[0] as f32 / 32768.0;
            c1[1] = samples[1] as f32 / 32768.0;
            c2[0] = samples[2] as f32 / 32768.0;
            c2[1] = samples[3] as f32 / 32768.0;
        }
    }

    pub fn generate_stream(&mut self, buf: &mut [f32]) {
        for chunk in buf.chunks_exact_mut(2) {
            let mut samples = [0i16; 2];
            self.generate_resampled(&mut samples);
            chunk[0] = samples[0] as f32 / 32768.0;
            chunk[1] = samples[1] as f32 / 32768.0;
        }
    }

    fn write_reg(&mut self, reg: u16, v: u8) {
        let high = ((reg >> 8) & 0x01) as u8;
        let regm = (reg & 0xff) as u8;
        // In OPL2 compatibility mode (newm == 0), ignore high-bank writes except reg 0x105.
        if high != 0 && !self.newm && regm != 0x05 {
            return;
        }
        let low = regm & 0x0f;
        let lo_masked = regm & 0xf0;
        match lo_masked {
            0x00 => {
                if high != 0 {
                    match low {
                        0x04 => self.set_channel_4op(v),
                        0x05 => self.newm = (v & 0x01) != 0,
                        _ => {}
                    }
                } else {
                    match low {
                        0x02 => self.timer1_preset = v,
                        0x03 => self.timer2_preset = v,
                        0x04 => {
                            // OPL2/OPL3 Timer Control (reg 0x04):
                            // bit 7 (0x80): IRQ reset - resets both timer flags; other bits ignored
                            // bit 6 (0x40): Mask Timer 1 (1 = mask)
                            // bit 5 (0x20): Mask Timer 2 (1 = mask)
                            // bit 1 (0x02): Timer 2 start (1) / stop (0)
                            // bit 0 (0x01): Timer 1 start (1) / stop (0)
                            if (v & 0x80) != 0 {
                                self.timer1_overflow = false;
                                self.timer2_overflow = false;
                            } else {
                                let prev_t1 = self.timer1_enabled;
                                let prev_t2 = self.timer2_enabled;
                                self.timer1_masked = (v & 0x40) != 0;
                                self.timer2_masked = (v & 0x20) != 0;
                                if self.timer1_masked {
                                    self.timer1_overflow = false;
                                }
                                if self.timer2_masked {
                                    self.timer2_overflow = false;
                                }
                                self.timer1_enabled = (v & 0x01) != 0;
                                self.timer2_enabled = (v & 0x02) != 0;
                                if !self.timer1_enabled {
                                    self.timer1_counter = 0;
                                    self.timer1_cycle_accum = 0;
                                } else if !prev_t1 {
                                    self.timer1_counter = 256 - self.timer1_preset as u64;
                                    self.timer1_cycle_accum = 0;
                                }
                                if !self.timer2_enabled {
                                    self.timer2_counter = 0;
                                    self.timer2_cycle_accum = 0;
                                } else if !prev_t2 {
                                    self.timer2_counter = 256 - self.timer2_preset as u64;
                                    self.timer2_cycle_accum = 0;
                                }
                            }
                        }
                        0x08 => self.nts = (v >> 6) & 0x01,
                        _ => {}
                    }
                }
            }
            0x20 | 0x30 | 0x40 | 0x50 | 0x60 | 0x70 | 0x80 | 0x90 | 0xe0 | 0xf0 => {
                if let Some(a) = AD_SLOT.get((regm & 0x1f) as usize) {
                    if *a >= 0 {
                        let idx = (18 * high + (*a as u8)) as usize;
                        match lo_masked {
                            0x20 | 0x30 => self.write_slot20(idx, v),
                            0x40 | 0x50 => self.write_slot40(idx, v),
                            0x60 | 0x70 => self.write_slot60(idx, v),
                            0x80 | 0x90 => self.write_slot80(idx, v),
                            0xe0 | 0xf0 => self.write_slot_e0(idx, v),
                            _ => {}
                        }
                    }
                }
            }
            0xa0 => {
                if low < 9 {
                    self.write_channel_a0((9 * high + low) as usize, v);
                }
            }
            0xb0 => {
                if regm == 0xbd && high == 0 {
                    self.tremoloshift = (((v >> 7) ^ 1) << 1) + 2;
                    self.vibshift = ((v >> 6) & 0x01) ^ 1;
                    self.update_channel_rhythm(v);
                } else if low < 9 {
                    let idx = (9 * high + low) as usize;
                    if idx >= self.channel.len() {
                        return;
                    }
                    self.write_channel_b0(idx, v);
                    if (v & 0x20) != 0 {
                        self.keyon_channel(idx);
                    } else {
                        self.keyoff_channel(idx);
                    }
                }
            }
            0xc0 if low < 9 => {
                self.write_channel_c0((9 * high + low) as usize, v);
            }
            _ => {}
        }
    }

    fn update_envelope_ksl(&mut self, slot_idx: usize) {
        let ch_idx = self.slot[slot_idx].ch_index;
        let idx = (self.channel[ch_idx].f_num >> 6) as usize;
        if let Some(rom) = KSLROM.get(idx) {
            let mut ksl: i16 =
                ((*rom as i16) << 2) - (((0x08 - (self.channel[ch_idx].block)) as i16) << 5);
            ksl = max(0, ksl);
            self.slot[slot_idx].eg_ksl = ksl as u8;
        }
    }

    fn set_channel_alg(&mut self, ch_idx: usize, is_pair: bool) {
        let ch_idx = if is_pair {
            self.channel[ch_idx].pair_ch_index
        } else {
            ch_idx
        };
        let alg = self.channel[ch_idx].alg;
        let chtype = self.channel[ch_idx].chtype;
        let [s0, s1] = self.channel[ch_idx].slot_indices;

        if chtype == ChType::Drum {
            let ch_num = self.channel[ch_idx].ch_num;
            if ch_num == 7 || ch_num == 8 {
                self.slot[s0].mod_ = AudioSource::zero();
                self.slot[s1].mod_ = AudioSource::zero();
                return;
            }
            self.slot[s0].mod_ = AudioSource::slot_fbmod(s0);
            self.slot[s1].mod_ = if (alg & 0x01) == 0 {
                AudioSource::slot_out(s0)
            } else {
                AudioSource::zero()
            };
            return;
        }
        if (alg & 0x08) != 0 {
            return;
        }
        if (alg & 0x04) != 0 {
            let pair_idx = self.channel[ch_idx].pair_ch_index;
            let [p0, p1] = self.channel[pair_idx].slot_indices;
            self.channel[pair_idx].out = [AudioSource::zero(); 4];
            self.slot[p0].mod_ = AudioSource::slot_fbmod(p0);
            match alg & 0x03 {
                0x00 => {
                    self.slot[p1].mod_ = AudioSource::slot_out(p0);
                    self.slot[s0].mod_ = AudioSource::slot_out(p1);
                    self.slot[s1].mod_ = AudioSource::slot_out(s0);
                    self.channel[ch_idx].out = [
                        AudioSource::slot_out(s1),
                        AudioSource::zero(),
                        AudioSource::zero(),
                        AudioSource::zero(),
                    ];
                }
                0x01 => {
                    self.slot[p1].mod_ = AudioSource::slot_out(p0);
                    self.slot[s0].mod_ = AudioSource::zero();
                    self.slot[s1].mod_ = AudioSource::slot_out(s0);
                    self.channel[ch_idx].out = [
                        AudioSource::slot_out(p1),
                        AudioSource::slot_out(s1),
                        AudioSource::zero(),
                        AudioSource::zero(),
                    ];
                }
                0x02 => {
                    self.slot[p1].mod_ = AudioSource::zero();
                    self.slot[s0].mod_ = AudioSource::slot_out(p1);
                    self.slot[s1].mod_ = AudioSource::slot_out(s0);
                    self.channel[ch_idx].out = [
                        AudioSource::slot_out(p0),
                        AudioSource::slot_out(s1),
                        AudioSource::zero(),
                        AudioSource::zero(),
                    ];
                }
                0x03 => {
                    self.slot[p1].mod_ = AudioSource::zero();
                    self.slot[s0].mod_ = AudioSource::slot_out(p1);
                    self.slot[s1].mod_ = AudioSource::zero();
                    self.channel[ch_idx].out = [
                        AudioSource::slot_out(p0),
                        AudioSource::slot_out(s0),
                        AudioSource::slot_out(s1),
                        AudioSource::zero(),
                    ];
                }
                _ => {}
            }
        } else {
            self.slot[s0].mod_ = AudioSource::slot_fbmod(s0);
            match alg & 0x01 {
                0x00 => {
                    self.slot[s1].mod_ = AudioSource::slot_out(s0);
                    self.channel[ch_idx].out = [
                        AudioSource::slot_out(s1),
                        AudioSource::zero(),
                        AudioSource::zero(),
                        AudioSource::zero(),
                    ];
                }
                0x01 => {
                    self.slot[s1].mod_ = AudioSource::zero();
                    self.channel[ch_idx].out = [
                        AudioSource::slot_out(s0),
                        AudioSource::slot_out(s1),
                        AudioSource::zero(),
                        AudioSource::zero(),
                    ];
                }
                _ => {}
            }
        }
    }

    fn channel_update_frequency(&mut self, idx: usize) {
        let block = self.channel[idx].block;
        let f_num = self.channel[idx].f_num;
        let nts = self.nts;
        self.channel[idx].ksv = (block << 1) | ((f_num >> (0x09 - nts)) as u8 & 0x01);
        let slot0 = self.channel[idx].slot_indices[0];
        let slot1 = self.channel[idx].slot_indices[1];
        self.update_envelope_ksl(slot0);
        self.update_envelope_ksl(slot1);
    }

    fn channel_restore_frequency(&mut self, idx: usize) {
        let f_num_reg = self.channel[idx].f_num_reg;
        let block_reg = self.channel[idx].block_reg;
        self.channel[idx].f_num = f_num_reg;
        self.channel[idx].block = block_reg;
        self.channel_update_frequency(idx);
    }

    fn channel_sync_4op(&mut self, idx: usize) {
        let pair_idx = self.channel[idx].pair_ch_index;
        let f_num = self.channel[idx].f_num;
        let block = self.channel[idx].block;
        self.channel[pair_idx].f_num = f_num;
        self.channel[pair_idx].block = block;
        self.channel_update_frequency(pair_idx);
    }

    fn channel_update_alg(&mut self, idx: usize) {
        let con = self.channel[idx].con;
        self.channel[idx].alg = con;
        let pair_idx = self.channel[idx].pair_ch_index;
        let pair_con = self.channel[pair_idx].con;
        let chtype = self.channel[idx].chtype;
        match chtype {
            ChType::Op4 => {
                self.channel[pair_idx].alg = 0x04 | (con << 1) | pair_con;
                self.channel[idx].alg = 0x08;
                self.set_channel_alg(pair_idx, false);
            }
            ChType::Op4_2 => {
                self.channel[idx].alg = 0x04 | (pair_con << 1) | con;
                self.channel[pair_idx].alg = 0x08;
                self.set_channel_alg(idx, false);
            }
            _ => {
                self.set_channel_alg(idx, false);
            }
        }
    }

    fn set_channel_4op(&mut self, data: u8) {
        for bit in 0u8..6 {
            let mut chnum = bit;
            if bit >= 3 {
                chnum += 9 - 3;
            }
            let idx = chnum as usize;
            if ((data >> bit) & 0x01) != 0 {
                self.channel[idx].chtype = ChType::Op4;
                self.channel[idx + 3].chtype = ChType::Op4_2;
                self.channel_sync_4op(idx);
                self.channel_update_alg(idx);
            } else {
                self.channel[idx].chtype = ChType::Op2;
                self.channel[idx + 3].chtype = ChType::Op2;
                self.channel_restore_frequency(idx + 3);
                self.channel_update_alg(idx);
                self.channel_update_alg(idx + 3);
            }
        }
    }

    fn write_slot20(&mut self, slot_idx: usize, data: u8) {
        let slot = &mut self.slot[slot_idx];
        if ((data >> 7) & 0x01) != 0 {
            slot.trem = AudioSource::tremolo();
        } else {
            slot.trem = AudioSource::zero();
        }
        slot.reg_vib = ((data >> 6) & 0x01) != 0;
        slot.reg_type = ((data >> 5) & 0x01) != 0;
        slot.reg_ksr = (data >> 4) & 0x01;
        slot.reg_mult = data & 0x0f;
    }

    fn write_slot40(&mut self, slot_idx: usize, data: u8) {
        {
            let slot = &mut self.slot[slot_idx];
            slot.reg_ksl = (data >> 6) & 0x03;
            slot.reg_tl = data & 0x3f;
        }
        self.update_envelope_ksl(slot_idx);
    }

    fn write_slot60(&mut self, slot_idx: usize, data: u8) {
        let slot = &mut self.slot[slot_idx];
        slot.reg_ar = (data >> 4) & 0x0f;
        slot.reg_dr = data & 0x0f;
    }

    fn write_slot80(&mut self, slot_idx: usize, data: u8) {
        let slot = &mut self.slot[slot_idx];
        slot.reg_sl = (data >> 4) & 0x0f;
        if slot.reg_sl == 0x0f {
            slot.reg_sl = 0x1f;
        }
        slot.reg_rr = data & 0x0f;
    }

    fn write_slot_e0(&mut self, slot_idx: usize, data: u8) {
        let newm = self.newm;
        let slot = &mut self.slot[slot_idx];
        slot.reg_wf = data & 0x07;
        if !newm {
            slot.reg_wf &= 0x03;
        }
    }

    fn write_channel_a0(&mut self, ch_idx: usize, data: u8) {
        let f_num_reg = self.channel[ch_idx].f_num_reg;
        self.channel[ch_idx].f_num_reg = (f_num_reg & 0x300) | data as u16;
        let chtype = self.channel[ch_idx].chtype;
        if chtype == ChType::Op4_2 {
            return;
        }
        self.channel_restore_frequency(ch_idx);
        if chtype == ChType::Op4 {
            self.channel_sync_4op(ch_idx);
        }
    }

    fn write_channel_b0(&mut self, ch_idx: usize, data: u8) {
        let f_num_reg = self.channel[ch_idx].f_num_reg;
        self.channel[ch_idx].f_num_reg = (f_num_reg & 0xff) | ((data as u16 & 0x03) << 8);
        self.channel[ch_idx].block_reg = (data >> 2) & 0x07;
        let chtype = self.channel[ch_idx].chtype;
        if chtype == ChType::Op4_2 {
            return;
        }
        self.channel_restore_frequency(ch_idx);
        if chtype == ChType::Op4 {
            self.channel_sync_4op(ch_idx);
        }
    }

    fn keyon_envelope(&mut self, ch_idx: usize, slot_idx: usize, is_pair: bool, type_: Egk) {
        let ch_idx = if is_pair {
            self.channel[ch_idx].pair_ch_index
        } else {
            ch_idx
        };
        let slot_idx = self.channel[ch_idx].slot_indices[slot_idx];
        self.slot[slot_idx].key |= type_ as u8;
    }

    fn keyoff_envelope(&mut self, ch_idx: usize, slot_idx: usize, is_pair: bool, type_: Egk) {
        let ch_idx = if is_pair {
            self.channel[ch_idx].pair_ch_index
        } else {
            ch_idx
        };
        let slot_idx = self.channel[ch_idx].slot_indices[slot_idx];
        self.slot[slot_idx].key &= !(type_ as u8);
    }

    fn update_channel_rhythm(&mut self, data: u8) {
        self.rhy = data & 0x3f;
        let rhy = self.rhy;
        if rhy & 0x20 != 0 {
            let slot_index = self.channel[6].slot_indices[1];
            self.channel[6].out[0] = AudioSource {
                slot_index,
                field: TargetField::SlotOut,
            };
            self.channel[6].out[1] = AudioSource {
                slot_index,
                field: TargetField::SlotOut,
            };
            self.channel[6].out[2] = AudioSource::default();
            self.channel[6].out[3] = AudioSource::default();
            let slot_index = self.channel[7].slot_indices[0];
            self.channel[7].out[0] = AudioSource {
                slot_index,
                field: TargetField::SlotOut,
            };
            self.channel[7].out[1] = AudioSource {
                slot_index,
                field: TargetField::SlotOut,
            };
            let slot_index = self.channel[7].slot_indices[1];
            self.channel[7].out[2] = AudioSource {
                slot_index,
                field: TargetField::SlotOut,
            };
            self.channel[7].out[3] = AudioSource {
                slot_index,
                field: TargetField::SlotOut,
            };
            let slot_index = self.channel[8].slot_indices[0];
            self.channel[8].out[0] = AudioSource {
                slot_index,
                field: TargetField::SlotOut,
            };
            self.channel[8].out[1] = AudioSource {
                slot_index,
                field: TargetField::SlotOut,
            };
            let slot_index = self.channel[8].slot_indices[1];
            self.channel[8].out[2] = AudioSource {
                slot_index,
                field: TargetField::SlotOut,
            };
            self.channel[8].out[3] = AudioSource {
                slot_index,
                field: TargetField::SlotOut,
            };
            for item in self.channel.iter_mut().take(9).skip(6) {
                item.chtype = ChType::Drum;
            }
            self.set_channel_alg(6, false);
            self.set_channel_alg(7, false);
            self.set_channel_alg(8, false);
            //hh
            if (rhy & 0x01) != 0 {
                self.keyon_envelope(7, 0, false, Egk::Drum);
            } else {
                self.keyoff_envelope(7, 0, false, Egk::Drum);
            }
            //tc
            if (rhy & 0x02) != 0 {
                self.keyon_envelope(8, 1, false, Egk::Drum);
            } else {
                self.keyoff_envelope(8, 1, false, Egk::Drum);
            }
            //tom
            if (rhy & 0x04) != 0 {
                self.keyon_envelope(8, 0, false, Egk::Drum);
            } else {
                self.keyoff_envelope(8, 0, false, Egk::Drum);
            }
            //sd
            if (rhy & 0x08) != 0 {
                self.keyon_envelope(7, 1, false, Egk::Drum);
            } else {
                self.keyoff_envelope(7, 1, false, Egk::Drum);
            }
            //bd
            if (rhy & 0x10) != 0 {
                self.keyon_envelope(6, 0, false, Egk::Drum);
                self.keyon_envelope(6, 1, false, Egk::Drum);
            } else {
                self.keyoff_envelope(6, 0, false, Egk::Drum);
                self.keyoff_envelope(6, 1, false, Egk::Drum);
            }
        } else {
            for chnum in 6..9 {
                self.channel[chnum].chtype = ChType::Op2;
                self.set_channel_alg(chnum, false);
                self.keyoff_envelope(chnum, 0, false, Egk::Drum);
                self.keyoff_envelope(chnum, 1, false, Egk::Drum);
            }
        }
    }

    fn keyon_channel(&mut self, ch_idx: usize) {
        let chtype = self.channel[ch_idx].chtype;
        if chtype == ChType::Op4 {
            self.keyon_envelope(ch_idx, 0, false, Egk::Norm);
            self.keyon_envelope(ch_idx, 1, false, Egk::Norm);
            self.keyon_envelope(ch_idx, 0, true, Egk::Norm);
            self.keyon_envelope(ch_idx, 1, true, Egk::Norm);
        } else if chtype == ChType::Op2 || self.channel[ch_idx].chtype == ChType::Drum {
            self.keyon_envelope(ch_idx, 0, false, Egk::Norm);
            self.keyon_envelope(ch_idx, 1, false, Egk::Norm);
        }
    }

    fn keyoff_channel(&mut self, ch_idx: usize) {
        let chtype = self.channel[ch_idx].chtype;
        if chtype == ChType::Op4 {
            self.keyoff_envelope(ch_idx, 0, false, Egk::Norm);
            self.keyoff_envelope(ch_idx, 1, false, Egk::Norm);
            self.keyoff_envelope(ch_idx, 0, true, Egk::Norm);
            self.keyoff_envelope(ch_idx, 1, true, Egk::Norm);
        } else if chtype == ChType::Op2 || chtype == ChType::Drum {
            self.keyoff_envelope(ch_idx, 0, false, Egk::Norm);
            self.keyoff_envelope(ch_idx, 1, false, Egk::Norm);
        }
    }

    fn write_channel_c0(&mut self, ch_idx: usize, data: u8) {
        self.channel[ch_idx].fb = (data & 0x0e) >> 1;
        self.channel[ch_idx].con = data & 0x01;
        if self.newm {
            self.channel_update_alg(ch_idx);
            self.channel[ch_idx].cha = if (data >> 4) & 0x01 != 0 { !0 } else { 0 };
            self.channel[ch_idx].chb = if (data >> 5) & 0x01 != 0 { !0 } else { 0 };
            self.channel[ch_idx].chc = if (data >> 6) & 0x01 != 0 { !0 } else { 0 };
            self.channel[ch_idx].chd = if (data >> 7) & 0x01 != 0 { !0 } else { 0 };
        } else {
            self.channel[ch_idx].alg = self.channel[ch_idx].con;
            self.set_channel_alg(ch_idx, false);
            self.channel[ch_idx].cha = !0;
            self.channel[ch_idx].chb = !0;
            self.channel[ch_idx].chc = 0;
            self.channel[ch_idx].chd = 0;
        }
    }

    fn clip_sample(&mut self, idx: usize) -> i16 {
        let sample = self.mixbuff[idx];
        sample.clamp(-32768, 32767) as i16
    }

    fn calc_slot_fb(&mut self, slot_idx: usize) {
        let ch_idx = self.slot[slot_idx].ch_index;
        let out = self.slot[slot_idx].out;
        let fb = self.channel[ch_idx].fb;
        if fb != 0x00 {
            let prout = self.slot[slot_idx].prout;
            self.slot[slot_idx].fbmod = (prout + out) >> (0x09 - fb);
        } else {
            self.slot[slot_idx].fbmod = 0;
        }
        self.slot[slot_idx].prout = out;
    }

    fn calc_envelope(&mut self, slot_idx: usize) {
        let mut reset: u8 = 0;
        let sft = KSLSHIFT
            .get(self.slot[slot_idx].reg_ksl as usize)
            .unwrap_or(&0);
        let eg_rout = self.slot[slot_idx].eg_rout;
        let reg_tl = self.slot[slot_idx].reg_tl as u16;
        let eg_ksl = self.slot[slot_idx].eg_ksl as u16;
        let target: AudioSource = self.slot[slot_idx].trem;
        let trem = self.target_to_value(target) as u16;
        self.slot[slot_idx].eg_out =
            (eg_rout as u32 + ((reg_tl as u32) << 2) + ((eg_ksl as u32) >> *sft) + trem as u32)
                as u16;

        let eg_gen = self.slot[slot_idx].eg_gen;
        let slot_key = self.slot[slot_idx].key;
        let reg_rate: u8 = if slot_key != 0 && eg_gen == EnvelopeGenNum::Release {
            reset = 1;
            self.slot[slot_idx].reg_ar
        } else {
            match eg_gen {
                EnvelopeGenNum::Attack => self.slot[slot_idx].reg_ar,
                EnvelopeGenNum::Decay => self.slot[slot_idx].reg_dr,
                EnvelopeGenNum::Sustain => {
                    let reg_type = self.slot[slot_idx].reg_type;
                    if !reg_type {
                        self.slot[slot_idx].reg_rr
                    } else {
                        0
                    }
                }
                EnvelopeGenNum::Release => self.slot[slot_idx].reg_rr,
            }
        };
        self.slot[slot_idx].pg_reset = reset as u32;
        let ch_idx = self.slot[slot_idx].ch_index;
        let ksv = self.channel[ch_idx].ksv;
        let ks = ksv >> ((self.slot[slot_idx].reg_ksr ^ 1) << 1);
        let nonzero = reg_rate != 0;
        let rate = ks + (reg_rate << 2);
        let rate_lo = rate & 0x03;
        let mut rate_hi = rate >> 2;
        if rate_hi & 0x10 != 0 {
            rate_hi = 0x0f;
        }
        let eg_shift = rate_hi + self.eg_add;
        let mut shift = 0;
        if nonzero {
            if rate_hi < 12 {
                let eg_state = self.eg_state;
                if eg_state != 0 {
                    match eg_shift {
                        12 => shift = 1,
                        13 => shift = (rate_lo >> 1) & 0x01,
                        14 => shift = rate_lo & 0x01,
                        _ => {}
                    }
                }
            } else {
                shift = (rate_hi & 0x03) + EG_INCSTEP[rate_lo as usize][self.eg_timer_lo as usize];
                if shift & 0x04 != 0 {
                    shift = 0x03;
                }
                if shift == 0 {
                    shift = self.eg_state;
                }
            }
        }
        let mut eg_rout_mut = self.slot[slot_idx].eg_rout;
        let mut eg_inc = 0;
        let mut eg_off = 0;
        // Instant attack
        if reset != 0 && rate_hi == 0x0f {
            eg_rout_mut = 0x00;
        }
        // Envelope off
        if (self.slot[slot_idx].eg_rout & 0x1f8) == 0x1f8 {
            eg_off = 1;
        }
        if eg_gen != EnvelopeGenNum::Attack && reset == 0 && eg_off != 0 {
            eg_rout_mut = 0x1ff;
        }
        match eg_gen {
            EnvelopeGenNum::Attack => {
                let eg_rout = self.slot[slot_idx].eg_rout;
                let slot_key = self.slot[slot_idx].key;
                if eg_rout == 0 {
                    self.slot[slot_idx].eg_gen = EnvelopeGenNum::Decay;
                } else if slot_key != 0 && shift > 0 && rate_hi != 0x0f {
                    eg_inc = !eg_rout >> (4 - shift);
                }
            }
            EnvelopeGenNum::Decay => {
                let eg_rout = self.slot[slot_idx].eg_rout;
                let reg_sl = self.slot[slot_idx].reg_sl as u16;
                if (eg_rout >> 4) == reg_sl {
                    self.slot[slot_idx].eg_gen = EnvelopeGenNum::Sustain;
                } else if eg_off == 0 && reset == 0 && shift > 0 {
                    eg_inc = 1 << (shift - 1);
                }
            }
            EnvelopeGenNum::Sustain | EnvelopeGenNum::Release => {
                if eg_off == 0 && reset == 0 && shift > 0 {
                    eg_inc = 1 << (shift - 1);
                }
            }
        }
        self.slot[slot_idx].eg_rout = (eg_rout_mut + eg_inc) & 0x1ff;
        // Key off
        if reset != 0 {
            self.slot[slot_idx].eg_gen = EnvelopeGenNum::Attack;
        }
        if self.slot[slot_idx].key == 0 {
            self.slot[slot_idx].eg_gen = EnvelopeGenNum::Release;
        }
    }

    fn generate_phase(&mut self, slot_idx: usize) {
        let ch_idx = self.slot[slot_idx].ch_index;
        let mut f_num = self.channel[ch_idx].f_num;

        let reg_vib = self.slot[slot_idx].reg_vib;
        if reg_vib {
            let mut range = (f_num >> 7) as i16 & 7;
            let vibpos = self.vibpos;

            if (vibpos & 3) == 0 {
                range = 0;
            } else if (vibpos & 1) != 0 {
                range >>= 1;
            }
            range >>= self.vibshift;

            if (vibpos & 4) != 0 {
                range = -range;
            }
            f_num = (f_num as i32 + range as i32) as u16;
        }
        let basefreq = ((f_num as u32) << self.channel[ch_idx].block) >> 1;
        let phase = (self.slot[slot_idx].pg_phase >> 9) as u16;
        let pg_reset = self.slot[slot_idx].pg_reset;
        if pg_reset != 0 {
            self.slot[slot_idx].pg_phase = 0;
        }
        let idx = self.slot[slot_idx].reg_mult as usize;
        if idx >= MT.len() {
            return;
        }
        self.slot[slot_idx].pg_phase = self.slot[slot_idx]
            .pg_phase
            .wrapping_add((basefreq.wrapping_mul(MT[idx] as u32)) >> 1);
        // Rhythm mode
        let noise = self.noise;
        self.slot[slot_idx].pg_phase_out = phase;

        if self.slot[slot_idx].slot_num == 13 {
            // hh
            self.rm_hh_bit2 = ((phase >> 2) & 1) as u8;
            self.rm_hh_bit3 = ((phase >> 3) & 1) as u8;
            self.rm_hh_bit7 = ((phase >> 7) & 1) as u8;
            self.rm_hh_bit8 = ((phase >> 8) & 1) as u8;
        }
        let rhy = self.rhy;
        if self.slot[slot_idx].slot_num == 17 && (rhy & 0x20) != 0 {
            // tc
            self.rm_tc_bit3 = ((phase >> 3) & 1) as u8;
            self.rm_tc_bit5 = ((phase >> 5) & 1) as u8;
        }
        if rhy & 0x20 != 0 {
            let rm_xor = (self.rm_hh_bit2 ^ self.rm_hh_bit7)
                | (self.rm_hh_bit3 ^ self.rm_tc_bit5)
                | (self.rm_tc_bit3 ^ self.rm_tc_bit5);

            let slot_num = self.slot[slot_idx].slot_num;
            match slot_num {
                13 => {
                    // hh
                    self.slot[slot_idx].pg_phase_out = (rm_xor as u16) << 9;
                    if rm_xor ^ (noise & 1) as u8 != 0 {
                        self.slot[slot_idx].pg_phase_out |= 0xd0;
                    } else {
                        self.slot[slot_idx].pg_phase_out |= 0x34;
                    }
                }
                16 => {
                    // sd
                    self.slot[slot_idx].pg_phase_out = (self.rm_hh_bit8 as u16) << 9
                        | ((self.rm_hh_bit8 as u16 ^ (noise & 1) as u16) << 8);
                }
                17 => {
                    // tc
                    self.slot[slot_idx].pg_phase_out = (rm_xor as u16) << 9 | 0x80;
                }
                _ => {}
            }
        }
        let n_bit = ((noise >> 14) ^ noise) & 0x01;
        self.noise = (noise >> 1) | (n_bit << 22);
    }

    fn generate_slot(&mut self, slot_idx: usize) {
        let reg_wf = self.slot[slot_idx].reg_wf;
        if let Some(func) = ENVELOPE_SIN.get(reg_wf as usize) {
            let target = self.slot[slot_idx].mod_;
            let val = self.target_to_value(target) as u16;
            let pg_phase_out = self.slot[slot_idx].pg_phase_out;
            let eg_out = self.slot[slot_idx].eg_out;
            self.slot[slot_idx].out = func(pg_phase_out.wrapping_add(val), eg_out);
        }
    }

    #[allow(unused)]
    fn generate(&mut self, buf: &mut [i16; 2]) {
        let mut samples: [i16; 4] = [0, 0, 0, 0];
        self.generate_4ch(&mut samples);
        buf[0] = samples[0];
        buf[1] = samples[1];
    }

    fn process_slot(&mut self, slot_idx: usize) {
        self.calc_slot_fb(slot_idx);
        self.calc_envelope(slot_idx);
        self.generate_phase(slot_idx);
        self.generate_slot(slot_idx);
    }

    fn generate_4ch(&mut self, buf4: &mut [i16; 4]) {
        buf4[1] = self.clip_sample(1);
        buf4[3] = self.clip_sample(3);
        for slot_idx in 0..15 {
            self.process_slot(slot_idx);
        }
        let mut mix: [i32; 2] = [0, 0];
        for ch_idx in 0..18 {
            let mut accm: i32 = 0;
            for k in 0..4 {
                let target = self.channel[ch_idx].out[k];
                accm += self.target_to_value(target) as i32;
            }
            mix[0] += ((accm as i16) & self.channel[ch_idx].cha as i16) as i32;
            mix[1] += ((accm as i16) & self.channel[ch_idx].chc as i16) as i32;
        }
        self.mixbuff[0] = mix[0];
        self.mixbuff[2] = mix[1];

        for slot_idx in 15..18 {
            self.process_slot(slot_idx);
        }

        buf4[0] = self.clip_sample(0);
        buf4[2] = self.clip_sample(2);

        for slot_idx in 18..33 {
            self.process_slot(slot_idx);
        }

        let mut mix: [i32; 2] = [0, 0];
        for ch_idx in 0..18 {
            let mut accm: i32 = 0;
            for k in 0..4 {
                let target = self.channel[ch_idx].out[k];
                accm += self.target_to_value(target) as i32;
            }
            mix[0] += ((accm as i16) & self.channel[ch_idx].chb as i16) as i32;
            mix[1] += ((accm as i16) & self.channel[ch_idx].chd as i16) as i32;
        }
        self.mixbuff[1] = mix[0];
        self.mixbuff[3] = mix[1];

        for slot_idx in 33..36 {
            self.process_slot(slot_idx);
        }
        if (self.timer & 0x3f) == 0x3f {
            let tremolopos = self.tremolopos;
            self.tremolopos = (tremolopos + 1) % 210;
        }
        if self.tremolopos < 105 {
            let tremolopos = self.tremolopos;
            let tremoloshift = self.tremoloshift;
            self.tremolo = tremolopos >> tremoloshift;
        } else {
            let tremolopos = self.tremolopos;
            let tremoloshift = self.tremoloshift;
            self.tremolo = (210 - tremolopos) >> tremoloshift;
        }

        if (self.timer & 0x3ff) == 0x3ff {
            let vibpos = self.vibpos;
            self.vibpos = (vibpos + 1) & 7;
        }

        let t1 = self.timer.wrapping_add(1);
        self.timer = t1;

        if self.eg_state != 0 {
            let mut shift = 0;
            while shift < 13 && ((self.eg_timer >> shift) & 1) == 0 {
                shift += 1;
            }
            self.eg_add = if shift > 12 { 0 } else { shift + 1 };
            let eg_timer_u8 = self.eg_timer as u8;
            self.eg_timer_lo = eg_timer_u8 & 0x3;
        }

        let eg_timerrem = self.eg_timerrem;
        let eg_state = self.eg_state;
        let eg_timer = self.eg_timer;
        if eg_timerrem != 0 || eg_state != 0 {
            if eg_timer == 0xfffffffff {
                self.eg_timer = 0;
                self.eg_timerrem = 1;
            } else {
                let v1 = self.eg_timer.wrapping_add(1);
                self.eg_timer = v1;
                self.eg_timerrem = 0;
            }
        }

        self.eg_state ^= 1;

        loop {
            let idx: usize = min(self.writebuf_cur as usize, OPL_WRITEBUF_SIZE as usize - 1);
            let time = self.writebuf[idx].time;
            let writebuf_samplecnt = self.writebuf_samplecnt;
            if time > writebuf_samplecnt {
                break;
            }
            if (self.writebuf[idx].reg & 0x200) == 0 {
                break;
            }
            self.writebuf[idx].reg &= 0x1ff;
            let reg = self.writebuf[idx].reg;
            let data = self.writebuf[idx].data;
            self.write_reg(reg, data);
            self.writebuf_cur = ((idx + 1) % OPL_WRITEBUF_SIZE as usize) as u32;
        }
        self.writebuf_samplecnt += 1;
    }

    fn generate_4ch_resampled(&mut self, buf4: &mut [i16; 4]) {
        let rateratio = self.rateratio;
        if rateratio <= 0 {
            buf4.fill(0);
            return;
        }
        let mut samplecnt = self.samplecnt;
        let mut samples: [i16; 4] = [0, 0, 0, 0];
        while samplecnt >= rateratio {
            self.oldsamples[0] = self.samples[0];
            self.oldsamples[1] = self.samples[1];
            self.oldsamples[2] = self.samples[2];
            self.oldsamples[3] = self.samples[3];
            self.generate_4ch(&mut samples);
            self.samples[0] = samples[0];
            self.samples[1] = samples[1];
            self.samples[2] = samples[2];
            self.samples[3] = samples[3];
            samplecnt -= rateratio;
        }
        for i in 0..4 {
            buf4[i] = ((self.oldsamples[i] as i32 * (rateratio - samplecnt)
                + self.samples[i] as i32 * samplecnt)
                / rateratio) as i16;
        }
        samplecnt += 1 << RSM_FRAC;
        self.samplecnt = samplecnt;
    }

    fn generate_resampled(&mut self, buf: &mut [i16; 2]) {
        let mut samples: [i16; 4] = [0, 0, 0, 0];
        self.generate_4ch_resampled(&mut samples);
        buf[0] = samples[0];
        buf[1] = samples[1];
    }

    fn reset(&mut self, samplerate: u32) {
        // for slotnum in 0..NUM_SLOTS {
        for (slotnum, item) in self.slot.iter_mut().enumerate().take(NUM_SLOTS) {
            item.mod_ = AudioSource::default();
            item.eg_rout = 0x1ff;
            item.eg_out = 0x1ff;
            item.eg_gen = EnvelopeGenNum::Release;
            item.trem = AudioSource::default();
            item.slot_num = slotnum as u8;
        }
        for channum in 0..NUM_CHANNELS {
            let idx = CH_SLOT[channum] as usize;
            self.channel[channum].slot_indices[0] = idx;
            self.channel[channum].slot_indices[1] = idx + 3;
            self.slot[idx].ch_index = channum;
            let ii = min(idx + 3, self.slot.len() - 1);
            self.slot[ii].ch_index = channum;

            if (channum % 9) < 3 {
                let kk = min(channum + 3, self.channel.len() - 1);
                self.channel[channum].pair_ch_index = kk;
            } else if (channum % 9) < 6 {
                self.channel[channum].pair_ch_index = channum - 3;
            }
            self.channel[channum].out[0] = AudioSource::default();
            self.channel[channum].out[1] = AudioSource::default();
            self.channel[channum].out[2] = AudioSource::default();
            self.channel[channum].out[3] = AudioSource::default();
            self.channel[channum].chtype = ChType::Op2;
            self.channel[channum].cha = 0xffff;
            self.channel[channum].chb = 0xffff;
            self.channel[channum].ch_num = channum as u8;
            self.set_channel_alg(channum, false);
        }
        self.noise = 1;
        self.rateratio = ((((samplerate as u64) << RSM_FRAC) / 49716).max(1)) as i32;
        self.tremoloshift = 4;
        self.vibshift = 1;
        self.port = 0;
        self.timer1_preset = 0;
        self.timer2_preset = 0;
        self.timer1_counter = 0;
        self.timer2_counter = 0;
        self.timer1_overflow = false;
        self.timer2_overflow = false;
        self.timer1_enabled = false;
        self.timer2_enabled = false;
        self.timer1_masked = false;
        self.timer2_masked = false;
        self.io_wait_cycles = 0;
    }

    fn write_reg_buffered(&mut self, v: u8) {
        let reg = self.port;
        let buf_last = self.writebuf_last as usize;
        if buf_last >= self.writebuf.len() {
            return;
        }

        if (self.writebuf[buf_last].reg & 0x200) != 0 {
            let flushed_reg = self.writebuf[buf_last].reg & 0x1ff;
            let flushed_data = self.writebuf[buf_last].data;
            self.write_reg(flushed_reg, flushed_data);

            self.writebuf_cur = (buf_last as u32 + 1) % OPL_WRITEBUF_SIZE;
            let time = self.writebuf[buf_last].time;
            self.writebuf_samplecnt = time;
        }

        self.writebuf[buf_last].reg = reg | 0x200;
        self.writebuf[buf_last].data = v;

        let time2 = self.writebuf_samplecnt;
        let time1 = self.writebuf_lasttime + OPL_WRITEBUF_DELAY;
        let time1 = if time1 < time2 { time2 } else { time1 };

        self.writebuf[buf_last].time = time1;
        self.writebuf_lasttime = time1;
        let writebuf_last = self.writebuf_last;
        self.writebuf_last = (writebuf_last + 1) % OPL_WRITEBUF_SIZE;
    }

    fn target_to_value(&self, target: AudioSource) -> i16 {
        match target.field {
            TargetField::Zero => 0,
            TargetField::SlotFbmod => self.slot[target.slot_index].fbmod,
            TargetField::SlotOut => self.slot[target.slot_index].out,
            TargetField::Tremolo => self.tremolo as i16,
        }
    }

    fn adlib_io_wait_cycles(&self) -> u64 {
        let f = if self.cpu_freq_hz_cache == 0 {
            DEFAULT_FREQUENCY
        } else {
            self.cpu_freq_hz_cache
        };
        f.saturating_add(500_000) / 1_000_000
    }
}
