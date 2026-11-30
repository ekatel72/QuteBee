// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/cpu/cpu.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use super::cpu_state::{
    Cpu, REG_AH, REG_AL, REG_AX, REG_BH, REG_BL, REG_BP, REG_BX, REG_CH, REG_CL, REG_CS, REG_CX,
    REG_DH, REG_DI, REG_DL, REG_DX, REG_SI, REG_SP, REG_SS, REP_C, REP_E, REP_NC, REP_NE, REP_NONE,
};
use crate::machine::{
    cpu::{TimingType, CYCLES_V30},
    data_bus::DataBus,
    modules::disk::bios_disk_hle,
};

pub const BYTE_REG_TABLE: [u8; 8] = [
    REG_AL as u8,
    REG_CL as u8,
    REG_DL as u8,
    REG_BL as u8,
    REG_AH as u8,
    REG_CH as u8,
    REG_DH as u8,
    REG_BH as u8,
];

const PARITY: [u8; 0x100] = [
    1, 0, 0, 1, 0, 1, 1, 0, 0, 1, 1, 0, 1, 0, 0, 1, 0, 1, 1, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0, 1, 1, 0,
    0, 1, 1, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0, 1, 1, 0, 1, 0, 0, 1, 0, 1, 1, 0, 0, 1, 1, 0, 1, 0, 0, 1,
    0, 1, 1, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0, 1, 1, 0, 1, 0, 0, 1, 0, 1, 1, 0, 0, 1, 1, 0, 1, 0, 0, 1,
    1, 0, 0, 1, 0, 1, 1, 0, 0, 1, 1, 0, 1, 0, 0, 1, 0, 1, 1, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0, 1, 1, 0,
    0, 1, 1, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0, 1, 1, 0, 1, 0, 0, 1, 0, 1, 1, 0, 0, 1, 1, 0, 1, 0, 0, 1,
    1, 0, 0, 1, 0, 1, 1, 0, 0, 1, 1, 0, 1, 0, 0, 1, 0, 1, 1, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0, 1, 1, 0,
    1, 0, 0, 1, 0, 1, 1, 0, 0, 1, 1, 0, 1, 0, 0, 1, 0, 1, 1, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0, 1, 1, 0,
    0, 1, 1, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0, 1, 1, 0, 1, 0, 0, 1, 0, 1, 1, 0, 0, 1, 1, 0, 1, 0, 0, 1,
];

const INTCALL_CYCLES: u64 = 50;

impl Cpu {
    pub(crate) fn mod_reg_rm(&mut self, data_bus: &mut DataBus) {
        let addr_byte = data_bus.read_segment_u8(self.seg_regs[REG_CS], self.ip);
        self.step_ip(1);
        self.mode = addr_byte >> 6;
        self.reg = (addr_byte >> 3) & 7;
        self.rm = addr_byte & 7;
        match self.mode {
            0 => {
                if self.rm == 6 {
                    self.disp_16 = data_bus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
                    self.step_ip(2);
                }
                if ((self.rm == 2) || (self.rm == 3)) && !self.seg_override {
                    self.use_seg = self.seg_regs[REG_SS];
                }
            }
            1 => {
                self.disp_16 =
                    Self::sign_ext(data_bus.read_segment_u8(self.seg_regs[REG_CS], self.ip)) as u16;
                self.step_ip(1);
                if ((self.rm == 2) || (self.rm == 3) || (self.rm == 6)) && !self.seg_override {
                    self.use_seg = self.seg_regs[REG_SS];
                }
            }
            2 => {
                self.disp_16 = data_bus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
                self.step_ip(2);
                if ((self.rm == 2) || (self.rm == 3) || (self.rm == 6)) && !self.seg_override {
                    self.use_seg = self.seg_regs[REG_SS];
                }
            }
            _ => {
                self.disp_16 = 0;
            }
        }
    }

