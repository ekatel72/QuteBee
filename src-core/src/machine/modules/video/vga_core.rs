// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from Bochs (`iodev/display/vgacore.cc`).
// Original work: Copyright (C) 2001-2026 The Bochs Project (LGPL-2.0-or-later).
// Integrated into QuteBee under the GNU General Public License v2.0 or later.

use std::ops::{Deref, DerefMut};

#[cfg(debug_assertions)]
#[allow(unused)]
use crate::types::LOGGING_ENABLED;
#[cfg(debug_assertions)]
#[allow(unused)]
use std::sync::atomic::Ordering;

pub const X_TILESIZE: u16 = 16;
pub const Y_TILESIZE: u16 = 24;
pub const CHARMAP_SIZE: usize = 0x2000;

const VRAM_SIZE: u32 = 0x40000;
const TILE_BYTES: usize = X_TILESIZE as usize * Y_TILESIZE as usize;

const CHARMAP_OFFSET: [u16; 8] = [
    0x0000, 0x4000, 0x8000, 0xc000, 0x2000, 0x6000, 0xa000, 0xe000,
];

const TEXT_SNAP_SIZE: [u32; 4] = [0x20000, 0x10000, 0x8000, 0x8000];

const CC_DATA: [[u8; 4]; 16] = [
    [0x00, 0x00, 0x00, 0x00],
    [0xff, 0x00, 0x00, 0x00],
    [0x00, 0xff, 0x00, 0x00],
    [0xff, 0xff, 0x00, 0x00],
    [0x00, 0x00, 0xff, 0x00],
    [0xff, 0x00, 0xff, 0x00],
    [0x00, 0xff, 0xff, 0x00],
    [0xff, 0xff, 0xff, 0x00],
    [0x00, 0x00, 0x00, 0xff],
    [0xff, 0x00, 0x00, 0xff],
    [0x00, 0xff, 0x00, 0xff],
    [0xff, 0xff, 0x00, 0xff],
    [0x00, 0x00, 0xff, 0xff],
    [0xff, 0x00, 0xff, 0xff],
    [0x00, 0xff, 0xff, 0xff],
    [0xff, 0xff, 0xff, 0xff],
];

#[derive(Default)]
struct CrtcParams {
    htotal: u16,
    vtotal: u16,
    vbstart: u16,
    vrstart: u16,
}

#[derive(Default)]
struct MiscOutput {
    color_emulation: bool, // 1=color emulation, base address = 3Dx
    // 0=mono emulation,  base address = 3Bx
    enable_ram: bool,       // enable CPU access to video memory if set
    clock_select: u8,       // 0=25Mhz 1=28Mhz
    select_high_bank: bool, // when in odd/even modes, select
    // high 64k bank if set
    horiz_sync_pol: bool, // bit6: negative if set
    vert_sync_pol: bool,  // bit7: negative if set
                          //   bit7,bit6 represent number of lines on display:
                          //   0 = reserved
                          //   1 = 400 lines
                          //   2 = 350 lines
                          //   3 - 480 lines
}

#[derive(Default)]
struct Crtc {
    address: u8,
    reg: [u8; 0x19],
    write_protect: bool,
    start_addr: u16,
    max_reg: u8, // for logging only (VGA 0x18 / modified by extension)
}

#[derive(Default)]
struct ModeCtrl {
    graphics_alpha: bool,
    display_type: bool,
    enable_line_graphics: bool,
    blink_intensity: bool,
    pixel_panning_compat: bool,
    pixel_clock_select: bool,
    internal_palette_size: bool,
}

#[derive(Default)]
struct AttributeCtrl {
    flip_flop: bool, /* 0 = address, 1 = data-write */
    address: u8,     /* register number */
    video_enabled: bool,
    palette_reg: [u8; 16],
    overscan_color: u8,
    color_plane_enable: u8,
    horiz_pel_panning: u8,
    color_select: u8,
    mode_ctrl: ModeCtrl,
}

#[derive(Default)]
struct PelData {
    red: u8,
    green: u8,
    blue: u8,
}

struct Pel {
    write_data_register: u8,
    write_data_cycle: u8, /* 0, 1, 2 */
    read_data_register: u8,
    read_data_cycle: u8, /* 0, 1, 2 */
    dac_state: u8,
    data: [PelData; 256],
    mask: u8,
}

impl Default for Pel {
    fn default() -> Self {
        Self {
            write_data_register: 0,
            write_data_cycle: 0,
            read_data_register: 0,
            read_data_cycle: 0,
            dac_state: 0,
            data: std::array::from_fn(|_| PelData::default()),
            mask: 0,
        }
    }
}

#[derive(Default)]
struct GraphicsCtrl {
    index: u8,
    set_reset: u8,
    enable_set_reset: u8,
    color_compare: u8,
    data_rotate: u8,
    raster_op: u8,
    read_map_select: u8,
    write_mode: u8,
    read_mode: u32,
    odd_even: bool,
    chain_odd_even: bool,
    shift_reg: u8,
    graphics_alpha: bool,
    memory_mapping: u8, /* 0 = use A0000-BFFFF
                         * 1 = use A0000-AFFFF EGA/VGA graphics modes
                         * 2 = use B0000-B7FFF Monochrome modes
                         * 3 = use B8000-BFFFF CGA modes
                         */
    color_dont_care: u8,
    bitmask: u8,
    latch: [u8; 4],
}

#[derive(Default)]
struct Sequencer {
    index: u8,
    map_mask: u8,
    reset1: bool,
    reset2: bool,
    reg1: u8,
    char_map_select: u8,
    extended_mem: bool,
    odd_even_dis: bool,
    chain_four: bool,
}

