// SPDX-License-Identifier: GPL-2.0-or-later

use crate::cpal_audio::{AudioRingBuffer, CpalAudio};

use anyhow::{anyhow, Result};

use eframe::egui;

use qutebee_core::emu_api::{
    AudioVolumeConfig, CpuModel, DiagnosticCapture, DiskActivityKind, EmuCore, FddDriveStatus,
    LoadedSoundFont, ResetKind, SasiDriveStatus, PC98_DEFAULT_DIPSW, PC98_DEFAULT_MEMSW,
};

use qutebee_core::input_adapter::InputProcessor;

use qutebee_core::machine::MachineConfig;

use qutebee_core::speed_control::clamp_clock_mhz;

use qutebee_core::sync_state::{EmuInputEvent, EmuInputKind, FrameBuffer, FrameCaptureOptions};

use qutebee_core::types::{MAX_AUDIO_FRAMES_PER_VIDEO_FRAME, PC98_DEFAULT_SPEED, SAMPLE_RATE};

use std::collections::VecDeque;

use std::path::PathBuf;

use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc::{self, Receiver, Sender},
    Arc, Mutex, MutexGuard,
};

use std::thread;

use std::time::{Duration, Instant};

const EMU_THREAD_NAME: &str = "qutebee-emu";

const AUTO_FLUSH_DELAY: Duration = Duration::from_secs(1);

const ACTIVITY_HOLD_FRAMES: u8 = 6; // ~100ms LED hold at 60 FPS

#[derive(Debug, Clone)]
pub struct LiveSettingsUpdate {
    pub clock_mhz: f64,
    pub dipsw: [u8; 3],
    pub memsw: [u8; 8],
    pub volume: AudioVolumeConfig,
    pub io_wait_enabled: bool,
}

pub enum EmuCommand {
    InsertFloppy {
        drive: usize,
        path: PathBuf,
        data: Vec<u8>,
        write_protected: bool,
    },
    EjectFloppy {
        drive: usize,
    },
    SetFloppyWriteProtect {
        drive: usize,
        protected: bool,
    },
    FlushFloppies,
    Reset {
        kind: ResetKind,
        held_keys: Vec<u8>,
    },
    ApplySettings(LiveSettingsUpdate),
    SetSoundFont {
        loaded: Option<LoadedSoundFont>,
    },
    CaptureDiagnostic {
        frames: u32,
        reply_tx: Sender<DiagnosticCapture>,
    },
    SetPaused(bool),
    Shutdown,
}

#[derive(Debug, Clone)]
pub struct EmuStatusSnapshot {
    pub fdd: [FddDriveStatus; 2],
    pub hdd: [SasiDriveStatus; 2],
    pub fdd_activity: [DiskActivityKind; 2],
    pub hdd_activity: [DiskActivityKind; 2],
    pub dipsw: [u8; 3],
    pub memsw: [u8; 8],
    pub clock_mhz: f64,
    pub cpu: CpuModel,
    pub ext_mem_kb: u32,
    pub paused: bool,
    pub last_error: Option<String>,
}

impl Default for EmuStatusSnapshot {
    fn default() -> Self {
        Self {
            fdd: [FddDriveStatus::default(), FddDriveStatus::default()],
            hdd: [SasiDriveStatus::default(), SasiDriveStatus::default()],
            fdd_activity: [DiskActivityKind::Idle; 2],
            hdd_activity: [DiskActivityKind::Idle; 2],
            dipsw: PC98_DEFAULT_DIPSW,
            memsw: PC98_DEFAULT_MEMSW,
            clock_mhz: PC98_DEFAULT_SPEED,
            cpu: CpuModel::V30,
            ext_mem_kb: 0,
            paused: false,
            last_error: None,
        }
    }
}

