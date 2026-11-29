// SPDX-License-Identifier: GPL-2.0-or-later
//
// VGA device wrapper integrating Bochs VGA core with QuteBee (derived from XTulator).
// Original works: Copyright (C) 2020 Mike Chambers (XTulator, GPL-2.0-or-later);
// Copyright (C) 2001-2026 The Bochs Project (LGPL-2.0-or-later).

use crate::machine::modules::video::vga_core::{
    TileUpdate, VgaCore, CHARMAP_SIZE, X_TILESIZE, Y_TILESIZE,
};
use crate::types::{Timer, TimerCalleeId, TimerRequest, MAX_FB_HEIGHT, MAX_FB_WIDTH};

use crate::{
    machine::{
        ports::{PortsCalleeId, PortsPair},
        timing::Timing,
    },
    types::FPS,
};
use core::mem::size_of;

#[cfg(debug_assertions)]
#[allow(unused)]
use crate::types::LOGGING_ENABLED;
#[cfg(debug_assertions)]
#[allow(unused)]
use std::sync::atomic::Ordering;

const BUFFER_SIZE_X: usize = MAX_FB_WIDTH as usize;
const BUFFER_SIZE_Y: usize = MAX_FB_HEIGHT as usize;
const NUM_PORTS: usize = 39;
#[derive(Debug)]
pub struct VgaTimingRequest {
    pub interval_update_values: [(u32, u64); 2usize],
    pub timer_requests: [TimerRequest; 2usize],
}

pub struct Vga {
    core: VgaCore,
    frame_buffer: Vec<u32>,
    should_render: bool,
    should_blit: bool,
    cursor_blink_state: u8,
    timing_freq_hz: u64,
    hblank_timer: u32,
    hblank_end_timer: u32,
    curr_scan_line: u16,
    disp_interval: u64,
    hblank_interval: u64,
    vblank_start: u64,
    vblank_end: u64,
    rendered_width: u32,
    rendered_height: u32,
}

impl Default for Vga {
    fn default() -> Self {
        Self::new()
    }
}

impl Vga {
    pub fn new() -> Vga {
        let frame_buffer = vec![0u32; BUFFER_SIZE_Y * BUFFER_SIZE_X];
        Vga {
            core: VgaCore::new(),
            frame_buffer,
            should_render: false,
            should_blit: false,
            cursor_blink_state: 0,
            timing_freq_hz: 0,
            hblank_timer: 0,
            hblank_end_timer: 0,
            curr_scan_line: 0,
            disp_interval: 0,
            hblank_interval: 0,
            vblank_start: 0,
            vblank_end: 0,
            rendered_width: 0,
            rendered_height: 0,
        }
    }

    pub fn port_ranges() -> (PortsPair, PortsPair) {
        let start: u16 = 0x3B4;
        let range = start..(start + NUM_PORTS as u16);
        let read8_pair: PortsPair = (range.clone(), PortsCalleeId::VgaReadPort);
        let write8_pair: PortsPair = (range, PortsCalleeId::VgaWritePort);
        (read8_pair, write8_pair)
    }

    pub fn init(&mut self, timing: &mut Timing) {
        self.core.init();
        self.timing_freq_hz = timing.freq();
        self.frame_buffer.fill(0xFF000000u32); // ARGB black
        self.rendered_width = 640;
        self.rendered_height = 400;
        self.core.request_redraw(0, 0, 640, 400);

        let timer = Timer {
            interval: 4,
            previous: 0,
            callee_id: TimerCalleeId::VgaBlink,
            enabled: true,
            hz: 0,
        };
        timing.add_timer(timer);
        let timer = Timer {
            interval: FPS,
            previous: 0,
            callee_id: TimerCalleeId::VgaDraw,
            enabled: true,
            hz: 0,
        };
        timing.add_timer(timer);
        let timer = Timer {
            interval: 10000,
            previous: 0,
            callee_id: TimerCalleeId::VgaHBlank,
            enabled: true,
            hz: 0,
        };
        let hblank_timer = timing.add_timer(timer);
        let timer = Timer {
            interval: 100,
            previous: 0,
            callee_id: TimerCalleeId::VgaHBlankEnd,
            enabled: true,
            hz: 0,
        };
        let hblank_end_timer = timing.add_timer(timer);
        {
            self.hblank_timer = hblank_timer;
            self.hblank_end_timer = hblank_end_timer;
            self.curr_scan_line = 0;
        }
    }

