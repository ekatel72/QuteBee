// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/rtc.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use std::time::{SystemTime, UNIX_EPOCH};

use crate::machine::{PortsCalleeId, PortsPair};
use chrono::{Datelike, Local, Timelike};

const NUM_PORTS: usize = 0x18;

pub fn rtc_read(portnum: u16) -> u8 {
    let td = Local::now();
    let addr = portnum & 0x1F;
    let ret = match addr {
        1 => 0,
        2 => td.second(),
        3 => td.minute(),
        4 => td.hour(),
        5 => td.weekday().num_days_from_sunday(),
        6 => td.day(),
        7 => td.month(),
        9 => td.year().rem_euclid(100) as u32,
        _ => return 0xFF,
    };

    let rh: u8 = ((ret / 10) % 10) as u8;
    let rl: u8 = (ret % 10) as u8;
    (rh << 4) | rl
}

pub fn rtc_init() -> PortsPair {
    let start: u16 = 0x240;
    let range = start..(start + NUM_PORTS as u16);
    (range, PortsCalleeId::RtcRead)
}

pub fn now_us_from_epoch() -> u64 {
    let now = SystemTime::now();
    let dur = now
        .duration_since(UNIX_EPOCH)
        .expect("SystemTime before UNIX EPOCH!");

    dur.as_secs() * 1000000 + dur.subsec_micros() as u64
}