pub struct EmulatorRunner {
    emu_thread: Option<thread::JoinHandle<()>>,
    running: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    cmd_tx: Sender<EmuCommand>,
    input_events: Arc<Mutex<VecDeque<EmuInputEvent>>>,
    latest_frame: Arc<Mutex<Option<FrameBuffer>>>,
    status: Arc<Mutex<EmuStatusSnapshot>>,
    emulated_frames: Arc<AtomicU64>,
    last_input_frame: u64,
    pending_raw_events: Vec<EmuInputEvent>,
    audio: Option<CpalAudio>,
    input_processor: InputProcessor,
}

impl EmulatorRunner {
    pub fn start_with_config(
        machine_config: MachineConfig,
        egui_ctx: egui::Context,
    ) -> Result<EmulatorRunner> {
        let mut machine = EmuCore::new();
        machine
            .init_machine(machine_config)
            .map_err(|e| anyhow!("machine init failed: {e}"))?;

        let initial_sf2_err = machine
            .midi_sf2_error()
            .map(|e| format!("MIDI SoundFont error: {e}"));
        let initial_status = EmuStatusSnapshot {
            fdd: machine.fdd_statuses(),
            hdd: machine.hdd_statuses(),
            fdd_activity: [DiskActivityKind::Idle; 2],
            hdd_activity: [DiskActivityKind::Idle; 2],
            dipsw: machine.dipsw(),
            memsw: machine.memsw(),
            clock_mhz: machine.clock_mhz(),
            cpu: machine.cpu_model(),
            ext_mem_kb: machine.ext_mem_kb(),
            paused: false,
            last_error: initial_sf2_err,
        };

        let mut input_processor = InputProcessor::new();
        input_processor.set_frame_rate_hz(machine.target_frame_rate_hz());
        input_processor.set_max_cycles_per_sec(machine.max_cycles_per_sec());

        let mut audio = CpalAudio::new();
        if let Err(e) = audio.init() {
            log::warn!("Audio unavailable, continuing without sound: {e:#}");
        }
        let audio_ring = audio.ring.clone();

        let running = Arc::new(AtomicBool::new(true));
        let paused = Arc::new(AtomicBool::new(false));
        let (cmd_tx, cmd_rx) = mpsc::channel::<EmuCommand>();
        let input_events = Arc::new(Mutex::new(VecDeque::<EmuInputEvent>::new()));
        let latest_frame = Arc::new(Mutex::new(None::<FrameBuffer>));
        let status = Arc::new(Mutex::new(initial_status));
        let emulated_frames = Arc::new(AtomicU64::new(0));

        let emu_thread = {
            let state = EmuThreadState::new(
                machine,
                EmuThreadShared {
                    running: Arc::clone(&running),
                    paused: Arc::clone(&paused),
                    cmd_rx,
                    input_events: Arc::clone(&input_events),
                    latest_frame: Arc::clone(&latest_frame),
                    status: Arc::clone(&status),
                    emulated_frames: Arc::clone(&emulated_frames),
                    audio_ring,
                    egui_ctx,
                },
            );
            thread::Builder::new()
                .name(EMU_THREAD_NAME.to_string())
                .spawn(move || state.run())?
        };

        Ok(EmulatorRunner {
            emu_thread: Some(emu_thread),
            running,
            paused,
            cmd_tx,
            input_events,
            latest_frame,
            status,
            emulated_frames,
            last_input_frame: 0,
            pending_raw_events: Vec::new(),
            audio: Some(audio),
            input_processor,
        })
    }

    pub fn send_command(&self, cmd: EmuCommand) {
        if let Err(err) = self.cmd_tx.send(cmd) {
            log::warn!("Failed to deliver command to emulator thread: {err}");
        }
    }

    pub fn insert_floppy(&self, drive: usize, path: PathBuf, data: Vec<u8>, write_protected: bool) {
        self.send_command(EmuCommand::InsertFloppy {
            drive,
            path,
            data,
            write_protected,
        });
    }

    pub fn eject_floppy(&self, drive: usize) {
        self.send_command(EmuCommand::EjectFloppy { drive });
    }

    pub fn set_floppy_write_protect(&self, drive: usize, protected: bool) {
        self.send_command(EmuCommand::SetFloppyWriteProtect { drive, protected });
    }

    pub fn flush_floppies(&self) {
        self.send_command(EmuCommand::FlushFloppies);
    }

