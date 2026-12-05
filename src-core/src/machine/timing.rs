// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/timing.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use crate::types::{Timer, TimerCalleeId, FPS, PC98_DEFAULT_FREQUENCY};
use std::mem;

#[cfg(debug_assertions)]
#[allow(unused)]
use crate::types::LOGGING_ENABLED;
#[cfg(debug_assertions)]
#[allow(unused)]
use std::sync::atomic::Ordering;

pub struct Timing {
    frequency_hz: u64,
    timers: Vec<Timer>,
    cpu_cycles: u64,
    remaining_cpu_cycles: u64,
    next_fire_cycle: u64,
    pending_callees: Vec<TimerCalleeId>,
}

impl Default for Timing {
    fn default() -> Self {
        Self::new()
    }
}

impl Timing {
    pub fn new() -> Timing {
        Timing {
            frequency_hz: PC98_DEFAULT_FREQUENCY,
            timers: Vec::new(),
            cpu_cycles: 0,
            remaining_cpu_cycles: 0,
            next_fire_cycle: 0,
            pending_callees: Vec::new(),
        }
    }

    pub fn clear_timers(&mut self) {
        self.timers.clear();
        self.pending_callees.clear();
        self.cpu_cycles = 0;
        self.remaining_cpu_cycles = 0;
        self.next_fire_cycle = u64::MAX;
    }

    pub fn reset_cycles(&mut self, cpu_cycles: u64) {
        self.cpu_cycles = cpu_cycles;
        let v = self.frequency_hz / FPS;
        self.remaining_cpu_cycles = v;
    }

    pub fn remaining_cycles(&self) -> u64 {
        self.remaining_cpu_cycles
    }

    pub fn has_ready_event(&self) -> bool {
        !self.pending_callees.is_empty()
    }

    pub fn take_callees(&mut self) -> Vec<TimerCalleeId> {
        mem::take(&mut self.pending_callees)
    }

    pub fn next_fire_cycle(&self) -> u64 {
        self.next_fire_cycle
    }

    pub fn cycles(&self) -> u64 {
        self.cpu_cycles
    }

    fn calculate_next_fire_cycles(&mut self) {
        let mut next_fire = u64::MAX;
        for timer in self.timers.iter_mut() {
            if !timer.enabled || timer.interval == 0 {
                continue;
            }
            let nc = timer.previous + timer.interval;
            if nc < next_fire {
                next_fire = nc;
            }
        }
        self.next_fire_cycle = next_fire;
    }

    fn prepare_callees(&mut self) {
        let cur = self.cpu_cycles;
        for timer in self.timers.iter_mut() {
            if !timer.enabled || timer.interval == 0 {
                continue;
            }
            if cur > timer.previous && (cur - timer.previous) >= timer.interval.saturating_mul(100)
            {
                timer.previous = cur - timer.interval;
            }
            while cur >= timer.previous.saturating_add(timer.interval) {
                self.pending_callees.push(timer.callee_id);
                timer.previous += timer.interval;
            }
        }
    }

    pub fn update(&mut self, cpu_cycles: u64) {
        let prev = self.cpu_cycles;
        self.cpu_cycles = cpu_cycles;
        self.remaining_cpu_cycles = self.remaining_cpu_cycles.saturating_sub(cpu_cycles - prev);

        if self.next_fire_cycle <= self.cpu_cycles {
            self.prepare_callees();
            self.calculate_next_fire_cycles();
        }
    }

    pub fn add_timer(&mut self, mut timer: Timer) -> u32 {
        let freq = self.frequency_hz as f64;
        let hz = timer.interval as f64;
        let interval = (freq / hz) as u64;
        timer.interval = interval;
        timer.hz = hz as u64;
        timer.previous = self.cpu_cycles;
        self.timers.push(timer);
        self.timers.len() as u32 - 1
    }

    pub fn update_interval_freq(&mut self, tnum: u32, frequency: f64) {
        let freq = self.frequency_hz;
        if let Some(tmr) = self.timers.get_mut(tnum as usize) {
            if frequency.is_infinite() || frequency.is_nan() || frequency <= 0.0 {
                return;
            }
            tmr.interval = (freq as f64 / frequency) as u64;
            tmr.hz = frequency as u64;
            self.calculate_next_fire_cycles();
        } else {
            panic!("updateIntervalFreq() failed");
        }
    }

    pub fn update_interval(&mut self, tnum: u32, interval: u64) {
        if let Some(tmr) = self.timers.get_mut(tnum as usize) {
            tmr.interval = interval;
            tmr.hz = 0;
            self.calculate_next_fire_cycles();
        } else {
            panic!("updateInterval() failed");
        }
    }

    pub fn enable_timer(&mut self, tnum: u32) {
        let cur = self.cpu_cycles;
        if let Some(tmr) = self.timers.get_mut(tnum as usize) {
            tmr.enabled = true;
            tmr.previous = cur;
            self.calculate_next_fire_cycles();
        } else {
            panic!("timerEnable() failed");
        }
    }

    pub fn disable_timer(&mut self, tnum: u32) {
        if let Some(tmr) = self.timers.get_mut(tnum as usize) {
            tmr.enabled = false;
            self.calculate_next_fire_cycles();
        } else {
            panic!("timerDisable() failed");
        }
    }

    pub fn freq(&self) -> u64 {
        self.frequency_hz
    }

    pub fn set_freq(&mut self, freq: u64) {
        let freq = freq.max(1);
        self.frequency_hz = freq;
        for timer in self.timers.iter_mut() {
            if timer.hz != 0 {
                timer.interval = ((freq as f64 / timer.hz as f64) as u64).max(1);
            }
        }
        self.calculate_next_fire_cycles();
    }
}
