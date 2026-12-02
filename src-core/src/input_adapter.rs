use std::mem;

use crate::{
    sync_state::{EmuInputEvent, EmuInputKind},
    types::{DEFAULT_FREQUENCY, FPS},
};

const KEY_REPEAT_DELAY: u64 = 500;
const KEY_REPEAT_INTERVAL: u64 = 100;

const MODIFIER_SCAN_CODES: [u8; 4] = [0x1D, 0x2A, 0x36, 0x38]; // LCtrl, LShift, RShift, LAlt
const PC98_MODIFIER_SCAN_CODES: [u8; 5] = [0x70, 0x71, 0x72, 0x73, 0x74]; // SHIFT, CAPS, KANA, GRPH, CTRL

pub struct InputProcessor {
    max_cycles_per_sec: u64,
    cycles_per_frame: u64,
    current_frame: u64,
    start_ticks: u64,
    pc98_mode: bool,
    // Store the repeat fire tick. The index should be emu_scan_code.
    keyboard_state: [Option<u64>; 0x80],
    pending_events: Vec<EmuInputEvent>,
    quit_requested: bool,
    debug1_pressed: bool,
    debug2_pressed: bool,
}

impl Default for InputProcessor {
    fn default() -> Self {
        Self::new()
    }
}

impl InputProcessor {
    pub fn new() -> InputProcessor {
        InputProcessor {
            max_cycles_per_sec: DEFAULT_FREQUENCY,
            cycles_per_frame: DEFAULT_FREQUENCY / FPS,
            current_frame: 1,
            start_ticks: 0,
            pc98_mode: false,
            keyboard_state: [None; 0x80],
            pending_events: Vec::new(),
            quit_requested: false,
            debug1_pressed: false,
            debug2_pressed: false,
        }
    }

    pub fn update_inputs(&mut self, events: Vec<EmuInputEvent>, end_ticks: u64) {
        let start_cycle = self.cycles_per_frame * self.current_frame;
        for evt in events {
            let elapsed_ms = evt.timestamp_ms.saturating_sub(self.start_ticks);
            let fire_cycle = start_cycle + (elapsed_ms * self.max_cycles_per_sec / 1000);

            match evt.kind {
                EmuInputKind::Quit => self.quit_requested = true,
                EmuInputKind::Debug1 => self.debug1_pressed = evt.pressed,
                EmuInputKind::Debug2 => self.debug2_pressed = evt.pressed,
                EmuInputKind::Key => {
                    if evt.pressed {
                        if let Some(slot) = self.keyboard_state.get_mut(evt.scan_code as usize) {
                            *slot = Some(evt.timestamp_ms + KEY_REPEAT_DELAY);
                        }
                        self.pending_events.push(EmuInputEvent {
                            kind: EmuInputKind::Key,
                            timestamp_ms: evt.timestamp_ms,
                            fire_cycle,
                            scan_code: evt.scan_code,
                            pressed: true,
                            x_rel: 0,
                            y_rel: 0,
                        });
                    } else {
                        let code = evt.scan_code & 0x7F;
                        self.keyboard_state[code as usize] = None;
                        self.pending_events.push(EmuInputEvent {
                            kind: EmuInputKind::Key,
                            timestamp_ms: evt.timestamp_ms,
                            fire_cycle,
                            scan_code: evt.scan_code,
                            pressed: false,
                            x_rel: 0,
                            y_rel: 0,
                        });
                    }
                }
                EmuInputKind::MouseMove => {
                    self.pending_events.push(EmuInputEvent {
                        kind: EmuInputKind::MouseMove,
                        timestamp_ms: evt.timestamp_ms,
                        fire_cycle: 0,
                        scan_code: 0,
                        pressed: false,
                        x_rel: evt.x_rel,
                        y_rel: evt.y_rel,
                    });
                }
                EmuInputKind::MouseLeft | EmuInputKind::MouseRight => {
                    self.pending_events.push(EmuInputEvent {
                        kind: evt.kind,
                        timestamp_ms: evt.timestamp_ms,
                        fire_cycle: 0,
                        scan_code: 0,
                        pressed: evt.pressed,
                        x_rel: 0,
                        y_rel: 0,
                    });
                }
                _ => {}
            }
        }

        // Generate keyboard repeat events
        // Repeat Delay: 0.5 seconds, Repeat Interval: 0.1 seconds
        let modifiers: &[u8] = if self.pc98_mode {
            &PC98_MODIFIER_SCAN_CODES
        } else {
            &MODIFIER_SCAN_CODES
        };
        for (code, state) in self.keyboard_state.iter_mut().enumerate() {
            let code = code as u8;
            if modifiers.contains(&code) {
                continue;
            }
            if let Some(fire_tick) = state {
                while *fire_tick < end_ticks {
                    let cycle_offset = ((*fire_tick).saturating_sub(self.start_ticks))
                        * self.max_cycles_per_sec
                        / 1000;
                    self.pending_events.push(EmuInputEvent {
                        kind: EmuInputKind::Key,
                        timestamp_ms: *fire_tick,
                        fire_cycle: start_cycle + cycle_offset,
                        scan_code: code,
                        pressed: true,
                        x_rel: 0,
                        y_rel: 0,
                    });
                    *fire_tick += KEY_REPEAT_INTERVAL;
                }
                *state = Some(*fire_tick);
            }
        }
        self.current_frame += 1;
        self.start_ticks = end_ticks;
    }

    pub fn set_max_cycles_per_sec(&mut self, cycles: u64) {
        self.max_cycles_per_sec = cycles;
        self.cycles_per_frame = cycles / FPS;
    }

    pub fn set_start_ticks(&mut self, ticks: u64) {
        self.start_ticks = ticks;
    }

    pub fn events(&mut self) -> Vec<EmuInputEvent> {
        mem::take(&mut self.pending_events)
    }

    pub fn quit_requested(&self) -> bool {
        self.quit_requested
    }

    pub fn debug1_pressed(&mut self) -> bool {
        let pressed = self.debug1_pressed;
        self.debug1_pressed = false;
        pressed
    }

    pub fn debug2_pressed(&mut self) -> bool {
        let pressed = self.debug2_pressed;
        self.debug2_pressed = false;
        pressed
    }

    pub fn set_pc98_mode(&mut self, enabled: bool) {
        self.pc98_mode = enabled;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pc98_mode_repeats_key_a_0x1d_and_skips_pc98_modifiers() {
        let mut proc = InputProcessor::new();
        proc.set_pc98_mode(true);
        proc.set_max_cycles_per_sec(10_000_000);

        let key_evt = |scan_code: u8, timestamp_ms: u64| EmuInputEvent {
            kind: EmuInputKind::Key,
            timestamp_ms,
            fire_cycle: 0,
            scan_code,
            pressed: true,
            x_rel: 0,
            y_rel: 0,
        };

        // Press 'A' (0x1D, which is XT LCtrl) and PC-98 CTRL (0x74)
        proc.update_inputs(vec![key_evt(0x1D, 100), key_evt(0x74, 100)], 116);
        let initial = proc.events();
        assert_eq!(initial.len(), 2);

        // Advance past repeat delay (500ms -> tick 650ms)
        proc.update_inputs(vec![], 650);
        let repeated = proc.events();
        assert_eq!(repeated.len(), 1);
        assert_eq!(repeated[0].scan_code, 0x1D);
        assert!(repeated[0].pressed);
    }
}
