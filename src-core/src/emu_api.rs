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

    pub fn flush_to_disk(&self) -> Result<(), String> {
        self.inner
            .flush_to_disk()
            .map_err(|e| format!("flush_to_disk error: {}", e))
    }

    /// Insert a floppy disk image into the given drive number (0=A:, 1=B:).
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

    pub fn drain_audio_samples(&mut self) -> Vec<f32> {
        self.inner.drain_audio_samples()
    }
}

impl Default for EmuCore {
    fn default() -> Self {
        Self::new()
    }
}
