use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const PC98_DEFAULT_SPEED: f64 = 10.0;
pub const PC98_CLOCK_MIN_MHZ: f64 = 5.0;
pub const PC98_CLOCK_MAX_MHZ: f64 = 100.0;
pub const PC98_DEFAULT_FREQUENCY: u64 = 10_000_000;
pub const PC98_FB_WIDTH: u32 = 640;
pub const PC98_FB_HEIGHT: u32 = 400;
pub const PC98_VSYNC_HZ: f64 = 56.4;
pub const PC98_VSYNC_TICK_HZ: f64 = PC98_VSYNC_HZ * 10.0; // 564.0Hz
pub const PC98_BIOS_ROM_SIZE: usize = 0x18000; // 96KB (0xE8000-0xFFFFF)
pub const PC98_ITF_ROM_SIZE: usize = 0x08000; // 32KB (0xF8000-0xFFFFF overlay)
pub const PC98_FONT_ROM_SIZE: usize = 0x46800; // 288,768 bytes
pub const PC98_SOUND_ROM_SIZE: usize = 0x04000; // 16KB (0xCC000-0xCFFFF)
pub const PC98_SASI_ROM_SIZE: usize = 0x01000; // 4KB (0xD0000-0xD0FFF)
pub const PC98_FDC_INT_DELAY_CYCLES: u64 = 512;
pub const PC98_SASI_INT_DELAY_CYCLES: u64 = 4000;
pub const PC98_KBD_XFER_HZ: f64 = 1920.0; // 19,200 bps / 10 bits = 1,920 bytes/sec
pub const SAMPLE_RATE: f64 = 48000.0;
pub const FPS: u64 = 60;
pub const AUDIO_FRAMES_PER_VIDEO_FRAME: usize = (SAMPLE_RATE / FPS as f64) as usize; // 800
pub const AUDIO_SAMPLES_PER_VIDEO_FRAME: usize = AUDIO_FRAMES_PER_VIDEO_FRAME * 2; // 1600

#[cfg(debug_assertions)]
use std::sync::atomic::AtomicBool;
#[cfg(debug_assertions)]
pub static LOGGING_ENABLED: AtomicBool = AtomicBool::new(false);
#[cfg(debug_assertions)]
pub static DEBUG2_FIRED: AtomicBool = AtomicBool::new(false);

static TEMP_PATH_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug)]
pub enum TimerCalleeId {
    I8253,
    Pc98Vsync,
    Pc98FdcInt,
    Pc98SasiInt,
    Pc98Kbd,
    Pc98OpnaTimerA,
    Pc98OpnaTimerB,
    Pc98Pcm86Irq,
    Pc98Mouse,
}

pub struct Timer {
    pub interval: u64,
    pub previous: u64,
    pub enabled: bool,
    pub callee_id: TimerCalleeId,
    pub hz: u64,
}

pub fn generate_temp_path_in(dir: &Path, prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    let seq = TEMP_PATH_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = format!("{}_{}_{}_{}.tmp", prefix, std::process::id(), nanos, seq);
    dir.join(file_name)
}
