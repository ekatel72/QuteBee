pub use crate::machine::modules::disk::creator::{
    create_raw_disk_image, DiskImageKind, DiskInitFill,
};
pub use crate::machine::modules::disk::fdc::FddDriveStatus;
pub use crate::machine::modules::disk::hdd::{
    DiskActivityKind, HddGeometry, HddImage, HddImageFormat, HddInterface, SasiDriveStatus,
    SASI_MAX_BYTES,
};
pub use crate::machine::{
    clear_sf2_cache, load_sf2_file, probe_sf2_file, AudioVolumeConfig, CpuModel, GdcTimingParams,
    LoadedSoundFont, MidiMode, Mpu98iiStatus, ResetKind, RtcClockSource, RtcDateTime, Sf2Metadata,
    PC98_DEFAULT_DIPSW, PC98_DEFAULT_MEMSW,
};
use crate::machine::{Machine, MachineConfig};
use crate::sync_state::{EmuInputEvent, FrameBuffer};
use std::collections::VecDeque;
use std::path::PathBuf;

pub struct EmuCore {
    inner: Machine,
}

impl EmuCore {
    pub fn new() -> Self {
        Self {
            inner: Machine::new(),
        }
    }

    pub fn init_machine(&mut self, config: MachineConfig) -> Result<(), String> {
        self.inner.init(config);
        Ok(())
    }

    pub fn reset(&mut self, kind: ResetKind) -> Result<(), String> {
        self.inner
            .reset(kind)
            .map_err(|e| format!("reset error: {e}"))
    }

    pub fn execute_frame_with_events(&mut self, input_events: &mut VecDeque<EmuInputEvent>) {
        self.inner.execute_frame(input_events);
    }

    /// Render the current screen and return a framebuffer.
    pub fn render_screen(&mut self) -> FrameBuffer {
        self.inner.data_bus.render_screen();
        let (pixels, stride, width, height) = self.inner.data_bus.texture_data();
        FrameBuffer {
            pixels: pixels.to_vec(),
            stride,
            width,
            height,
        }
    }

    pub fn max_cycles_per_sec(&self) -> u64 {
        self.inner.spd_ctrl.max_cycles_per_sec()
    }

    pub fn flush_to_disk(&mut self) -> Result<(), String> {
        self.inner
            .flush_to_disk()
            .map_err(|e| format!("flush_to_disk error: {e}"))
    }

    pub fn has_dirty_disk(&self) -> bool {
        self.inner.has_dirty_disk()
    }

    pub fn fdd_statuses(&self) -> [FddDriveStatus; 2] {
        self.inner.fdd_statuses()
    }

    pub fn hdd_statuses(&self) -> [SasiDriveStatus; 2] {
        self.inner.hdd_statuses()
    }

    /// Insert a floppy disk image into the given drive number (0=A:, 1=B:).
    pub fn insert_disk(
        &mut self,
        drivenum: usize,
        data: &[u8],
        path: Option<PathBuf>,
    ) -> Result<(), String> {
        self.insert_disk_with_protect(drivenum, data, path, false)
    }

    pub fn insert_disk_with_protect(
        &mut self,
        drivenum: usize,
        data: &[u8],
        path: Option<PathBuf>,
        force_write_protect: bool,
    ) -> Result<(), String> {
        self.inner
            .insert_disk_with_protect(drivenum, data.to_vec(), path, force_write_protect)
            .map_err(|e| format!("insert_disk error: {e}"))
    }

    pub fn eject_disk(&mut self, drivenum: usize) -> Result<(), String> {
        self.inner
            .eject_disk(drivenum)
            .map_err(|e| format!("eject_disk error: {e}"))
    }

    pub fn set_disk_write_protected(
        &mut self,
        drivenum: usize,
        protected: bool,
    ) -> Result<(), String> {
        self.inner
            .set_disk_write_protected(drivenum, protected)
            .map_err(|e| format!("set_disk_write_protected error: {e}"))
    }

    pub fn drain_audio_samples(&mut self) -> Vec<f32> {
        self.inner.drain_audio_samples()
    }

    pub fn cpu_model(&self) -> CpuModel {
        self.inner.cpu_model()
    }

    pub fn ext_mem_kb(&self) -> u32 {
        self.inner.ext_mem_kb()
    }

    pub fn set_clock_mhz(&mut self, clock_mhz: f64) -> f64 {
        self.inner.set_clock_mhz(clock_mhz)
    }

    pub fn clock_mhz(&self) -> f64 {
        self.inner.clock_mhz()
    }

    pub fn dipsw(&self) -> [u8; 3] {
        self.inner.dipsw()
    }

    pub fn set_dipsw(&mut self, dipsw: [u8; 3]) {
        self.inner.set_dipsw(dipsw);
    }

    pub fn memsw(&self) -> [u8; 8] {
        self.inner.memsw()
    }

    pub fn set_memsw(&mut self, memsw: [u8; 8]) {
        self.inner.set_memsw(memsw);
    }

    pub fn set_audio_volumes(&mut self, volume: AudioVolumeConfig) {
        self.inner.set_audio_volumes(volume);
    }

    pub fn set_midi_soundfont(&mut self, loaded: Option<LoadedSoundFont>) -> Result<(), String> {
        self.inner.set_midi_soundfont(loaded)
    }

    pub fn midi_sf2_error(&self) -> Option<String> {
        self.inner.midi_sf2_error()
    }

    pub fn mpu98ii_status(&self) -> Mpu98iiStatus {
        self.inner.mpu98ii_status()
    }

    pub fn take_fdd_activity(&mut self) -> [DiskActivityKind; 2] {
        self.inner.take_fdd_activity()
    }

    pub fn take_hdd_activity(&mut self) -> [DiskActivityKind; 2] {
        self.inner.take_hdd_activity()
    }

    pub fn target_frame_rate_hz(&self) -> f64 {
        self.inner.target_frame_rate_hz()
    }

    pub fn set_io_wait_enabled(&mut self, enabled: bool) {
        self.inner.set_io_wait_enabled(enabled);
    }

    pub fn io_wait_enabled(&self) -> bool {
        self.inner.io_wait_enabled()
    }

    pub fn set_rtc_clock_source(&mut self, source: RtcClockSource) {
        self.inner.set_rtc_clock_source(source);
    }
}

impl Default for EmuCore {
    fn default() -> Self {
        Self::new()
    }
}