    pub fn reset_with_held_keys(&mut self, kind: ResetKind, held_keys: Vec<u8>) {
        self.paused.store(false, Ordering::Release);
        self.pending_raw_events.clear();
        self.input_processor.reset_cycle_counter();
        lock_unpoisoned(&self.input_events).clear();
        self.send_command(EmuCommand::Reset { kind, held_keys });
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }

    pub fn set_paused(&mut self, paused: bool, ticks_ms: u64, keep_pressed_keys: &[u8]) {
        if self.paused.swap(paused, Ordering::AcqRel) == paused {
            return;
        }
        self.pending_raw_events.clear();
        if paused {
            let released = self
                .input_processor
                .release_pressed_keys_except(ticks_ms, keep_pressed_keys);
            if !released.is_empty() {
                lock_unpoisoned(&self.input_events).extend(released);
            }
        } else {
            self.input_processor.set_start_ticks(ticks_ms);
        }
        self.send_command(EmuCommand::SetPaused(paused));
    }

    pub fn apply_live_settings(&mut self, update: LiveSettingsUpdate) {
        let clamped_mhz = clamp_clock_mhz(update.clock_mhz);
        let cycles_per_sec = (clamped_mhz * 1_000_000.0).round() as u64;
        self.input_processor.set_max_cycles_per_sec(cycles_per_sec);
        self.send_command(EmuCommand::ApplySettings(update));
    }

    pub fn set_soundfont(&self, loaded: Option<LoadedSoundFont>) {
        self.send_command(EmuCommand::SetSoundFont { loaded });
    }

    pub fn request_diagnostic_capture(&self, frames: u32) -> Receiver<DiagnosticCapture> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.send_command(EmuCommand::CaptureDiagnostic { frames, reply_tx });
        reply_rx
    }

    pub fn status_snapshot(&self) -> EmuStatusSnapshot {
        let mut snap = lock_unpoisoned(&self.status).clone();
        snap.paused = self.paused.load(Ordering::Acquire);
        snap
    }

    pub fn clear_last_error(&self) {
        lock_unpoisoned(&self.status).last_error = None;
    }

    pub fn set_last_error(&self, msg: String) {
        lock_unpoisoned(&self.status).last_error = Some(msg);
    }

    pub fn push_inputs(&mut self, events: Vec<EmuInputEvent>, end_ticks_ms: u64) {
        self.push_inputs_inner(events, end_ticks_ms, false);
    }

    /// Immediately flushes input events without waiting for the next emulated frame.
    /// Used when releasing transient keys on modal entry so releases are never stuck while modal is open.
    pub fn push_inputs_immediate(&mut self, events: Vec<EmuInputEvent>, end_ticks_ms: u64) {
        self.push_inputs_inner(events, end_ticks_ms, true);
    }

    pub fn poll_latest_frame(&mut self, ticks_ms: u64) -> Option<FrameBuffer> {
        let fb = lock_unpoisoned(&self.latest_frame).take();
        if fb.is_some() {
            self.input_processor.set_start_ticks(ticks_ms);
        }
        fb
    }

    pub fn shutdown(&mut self) {
        let _ = self.cmd_tx.send(EmuCommand::Shutdown);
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

    fn push_inputs_inner(
        &mut self,
        events: Vec<EmuInputEvent>,
        end_ticks_ms: u64,
        force_immediate: bool,
    ) {
        if events.iter().any(|e| e.kind == EmuInputKind::Quit) {
            self.running.store(false, Ordering::Relaxed);
        }
        self.pending_raw_events.extend(events);

        let produced = self.emulated_frames.load(Ordering::Acquire);
        if !force_immediate && produced <= self.last_input_frame {
            return;
        }
        let skipped = produced.saturating_sub(self.last_input_frame);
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
            use qutebee_core::types::DEBUG2_FIRED;
            DEBUG2_FIRED.store(true, Ordering::Relaxed);
            log::info!("[EMU] F12 probe triggered");
        }

        let new_events = self.input_processor.events();
        if !new_events.is_empty() {
            lock_unpoisoned(&self.input_events).extend(new_events);
        }
    }
}

