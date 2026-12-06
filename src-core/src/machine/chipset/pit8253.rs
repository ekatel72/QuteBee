// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/chipset/i8253.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use crate::machine::Timing;
use crate::types::{Timer, TimerCalleeId};

const MINIMUM_COUNTER_F: f32 = 50.0;
pub const PIT_PC98_FREQUENCY_10MHZ: f64 = 2_457_600.0;
const PC98_BEEP_CHANNEL: usize = 1;
#[cfg(test)]
const MS_PER_PIT_TICK: f32 = 1000.0 / PIT_PC98_FREQUENCY_10MHZ as f32;

pub struct Pit8253WriteResult {
    pub transitions: Vec<Transition>,
    pub clear_irq0: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transition {
    pub offset_ms: f32,
    pub state: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PitMode {
    InterruptOnTerminalCount,
    OneShot,
    RateGenerator,
    SquareWave,
    SoftwareStrobe,
    HardwareStrobe,
}

impl PitMode {
    pub fn from_u8(mode: u8) -> PitMode {
        match mode {
            0 => PitMode::InterruptOnTerminalCount,
            1 => PitMode::OneShot,
            2 => PitMode::RateGenerator,
            3 => PitMode::SquareWave,
            4 => PitMode::SoftwareStrobe,
            5 => PitMode::HardwareStrobe,
            _ => PitMode::SquareWave,
        }
    }
}

#[derive(Debug)]
struct PitCounter {
    mode: PitMode,
    output_state: bool,
    gate: bool,
    counting: bool,
    phase_ms: f32,
    period_ms: f32,
    half_ms: f32,
    new_period_ms: f32,
    new_half_ms: f32,
    mode1_awaiting_count: bool,
    mode1_awaiting_trigger: bool,
    mode1_pending_ms: f32,
    mode3_active: bool,
    mode3_retain_phase: bool,
    reload_count: i32,
    new_reload_count: i32,
    ms_per_tick: f32,
}

impl Default for PitCounter {
    fn default() -> Self {
        Self::new(PIT_PC98_FREQUENCY_10MHZ)
    }
}

impl PitCounter {
    pub fn new(base_freq: f64) -> Self {
        Self {
            mode: PitMode::RateGenerator,
            output_state: true,
            gate: false,
            counting: false,
            phase_ms: 0.0,
            period_ms: 0.0,
            half_ms: 0.0,
            new_period_ms: 0.0,
            new_half_ms: 0.0,
            mode1_awaiting_count: false,
            mode1_awaiting_trigger: false,
            mode1_pending_ms: 0.0,
            mode3_active: false,
            mode3_retain_phase: false,
            reload_count: 0x10000,
            new_reload_count: 0x10000,
            ms_per_tick: (1000.0 / base_freq) as f32,
        }
    }

    pub fn current_count(&self) -> u16 {
        self.current_count_with_offset(0.0)
    }

    pub fn current_count_with_offset(&self, extra_ms: f32) -> u16 {
        let extra_ms = extra_ms.max(0.0);
        let rem: u64 = match self.mode {
            PitMode::SquareWave => {
                if self.period_ms <= 0.0 || self.reload_count <= 0 {
                    return 0;
                }
                let phase = if self.mode3_active {
                    self.phase_ms + extra_ms
                } else {
                    self.phase_ms
                };
                let elapsed_ticks = (phase.max(0.0) / self.ms_per_tick) as u64;
                let even_count = (self.reload_count & !1) as u64;
                if even_count == 0 {
                    0
                } else {
                    even_count - (elapsed_ticks.saturating_mul(2) % even_count)
                }
            }
            PitMode::RateGenerator => {
                if self.period_ms <= 0.0 || self.reload_count <= 0 {
                    return 0;
                }
                let phase = if self.counting {
                    self.phase_ms + extra_ms
                } else {
                    self.phase_ms
                };
                let elapsed_ticks = (phase.max(0.0) / self.ms_per_tick) as u64;
                let period = (self.reload_count as u64).max(1);
                period - (elapsed_ticks % period)
            }
            PitMode::OneShot | PitMode::HardwareStrobe => {
                if self.mode1_awaiting_count {
                    return 0;
                }
                if self.mode1_awaiting_trigger {
                    return (self.new_reload_count.max(0) & 0xFFFF) as u16;
                }
                if self.period_ms <= 0.0 || self.reload_count <= 0 {
                    return 0;
                }
                let phase = if self.counting {
                    (self.phase_ms + extra_ms).min(self.period_ms)
                } else {
                    self.phase_ms
                };
                if phase >= self.period_ms {
                    0
                } else {
                    let elapsed_ticks = (phase.max(0.0) / self.ms_per_tick) as i32;
                    (self.reload_count - elapsed_ticks).max(0) as u64
                }
            }
            PitMode::InterruptOnTerminalCount | PitMode::SoftwareStrobe => {
                if self.period_ms <= 0.0 || self.reload_count <= 0 {
                    return 0;
                }
                let phase = if self.counting {
                    (self.phase_ms + extra_ms).min(self.period_ms)
                } else {
                    self.phase_ms
                };
                if phase >= self.period_ms {
                    0
                } else {
                    let elapsed_ticks = (phase.max(0.0) / self.ms_per_tick) as i32;
                    (self.reload_count - elapsed_ticks).max(0) as u64
                }
            }
        };
        (rem & 0xFFFF) as u16
    }

    pub fn advance(&mut self, duration_ms: f32) -> Vec<Transition> {
        if duration_ms <= 0.0 {
            return Vec::new();
        }
        let mut out = Vec::new();
        match self.mode {
            PitMode::InterruptOnTerminalCount | PitMode::OneShot => {
                self.advance_countdown(duration_ms, &mut out);
            }
            PitMode::SoftwareStrobe | PitMode::HardwareStrobe => {
                self.advance_strobe(duration_ms, &mut out);
            }
            PitMode::RateGenerator => {
                self.advance_oscillator(duration_ms, &mut out, false);
            }
            PitMode::SquareWave => {
                self.advance_oscillator(duration_ms, &mut out, true);
            }
        }
        out
    }

    fn emit(&mut self, state: bool, offset_ms: f32, out: &mut Vec<Transition>) {
        if self.output_state == state {
            return;
        }
        self.output_state = state;
        out.push(Transition { offset_ms, state });
    }

    fn advance_countdown(&mut self, duration_ms: f32, out: &mut Vec<Transition>) {
        if !self.counting {
            return;
        }
        if self.phase_ms + duration_ms >= self.period_ms {
            let delay = (self.period_ms - self.phase_ms).max(0.0);
            self.emit(true, delay, out);
            self.counting = false;
            self.phase_ms = self.period_ms;
        } else {
            self.phase_ms += duration_ms;
        }
    }

    fn advance_strobe(&mut self, duration_ms: f32, out: &mut Vec<Transition>) {
        if !self.counting {
            return;
        }
        if self.phase_ms + duration_ms >= self.period_ms {
            let delay = (self.period_ms - self.phase_ms).max(0.0);
            self.emit(false, delay, out);
            self.emit(true, delay + self.ms_per_tick, out);
            self.counting = false;
            self.phase_ms = self.period_ms;
        } else {
            self.phase_ms += duration_ms;
        }
    }

    fn advance_oscillator(
        &mut self,
        mut duration_ms: f32,
        out: &mut Vec<Transition>,
        square: bool,
    ) {
        let active = if square {
            self.mode3_active
        } else {
            self.counting
        };
        if !active || self.period_ms <= 0.0 {
            return;
        }
        let mut time_base = 0.0f32;
        while duration_ms > 0.0 {
            if self.phase_ms >= self.period_ms && self.period_ms > 0.0 {
                if !self.output_state {
                    self.emit(true, time_base, out);
                }
                self.phase_ms %= self.period_ms;
            }
            if self.phase_ms >= self.half_ms {
                // LOW segment, ending at full-period boundary
                if self.phase_ms + duration_ms >= self.period_ms {
                    let delay = (self.period_ms - self.phase_ms).max(0.0);
                    time_base += delay;
                    duration_ms -= delay;
                    self.phase_ms = 0.0;
                    self.period_ms = self.new_period_ms;
                    self.reload_count = self.new_reload_count;
                    self.half_ms = if square {
                        self.new_half_ms
                    } else {
                        (self.period_ms - self.ms_per_tick).max(0.0)
                    };
                    self.emit(true, time_base, out);
                } else {
                    self.phase_ms += duration_ms;
                    duration_ms = 0.0;
                }
            } else {
                // HIGH segment, ending at half-period boundary
                if self.phase_ms + duration_ms >= self.half_ms {
                    let delay = (self.half_ms - self.phase_ms).max(0.0);
                    time_base += delay;
                    duration_ms -= delay;
                    if square {
                        self.period_ms = self.new_period_ms;
                        self.half_ms = self.new_half_ms;
                        self.reload_count = self.new_reload_count;
                    }
                    self.phase_ms = self.half_ms;
                    self.emit(false, time_base, out);
                } else {
                    self.phase_ms += duration_ms;
                    duration_ms = 0.0;
                }
            }
        }
    }

    /// Ultrasonic reload invalidation: stop oscillation as DOSBox-Staging does.
    pub fn invalidate(&mut self) {
        if self.mode3_active && !self.output_state {
            self.output_state = true;
        }
        self.mode3_active = false;
        self.mode3_retain_phase = true;
        self.counting = false;
    }

    pub fn write_control(&mut self, new_mode: PitMode) -> Vec<Transition> {
        let mut out = Vec::new();
        self.mode = new_mode;
        self.counting = false;
        self.phase_ms = 0.0;
        match self.mode {
            PitMode::InterruptOnTerminalCount => {
                self.emit(false, 0.0, &mut out);
            }
            PitMode::OneShot | PitMode::HardwareStrobe => {
                self.emit(true, 0.0, &mut out);
                self.mode1_awaiting_count = true;
                self.mode1_awaiting_trigger = false;
            }
            PitMode::RateGenerator | PitMode::SquareWave | PitMode::SoftwareStrobe => {
                self.emit(true, 0.0, &mut out);
                self.mode3_active = false;
                self.mode3_retain_phase = false;
            }
        }
        out
    }

    pub fn write_count(&mut self, count: i32) -> Vec<Transition> {
        let mut out = Vec::new();
        let effective_count = if count == 0 { 0x10000 } else { count };
        let duration_ms = self.ms_per_tick * effective_count as f32;

        match self.mode {
            PitMode::InterruptOnTerminalCount => {
                if self.output_state {
                    self.emit(false, 0.0, &mut out);
                }
                self.phase_ms = 0.0;
                self.period_ms = duration_ms;
                self.reload_count = effective_count;
                self.new_reload_count = effective_count;
                self.counting = self.gate;
            }
            PitMode::SoftwareStrobe => {
                self.phase_ms = 0.0;
                self.period_ms = duration_ms;
                self.reload_count = effective_count;
                self.new_reload_count = effective_count;
                self.counting = self.gate;
            }
            PitMode::OneShot | PitMode::HardwareStrobe => {
                self.mode1_pending_ms = duration_ms;
                self.new_reload_count = effective_count;
                if self.mode1_awaiting_count {
                    self.mode1_awaiting_count = false;
                    self.mode1_awaiting_trigger = true;
                }
            }
            PitMode::RateGenerator => {
                self.new_period_ms = duration_ms;
                self.new_reload_count = effective_count;
                if !self.counting {
                    self.period_ms = self.new_period_ms;
                    self.reload_count = self.new_reload_count;
                    self.half_ms = (self.period_ms - self.ms_per_tick).max(0.0);
                    if self.gate {
                        self.phase_ms = 0.0;
                        self.counting = true;
                        self.emit(true, 0.0, &mut out);
                    }
                }
            }

            PitMode::SquareWave => {
                let effective_count_u = if count == 0 { 0x10000 } else { count as usize };
                let effective_count_f = effective_count_u as f32;
                if effective_count_f > 0.0 && effective_count_f < MINIMUM_COUNTER_F {
                    self.invalidate();
                    return out;
                }
                self.new_period_ms = duration_ms;
                self.new_half_ms = self.ms_per_tick * effective_count_u.div_ceil(2) as f32;
                self.new_reload_count = effective_count;
                if !self.mode3_active {
                    self.period_ms = self.new_period_ms;
                    self.half_ms = self.new_half_ms;
                    self.reload_count = self.new_reload_count;
                    if self.gate {
                        if !self.mode3_retain_phase {
                            self.phase_ms = 0.0;
                            self.emit(true, 0.0, &mut out);
                        }
                        self.mode3_active = true;
                        self.mode3_retain_phase = false;
                    }
                }
            }
        }
        out
    }

    pub fn enable_gate(&mut self, new_gate: bool) -> Vec<Transition> {
        let mut out = Vec::new();
        let rising = !self.gate && new_gate;
        let falling = self.gate && !new_gate;
        self.gate = new_gate;

        match self.mode {
            PitMode::InterruptOnTerminalCount | PitMode::SoftwareStrobe => {
                if rising && !self.counting && self.period_ms > 0.0 {
                    self.counting = true;
                } else if falling {
                    self.counting = false;
                }
            }
            PitMode::OneShot => {
                if rising && !self.mode1_awaiting_count && !self.mode1_awaiting_trigger {
                    self.phase_ms = 0.0;
                    self.period_ms = self.mode1_pending_ms;
                    self.reload_count = self.new_reload_count;
                    self.counting = true;
                    self.emit(false, 0.0, &mut out);
                } else if rising && self.mode1_awaiting_trigger {
                    self.phase_ms = 0.0;
                    self.period_ms = self.mode1_pending_ms;
                    self.reload_count = self.new_reload_count;
                    self.mode1_awaiting_trigger = false;
                    self.counting = true;
                    self.emit(false, 0.0, &mut out);
                }
            }
            PitMode::HardwareStrobe => {
                if rising && !self.mode1_awaiting_count && !self.mode1_awaiting_trigger {
                    self.phase_ms = 0.0;
                    self.period_ms = self.mode1_pending_ms;
                    self.reload_count = self.new_reload_count;
                    self.counting = true;
                } else if rising && self.mode1_awaiting_trigger {
                    self.phase_ms = 0.0;
                    self.period_ms = self.mode1_pending_ms;
                    self.reload_count = self.new_reload_count;
                    self.mode1_awaiting_trigger = false;
                    self.counting = true;
                }
            }
            PitMode::RateGenerator => {
                if falling {
                    self.counting = false;
                    self.emit(true, 0.0, &mut out);
                } else if rising {
                    self.phase_ms = 0.0;
                    self.period_ms = self.new_period_ms;
                    self.reload_count = self.new_reload_count;
                    self.half_ms = (self.period_ms - self.ms_per_tick).max(0.0);
                    self.counting = true;
                    self.emit(true, 0.0, &mut out);
                }
            }
            PitMode::SquareWave => {
                if falling {
                    self.mode3_active = false;
                    self.mode3_retain_phase = false;
                    self.emit(true, 0.0, &mut out);
                } else if rising {
                    self.phase_ms = 0.0;
                    self.period_ms = self.new_period_ms;
                    self.half_ms = self.new_half_ms;
                    self.reload_count = self.new_reload_count;
                    self.mode3_active = true;
                    self.mode3_retain_phase = false;
                    self.emit(true, 0.0, &mut out);
                }
            }
        }
        out
    }
}

pub struct Pit8253Response {
    pub i8259_irq: Option<u8>,
    pub transitions: Vec<Transition>,
}

#[derive(Debug, Default)]
pub struct Pit8253 {
    active: [u8; 3usize],
    counter: [i32; 3usize],
    reload: [i32; 3usize],
    mode: [u8; 3usize],
    dataflipflop: [u8; 3usize],
    rlmode: [u8; 3usize],
    latch: [u16; 3usize],
    latched: [bool; 3usize],
    out: [u8; 3usize],
    last_out: [u8; 3usize],
    last_cpu_cycles: u64,
    cpu_freq: u64,
    base_freq: f64,
    pending_irq0: bool,
    gate: [bool; 3usize],
    gate_prev: [bool; 3usize],
    waiting_trigger: [bool; 3usize],
    fired: [bool; 3usize],
    pit_counter: PitCounter,
    last_pit2_event_cpu_cycles: u64,
    pit_clock_frac: f64,
}

impl Pit8253 {
    pub const PC98_PORTS: &'static [u16] =
        &[0x71, 0x73, 0x75, 0x77, 0x3FD9, 0x3FDB, 0x3FDD, 0x3FDF];

    pub fn new() -> Pit8253 {
        Pit8253 {
            base_freq: PIT_PC98_FREQUENCY_10MHZ,
            gate: [true, true, true],
            gate_prev: [true, true, true],
            ..Default::default()
        }
    }

    #[cfg(test)]
    pub fn set_gate(&mut self, channel: usize, high: bool, cpu_cycles: u64) -> Vec<Transition> {
        let mut transitions = Vec::new();
        if channel < 3 {
            self.gate[channel] = high;
            if channel == PC98_BEEP_CHANNEL {
                transitions.extend(self.sync_pit2(cpu_cycles, |pit| pit.enable_gate(high)));
            }
        }
        transitions
    }

    pub fn init(&mut self, timing: &mut Timing) {
        *self = Pit8253::new();
        self.base_freq = PIT_PC98_FREQUENCY_10MHZ;
        self.cpu_freq = timing.freq();
        self.last_cpu_cycles = 0;
        self.gate = [true, true, true];
        self.gate_prev = [true, true, true];

        // ch0: system timer (mode 3, reload=0x10000)
        self.mode[0] = 3;
        self.rlmode[0] = 3;
        self.reload[0] = 0x10000;
        self.counter[0] = 0x10000;
        self.active[0] = 1;
        self.out[0] = 1;
        // ch1: BEEP (mode 3, 2.4576MHz / 1229 ≈ 2000Hz)
        self.mode[1] = 3;
        self.rlmode[1] = 3;
        self.reload[1] = 1229;
        self.counter[1] = 1229;
        self.active[1] = 1;
        self.out[1] = 1;
        self.pit_counter = PitCounter::new(PIT_PC98_FREQUENCY_10MHZ);
        let _ = self.pit_counter.write_control(PitMode::SquareWave);
        let _ = self.pit_counter.write_count(1229);
        let _ = self.pit_counter.enable_gate(true);
        // ch2: RS-232C (mode 3)
        self.mode[2] = 3;
        self.rlmode[2] = 3;
        self.reload[2] = 0x10000;
        self.counter[2] = 0x10000;
        self.active[2] = 0;
        self.out[2] = 1;

        let timer = Timer {
            interval: 48000,
            previous: 0,
            callee_id: TimerCalleeId::I8253,
            enabled: true,
            hz: 0,
        };
        timing.add_timer(timer);
    }

    pub fn set_cpu_freq(&mut self, cpu_freq: u64) {
        self.cpu_freq = cpu_freq.max(1);
    }

    fn advance_counters_to(&mut self, cpu_cycles: u64) {
        let elapsed_cpu = cpu_cycles.saturating_sub(self.last_cpu_cycles);
        self.last_cpu_cycles = cpu_cycles;
        if self.cpu_freq == 0 || elapsed_cpu == 0 {
            return;
        }

        let pit_per_cpu = self.base_freq / self.cpu_freq as f64;
        let exact_clocks = elapsed_cpu as f64 * pit_per_cpu + self.pit_clock_frac;
        let pit_clocks = exact_clocks.floor() as i32;
        self.pit_clock_frac = exact_clocks - pit_clocks as f64;

        if pit_clocks > 0 {
            for i in 0..3 {
                if self.active[i] != 0 {
                    let gated_mode = matches!(self.mode[i], 0 | 2 | 3 | 4);
                    if !self.gate[i] && gated_mode {
                        continue;
                    }
                    match self.mode[i] {
                        0 => {
                            let next = self.counter[i] as i64 - pit_clocks as i64;
                            if next <= 0 {
                                if !self.fired[i] {
                                    self.fired[i] = true;
                                    self.out[i] = 1;
                                    self.last_out[i] = 1;
                                    if i == 0 {
                                        self.pending_irq0 = true;
                                    }
                                }
                                // Real i8253/uPD8253C continues counting down past 0,
                                // wrapping 0 -> 0xFFFF -> 0xFFFE ... while OUT stays HIGH.
                                self.counter[i] = next.rem_euclid(0x1_0000) as i32;
                            } else {
                                self.counter[i] = next as i32;
                            }
                        }
                        1 => {
                            let next = self.counter[i] as i64 - pit_clocks as i64;
                            if next <= 0 {
                                if !self.fired[i] {
                                    self.fired[i] = true;
                                    self.out[i] = 1;
                                    self.last_out[i] = 1;
                                    self.waiting_trigger[i] = true;
                                }
                                self.counter[i] = next.rem_euclid(0x1_0000) as i32;
                            } else {
                                self.counter[i] = next as i32;
                            }
                        }
                        2 => {
                            self.counter[i] -= pit_clocks;
                            let reload = self.reload[i].max(1);
                            while self.counter[i] <= 0 {
                                self.last_out[i] = self.out[i];
                                self.out[i] ^= 1;
                                if i == 0 {
                                    self.pending_irq0 = true;
                                }
                                self.counter[i] += reload;
                            }
                        }
                        3 => {
                            self.counter[i] -= pit_clocks;
                            if self.counter[i] <= 0 {
                                let reload = self.reload[i].max(1);
                                let mut toggle_count = 0;
                                while self.counter[i] <= 0 {
                                    self.counter[i] += reload;
                                    toggle_count += 1;
                                }
                                if toggle_count % 2 != 0 {
                                    self.last_out[i] = self.out[i];
                                    self.out[i] ^= 1;
                                }
                                if i == 0 && (toggle_count >= 2 || self.out[i] != self.last_out[i])
                                {
                                    self.pending_irq0 = true;
                                }
                            }
                        }
                        4 => {
                            let next = self.counter[i] as i64 - pit_clocks as i64;
                            if next <= 0 {
                                if !self.fired[i] {
                                    self.fired[i] = true;
                                    self.out[i] = 0;
                                    self.last_out[i] = 0;
                                    if i == 0 {
                                        self.pending_irq0 = true;
                                    }
                                }
                                self.counter[i] = next.rem_euclid(0x1_0000) as i32;
                            } else {
                                self.counter[i] = next as i32;
                            }
                        }
                        5 => {
                            let next = self.counter[i] as i64 - pit_clocks as i64;
                            if next <= 0 {
                                if !self.fired[i] {
                                    self.fired[i] = true;
                                    self.out[i] = 0;
                                    self.last_out[i] = 0;
                                    self.waiting_trigger[i] = true;
                                    if i == 0 {
                                        self.pending_irq0 = true;
                                    }
                                }
                                self.counter[i] = next.rem_euclid(0x1_0000) as i32;
                            } else {
                                self.counter[i] = next as i32;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        for i in 0..3 {
            if matches!(self.mode[i], 1 | 5)
                && !self.gate_prev[i]
                && self.gate[i]
                && self.waiting_trigger[i]
            {
                self.counter[i] = self.reload[i];
                let start_out = if self.mode[i] == 1 { 0 } else { 1 };
                self.out[i] = start_out;
                self.last_out[i] = start_out;
                self.active[i] = 1;
                self.fired[i] = false;
                self.waiting_trigger[i] = false;
            }
            self.gate_prev[i] = self.gate[i];
        }
    }

    pub fn tick(&mut self, cpu_cycles: u64) -> Pit8253Response {
        self.advance_counters_to(cpu_cycles);
        let mut response = Pit8253Response {
            i8259_irq: if self.pending_irq0 {
                self.pending_irq0 = false;
                Some(0)
            } else {
                None
            },
            transitions: Vec::new(),
        };
        response
            .transitions
            .extend(self.advance_pit2_if_needed(cpu_cycles));
        response
    }

    pub fn write(&mut self, portnum: u16, value: u8, cpu_cycles: u64) -> Pit8253WriteResult {
        self.advance_counters_to(cpu_cycles);
        let reg = ((portnum >> 1) & 3) as usize;
        self.write_reg(reg, value, cpu_cycles)
    }

    fn write_reg(&mut self, reg: usize, value: u8, cpu_cycles: u64) -> Pit8253WriteResult {
        // Always advance speaker PIT channel to `cpu_cycles` so `last_pit2_event_cpu_cycles`
        // stays strictly synchronized with `DataBus::last_pit_cpu_cycles` even when writing
        // non-speaker channels (e.g. ch0/ch2) or the first byte of a 2-byte reload.
        let window_start = self.last_pit2_event_cpu_cycles;
        let mut transitions = self.advance_pit2_if_needed(cpu_cycles);
        let write_offset_ms = if self.cpu_freq != 0 {
            (cpu_cycles.saturating_sub(window_start) as f64 / self.cpu_freq as f64 * 1000.0) as f32
        } else {
            0.0
        };
        let mut clear_irq0 = false;
        match reg {
            0..=2 => {
                let mut loaded = false;
                match self.rlmode[reg] {
                    1 => {
                        self.reload[reg] = value as i32;
                        if self.reload[reg] == 0 {
                            self.reload[reg] = 65536;
                        }
                        self.counter[reg] = self.reload[reg];
                        self.active[reg] = 1;
                        loaded = true;
                    }
                    2 => {
                        self.reload[reg] = (value as i32) << 8;
                        if self.reload[reg] == 0 {
                            self.reload[reg] = 65536;
                        }
                        self.counter[reg] = self.reload[reg];
                        self.active[reg] = 1;
                        loaded = true;
                    }
                    3 => {
                        if self.dataflipflop[reg] == 0 {
                            self.reload[reg] = (self.reload[reg] & 0xFF00) | value as i32;
                        } else {
                            self.reload[reg] = (self.reload[reg] & 0x00FF) | ((value as i32) << 8);
                            self.counter[reg] = self.reload[reg];
                            if self.reload[reg] == 0 {
                                self.reload[reg] = 65536;
                                self.counter[reg] = 65536;
                            }
                            self.active[reg] = 1;
                            loaded = true;
                        }
                        self.dataflipflop[reg] ^= 1;
                    }
                    _ => {}
                }
                if loaded {
                    if reg == 0 {
                        self.pending_irq0 = false;
                        clear_irq0 = true;
                    }
                    if reg == PC98_BEEP_CHANNEL {
                        let reload = self.reload[reg];
                        let mut action_trans = self.pit_counter.write_count(reload);
                        for t in &mut action_trans {
                            t.offset_ms += write_offset_ms;
                        }
                        transitions.extend(action_trans);
                    } else {
                        self.fired[reg] = false;
                        match self.mode[reg] {
                            0 => {
                                self.out[reg] = 0;
                                self.active[reg] = 1;
                            }
                            1 | 5 => {
                                self.out[reg] = 1;
                                self.waiting_trigger[reg] = true;
                                self.active[reg] = 0;
                            }
                            2 | 3 => {
                                self.out[reg] = 1;
                            }
                            4 => {
                                self.out[reg] = 1;
                                self.active[reg] = 1;
                            }
                            _ => {}
                        }
                    }
                }
            }
            3 => {
                let sel: usize = value as usize >> 6;
                if sel == 3 {
                    return Pit8253WriteResult {
                        transitions,
                        clear_irq0,
                    };
                }

                let rl: u8 = (value >> 4) & 3u8;
                if rl == 0 {
                    if !self.latched[sel] {
                        if sel == PC98_BEEP_CHANNEL {
                            self.latch[sel] = self.pit_counter.current_count();
                        } else {
                            self.latch[sel] = self.counter[sel] as u16;
                        }
                        self.latched[sel] = true;
                        self.dataflipflop[sel] = 0;
                    }
                } else {
                    self.rlmode[sel] = rl;
                    self.latched[sel] = false;
                    self.active[sel] = 0;
                    self.fired[sel] = false;
                    self.mode[sel] = (value >> 1) & 7u8;
                    if self.mode[sel] & 0x02 != 0 {
                        self.mode[sel] &= 3;
                    }
                    match self.mode[sel] {
                        0 => self.out[sel] = 0,
                        1..=5 => self.out[sel] = 1,
                        _ => {}
                    }
                    if sel == 0 {
                        self.pending_irq0 = false;
                        clear_irq0 = true;
                    }
                    if sel == PC98_BEEP_CHANNEL {
                        let mode = PitMode::from_u8(self.mode[sel]);
                        let mut action_trans = self.pit_counter.write_control(mode);
                        for t in &mut action_trans {
                            t.offset_ms += write_offset_ms;
                        }
                        transitions.extend(action_trans);
                    }
                    self.dataflipflop[sel] = 0;
                }
            }
            _ => {}
        }
        Pit8253WriteResult {
            transitions,
            clear_irq0,
        }
    }

    pub fn read(&mut self, portnum: u16, cpu_cycles: u64) -> u8 {
        self.advance_counters_to(cpu_cycles);
        let reg = ((portnum >> 1) & 3) as usize;
        self.read_reg(reg, cpu_cycles)
    }

    fn read_reg(&mut self, reg: usize, cpu_cycles: u64) -> u8 {
        if reg == 3 {
            return 0xFF;
        }

        let value = if self.latched[reg] {
            self.latch[reg]
        } else if reg == PC98_BEEP_CHANNEL {
            self.current_pit2_count(cpu_cycles)
        } else {
            self.counter[reg] as u16
        };

        match self.rlmode[reg] {
            1 => {
                self.latched[reg] = false;
                value as u8
            }
            2 => {
                self.latched[reg] = false;
                (value >> 8) as u8
            }
            _ => {
                if self.dataflipflop[reg] == 0 {
                    self.dataflipflop[reg] = 1;
                    value as u8
                } else {
                    self.dataflipflop[reg] = 0;
                    self.latched[reg] = false;
                    (value >> 8) as u8
                }
            }
        }
    }

    fn current_pit2_count(&self, cpu_cycles: u64) -> u16 {
        let extra_ms = if self.cpu_freq != 0 {
            let elapsed = cpu_cycles.saturating_sub(self.last_pit2_event_cpu_cycles);
            (elapsed as f64 / self.cpu_freq as f64 * 1000.0) as f32
        } else {
            0.0
        };
        self.pit_counter.current_count_with_offset(extra_ms)
    }

    pub fn reset_cpu_cycles(&mut self, cpu_cycles: u64) {
        self.last_cpu_cycles = cpu_cycles;
        self.last_pit2_event_cpu_cycles = cpu_cycles;
    }

    pub fn sync_pit2_to(&mut self, cpu_cycles: u64) -> Vec<Transition> {
        self.advance_pit2_if_needed(cpu_cycles)
    }

    fn advance_pit2_if_needed(&mut self, cpu_cycles: u64) -> Vec<Transition> {
        let mut transitions = Vec::new();
        if self.cpu_freq != 0 {
            let elapsed = cpu_cycles.saturating_sub(self.last_pit2_event_cpu_cycles);
            self.last_pit2_event_cpu_cycles = cpu_cycles;
            if elapsed > 0 {
                let elapsed_ms = (elapsed as f64 / self.cpu_freq as f64 * 1000.0) as f32;
                if elapsed_ms > 0.0 {
                    transitions.extend(self.pit_counter.advance(elapsed_ms));
                }
            }
        } else {
            self.last_pit2_event_cpu_cycles = cpu_cycles;
        }
        transitions
    }

    #[cfg(test)]
    fn sync_pit2<F>(&mut self, cpu_cycles: u64, action: F) -> Vec<Transition>
    where
        F: FnOnce(&mut PitCounter) -> Vec<Transition>,
    {
        let window_start = self.last_pit2_event_cpu_cycles;
        let mut transitions = self.advance_pit2_if_needed(cpu_cycles);
        let mut action_trans = action(&mut self.pit_counter);
        if self.cpu_freq != 0 {
            let elapsed = cpu_cycles.saturating_sub(window_start);
            let offset_ms = (elapsed as f64 / self.cpu_freq as f64 * 1000.0) as f32;
            for t in &mut action_trans {
                t.offset_ms += offset_ms;
            }
        }
        transitions.extend(action_trans);
        transitions
    }

    #[cfg(debug_assertions)]
    pub fn debug_summary(&self) -> String {
        format!(
            "pending_irq0={} ch0(act={} mode={} cnt={} rld={} out={} gate={} wait={} fired={}) \
             ch1(act={} mode={} cnt={} rld={} out={}) ch2(act={} mode={} cnt={})",
            self.pending_irq0,
            self.active[0],
            self.mode[0],
            self.counter[0],
            self.reload[0],
            self.out[0],
            self.gate[0],
            self.waiting_trigger[0],
            self.fired[0],
            self.active[1],
            self.mode[1],
            self.counter[1],
            self.reload[1],
            self.out[1],
            self.active[2],
            self.mode[2],
            self.counter[2],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_pit() -> Pit8253 {
        let mut pit = Pit8253::new();
        pit.cpu_freq = PIT_PC98_FREQUENCY_10MHZ as u64; // 1 CPU cycle == 1 PIT clock
        pit.last_cpu_cycles = 0;
        pit
    }

    fn channel_port(channel: u16) -> u16 {
        0x71 + (channel & 3) * 2
    }

    /// Helper: write control word then reload value for a PC-98 PIT channel (0..=2).
    fn setup_channel(pit: &mut Pit8253, channel: u16, mode: u8, reload: u16) {
        let sel = ((channel as u8) & 3) << 6;
        let rl = 3u8 << 4;
        let m = (mode & 7) << 1;
        let port = channel_port(channel);
        let _ = pit.write(0x77, sel | rl | m, 0);
        let _ = pit.write(port, (reload & 0xFF) as u8, 0);
        let _ = pit.write(port, (reload >> 8) as u8, 0);
    }

    #[test]
    fn test_mode2_channel_zero_crossing_count() {
        let mut pit = make_pit();
        setup_channel(&mut pit, 0, 2, 10); // Mode 2, reload=10 on channel 0
        pit.set_gate(0, true, 0);

        let resp = pit.tick(100);
        assert!(resp.i8259_irq.is_some(), "IRQ should fire on channel 0");
    }

    #[test]
    fn test_mode0_channel_zero_crossing_once() {
        let mut pit = make_pit();
        setup_channel(&mut pit, 0, 0, 5); // Mode 0, reload=5 on channel 0
        pit.set_gate(0, true, 0);

        let resp = pit.tick(10);
        assert!(
            resp.i8259_irq.is_some(),
            "IRQ should fire once on channel 0"
        );

        // Counter continues free-running past 0 (wrapping mod 65536), without re-firing IRQ0.
        let resp2 = pit.tick(20);
        assert!(resp2.i8259_irq.is_none(), "IRQ should not fire again");

        let resp3 = pit.tick(70_000);
        assert!(
            resp3.i8259_irq.is_none(),
            "IRQ should not re-fire even after 16-bit wrap-around"
        );
    }

    #[test]
    fn test_mode0_counter_wraps_and_freeruns_after_terminal_count() {
        let mut pit = make_pit();
        setup_channel(&mut pit, 0, 0, 5); // Mode 0, reload=5, rl=LSB+MSB
        pit.set_gate(0, true, 0);

        // Exactly at terminal count (5 clocks): counter == 0, OUT == 1, IRQ0 fires once.
        let r0 = pit.tick(5);
        assert_eq!(r0.i8259_irq, Some(0));
        assert_eq!(pit.out[0], 1);
        let _ = pit.write(0x77, 0x00, 5); // latch ch0
        let lo0 = pit.read(0x71, 5);
        let hi0 = pit.read(0x71, 5);
        assert_eq!(u16::from_le_bytes([lo0, hi0]), 0x0000);

        // 1 clock past terminal count: wraps to 0xFFFF, no second IRQ0.
        let r1 = pit.tick(6);
        assert!(r1.i8259_irq.is_none());
        let _ = pit.write(0x77, 0x00, 6);
        let lo1 = pit.read(0x71, 6);
        let hi1 = pit.read(0x71, 6);
        assert_eq!(u16::from_le_bytes([lo1, hi1]), 0xFFFF);

        // 100 clocks past terminal count: counter == 0x10000 - 100 == 0xFF9C, still no IRQ0.
        let r2 = pit.tick(105);
        assert!(r2.i8259_irq.is_none());
        let _ = pit.write(0x77, 0x00, 105);
        let lo2 = pit.read(0x71, 105);
        let hi2 = pit.read(0x71, 105);
        assert_eq!(u16::from_le_bytes([lo2, hi2]), 0xFF9C);

        // Unlatched direct port 0x71 reads (as used for RNG seeding) return non-zero changing values.
        let b1 = pit.read(0x71, 120);
        let b2 = pit.read(0x71, 137);
        assert!(b1 != 0 || b2 != 0);

        // Loading a fresh count re-arms Mode 0 and fires IRQ0 once again.
        let _ = pit.write(0x71, 10, 140);
        let _ = pit.write(0x71, 0, 140);
        assert_eq!(pit.out[0], 0);
        let r3 = pit.tick(149);
        assert!(r3.i8259_irq.is_none());
        let r4 = pit.tick(150);
        assert_eq!(r4.i8259_irq, Some(0));
        assert_eq!(pit.out[0], 1);
    }

    #[test]
    fn test_mode4_counter_freeruns_without_refiring_irq0() {
        let mut pit = make_pit();
        setup_channel(&mut pit, 0, 4, 8);
        pit.set_gate(0, true, 0);

        let r1 = pit.tick(10);
        assert_eq!(r1.i8259_irq, Some(0));
        assert_eq!(pit.counter[0], 0xFFFE);

        let r2 = pit.tick(70_000);
        assert!(r2.i8259_irq.is_none());
    }

    #[test]
    fn test_mode1_one_shot_gate_trigger() {
        let mut pit = make_pit();
        // Use ch2 (non-BEEP counter channel) to test counter-based Mode 1 gate trigger
        setup_channel(&mut pit, 2, 1, 10);
        pit.set_gate(2, false, 0);
        pit.gate_prev[2] = false;

        assert_eq!(pit.out[2], 1);
        assert!(pit.waiting_trigger[2]);

        pit.set_gate(2, true, 0);
        let _ = pit.tick(5);
        assert_eq!(pit.out[2], 0);

        let _ = pit.tick(15);
        assert_eq!(pit.out[2], 1);
    }

    #[test]
    fn test_mode4_software_strobe() {
        let mut pit = make_pit();
        setup_channel(&mut pit, 2, 4, 5);
        pit.set_gate(2, true, 0);

        let resp = pit.tick(10);
        assert!(resp.i8259_irq.is_none(), "channel 2 should not trigger IRQ");
    }

    #[test]
    fn test_mode5_hardware_strobe_gate_trigger() {
        let mut pit = make_pit();
        setup_channel(&mut pit, 2, 5, 10);
        pit.set_gate(2, false, 0);
        pit.gate_prev[2] = false;
        pit.waiting_trigger[2] = true;

        pit.set_gate(2, true, 0);
        let resp = pit.tick(5);
        assert_eq!(pit.out[2], 1);
        assert!(resp.i8259_irq.is_none());

        let resp2 = pit.tick(15);
        assert_eq!(pit.out[2], 0);
        assert!(resp2.i8259_irq.is_none());
    }

    #[test]
    fn mode3_advance_generates_expected_transitions() {
        let mut pc = PitCounter::default();
        // Mode3, reload=2000 @ 2.4576MHz => period_ms ≈ 0.814 ms => 10ms ≈ 12.3 periods => ~24 transitions
        let _ = pc.write_control(PitMode::SquareWave);
        let _ = pc.write_count(2000);
        let _ = pc.enable_gate(true);

        let trans = pc.advance(10.0);
        assert!(
            !trans.is_empty(),
            "advance(10.0) should generate transitions, got 0"
        );
        assert!(
            trans.len() >= 20 && trans.len() <= 28,
            "expected ~24 transitions for ~12 periods, got {}: {:?}",
            trans.len(),
            trans
        );

        for i in 1..trans.len() {
            assert!(
                trans[i].offset_ms > trans[i - 1].offset_ms,
                "offsets must be strictly increasing: {:?}",
                trans
            );
        }
    }

    #[test]
    fn mode3_flips_average_near_zero() {
        use crate::machine::modules::audio::pcspeaker::{
            PcSpeaker, PC_SPEAKER_GATE_TIMER2, PC_SPEAKER_USE_TIMER2,
        };
        use crate::types::SAMPLE_RATE;

        let cpu_freq = PIT_PC98_FREQUENCY_10MHZ as u64;
        let mut pit = Pit8253::new();
        pit.cpu_freq = cpu_freq;
        pit.last_cpu_cycles = 0;

        let _ = pit.write(0x77, 0x76, 0); // sel=1 (BEEP), rl=3 (LSB+MSB), mode=3
        let _ = pit.write(0x73, 200, 0); // LSB = 200
        let res = pit.write(0x73, 0x00, 0); // MSB = 0 -> reload = 200 (~12.3 kHz)

        let mut spk = PcSpeaker::new();
        spk.select_gate(PC_SPEAKER_USE_TIMER2);
        spk.set_gate_state(PC_SPEAKER_GATE_TIMER2, 1);
        spk.record_direct_event(0, 1, true);
        spk.add_transitions(&res.transitions);
        spk.add_transitions(&pit.set_gate(1, true, 0));

        let cycles_per_tick = (PIT_PC98_FREQUENCY_10MHZ / SAMPLE_RATE * 50.0) as u64;
        let samples_per_tick = cycles_per_tick as f64 / cpu_freq as f64 * SAMPLE_RATE;

        for step in 1..=10u64 {
            let now = step * cycles_per_tick;
            let res = pit.tick(now);
            spk.add_transitions(&res.transitions);
            spk.accumulate_pit_tick_samples(samples_per_tick);
            spk.tick(now, cpu_freq);
        }
        spk.flush_samples();

        let s = spk.drain_samples();
        assert!(!s.is_empty(), "speaker should produce samples");
        let peak = s.iter().fold(0.0f32, |acc, &v| acc.max(v.abs()));
        assert!(
            peak > 0.05,
            "expected non-silent square wave output, got peak={}",
            peak
        );
        let avg = s.iter().sum::<f32>() / s.len() as f32;
        assert!(
            avg.abs() < 0.1,
            "average should be near zero under rapid toggling, got {}",
            avg
        );
    }

    #[test]
    fn mode3_shorter_reload_does_not_skip_low_half_period() {
        let mut pc = PitCounter::default();
        let _ = pc.write_control(PitMode::SquareWave);
        let _ = pc.write_count(2000); // old_half_ms = 1000 ticks
        let _ = pc.enable_gate(true);

        let _ = pc.advance(MS_PER_PIT_TICK * 200.0);
        let _ = pc.write_count(200); // new_period = 200 ticks, new_half = 100 ticks

        let trans = pc.advance(MS_PER_PIT_TICK * 850.0);
        assert_eq!(
            trans.len(),
            1,
            "expected only HIGH->LOW transition, got {:?}",
            trans
        );
        assert!(
            !trans[0].state,
            "output should remain LOW during the new LOW half-period"
        );
        assert!(!pc.output_state, "output_state should be LOW");

        let trans2 = pc.advance(MS_PER_PIT_TICK * 60.0);
        assert_eq!(
            trans2.len(),
            1,
            "expected LOW->HIGH transition, got {:?}",
            trans2
        );
        assert!(trans2[0].state, "output should transition back to HIGH");
    }

    #[test]
    fn mode3_current_count_and_unlatched_read() {
        let mut pit = make_pit();
        // Mode 3 on channel 1 (BEEP), reload = 1000
        setup_channel(&mut pit, 1, 3, 1000);
        let _ = pit.set_gate(1, true, 0);

        assert_eq!(pit.pit_counter.current_count(), 1000);

        // Direct read without latch command should return live count (at cycle 100 => 1000 - 200 = 800)
        let lo = pit.read(0x73, 100);
        let hi = pit.read(0x73, 100);
        let live = u16::from_le_bytes([lo, hi]);
        assert_eq!(live, 800);

        // Deferred reload while active should not alter current_count before boundary
        let _ = pit.write(0x73, (200 & 0xFF) as u8, 100);
        let _ = pit.write(0x73, (200 >> 8) as u8, 100);
        let _ = pit.write(0x77, 0x40, 100); // latch ch1 (sel=1, rl=0)
        let lo_l = pit.read(0x73, 200);
        let hi_l = pit.read(0x73, 200);
        assert_eq!(u16::from_le_bytes([lo_l, hi_l]), 800);
    }

    #[test]
    fn pc98_pit_24576khz_ports_and_irq0() {
        let mut timing = Timing::new();
        timing.set_freq(10_000_000); // V30 10MHz
        let mut pit = Pit8253::new();
        pit.init(&mut timing);

        // ch0 = mode 0, LSB+MSB, reload = 2457 (約 1ms @ 2.4576MHz)
        let r = pit.write(0x77, 0x30, 0);
        assert!(r.clear_irq0);
        let _ = pit.write(0x71, (2457 & 0xFF) as u8, 0);
        let r2 = pit.write(0x71, (2457 >> 8) as u8, 0);
        assert!(r2.clear_irq0);

        // 0.5ms (= 5000 CPU cycles)
        let resp1 = pit.tick(5_000);
        assert!(resp1.i8259_irq.is_none());
        let _ = pit.write(0x77, 0x00, 5_000);
        let lo = pit.read(0x71, 5_000);
        let hi = pit.read(0x71, 5_000);
        let rem = u16::from_le_bytes([lo, hi]);
        assert!(
            rem > 1100 && rem < 1350,
            "unexpected remaining count: {rem}"
        );

        // 1.1ms (= 11000 CPU cycles)
        let resp2 = pit.tick(11_000);
        assert_eq!(resp2.i8259_irq, Some(0));
    }

    #[test]
    fn pc98_pit_ch1_beep_24576khz_transitions() {
        let mut timing = Timing::new();
        timing.set_freq(10_000_000); // V30 10MHz
        let mut pit = Pit8253::new();
        pit.init(&mut timing);

        let resp = pit.tick(100_000);
        assert!(
            resp.transitions.len() >= 36 && resp.transitions.len() <= 44,
            "expected ~40 transitions at ~2000Hz in 10ms, got {}",
            resp.transitions.len()
        );

        let _ = pit.write(0x77, 0x76, 100_000); // sel=1, rl=3, mode=3
        let _ = pit.write(0x73, (2458 & 0xFF) as u8, 100_000);
        let _ = pit.write(0x73, (2458 >> 8) as u8, 100_000);

        let resp2 = pit.tick(200_000);
        assert!(
            resp2.transitions.len() >= 18 && resp2.transitions.len() <= 22,
            "expected ~20 transitions at ~1000Hz in 10ms, got {}",
            resp2.transitions.len()
        );
    }

    #[test]
    fn test_pc98_ch0_write_does_not_desync_ch1_beep_transitions() {
        let mut timing = Timing::new();
        timing.set_freq(10_000_000);
        let mut pit = Pit8253::new();
        pit.init(&mut timing);

        // Configure ch1 (BEEP) to Mode 0, LSB-only (0x50 -> port 0x77)
        let _ = pit.write(0x77, 0x50, 0);
        // Write 100 PIT clocks (~40.69 us = ~407 CPU cycles @ 10MHz) to ch1
        let r1 = pit.write(0x73, 100, 1000);
        assert!(r1.transitions.is_empty() || !r1.transitions.last().unwrap().state);

        // Write to ch0 (port 0x71) at cycle 1600 (after ch1 expired at ~1407)
        let r2 = pit.write(0x71, 0xFF, 1600);
        assert_eq!(r2.transitions.len(), 1);
        assert!(r2.transitions[0].state);
        assert!(
            (r2.transitions[0].offset_ms - (100.0 / 2457.6)).abs() < 0.002,
            "unexpected transition offset: {:?}",
            r2.transitions[0]
        );
        assert_eq!(pit.last_pit2_event_cpu_cycles, 1600);
    }
}
