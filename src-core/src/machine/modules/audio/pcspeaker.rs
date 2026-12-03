// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/modules/audio/pcspeaker.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use std::collections::VecDeque;

use crate::machine::chipset::pit8253::Transition;
use crate::types::{FPS, SAMPLE_RATE};

#[cfg(debug_assertions)]
#[allow(unused)]
use crate::types::LOGGING_ENABLED;
#[cfg(debug_assertions)]
#[allow(unused)]
use std::sync::atomic::Ordering;

pub const PC_SPEAKER_GATE_TIMER2: u8 = 1;
pub const PC_SPEAKER_USE_TIMER2: u8 = 1;
pub const PC_SPEAKER_USE_DIRECT: u8 = 0;
const PC_SPEAKER_GATE_DIRECT: u8 = 0;
const POSITIVE_AMPLITUDE: f32 = 0.2f32;
const NEGATIVE_AMPLITUDE: f32 = -0.2f32;
const NEUTRAL_AMPLITUDE: f32 = 0.0f32;
const SINC_OVERSAMPLING_FACTOR: usize = 32;
const SINC_FILTER_DURATION_US: usize = 3125; // 3.125 ms
const SINC_FILTER_QUALITY: usize =
    (SAMPLE_RATE as usize * SINC_FILTER_DURATION_US).div_ceil(1_000_000); // =150
const SINC_LUT_SIZE: usize = SINC_FILTER_QUALITY * SINC_OVERSAMPLING_FACTOR; // =4800
const WAVEFORM_SIZE: usize = ((SAMPLE_RATE as usize) / (FPS as usize)) + SINC_FILTER_QUALITY; // =800+150=950
const SINC_AMPLITUDE_FADE: f32 = 0.999f32;
const REFERENCE_SAMPLE_RATE: f64 = 32000.0;
const REFERENCE_CUTOFF_MARGIN: f64 = 0.2;

#[derive(Debug)]
pub struct PcSpeaker {
    gate_select: u8,
    gate: [u8; 2],
    prev_gate_direct: u8,
    prev_amplitude: f32,
    sample_buffer: Vec<f32>,
    last_cpu_cycles: u64,
    pit_clocks_accumulated: f64,
    direct_events: Vec<(u64, u8, bool)>,
    waveform: VecDeque<f32>,
    sinc_lut: Vec<f32>,
    integrator_state: f32,
    speaker_enabled: bool,
    pending_output_samples: usize,
    timer2_output_state: bool,
    pit_tick_samples_accumulated: f64,
    volume: f32,
}

impl Default for PcSpeaker {
    fn default() -> Self {
        Self::new()
    }
}

impl PcSpeaker {
    pub fn new() -> PcSpeaker {
        let sinc_lut = Self::build_sinc_lut();
        PcSpeaker {
            gate_select: PC_SPEAKER_GATE_DIRECT,
            gate: [0; 2],
            prev_gate_direct: 0,
            prev_amplitude: NEUTRAL_AMPLITUDE,
            sample_buffer: Vec::with_capacity(4096),
            last_cpu_cycles: 0,
            pit_clocks_accumulated: 0.0,
            direct_events: Vec::with_capacity(256),
            waveform: VecDeque::from(vec![0.0f32; WAVEFORM_SIZE]),
            sinc_lut,
            integrator_state: 0.0,
            speaker_enabled: false,
            pending_output_samples: 0,
            timer2_output_state: true,
            pit_tick_samples_accumulated: 0.0,
            volume: 1.0,
        }
    }

    pub fn reset_cpu_cycles(&mut self, cpu_cycles: u64) {
        self.last_cpu_cycles = cpu_cycles;
    }

    pub fn set_gate_state(&mut self, gate: u8, value: u8) {
        if gate >= 2 {
            return;
        }
        self.gate[gate as usize] = value;
    }

    pub fn record_direct_event(&mut self, _cycles: u64, value: u8, enabled: bool) {
        self.gate[PC_SPEAKER_GATE_DIRECT as usize] = value;
        self.speaker_enabled = enabled;
        if value != self.prev_gate_direct {
            let amp = self.compute_target_amplitude();
            self.add_impulse(self.pit_tick_samples_accumulated, amp);
            self.prev_gate_direct = value;
        }
    }

