// SPDX-License-Identifier: GPL-2.0-or-later
//
// Derived from XTulator (`XTulator/main.c`) and adapted for Rust / SDL3.
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use crate::cli::CliOptions;
use crate::config::ConfigLoader;
use crate::sdl_audio::{AudioRingBuffer, SdlAudio};
use crate::sdl_console::SdlConsole;
use anyhow::Result;
use qutebee_core::emu_api::EmuCore;
use qutebee_core::input_adapter::InputProcessor;
use qutebee_core::sync_state::{EmuInputEvent, FrameBuffer, FrameSync};
use qutebee_core::types::{AUDIO_SAMPLES_PER_VIDEO_FRAME, FPS};
use std::collections::VecDeque;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex,
};
use std::thread;
use std::time::{Duration, Instant};

fn emulator_thread(
    mut machine: EmuCore,
    frame_tx: mpsc::Sender<FrameBuffer>,
    input_events: Arc<Mutex<VecDeque<EmuInputEvent>>>,
    running: Arc<AtomicBool>,
    audio_ring: Arc<AudioRingBuffer>,
    framesync: Arc<FrameSync>,
) {
    // Pre-fill ring buffer with silence to establish a stable watermark.
    // Target: one frames worth of stereo samples.
    let silence = vec![0.0f32; AUDIO_SAMPLES_PER_VIDEO_FRAME];
    audio_ring.write(&silence);

    while running.load(Ordering::Relaxed) {
        let mut evt = input_events.lock().unwrap();
        machine.execute_frame_with_events(&mut evt);
        drop(evt);

        let fb = machine.render_screen_sdl();
        let _ = frame_tx.send(fb);
        let samples = machine.drain_audio_samples_sdl();
        let _written = audio_ring.write(&samples);
        let current_len = audio_ring.len();
        if current_len < AUDIO_SAMPLES_PER_VIDEO_FRAME {
            let padding = AUDIO_SAMPLES_PER_VIDEO_FRAME - current_len;
            let _ = audio_ring.write(&silence[..padding]);
        }
        framesync.wait_main_done();
    }
    if let Err(e) = machine.flush_to_disk() {
        log::error!("Failed to flush disk images: {}", e);
    }
}

pub fn emulator_main(cli: &CliOptions) -> Result<()> {
    let mut machine = EmuCore::new();
    const APP_NAME: &str = "QuteBee";
    let title = format!("{} v{}", APP_NAME, env!("CARGO_PKG_VERSION"));
    println!("{}", title);
    println!("A portable, open source 80186 PC emulator\n");

    let config_loader = ConfigLoader::load(cli.config_path.as_deref())?;
    let (machine_config, bios_disk, mouse_sensitivity) = config_loader.into_parts();
    let _ = machine.init_machine_sdl(machine_config, bios_disk);

    let mut input_processor = InputProcessor::new();
    let max_cycles_per_sec = machine.max_cycles_per_sec();
    input_processor.set_max_cycles_per_sec(max_cycles_per_sec);

    let context = sdl3::init().unwrap();
    let mut console = SdlConsole::new(title, context.clone(), mouse_sensitivity);
    let mut sdl_audio = SdlAudio::new();
    let audio_ring = sdl_audio.ring.clone();
    sdl_audio.init(context);

    let running = Arc::new(AtomicBool::new(true));
    let (frame_tx, frame_rx) = mpsc::channel::<FrameBuffer>();
    let input_events = Arc::new(Mutex::new(VecDeque::<EmuInputEvent>::new()));
    let framesync = Arc::new(FrameSync::new());

    let running_emu = running.clone();
    let framesync_emu = framesync.clone();
    let input_events_emu = input_events.clone();
    let emu_handle = thread::spawn(move || {
        emulator_thread(
            machine,
            frame_tx,
            input_events_emu.clone(),
            running_emu,
            audio_ring,
            framesync_emu,
        );
    });

    let target_frame_duration = Duration::from_secs_f64(1.0 / FPS as f64);
    let mut next_frame_time = Instant::now();

    while running.load(Ordering::Relaxed) {
        let end_ticks = console.sdl_ticks();
        input_processor.update_inputs(console.poll_events(), end_ticks);
        if input_processor.quit_requested() {
            running.store(false, Ordering::Relaxed);
        }
        if input_processor.debug1_pressed() {
            #[cfg(debug_assertions)]
            {
                use qutebee_core::types::LOGGING_ENABLED;
                let b = LOGGING_ENABLED.load(Ordering::Relaxed);
                LOGGING_ENABLED.store(!b, Ordering::Relaxed);
                log::debug!("[EMU] F11 toggled: LOGGING_ENABLED={}", !b);
            }
        }
        if input_processor.debug2_pressed() {
            #[cfg(debug_assertions)]
            {
                use qutebee_core::types::DEBUG2_FIRED;
                DEBUG2_FIRED.store(true, Ordering::Relaxed);
                log::debug!("[EMU] F12 fired: ");
            }
        }

        let new_events = input_processor.events();
        if !new_events.is_empty() {
            input_events.lock().unwrap().extend(new_events);
        }

        match frame_rx.recv() {
            Ok(fb) => {
                console.blit(fb);
                let ticks = console.sdl_ticks();
                input_processor.set_start_ticks(ticks);
                framesync.notify_main_done();
            }
            Err(_) => break,
        }

        next_frame_time += target_frame_duration;
        let now = Instant::now();
        if now < next_frame_time {
            thread::sleep(next_frame_time - now);
        }
        // If we fell behind significantly, reset to avoid runaway catch-up.
        if next_frame_time < now {
            next_frame_time = now;
        }
    }
    let _ = emu_handle.join();
    Ok(())
}
