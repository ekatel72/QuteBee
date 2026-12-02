// SPDX-License-Identifier: GPL-2.0-or-later
//
// PC-9801 Video subsystem (P4: Text screen renderer + GDC + CRTC + CG-ROM).
// Rendering behavior referenced from NP2 (`vram/maketext.c`).

use super::{
    pc98_cgrom::Pc98CgRom,
    pc98_crtc::Pc98Crtc,
    pc98_gdc::{GdcWriteEffect, Pc98Gdc, GDC_CSRFORM, PC98_TEXT_COLORS},
};
use crate::types::{PC98_FB_HEIGHT, PC98_FB_WIDTH};

const TEXT_COLS_MAX: usize = 80;
const BG_COLOR: u32 = 0xFF00_0000;

const TXTATR_ST: u8 = 0x01;
const TXTATR_BL: u8 = 0x02;
const TXTATR_RV: u8 = 0x04;
const TXTATR_UL: u8 = 0x08;
const TXTATR_VL: u8 = 0x10;
const TXTATR_BG: u8 = 0x10;

pub struct Pc98Video {
    pub gdc: Pc98Gdc,
    pub crtc: Pc98Crtc,
    pub cgrom: Pc98CgRom,
    fb: Vec<u32>,
}

impl Default for Pc98Video {
    fn default() -> Self {
        Self::new()
    }
}

impl Pc98Video {
    pub fn new() -> Self {
        Self {
            gdc: Pc98Gdc::new(),
            crtc: Pc98Crtc::new(),
            cgrom: Pc98CgRom::new(),
            fb: vec![BG_COLOR; (PC98_FB_WIDTH * PC98_FB_HEIGHT) as usize],
        }
    }

    pub fn reset(&mut self, dipsw: &[u8; 3]) {
        let is_15khz = (dipsw[0] & 0x01) != 0;
        self.gdc.reset(is_15khz);
        self.crtc.reset(is_15khz);
        self.cgrom.reset_regs();
        self.cgrom.set_ank16_mode(self.gdc.is_ank16_mode());
        self.fb.fill(BG_COLOR);
    }

    pub fn load_font(&mut self, font_data: &[u8]) {
        self.cgrom.load_v98_font(font_data);
    }

    pub fn tick_vsync(&mut self) -> bool {
        self.gdc.tick_vsync()
    }

    pub fn read_gdc_port(&mut self, portnum: u16, cpu_cycles: u64, cpu_freq: u64) -> u8 {
        self.gdc.read_port(portnum, cpu_cycles, cpu_freq)
    }

    pub fn write_gdc_port(&mut self, portnum: u16, value: u8) -> GdcWriteEffect {
        let eff = self.gdc.write_port(portnum, value);
        if let Some(ank16) = eff.ank16_mode {
            self.cgrom.set_ank16_mode(ank16);
        }
        eff
    }

    pub fn write_crtc_port(&mut self, portnum: u16, value: u8) {
        self.crtc.write_port(portnum, value);
    }

    pub fn read_cgrom_port(&self, portnum: u16) -> u8 {
        self.cgrom.read_port(portnum)
    }

    pub fn write_cgrom_port(&mut self, portnum: u16, value: u8) {
        self.cgrom.write_port(portnum, value);
    }

    pub fn read_cg_window(&self, addr32: u32) -> u8 {
        self.cgrom.read_window(addr32)
    }

    pub fn write_cg_window(&mut self, addr32: u32, value: u8) {
        self.cgrom.write_window(addr32, value);
    }

    pub fn texture_data(&self) -> (&[u32], usize, u32, u32) {
        (
            &self.fb,
            (PC98_FB_WIDTH * 4) as usize,
            PC98_FB_WIDTH,
            PC98_FB_HEIGHT,
        )
    }

