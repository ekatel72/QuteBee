// SPDX-License-Identifier: GPL-2.0-or-later

use crate::cli::CliOptions;
use crate::config::ConfigLoader;
use crate::cpal_audio::{AudioRingBuffer, CpalAudio};
use anyhow::{anyhow, Result};
use eframe::egui;
use qutebee_core::emu_api::EmuCore;
use qutebee_core::input_adapter::InputProcessor;
use qutebee_core::sync_state::{EmuInputEvent, EmuInputKind, FrameBuffer};
use qutebee_core::types::{AUDIO_SAMPLES_PER_VIDEO_FRAME, FPS};
use std::collections::VecDeque;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex, MutexGuard,
};
use std::thread;
use std::time::{Duration, Instant};

const EMU_THREAD_NAME: &str = "qutebee-emu";

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

pub struct EmulatorRunner {
    emu_thread: Option<thread::JoinHandle<()>>,
    running: Arc<AtomicBool>,
    input_events: Arc<Mutex<VecDeque<EmuInputEvent>>>,
    latest_frame: Arc<Mutex<Option<FrameBuffer>>>,
    emulated_frames: Arc<AtomicU64>,
    last_input_frame: u64,
    pending_raw_events: Vec<EmuInputEvent>,
    audio: Option<CpalAudio>,
    input_processor: InputProcessor,
    mouse_sensitivity: f32,
    is_pc98: bool,
}

impl EmulatorRunner {
    pub fn start(cli: &CliOptions, egui_ctx: egui::Context) -> Result<EmulatorRunner> {
        let config_loader = ConfigLoader::load(cli.config_path.as_deref())?;
        let (machine_config, bios_disk, mouse_sensitivity) = config_loader.into_parts();

        let mut machine = EmuCore::new();
        machine
            .init_machine_sdl(machine_config, bios_disk)
            .map_err(|e| anyhow!("machine init failed: {e}"))?;

        let is_pc98 = machine.is_pc98();
        let mut input_processor = InputProcessor::new();
        input_processor.set_pc98_mode(is_pc98);
        input_processor.set_max_cycles_per_sec(machine.max_cycles_per_sec());

        let mut audio = CpalAudio::new();
        if let Err(e) = audio.init() {
            log::warn!("Audio unavailable, continuing without sound: {e:#}");
        }
        let audio_ring = audio.ring.clone();

        let running = Arc::new(AtomicBool::new(true));
        let input_events = Arc::new(Mutex::new(VecDeque::<EmuInputEvent>::new()));
        let latest_frame = Arc::new(Mutex::new(None::<FrameBuffer>));
        let emulated_frames = Arc::new(AtomicU64::new(0));

        let emu_thread = {
            let running = running.clone();
            let input_events = input_events.clone();
            let latest_frame = latest_frame.clone();
            let emulated_frames = emulated_frames.clone();
            let egui_ctx = egui_ctx.clone();
            thread::Builder::new()
                .name(EMU_THREAD_NAME.to_string())
                .spawn(move || {
                    Self::emulator_thread(
                        machine,
                        running,
                        input_events,
                        latest_frame,
                        emulated_frames,
                        audio_ring,
                        egui_ctx,
                    );
                })?
        };

        Ok(EmulatorRunner {
            emu_thread: Some(emu_thread),
            running,
            input_events,
            latest_frame,
            emulated_frames,
            last_input_frame: 0,
            pending_raw_events: Vec::new(),
            audio: Some(audio),
            input_processor,
            mouse_sensitivity,
            is_pc98,
        })
    }