struct Tile(pub [u8; TILE_BYTES]);
impl Default for Tile {
    fn default() -> Self {
        Self([0u8; TILE_BYTES])
    }
}
impl Deref for Tile {
    type Target = [u8];
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl DerefMut for Tile {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

#[derive(Clone)]
pub struct TileUpdate {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
    pub data: [u8; TILE_BYTES],
}

pub struct CharMap(pub [u8; CHARMAP_SIZE * 2]);
impl Default for CharMap {
    fn default() -> Self {
        Self([0u8; CHARMAP_SIZE * 2])
    }
}
impl Deref for CharMap {
    type Target = [u8];
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl DerefMut for CharMap {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

#[derive(Default)]
struct StateInfo {
    misc_output: MiscOutput,
    feature_control: u8,
    crtc: Crtc,
    attribute_ctrl: AttributeCtrl,
    pel: Pel,
    graphics_ctrl: GraphicsCtrl,
    sequencer: Sequencer,
    vga_enabled: bool,
    vga_mem_updated: u8,
    line_offset: u16,
    line_compare: u16,
    vertical_display_end: u16,
    blink_counter: u32,
    vga_tile_updated: Vec<bool>,
    memory: Vec<u8>,
    memsize: u32,
    vgamem_mask: u32,
    text_buffer_update: bool,
    text_buffer: Vec<u8>, // active text memory in legacy format
    tile: Tile,
    charmap_address1: u16,
    charmap_address2: u16,
    charmap: CharMap,
    x_dotclockdiv2: bool,
    y_doublescan: bool,
    vclk: [u32; 4],
    htotal_usec: u32,
    hbstart_usec: u32,
    hbend_usec: u32,
    vtotal_usec: u32,
    vblank_usec: u32,
    vrstart_usec: u32,
    vrend_usec: u32,
    display_current_usec: u64,
    cpu_time_usec: u64,
    cpu_time_at_tick_usec: u64,
    cpu_time_valid: bool,
    dac_shift: u8,
    last_xres: u16,
    last_yres: u16,
    last_fw: u8,
    last_fh: u8,
    max_xres: u16,
    max_yres: u16,
    num_x_tiles: u16,
    num_y_tiles: u16,
}

#[derive(Default)]
pub struct VgaCore {
    s: StateInfo,
    #[cfg(debug_assertions)]
    update_realtime: bool,
    cs_visible: bool,
    cs_counter: u32,
    pending_tile_updates: Vec<TileUpdate>,
    text_update_needed: bool,
    palette_dirty: bool,
    timing_dirty: bool,
}

impl VgaCore {
    pub fn new() -> Self {
        Self {
            cs_counter: 1,
            pending_tile_updates: Vec::new(),
            text_update_needed: false,
            palette_dirty: false,
            timing_dirty: false,
            ..Default::default()
        }
    }

    pub fn init(&mut self) {
        self.init_standard_vga();
        self.init_system_timer();
        self.s.vgamem_mask = 0x3ffff;
        self.s.memory = vec![0u8; VRAM_SIZE as usize];
        self.s.memsize = VRAM_SIZE;
        let max_xres = self.s.max_xres;
        let max_yres = self.s.max_yres;
        let num_x_tiles = max_xres / X_TILESIZE + ((max_xres % X_TILESIZE) > 0) as u16;
        let num_y_tiles = max_yres / Y_TILESIZE + ((max_yres % Y_TILESIZE) > 0) as u16;
        self.s.num_x_tiles = num_x_tiles;
        self.s.num_y_tiles = num_y_tiles;
        self.s.vga_tile_updated =
            vec![false; self.s.num_x_tiles as usize * self.s.num_y_tiles as usize];

        self.s.last_xres = 640;
        self.s.last_yres = 400;
        self.s.last_fw = 8;
        self.s.last_fh = 16;
    }

    pub fn update(&mut self) {
        let mut cs_toggle = false;

        self.cs_counter = self.cs_counter.wrapping_sub(1);
        /* no screen update necessary */
        if self.s.vga_mem_updated == 0 && self.cs_counter > 0 {
            return;
        }
        if self.cs_counter == 0 {
            self.cs_counter = self.s.blink_counter;
            if !self.s.graphics_ctrl.graphics_alpha
                || self.s.attribute_ctrl.mode_ctrl.blink_intensity
            {
                cs_toggle = true;
                self.cs_visible = !self.cs_visible;
            } else {
                if self.s.vga_mem_updated == 0 {
                    return;
                }
                cs_toggle = false;
                self.cs_visible = false;
            }
        }

        if self.s.graphics_ctrl.graphics_alpha {
            // Graphics mode
            let start_addr: u32 = self.s.crtc.start_addr as u32 & self.s.vgamem_mask;
            let (i_width, i_height) = self.determine_screen_dimensions();
            let dims_changed = i_width != self.s.last_xres || i_height != self.s.last_yres;
            self.s.last_xres = i_width;
            self.s.last_yres = i_height;
            if dims_changed {
                self.redraw_area(0, 0, i_width, i_height);
            }
            if self.skip_update() {
                return;
            }

            match self.s.graphics_ctrl.shift_reg {
                0 => {
                    if (self.s.crtc.reg[0x17] & 1) == 0 {
                        let mut line_compare = self.s.line_compare;
                        if self.s.y_doublescan {
                            line_compare >>= 1;
                        }
                        let start_addr = start_addr & 0xdfff;
                        self.render_dirty_tiles(i_width, i_height, false, |this, xc, yc| {
                            for r in 0..Y_TILESIZE {
                                let mut y = yc + r;
                                if this.s.y_doublescan {
                                    y >>= 1;
                                }
                                let mut row_addr = start_addr.wrapping_add((y as u32 & 1) << 13);
                                row_addr =
                                    row_addr.wrapping_add((320u32 / 4).wrapping_mul(y as u32 / 2));
                                for c in 0..X_TILESIZE {
                                    this.s.tile[(r * X_TILESIZE + c) as usize] = this
                                        .get_vga_pixel(
                                            xc + c,
                                            y,
                                            row_addr,
                                            line_compare,
                                            this.cs_visible,
                                        );
                                }
                            }
                        });
                    } else {
                        let line_compare = self.s.line_compare;
                        let v_repeat = self.y_scan_repeat();
                        let line_offset = self.s.line_offset as u32;
                        self.render_dirty_tiles(i_width, i_height, cs_toggle, |this, xc, yc| {
                            for r in 0..Y_TILESIZE {
                                let phys_y = yc + r;
                                let row_addr = Self::split_screen_row_addr(
                                    phys_y,
                                    line_compare,
                                    v_repeat,
                                    start_addr,
                                    line_offset,
                                );
                                for c in 0..X_TILESIZE {
                                    this.s.tile[(r * X_TILESIZE + c) as usize] = this
                                        .get_vga_pixel(
                                            xc + c,
                                            phys_y,
                                            row_addr,
                                            line_compare,
                                            this.cs_visible,
                                        );
                                }
                            }
                        });
                    }
                }
                1 => {
                    let start_addr = start_addr.wrapping_shl(1);
                    self.render_dirty_tiles(i_width, i_height, false, |this, xc, yc| {
                        for r in 0..Y_TILESIZE {
                            let mut y = yc + r;
                            if this.s.y_doublescan {
                                y >>= 1;
                            }
                            for c in 0..X_TILESIZE {
                                let mut x = xc + c;
                                if this.s.x_dotclockdiv2 {
                                    x >>= 1;
                                }
                                let mut byte_offset = (start_addr as usize)
                                    .wrapping_add((320usize / 4).wrapping_mul(y as usize / 2));
                                byte_offset = byte_offset.wrapping_add(x as usize / 4);
                                byte_offset &= 0x1fff;
                                byte_offset = byte_offset.wrapping_add((y as usize & 1) << 13);

                                let attribute = 6 - 2 * (x % 4);
                                byte_offset =
                                    ((byte_offset & !1).wrapping_shl(2)) | (byte_offset & 1);
                                let mut palette_reg_val = (this.s.memory[byte_offset]) >> attribute;
                                palette_reg_val &= 3;
                                let dac_regno =
                                    this.s.attribute_ctrl.palette_reg[palette_reg_val as usize];
                                this.s.tile[(r * X_TILESIZE + c) as usize] = dac_regno;
                            }
                        }
                    });
                }
                2 | 3 => {
                    let line_compare = self.s.line_compare;
                    let v_repeat = self.y_scan_repeat();
                    if (self.s.crtc.reg[0x14] & 0x40) != 0 {
                        if !self.s.misc_output.select_high_bank {
                            log::warn!("vga update: select_high_bank is false in chain4 mode");
                        }
                        let line_offset = self.s.line_offset as u32;
                        let start_addr = start_addr.wrapping_shl(2);
                        self.render_dirty_tiles(i_width, i_height, false, |this, xc, yc| {
                            for r in 0..Y_TILESIZE {
                                let phys_y = yc + r;
                                let row_addr = Self::split_screen_row_addr(
                                    phys_y,
                                    line_compare,
                                    v_repeat,
                                    start_addr,
                                    line_offset,
                                );
                                for c in 0..X_TILESIZE {
                                    let x = (xc + c) >> 1;
                                    let byte_offset =
                                        ((row_addr as usize).wrapping_add(x as usize)) & 0xffff;
                                    let color: u8 = this.s.memory[byte_offset];
                                    this.s.tile[(r * X_TILESIZE + c) as usize] = color;
                                }
                            }
                        });
                    } else if (self.s.crtc.reg[0x17] & 0x40) != 0 {
                        let line_offset = (self.s.line_offset as u32).wrapping_shl(2);
                        let start_addr = start_addr.wrapping_shl(2);
                        self.render_dirty_tiles(i_width, i_height, false, |this, xc, yc| {
                            for r in 0..Y_TILESIZE {
                                let phys_y = yc + r;
                                let mut h_panning: u8 = this.s.attribute_ctrl.horiz_pel_panning / 2;
                                let row_addr = Self::split_screen_row_addr(
                                    phys_y,
                                    line_compare,
                                    v_repeat,
                                    start_addr,
                                    line_offset,
                                );
                                if phys_y > line_compare
                                    && this.s.attribute_ctrl.mode_ctrl.pixel_panning_compat
                                {
                                    h_panning = 0;
                                }
                                for c in 0..X_TILESIZE {
                                    let mut x = (xc.wrapping_add(c)) >> 1;
                                    x = x.wrapping_add(h_panning as u16);
                                    let byte_offset =
                                        ((row_addr as usize).wrapping_add(x as usize)) & 0x3ffff;
                                    let color = this.s.memory[byte_offset];
                                    this.s.tile[(r * X_TILESIZE + c) as usize] = color;
                                }
                            }
                        });
                    } else {
                        log::trace!("256-color word mode untested");
                        let line_offset = self.s.line_offset as u32;
                        self.render_dirty_tiles(i_width, i_height, false, |this, xc, yc| {
                            for r in 0..Y_TILESIZE {
                                let phys_y = yc + r;
                                let vram_row = phys_y / v_repeat;
                                let row_addr = start_addr
                                    .wrapping_add((vram_row as u32).wrapping_mul(line_offset));
                                for c in 0..X_TILESIZE {
                                    let x = (xc + c) >> 1;
                                    let byte_offset = (((row_addr as usize)
                                        .wrapping_add((x as usize & !1).wrapping_shl(1)))
                                        | (x as usize & 1))
                                        & this.s.vgamem_mask as usize;
                                    let color = this.s.memory[byte_offset];
                                    this.s.tile[(r * X_TILESIZE + c) as usize] = color;
                                }
                            }
                        });
                    }
                }
                _ => {
                    panic!("update: shift_reg == {}", self.s.graphics_ctrl.shift_reg);
                }
            }
            self.s.vga_mem_updated = 0;
        } else {
            // text mode
            if (self.s.crtc.reg[0x08] & 0x60) > 0 {
                log::error!("byte panning not implemented yet");
            }
            let (cols, msl, vde) = self.compute_text_geometry();
            let mut c_width: u32 = if (self.s.sequencer.reg1 & 0x01) == 1 {
                8
            } else {
                9
            };
            if self.s.x_dotclockdiv2 {
                c_width = c_width.wrapping_shl(1);
            }
            let i_width = (c_width as u16).wrapping_mul(cols as u16);
            let i_height = vde.wrapping_add(1);
            if (i_width != self.s.last_xres)
                || (i_height != self.s.last_yres as u32)
                || (c_width != self.s.last_fw as u32)
                || ((msl + 1) != self.s.last_fh)
            {
                self.s.last_xres = i_width;
                self.s.last_yres = i_height as u16;
                self.s.last_fw = c_width as u8;
                self.s.last_fh = msl.wrapping_add(1);
            }
            if self.skip_update() {
                return;
            }
            if (self.s.vga_mem_updated & 4) > 0 {
                self.update_charmap();
            }
            if self.s.text_buffer_update {
                let size = TEXT_SNAP_SIZE[self.s.graphics_ctrl.memory_mapping as usize] as usize;
                let cells = (size / 2).min(VRAM_SIZE as usize / 8);
                for i in 0..cells {
                    self.s.text_buffer[i * 2] = self.s.memory[i * 8];
                    self.s.text_buffer[i * 2 + 1] = self.s.memory[i * 8 + 1];
                }
                self.s.text_buffer_update = false;
            }
            self.text_update_needed = true;
            if self.s.vga_mem_updated > 0 {
                self.s.vga_mem_updated = 0;
            }
        }
    }

    pub fn read(&mut self, address: u32) -> u8 {
        if (0x03b0..=0x03bf).contains(&address) && self.s.misc_output.color_emulation {
            let ret = 0xff;
            log::trace!("8-bit read from 0x{:04X} = 0x{:02X}", address, ret);
            return ret;
        }
        if (0x03d0..=0x03df).contains(&address) && !self.s.misc_output.color_emulation {
            let ret = 0xff;
            log::trace!("8-bit read from 0x{:04X} = 0x{:02X}", address, ret);
            return ret;
        }

        let retval = match address {
            0x03ba | 0x03da => return self.read_input_status1(),
            0x03b4 | 0x03d4 => return self.s.crtc.address,
            0x03b5 | 0x03d5 => return self.read_crtc_data(),
            0x03c0 => self.read_attr_index(),
            0x03c1 => self.read_attr_data(),
            0x03c2 => 0x10,
            0x03c3 => self.s.vga_enabled as u8,
            0x03c4 => self.s.sequencer.index,
            0x03c5 => self.read_sequencer_data(),
            0x03c6 => self.s.pel.mask,
            0x03c7 => self.s.pel.dac_state,
            0x03c8 => self.s.pel.write_data_register,
            0x03c9 => self.read_pel_data(),
            0x03ca => self.s.feature_control,
            0x03cc => self.read_misc_output(),
            0x03ce => self.s.graphics_ctrl.index,
            0x03cf => self.read_graphics_ctrl_data(),
            _ => {
                log::info!("io read from vga port 0x{:04X}", address);
                return 0;
            }
        };
        log::trace!("8-bit read from 0x{:04X} = 0x{:02X}", address, retval);
        retval
    }

    pub fn write(&mut self, address: u32, value: u8) {
        log::trace!("8-bit write to 0x{:04X} = 0x{:02X}", address, value);
        if (0x03b0..=0x03bf).contains(&address) && self.s.misc_output.color_emulation {
            return;
        }
        if (0x03d0..=0x03df).contains(&address) && !self.s.misc_output.color_emulation {
            return;
        }

        let needs_update = match address {
            0x03c0 => self.write_attr_ctrl(value),
            0x03c2 => {
                self.write_misc_output(value);
                false
            }
            0x03c3 => {
                self.s.vga_enabled = (value & 0x01) != 0;
                false
            }
            0x03c4 => {
                self.write_sequencer_index(value);
                false
            }
            0x03c5 => self.write_sequencer_data(value),
            0x03c6..=0x03c9 => self.write_pel(address, value),
            0x03ca | 0x03cc => false,
            0x03cd => {
                log::debug!("io write to 0x3cd = 0x{:02X}", value);
                false
            }
            0x03ce => {
                self.write_graphics_ctrl_index(value);
                false
            }
            0x03cf => self.write_graphics_ctrl_data(value),
            0x03b4 | 0x03d4 => {
                self.write_crtc_index(value);
                false
            }
            0x03b5 | 0x03d5 => self.write_crtc_data(value),
            0x03ba | 0x03da => {
                /* Feature Control (monochrome) | (color) */
                self.s.feature_control = value & 0x08;
                log::debug!("io write: 3da: ignoring: feature ctrl & vert sync");
                false
            }
            _ => {
                log::debug!(
                    "unsupported io write to port 0x{:04X}, val=0x{:02X}",
                    address,
                    value
                );
                false
            }
        };

        if needs_update {
            // Mark all video as updated so the changes will go through
            self.redraw_area(0, 0, self.s.last_xres, self.s.last_yres);
        }
    }

    pub fn mem_read(&mut self, addr: u32) -> u8 {
        if !self.s.misc_output.enable_ram {
            return 0xff;
        }
        let mut read_map_select = self.s.graphics_ctrl.read_map_select;
        let offset = if addr >= 0xA0000 {
            match self.s.graphics_ctrl.memory_mapping {
                1 => {
                    // 0xA0000 .. 0xAFFFF
                    if addr > 0xAFFFF {
                        return 0xff;
                    }
                    addr & 0xFFFF
                }
                2 => {
                    // 0xB0000 .. 0xB7FFF
                    if !(0xB0000..=0xB7FFF).contains(&addr) {
                        return 0xff;
                    }
                    addr & 0x7FFF
                }
                3 => {
                    // 0xB8000 .. 0xBFFFF
                    if addr < 0xB8000 {
                        return 0xff;
                    }
                    addr & 0x7FFF
                }
                _ => {
                    // 0xA0000 .. 0xBFFFF
                    addr & 0x1FFFF
                }
            }
        } else {
            addr
        };
        let offset: usize = (offset & self.s.vgamem_mask) as usize;
        if self.s.sequencer.chain_four {
            // Mode 13h: 320 x 200 256 color mode: chained pixel representation
            return self.s.memory[offset];
        }

        match self.s.graphics_ctrl.read_mode {
            0 => {
                /* read mode 0 */
                if !self.s.sequencer.odd_even_dis {
                    let base = (offset & !1usize).wrapping_shl(2) & self.s.vgamem_mask as usize;
                    self.s.graphics_ctrl.latch[0] = self.s.memory[base];
                    self.s.graphics_ctrl.latch[1] = self.s.memory[base.wrapping_add(1)];
                    self.s.graphics_ctrl.latch[2] = self.s.memory[base.wrapping_add(2)];
                    self.s.graphics_ctrl.latch[3] = self.s.memory[base.wrapping_add(3)];
                    read_map_select = (read_map_select & 2) | (offset as u8 & 1);
                } else {
                    let base = offset.wrapping_shl(2) & self.s.vgamem_mask as usize;
                    self.s.graphics_ctrl.latch[0] = self.s.memory[base];
                    self.s.graphics_ctrl.latch[1] = self.s.memory[base.wrapping_add(1)];
                    self.s.graphics_ctrl.latch[2] = self.s.memory[base.wrapping_add(2)];
                    self.s.graphics_ctrl.latch[3] = self.s.memory[base.wrapping_add(3)];
                }
                self.s.graphics_ctrl.latch[read_map_select as usize]
            }
            1 => {
                /* read mode 1 */
                let color_compare = (self.s.graphics_ctrl.color_compare & 0x0f) as usize;
                let color_dont_care = (self.s.graphics_ctrl.color_dont_care & 0x0f) as usize;
                let base = offset.wrapping_shl(2) & self.s.vgamem_mask as usize;
                let mut latch0 = self.s.memory[base];
                self.s.graphics_ctrl.latch[0] = latch0;
                let mut latch1 = self.s.memory[base.wrapping_add(1)];
                self.s.graphics_ctrl.latch[1] = latch1;
                let mut latch2 = self.s.memory[base.wrapping_add(2)];
                self.s.graphics_ctrl.latch[2] = latch2;
                let mut latch3 = self.s.memory[base.wrapping_add(3)];
                self.s.graphics_ctrl.latch[3] = latch3;

                latch0 ^= CC_DATA[color_compare][0];
                latch1 ^= CC_DATA[color_compare][1];
                latch2 ^= CC_DATA[color_compare][2];
                latch3 ^= CC_DATA[color_compare][3];
                latch0 &= CC_DATA[color_dont_care][0];
                latch1 &= CC_DATA[color_dont_care][1];
                latch2 &= CC_DATA[color_dont_care][2];
                latch3 &= CC_DATA[color_dont_care][3];

                !(latch0 | latch1 | latch2 | latch3)
            }
            _ => 0,
        }
    }

    pub fn mem_write(&mut self, addr: u32, value: u8) {
        if !self.s.misc_output.enable_ram {
            return;
        }

        let sequ_map_mask = self.s.sequencer.map_mask & 0x0f;
        let offset = if addr >= 0xA0000 {
            match self.s.graphics_ctrl.memory_mapping {
                1 => {
                    // 0xA0000 .. 0xAFFFF
                    if !(0xA0000..=0xAFFFF).contains(&addr) {
                        return;
                    }
                    addr & 0xFFFF
                }
                2 => {
                    // 0xB0000 .. 0xB7FFF
                    if !(0xB0000..=0xB7FFF).contains(&addr) {
                        return;
                    }
                    addr & 0x7FFF
                }
                3 => {
                    // 0xB8000 .. 0xBFFFF
                    if !(0xB8000..=0xBFFFF).contains(&addr) {
                        return;
                    }
                    addr & 0x7FFF
                }
                _ => {
                    // 0xA0000 .. 0xBFFFF
                    if !(0xA0000..=0xBFFFF).contains(&addr) {
                        return;
                    }
                    addr & 0x1FFFF
                }
            }
        } else {
            addr
        };

        let start_addr = self.s.crtc.start_addr;
        let offset = offset & self.s.vgamem_mask;

        if self.s.sequencer.chain_four {
            // 320 x 200 256 color mode: chained pixel representation
            self.s.memory[offset as usize] = value;
            self.s.vga_mem_updated |= (1 << (offset % 4)) as u8;
            if self.s.graphics_ctrl.graphics_alpha {
                let start_addr = if (self.s.crtc.reg[0x14] & 0x40) != 0 {
                    (start_addr as u32).wrapping_shl(2)
                } else {
                    start_addr as u32
                };
                self.mark_split_screen_tiles(offset, start_addr, |col| {
                    col / (X_TILESIZE as u32 / 2)
                });
            }
            return;
        }

        let max_offset = offset.wrapping_mul(4).wrapping_add(3);
        if max_offset >= self.s.memsize {
            return; // out of bounds
        }

        let new_val = self.compute_write_planes(value);
        if !self.s.sequencer.odd_even_dis {
            let plane = (offset & 1) as u8;
            let mask = sequ_map_mask & (0x05 << plane);
            if mask > 0 {
                if (mask & 0x03) != 0 {
                    let value = new_val[plane as usize];
                    let idx = ((offset & !1u32).wrapping_shl(2) | (plane as u32)) as usize;
                    self.s.memory[idx] = value;
                    self.s.vga_mem_updated |= 1 << plane;
                } else {
                    let value = new_val[plane as usize + 2];
                    let idx = ((offset & !1u32).wrapping_shl(2) | (plane as u32 + 2)) as usize;
                    self.s.memory[idx] = value;
                    self.s.vga_mem_updated |= 4 << plane;
                }
                if self.s.graphics_ctrl.graphics_alpha {
                    if (self.s.crtc.reg[0x17] & 1) == 0 {
                        // MAP13 (CGA 320x200x4 / 640x200x2)
                        self.mark_map13_tile(offset, start_addr);
                    }
                } else if (mask & 0x03) != 0 {
                    // Only Plane 0/1 writes belong in the legacy text buffer; Plane 2 font
                    // writes must not corrupt text cells.
                    let mem_mask = TEXT_SNAP_SIZE[self.s.graphics_ctrl.memory_mapping as usize] - 1;
                    self.s.text_buffer[(offset & mem_mask) as usize] = new_val[plane as usize];
                }
            }
            return;
        }

        if (sequ_map_mask & 0x0f) != 0 {
            self.s.vga_mem_updated |= sequ_map_mask & 0x0f;
            if (sequ_map_mask & 0x01) != 0 {
                let idx = (offset.wrapping_shl(2)) as usize;
                self.s.memory[idx] = new_val[0];
            }
            if (sequ_map_mask & 0x02) != 0 {
                let idx = offset.wrapping_shl(2).wrapping_add(1) as usize;
                self.s.memory[idx] = new_val[1];
            }
            if (sequ_map_mask & 0x04) != 0 {
                let idx = offset.wrapping_shl(2).wrapping_add(2) as usize;
                self.s.memory[idx] = new_val[2];
            }
            if (sequ_map_mask & 0x08) != 0 {
                let idx = offset.wrapping_shl(2).wrapping_add(3) as usize;
                self.s.memory[idx] = new_val[3];
            }

            if self.s.graphics_ctrl.graphics_alpha {
                if (self.s.crtc.reg[0x17] & 1) == 0 {
                    // MAP13 (CGA 320x200x4 / 640x200x2)
                    self.mark_map13_tile(offset, start_addr);
                } else if matches!(self.s.graphics_ctrl.shift_reg, 2 | 3) {
                    self.mark_split_screen_tiles(offset, start_addr as u32, |col| {
                        col * 4 / (X_TILESIZE as u32 / 2)
                    });
                } else {
                    let tile_div = if self.s.x_dotclockdiv2 {
                        X_TILESIZE as u32 / 16
                    } else {
                        X_TILESIZE as u32 / 8
                    };
                    self.mark_split_screen_tiles(offset, start_addr as u32, |col| col / tile_div);
                }
            } else if (sequ_map_mask & 0x03) != 0 {
                self.s.text_buffer_update = true;
            }
        }
    }

    pub fn take_tile_updates(&mut self) -> Vec<TileUpdate> {
        core::mem::take(&mut self.pending_tile_updates)
    }

    pub fn take_text_update_needed(&mut self) -> bool {
        core::mem::replace(&mut self.text_update_needed, false)
    }

    pub fn tick(&mut self, now_usec: u64, cpu_time_usec: Option<u64>) {
        self.s.display_current_usec = now_usec;
        match cpu_time_usec {
            Some(t) => {
                self.s.cpu_time_usec = t;
                self.s.cpu_time_at_tick_usec = t;
                self.s.cpu_time_valid = true;
            }
            None => {
                self.s.cpu_time_valid = false;
            }
        }
    }

    pub fn set_cpu_time_usec(&mut self, usec: u64) {
        self.s.cpu_time_usec = usec;
    }

    pub fn display_usec_interp(&self) -> u64 {
        if self.s.cpu_time_valid {
            self.s.display_current_usec.saturating_add(
                self.s
                    .cpu_time_usec
                    .saturating_sub(self.s.cpu_time_at_tick_usec),
            )
        } else {
            self.s.display_current_usec
        }
    }

    pub fn text_cursor_address(&self) -> u16 {
        let cursor_loc = ((self.s.crtc.reg[0x0E] as u16) << 8) | (self.s.crtc.reg[0x0F] as u16);
        let mut cursor_address = cursor_loc.wrapping_mul(2);
        let start_address = self.s.crtc.start_addr.wrapping_shl(1);
        let line_offset = self.s.line_offset;
        let vde = self.s.vertical_display_end as u32;
        let msl = self.s.crtc.reg[0x09] & 0x1f;
        let rows = if msl == 0 {
            1
        } else {
            (vde.wrapping_add(1)) / ((msl as u32).wrapping_add(1))
        };
        if cursor_address < start_address
            || cursor_address > start_address.wrapping_add(line_offset.wrapping_mul(rows as u16))
        {
            cursor_address = 0x7fff;
        }
        cursor_address
    }

    pub fn text_mode_layout(&self) -> (usize, usize, usize) {
        let (cols, msl, vde) = self.compute_text_geometry();
        let rows = (vde as usize + 1) / (msl as usize + 1);
        let stride = if self.s.line_offset >= 2 {
            (self.s.line_offset / 2) as usize
        } else {
            cols as usize
        };
        (cols as usize, stride, rows)
    }

    pub fn resolve_color(&self, dac_regno: u8) -> (u8, u8, u8) {
        let idx = (dac_regno & self.s.pel.mask) as usize;
        let shift = self.s.dac_shift;
        let pel = &self.s.pel.data[idx];
        let r = if shift == 0 {
            pel.red
        } else {
            (pel.red << shift) | (pel.red >> (6 - shift))
        };
        let g = if shift == 0 {
            pel.green
        } else {
            (pel.green << shift) | (pel.green >> (6 - shift))
        };
        let b = if shift == 0 {
            pel.blue
        } else {
            (pel.blue << shift) | (pel.blue >> (6 - shift))
        };
        (r, g, b)
    }

    pub fn resolve_ega_color(&self, attribute: u8) -> u8 {
        let attr = (attribute & 0x0F) & self.s.attribute_ctrl.color_plane_enable;
        let palette_reg_val = self.s.attribute_ctrl.palette_reg[attr as usize];
        let mut dac_regno = if self.s.attribute_ctrl.mode_ctrl.internal_palette_size {
            (palette_reg_val & 0x0f) | (self.s.attribute_ctrl.color_select << 4)
        } else {
            (palette_reg_val & 0x3f) | ((self.s.attribute_ctrl.color_select & 0x0c) << 4)
        };
        dac_regno &= self.s.pel.mask;
        dac_regno
    }

    pub fn blink_cursor(&mut self) {
        self.cs_visible = !self.cs_visible;
        self.cs_counter = self.s.blink_counter;
    }

    /// Returns whether the VGA output is currently enabled for rendering.
    /// Port 0x3C3 (`vga_enabled`) is intentionally not gated here because ISA
    /// cards such as ET4000 use 0x46E8 and clear 0x3C3 during POST (matching
    /// DOSBox-X, 86Box, and MAME).
    pub fn is_display_active(&self) -> bool {
        self.s.attribute_ctrl.video_enabled
            && self.s.sequencer.reset1
            && self.s.sequencer.reset2
            && (self.s.sequencer.reg1 & 0x20) == 0
    }

    pub fn update_start_addr(&mut self) {
        let old = self.s.crtc.start_addr;
        self.s.crtc.start_addr =
            ((self.s.crtc.reg[0x0C] as u16) << 8) | (self.s.crtc.reg[0x0D] as u16);
        if self.s.crtc.start_addr != old {
            if self.s.graphics_ctrl.graphics_alpha {
                self.redraw_area(0, 0, self.s.last_xres, self.s.last_yres);
            } else {
                self.s.vga_mem_updated |= 1;
            }
        }
    }

    pub fn hblank_interval_usec(&self) -> u32 {
        self.s.hbend_usec.saturating_sub(self.s.hbstart_usec)
    }

    pub fn vblank_start_scanline(&self) -> u16 {
        self.s.crtc.reg[0x10] as u16
            | ((self.s.crtc.reg[0x07] as u16 & 0x04) << 6)
            | ((self.s.crtc.reg[0x07] as u16 & 0x80) << 2)
    }

    pub fn vblank_end_scanline(&self) -> u16 {
        self.s.crtc.reg[0x06] as u16
            | ((self.s.crtc.reg[0x07] as u16 & 0x01) << 8)
            | ((self.s.crtc.reg[0x07] as u16 & 0x20) << 4)
    }

    pub fn htotal_usec(&self) -> u32 {
        self.s.htotal_usec
    }

    pub fn take_palette_dirty(&mut self) -> bool {
        core::mem::replace(&mut self.palette_dirty, false)
    }

    pub fn screen_dimensions(&self) -> (u16, u16) {
        (self.s.last_xres, self.s.last_yres)
    }

    pub fn font_dimensions(&self) -> (u8, u8) {
        (self.s.last_fw, self.s.last_fh)
    }

    pub fn is_graphics_mode(&self) -> bool {
        self.s.graphics_ctrl.graphics_alpha
    }

    pub fn cursor_visible(&self) -> bool {
        self.cs_visible
    }

    pub fn cursor_shape(&self) -> (u8, u8) {
        (self.s.crtc.reg[0x0A], self.s.crtc.reg[0x0B])
    }

    pub fn text_buffer(&self) -> &[u8] {
        &self.s.text_buffer
    }

    pub fn request_redraw(&mut self, x0: u16, y0: u16, width: u16, height: u16) {
        self.redraw_area(x0, y0, width, height);
    }

    pub fn charmap(&self) -> &CharMap {
        &self.s.charmap
    }

    pub fn blink_enabled(&self) -> bool {
        self.s.attribute_ctrl.mode_ctrl.blink_intensity
    }

    pub fn start_addr(&self) -> u16 {
        self.s.crtc.start_addr
    }

    pub fn line_compare(&self) -> u16 {
        self.s.line_compare
    }

    pub fn take_timing_dirty(&mut self) -> bool {
        core::mem::replace(&mut self.timing_dirty, false)
    }

    pub fn line_graphics_enabled(&self) -> bool {
        self.s.attribute_ctrl.mode_ctrl.enable_line_graphics
    }

    fn redraw_area(&mut self, x0: u16, y0: u16, width: u16, height: u16) {
        if width == 0 || height == 0 {
            return;
        }
        self.s.vga_mem_updated |= 0x07;

        if self.s.graphics_ctrl.graphics_alpha {
            // graphics mode
            let xmax = self.s.last_xres;
            let ymax = self.s.last_yres;
            if xmax == 0 || ymax == 0 || x0 >= xmax || y0 >= ymax {
                return;
            }
            let xt0 = x0 / X_TILESIZE;
            let yt0 = y0 / Y_TILESIZE;
            let x1 = (x0 as u32).saturating_add(width as u32).saturating_sub(1);
            let y1 = (y0 as u32).saturating_add(height as u32).saturating_sub(1);
            let xt1 = if x1 < xmax as u32 {
                (x1 as u16) / X_TILESIZE
            } else {
                (xmax - 1) / X_TILESIZE
            };
            let yt1 = if y1 < ymax as u32 {
                (y1 as u16) / Y_TILESIZE
            } else {
                (ymax - 1) / Y_TILESIZE
            };
            for yti in yt0..=yt1 {
                for xti in xt0..=xt1 {
                    self.set_tile_updated(xti, yti, true);
                }
            }
        } else {
            // text mode
            self.s.text_buffer_update = true;
        }
    }

    fn init_standard_vga(&mut self) {
        self.s.vga_enabled = true;
        self.s.misc_output.color_emulation = true;
        self.s.misc_output.enable_ram = true;
        self.s.misc_output.horiz_sync_pol = true;
        self.s.misc_output.vert_sync_pol = true;
        self.s.feature_control = 0;
        self.s.attribute_ctrl.mode_ctrl.enable_line_graphics = true;
        self.s.line_offset = 80;
        self.s.line_compare = 1023;
        self.s.vertical_display_end = 399;
        self.s.attribute_ctrl.video_enabled = true;
        self.s.attribute_ctrl.color_plane_enable = 0x0f;
        self.s.pel.dac_state = 0x01;
        self.s.pel.mask = 0xff;
        self.s.graphics_ctrl.memory_mapping = 2; // monochrome text mode
        self.s.sequencer.reset1 = true;
        self.s.sequencer.reset2 = true;
        self.s.sequencer.extended_mem = true; // display mem greater than 64K
        self.s.sequencer.odd_even_dis = true; // use sequential addressing mode
        self.s.crtc.max_reg = 0x18;
        self.s.dac_shift = 2;
        self.s.vclk[0] = 25175000;
        self.s.vclk[1] = 28322000;
        self.s.vclk[2] = 25175000;
        self.s.vclk[3] = 28322000;
        self.s.htotal_usec = 31;
        self.s.vtotal_usec = 14268;
        self.s.vrend_usec = 13155;
        self.s.max_xres = 640;
        self.s.max_yres = 480;
        if self.s.text_buffer.is_empty() {
            self.s.text_buffer = vec![0; 0x20000];
        }
    }

    fn init_system_timer(&mut self) {
        let mut update_interval = self.s.vtotal_usec;
        if !(8000..=200000).contains(&update_interval) {
            update_interval = 100000;
        }
        // VGA text mode cursor blink frequency 1.875 Hz
        if update_interval < 266666 {
            self.s.blink_counter = 266666 / update_interval;
        } else {
            self.s.blink_counter = 1;
        }
        #[cfg(debug_assertions)]
        {
            let mode = if self.update_realtime {
                "realtime"
            } else {
                "standard"
            };
            log::debug!("VSYNC using {} mode", mode);
        }
    }

    fn calculate_retrace_timing(&mut self) {
        let (crtcp, vclock) = self.get_crtc_params();
        if vclock == 0 {
            return;
        }
        log::trace!("Using video clock {:.3} MHz", vclock as f32 / 1000000.0);
        let c_width: u32 = if (self.s.sequencer.reg1 & 0x01) == 1 {
            8
        } else {
            9
        };
        let hfreq: f32 = vclock as f32 / (crtcp.htotal as f32 * c_width as f32);
        let f_htotal_usec: f32 = 1000000.0 / hfreq;
        self.s.htotal_usec = f_htotal_usec as u32;
        let hbstart: u32 = self.s.crtc.reg[2] as u32;
        self.s.hbstart_usec =
            ((1000000.0 * hbstart as f32 * c_width as f32) / vclock as f32) as u32;
        let mut hbend: u32 =
            (self.s.crtc.reg[3] as u32 & 0x1f) + ((self.s.crtc.reg[5] as u32 & 0x80) >> 2);
        hbend = hbstart + ((hbend.wrapping_sub(hbstart)) & 0x3f);
        self.s.hbend_usec = ((1000000.0 * hbend as f32 * c_width as f32) / vclock as f32) as u32;

        // Vertical Retrace End is built from the upper bits of Vertical
        // Retrace Start and the lower 4 bits of CRTC reg 0x11.
        let vrstart = crtcp.vrstart as u32;
        let mut vrend = (vrstart & !0x0f) | (self.s.crtc.reg[17] as u32 & 0x0f);
        if vrend < vrstart {
            vrend += 0x10;
        }

        let vfreq: f32 = hfreq / crtcp.vtotal as f32;
        self.s.vtotal_usec = (1000000.0 / vfreq) as u32;
        log::trace!(
            "hfreq = {:.1} kHz / vfreq = {:.1} Hz",
            (hfreq / 1000.0),
            vfreq
        );
        if self.s.vtotal_usec < 8000 {
            self.s.vtotal_usec = 14268;
        }

        let vtotal = self.s.vtotal_usec;
        let last_usec = vtotal.saturating_sub(1);
        self.s.vblank_usec = ((f_htotal_usec * crtcp.vbstart as f32) as u32).min(last_usec);
        self.s.vrstart_usec = ((f_htotal_usec * crtcp.vrstart as f32) as u32).min(last_usec);
        self.s.vrend_usec = ((f_htotal_usec * vrend as f32) as u32).min(last_usec);

        // The vertical retrace interval must not be empty. If the computed
        // end is before the start, extend it to the end of the frame so that
        // 0x3DA bit3 can actually be observed.
        if self.s.vrend_usec < self.s.vrstart_usec {
            self.s.vrend_usec = last_usec;
        }
        // Fallback for completely bogus values.
        if self.s.vrend_usec < 7000 {
            self.s.vrend_usec = vtotal.saturating_sub(1113);
        }
        self.timing_dirty = true;
    }

    fn set_tile_updated(&mut self, xtile: u16, ytile: u16, value: bool) {
        if xtile < self.s.num_x_tiles && ytile < self.s.num_y_tiles {
            let index = (xtile + ytile * self.s.num_x_tiles) as usize;
            if index < self.s.vga_tile_updated.len() {
                self.s.vga_tile_updated[index] = value;
            }
        }
    }

    fn get_tile_updated(&self, xtile: u16, ytile: u16) -> bool {
        if xtile < self.s.num_x_tiles && ytile < self.s.num_y_tiles {
            let index: usize = (xtile + ytile * self.s.num_x_tiles) as usize;
            self.s.vga_tile_updated[index]
        } else {
            false
        }
    }

    #[inline]
    fn y_scan_repeat(&self) -> u16 {
        let reg09 = self.s.crtc.reg[0x09];
        let msl = (reg09 & 0x1f) as u16;
        let repeat = msl + 1;
        if (reg09 & 0x80) != 0 {
            repeat << 1
        } else {
            repeat
        }
    }

    #[inline]
    fn mark_scanline_span_tiles(&mut self, x_tileno: u32, phys_y0: u32, v_repeat: u32) {
        let vde = self.s.vertical_display_end as u32;
        if phys_y0 > vde {
            return;
        }
        let phys_y1 = phys_y0.saturating_add(v_repeat - 1).min(vde);
        let yt0 = phys_y0 / Y_TILESIZE as u32;
        let yt1 = phys_y1 / Y_TILESIZE as u32;
        for y_tileno in yt0..=yt1 {
            self.set_tile_updated(x_tileno as u16, y_tileno as u16, true);
        }
    }

    fn determine_screen_dimensions(&mut self) -> (u16, u16) {
        let mut h = (self.s.crtc.reg[1] as u16).wrapping_add(1).wrapping_mul(8);
        let mut v = (self.s.crtc.reg[18] as u16
            | ((self.s.crtc.reg[7] as u16 & 0x02) << 7)
            | ((self.s.crtc.reg[7] as u16 & 0x40) << 3))
            .wrapping_add(1);
        let vb = (self.s.crtc.reg[21] as u16
            | ((self.s.crtc.reg[7] as u16 & 0x08) << 5)
            | ((self.s.crtc.reg[9] as u16 & 0x20) << 4))
            .wrapping_add(1);

        if vb < v {
            v = vb;
        }
        if self.s.x_dotclockdiv2 {
            h <<= 1;
        }
        (h, v)
    }

    fn skip_update(&mut self) -> bool {
        !self.s.attribute_ctrl.video_enabled
            || (!self.s.sequencer.reset2 || !self.s.sequencer.reset1)
            || ((self.s.sequencer.reg1 & 0x20) != 0)
    }

    fn get_vga_pixel(&mut self, mut x: u16, y: u16, raddr: u32, lc: u16, bs: bool) -> u8 {
        if self.s.x_dotclockdiv2 {
            x >>= 1;
        }
        if y <= lc || !self.s.attribute_ctrl.mode_ctrl.pixel_panning_compat {
            x += self.s.attribute_ctrl.horiz_pel_panning as u16;
        }
        let bit_no = 7 - (x % 8);
        let byte_offset = (raddr as usize)
            .wrapping_add(x as usize / 8)
            .wrapping_shl(2)
            & self.s.vgamem_mask as usize;
        let vga_mem = &self.s.memory;
        let mut attribute = ((vga_mem[byte_offset] >> bit_no) & 0x01)
            | (((vga_mem[byte_offset + 1] >> bit_no) & 0x01) << 1)
            | (((vga_mem[byte_offset + 2] >> bit_no) & 0x01) << 2)
            | (((vga_mem[byte_offset + 3] >> bit_no) & 0x01) << 3);

        attribute &= self.s.attribute_ctrl.color_plane_enable;
        if self.s.attribute_ctrl.mode_ctrl.blink_intensity {
            if bs {
                attribute |= 0x08;
            } else {
                attribute ^= 0x08;
            }
        }
        let palette_reg_val = self.s.attribute_ctrl.palette_reg[attribute as usize];
        let mut dac_regno = if self.s.attribute_ctrl.mode_ctrl.internal_palette_size {
            (palette_reg_val & 0x0f) | (self.s.attribute_ctrl.color_select << 4)
        } else {
            (palette_reg_val & 0x3f) | ((self.s.attribute_ctrl.color_select & 0x0c) << 4)
        };
        dac_regno &= self.s.pel.mask;
        dac_regno
    }

    fn get_crtc_params(&self) -> (CrtcParams, u32) {
        let mut vclock = self.s.vclk[self.s.misc_output.clock_select as usize];
        if self.s.x_dotclockdiv2 {
            vclock >>= 1;
        }
        let htotal: u16 = self.s.crtc.reg[0] as u16 + 5;
        let vtotal: u16 = self.s.crtc.reg[6] as u16
            + ((self.s.crtc.reg[7] as u16 & 0x01) << 8)
            + ((self.s.crtc.reg[7] as u16 & 0x20) << 4)
            + 2;
        let vbstart: u16 = self.s.crtc.reg[21] as u16
            + ((self.s.crtc.reg[7] as u16 & 0x08) << 5)
            + ((self.s.crtc.reg[9] as u16 & 0x20) << 4);
        let vrstart: u16 = self.s.crtc.reg[16] as u16
            + ((self.s.crtc.reg[7] as u16 & 0x04) << 6)
            + ((self.s.crtc.reg[7] as u16 & 0x80) << 2);
        (
            CrtcParams {
                htotal,
                vtotal,
                vbstart,
                vrstart,
            },
            vclock,
        )
    }

    fn update_charmap(&mut self) {
        let mask = self.s.vgamem_mask as usize;
        let mut addr: usize = ((self.s.charmap_address1 as usize) << 2) + 2;
        for i in 0..CHARMAP_SIZE {
            self.s.charmap[i] = self.s.memory[addr & mask];
            addr += 4;
        }
        if self.s.charmap_address2 != self.s.charmap_address1 {
            let mut addr2: usize = ((self.s.charmap_address2 as usize) << 2) + 2;
            for i in 0..CHARMAP_SIZE {
                self.s.charmap[CHARMAP_SIZE + i] = self.s.memory[addr2 & mask];
                addr2 += 4;
            }
        } else {
            self.s.charmap.0.copy_within(0..CHARMAP_SIZE, CHARMAP_SIZE);
        }
    }

    #[inline]
    fn apply_raster_op(raster_op: u8, src: u8, latch: u8, bitmask: u8) -> u8 {
        let masked = match raster_op {
            0 => src & bitmask,
            1 => (src & latch) & bitmask,
            2 => (src | latch) & bitmask,
            3 => (src ^ latch) & bitmask,
            _ => panic!("vga_mem_write: invalid raster_op = {}", raster_op),
        };
        (latch & !bitmask) | masked
    }

    fn compute_write_planes(&self, value: u8) -> [u8; 4] {
        let gc = &self.s.graphics_ctrl;
        let latch = gc.latch;
        let mut new_val = [0u8; 4];

        match gc.write_mode {
            0 => {
                let rotated = if gc.data_rotate != 0 {
                    value.rotate_right(gc.data_rotate as u32)
                } else {
                    value
                };
                for plane in 0..4 {
                    let bit = 1u8 << plane;
                    let src = if (gc.enable_set_reset & bit) != 0 {
                        if (gc.set_reset & bit) != 0 {
                            0xFF
                        } else {
                            0x00
                        }
                    } else {
                        rotated
                    };
                    new_val[plane] =
                        Self::apply_raster_op(gc.raster_op, src, latch[plane], gc.bitmask);
                }
            }
            1 => {
                new_val = latch;
            }
            2 => {
                for plane in 0..4 {
                    let src = if (value & (1u8 << plane)) != 0 {
                        0xFF
                    } else {
                        0x00
                    };
                    new_val[plane] =
                        Self::apply_raster_op(gc.raster_op, src, latch[plane], gc.bitmask);
                }
            }
            3 => {
                let rotated = if gc.data_rotate != 0 {
                    value.rotate_right(gc.data_rotate as u32)
                } else {
                    value
                };
                let bitmask = gc.bitmask & rotated;
                for plane in 0..4 {
                    let src = if (gc.set_reset & (1u8 << plane)) != 0 {
                        0xFF
                    } else {
                        0x00
                    };
                    new_val[plane] =
                        Self::apply_raster_op(gc.raster_op, src, latch[plane], bitmask);
                }
            }
            mode => panic!("vga_mem_write: write mode {} ?", mode),
        }
        new_val
    }

    #[inline]
    fn split_screen_row_addr(
        phys_y: u16,
        line_compare: u16,
        v_repeat: u16,
        start_addr: u32,
        line_offset: u32,
    ) -> u32 {
        if phys_y > line_compare {
            let vram_row = (phys_y - line_compare - 1) / v_repeat;
            (vram_row as u32).wrapping_mul(line_offset)
        } else {
            let vram_row = phys_y / v_repeat;
            start_addr.wrapping_add((vram_row as u32).wrapping_mul(line_offset))
        }
    }

    fn mark_map13_tile(&mut self, offset: u32, start_addr: u16) {
        let mut start_addr = start_addr as u32;
        if (self.s.crtc.reg[0x17] & 0x40) == 0 {
            start_addr <<= 1;
        }
        if offset < start_addr {
            return;
        }
        let offset = offset - start_addr;
        let (yc, mut xc) = if offset >= 0x2000 {
            (
                (((offset - 0x2000) / (320 / 4)) << 1) + 1,
                ((offset - 0x2000) % (320 / 4)) << 2,
            )
        } else {
            ((offset / (320 / 4)) << 1, (offset % (320 / 4)) << 2)
        };
        if (self.s.graphics_ctrl.shift_reg == 0) || self.s.x_dotclockdiv2 {
            xc <<= 1;
        }
        let x_tileno = xc / X_TILESIZE as u32;
        let y_tileno = if self.s.y_doublescan {
            yc / (Y_TILESIZE as u32 / 2)
        } else {
            yc / Y_TILESIZE as u32
        };
        self.set_tile_updated(x_tileno as u16, y_tileno as u16, true);
    }

    fn mark_split_screen_tiles(
        &mut self,
        offset: u32,
        start_addr: u32,
        x_tile_of: impl Fn(u32) -> u32,
    ) {
        if self.s.line_offset == 0 {
            return;
        }
        let line_offset = self.s.line_offset as u32;
        let v_repeat = self.y_scan_repeat() as u32;
        if self.s.line_compare < self.s.vertical_display_end {
            let x_tileno = x_tile_of(offset % line_offset);
            let vram_row = offset / line_offset;
            let phys_y0 = (self.s.line_compare as u32)
                .saturating_add(1)
                .saturating_add(vram_row.saturating_mul(v_repeat));
            self.mark_scanline_span_tiles(x_tileno, phys_y0, v_repeat);
        }
        if offset >= start_addr {
            let rel = offset.wrapping_sub(start_addr);
            let x_tileno = x_tile_of(rel % line_offset);
            let vram_row = rel / line_offset;
            let phys_y0 = vram_row.saturating_mul(v_repeat);
            self.mark_scanline_span_tiles(x_tileno, phys_y0, v_repeat);
        }
    }

    fn compute_text_geometry(&self) -> (u32, u8, u32) {
        let vde = self.s.vertical_display_end as u32;
        let mut msl = self.s.crtc.reg[0x09] & 0x1f;
        let mut cols = (self.s.crtc.reg[1] as u32).wrapping_add(1);
        if cols == 1 || msl == 0 {
            cols = 80;
            msl = 15;
        }
        if msl == 1 && vde == 399 {
            msl = 3;
        }
        (cols, msl, vde)
    }

    fn render_dirty_tiles<F>(
        &mut self,
        i_width: u16,
        i_height: u16,
        force_all: bool,
        mut fill_tile: F,
    ) where
        F: FnMut(&mut Self, u16, u16),
    {
        for (yti, yc) in (0..i_height).step_by(Y_TILESIZE as usize).enumerate() {
            let yti = yti as u16;
            for (xti, xc) in (0..i_width).step_by(X_TILESIZE as usize).enumerate() {
                let xti = xti as u16;
                if force_all || self.get_tile_updated(xti, yti) {
                    fill_tile(self, xc, yc);
                    self.set_tile_updated(xti, yti, false);
                    self.pending_tile_updates.push(TileUpdate {
                        x: xc,
                        y: yc,
                        width: X_TILESIZE,
                        height: Y_TILESIZE,
                        data: self.s.tile.0,
                    });
                }
            }
        }
    }

    fn read_input_status1(&mut self) -> u8 {
        /* Input Status 1 (monochrome 0x3BA | color 0x3DA) */
        let mut retval = 0;
        let display_usec = self.display_usec_interp() % self.s.vtotal_usec.max(1) as u64;
        if (display_usec >= self.s.vrstart_usec as u64)
            && (display_usec <= self.s.vrend_usec as u64)
        {
            retval |= 0x08;
        }
        if display_usec >= self.s.vblank_usec as u64 {
            retval |= 0x01;
        } else {
            let line_usec = display_usec % self.s.htotal_usec.max(1) as u64;
            if (line_usec >= self.s.hbstart_usec as u64) && (line_usec <= self.s.hbend_usec as u64)
            {
                retval |= 0x01;
            }
        }
        self.s.attribute_ctrl.flip_flop = false;
        retval
    }

    fn read_attr_index(&self) -> u8 {
        if !self.s.attribute_ctrl.flip_flop {
            let vid_enabled = self.s.attribute_ctrl.video_enabled as u8;
            (vid_enabled << 5) | self.s.attribute_ctrl.address
        } else {
            log::error!("io read: 0x3c0: flip_flop != false");
            0
        }
    }

    fn read_attr_data(&self) -> u8 {
        match self.s.attribute_ctrl.address {
            0x00..=0x0f => {
                self.s.attribute_ctrl.palette_reg[self.s.attribute_ctrl.address as usize]
            }
            0x10 => {
                /* mode control register */
                (self.s.attribute_ctrl.mode_ctrl.graphics_alpha as u8)
                    | ((self.s.attribute_ctrl.mode_ctrl.display_type as u8) << 1)
                    | ((self.s.attribute_ctrl.mode_ctrl.enable_line_graphics as u8) << 2)
                    | ((self.s.attribute_ctrl.mode_ctrl.blink_intensity as u8) << 3)
                    | ((self.s.attribute_ctrl.mode_ctrl.pixel_panning_compat as u8) << 5)
                    | ((self.s.attribute_ctrl.mode_ctrl.pixel_clock_select as u8) << 6)
                    | ((self.s.attribute_ctrl.mode_ctrl.internal_palette_size as u8) << 7)
            }
            0x11 => self.s.attribute_ctrl.overscan_color,
            0x12 => self.s.attribute_ctrl.color_plane_enable,
            0x13 => self.s.attribute_ctrl.horiz_pel_panning,
            0x14 => self.s.attribute_ctrl.color_select,
            _ => {
                log::info!(
                    "io read: 0x3c1: unknown register 0x{:02X}",
                    self.s.attribute_ctrl.address
                );
                0
            }
        }
    }

    fn read_sequencer_data(&self) -> u8 {
        /* Sequencer Registers 00..04 */
        match self.s.sequencer.index {
            0 => {
                /* sequencer: reset */
                log::trace!("io read 0x3c5: sequencer reset");
                self.s.sequencer.reset1 as u8 | ((self.s.sequencer.reset2 as u8) << 1)
            }
            1 => {
                /* sequencer: clocking mode */
                log::trace!("io read 0x3c5: sequencer clocking mode");
                self.s.sequencer.reg1
            }
            2 => self.s.sequencer.map_mask,
            3 => self.s.sequencer.char_map_select,
            4 => {
                /* sequencer: memory mode register */
                ((self.s.sequencer.extended_mem as u16) << 1
                    | (self.s.sequencer.odd_even_dis as u16) << 2
                    | (self.s.sequencer.chain_four as u16) << 3) as u8
            }
            _ => {
                log::debug!("io read 0x3c5: index {} unhandled", self.s.sequencer.index);
                0
            }
        }
    }

    fn read_pel_data(&mut self) -> u8 {
        /* PEL Data Register, colors 00..FF */
        if self.s.pel.dac_state == 0x03 {
            let retval = match self.s.pel.read_data_cycle {
                0 => self.s.pel.data[self.s.pel.read_data_register as usize].red,
                1 => self.s.pel.data[self.s.pel.read_data_register as usize].green,
                2 => self.s.pel.data[self.s.pel.read_data_register as usize].blue,
                _ => 0,
            };
            self.s.pel.read_data_cycle += 1;
            if self.s.pel.read_data_cycle >= 3 {
                self.s.pel.read_data_cycle = 0;
                self.s.pel.read_data_register = self.s.pel.read_data_register.wrapping_add(1);
            }
            retval
        } else {
            0x3f
        }
    }

    fn read_misc_output(&self) -> u8 {
        /* Miscellaneous Output Register (0x3CC) */
        (self.s.misc_output.color_emulation as u8)
            | ((self.s.misc_output.enable_ram as u8) << 1)
            | ((self.s.misc_output.clock_select & 0x03) << 2)
            | ((self.s.misc_output.select_high_bank as u8) << 5)
            | ((self.s.misc_output.horiz_sync_pol as u8) << 6)
            | ((self.s.misc_output.vert_sync_pol as u8) << 7)
    }

    fn read_graphics_ctrl_data(&self) -> u8 {
        /* Graphics Controller Registers 00..08 */
        match self.s.graphics_ctrl.index {
            0 => self.s.graphics_ctrl.set_reset,        /* Set/Reset */
            1 => self.s.graphics_ctrl.enable_set_reset, /* Enable Set/Reset */
            2 => self.s.graphics_ctrl.color_compare,    /* Color Compare */
            3 => {
                /* Data Rotate */
                ((self.s.graphics_ctrl.raster_op & 0x03) << 3)
                    | (self.s.graphics_ctrl.data_rotate & 0x07)
            }
            4 => self.s.graphics_ctrl.read_map_select, /* Read Map Select */
            5 => {
                /* Mode */
                let retval = ((self.s.graphics_ctrl.shift_reg & 0x03) << 5)
                    | ((self.s.graphics_ctrl.odd_even as u8) << 4)
                    | (((self.s.graphics_ctrl.read_mode & 0x01) as u8) << 3)
                    | (self.s.graphics_ctrl.write_mode & 0x03);

                #[cfg(debug_assertions)]
                if self.s.graphics_ctrl.odd_even || self.s.graphics_ctrl.shift_reg != 0 {
                    log::trace!("io read 0x3cf: reg 05 = 0x{:02X}", retval);
                }
                retval
            }
            6 => {
                /* Miscellaneous */
                ((self.s.graphics_ctrl.memory_mapping & 0x03) << 2)
                    | ((self.s.graphics_ctrl.chain_odd_even as u8) << 1)
                    | (self.s.graphics_ctrl.graphics_alpha as u8)
            }
            7 => self.s.graphics_ctrl.color_dont_care, /* Color Don't Care */
            8 => self.s.graphics_ctrl.bitmask,         /* Bit Mask */
            _ => {
                log::debug!(
                    "io read: 0x3cf: index {} unhandled",
                    self.s.graphics_ctrl.index
                );
                0
            }
        }
    }

    fn read_crtc_data(&self) -> u8 {
        /* CRTC Registers (monochrome 0x3B5 | color 0x3D5) */
        if self.s.crtc.address == 0x22 {
            return self.s.graphics_ctrl.latch[self.s.graphics_ctrl.read_map_select as usize];
        }
        if self.s.crtc.address > 0x18 {
            log::trace!(
                "io read: invalid CRTC register 0x{:02X}",
                self.s.crtc.address
            );
            return 0;
        }
        self.s.crtc.reg[self.s.crtc.address as usize]
    }

    fn write_attr_ctrl(&mut self, value: u8) -> bool {
        /* Attribute Controller (0x3C0) */
        let mut needs_update = false;
        if !self.s.attribute_ctrl.flip_flop {
            /* address mode */
            let prev_video_enabled = self.s.attribute_ctrl.video_enabled;
            self.s.attribute_ctrl.video_enabled = ((value >> 5) & 0x01) != 0;
            self.s.attribute_ctrl.address = value & 0x1f;
            if self.s.attribute_ctrl.video_enabled && !prev_video_enabled {
                needs_update = true;
            }
        } else {
            /* data-write mode */
            let ctrl_addr = self.s.attribute_ctrl.address as usize;
            match ctrl_addr {
                0x00..=0x0f => {
                    if value != self.s.attribute_ctrl.palette_reg[ctrl_addr] {
                        self.s.attribute_ctrl.palette_reg[ctrl_addr] = value;
                        self.palette_dirty = true;
                        needs_update = true;
                    }
                }
                0x10 => {
                    // mode control register
                    let prev_line_graphics = self.s.attribute_ctrl.mode_ctrl.enable_line_graphics;
                    let prev_int_pal_size = self.s.attribute_ctrl.mode_ctrl.internal_palette_size;
                    self.s.attribute_ctrl.mode_ctrl.graphics_alpha = (value & 0x01) != 0;
                    self.s.attribute_ctrl.mode_ctrl.display_type = ((value >> 1) & 0x01) != 0;
                    self.s.attribute_ctrl.mode_ctrl.enable_line_graphics =
                        ((value >> 2) & 0x01) != 0;
                    self.s.attribute_ctrl.mode_ctrl.blink_intensity = ((value >> 3) & 0x01) != 0;
                    self.s.attribute_ctrl.mode_ctrl.pixel_panning_compat =
                        ((value >> 5) & 0x01) != 0;
                    self.s.attribute_ctrl.mode_ctrl.pixel_clock_select = ((value >> 6) & 0x01) != 0;
                    self.s.attribute_ctrl.mode_ctrl.internal_palette_size =
                        ((value >> 7) & 0x01) != 0;
                    if (((value >> 2) & 0x01) != 0) != prev_line_graphics {
                        self.s.vga_mem_updated |= 4;
                    }
                    if (((value >> 7) & 0x01) != 0) != prev_int_pal_size {
                        self.palette_dirty = true;
                        needs_update = true;
                    }
                }
                0x11 => {
                    // Overscan Color Register
                    self.s.attribute_ctrl.overscan_color = value & 0x3f;
                }
                0x12 => {
                    // Color Plane Enable Register
                    self.s.attribute_ctrl.color_plane_enable = value & 0x0f;
                    needs_update = true;
                }
                0x13 => {
                    // Horizontal Pixel Panning Register
                    self.s.attribute_ctrl.horiz_pel_panning = value & 0x0f;
                    needs_update = true;
                }
                0x14 => {
                    // Color Select Register
                    self.s.attribute_ctrl.color_select = value & 0x0f;
                    self.palette_dirty = true;
                    needs_update = true;
                }
                _ => {
                    log::debug!(
                        "io write 0x3c0: data-write mode 0x{:02X}",
                        self.s.attribute_ctrl.address
                    );
                }
            }
        }
        self.s.attribute_ctrl.flip_flop = !self.s.attribute_ctrl.flip_flop;
        needs_update
    }

    fn write_misc_output(&mut self, value: u8) {
        // Miscellaneous Output Register (0x3C2)
        self.s.misc_output.color_emulation = (value & 0x01) != 0;
        self.s.misc_output.enable_ram = ((value >> 1) & 0x01) != 0;
        self.s.misc_output.clock_select = (value >> 2) & 0x03;
        self.s.misc_output.select_high_bank = ((value >> 5) & 0x01) != 0;
        self.s.misc_output.horiz_sync_pol = ((value >> 6) & 0x01) != 0;
        self.s.misc_output.vert_sync_pol = ((value >> 7) & 0x01) != 0;
        self.calculate_retrace_timing();
    }

    fn write_sequencer_index(&mut self, value: u8) {
        /* Sequencer Index Register (0x3C4) */
        #[cfg(debug_assertions)]
        if value > 4 {
            log::debug!("io write 3c4: value > 4");
        }
        self.s.sequencer.index = value;
    }

    fn write_sequencer_data(&mut self, value: u8) -> bool {
        /* Sequencer Registers 00..04 (0x3C5) */
        let mut needs_update = false;
        match self.s.sequencer.index {
            0 => {
                /* sequencer: reset */
                if self.s.sequencer.reset1 && ((value & 0x01) == 0) {
                    self.s.sequencer.char_map_select = 0;
                    self.s.charmap_address1 = 0;
                    self.s.charmap_address2 = 0;
                    self.s.vga_mem_updated |= 4;
                }
                self.s.sequencer.reset1 = (value & 0x01) != 0;
                self.s.sequencer.reset2 = ((value >> 1) & 0x01) != 0;
            }
            1 => {
                /* sequencer: clocking mode */
                let new_reg1 = value & 0x3d;
                let changed = ((new_reg1 ^ self.s.sequencer.reg1) & 0x29) != 0;
                self.s.sequencer.reg1 = new_reg1;
                if changed {
                    self.s.x_dotclockdiv2 = (new_reg1 & 0x08) > 0;
                    self.calculate_retrace_timing();
                    needs_update = true;
                }
            }
            2 => {
                /* sequencer: map mask register */
                self.s.sequencer.map_mask = value & 0x0f;
            }
            3 => {
                /* sequencer: character map select register */
                self.s.sequencer.char_map_select = value & 0x3f;
                let mut charmap1 = value & 0x13;
                if charmap1 > 3 {
                    charmap1 = (charmap1 & 3) + 4;
                }
                let mut charmap2 = (value & 0x2C) >> 2;
                if charmap2 > 3 {
                    charmap2 = (charmap2 & 3) + 4;
                }
                if self.s.crtc.reg[0x09] > 0 {
                    self.s.charmap_address1 = CHARMAP_OFFSET[charmap1 as usize];
                    self.s.charmap_address2 = CHARMAP_OFFSET[charmap2 as usize];
                    self.s.vga_mem_updated |= 4;
                }
            }
            4 => {
                /* sequencer: memory mode register */
                self.s.sequencer.extended_mem = ((value >> 1) & 0x01) != 0;
                self.s.sequencer.odd_even_dis = ((value >> 2) & 0x01) != 0;
                self.s.sequencer.chain_four = ((value >> 3) & 0x01) != 0;
            }
            _ => {
                log::debug!(
                    "io write 0x3c5: index 0x{:02X} unhandled",
                    self.s.sequencer.index
                );
            }
        }
        needs_update
    }

    fn write_pel(&mut self, address: u32, value: u8) -> bool {
        match address {
            0x03c6 => {
                /* PEL mask */
                if value != self.s.pel.mask {
                    self.s.pel.mask = value;
                    self.palette_dirty = true;
                    return true;
                }
            }
            0x03c7 => {
                // PEL address, read mode
                self.s.pel.read_data_register = value;
                self.s.pel.read_data_cycle = 0;
                self.s.pel.dac_state = 0x03;
            }
            0x03c8 => {
                /* PEL address write mode */
                self.s.pel.write_data_register = value;
                self.s.pel.write_data_cycle = 0;
                self.s.pel.dac_state = 0x00;
            }
            0x03c9 => {
                /* PEL Data Register, colors 00..FF (6-bit DAC values) */
                let idx = self.s.pel.write_data_register as usize;
                let v = value & 0x3f;
                match self.s.pel.write_data_cycle {
                    0 => self.s.pel.data[idx].red = v,
                    1 => self.s.pel.data[idx].green = v,
                    2 => {
                        self.s.pel.data[idx].blue = v;
                        self.palette_dirty = true;
                    }
                    _ => {}
                }
                self.s.pel.write_data_cycle += 1;
                if self.s.pel.write_data_cycle >= 3 {
                    self.s.pel.write_data_cycle = 0;
                    self.s.pel.write_data_register = self.s.pel.write_data_register.wrapping_add(1);
                }
            }
            _ => {}
        }
        false
    }

    fn write_graphics_ctrl_index(&mut self, value: u8) {
        /* Graphics Controller Index Register (0x3CE) */
        #[cfg(debug_assertions)]
        if value > 0x08 {
            log::debug!("io write: 0x3ce: value > 8");
        }
        self.s.graphics_ctrl.index = value;
    }

    fn write_graphics_ctrl_data(&mut self, value: u8) -> bool {
        /* Graphics Controller Registers 00..08 (0x3CF) */
        let mut needs_update = false;
        match self.s.graphics_ctrl.index {
            0 => self.s.graphics_ctrl.set_reset = value & 0x0f, /* Set/Reset */
            1 => self.s.graphics_ctrl.enable_set_reset = value & 0x0f, /* Enable Set/Reset */
            2 => self.s.graphics_ctrl.color_compare = value & 0x0f, /* Color Compare */
            3 => {
                /* Data Rotate */
                self.s.graphics_ctrl.data_rotate = value & 0x07;
                self.s.graphics_ctrl.raster_op = (value >> 3) & 0x03;
            }
            4 => self.s.graphics_ctrl.read_map_select = value & 0x03, /* Read Map Select */
            5 => {
                /* Mode */
                self.s.graphics_ctrl.write_mode = value & 0x03;
                self.s.graphics_ctrl.read_mode = ((value >> 3) & 0x01) as u32;
                self.s.graphics_ctrl.odd_even = ((value >> 4) & 0x01) != 0;
                self.s.graphics_ctrl.shift_reg = (value >> 5) & 0x03;
                #[cfg(debug_assertions)]
                {
                    if self.s.graphics_ctrl.odd_even {
                        log::debug!("io write: 0x3cf: mode reg: value = 0x{:02X}", value);
                    }
                    if self.s.graphics_ctrl.shift_reg != 0 {
                        log::debug!("io write: 0x3cf: mode reg: value = 0x{:02X}", value);
                    }
                }
            }
            6 => {
                /* Miscellaneous */
                let prev_graphics_alpha = self.s.graphics_ctrl.graphics_alpha;
                let prev_memory_mapping = self.s.graphics_ctrl.memory_mapping;
                self.s.graphics_ctrl.graphics_alpha = (value & 0x01) != 0;
                self.s.graphics_ctrl.chain_odd_even = ((value >> 1) & 0x01) != 0;
                self.s.graphics_ctrl.memory_mapping = (value >> 2) & 0x03;
                if prev_memory_mapping != self.s.graphics_ctrl.memory_mapping {
                    needs_update = true;
                }
                if prev_graphics_alpha != self.s.graphics_ctrl.graphics_alpha {
                    needs_update = true;
                    self.s.text_buffer_update = true;
                    self.s.last_xres = 0;
                    self.s.last_yres = 0;
                }
            }
            7 => self.s.graphics_ctrl.color_dont_care = value & 0x0f, /* Color Don't Care */
            8 => self.s.graphics_ctrl.bitmask = value,                /* Bit Mask */
            _ => {
                log::debug!(
                    "io write: 0x3cf: index {} unhandled",
                    self.s.graphics_ctrl.index
                );
            }
        }
        needs_update
    }

    fn write_crtc_index(&mut self, value: u8) {
        /* CRTC Index Register (monochrome 0x3B4 | color 0x3D4) */
        self.s.crtc.address = value & 0x3f;
        #[cfg(debug_assertions)]
        if self.s.crtc.address > self.s.crtc.max_reg {
            log::debug!(
                "write: invalid CRTC register 0x{:02X} selected",
                self.s.crtc.address
            );
        }
    }

    fn write_crtc_data(&mut self, value: u8) -> bool {
        /* CRTC Registers (monochrome 0x3B5 | color 0x3D5) */
        let crtc_addr = self.s.crtc.address as usize;
        if crtc_addr > 0x18 {
            log::debug!(
                "write: invalid CRTC register 0x{:02X} ignored",
                self.s.crtc.address
            );
            return false;
        }
        if self.s.crtc.write_protect && (self.s.crtc.address < 0x08) {
            if self.s.crtc.address == 0x07 {
                self.s.crtc.reg[crtc_addr] &= !0x10;
                self.s.crtc.reg[crtc_addr] |= value & 0x10;
                self.s.line_compare &= 0x2ff;
                if (self.s.crtc.reg[0x07] & 0x10) != 0 {
                    self.s.line_compare |= 0x100;
                }
                return true;
            }
            return false;
        }
        if value == self.s.crtc.reg[crtc_addr] {
            return false;
        }

        let mut needs_update = false;
        self.s.crtc.reg[crtc_addr] = value;
        match crtc_addr {
            0x00 | 0x02 | 0x03 | 0x05 | 0x06 | 0x10 | 0x15 => {
                if (self.s.crtc.reg[0x03] & 0x60) > 0 {
                    log::error!("CRTC: display enable skew not supported");
                }
                self.calculate_retrace_timing();
            }
            0x01 => {
                // Horizontal Display End
                needs_update = true;
            }
            0x07 => {
                self.s.vertical_display_end &= 0xff;
                if (self.s.crtc.reg[0x07] & 0x02) != 0 {
                    self.s.vertical_display_end |= 0x100;
                }
                if (self.s.crtc.reg[0x07] & 0x40) != 0 {
                    self.s.vertical_display_end |= 0x200;
                }
                self.s.line_compare &= 0x2ff;
                if (self.s.crtc.reg[0x07] & 0x10) != 0 {
                    self.s.line_compare |= 0x100;
                }
                self.calculate_retrace_timing();
                needs_update = true;
            }
            0x08 => {
                // Vertical pel panning change
                if self.s.graphics_ctrl.graphics_alpha && ((self.s.crtc.reg[0x08] & 0x1f) > 0) {
                    log::error!("CRTC: vertical pel panning in graphics mode not supported");
                }
                if (self.s.crtc.reg[0x08] & 0x60) > 0 {
                    log::error!("CRTC: byte panning not implemented yet");
                }
                needs_update = true;
            }
            0x09 => {
                self.s.y_doublescan = (value & 0x9f) > 0;
                self.s.line_compare &= 0x1ff;
                if (self.s.crtc.reg[0x09] & 0x40) != 0 {
                    self.s.line_compare |= 0x200;
                }
                self.s.vga_mem_updated |= 4;
                needs_update = true;
            }
            0x0A | 0x0B | 0x0E | 0x0F => {
                // Cursor size / location change
                self.s.vga_mem_updated |= 1;
            }
            0x0C | 0x0D => {} // Start address change handled in vertical_timer()
            0x11 => {
                self.s.crtc.write_protect = (self.s.crtc.reg[0x11] & 0x80) > 0;
                self.calculate_retrace_timing();
            }
            0x12 => {
                self.s.vertical_display_end &= 0x300;
                self.s.vertical_display_end |= self.s.crtc.reg[0x12] as u16;
                self.calculate_retrace_timing();
                needs_update = true;
            }
            0x13 | 0x14 | 0x17 => {
                // Line offset change
                self.s.line_offset = (self.s.crtc.reg[0x13] as u16) << 1;
                if (self.s.crtc.reg[0x14] & 0x40) != 0 {
                    self.s.line_offset <<= 2;
                } else if (self.s.crtc.reg[0x17] & 0x40) == 0 {
                    self.s.line_offset <<= 1;
                }
                needs_update = true;
            }
            0x18 => {
                self.s.line_compare &= 0x300;
                self.s.line_compare |= self.s.crtc.reg[0x18] as u16;
                needs_update = true;
            }
            _ => {}
        }
        needs_update
    }
}
