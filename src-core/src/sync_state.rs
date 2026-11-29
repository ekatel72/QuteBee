#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EmuInputKind {
    None,
    Key,
    MouseMove,
    MouseLeft,
    MouseRight,
    Quit,
    Debug1,
    Debug2,
}

pub struct EmuInputEvent {
    pub kind: EmuInputKind,
    pub timestamp_ms: u64,
    pub fire_cycle: u64,
    pub scan_code: u8,
    pub pressed: bool,
    pub x_rel: i32,
    pub y_rel: i32,
}

pub struct FrameBuffer {
    pub pixels: Vec<u32>,
    pub stride: usize,
    pub width: u32,
    pub height: u32,
}

use std::sync::{Condvar, Mutex};

pub struct FrameSyncState {
    pub main_done: bool,
}

pub struct FrameSync {
    pub cond: Condvar,
    pub state: Mutex<FrameSyncState>,
}

impl Default for FrameSync {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameSync {
    pub fn new() -> Self {
        Self {
            cond: Condvar::new(),
            state: Mutex::new(FrameSyncState { main_done: true }),
        }
    }

    pub fn wait_main_done(&self) {
        let mut st = self.state.lock().unwrap();
        while !st.main_done {
            st = self.cond.wait(st).unwrap();
        }
        st.main_done = false;
    }

    pub fn notify_main_done(&self) {
        let mut st = self.state.lock().unwrap();
        st.main_done = true;
        self.cond.notify_one();
    }
}
