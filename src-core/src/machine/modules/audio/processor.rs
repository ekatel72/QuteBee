use crate::types::{AUDIO_FRAMES_PER_VIDEO_FRAME, AUDIO_SAMPLES_PER_VIDEO_FRAME, SAMPLE_RATE};

const MIXER_VOLUME_SCALE: f32 = 248.0;
const PC_SPEAKER_HPF_CUTOFF_HZ: f64 = 120.0;
const PC_SPEAKER_LPF_CUTOFF_HZ: f64 = 4300.0;
const BASS_CUTOFF_HZ: f64 = 200.0;
const TREBLE_CUTOFF_HZ: f64 = 4000.0;

const BASS_TREBLE_GAINS: [f32; 16] = [
    0.199_526_24,
    0.25,
    0.316_227_76,
    0.398_107_17,
    0.5,
    0.63095734,
    0.794_328_2,
    1.0,
    0.0,
    0.258_925_4,
    0.584_893_17,
    1.0,
    1.511_886_5,
    2.162_277_7,
    3.0,
    4.011_872_3,
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FilterMode {
    None,
    Dma,
    DirectDac,
}

#[derive(Default)]
struct Sb16Mixer {
    data: u8,
    index: u8,
    main_vol: [u8; 2],
    dac_vol: [u8; 2],
    fm_vol: [u8; 2],
    cd_vol: [u8; 2],
    line_vol: [u8; 2],
    mic_vol: u8,
    pc_speaker_vol: u8,
    output_ctl: u8,
    input_ctl: [u8; 2],
    input_gain: [u8; 2],
    output_gain: [u8; 2],
    agc: u8,
    treble: [u8; 2],
    bass: [u8; 2],
    irq_setup: u8,
    dma_setup: u8,
    sb_pro_output_ctl: u8,
}

impl Sb16Mixer {
    pub fn new() -> Sb16Mixer {
        Sb16Mixer::default()
    }

    pub fn reset(&mut self) {
        self.index = 0x80;
        self.main_vol[0] = 0xc0;
        self.main_vol[1] = 0xc0;
        self.dac_vol[0] = 0xc0;
        self.dac_vol[1] = 0xc0;
        self.fm_vol[0] = 0xc0;
        self.fm_vol[1] = 0xc0;
        self.cd_vol[0] = 0x00;
        self.cd_vol[1] = 0x00;
        self.line_vol[0] = 0x00;
        self.line_vol[1] = 0x00;
        self.mic_vol = 0x00;
        self.pc_speaker_vol = 0x80;
        self.output_ctl = 0x1f;
        self.input_ctl[0] = 0x15;
        self.input_ctl[1] = 0x0b;
        self.input_gain[0] = 0x00;
        self.input_gain[1] = 0x00;
        self.output_gain[0] = 0x00;
        self.output_gain[1] = 0x00;
        self.agc = 0x00;
        self.treble[0] = 0x80;
        self.treble[1] = 0x80;
        self.bass[0] = 0x80;
        self.bass[1] = 0x80;
        self.sb_pro_output_ctl = 0x00;
    }
}

pub struct AudioProcessor {
    out_hpf1_l: FirstOrderFilter,
    out_hpf1_r: FirstOrderFilter,
    out_hpf2_l: Biquad,
    out_hpf2_r: Biquad,
    out_lpf1_l: FirstOrderFilter,
    out_lpf1_r: FirstOrderFilter,
    out_lpf2_l: Biquad,
    out_lpf2_r: Biquad,
    bass_l: ShelvingFilter,
    bass_r: ShelvingFilter,
    treble_l: ShelvingFilter,
    treble_r: ShelvingFilter,
    mixer: Sb16Mixer,
    last_filter_mode: FilterMode,
    has_dsp: bool,
    has_opl: bool,
    has_pc_speaker: bool,
    dsp_mixer_locked: bool,
}

impl AudioProcessor {
    pub fn new() -> AudioProcessor {
        let sr = SAMPLE_RATE as f32;
        let (lpf_b0, lpf_b1, lpf_b2, lpf_a1, lpf_a2) =
            biquad_lowpass_coeffs(PC_SPEAKER_LPF_CUTOFF_HZ, sr as f64, 1.0);
        let (hpf_b0, hpf_b1, hpf_b2, hpf_a1, hpf_a2) =
            biquad_highpass_coeffs(PC_SPEAKER_HPF_CUTOFF_HZ, sr as f64, 1.0);
        AudioProcessor {
            out_hpf1_l: FirstOrderFilter::new_highpass(PC_SPEAKER_HPF_CUTOFF_HZ, sr as f64),
            out_hpf1_r: FirstOrderFilter::new_highpass(PC_SPEAKER_HPF_CUTOFF_HZ, sr as f64),
            out_hpf2_l: Biquad::new(hpf_b0, hpf_b1, hpf_b2, hpf_a1, hpf_a2),
            out_hpf2_r: Biquad::new(hpf_b0, hpf_b1, hpf_b2, hpf_a1, hpf_a2),
            out_lpf1_l: FirstOrderFilter::new_lowpass(PC_SPEAKER_LPF_CUTOFF_HZ, sr as f64),
            out_lpf1_r: FirstOrderFilter::new_lowpass(PC_SPEAKER_LPF_CUTOFF_HZ, sr as f64),
            out_lpf2_l: Biquad::new(lpf_b0, lpf_b1, lpf_b2, lpf_a1, lpf_a2),
            out_lpf2_r: Biquad::new(lpf_b0, lpf_b1, lpf_b2, lpf_a1, lpf_a2),
            bass_l: ShelvingFilter::new_low_shelf(BASS_CUTOFF_HZ, sr as f64),
            bass_r: ShelvingFilter::new_low_shelf(BASS_CUTOFF_HZ, sr as f64),
            treble_l: ShelvingFilter::new_high_shelf(TREBLE_CUTOFF_HZ, sr as f64),
            treble_r: ShelvingFilter::new_high_shelf(TREBLE_CUTOFF_HZ, sr as f64),
            mixer: Sb16Mixer::new(),
            last_filter_mode: FilterMode::None,
            has_dsp: false,
            has_opl: false,
            has_pc_speaker: true,
            dsp_mixer_locked: false,
        }
    }

    pub fn init(&mut self, has_pc_speaker: bool, has_opl: bool, has_dsp: bool) {
        self.has_pc_speaker = has_pc_speaker;
        self.has_opl = has_opl;
        self.has_dsp = has_dsp;
        self.dsp_mixer_locked = !has_dsp;
        self.mixer.reset();
    }

    pub fn has_dsp(&self) -> bool {
        self.has_dsp
    }

    pub fn has_opl(&self) -> bool {
        self.has_opl
    }

    pub fn set_irq_setup(&mut self, value: u8) {
        self.mixer.irq_setup = value;
    }

    pub fn set_dma_setup(&mut self, value: u8) {
        self.mixer.dma_setup = value;
    }

    pub fn mixer_data(&self) -> u8 {
        self.mixer.data
    }

    pub fn set_mixer_data(&mut self, value: u8) {
        self.mixer.data = value;
    }

    pub fn write_mixer_index(&mut self, index: u8, irq_active: u8) {
        if self.dsp_mixer_locked {
            return;
        }
        match index {
            0x00 => {
                self.mixer.reset();
                return;
            }
            0x01 => {
                self.mixer.data = self.mixer.index;
            }
            0x04 => {
                self.mixer.data = self.mixer.dac_vol[0] & 0xf0 | self.mixer.dac_vol[1] >> 4;
            }
            0x0a => {
                self.mixer.data = self.mixer.mic_vol >> 5;
            }
            0x22 => {
                self.mixer.data = self.mixer.main_vol[0] & 0xf0 | self.mixer.main_vol[1] >> 4;
            }
            0x26 => {
                self.mixer.data = self.mixer.fm_vol[0] & 0xf0 | self.mixer.fm_vol[1] >> 4;
            }
            0x28 => {
                self.mixer.data = self.mixer.cd_vol[0] & 0xf0 | self.mixer.cd_vol[1] >> 4;
            }
            0x2e => {
                self.mixer.data = self.mixer.line_vol[0] & 0xf0 | self.mixer.line_vol[1] >> 4;
            }
            0x30 | 0x31 => {
                self.mixer.data = self.mixer.main_vol[index as usize & 1];
            }
            0x32 | 0x33 => {
                self.mixer.data = self.mixer.dac_vol[index as usize & 1];
            }
            0x34 | 0x35 => {
                self.mixer.data = self.mixer.fm_vol[index as usize & 1];
            }
            0x36 | 0x37 => {
                self.mixer.data = self.mixer.cd_vol[index as usize & 1];
            }
            0x38 | 0x39 => {
                self.mixer.data = self.mixer.line_vol[index as usize & 1];
            }
            0x3a => {
                self.mixer.data = self.mixer.mic_vol;
            }
            0x3b => {
                self.mixer.data = self.mixer.pc_speaker_vol;
            }
            0x3c => {
                self.mixer.data = self.mixer.output_ctl;
            }
            0x3d | 0x3e => {
                self.mixer.data = self.mixer.input_ctl[(index as usize + 1) & 1];
            }
            0x3f | 0x40 => {
                self.mixer.data = self.mixer.input_gain[(index as usize + 1) & 1];
            }
            0x41 | 0x42 => {
                self.mixer.data = self.mixer.output_gain[(index as usize + 1) & 1];
            }
            0x43 => {
                self.mixer.data = self.mixer.agc;
            }
            0x44 | 0x45 => {
                self.mixer.data = self.mixer.treble[index as usize & 1];
            }
            0x46 | 0x47 => {
                self.mixer.data = self.mixer.bass[index as usize & 1];
            }
            0x80 => {
                self.mixer.data = self.mixer.irq_setup;
            }
            0x81 => {
                self.mixer.data = self.mixer.dma_setup;
            }
            0x82 => {
                self.mixer.data = irq_active | 0x20;
            }
            0x84 => {
                self.mixer.data = index;
            }
            0x0e => {
                self.mixer.data = self.mixer.sb_pro_output_ctl;
            }
            _ => {
                log::info!("SB: Unimplemented mixer index {:02X}", index);
                self.mixer.index = index | 0x80;
                self.mixer.data = 0x0a;
                return;
            }
        }
        self.mixer.index = index;
    }

    pub fn write_mixer_data(&mut self, data: u8) -> Option<u8> {
        if self.dsp_mixer_locked {
            return None;
        }
        match self.mixer.index {
            0x04 => {
                self.mixer.dac_vol[0] = (data & 0xf0) | 8;
                self.mixer.dac_vol[1] = (data << 4) | 8;
            }
            0x0a => {
                self.mixer.mic_vol = (data << 5) | 0x18;
            }
            0x22 => {
                self.mixer.main_vol[0] = (data & 0xf0) | 8;
                self.mixer.main_vol[1] = (data << 4) | 8;
            }
            0x26 => {
                self.mixer.fm_vol[0] = (data & 0xf0) | 8;
                self.mixer.fm_vol[1] = (data << 4) | 8;
            }
            0x28 => {
                self.mixer.cd_vol[0] = (data & 0xf0) | 8;
                self.mixer.cd_vol[1] = (data << 4) | 8;
            }
            0x2e => {
                self.mixer.line_vol[0] = (data & 0xf0) | 8;
                self.mixer.line_vol[1] = (data << 4) | 8;
            }
            0x30 | 0x31 => {
                self.mixer.main_vol[self.mixer.index as usize & 1] = data & 0xf8;
            }
            0x32 | 0x33 => {
                self.mixer.dac_vol[self.mixer.index as usize & 1] = data & 0xf8;
            }
            0x34 | 0x35 => {
                self.mixer.fm_vol[self.mixer.index as usize & 1] = data & 0xf8;
            }
            0x36 | 0x37 => {
                self.mixer.cd_vol[self.mixer.index as usize & 1] = data & 0xf8;
            }
            0x38 | 0x39 => {
                self.mixer.line_vol[self.mixer.index as usize & 1] = data & 0xf8;
            }
            0x3a => {
                self.mixer.mic_vol = data & 0xf8;
            }
            0x3b => {
                self.mixer.pc_speaker_vol = data & 0xc0;
            }
            0x3c => {
                self.mixer.output_ctl = data & 0x1f;
            }
            0x3d | 0x3e => {
                self.mixer.input_ctl[(self.mixer.index as usize + 1) & 1] = data & 0x7f;
            }
            0x3f | 0x40 => {
                self.mixer.input_gain[(self.mixer.index as usize + 1) & 1] = data & 0xc0;
            }
            0x41 | 0x42 => {
                self.mixer.output_gain[(self.mixer.index as usize + 1) & 1] = data & 0xc0;
            }
            0x43 => {
                self.mixer.agc = data & 1;
            }
            0x44 | 0x45 => {
                self.mixer.treble[self.mixer.index as usize & 1] = data & 0xf0;
            }
            0x46 | 0x47 => {
                self.mixer.bass[self.mixer.index as usize & 1] = data & 0xf0;
            }
            0x80 => {
                return Some(0x80);
            }
            0x81 => {
                return Some(0x81);
            }
            0x0e => {
                self.mixer.sb_pro_output_ctl = data;
            }
            _ => {
                return None;
            }
        }
        self.mixer.data = data;
        None
    }

    pub fn process_final_output(
        &mut self,
        dsp_samples: Vec<f32>,
        fm_samples: Vec<f32>,
        pc_speaker_samples: Vec<f32>,
        mode: FilterMode,
    ) -> Vec<f32> {
        self.update_filter_params(mode);

        let dsp_samples = Self::resample_stereo_linear(dsp_samples, AUDIO_SAMPLES_PER_VIDEO_FRAME);
        let fm_samples = Self::resample_stereo_linear(fm_samples, AUDIO_SAMPLES_PER_VIDEO_FRAME);
        let pc_speaker_samples =
            Self::resample_stereo_linear(pc_speaker_samples, AUDIO_SAMPLES_PER_VIDEO_FRAME);
        debug_assert_eq!(dsp_samples.len(), AUDIO_SAMPLES_PER_VIDEO_FRAME);
        debug_assert_eq!(fm_samples.len(), AUDIO_SAMPLES_PER_VIDEO_FRAME);
        debug_assert_eq!(pc_speaker_samples.len(), AUDIO_SAMPLES_PER_VIDEO_FRAME);

        let (lmain, rmain) = self.main_volumes();
        let (ldac, rdac) = self.dac_volumes();
        let (lfm, rfm) = self.fm_volumes();
        let (lspk, rspk) = self.pc_speaker_volumes();
        let bass_l_val = self.bass_value(0);
        let bass_r_val = self.bass_value(1);
        let treble_l_val = self.treble_value(0);
        let treble_r_val = self.treble_value(1);

        let mut out = Vec::with_capacity(AUDIO_SAMPLES_PER_VIDEO_FRAME);
        for i in 0..AUDIO_FRAMES_PER_VIDEO_FRAME {
            let mut l = 0.0f32;
            let mut r = 0.0f32;

            if self.has_pc_speaker {
                l += pc_speaker_samples[i * 2] * lmain * lspk;
                r += pc_speaker_samples[i * 2 + 1] * rmain * rspk;
                (l, r) = self.apply_lowhigh_filters(l, r);
            }
            if self.has_opl {
                l += fm_samples[i * 2] * lmain * lfm;
                r += fm_samples[i * 2 + 1] * rmain * rfm;
            }
            if self.has_dsp {
                l += dsp_samples[i * 2] * lmain * ldac;
                r += dsp_samples[i * 2 + 1] * rmain * rdac;
            }

            if self.has_dsp {
                l = self.bass_l.process(l, bass_l_val);
                l = self.treble_l.process(l, treble_l_val);
                r = self.bass_r.process(r, bass_r_val);
                r = self.treble_r.process(r, treble_r_val);
            }
            out.push(l);
            out.push(r);
        }
        out
    }

    pub fn mixer_index(&self) -> u8 {
        self.mixer.index
    }

    pub fn sb_pro_stereo(&self) -> bool {
        (self.mixer.sb_pro_output_ctl & 0x02) != 0
    }

    fn update_filter_params(&mut self, mode: FilterMode) {
        if self.last_filter_mode == mode {
            return;
        }
        self.last_filter_mode = mode;

        self.out_hpf1_l.reset();
        self.out_hpf1_r.reset();
        self.out_hpf2_l.reset();
        self.out_hpf2_r.reset();
        self.out_lpf1_l.reset();
        self.out_lpf1_r.reset();
        self.out_lpf2_l.reset();
        self.out_lpf2_r.reset();
        self.bass_l.reset();
        self.bass_r.reset();
        self.treble_l.reset();
        self.treble_r.reset();
    }

    fn apply_lowhigh_filters(&mut self, l: f32, r: f32) -> (f32, f32) {
        let mut l = l;
        let mut r = r;
        l = self.out_hpf1_l.process(l);
        l = self.out_hpf2_l.process(l);
        l = self.out_lpf1_l.process(l);
        l = self.out_lpf2_l.process(l);

        r = self.out_hpf1_r.process(r);
        r = self.out_hpf2_r.process(r);
        r = self.out_lpf1_r.process(r);
        r = self.out_lpf2_r.process(r);

        (l, r)
    }

    fn main_volumes(&self) -> (f32, f32) {
        let lmain = self.mixer.main_vol[0] as f32 / MIXER_VOLUME_SCALE;
        let rmain = self.mixer.main_vol[1] as f32 / MIXER_VOLUME_SCALE;
        (lmain, rmain)
    }

    fn pc_speaker_volumes(&self) -> (f32, f32) {
        let v = self.mixer.pc_speaker_vol as f32 / MIXER_VOLUME_SCALE;
        (v, v)
    }

    fn dac_volumes(&self) -> (f32, f32) {
        let ldac = self.mixer.dac_vol[0] as f32 / MIXER_VOLUME_SCALE;
        let rdac = self.mixer.dac_vol[1] as f32 / MIXER_VOLUME_SCALE;
        (ldac, rdac)
    }

    fn fm_volumes(&self) -> (f32, f32) {
        let lfm = self.mixer.fm_vol[0] as f32 / MIXER_VOLUME_SCALE;
        let rfm = self.mixer.fm_vol[1] as f32 / MIXER_VOLUME_SCALE;
        (lfm, rfm)
    }
    fn resample_stereo_linear(input: Vec<f32>, output_samples: usize) -> Vec<f32> {
        if input.len() >= output_samples {
            return input[..output_samples].to_vec();
        }
        let ch = 2usize;
        let in_frames = input.len() / ch;
        let out_frames = output_samples / ch;
        if in_frames == 0 {
            return vec![0.0f32; output_samples];
        }
        let mut out = Vec::with_capacity(output_samples);
        let ratio = (in_frames - 1) as f64 / out_frames.max(1) as f64;
        for i in 0..out_frames {
            let src_pos = i as f64 * ratio;
            let src_idx = src_pos as usize;
            let frac = src_pos - src_idx as f64;
            let src_next = (src_idx + 1).min(in_frames - 1);

            for c in 0..ch {
                let v0 = input[src_idx * ch + c] as f64;
                let v1 = input[src_next * ch + c] as f64;
                out.push((v0 * (1.0 - frac) + v1 * frac) as f32);
            }
        }
        out
    }

    fn bass_value(&self, ch: usize) -> u8 {
        (self.mixer.bass[ch] >> 4) & 0x0f
    }

    fn treble_value(&self, ch: usize) -> u8 {
        (self.mixer.treble[ch] >> 4) & 0x0f
    }
}

#[derive(Debug, Clone, Copy)]
struct FirstOrderFilter {
    b0: f32,
    b1: f32,
    a1: f32,
    x1: f32,
    y1: f32,
}

impl FirstOrderFilter {
    fn new_lowpass(cutoff_hz: f64, sample_rate_hz: f64) -> Self {
        let wc = (std::f64::consts::PI * cutoff_hz / sample_rate_hz).tan();
        let b0 = (wc / (1.0 + wc)) as f32;
        let b1 = b0;
        let a1 = ((wc - 1.0) / (1.0 + wc)) as f32;
        Self {
            b0,
            b1,
            a1,
            x1: 0.0,
            y1: 0.0,
        }
    }

    fn new_highpass(cutoff_hz: f64, sample_rate_hz: f64) -> Self {
        let wc = (std::f64::consts::PI * cutoff_hz / sample_rate_hz).tan();
        let b0 = (1.0 / (1.0 + wc)) as f32;
        let b1 = (-1.0 / (1.0 + wc)) as f32;
        let a1 = ((wc - 1.0) / (1.0 + wc)) as f32;
        Self {
            b0,
            b1,
            a1,
            x1: 0.0,
            y1: 0.0,
        }
    }

    fn reset(&mut self) {
        self.x1 = 0.0;
        self.y1 = 0.0;
    }

    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.x1 - self.a1 * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

#[derive(Debug, Clone, Copy)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Biquad {
    fn new(b0: f32, b1: f32, b2: f32, a1: f32, a2: f32) -> Self {
        Self {
            b0,
            b1,
            b2,
            a1,
            a2,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }

    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

fn biquad_lowpass_coeffs(cutoff_hz: f64, sample_rate_hz: f64, q: f64) -> (f32, f32, f32, f32, f32) {
    let omega = 2.0 * std::f64::consts::PI * cutoff_hz / sample_rate_hz;
    let sin_o = omega.sin();
    let cos_o = omega.cos();
    let alpha = sin_o / (2.0 * q);
    let b0 = (1.0 - cos_o) / 2.0;
    let b1 = 1.0 - cos_o;
    let b2 = (1.0 - cos_o) / 2.0;
    let a0 = 1.0 + alpha;
    let a1 = -2.0 * cos_o;
    let a2 = 1.0 - alpha;
    (
        (b0 / a0) as f32,
        (b1 / a0) as f32,
        (b2 / a0) as f32,
        (a1 / a0) as f32,
        (a2 / a0) as f32,
    )
}

fn biquad_highpass_coeffs(
    cutoff_hz: f64,
    sample_rate_hz: f64,
    q: f64,
) -> (f32, f32, f32, f32, f32) {
    let omega = 2.0 * std::f64::consts::PI * cutoff_hz / sample_rate_hz;
    let sin_o = omega.sin();
    let cos_o = omega.cos();
    let alpha = sin_o / (2.0 * q);
    let b0 = (1.0 + cos_o) / 2.0;
    let b1 = -(1.0 + cos_o);
    let b2 = (1.0 + cos_o) / 2.0;
    let a0 = 1.0 + alpha;
    let a1 = -2.0 * cos_o;
    let a2 = 1.0 - alpha;
    (
        (b0 / a0) as f32,
        (b1 / a0) as f32,
        (b2 / a0) as f32,
        (a1 / a0) as f32,
        (a2 / a0) as f32,
    )
}

#[derive(Debug, Clone, Copy)]
struct ShelvingFilter {
    filter: FirstOrderFilter,
}

impl ShelvingFilter {
    fn new_low_shelf(cutoff_hz: f64, sample_rate_hz: f64) -> Self {
        Self {
            filter: FirstOrderFilter::new_lowpass(cutoff_hz, sample_rate_hz),
        }
    }

    fn new_high_shelf(cutoff_hz: f64, sample_rate_hz: f64) -> Self {
        Self {
            filter: FirstOrderFilter::new_highpass(cutoff_hz, sample_rate_hz),
        }
    }

    fn reset(&mut self) {
        self.filter.reset();
    }

    fn process(&mut self, x: f32, value: u8) -> f32 {
        let idx = (value & 0x0f) as usize;
        let gain = BASS_TREBLE_GAINS[idx];
        let filtered = self.filter.process(x);

        if idx == 8 {
            x
        } else if idx > 8 {
            x + filtered * gain
        } else {
            x - filtered * (1.0 - gain)
        }
    }
}