    pub(crate) fn int_call(&mut self, data_bus: &mut DataBus, int_num: u8) {
        self.add_cycles(INTCALL_CYCLES);
        /* For PC-98 mode implementation, since it must pass through the physical BIOS's IVT,
        the following XT HLE hooks will be branched (or routed) based on the machine type */
        match int_num {
            0x13 => {
                bios_disk_hle::handle_int_13h(self, data_bus);
                return;
            }
            0x19 => {
                bios_disk_hle::handle_int_19h(self, data_bus);
                return;
            }
            _ => {}
        }
        self.push(data_bus, self.build_flags_word());
        self.push(data_bus, self.seg_regs(REG_CS));
        self.push(data_bus, self.ip());
        let addr = (int_num as u16).wrapping_mul(4).wrapping_add(2);
        let cs = data_bus.read_segment_u16(0, addr);
        self.set_seg_regs(REG_CS, cs);
        let ip = data_bus.read_segment_u16(0, (int_num as u16).wrapping_mul(4));
        self.set_ip(ip);
        self.set_ifl(0);
        self.set_tf(0);
        self.md = 1; // V30: interrupt always enters Native V30 mode
    }

    pub(crate) fn push(&mut self, data_bus: &mut DataBus, push_val: u16) {
        self.regs[REG_SP] = self.regs[REG_SP].wrapping_sub(2);
        let addr32 = ((self.seg_regs[REG_SS] as u32) << 4).wrapping_add(self.regs[REG_SP] as u32);
        data_bus.write16(addr32, push_val);
    }

    pub(crate) fn pop(&mut self, data_bus: &mut DataBus) -> u16 {
        let temp_val: u16 = data_bus
            .read16(((self.seg_regs[REG_SS] as u32) << 4).wrapping_add(self.regs[REG_SP] as u32));
        self.regs[REG_SP] = self.regs[REG_SP].wrapping_add(2);
        temp_val
    }

    pub(super) fn read_rm_8(&mut self, data_bus: &mut DataBus, rm_val: u8) -> u8 {
        if self.mode < 3 {
            self.calculate_effective_address(rm_val);
            return data_bus.read8(self.ea);
        }
        self.reg8(BYTE_REG_TABLE[rm_val as usize] as usize)
    }

    pub(super) fn calculate_effective_address(&mut self, rm_val: u8) {
        let mut temp_ea: u32 = 0;
        let disp16 = self.disp_16 as u32;
        let mode = self.mode;
        match mode {
            0 => match rm_val {
                0 => {
                    let bx = self.regs[REG_BX] as u32;
                    let si = self.regs[REG_SI] as u32;
                    temp_ea = bx + si;
                }
                1 => {
                    let bx = self.regs[REG_BX] as u32;
                    let di = self.regs[REG_DI] as u32;
                    temp_ea = bx + di;
                }
                2 => {
                    let bp = self.regs[REG_BP] as u32;
                    let si = self.regs[REG_SI] as u32;
                    temp_ea = bp + si;
                }
                3 => {
                    let bp = self.regs[REG_BP] as u32;
                    let di = self.regs[REG_DI] as u32;
                    temp_ea = bp + di;
                }
                4 => temp_ea = self.regs[REG_SI] as u32,
                5 => temp_ea = self.regs[REG_DI] as u32,
                6 => temp_ea = disp16,
                7 => temp_ea = self.regs[REG_BX] as u32,
                _ => {}
            },
            1 | 2 => match rm_val {
                0 => {
                    let bx = self.regs[REG_BX] as u32;
                    let si = self.regs[REG_SI] as u32;
                    temp_ea = bx + si + disp16;
                }
                1 => {
                    let bx = self.regs[REG_BX] as u32;
                    let di = self.regs[REG_DI] as u32;
                    temp_ea = bx + di + disp16;
                }
                2 => {
                    let bp = self.regs[REG_BP] as u32;
                    let si = self.regs[REG_SI] as u32;
                    temp_ea = bp + si + disp16;
                }
                3 => {
                    let bp = self.regs[REG_BP] as u32;
                    let di = self.regs[REG_DI] as u32;
                    temp_ea = bp + di + disp16;
                }
                4 => temp_ea = self.regs[REG_SI] as u32 + disp16,
                5 => temp_ea = self.regs[REG_DI] as u32 + disp16,
                6 => temp_ea = self.regs[REG_BP] as u32 + disp16,
                7 => temp_ea = self.regs[REG_BX] as u32 + disp16,
                _ => {}
            },
            _ => {}
        }

        let useseg = self.use_seg as u32;
        self.ea = (temp_ea & 0xFFFF) + (useseg << 4);
    }

    pub(super) fn flag_add8(&mut self, v1: u8, v2: u8) {
        /* v1 = destination operand, v2 = source operand */
        let dst = v1 as u16 + v2 as u16;
        self.flag_szp8(dst as u8);
        self.cf = ((dst & 0xFF00) != 0) as u8;
        self.of = (((dst ^ v1 as u16) & (dst ^ v2 as u16) & 0x80) == 0x80) as u8;
        self.af = (((v1 as u16 ^ v2 as u16 ^ dst) & 0x10) == 0x10) as u8;
    }