    pub fn render(&mut self) {
        if !self.should_render {
            return;
        }
        self.should_render = false;
        if !self.core.is_display_active() {
            self.core.update();
            self.frame_buffer.fill(0xFF000000u32); // Blank output to ARGB black
            self.should_blit = true;
            return;
        }

        let mut palette_dirty = self.core.take_palette_dirty();
        if palette_dirty && self.core.is_graphics_mode() {
            let (pw, ph) = self.core.screen_dimensions();
            if pw > 0 && ph > 0 {
                self.core.request_redraw(0, 0, pw, ph);
                palette_dirty = false;
            }
        }

        self.core.update();
        let (w, h) = self.core.screen_dimensions();
        if w == 0 || h == 0 {
            log::warn!("vga render: zero screen dimensions after update");
            return;
        }

        if self.core.is_graphics_mode() {
            if palette_dirty {
                // Fallback when screen_dimensions() was (0, 0) before update()
                let _ = self.core.take_tile_updates();
                self.core.request_redraw(0, 0, w, h);
                self.core.update();
            }
            let tiles = self.core.take_tile_updates();
            self.blit_tiles(&tiles);
        } else {
            if palette_dirty
                || self.core.take_text_update_needed()
                || self.cursor_blink_state != self.core.cursor_visible() as u8
            {
                self.render_text_mode();
                self.cursor_blink_state = self.core.cursor_visible() as u8;
            }
        }
        self.rendered_width = w as u32;
        self.rendered_height = h as u32;
        self.should_blit = true;
    }

    pub fn texture_data(&mut self) -> Option<(&[u32], usize, u32, u32)> {
        let do_blit = self.should_blit;
        if do_blit {
            self.should_blit = false;
            let pixels = &self.frame_buffer;
            let w = self.rendered_width.min(MAX_FB_WIDTH);
            let h = self.rendered_height.min(MAX_FB_HEIGHT);
            if w == 0 || h == 0 {
                return None;
            }
            return Some((pixels, (BUFFER_SIZE_X * size_of::<u32>()) as usize, w, h));
        }
        None
    }

    pub fn write_port(&mut self, portnum: u16, value: u8) -> Option<VgaTimingRequest> {
        self.core.write(portnum as u32, value);
        if self.core.take_timing_dirty() {
            return self.update_scanline_timing();
        }
        None
    }

    pub fn read_port(&mut self, portnum: u16, cpu_cycles: u64) -> u8 {
        let cpu_usec = self.cycles_to_usec(cpu_cycles);
        self.core.set_cpu_time_usec(cpu_usec);
        self.core.read(portnum as u32)
    }

    pub fn write_memory(&mut self, addr: u32, value: u8) {
        self.core.mem_write(addr, value);
    }

    pub fn read_memory(&mut self, addr: u32) -> u8 {
        self.core.mem_read(addr)
    }

    pub fn blink_callback(&mut self) {
        self.core.blink_cursor();
    }

    pub fn hblank_callback(&mut self, cpu_cycles: u64) -> Option<TimerRequest> {
        let curr_scan_line_next = self.curr_scan_line.wrapping_add(1);
        self.curr_scan_line = curr_scan_line_next;
        let curr_scan_line = self.curr_scan_line as u64;
        let vblank_end = self.vblank_end;

        let now_usec = curr_scan_line
            .saturating_mul(self.disp_interval)
            .saturating_mul(1_000_000)
            .checked_div(self.timing_freq_hz)
            .unwrap_or(0);
        if vblank_end == 0 || curr_scan_line >= vblank_end {
            self.curr_scan_line = 0;
            self.core.update_start_addr();
        }
        self.core
            .tick(now_usec, Some(self.cycles_to_usec(cpu_cycles)));

        let hblank_end_timer = self.hblank_end_timer;
        Some(TimerRequest {
            enabled: true,
            id: hblank_end_timer,
        })
    }