    pub fn select_gate(&mut self, value: u8) {
        self.gate_select = value;
    }

    pub fn tick(&mut self, cpu_cycles: u64, cpu_freq_hz: u64) {
        let elapsed_cpu = cpu_cycles.saturating_sub(self.last_cpu_cycles);
        self.last_cpu_cycles = cpu_cycles;
        let elapsed_samples_f = if cpu_freq_hz == 0 {
            0.0
        } else {
            elapsed_cpu as f64 / cpu_freq_hz as f64 * SAMPLE_RATE
        };
        let total_samples_f = elapsed_samples_f + self.pit_clocks_accumulated;
        let output_samples = total_samples_f.floor() as usize;
        self.pit_clocks_accumulated = total_samples_f - output_samples as f64;
        self.direct_events.clear();
        self.pending_output_samples += output_samples;
        self.flush_samples();
        self.pit_tick_samples_accumulated = self.pit_clocks_accumulated;
    }

    pub fn flush_samples(&mut self) {
        if self.pending_output_samples > 0 {
            self.generate_samples(self.pending_output_samples);
            self.pending_output_samples = 0;
        }
    }

    pub fn drain_samples(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.sample_buffer)
    }

    pub fn add_transitions(&mut self, transitions: &Vec<Transition>) {
        for t in transitions {
            self.timer2_output_state = t.state;

            let offset_samples =
                t.offset_ms as f64 / 1000.0 * SAMPLE_RATE + self.pit_tick_samples_accumulated;

            let amp = self.output_amplitude(self.timer2_output_state);
            self.add_impulse(offset_samples, amp);
        }
    }

    pub fn accumulate_pit_tick_samples(&mut self, samples: f64) {
        self.pit_tick_samples_accumulated += samples;
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
    }

    pub fn reset_muted(&mut self) {
        self.speaker_enabled = false;
        self.gate[PC_SPEAKER_GATE_DIRECT as usize] = 0;
        self.prev_gate_direct = 0;
        self.prev_amplitude = NEGATIVE_AMPLITUDE * self.volume;
    }

    fn output_amplitude(&self, output_state: bool) -> f32 {
        if !self.speaker_enabled {
            return NEGATIVE_AMPLITUDE * self.volume;
        }
        if output_state {
            POSITIVE_AMPLITUDE * self.volume
        } else {
            NEGATIVE_AMPLITUDE * self.volume
        }
    }

    fn compute_target_amplitude(&self) -> f32 {
        let speaker_data_en = self.gate[PC_SPEAKER_GATE_DIRECT as usize] != 0;
        if !speaker_data_en {
            return NEGATIVE_AMPLITUDE * self.volume;
        }
        let timer2_gate_active = self.gate[PC_SPEAKER_GATE_TIMER2 as usize] != 0;
        if self.gate_select == PC_SPEAKER_USE_TIMER2 {
            let state = self.timer2_output_state && timer2_gate_active && speaker_data_en;
            self.output_amplitude(state)
        } else {
            self.output_amplitude(speaker_data_en)
        }
    }

    fn generate_samples(&mut self, count: usize) {
        let available = self.waveform.len();
        for i in 0..count {
            let val = if i < available {
                self.waveform.pop_front().unwrap()
            } else {
                0.0f32
            };
            if i < available {
                self.waveform.push_back(0.0f32);
            }
            self.integrator_state += val;
            let out = self.integrator_state;
            self.sample_buffer.push(out);
            self.sample_buffer.push(out);
            self.integrator_state *= SINC_AMPLITUDE_FADE;
        }
        if count > available {
            self.prev_amplitude = NEUTRAL_AMPLITUDE;
        }
    }

    fn build_sinc_lut() -> Vec<f32> {
        let fs = SAMPLE_RATE;
        let q = SINC_FILTER_QUALITY as f64;
        let gain = REFERENCE_SAMPLE_RATE / fs;
        let fc = fs / (2.0 + Self::cutoff_margin());

        let sample_step = 1.0 / (fs * SINC_OVERSAMPLING_FACTOR as f64);
        let mut lut = vec![0.0f32; SINC_LUT_SIZE];

        let mut sample_time = 0.0f64;
        for item in lut.iter_mut().take(SINC_LUT_SIZE) {
            *item = Self::calc_impulse(sample_time, fs, fc, q, gain) as f32;
            sample_time += sample_step;
        }
        lut
    }

    fn calc_impulse(t: f64, fs: f64, fc: f64, q: f64, gain: f64) -> f64 {
        if t <= 0.0 || t * fs >= q {
            return 0.0;
        }
        let midpoint = q / (2.0 * fs);
        let window = 1.0 + (2.0 * fs * std::f64::consts::PI * (midpoint - t) / q).cos();
        gain * window * Self::sinc(2.0 * fc * std::f64::consts::PI * (t - midpoint)) / 2.0
    }

    fn cutoff_margin() -> f64 {
        (SAMPLE_RATE / REFERENCE_SAMPLE_RATE) * (2.0 + REFERENCE_CUTOFF_MARGIN) - 2.0
    }

    fn sinc(x: f64) -> f64 {
        if x == 0.0 {
            1.0
        } else {
            x.sin() / x
        }
    }

    fn add_impulse(&mut self, offset: f64, amplitude: f32) {
        let delta = amplitude - self.prev_amplitude;
        if delta.abs() < 1e-9 {
            return;
        }
        self.prev_amplitude = amplitude;

        let base = offset.max(0.0);
        let oversample = SINC_OVERSAMPLING_FACTOR as i32;

        let index_f = base.floor();
        let leads = base - index_f;
        let lead = (leads * oversample as f64).floor() as i32;
        let offset_i = index_f as i32;
        let phase = lead;
        let k_start = if phase == 0 { 1 } else { 0 };

        let waveform_len = self.waveform.len() as i32;
        let k_end = (SINC_FILTER_QUALITY as i32).min(waveform_len - offset_i);
        if k_end <= k_start {
            return;
        }

        for k in k_start..k_end {
            let lut_idx = phase as usize + (k as usize) * SINC_OVERSAMPLING_FACTOR;
            if lut_idx >= self.sinc_lut.len() {
                break;
            }
            let w_idx = offset_i as usize + k as usize;
            if w_idx >= self.waveform.len() {
                break;
            }
            self.waveform[w_idx] += delta * self.sinc_lut[lut_idx];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const PIT_BASE_FREQUENCY: f64 = 1_193_182.0;

    #[test]
    fn impulse_add_and_integrate() {
        let mut spk = PcSpeaker::new();
        spk.add_impulse(0.0, 0.4);
        spk.generate_samples(200);
        let s = spk.drain_samples();
        assert_eq!(s.len(), 400); // stereo: 2 * 200

        let mid = s.len() / 2;
        let max_val = s[mid..].iter().cloned().fold(0.0f32, f32::max);
        assert!(
            max_val > 0.0,
            "impulse should produce positive output after group delay"
        );
    }

    #[test]
    fn impulse_deduplication() {
        let mut spk1 = PcSpeaker::new();
        spk1.add_impulse(0.0, 0.4);
        spk1.generate_samples(WAVEFORM_SIZE / 2);
        let s1 = spk1.drain_samples();

        let mut spk2 = PcSpeaker::new();
        spk2.add_impulse(0.0, 0.4);
        spk2.add_impulse(0.0, 0.4);
        spk2.generate_samples(WAVEFORM_SIZE / 2);
        let s2 = spk2.drain_samples();

        let sum1: f32 = s1.iter().sum();
        let sum2: f32 = s2.iter().sum();
        assert!(
            (sum1 - sum2).abs() < 1e-6,
            "deduplicated impulse should produce same integrated output"
        );
    }

    #[test]
    fn integrator_fade() {
        let mut spk = PcSpeaker::new();
        spk.integrator_state = 1.0;
        spk.generate_samples(10);
        assert!(spk.integrator_state < 1.0);
        assert!(spk.integrator_state > 0.95);
    }

    #[test]
    fn tick_generates_samples() {
        let mut spk = PcSpeaker::new();
        spk.last_cpu_cycles = 0;
        let cpu_freq = PIT_BASE_FREQUENCY as u64;
        spk.tick((PIT_BASE_FREQUENCY / SAMPLE_RATE) as u64 + 1, cpu_freq);
        spk.flush_samples();
        assert!(!spk.drain_samples().is_empty());
    }
}