    #[inline]
    pub(super) fn flag_szp8(&mut self, value: u8) {
        self.zf = (value == 0) as u8; /* set or clear zero flag */
        self.sf = ((value & 0x80) != 0) as u8; /* set or clear sign flag */
        self.pf = PARITY[value as usize]; /* retrieve parity state from lookup table */
    }

    pub(super) fn write_rm_8(&mut self, data_bus: &mut DataBus, rm_val: u8, value: u8) {
        if self.mode < 3 {
            self.calculate_effective_address(rm_val);
            data_bus.write8(self.ea, value);
        } else {
            self.set_reg8(BYTE_REG_TABLE[rm_val as usize] as usize, value);
        }
    }

    pub(super) fn flag_add16(&mut self, v1: u16, v2: u16) {
        /* v1 = destination operand, v2 = source operand */
        let dst = v1 as u32 + v2 as u32;
        self.flag_szp16(dst as u16);
        self.cf = ((dst & 0xFFFF0000) != 0) as u8;
        self.of = (((dst ^ v1 as u32) & (dst ^ v2 as u32) & 0x8000) == 0x8000) as u8;
        self.af = (((v1 as u32 ^ v2 as u32 ^ dst) & 0x10) == 0x10) as u8;
    }

    #[inline]
    pub(super) fn flag_szp16(&mut self, value: u16) {
        self.zf = (value == 0) as u8; /* set or clear zero flag */
        self.sf = ((value & 0x8000) != 0) as u8; /* set or clear sign flag */
        self.pf = PARITY[(value & 255) as usize]; /* retrieve parity state from lookup table */
    }

    pub(super) fn write_rm_16(&mut self, data_bus: &mut DataBus, rm_val: u8, value: u16) {
        if self.mode < 3 {
            self.calculate_effective_address(rm_val);
            data_bus.write16(self.ea, value);
        } else {
            self.regs[rm_val as usize] = value;
        }
    }

    pub(super) fn read_rm_16(&mut self, data_bus: &mut DataBus, rm_val: u8) -> u16 {
        if self.mode < 3 {
            self.calculate_effective_address(rm_val);
            return data_bus.read16(self.ea);
        }
        self.regs[rm_val as usize]
    }

    #[inline]
    pub(super) fn modrm_reg_16(&self, reg_id: u8) -> u16 {
        self.regs[reg_id as usize]
    }

    #[inline]
    pub(super) fn modrm_reg_8(&self, reg_id: u8) -> u8 {
        self.reg8(BYTE_REG_TABLE[reg_id as usize] as usize)
    }

    #[inline]
    pub(super) fn sign_ext(value: u8) -> i16 {
        value as i8 as i16
    }

    #[inline]
    pub(super) fn set_modrm_reg_8(&mut self, reg_id: u8, write_val: u16) {
        self.set_reg8(BYTE_REG_TABLE[reg_id as usize] as usize, write_val as u8);
    }

    #[inline]
    pub(super) fn set_modrm_reg_16(&mut self, reg_id: u8, write_val: u16) {
        self.regs[reg_id as usize] = write_val;
    }

    #[inline]
    pub(super) fn flag_log8(&mut self, value: u8) {
        self.flag_szp8(value);
        self.cf = 0;
        self.of = 0; /* bitwise logic ops always clear carry and overflow */
    }

    #[inline]
    pub(super) fn flag_log16(&mut self, value: u16) {
        self.flag_szp16(value);
        self.cf = 0;
        self.of = 0; /* bitwise logic ops always clear carry and overflow */
    }

    #[inline]
    pub(super) fn flag_adc8(&mut self, v1: u8, v2: u8, v3: u8) {
        /* v1 = destination operand, v2 = source operand, v3 = carry flag */
        let dst: u16 = v1 as u16 + v2 as u16 + v3 as u16;
        self.flag_szp8(dst as u8);
        self.of = (((dst ^ v1 as u16) & (dst ^ v2 as u16) & 0x80) == 0x80) as u8; /* set or clear overflow flag */
        self.cf = ((dst & 0xFF00) != 0) as u8; /* set or clear carry flag */
        self.af = (((v1 as u16 ^ v2 as u16 ^ dst) & 0x10) == 0x10) as u8; /* set or clear auxilliary flag */
    }

