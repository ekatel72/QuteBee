use crate::machine::Timing;
use crate::types::DEFAULT_SPEED;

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
        let speed = if speed < 4.0 || speed > 100.0 {
            log::warn!("Invalid speed: {}", speed);
            DEFAULT_SPEED
        } else {
            speed
        };
        self.max_cycles_per_sec = (speed * 1_000_000.0) as u64;
        timing.set_freq(self.max_cycles_per_sec);
        log::info!(
            "[MACHINE] Throttling speed to approximately a {:02} MHz 80186 ({} cycles/sec)\n",
            speed,
            self.max_cycles_per_sec
        );
    }

    pub fn max_cycles_per_sec(&self) -> u64 {
        self.max_cycles_per_sec
    }
}
