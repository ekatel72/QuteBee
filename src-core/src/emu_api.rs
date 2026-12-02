use crate::machine::modules::disk::BiosDisk;
use crate::machine::{Machine, MachineConfig};
use crate::sync_state::{EmuInputEvent, FrameBuffer};
use std::collections::VecDeque;
use std::path::PathBuf;

#[cfg(debug_assertions)]
#[allow(unused)]
use crate::types::LOGGING_ENABLED;
#[cfg(debug_assertions)]
#[allow(unused)]
use std::sync::atomic::Ordering;

pub struct EmuCore {
    inner: Machine,
}

impl EmuCore {
    pub fn new() -> Self {
        Self {
            inner: Machine::new(),
        }
    }

    pub fn init_machine_sdl(
        &mut self,
        config: MachineConfig,
        bios_disk: BiosDisk,
    ) -> Result<(), String> {
        self.inner.init(config, bios_disk);
        Ok(())
    }

    pub fn execute_frame_with_events(&mut self, input_events: &mut VecDeque<EmuInputEvent>) {
        self.inner.execute_frame(input_events);
    }

    /// Render the current screen and return a framebuffer.
    pub fn render_screen_sdl(&mut self) -> FrameBuffer {
        self.inner.data_bus.render_vga();
        if let Some((pixels, stride, width, height)) = self.inner.data_bus.vga_texture_data() {
            FrameBuffer {
                pixels: pixels.to_vec(),
                stride,
                width,
                height,
            }
        } else {
            panic!("Failed to retrieve pixel data.");
        }
    }

    pub fn max_cycles_per_sec(&self) -> u64 {
        self.inner.spd_ctrl.max_cycles_per_sec()
    }

    pub fn is_pc98(&self) -> bool {
        self.inner.data_bus.is_pc98()
    }

    pub fn flush_to_disk(&self) -> Result<(), String> {
        self.inner
            .flush_to_disk()
            .map_err(|e| format!("flush_to_disk error: {}", e))
    }

    /// Insert a disk image into the given drive number (0=A:, 1=B:, ...).
    pub fn insert_disk(
        &mut self,
        drivenum: usize,
        data: &[u8],
        path: Option<PathBuf>,
    ) -> Result<(), String> {
        self.inner
            .insert_disk(drivenum, data.to_vec(), path)
            .map_err(|e| format!("insert_disk error: {}", e))?;
        Ok(())
    }

    /// Set the boot drive.
    pub fn set_boot_drive(&mut self, drive: u8) {
        use crate::machine::BootDrive;
        let bd = match drive {
            0x00 => BootDrive::Fd0,
            0x01 => BootDrive::Fd1,
            0x80 => BootDrive::Hd0,
            0x81 => BootDrive::Hd1,
            _ => BootDrive::Fd0,
        };
        self.inner.set_boot_drive(bd);
    }

    pub fn drain_audio_samples_sdl(&mut self) -> Vec<f32> {
        self.inner.drain_audio_samples()
    }
}

impl Default for EmuCore {
    fn default() -> Self {
        Self::new()
    }
}