    #[inline]
    pub(super) fn flag_adc16(&mut self, v1: u16, v2: u16, v3: u16) {
        let dst: u32 = v1 as u32 + v2 as u32 + v3 as u32;
        self.flag_szp16(dst as u16);
        self.of = ((((dst ^ v1 as u32) & (dst ^ v2 as u32)) & 0x8000) == 0x8000) as u8;
        self.cf = ((dst & 0xFFFF0000) != 0) as u8;
        self.af = (((v1 as u32 ^ v2 as u32 ^ dst) & 0x10) == 0x10) as u8;
    }

    pub(super) fn flag_sbb8(&mut self, v1: u8, v2: u8, v3: u8) {
        /* v1 = destination operand, v2 = source operand, v3 = carry flag */
        let sub = v2 as u16 + v3 as u16;
        let dst = (v1 as u16).wrapping_sub(sub);
        self.flag_szp8(dst as u8);
        self.cf = ((dst & 0xFF00) != 0) as u8;
        self.of = (((dst ^ v1 as u16) & (v1 as u16 ^ v2 as u16) & 0x80) != 0) as u8;
        self.af = ((v1 & 0x0F) < (v2 & 0x0F) + v3) as u8;
    }

    pub(super) fn flag_sbb16(&mut self, v1: u16, v2: u16, v3: u16) {
        /* v1 = destination operand, v2 = source operand, v3 = carry flag */
        let sub = v2 as u32 + v3 as u32;
        let dst = (v1 as u32).wrapping_sub(sub);
        self.flag_szp16(dst as u16);
        self.cf = ((dst & 0xFFFF0000) != 0) as u8;
        self.of = (((dst ^ v1 as u32) & (v1 as u32 ^ v2 as u32) & 0x8000) != 0) as u8;
        self.af = ((v1 & 0x0F) < (v2 & 0x0F) + v3) as u8;
    }

    pub(super) fn flag_sub8(&mut self, v1: u8, v2: u8) {
        /* v1 = destination operand, v2 = source operand */
        let dst = (v1 as u16).wrapping_sub(v2 as u16);
        self.flag_szp8(dst as u8);
        self.cf = ((dst & 0xFF00) != 0) as u8;
        self.of = (((dst ^ v1 as u16) & (v1 as u16 ^ v2 as u16) & 0x80) == 0x80) as u8;
        self.af = (((v1 as u16 ^ v2 as u16 ^ dst) & 0x10) == 0x10) as u8;
    }

    pub(super) fn flag_sub16(&mut self, v1: u16, v2: u16) {
        /* v1 = destination operand, v2 = source operand */
        let dst = (v1 as u32).wrapping_sub(v2 as u32);
        self.flag_szp16(dst as u16);
        self.cf = ((dst & 0xFFFF0000) != 0) as u8;
        self.of = (((dst ^ v1 as u32) & (v1 as u32 ^ v2 as u32) & 0x8000) == 0x8000) as u8;
        self.af = (((v1 as u32 ^ v2 as u32 ^ dst) & 0x10) == 0x10) as u8;
    }