    pub fn hblank_end_callback(&mut self, cpu_cycles: u64) -> Option<TimerRequest> {
        let now_usec = (self.curr_scan_line as u64)
            .saturating_mul(self.disp_interval)
            .saturating_add(self.hblank_interval)
            .saturating_mul(1_000_000)
            .checked_div(self.timing_freq_hz)
            .unwrap_or(0);
        self.core
            .tick(now_usec, Some(self.cycles_to_usec(cpu_cycles)));
        let hblank_end_timer = self.hblank_end_timer;
        Some(TimerRequest {
            enabled: false,
            id: hblank_end_timer,
        })
    }

    pub fn draw_callback(&mut self) {
        self.should_render = true;
        self.should_blit = true;
    }

    fn update_scanline_timing(&mut self) -> Option<VgaTimingRequest> {
        let htotal_usec = self.core.htotal_usec() as u64;
        let vblank_start_line = self.core.vblank_start_scanline() as u64;
        let vblank_end_line = self.core.vblank_end_scanline() as u64;
        let usec_to_cycles = |usec: u64| -> u64 {
            if self.timing_freq_hz == 0 {
                0
            } else {
                usec.saturating_mul(self.timing_freq_hz) / 1_000_000
            }
        };
        let new_disp = usec_to_cycles(htotal_usec).max(1);
        let new_hblank = usec_to_cycles(self.core.hblank_interval_usec() as u64).max(1);

        if new_disp == self.disp_interval
            && new_hblank == self.hblank_interval
            && vblank_start_line == self.vblank_start
            && vblank_end_line == self.vblank_end
        {
            return None;
        }

        self.vblank_start = vblank_start_line;
        self.vblank_end = vblank_end_line;
        self.disp_interval = new_disp;
        self.hblank_interval = new_hblank;

        Some(VgaTimingRequest {
            interval_update_values: [
                (self.hblank_timer, self.disp_interval),
                (self.hblank_end_timer, self.hblank_interval),
            ],
            timer_requests: [
                TimerRequest {
                    enabled: true,
                    id: self.hblank_timer,
                },
                TimerRequest {
                    enabled: false,
                    id: self.hblank_end_timer,
                },
            ],
        })
    }

    fn blit_tiles(&mut self, tiles: &[TileUpdate]) {
        for tile in tiles {
            let tw = tile.width as usize;
            let th = tile.height as usize;
            let tw = tw.min(X_TILESIZE as usize);
            let th = th.min(Y_TILESIZE as usize);
            let screen_w = BUFFER_SIZE_X;
            let screen_h = BUFFER_SIZE_Y;

            for r in 0..th {
                let y = (tile.y as usize).wrapping_add(r);
                if y >= screen_h {
                    continue;
                }
                for c in 0..tw {
                    let x = (tile.x as usize).wrapping_add(c);
                    if x >= screen_w {
                        continue;
                    }
                    let idx_in_tile = r * tw + c;
                    if idx_in_tile >= tile.data.len() {
                        continue;
                    }
                    let color_idx = tile.data[idx_in_tile];
                    let (r8, g8, b8) = self.core.resolve_color(color_idx);
                    let rgba = self.argb_from_rgb((r8, g8, b8));
                    let idx = y * BUFFER_SIZE_X + x;
                    self.frame_buffer[idx] = rgba;
                }
            }
        }
    }