impl Drop for EmulatorRunner {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct EmuThreadShared {
    running: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    cmd_rx: Receiver<EmuCommand>,
    input_events: Arc<Mutex<VecDeque<EmuInputEvent>>>,
    latest_frame: Arc<Mutex<Option<FrameBuffer>>>,
    status: Arc<Mutex<EmuStatusSnapshot>>,
    emulated_frames: Arc<AtomicU64>,
    audio_ring: Arc<AudioRingBuffer>,
    egui_ctx: egui::Context,
}

#[derive(Default)]
struct CommandEffects {
    status_changed: bool,
    last_error: Option<String>,
    clear_error: bool,
}

struct EmuThreadState {
    machine: EmuCore,
    shared: EmuThreadShared,
    silence: Vec<f32>,
    next_frame_time: Instant,
    local_events: VecDeque<EmuInputEvent>,
    dirty_since: Option<Instant>,
    last_dirty_flags: [bool; 2],
    last_hdd_dirty_flags: [bool; 2],
    last_dipsw: [u8; 3],
    last_memsw: [u8; 8],
    fdd_hold: [(DiskActivityKind, u8); 2],
    hdd_hold: [(DiskActivityKind, u8); 2],
    last_fdd_act: [DiskActivityKind; 2],
    last_hdd_act: [DiskActivityKind; 2],
    last_paused: bool,
    paused: bool,
    pause_silence_written: bool,
    pending_diag_reply: Option<Sender<DiagnosticCapture>>,
}

impl EmuThreadState {
    fn new(machine: EmuCore, shared: EmuThreadShared) -> Self {
        let last_dipsw = machine.dipsw();
        let last_memsw = machine.memsw();
        Self {
            machine,
            shared,
            silence: vec![0.0f32; MAX_AUDIO_FRAMES_PER_VIDEO_FRAME * 2],
            next_frame_time: Instant::now(),
            local_events: VecDeque::new(),
            dirty_since: None,
            last_dirty_flags: [false, false],
            last_hdd_dirty_flags: [false, false],
            last_dipsw,
            last_memsw,
            fdd_hold: [(DiskActivityKind::Idle, 0); 2],
            hdd_hold: [(DiskActivityKind::Idle, 0); 2],
            last_fdd_act: [DiskActivityKind::Idle; 2],
            last_hdd_act: [DiskActivityKind::Idle; 2],
            last_paused: false,
            paused: false,
            pause_silence_written: false,
            pending_diag_reply: None,
        }
    }