    pub fn render(&mut self, tvram: &[u8]) {
        self.fb.fill(BG_COLOR);
        if !self.gdc.is_display_enabled() || tvram.len() < 0x4000 {
            return;
        }
        self.gdc.master.process_fifo();

        let width = PC98_FB_WIDTH as usize;
        let double_scan = self.gdc.is_200line_mode();
        let active_height: usize = if double_scan { 200 } else { 400 };
        let is_40col = self.gdc.is_40col_mode();
        let cols: usize = if is_40col { 40 } else { 80 };
        let col_step: usize = if is_40col { 2 } else { 1 };
        let ank16 = self.gdc.is_ank16_mode();
        let semi_graph = self.gdc.is_semi_graph_mode();
        let bitac = self.gdc.bitac_mask();
        let double_v_ank8 = !ank16 && (self.gdc.crt15khz & 0x01) == 0;

        let csr0 = self.gdc.master.para[GDC_CSRFORM];
        let csr1 = self.gdc.master.para[GDC_CSRFORM + 1];
        let csr2 = self.gdc.master.para[GDC_CSRFORM + 2];
        let text_lr = (csr0 & 0x1F) as i32;
        let cursor_top = (csr1 & 0x1F) as i32;
        let cursor_bottom = (csr2 >> 3) as i32;
        let blink_phase = self.gdc.vsync_count >> 4;
        let cursor_visible = if (csr0 & 0x80) == 0 {
            false
        } else if (csr1 & 0x20) != 0 {
            true
        } else {
            (blink_phase & 1) != 0
        };
        let blink_visible = (blink_phase & 3) != 0;

        let text_pl = self.crtc.pl as i32;
        let text_bl = (self.crtc.bl as i32) + 1;
        let text_cl = (self.crtc.cl as i32).min(16);
        let text_ssl = self.crtc.ssl as i32;
        let mut text_sur = self.crtc.sur as i32;
        let mut text_sdr: i32 = -1;

        let (topline, lines) = if text_pl >= 16 {
            (text_pl - 32, text_bl)
        } else {
            let mut l = text_bl - text_pl;
            if l <= 0 {
                l += 32;
            }
            (text_pl, l)
        };
        let mut nowline = topline;

        let mut wait2: i32 = 0;
        if text_sur == 0 {
            wait2 = text_ssl;
            text_sdr = (self.crtc.sdr as i32) + 1;
        } else {
            text_sur = 32 - text_sur;
        }

        let pitch = self.gdc.master.pitch();
        let csrw = self.gdc.master.csrw() as usize;
        let mut scrp: usize = 0;
        let (mut esi, first_scroll) = self.gdc.master.scroll_partition(0);
        let mut scroll_rem = if first_scroll == 0 {
            1024
        } else {
            first_scroll
        };

        let mut wait1: i32 = 0;
        let mut lr_cnt: i32 = 0;
        let mut reload_line = false;
        let mut line_cnt: i32 = 0;

        let mut bitmap = [0usize; TEXT_COLS_MAX];
        let mut cell_attr = [0u8; TEXT_COLS_MAX];
        let mut cell_color = [0u32; TEXT_COLS_MAX];
        let mut cell_vdouble = [false; TEXT_COLS_MAX];
        let mut cell_kanji_left = [false; TEXT_COLS_MAX];
        let mut cell_blank = [false; TEXT_COLS_MAX];
        let mut cur_col: Option<usize> = None;

        let fontrom = self.cgrom.fontrom();
        let mut y: usize = 0;

        while y < active_height {
            if wait1 == 0 {
                if lr_cnt == 0 {
                    lr_cnt = text_lr;
                    reload_line = true;
                } else {
                    lr_cnt -= 1;
                }
            } else {
                wait1 -= 1;
            }

            if reload_line {
                reload_line = false;
                cur_col = None;

                let mut edi = esi;
                let mut gaiji_half: usize = 0;
                let mut kanji_2nd = false;
                let mut last_bitmap: usize = 0;

                for x in 0..cols {
                    if edi == csrw && cursor_visible {
                        cur_col = Some(x);
                    }
                    let ch_lo = tvram[edi * 2];
                    let ch_hi = tvram[edi * 2 + 1];
                    let attr = tvram[0x2000 + edi * 2];

                    cell_attr[x] = attr;
                    cell_color[x] = PC98_TEXT_COLORS[((attr >> 5) & 0x07) as usize];
                    cell_vdouble[x] = false;
                    cell_kanji_left[x] = false;
                    cell_blank[x] = false;

                    if kanji_2nd {
                        kanji_2nd = false;
                        bitmap[x] = last_bitmap + 0x800;
                        if x > 0 {
                            cell_kanji_left[x - 1] = true;
                            cell_vdouble[x] = cell_vdouble[x - 1];
                        }
                    } else if (ch_hi & bitac) == 0 {
                        gaiji_half = 0;
                        if ank16 {
                            let mut off = 0x80000 + ((ch_lo as usize) << 4);
                            if (attr & TXTATR_BG) != 0 && semi_graph {
                                off += 0x1000;
                            }
                            bitmap[x] = off;
                        } else {
                            let mut off = 0x82000 + ((ch_lo as usize) << 4);
                            cell_vdouble[x] = double_v_ank8;
                            if (attr & TXTATR_BG) != 0 && semi_graph {
                                off += 8;
                            }
                            bitmap[x] = off;
                        }
                    } else {
                        let kc = (ch_lo as usize) | ((ch_hi as usize) << 8);
                        let mut off = (kc & 0x7F7F) << 4;
                        let ku = kc & 0x7F;
                        if ku == 0x56 || ku == 0x57 {
                            if gaiji_half != 0 && off == (last_bitmap & !0x0F) && x > 0 {
                                cell_kanji_left[x - 1] = true;
                            }
                            off += gaiji_half;
                            gaiji_half ^= 0x800;
                        } else {
                            gaiji_half = 0;
                            if !(0x09..0x0C).contains(&ku) {
                                kanji_2nd = true;
                            }
                        }
                        if (attr & TXTATR_BG) != 0 && semi_graph {
                            cell_vdouble[x] = true;
                            off += 8;
                        } else if !ank16 {
                            cell_vdouble[x] = double_v_ank8;
                        }
                        bitmap[x] = off;
                    }

                    last_bitmap = bitmap[x];
                    if (attr & TXTATR_ST) == 0 || ((attr & TXTATR_BL) != 0 && !blink_visible) {
                        cell_blank[x] = true;
                    }
                    edi = (edi + col_step) & 0x0FFF;
                }

                esi = (esi + pitch) & 0x0FFF;
            }

            if text_sdr == 0 && nowline >= topline + text_ssl {
                nowline = topline;
                text_sdr -= 1;
                wait1 = text_ssl;
            }

            if wait2 == 0 {
                let row_offset = if double_scan {
                    (y * 2) * width
                } else {
                    y * width
                };
                let in_font_raster = nowline >= 0 && nowline < text_cl;
                let is_underline_raster = (nowline + 1) == lines;
                let cursor_on_raster = nowline >= cursor_top && nowline <= cursor_bottom;

                for x in 0..cols {
                    let attr = cell_attr[x];
                    let fg = cell_color[x];
                    let mut reverse = (attr & TXTATR_RV) != 0;

                    if cursor_on_raster {
                        if let Some(cc) = cur_col {
                            if x == cc || (x == cc + 1 && cell_kanji_left[cc]) {
                                reverse = !reverse;
                            }
                        }
                    }

                    let mut bits = if in_font_raster && !cell_blank[x] {
                        let fnt_line = if cell_vdouble[x] {
                            (nowline >> 1) & 0x0F
                        } else {
                            nowline & 0x0F
                        } as usize;
                        fontrom.get(bitmap[x] + fnt_line).copied().unwrap_or(0)
                    } else {
                        0
                    };

                    if is_underline_raster && (attr & TXTATR_UL) != 0 {
                        bits = 0xFF;
                    }
                    if !semi_graph && (attr & TXTATR_VL) != 0 {
                        bits |= 0x08;
                    }

                    if is_40col {
                        let px_base = row_offset + x * 16;
                        for bit_idx in 0..8usize {
                            let set = ((bits << bit_idx) & 0x80) != 0;
                            let pixel = if set ^ reverse { fg } else { BG_COLOR };
                            self.fb[px_base + bit_idx * 2] = pixel;
                            self.fb[px_base + bit_idx * 2 + 1] = pixel;
                        }
                    } else {
                        let px_base = row_offset + x * 8;
                        for bit_idx in 0..8usize {
                            let set = ((bits << bit_idx) & 0x80) != 0;
                            self.fb[px_base + bit_idx] = if set ^ reverse { fg } else { BG_COLOR };
                        }
                    }
                }

                if double_scan {
                    let src_start = (y * 2) * width;
                    let dst_start = (y * 2 + 1) * width;
                    self.fb.copy_within(src_start..src_start + width, dst_start);
                }

                y += 1;
                scroll_rem = scroll_rem.saturating_sub(1);
                if scroll_rem == 0 {
                    scrp = (scrp + 1) & 3;
                    let (next_esi, next_scroll) = self.gdc.master.scroll_partition(scrp);
                    esi = next_esi;
                    scroll_rem = if next_scroll == 0 { 1024 } else { next_scroll };
                    reload_line = true;
                }
            } else {
                wait2 -= 1;
            }

            nowline += 1;
            if text_sdr != 0 && nowline >= lines {
                nowline = topline;
                text_sdr -= 1;
                line_cnt += 1;
                if line_cnt == text_sur {
                    wait2 = text_ssl;
                    text_sdr = (self.crtc.sdr as i32) + 1;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::PC98_FONT_ROM_SIZE;

    fn make_test_font() -> Vec<u8> {
        let mut raw = vec![0u8; PC98_FONT_ROM_SIZE];
        raw[0x0800 + 0x41 * 16..0x0800 + 0x42 * 16].fill(0xFF);
        let kanji_off = 0x1800 + (0x60 * 32 * (0x10 - 1)) + (0x21 - 0x20) * 32;
        raw[kanji_off..kanji_off + 16].fill(0xAA);
        raw[kanji_off + 16..kanji_off + 32].fill(0x55);
        raw
    }

    #[test]
    fn renders_ank_and_kanji_two_cell_and_200line_doubling() {
        let mut video = Pc98Video::new();
        video.reset(&[0x3E, 0xE3, 0x7B]);
        video.load_font(&make_test_font());
        video.write_gdc_port(0x62, 0x0D);

        let mut tvram = vec![0u8; 0x4000];
        tvram[0] = 0x41;
        tvram[1] = 0x00;
        tvram[0x2000] = 0xE1;
        tvram[2] = 0x10;
        tvram[3] = 0x21;
        tvram[0x2002] = 0x81;
        tvram[4] = 0x90;
        tvram[5] = 0x21;
        tvram[0x2004] = 0x81;

        video.render(&tvram);
        let (fb, _stride, w, h) = video.texture_data();
        assert_eq!((w, h), (640, 400));
        assert_eq!(fb[0], 0xFFFF_FFFF);
        assert_eq!(fb[7], 0xFFFF_FFFF);
        assert_eq!(fb[8], 0xFF00_FF00);
        assert_eq!(fb[9], BG_COLOR);
        assert_eq!(fb[16], BG_COLOR);
        assert_eq!(fb[17], 0xFF00_FF00);

        video.write_gdc_port(0x6E, 0x01);
        video.render(&tvram);
        let (fb2, _, _, _) = video.texture_data();
        assert_eq!(fb2[0], 0xFFFF_FFFF);
        assert_eq!(fb2[640], 0xFFFF_FFFF);
    }
}
