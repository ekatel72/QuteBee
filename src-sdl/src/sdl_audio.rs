// SPDX-License-Identifier: GPL-2.0-or-later
//
// Derived from XTulator (`XTulator/modules/audio/sdlaudio.c`) and adapted for Rust / SDL3.
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use sdl3::audio::{
    AudioCallback, AudioDevice, AudioFormat, AudioSpec, AudioStream, AudioStreamWithCallback,
};
use sdl3::Sdl;

use qutebee_core::types::SAMPLE_RATE;
use std::cell::OnceCell;
use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[cfg(debug_assertions)]
#[allow(unused)]
use qutebee_core::types::LOGGING_ENABLED;

const RING_BUFFER_SIZE: usize = 8192;

/// Lock-free audio ring buffer with single producer and single consumer.
/// The main thread calls write(), and the SDL callback thread calls read().
pub struct AudioRingBuffer {
    data: Box<[UnsafeCell<f32>]>,
    write_idx: AtomicUsize,
    read_idx: AtomicUsize,
}

unsafe impl Send for AudioRingBuffer {}
unsafe impl Sync for AudioRingBuffer {}

impl AudioRingBuffer {
    pub fn new(capacity: usize) -> Self {
        let data: Vec<UnsafeCell<f32>> = (0..capacity).map(|_| UnsafeCell::new(0.0f32)).collect();
        Self {
            data: data.into_boxed_slice(),
            write_idx: AtomicUsize::new(0),
            read_idx: AtomicUsize::new(0),
        }
    }

    pub fn len(&self) -> usize {
        let w = self.write_idx.load(Ordering::Acquire);
        let r = self.read_idx.load(Ordering::Acquire);
        let cap = self.data.len();
        if w >= r {
            w - r
        } else {
            cap - (r - w)
        }
    }

    /// Called from the main thread (producer). Returns the number of samples written.
    pub fn write(&self, samples: &[f32]) -> usize {
        let w = self.write_idx.load(Ordering::Relaxed);
        let r = self.read_idx.load(Ordering::Acquire);
        let cap = self.data.len();
        // Leave one element empty to distinguish full vs empty
        let available = if w >= r { cap - (w - r) - 1 } else { r - w - 1 };
        let to_write = samples.len().min(available);
        if to_write > 0 {
            for i in 0..to_write {
                unsafe {
                    *self.data[(w + i) % cap].get() = samples[i];
                }
            }
            self.write_idx
                .store((w + to_write) % cap, Ordering::Release);
        }
        to_write
    }

    /// Called from the SDL callback (consumer). Returns the number of samples read.
    pub fn read(&self, out: &mut [f32]) -> usize {
        let r = self.read_idx.load(Ordering::Relaxed);
        let w = self.write_idx.load(Ordering::Acquire);
        let cap = self.data.len();
        let available = if w >= r { w - r } else { cap - (r - w) };
        let to_read = out.len().min(available);
        if to_read > 0 {
            for i in 0..to_read {
                out[i] = unsafe { *self.data[(r + i) % cap].get() };
            }
            self.read_idx.store((r + to_read) % cap, Ordering::Release);
        }
        to_read
    }
}

/// SDL callback struct. Must be `Send`.
pub struct SdlAudioCallback {
    ring: Arc<AudioRingBuffer>,
    buf: Vec<f32>,
    last_l: f32,
    last_r: f32,
}

impl AudioCallback<f32> for SdlAudioCallback {
    fn callback(&mut self, stream: &mut AudioStream, requested: i32) {
        let requested = requested.max(0) as usize;
        if self.buf.len() < requested {
            self.buf.resize(requested, 0.0);
        }
        let buf = &mut self.buf[..requested];
        let read = self.ring.read(buf);
        // Track last completed L/R samples so underrun hold preserves stereo separation.
        if read >= 2 {
            let last_even = read & !1;
            self.last_l = buf[last_even - 2];
            self.last_r = buf[last_even - 1];
            if read & 1 != 0 {
                self.last_l = buf[read - 1];
            }
        } else if read == 1 {
            self.last_l = buf[0];
        }
        if read < requested {
            for (idx, item) in buf.iter_mut().enumerate().skip(read) {
                *item = if (idx & 1) == 0 {
                    self.last_l
                } else {
                    self.last_r
                };
            }
        }
        if let Err(e) = stream.put_data_f32(buf) {
            log::warn!("put_data_f32 error: {:?}", e);
        }
    }
}

pub struct SdlAudio {
    pub stream: OnceCell<AudioStreamWithCallback<SdlAudioCallback>>,
    pub ring: Arc<AudioRingBuffer>,
}

impl SdlAudio {
    pub fn new() -> SdlAudio {
        SdlAudio {
            stream: OnceCell::new(),
            ring: Arc::new(AudioRingBuffer::new(RING_BUFFER_SIZE)),
        }
    }

    pub fn init(&mut self, context: Sdl) {
        let audio = context.audio().unwrap();
        let spec = AudioSpec {
            freq: Some(SAMPLE_RATE as i32),
            channels: Some(2),
            format: Some(AudioFormat::f32_sys()),
        };

        let ring = self.ring.clone();
        let callback = SdlAudioCallback {
            ring,
            buf: Vec::with_capacity(RING_BUFFER_SIZE),
            last_l: 0.0,
            last_r: 0.0,
        };

        let device = AudioDevice::open_playback(&audio, None, &spec).unwrap();
        let stream = device
            .open_playback_stream_with_callback::<SdlAudioCallback, f32>(&spec, callback)
            .unwrap();

        let _ = stream.resume();
        let _ = self.stream.set(stream);
    }
}