    pub(super) fn op_group2_16(&mut self, val: u16, count: u8) -> u16 {
        if count == 0 {
            return val;
        }
        let mut s: u32 = val as u32;
        let mut old_cf: u32;
        let mut msb: u32;

        match self.reg {
            0 => {
                /* ROL r/m16 */
                for _ in 0..count {
                    self.cf = ((s & 0x8000) != 0) as u8;
                    s = ((s << 1) | (self.cf as u32)) & 0xFFFF;
                }
                if count == 1 {
                    self.of = (self.cf as u32 ^ ((s >> 15) & 1)) as u8;
                }
            }
            1 => {
                /* ROR r/m16 */
                for _ in 0..count {
                    self.cf = (s & 1) as u8;
                    s = (s >> 1) | ((self.cf as u32) << 15);
                }
                if count == 1 {
                    self.of = (((s >> 15) ^ ((s >> 14) & 1)) & 1) as u8;
                }
            }
            2 => {
                /* RCL r/m16 */
                for _ in 0..count {
                    old_cf = self.cf as u32;
                    self.cf = ((s & 0x8000) != 0) as u8;
                    s = ((s << 1) | old_cf) & 0xFFFF;
                }
                if count == 1 {
                    self.of = (self.cf as u32 ^ ((s >> 15) & 1)) as u8;
                }
            }
            3 => {
                /* RCR r/m16 */
                for _ in 0..count {
                    old_cf = self.cf as u32;
                    self.cf = (s & 1) as u8;
                    s = (s >> 1) | (old_cf << 15);
                }
                if count == 1 {
                    self.of = (((s >> 15) ^ ((s >> 14) & 1)) & 1) as u8;
                }
            }
            4 | 6 => {
                /* SHL / SAL r/m16 */
                for _ in 0..count {
                    self.cf = ((s & 0x8000) != 0) as u8;
                    s = (s << 1) & 0xFFFF;
                }
                if count == 1 {
                    self.of = (self.cf as u32 != ((s >> 15) & 1)) as u8;
                }
                self.flag_szp16(s as u16);
            }
            5 => {
                /* SHR r/m16 */
                if count == 1 {
                    self.of = ((s & 0x8000) != 0) as u8;
                }
                for _ in 0..count {
                    self.cf = (s & 1) as u8;
                    s >>= 1;
                }
                self.flag_szp16(s as u16);
            }
            7 => {
                /* SAR r/m16 */
                for _ in 0..count {
                    msb = s & 0x8000;
                    self.cf = (s & 1) as u8;
                    s = (s >> 1) | msb;
                }
                if count == 1 {
                    self.of = 0;
                }
                self.flag_szp16(s as u16);
            }
            _ => {}
        }
        (s & 0xFFFF) as u16
    }

    pub(super) fn op_group2_8(&mut self, val: u8, count: u8) -> u8 {
        if count == 0 {
            return val;
        }
        let mut s: u16 = val as u16;
        let mut old_cf: u16;
        let mut msb: u16;

        match self.reg {
            0 => {
                /* ROL r/m8 */
                for _ in 0..count {
                    self.cf = ((s & 0x80) != 0) as u8;
                    s = ((s << 1) | (self.cf as u16)) & 0xFF;
                }
                if count == 1 {
                    self.of = (self.cf as u16 ^ ((s >> 7) & 1)) as u8;
                }
            }
            1 => {
                /* ROR r/m8 */
                for _ in 0..count {
                    self.cf = (s & 1) as u8;
                    s = (s >> 1) | ((self.cf as u16) << 7);
                }
                if count == 1 {
                    self.of = (((s >> 7) ^ ((s >> 6) & 1)) & 1) as u8;
                }
            }
            2 => {
                /* RCL r/m8 */
                for _ in 0..count {
                    old_cf = self.cf as u16;
                    self.cf = ((s & 0x80) != 0) as u8;
                    s = ((s << 1) | old_cf) & 0xFF;
                }
                if count == 1 {
                    self.of = (self.cf as u16 ^ ((s >> 7) & 1)) as u8;
                }
            }
            3 => {
                /* RCR r/m8 */
                for _ in 0..count {
                    old_cf = self.cf as u16;
                    self.cf = (s & 1) as u8;
                    s = (s >> 1) | (old_cf << 7);
                }
                if count == 1 {
                    self.of = (((s >> 7) ^ ((s >> 6) & 1)) & 1) as u8;
                }
            }
            4 | 6 => {
                /* SHL / SAL r/m8 */
                for _ in 0..count {
                    self.cf = ((s & 0x80) != 0) as u8;
                    s = (s << 1) & 0xFF;
                }
                if count == 1 {
                    self.of = (self.cf as u16 != ((s >> 7) & 1)) as u8;
                }
                self.flag_szp8(s as u8);
            }
            5 => {
                /* SHR r/m8 */
                if count == 1 {
                    self.of = ((s & 0x80) != 0) as u8;
                }
                for _ in 0..count {
                    self.cf = (s & 1) as u8;
                    s >>= 1;
                }
                self.flag_szp8(s as u8);
            }
            7 => {
                /* SAR r/m8 */
                for _ in 0..count {
                    msb = s & 0x80;
                    self.cf = (s & 1) as u8;
                    s = (s >> 1) | msb;
                }
                if count == 1 {
                    self.of = 0;
                }
                self.flag_szp8(s as u8);
            }
            _ => {}
        }

        (s & 0xFF) as u8
    }