    fn render_text_mode(&mut self) {
        let (fw, fh) = self.core.font_dimensions();
        if fw == 0 || fh == 0 {
            return;
        }
        let (cols, stride, rows) = self.core.text_mode_layout();
        let split_row = (self.core.line_compare() as usize + 1) / (fh as usize);
        let text_buf = self.core.text_buffer();
        let start_addr = self.core.start_addr() as usize;
        let charmap = self.core.charmap();
        let cursor_addr = self.core.text_cursor_address();
        let cursor_visible = self.core.cursor_visible();
        let (cursor_start, cursor_end) = self.core.cursor_shape();
        let cursor_enable = (cursor_start & 0x20) == 0;
        let cursor_begin = (cursor_start & 0x1F) as usize;
        let cursor_end = (cursor_end & 0x1F) as usize;
        let blink_enabled = self.core.blink_enabled();

        let cursor_char_offset = if cursor_addr != 0x7fff {
            (cursor_addr / 2) as usize
        } else {
            usize::MAX
        };
        let mem_cells_mask = if !text_buf.is_empty() {
            (text_buf.len() / 2).saturating_sub(1)
        } else {
            0x3FFF
        };

        for row in 0..rows {
            let row_base = if row >= split_row { 0 } else { start_addr };
            let eff_row = if row >= split_row {
                row - split_row
            } else {
                row
            };
            for col in 0..cols {
                let cell_index = (row_base + eff_row * stride + col) & mem_cells_mask;
                let offset = cell_index * 2;
                if offset + 1 >= text_buf.len() {
                    continue;
                }
                let cc = text_buf[offset];
                let attr = text_buf[offset + 1];
                let bg_attr = if blink_enabled {
                    (attr >> 4) & 0x07
                } else {
                    (attr >> 4) & 0x0F
                };
                let fg_idx = self.core.resolve_ega_color(attr & 0x0F);
                let bg_idx = self.core.resolve_ega_color(bg_attr);
                let fg = self.argb_from_rgb(self.core.resolve_color(fg_idx));
                let bg = self.argb_from_rgb(self.core.resolve_color(bg_idx));
                let blink = (attr & 0x80) != 0 && blink_enabled;

                let bank_offset = if (attr & 0x08) != 0 { CHARMAP_SIZE } else { 0 };
                let char_offset = bank_offset + (cc as usize) * 32;
                let is_cursor_char =
                    cursor_enable && cursor_visible && cell_index == cursor_char_offset;
                let line_graphics = self.core.line_graphics_enabled();
                let doubled = fw >= 16;

                for fy in 0..fh as usize {
                    let font_byte = if char_offset + fy < charmap.len() {
                        charmap[char_offset + fy]
                    } else {
                        0
                    };
                    let is_cursor_line = is_cursor_char && fy >= cursor_begin && fy <= cursor_end;

                    for fx in 0..fw as usize {
                        let glyph_x = if doubled { fx >> 1 } else { fx };
                        let bit = if glyph_x < 8 {
                            (font_byte >> (7 - glyph_x)) & 1
                        } else if line_graphics && (0xC0..=0xDF).contains(&cc) {
                            font_byte & 1
                        } else {
                            0
                        };
                        let mut pixel = if bit != 0 { fg } else { bg };
                        if blink && !cursor_visible {
                            pixel = bg;
                        }
                        if is_cursor_line {
                            pixel = fg;
                        }

                        let x = col * (fw as usize) + fx;
                        let y = row * (fh as usize) + fy;
                        if x < BUFFER_SIZE_X && y < BUFFER_SIZE_Y {
                            self.frame_buffer[y * BUFFER_SIZE_X + x] = pixel;
                        }
                    }
                }
            }
        }
    }

    fn cycles_to_usec(&self, cycles: u64) -> u64 {
        if self.timing_freq_hz == 0 {
            return 0;
        }
        let f = self.timing_freq_hz;
        (cycles / f)
            .saturating_mul(1_000_000)
            .saturating_add((cycles % f).saturating_mul(1_000_000) / f)
    }

    #[inline]
    fn argb_from_rgb(&self, rgb: (u8, u8, u8)) -> u32 {
        let (r, g, b) = rgb;
        (0xFFu32 << 24) | ((r as u32) << 16) | ((g as u32) << 8) | b as u32
    }
}