    pub fn push_inputs(&mut self, events: Vec<EmuInputEvent>, end_ticks_ms: u64) {
        if events.iter().any(|e| e.kind == EmuInputKind::Quit) {
            self.running.store(false, Ordering::Relaxed);
        }
        self.pending_raw_events.extend(events);

        let produced = self.emulated_frames.load(Ordering::Acquire);
        if produced <= self.last_input_frame {
            return;
        }
        let skipped = produced - self.last_input_frame;
        self.last_input_frame = produced;

        if skipped > 1 {
            self.input_processor.set_start_ticks(end_ticks_ms);
        }

        let batch = std::mem::take(&mut self.pending_raw_events);
        self.input_processor.update_inputs(batch, end_ticks_ms);

        if self.input_processor.quit_requested() {
            self.running.store(false, Ordering::Relaxed);
        }
        if self.input_processor.debug1_pressed() {
            #[cfg(debug_assertions)]
            {
                use qutebee_core::types::LOGGING_ENABLED;
                let next = !LOGGING_ENABLED.load(Ordering::Relaxed);
                LOGGING_ENABLED.store(next, Ordering::Relaxed);
                log::debug!("[EMU] F11 toggled: LOGGING_ENABLED={next}");
            }
        }
        if self.input_processor.debug2_pressed() {
            #[cfg(debug_assertions)]
            {
                use qutebee_core::types::DEBUG2_FIRED;
                DEBUG2_FIRED.store(true, Ordering::Relaxed);
                log::debug!("[EMU] F12 fired");
            }
        }

        let new_events = self.input_processor.events();
        if !new_events.is_empty() {
            lock_unpoisoned(&self.input_events).extend(new_events);
        }
    }

    pub fn poll_latest_frame(&mut self, ticks_ms: u64) -> Option<FrameBuffer> {
        let fb = lock_unpoisoned(&self.latest_frame).take();
        if fb.is_some() {
            self.input_processor.set_start_ticks(ticks_ms);
        }
        fb
    }

    pub fn shutdown(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        self.audio.take();
        if let Some(handle) = self.emu_thread.take() {
            if handle.join().is_err() {
                log::error!("Emulator thread panicked");
            }
        }
    }

    pub fn quit_requested(&self) -> bool {
        self.input_processor.quit_requested() || !self.running.load(Ordering::Relaxed)
    }

    pub fn mouse_sensitivity(&self) -> f32 {
        self.mouse_sensitivity
    }

    pub fn is_pc98(&self) -> bool {
        self.is_pc98
    }

    fn emulator_thread(
        mut machine: EmuCore,
        running: Arc<AtomicBool>,
        input_events: Arc<Mutex<VecDeque<EmuInputEvent>>>,
        latest_frame: Arc<Mutex<Option<FrameBuffer>>>,
        emulated_frames: Arc<AtomicU64>,
        audio_ring: Arc<AudioRingBuffer>,
        egui_ctx: egui::Context,
    ) {
        // Pre-fill ring buffer with one video frame of silence (1600 stereo f32
        // samples = 800 frames @ 48 kHz / 60 fps) to establish a stable watermark.
        let silence = vec![0.0f32; AUDIO_SAMPLES_PER_VIDEO_FRAME];
        audio_ring.write(&silence);

        let target_frame_duration = Duration::from_secs_f64(1.0 / FPS as f64);
        let mut next_frame_time = Instant::now();
        let mut local_events: VecDeque<EmuInputEvent> = VecDeque::new();

        while running.load(Ordering::Relaxed) {
            {
                let mut shared = lock_unpoisoned(&input_events);
                local_events.extend(shared.drain(..));
            }
            machine.execute_frame_with_events(&mut local_events);

            let fb = machine.render_screen_sdl();
            *lock_unpoisoned(&latest_frame) = Some(fb);
            emulated_frames.fetch_add(1, Ordering::Release);
            egui_ctx.request_repaint();

            let samples = machine.drain_audio_samples_sdl();
            audio_ring.write(&samples);
            let current_len = audio_ring.len();
            if current_len < AUDIO_SAMPLES_PER_VIDEO_FRAME {
                let padding = AUDIO_SAMPLES_PER_VIDEO_FRAME - current_len;
                audio_ring.write(&silence[..padding]);
            }

            if !running.load(Ordering::Relaxed) {
                break;
            }

            next_frame_time += target_frame_duration;
            let now = Instant::now();
            if let Some(remaining) = next_frame_time.checked_duration_since(now) {
                thread::sleep(remaining);
            } else {
                next_frame_time = now;
            }
        }

        if let Err(e) = machine.flush_to_disk() {
            log::error!("Failed to flush disk images: {e}");
        }
    }
}

impl Drop for EmulatorRunner {
    fn drop(&mut self) {
        self.shutdown();
    }
}