    pub(super) fn op_idiv_8(&mut self, data_bus: &mut DataBus, val_div: u16, divisor: u8) {
        if divisor == 0 {
            self.int_call(data_bus, 0);
            return;
        }

        let dividend = val_div as i16 as i32;
        let divisor = divisor as i8 as i32;
        let quotient = dividend / divisor;
        let remainder = dividend % divisor;
        if !(-128..=127).contains(&quotient) {
            self.int_call(data_bus, 0);
            return;
        }

        self.set_reg8(REG_AH, (remainder as i8) as u8);
        self.set_reg8(REG_AL, (quotient as i8) as u8);
    }

    pub(super) fn op_div_8(&mut self, data_bus: &mut DataBus, val_div: u16, divisor: u8) {
        if divisor == 0 {
            self.int_call(data_bus, 0);
            return;
        }

        if (val_div / divisor as u16) > 0xFF {
            self.int_call(data_bus, 0);
            return;
        }

        self.set_reg8(REG_AH, (val_div % divisor as u16) as u8);
        self.set_reg8(REG_AL, (val_div / divisor as u16) as u8);
    }

    pub(super) fn op_idiv_16(&mut self, data_bus: &mut DataBus, val_div: u32, divisor: u16) {
        if divisor == 0 {
            self.int_call(data_bus, 0);
            return;
        }

        let dividend = val_div as i32;
        let divisor = divisor as i16 as i32;
        if dividend == i32::MIN && divisor == -1 {
            self.int_call(data_bus, 0);
            return;
        }
        let quotient = dividend / divisor;
        if !(-32768..=32767).contains(&quotient) {
            self.int_call(data_bus, 0);
            return;
        }

        self.regs[REG_AX] = (quotient & 0xFFFF) as u16;
        self.regs[REG_DX] = (dividend % divisor) as u16;
    }

    pub(super) fn op_div_16(&mut self, data_bus: &mut DataBus, val_div: u32, divisor: u16) {
        if divisor == 0 {
            self.int_call(data_bus, 0);
            return;
        }

        if (val_div / divisor as u32) > 0xFFFF {
            self.int_call(data_bus, 0);
            return;
        }

        self.regs[REG_DX] = (val_div % divisor as u32) as u16;
        self.regs[REG_AX] = (val_div / divisor as u32) as u16;
    }

    pub(super) fn parse_flags_word(&mut self, y: u16) {
        let tmp = y;
        self.cf = (tmp & 1) as u8;
        self.pf = ((tmp >> 2) & 1) as u8;
        self.af = ((tmp >> 4) & 1) as u8;
        self.zf = ((tmp >> 6) & 1) as u8;
        self.sf = ((tmp >> 7) & 1) as u8;
        self.tf = ((tmp >> 8) & 1) as u8;
        self.ifl = ((tmp >> 9) & 1) as u8;
        self.df = ((tmp >> 10) & 1) as u8;
        self.of = ((tmp >> 11) & 1) as u8;
        self.md = 1;
    }

    #[inline]
    pub(super) fn seg_reg(&self, reg_id: u8) -> u16 {
        self.seg_regs[reg_id as usize]
    }

    #[inline]
    pub(super) fn set_seg_reg(&mut self, reg_id: u8, write_val: u16) {
        self.seg_regs[reg_id as usize] = write_val
    }