    fn run(mut self) {
        let initial_pad_samples =
            ((SAMPLE_RATE / self.machine.target_frame_rate_hz()).ceil() as usize * 2)
                .min(self.silence.len());
        self.shared
            .audio_ring
            .write(&self.silence[..initial_pad_samples]);

        while self.shared.running.load(Ordering::Relaxed) {
            let mut fx = CommandEffects::default();

            if self.paused {
                match self.shared.cmd_rx.recv_timeout(Duration::from_millis(16)) {
                    Ok(cmd) => {
                        if !self.handle_command(cmd, &mut fx) {
                            break;
                        }
                        while let Ok(cmd) = self.shared.cmd_rx.try_recv() {
                            if !self.handle_command(cmd, &mut fx) {
                                break;
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        self.shared.running.store(false, Ordering::Relaxed);
                        break;
                    }
                }

                if !self.shared.running.load(Ordering::Relaxed) {
                    break;
                }

                if self.paused {
                    if !self.pause_silence_written {
                        self.write_pause_silence();
                    }
                    if fx.status_changed || fx.last_error.is_some() || fx.clear_error {
                        self.sync_status(
                            [DiskActivityKind::Idle; 2],
                            [DiskActivityKind::Idle; 2],
                            fx,
                        );
                        self.shared.egui_ctx.request_repaint();
                    }
                    continue;
                }
            } else {
                // 1. Drain control commands from GUI.
                while let Ok(cmd) = self.shared.cmd_rx.try_recv() {
                    if !self.handle_command(cmd, &mut fx) {
                        break;
                    }
                }

                if !self.shared.running.load(Ordering::Relaxed) {
                    break;
                }

                if self.paused {
                    self.sync_status(
                        [DiskActivityKind::Idle; 2],
                        [DiskActivityKind::Idle; 2],
                        fx,
                    );
                    self.shared.egui_ctx.request_repaint();
                    continue;
                }
            }

            // 2. Execute one video frame, update status/framebuffer, and pace audio/video.
            self.run_frame(fx);
        }

        if let Err(e) = self.machine.flush_to_disk() {
            log::error!("Failed to flush disk images on shutdown: {e}");
        }
    }

    fn write_pause_silence(&mut self) {
        let pad_samples = ((SAMPLE_RATE / self.machine.target_frame_rate_hz()).ceil() as usize * 2)
            .clamp(8, self.silence.len());
        if self.shared.audio_ring.write(&self.silence[..pad_samples]) >= 4 {
            self.pause_silence_written = true;
        }
    }

    /// Processes a single `EmuCommand`. Returns `false` when `EmuCommand::Shutdown` is received.
    fn handle_command(&mut self, cmd: EmuCommand, fx: &mut CommandEffects) -> bool {
        match cmd {
            EmuCommand::InsertFloppy {
                drive,
                path,
                data,
                write_protected,
            } => {
                match self.machine.insert_disk_with_protect(
                    drive,
                    &data,
                    Some(path.clone()),
                    write_protected,
                ) {
                    Ok(()) => {
                        log::info!("Inserted FDD{} image: {}", drive + 1, path.display());
                        self.dirty_since = None;
                        fx.clear_error = true;
                    }
                    Err(e) => {
                        log::error!("Failed to insert FDD{}: {e}", drive + 1);
                        fx.last_error = Some(format!("FDD{} open failed: {e}", drive + 1));
                    }
                }
                fx.status_changed = true;
            }
            EmuCommand::EjectFloppy { drive } => {
                if let Err(e) = self.machine.eject_disk(drive) {
                    log::error!("Failed to eject FDD{}: {e}", drive + 1);
                    fx.last_error = Some(format!("FDD{} eject failed: {e}", drive + 1));
                } else {
                    log::info!("Ejected FDD{}", drive + 1);
                    fx.clear_error = true;
                }
                fx.status_changed = true;
            }
            EmuCommand::SetFloppyWriteProtect { drive, protected } => {
                if let Err(e) = self.machine.set_disk_write_protected(drive, protected) {
                    log::error!("Failed to update FDD{} write protect: {e}", drive + 1);
                    fx.last_error = Some(e);
                } else {
                    fx.clear_error = true;
                }
                fx.status_changed = true;
            }
            EmuCommand::FlushFloppies => {
                if let Err(e) = self.machine.flush_to_disk() {
                    log::error!("Failed to flush disk images: {e}");
                    fx.last_error = Some(e);
                } else {
                    self.dirty_since = None;
                    fx.clear_error = true;
                }
                fx.status_changed = true;
            }
            EmuCommand::Reset { kind, held_keys } => {
                self.paused = false;
                self.shared.paused.store(false, Ordering::Release);
                self.pause_silence_written = false;
                self.next_frame_time = Instant::now();
                self.local_events.clear();
                self.pending_diag_reply = None;
                lock_unpoisoned(&self.shared.input_events).clear();
                if let Err(e) = self.machine.reset(kind) {
                    log::error!("System reset ({kind:?}) failed: {e}");
                    fx.last_error = Some(e);
                } else {
                    log::info!("System reset executed ({kind:?})");
                    self.dirty_since = None;
                    fx.clear_error = true;
                    self.fdd_hold = [(DiskActivityKind::Idle, 0); 2];
                    self.hdd_hold = [(DiskActivityKind::Idle, 0); 2];
                    for scan_code in held_keys {
                        self.local_events.push_back(EmuInputEvent {
                            kind: EmuInputKind::Key,
                            timestamp_ms: 0,
                            fire_cycle: 0,
                            scan_code: scan_code & 0x7F,
                            pressed: true,
                            x_rel: 0,
                            y_rel: 0,
                        });
                    }
                }
                fx.status_changed = true;
            }
            EmuCommand::ApplySettings(upd) => {
                self.machine.set_clock_mhz(upd.clock_mhz);
                self.machine.set_dipsw(upd.dipsw);
                self.machine.set_memsw(upd.memsw);
                self.machine.set_audio_volumes(upd.volume);
                self.machine.set_io_wait_enabled(upd.io_wait_enabled);
                fx.clear_error = true;
                fx.status_changed = true;
            }
            EmuCommand::SetSoundFont { loaded } => {
                match self.machine.set_midi_soundfont(loaded) {
                    Ok(()) => {
                        fx.clear_error = true;
                    }
                    Err(e) => {
                        log::error!("Failed to apply SoundFont: {e}");
                        fx.last_error = Some(format!("MIDI SoundFont error: {e}"));
                    }
                }
                fx.status_changed = true;
            }
            EmuCommand::CaptureDiagnostic { frames, reply_tx } => {
                if frames == 0 || self.paused {
                    let _ = reply_tx.send(self.machine.capture_instant_diagnostic());
                    self.shared.egui_ctx.request_repaint();
                } else {
                    self.machine.start_debug_probe(frames, false);
                    self.pending_diag_reply = Some(reply_tx);
                }
            }
            EmuCommand::SetPaused(paused) => {
                self.paused = paused;
                self.shared.paused.store(paused, Ordering::Release);
                if paused {
                    self.pause_silence_written = false;
                    self.write_pause_silence();
                    self.fdd_hold = [(DiskActivityKind::Idle, 0); 2];
                    self.hdd_hold = [(DiskActivityKind::Idle, 0); 2];
                    if self.machine.has_dirty_disk() {
                        if let Err(e) = self.machine.flush_to_disk() {
                            log::error!("Auto-flush on pause failed: {e}");
                            fx.last_error = Some(e);
                        }
                        self.dirty_since = None;
                    }
                    if let Some(tx) = self.pending_diag_reply.take() {
                        let capture = self
                            .machine
                            .take_diagnostic_capture()
                            .unwrap_or_else(|| self.machine.capture_instant_diagnostic());
                        let _ = tx.send(capture);
                        self.shared.egui_ctx.request_repaint();
                    }
                } else {
                    self.pause_silence_written = false;
                    self.next_frame_time = Instant::now();
                }
                fx.status_changed = true;
            }
            EmuCommand::Shutdown => {
                self.shared.running.store(false, Ordering::Relaxed);
                self.pending_diag_reply = None;
                return false;
            }
        }
        true
    }

    fn run_frame(&mut self, mut fx: CommandEffects) {
        {
            let mut shared = lock_unpoisoned(&self.shared.input_events);
            self.local_events.extend(shared.drain(..));
        }
        let frame_out = self
            .machine
            .run_frame_output(&mut self.local_events, FrameCaptureOptions::default());

        if self.pending_diag_reply.is_some() {
            if let Some(capture) = self.machine.take_diagnostic_capture() {
                if let Some(tx) = self.pending_diag_reply.take() {
                    let _ = tx.send(capture);
                    self.shared.egui_ctx.request_repaint();
                }
            }
        }

        // 3. Debounced auto-flush when guest writes to a floppy/HDD image.
        if self.machine.has_dirty_disk() {
            let started = *self.dirty_since.get_or_insert_with(Instant::now);
            if started.elapsed() >= AUTO_FLUSH_DELAY {
                if let Err(e) = self.machine.flush_to_disk() {
                    log::error!("Auto-flush failed: {e}");
                    fx.last_error = Some(e);
                }
                self.dirty_since = None;
                fx.status_changed = true;
            }
        } else {
            self.dirty_since = None;
        }

        self.sync_status(frame_out.fdd_activity, frame_out.hdd_activity, fx);

        *lock_unpoisoned(&self.shared.latest_frame) = Some(frame_out.framebuffer);
        self.shared.emulated_frames.fetch_add(1, Ordering::Release);
        self.shared.egui_ctx.request_repaint();

        self.pace_and_write_audio(&frame_out.audio_samples, frame_out.target_frame_rate_hz);
    }

    fn sync_status(
        &mut self,
        fdd_raw: [DiskActivityKind; 2],
        hdd_raw: [DiskActivityKind; 2],
        fx: CommandEffects,
    ) {
        let cur_fdd_act = update_activity_hold(&mut self.fdd_hold, fdd_raw);
        let cur_hdd_act = update_activity_hold(&mut self.hdd_hold, hdd_raw);

        // 4. Publish status snapshot when state, activity, or error changes.
        let cur_statuses = self.machine.fdd_statuses();
        let cur_hdd_statuses = self.machine.hdd_statuses();
        let cur_dirty = [cur_statuses[0].dirty, cur_statuses[1].dirty];
        let cur_hdd_dirty = [cur_hdd_statuses[0].dirty, cur_hdd_statuses[1].dirty];
        let cur_dipsw = self.machine.dipsw();
        let cur_memsw = self.machine.memsw();

        if fx.status_changed
            || cur_dirty != self.last_dirty_flags
            || cur_hdd_dirty != self.last_hdd_dirty_flags
            || cur_fdd_act != self.last_fdd_act
            || cur_hdd_act != self.last_hdd_act
            || cur_dipsw != self.last_dipsw
            || cur_memsw != self.last_memsw
            || self.paused != self.last_paused
            || fx.last_error.is_some()
            || fx.clear_error
        {
            self.last_dirty_flags = cur_dirty;
            self.last_hdd_dirty_flags = cur_hdd_dirty;
            self.last_fdd_act = cur_fdd_act;
            self.last_hdd_act = cur_hdd_act;
            self.last_dipsw = cur_dipsw;
            self.last_memsw = cur_memsw;
            self.last_paused = self.paused;
            let mut snap = lock_unpoisoned(&self.shared.status);
            snap.fdd = cur_statuses;
            snap.hdd = cur_hdd_statuses;
            snap.fdd_activity = cur_fdd_act;
            snap.hdd_activity = cur_hdd_act;
            snap.dipsw = cur_dipsw;
            snap.memsw = cur_memsw;
            snap.clock_mhz = self.machine.clock_mhz();
            snap.paused = self.paused;
            if let Some(err) = fx.last_error {
                snap.last_error = Some(err);
            } else if fx.clear_error {
                snap.last_error = None;
            }
        }
    }

    fn pace_and_write_audio(&mut self, audio_samples: &[f32], target_frame_rate_hz: f64) {
        let frame_hz = target_frame_rate_hz.clamp(20.0, 120.0);
        let min_audio_samples =
            ((SAMPLE_RATE / frame_hz).ceil() as usize * 2).min(self.silence.len());

        self.shared.audio_ring.write(audio_samples);
        let current_len = self.shared.audio_ring.len();
        if current_len < min_audio_samples {
            let padding = min_audio_samples - current_len;
            self.shared.audio_ring.write(&self.silence[..padding]);
        }

        if !self.shared.running.load(Ordering::Relaxed) {
            return;
        }

        let target_frame_duration = Duration::from_secs_f64(1.0 / frame_hz);
        self.next_frame_time += target_frame_duration;
        let now = Instant::now();
        if let Some(remaining) = self.next_frame_time.checked_duration_since(now) {
            thread::sleep(remaining);
        } else {
            self.next_frame_time = now;
        }
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

fn update_activity_hold(
    hold: &mut [(DiskActivityKind, u8); 2],
    raw: [DiskActivityKind; 2],
) -> [DiskActivityKind; 2] {
    let mut out = [DiskActivityKind::Idle; 2];
    for i in 0..2 {
        match raw[i] {
            DiskActivityKind::Write => {
                hold[i] = (DiskActivityKind::Write, ACTIVITY_HOLD_FRAMES);
            }
            DiskActivityKind::Read => {
                if hold[i].0 == DiskActivityKind::Write && hold[i].1 > 0 {
                    hold[i].1 = hold[i].1.saturating_sub(1);
                } else {
                    hold[i] = (DiskActivityKind::Read, ACTIVITY_HOLD_FRAMES);
                }
            }
            DiskActivityKind::Idle => {
                if hold[i].1 > 0 {
                    hold[i].1 -= 1;
                    if hold[i].1 == 0 {
                        hold[i].0 = DiskActivityKind::Idle;
                    }
                } else {
                    hold[i].0 = DiskActivityKind::Idle;
                }
            }
        }
        out[i] = hold[i].0;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_test_thread_state() -> (EmuThreadState, Sender<EmuCommand>, Arc<AudioRingBuffer>) {
        let machine = EmuCore::new();
        let running = Arc::new(AtomicBool::new(true));
        let paused = Arc::new(AtomicBool::new(false));
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let audio_ring = Arc::new(AudioRingBuffer::new(4096));
        let state = EmuThreadState::new(
            machine,
            EmuThreadShared {
                running,
                paused,
                cmd_rx,
                input_events: Arc::new(Mutex::new(VecDeque::new())),
                latest_frame: Arc::new(Mutex::new(None)),
                status: Arc::new(Mutex::new(EmuStatusSnapshot::default())),
                emulated_frames: Arc::new(AtomicU64::new(0)),
                audio_ring: Arc::clone(&audio_ring),
                egui_ctx: egui::Context::default(),
            },
        );
        (state, cmd_tx, audio_ring)
    }

    #[test]
    fn pause_writes_silence_answers_instant_diag_and_reset_resumes() {
        let (mut state, _tx, ring) = make_test_thread_state();
        let mut fx = CommandEffects::default();

        // Enter pause
        assert!(state.handle_command(EmuCommand::SetPaused(true), &mut fx));
        assert!(state.paused);
        assert!(state.shared.paused.load(Ordering::Acquire));
        assert!(state.pause_silence_written);
        assert!(ring.len() >= 4);
        let mut buf = vec![1.0f32; ring.len()];
        let read = ring.read(&mut buf);
        assert!(read >= 4);
        assert!(buf[..read].iter().all(|&s| s == 0.0));

        // Diagnostic capture while paused returns instant snapshot immediately (even if frames > 0)
        let (reply_tx, reply_rx) = mpsc::channel();
        assert!(state.handle_command(
            EmuCommand::CaptureDiagnostic {
                frames: 0,
                reply_tx
            },
            &mut fx
        ));
        let diag = reply_rx
            .try_recv()
            .expect("instant diagnostic should be sent immediately while paused");
        assert!(diag.profile.is_none());

        // Reset while paused automatically resumes emulation
        let mut reset_fx = CommandEffects::default();
        assert!(state.handle_command(
            EmuCommand::Reset {
                kind: ResetKind::Soft,
                held_keys: Vec::new(),
            },
            &mut reset_fx
        ));
        assert!(!state.paused);
        assert!(!state.shared.paused.load(Ordering::Acquire));
    }

    #[test]
    fn pause_completes_in_flight_diagnostic_capture_immediately() {
        let (mut state, _tx, _ring) = make_test_thread_state();
        let mut fx = CommandEffects::default();

        let (reply_tx, reply_rx) = mpsc::channel();
        assert!(state.handle_command(
            EmuCommand::CaptureDiagnostic {
                frames: 30,
                reply_tx
            },
            &mut fx
        ));
        assert!(state.pending_diag_reply.is_some());
        assert!(reply_rx.try_recv().is_err());

        // Pausing while 30-frame capture is active flushes an instant snapshot instead of hanging
        assert!(state.handle_command(EmuCommand::SetPaused(true), &mut fx));
        assert!(state.pending_diag_reply.is_none());
        let diag = reply_rx
            .try_recv()
            .expect("pausing must resolve pending diagnostic capture");
        assert!(diag.profile.is_none());
    }
}
