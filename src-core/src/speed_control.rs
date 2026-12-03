use crate::machine::Timing;
use crate::types::PC98_DEFAULT_SPEED;

pub struct SpeedControl {
    max_cycles_per_sec: u64,
}

impl Default for SpeedControl {
    fn default() -> Self {
        Self::new()
    }
}

impl SpeedControl {
    pub fn new() -> SpeedControl {
        SpeedControl {
            max_cycles_per_sec: 0,
        }
    }

    pub fn set_speed(&mut self, speed: f64, timing: &mut Timing) {
        let speed = if !(4.0..=100.0).contains(&speed) {
            log::warn!("Invalid speed: {}", speed);
            PC98_DEFAULT_SPEED
        } else {
            speed
        };
        self.max_cycles_per_sec = (speed * 1_000_000.0) as u64;
        timing.set_freq(self.max_cycles_per_sec);
        log::info!(
            "[MACHINE] Throttling speed to approximately a {:02} MHz V30 ({} cycles/sec)\n",
            speed,
            self.max_cycles_per_sec
        );
    }

    pub fn max_cycles_per_sec(&self) -> u64 {
        self.max_cycles_per_sec
    }
}