    #[inline]
    pub(super) fn alu_add8(&mut self, a: u8, b: u8) -> u8 {
        self.flag_add8(a, b);
        a.wrapping_add(b)
    }
    #[inline]
    pub(super) fn alu_add16(&mut self, a: u16, b: u16) -> u16 {
        self.flag_add16(a, b);
        a.wrapping_add(b)
    }
    #[inline]
    pub(super) fn alu_or8(&mut self, a: u8, b: u8) -> u8 {
        let r = a | b;
        self.flag_log8(r);
        r
    }
    #[inline]
    pub(super) fn alu_or16(&mut self, a: u16, b: u16) -> u16 {
        let r = a | b;
        self.flag_log16(r);
        r
    }
    #[inline]
    pub(super) fn alu_adc8(&mut self, a: u8, b: u8) -> u8 {
        let c = self.cf;
        self.flag_adc8(a, b, c);
        a.wrapping_add(b).wrapping_add(c)
    }
    #[inline]
    pub(super) fn alu_adc16(&mut self, a: u16, b: u16) -> u16 {
        let c = self.cf as u16;
        self.flag_adc16(a, b, c);
        a.wrapping_add(b).wrapping_add(c)
    }
    #[inline]
    pub(super) fn alu_sbb8(&mut self, a: u8, b: u8) -> u8 {
        let c = self.cf;
        self.flag_sbb8(a, b, c);
        a.wrapping_sub(b.wrapping_add(c))
    }
    #[inline]
    pub(super) fn alu_sbb16(&mut self, a: u16, b: u16) -> u16 {
        let c = self.cf as u16;
        self.flag_sbb16(a, b, c);
        a.wrapping_sub(b.wrapping_add(c))
    }
    #[inline]
    pub(super) fn alu_and8(&mut self, a: u8, b: u8) -> u8 {
        let r = a & b;
        self.flag_log8(r);
        r
    }
    #[inline]
    pub(super) fn alu_and16(&mut self, a: u16, b: u16) -> u16 {
        let r = a & b;
        self.flag_log16(r);
        r
    }
    #[inline]
    pub(super) fn alu_sub8(&mut self, a: u8, b: u8) -> u8 {
        self.flag_sub8(a, b);
        a.wrapping_sub(b)
    }
    #[inline]
    pub(super) fn alu_sub16(&mut self, a: u16, b: u16) -> u16 {
        self.flag_sub16(a, b);
        a.wrapping_sub(b)
    }
    #[inline]
    pub(super) fn alu_xor8(&mut self, a: u8, b: u8) -> u8 {
        let r = a ^ b;
        self.flag_log8(r);
        r
    }
    #[inline]
    pub(super) fn alu_xor16(&mut self, a: u16, b: u16) -> u16 {
        let r = a ^ b;
        self.flag_log16(r);
        r
    }

    #[inline]
    pub(crate) fn inc_reg16(&mut self, reg: usize) {
        let old_cf = self.cf;
        let res = self.alu_add16(self.regs[reg], 1);
        self.cf = old_cf;
        self.regs[reg] = res;
        self.add_cycles(CYCLES_V30[TimingType::IncdecR16 as usize]);
    }

    #[inline]
    pub(crate) fn dec_reg16(&mut self, reg: usize) {
        let old_cf = self.cf;
        let res = self.alu_sub16(self.regs[reg], 1);
        self.cf = old_cf;
        self.regs[reg] = res;
        self.add_cycles(CYCLES_V30[TimingType::IncdecR16 as usize]);
    }

    #[inline]
    pub(crate) fn push_reg16(&mut self, databus: &mut DataBus, reg: usize) {
        let val = if reg == REG_SP {
            // 8086/80186: PUSH SP pushes the decremented SP value
            self.regs[REG_SP].wrapping_sub(2)
        } else {
            self.regs[reg]
        };
        self.push(databus, val);
        self.add_cycles(CYCLES_V30[TimingType::PushR16 as usize]);
    }

    #[inline]
    pub(crate) fn pop_reg16(&mut self, databus: &mut DataBus, reg: usize) {
        let val = self.pop(databus);
        self.regs[reg] = val;
        self.add_cycles(CYCLES_V30[TimingType::PopR16 as usize]);
    }

    #[inline]
    pub(crate) fn xchg_ax_reg16(&mut self, reg: usize) {
        self.regs.swap(REG_AX, reg);
        self.add_cycles(CYCLES_V30[TimingType::XchgAr16 as usize]);
    }

    #[inline]
    pub(crate) fn mov_reg8_imm(&mut self, databus: &mut DataBus, reg: usize) {
        let imm = databus.read_segment_u8(self.seg_regs[REG_CS], self.ip);
        self.step_ip(1);
        self.set_reg8(reg, imm);
        self.add_cycles(CYCLES_V30[TimingType::MovRi8 as usize]);
    }

    #[inline]
    pub(crate) fn mov_reg16_imm(&mut self, databus: &mut DataBus, reg: usize) {
        let imm = databus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
        self.step_ip(2);
        self.regs[reg] = imm;
        self.add_cycles(CYCLES_V30[TimingType::MovRi16 as usize]);
    }

    #[inline]
    pub(super) fn alu_rm8_r8(&mut self, databus: &mut DataBus, op: fn(&mut Self, u8, u8) -> u8) {
        self.mod_reg_rm(databus);
        let lhs = self.read_rm_8(databus, self.rm);
        let rhs = self.modrm_reg_8(self.reg);
        let res = op(self, lhs, rhs);
        self.write_rm_8(databus, self.rm, res);
        self.add_cycles_m(
            CYCLES_V30[TimingType::AluRr8 as usize],
            CYCLES_V30[TimingType::AluMr8 as usize],
        );
    }

    #[inline]
    pub(super) fn alu_rm16_r16(
        &mut self,
        databus: &mut DataBus,
        op: fn(&mut Self, u16, u16) -> u16,
    ) {
        self.mod_reg_rm(databus);
        let lhs = self.read_rm_16(databus, self.rm);
        let rhs = self.modrm_reg_16(self.reg);
        let res = op(self, lhs, rhs);
        self.write_rm_16(databus, self.rm, res);
        self.add_cycles_m(
            CYCLES_V30[TimingType::AluRr16 as usize],
            CYCLES_V30[TimingType::AluMr16 as usize],
        );
    }

    #[inline]
    pub(super) fn alu_r8_rm8(&mut self, databus: &mut DataBus, op: fn(&mut Self, u8, u8) -> u8) {
        self.mod_reg_rm(databus);
        let lhs = self.modrm_reg_8(self.reg);
        let rhs = self.read_rm_8(databus, self.rm);
        let res = op(self, lhs, rhs);
        self.set_modrm_reg_8(self.reg, res as u16);
        self.add_cycles_m(
            CYCLES_V30[TimingType::AluRr8 as usize],
            CYCLES_V30[TimingType::AluRm8 as usize],
        );
    }

    #[inline]
    pub(super) fn alu_r16_rm16(
        &mut self,
        databus: &mut DataBus,
        op: fn(&mut Self, u16, u16) -> u16,
    ) {
        self.mod_reg_rm(databus);
        let lhs = self.modrm_reg_16(self.reg);
        let rhs = self.read_rm_16(databus, self.rm);
        let res = op(self, lhs, rhs);
        self.set_modrm_reg_16(self.reg, res);
        self.add_cycles_m(
            CYCLES_V30[TimingType::AluRr16 as usize],
            CYCLES_V30[TimingType::AluRm16 as usize],
        );
    }

    #[inline]
    pub(super) fn alu_al_imm8(&mut self, databus: &mut DataBus, op: fn(&mut Self, u8, u8) -> u8) {
        let lhs = self.reg8(REG_AL);
        let rhs = databus.read_segment_u8(self.seg_regs[REG_CS], self.ip);
        self.step_ip(1);
        let res = op(self, lhs, rhs);
        self.set_reg8(REG_AL, res);
        self.add_cycles(CYCLES_V30[TimingType::AluRi8 as usize]);
    }

    #[inline]
    pub(super) fn alu_ax_imm16(
        &mut self,
        databus: &mut DataBus,
        op: fn(&mut Self, u16, u16) -> u16,
    ) {
        let lhs = self.regs[REG_AX];
        let rhs = databus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
        self.step_ip(2);
        let res = op(self, lhs, rhs);
        self.regs[REG_AX] = res;
        self.add_cycles(CYCLES_V30[TimingType::AluRi16 as usize]);
    }

    #[inline]
    pub(super) fn add_rep_zero_cycles(&mut self, rep_base: TimingType) {
        let rem =
            CYCLES_V30[rep_base as usize].saturating_sub(CYCLES_V30[TimingType::Override as usize]);
        self.add_cycles(rem);
    }

    #[inline]
    pub(super) fn add_string_cycles(&mut self, single: TimingType, rep_count: TimingType) {
        if self.rep_type != REP_NONE {
            // Re-executing the prefix each iteration adds Override (2) cycles;
            // subtract it here so total per-iteration cycles match V30 datasheet.
            let per_iter = CYCLES_V30[rep_count as usize]
                .saturating_sub(CYCLES_V30[TimingType::Override as usize]);
            self.add_cycles(per_iter);
        } else {
            self.add_cycles(CYCLES_V30[single as usize]);
        }
    }

    #[inline]
    pub(super) fn finish_rep_step(&mut self, check_zf: bool) {
        if self.rep_type == REP_NONE {
            return;
        }
        self.regs[REG_CX] = self.regs[REG_CX].wrapping_sub(1);
        if self.regs[REG_CX] == 0 {
            return;
        }
        match self.rep_type {
            REP_E => {
                if check_zf && self.zf == 0 {
                    return;
                }
            }
            REP_NE => {
                if check_zf && self.zf != 0 {
                    return;
                }
            }
            REP_NC => {
                if self.cf != 0 {
                    return;
                }
            }
            REP_C => {
                if self.cf == 0 {
                    return;
                }
            }
            _ => return,
        }
        self.ip = self.first_ip;
    }
}
