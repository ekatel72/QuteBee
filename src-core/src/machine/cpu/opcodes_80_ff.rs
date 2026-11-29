// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/cpu/cpu.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use super::cpu_state::{
    Cpu, REG_AH, REG_AL, REG_AX, REG_BP, REG_BX, REG_CL, REG_CS, REG_CX, REG_DI, REG_DS, REG_DX,
    REG_ES, REG_SI, REG_SP, REG_SS,
};
use crate::machine::{
    cpu::{TimingType, CYCLES_80186},
    data_bus::DataBus,
};

#[allow(non_snake_case)]
impl Cpu {
    pub fn x8082(&mut self, databus: &mut DataBus) {
        /* 80/82 GRP1 Eb Ib */
        self.mod_reg_rm(databus);
        let lhs = self.read_rm_8(databus, self.rm);
        let rhs = databus.read_segment_u8(self.seg_regs[REG_CS], self.ip);
        self.step_ip(1);
        let res = match self.reg {
            0 => Some(self.alu_add8(lhs, rhs)),
            1 => Some(self.alu_or8(lhs, rhs)),
            2 => Some(self.alu_adc8(lhs, rhs)),
            3 => Some(self.alu_sbb8(lhs, rhs)),
            4 => Some(self.alu_and8(lhs, rhs)),
            5 => Some(self.alu_sub8(lhs, rhs)),
            6 => Some(self.alu_xor8(lhs, rhs)),
            7 => {
                self.flag_sub8(lhs, rhs);
                None
            }
            _ => None,
        };
        if let Some(res) = res {
            self.write_rm_8(databus, self.rm, res);
        }
        if self.mode == 0b11 {
            self.add_cycles(CYCLES_80186[TimingType::AluRi8 as usize]);
        } else if self.reg == 7 {
            self.add_cycles(CYCLES_80186[TimingType::AluMi8Ro as usize]);
        } else {
            self.add_cycles(CYCLES_80186[TimingType::AluMi8 as usize]);
        }
    }
    pub fn x81(&mut self, databus: &mut DataBus) {
        /* 81 GRP1 Ev Iv */
        self.mod_reg_rm(databus);
        let lhs = self.read_rm_16(databus, self.rm);
        let rhs = databus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
        self.step_ip(2);
        let res = match self.reg {
            0 => Some(self.alu_add16(lhs, rhs)),
            1 => Some(self.alu_or16(lhs, rhs)),
            2 => Some(self.alu_adc16(lhs, rhs)),
            3 => Some(self.alu_sbb16(lhs, rhs)),
            4 => Some(self.alu_and16(lhs, rhs)),
            5 => Some(self.alu_sub16(lhs, rhs)),
            6 => Some(self.alu_xor16(lhs, rhs)),
            7 => {
                self.flag_sub16(lhs, rhs);
                None
            }
            _ => None,
        };
        if let Some(res) = res {
            self.write_rm_16(databus, self.rm, res);
        }
        if self.mode == 0b11 {
            self.add_cycles(CYCLES_80186[TimingType::AluRi16 as usize]);
        } else if self.reg == 7 {
            self.add_cycles(CYCLES_80186[TimingType::AluMi16Ro as usize]);
        } else {
            self.add_cycles(CYCLES_80186[TimingType::AluMi16 as usize]);
        }
    }
    pub fn x83(&mut self, databus: &mut DataBus) {
        /* 83 GRP1 Ev Ib */
        self.mod_reg_rm(databus);
        let lhs = self.read_rm_16(databus, self.rm);
        let rhs = Self::sign_ext(databus.read_segment_u8(self.seg_regs[REG_CS], self.ip)) as u16;
        self.step_ip(1);
        let res = match self.reg {
            0 => Some(self.alu_add16(lhs, rhs)),
            1 => Some(self.alu_or16(lhs, rhs)),
            2 => Some(self.alu_adc16(lhs, rhs)),
            3 => Some(self.alu_sbb16(lhs, rhs)),
            4 => Some(self.alu_and16(lhs, rhs)),
            5 => Some(self.alu_sub16(lhs, rhs)),
            6 => Some(self.alu_xor16(lhs, rhs)),
            7 => {
                self.flag_sub16(lhs, rhs);
                None
            }
            _ => None,
        };
        if let Some(res) = res {
            self.write_rm_16(databus, self.rm, res);
        }
        if self.mode == 0b11 {
            self.add_cycles(CYCLES_80186[TimingType::AluR16i8 as usize]);
        } else if self.reg == 7 {
            self.add_cycles(CYCLES_80186[TimingType::AluM16i8Ro as usize]);
        } else {
            self.add_cycles(CYCLES_80186[TimingType::AluM16i8 as usize]);
        }
    }
    #[inline]
    pub fn x84(&mut self, databus: &mut DataBus) {
        /* 84 TEST Gb Eb */
        self.mod_reg_rm(databus);
        let oper1 = self.modrm_reg_8(self.reg);
        let oper2 = self.read_rm_8(databus, self.rm);
        self.flag_log8(oper1 & oper2);
        self.add_cycles_m(
            CYCLES_80186[TimingType::AluRr8 as usize],
            CYCLES_80186[TimingType::AluRm8 as usize],
        );
    }
    #[inline]
    pub fn x85(&mut self, databus: &mut DataBus) {
        /* 85 TEST Gv Ev */
        self.mod_reg_rm(databus);
        let oper1 = self.modrm_reg_16(self.reg);
        let oper2 = self.read_rm_16(databus, self.rm);
        self.flag_log16(oper1 & oper2);
        self.add_cycles_m(
            CYCLES_80186[TimingType::AluRr16 as usize],
            CYCLES_80186[TimingType::AluRm16 as usize],
        );
    }
    #[inline]
    pub fn x86(&mut self, databus: &mut DataBus) {
        /* 86 XCHG Gb Eb */
        self.mod_reg_rm(databus);
        let oper1 = self.modrm_reg_8(self.reg);
        let v = self.read_rm_8(databus, self.rm) as u16;
        self.set_modrm_reg_8(self.reg, v);
        self.write_rm_8(databus, self.rm, oper1);
        self.add_cycles_m(
            CYCLES_80186[TimingType::XchgRr8 as usize],
            CYCLES_80186[TimingType::XchgRm8 as usize],
        );
    }
    #[inline]
    pub fn x87(&mut self, databus: &mut DataBus) {
        /* 87 XCHG Gv Ev */
        self.mod_reg_rm(databus);
        let oper1 = self.modrm_reg_16(self.reg);
        let v = self.read_rm_16(databus, self.rm);
        self.set_modrm_reg_16(self.reg, v);
        self.write_rm_16(databus, self.rm, oper1);
        self.add_cycles_m(
            CYCLES_80186[TimingType::XchgRr16 as usize],
            CYCLES_80186[TimingType::XchgRm16 as usize],
        );
    }
    #[inline]
    pub fn x88(&mut self, databus: &mut DataBus) {
        /* 88 MOV Eb Gb */
        self.mod_reg_rm(databus);
        let v = self.modrm_reg_8(self.reg);
        self.write_rm_8(databus, self.rm, v);
        self.add_cycles_m(
            CYCLES_80186[TimingType::MovRr8 as usize],
            CYCLES_80186[TimingType::MovMr8 as usize],
        );
    }
    #[inline]
    pub fn x89(&mut self, databus: &mut DataBus) {
        /* 89 MOV Ev Gv */
        self.mod_reg_rm(databus);
        self.write_rm_16(databus, self.rm, self.modrm_reg_16(self.reg));
        self.add_cycles_m(
            CYCLES_80186[TimingType::MovRr16 as usize],
            CYCLES_80186[TimingType::MovMr16 as usize],
        );
    }
    #[inline]
    pub fn x8A(&mut self, databus: &mut DataBus) {
        /* 8A MOV Gb Eb */
        self.mod_reg_rm(databus);
        let v = self.read_rm_8(databus, self.rm) as u16;
        self.set_modrm_reg_8(self.reg, v);
        self.add_cycles_m(
            CYCLES_80186[TimingType::MovRr8 as usize],
            CYCLES_80186[TimingType::MovRm8 as usize],
        );
    }
    #[inline]
    pub fn x8B(&mut self, databus: &mut DataBus) {
        /* 8B MOV Gv Ev */
        self.mod_reg_rm(databus);
        let v = self.read_rm_16(databus, self.rm);
        self.set_modrm_reg_16(self.reg, v);
        self.add_cycles_m(
            CYCLES_80186[TimingType::MovRr16 as usize],
            CYCLES_80186[TimingType::MovRm16 as usize],
        );
    }
    #[inline]
    pub fn x8C(&mut self, databus: &mut DataBus) {
        /* 8C MOV Ew Sw */
        self.mod_reg_rm(databus);
        if self.reg >= 4 {
            self.raise_fault(databus, 6);
            return;
        }
        self.write_rm_16(databus, self.rm, self.seg_reg(self.reg));
        self.add_cycles_m(
            CYCLES_80186[TimingType::MovRs as usize],
            CYCLES_80186[TimingType::MovMs as usize],
        );
    }
    #[inline]
    pub fn x8D(&mut self, databus: &mut DataBus) {
        /* 8D LEA Gv M */
        self.mod_reg_rm(databus);
        self.calculate_effective_address(self.rm);
        self.set_modrm_reg_16(
            self.reg,
            (self.ea.wrapping_sub(Self::segbase(self.use_seg))) as u16,
        );
        self.add_cycles(CYCLES_80186[TimingType::Lea as usize]);
    }
    #[inline]
    pub fn x8E(&mut self, databus: &mut DataBus) {
        /* 8E MOV Sw Ew */
        self.mod_reg_rm(databus);
        if self.reg >= 4 {
            self.raise_fault(databus, 6);
            return;
        }
        let v = self.read_rm_16(databus, self.rm);
        self.set_seg_reg(self.reg, v);
        if self.reg == REG_SS as u8 {
            self.skip_intr = true;
        }
        self.add_cycles_m(
            CYCLES_80186[TimingType::MovSr as usize],
            CYCLES_80186[TimingType::MovSm as usize],
        );
    }
    #[inline]
    pub fn x8F(&mut self, databus: &mut DataBus) {
        /* 8F POP Ev */
        self.mod_reg_rm(databus);
        if self.reg != 0 {
            self.raise_fault(databus, 6);
            return;
        }
        let v = self.pop(databus);
        self.write_rm_16(databus, self.rm, v);
        self.add_cycles_m(
            CYCLES_80186[TimingType::PopR16 as usize],
            CYCLES_80186[TimingType::PopM16 as usize],
        );
    }
    #[inline]
    pub fn x90(&mut self) {
        /* 90 NOP */
        self.add_cycles(CYCLES_80186[TimingType::Nop as usize]);
    }
    #[inline]
    pub fn x98(&mut self) {
        /* 98 CBW */
        if self.reg8(REG_AL) & 0x80 == 0x80 {
            self.set_reg8(REG_AH, 0xFF);
        } else {
            self.set_reg8(REG_AH, 0);
        }
        self.add_cycles(CYCLES_80186[TimingType::Cbw as usize]);
    }
    #[inline]
    pub fn x99(&mut self) {
        /* 99 CWD */
        if self.reg8(REG_AH) & 0x80 == 0x80 {
            self.regs[REG_DX] = 0xFFFF;
        } else {
            self.regs[REG_DX] = 0;
        }
        self.add_cycles(CYCLES_80186[TimingType::Cwd as usize]);
    }
    #[inline]
    pub fn x9A(&mut self, databus: &mut DataBus) {
        /* 9A CALL Ap */
        let new_ip = databus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
        self.step_ip(2);
        let new_cs = databus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
        self.step_ip(2);
        self.push(databus, self.seg_regs[REG_CS]);
        self.push(databus, self.ip);
        self.ip = new_ip;
        self.seg_regs[REG_CS] = new_cs;
        self.add_cycles(CYCLES_80186[TimingType::CallFar as usize]);
    }
    #[inline]
    pub fn x9B(&mut self) {
        /* 9B WAIT */
        self.add_cycles(CYCLES_80186[TimingType::Wait as usize]);
    }
    #[inline]
    pub fn x9C(&mut self, databus: &mut DataBus) {
        /* 9C PUSHF */
        self.push(databus, self.build_flags_word());
        self.add_cycles(CYCLES_80186[TimingType::Pushf as usize]);
    }
    #[inline]
    pub fn x9D(&mut self, databus: &mut DataBus) {
        /* 9D POPF */
        let flags = self.pop(databus);
        self.parse_flags_word(flags);
        self.add_cycles(CYCLES_80186[TimingType::Popf as usize]);
    }
    #[inline]
    pub fn x9E(&mut self) {
        /* 9E SAHF */
        self.parse_flags_word((self.build_flags_word() & 0xFF00) | self.reg8(REG_AH) as u16);
        self.add_cycles(CYCLES_80186[TimingType::Sahf as usize]);
    }
    #[inline]
    pub fn x9F(&mut self) {
        /* 9F LAHF */
        self.set_reg8(REG_AH, (self.build_flags_word() & 0xFF) as u8);
        self.add_cycles(CYCLES_80186[TimingType::Lahf as usize]);
    }
    #[inline]
    pub fn xA0(&mut self, databus: &mut DataBus) {
        /* A0 MOV self.regs.byte_regs[regal] Ob */
        let y = databus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
        self.set_reg8(REG_AL, databus.read_segment_u8(self.use_seg, y));
        self.step_ip(2);
        self.add_cycles(CYCLES_80186[TimingType::MovAm8 as usize]);
    }
    #[inline]
    pub fn xA1(&mut self, databus: &mut DataBus) {
        /* A1 MOV self.regs[regax] Ov */
        let y = databus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
        let val = databus.read_segment_u16(self.use_seg, y);
        self.step_ip(2);
        self.regs[REG_AX] = val;
        self.add_cycles(CYCLES_80186[TimingType::MovAm16 as usize]);
    }
    #[inline]
    pub fn xA2(&mut self, databus: &mut DataBus) {
        /* A2 MOV Ob self.regs.byte_regs[regal] */
        let y = databus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
        databus.write_segment_u8(self.use_seg, y, self.reg8(REG_AL));
        self.step_ip(2);
        self.add_cycles(CYCLES_80186[TimingType::MovMa8 as usize]);
    }
    #[inline]
    pub fn xA3(&mut self, databus: &mut DataBus) {
        /* A3 MOV Ov self.regs[regax] */
        let y = databus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
        databus.write_segment_u16(self.use_seg, y, self.regs[REG_AX]);
        self.step_ip(2);
        self.add_cycles(CYCLES_80186[TimingType::MovMa16 as usize]);
    }
    pub fn xA4(&mut self, databus: &mut DataBus) {
        /* A4 MOVSB */
        if self.rep_type != 0 && (self.regs[REG_CX] == 0) {
            self.add_cycles(CYCLES_80186[TimingType::Movs8 as usize]);
            return;
        }
        let z = databus.read_segment_u8(self.use_seg, self.regs[REG_SI]);
        databus.write_segment_u8(self.seg_regs[REG_ES], self.regs[REG_DI], z);
        if self.df != 0 {
            self.regs[REG_SI] = self.regs[REG_SI].wrapping_sub(1);
            self.regs[REG_DI] = self.regs[REG_DI].wrapping_sub(1);
        } else {
            self.regs[REG_SI] = self.regs[REG_SI].wrapping_add(1);
            self.regs[REG_DI] = self.regs[REG_DI].wrapping_add(1);
        }
        self.add_cycles(CYCLES_80186[TimingType::Movs8 as usize]);
        if self.rep_type != 0 {
            self.regs[REG_CX] = self.regs[REG_CX].wrapping_sub(1);
            if self.regs[REG_CX] != 0 {
                self.ip = self.first_ip;
            }
        }
    }
    pub fn xA5(&mut self, databus: &mut DataBus) {
        /* A5 MOVSW */
        if self.rep_type != 0 && (self.regs[REG_CX] == 0) {
            self.add_cycles(CYCLES_80186[TimingType::Movs16 as usize]);
            return;
        }
        let z = databus.read_segment_u16(self.use_seg, self.regs[REG_SI]);
        databus.write_segment_u16(self.seg_regs[REG_ES], self.regs[REG_DI], z);
        if self.df != 0 {
            self.regs[REG_SI] = self.regs[REG_SI].wrapping_sub(2);
            self.regs[REG_DI] = self.regs[REG_DI].wrapping_sub(2);
        } else {
            self.regs[REG_SI] = self.regs[REG_SI].wrapping_add(2);
            self.regs[REG_DI] = self.regs[REG_DI].wrapping_add(2);
        }
        self.add_cycles(CYCLES_80186[TimingType::Movs16 as usize]);
        if self.rep_type != 0 {
            self.regs[REG_CX] = self.regs[REG_CX].wrapping_sub(1);
            if self.regs[REG_CX] != 0 {
                self.ip = self.first_ip;
            }
        }
    }
    pub fn xA6(&mut self, databus: &mut DataBus) {
        /* A6 CMPSB */
        if self.rep_type != 0 && (self.regs[REG_CX] == 0) {
            self.add_cycles(CYCLES_80186[TimingType::Cmps8 as usize]);
            return;
        }
        let oper1 = databus.read_segment_u8(self.use_seg, self.regs[REG_SI]);
        let oper2 = databus.read_segment_u8(self.seg_regs[REG_ES], self.regs[REG_DI]);
        if self.df != 0 {
            self.regs[REG_SI] = self.regs[REG_SI].wrapping_sub(1);
            self.regs[REG_DI] = self.regs[REG_DI].wrapping_sub(1);
        } else {
            self.regs[REG_SI] = self.regs[REG_SI].wrapping_add(1);
            self.regs[REG_DI] = self.regs[REG_DI].wrapping_add(1);
        }
        self.flag_sub8(oper1, oper2);
        self.add_cycles(CYCLES_80186[TimingType::Cmps8 as usize]);
        if self.rep_type != 0 {
            self.regs[REG_CX] = self.regs[REG_CX].wrapping_sub(1);
            if self.rep_type == 1 && self.zf == 0 {
                return;
            }
            if self.rep_type == 2 && self.zf != 0 {
                return;
            }
            if self.regs[REG_CX] != 0 {
                self.ip = self.first_ip;
            }
        }
    }
    pub fn xA7(&mut self, databus: &mut DataBus) {
        /* A7 CMPSW */
        if self.rep_type != 0 && (self.regs[REG_CX] == 0) {
            self.add_cycles(CYCLES_80186[TimingType::Cmps16 as usize]);
            return;
        }
        let oper1 = databus.read_segment_u16(self.use_seg, self.regs[REG_SI]);
        let oper2 = databus.read_segment_u16(self.seg_regs[REG_ES], self.regs[REG_DI]);
        if self.df != 0 {
            self.regs[REG_SI] = self.regs[REG_SI].wrapping_sub(2);
            self.regs[REG_DI] = self.regs[REG_DI].wrapping_sub(2);
        } else {
            self.regs[REG_SI] = self.regs[REG_SI].wrapping_add(2);
            self.regs[REG_DI] = self.regs[REG_DI].wrapping_add(2);
        }
        self.flag_sub16(oper1, oper2);
        self.add_cycles(CYCLES_80186[TimingType::Cmps16 as usize]);
        if self.rep_type != 0 {
            self.regs[REG_CX] = self.regs[REG_CX].wrapping_sub(1);
            if self.rep_type == 1 && self.zf == 0 {
                return;
            }
            if self.rep_type == 2 && self.zf != 0 {
                return;
            }
            if self.regs[REG_CX] != 0 {
                self.ip = self.first_ip;
            }
        }
    }
    #[inline]
    pub fn xA8(&mut self, databus: &mut DataBus) {
        /* A8 TEST self->regs.byteregs[regal] Ib */
        let oper1 = self.reg8(REG_AL);
        let oper2 = databus.read_segment_u8(self.seg_regs[REG_CS], self.ip);
        self.step_ip(1);
        self.flag_log8(oper1 & oper2);
        self.add_cycles(CYCLES_80186[TimingType::AluRi8 as usize]);
    }
    #[inline]
    pub fn xA9(&mut self, databus: &mut DataBus) {
        /* A9 TEST eAX Iv */
        let oper1 = self.regs[REG_AX];
        let oper2 = databus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
        self.step_ip(2);
        self.flag_log16(oper1 & oper2);
        self.add_cycles(CYCLES_80186[TimingType::AluRi16 as usize]);
    }
    pub fn xAA(&mut self, databus: &mut DataBus) {
        /* AA STOSB */
        if self.rep_type != 0 && (self.regs[REG_CX] == 0) {
            self.add_cycles(CYCLES_80186[TimingType::Stos8 as usize]);
            return;
        }
        databus.write_segment_u8(self.seg_regs[REG_ES], self.regs[REG_DI], self.reg8(REG_AL));
        if self.df != 0 {
            self.regs[REG_DI] = self.regs[REG_DI].wrapping_sub(1);
        } else {
            self.regs[REG_DI] = self.regs[REG_DI].wrapping_add(1);
        }
        self.add_cycles(CYCLES_80186[TimingType::Stos8 as usize]);
        if self.rep_type != 0 {
            self.regs[REG_CX] = self.regs[REG_CX].wrapping_sub(1);
            if self.regs[REG_CX] != 0 {
                self.ip = self.first_ip;
            }
        }
    }
    pub fn xAB(&mut self, databus: &mut DataBus) {
        /* AB STOSW */
        if self.rep_type != 0 && (self.regs[REG_CX] == 0) {
            self.add_cycles(CYCLES_80186[TimingType::Stos16 as usize]);
            return;
        }
        databus.write_segment_u16(self.seg_regs[REG_ES], self.regs[REG_DI], self.regs[REG_AX]);
        if self.df != 0 {
            self.regs[REG_DI] = self.regs[REG_DI].wrapping_sub(2);
        } else {
            self.regs[REG_DI] = self.regs[REG_DI].wrapping_add(2);
        }
        self.add_cycles(CYCLES_80186[TimingType::Stos16 as usize]);
        if self.rep_type != 0 {
            self.regs[REG_CX] = self.regs[REG_CX].wrapping_sub(1);
            if self.regs[REG_CX] != 0 {
                self.ip = self.first_ip;
            }
        }
    }
    pub fn xAC(&mut self, databus: &mut DataBus) {
        /* AC LODSB */
        if self.rep_type != 0 && (self.regs[REG_CX] == 0) {
            self.add_cycles(CYCLES_80186[TimingType::Lods8 as usize]);
            return;
        }
        self.set_reg8(
            REG_AL,
            databus.read_segment_u8(self.use_seg, self.regs[REG_SI]),
        );
        if self.df != 0 {
            self.regs[REG_SI] = self.regs[REG_SI].wrapping_sub(1);
        } else {
            self.regs[REG_SI] = self.regs[REG_SI].wrapping_add(1);
        }
        self.add_cycles(CYCLES_80186[TimingType::Lods8 as usize]);
        if self.rep_type != 0 {
            self.regs[REG_CX] = self.regs[REG_CX].wrapping_sub(1);
            if self.regs[REG_CX] != 0 {
                self.ip = self.first_ip;
            }
        }
    }
    pub fn xAD(&mut self, databus: &mut DataBus) {
        /* AD LODSW */
        if self.rep_type != 0 && (self.regs[REG_CX] == 0) {
            self.add_cycles(CYCLES_80186[TimingType::Lods16 as usize]);
            return;
        }
        let val = databus.read_segment_u16(self.use_seg, self.regs[REG_SI]);
        self.regs[REG_AX] = val;
        if self.df != 0 {
            self.regs[REG_SI] = self.regs[REG_SI].wrapping_sub(2);
        } else {
            self.regs[REG_SI] = self.regs[REG_SI].wrapping_add(2);
        }
        self.add_cycles(CYCLES_80186[TimingType::Lods16 as usize]);
        if self.rep_type != 0 {
            self.regs[REG_CX] = self.regs[REG_CX].wrapping_sub(1);
            if self.regs[REG_CX] != 0 {
                self.ip = self.first_ip;
            }
        }
    }
    pub fn xAE(&mut self, databus: &mut DataBus) {
        /* AE SCASB */
        if self.rep_type != 0 && (self.regs[REG_CX] == 0) {
            self.add_cycles(CYCLES_80186[TimingType::Scas8 as usize]);
            return;
        }
        let oper1 = self.reg8(REG_AL);
        let oper2 = databus.read_segment_u8(self.seg_regs[REG_ES], self.regs[REG_DI]);
        self.flag_sub8(oper1, oper2);
        if self.df != 0 {
            self.regs[REG_DI] = self.regs[REG_DI].wrapping_sub(1);
        } else {
            self.regs[REG_DI] = self.regs[REG_DI].wrapping_add(1);
        }
        self.add_cycles(CYCLES_80186[TimingType::Scas8 as usize]);
        if self.rep_type != 0 {
            self.regs[REG_CX] = self.regs[REG_CX].wrapping_sub(1);
            if self.rep_type == 1 && self.zf == 0 {
                return;
            }
            if self.rep_type == 2 && self.zf != 0 {
                return;
            }
            if self.regs[REG_CX] != 0 {
                self.ip = self.first_ip;
            }
        }
    }
    pub fn xAF(&mut self, databus: &mut DataBus) {
        /* AF SCASW */
        if self.rep_type != 0 && (self.regs[REG_CX] == 0) {
            self.add_cycles(CYCLES_80186[TimingType::Scas16 as usize]);
            return;
        }
        let oper1 = self.regs[REG_AX];
        let oper2 = databus.read_segment_u16(self.seg_regs[REG_ES], self.regs[REG_DI]);
        self.flag_sub16(oper1, oper2);
        if self.df != 0 {
            self.regs[REG_DI] = self.regs[REG_DI].wrapping_sub(2);
        } else {
            self.regs[REG_DI] = self.regs[REG_DI].wrapping_add(2);
        }
        self.add_cycles(CYCLES_80186[TimingType::Scas16 as usize]);
        if self.rep_type != 0 {
            self.regs[REG_CX] = self.regs[REG_CX].wrapping_sub(1);
            if self.rep_type == 1 && self.zf == 0 {
                return;
            }
            if self.rep_type == 2 && self.zf != 0 {
                return;
            }
            if self.regs[REG_CX] != 0 {
                self.ip = self.first_ip;
            }
        }
    }
    #[inline]
    pub fn xC0(&mut self, databus: &mut DataBus) {
        /* C0 GRP2 byte imm8 (80186+) */
        self.mod_reg_rm(databus);
        let val = self.read_rm_8(databus, self.rm);
        let imm = databus.read_segment_u8(self.seg_regs[REG_CS], self.ip);
        self.step_ip(1);
        let v = self.op_group2_8(val, imm);
        self.write_rm_8(databus, self.rm, v);
        let count = (imm & 0x1f) as u64;
        self.add_cycles_m(
            CYCLES_80186[TimingType::RotRegBase as usize],
            CYCLES_80186[TimingType::RotM8Base as usize],
        );
        self.add_cycles(CYCLES_80186[TimingType::RotRegBit as usize] * count);
    }
    #[inline]
    pub fn xC1(&mut self, databus: &mut DataBus) {
        /* C1 GRP2 word imm8 (80186+) */
        self.mod_reg_rm(databus);
        let val = self.read_rm_16(databus, self.rm);
        let imm = databus.read_segment_u8(self.seg_regs[REG_CS], self.ip);
        self.step_ip(1);
        let v = self.op_group2_16(val, imm);
        self.write_rm_16(databus, self.rm, v);
        let count = (imm & 0x1f) as u64;
        self.add_cycles_m(
            CYCLES_80186[TimingType::RotRegBase as usize],
            CYCLES_80186[TimingType::RotM16Base as usize],
        );
        self.add_cycles(CYCLES_80186[TimingType::RotRegBit as usize] * count);
    }
    #[inline]
    pub fn xC2(&mut self, databus: &mut DataBus) {
        /* C2 RET Iw */
        let pop_bytes = databus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
        self.ip = self.pop(databus);
        self.regs[REG_SP] = self.regs[REG_SP].wrapping_add(pop_bytes);
        self.add_cycles(CYCLES_80186[TimingType::RetNearImm as usize]);
    }
    #[inline]
    pub fn xC3(&mut self, databus: &mut DataBus) {
        /* C3 RET */
        let v = self.pop(databus);
        self.ip = v;
        self.add_cycles(CYCLES_80186[TimingType::RetNear as usize]);
    }
    pub fn xC4(&mut self, databus: &mut DataBus) {
        /* C4 LES Gv Mp */
        self.mod_reg_rm(databus);
        self.calculate_effective_address(self.rm);
        let v1 = databus.read8(self.ea);
        let v2 = databus.read8(self.ea.wrapping_add(1));
        self.set_modrm_reg_16(
            self.reg,
            (v2 as u16).wrapping_mul(256).wrapping_add(v1 as u16),
        );
        let v3 = databus.read8(self.ea.wrapping_add(2));
        let v4 = databus.read8(self.ea.wrapping_add(3));
        self.seg_regs[REG_ES] = (v4 as u16).wrapping_mul(256).wrapping_add(v3 as u16);
        self.add_cycles(CYCLES_80186[TimingType::LoadPtr as usize]);
    }
    pub fn xC5(&mut self, databus: &mut DataBus) {
        /* LDS Gv Mp */
        self.mod_reg_rm(databus);
        self.calculate_effective_address(self.rm);
        let v1 = databus.read8(self.ea.wrapping_add(1)) as u16;
        let v2 = databus.read8(self.ea) as u16;
        self.set_modrm_reg_16(self.reg, v1.wrapping_mul(256).wrapping_add(v2));
        let v3 = databus.read8(self.ea.wrapping_add(3)) as u16;
        let v4 = databus.read8(self.ea.wrapping_add(2)) as u16;
        self.seg_regs[REG_DS] = v3.wrapping_mul(256).wrapping_add(v4);
        self.add_cycles(CYCLES_80186[TimingType::LoadPtr as usize]);
    }
    #[inline]
    pub fn xC6(&mut self, databus: &mut DataBus) {
        /* MOV Eb Ib */
        self.mod_reg_rm(databus);
        let v = databus.read_segment_u8(self.seg_regs[REG_CS], self.ip);
        self.write_rm_8(databus, self.rm, v);
        self.step_ip(1);
        self.add_cycles_m(
            CYCLES_80186[TimingType::MovRi8 as usize],
            CYCLES_80186[TimingType::MovMi8 as usize],
        );
    }
    #[inline]
    pub fn xC7(&mut self, databus: &mut DataBus) {
        /* MOV Ev Iv */
        self.mod_reg_rm(databus);
        let v = databus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
        self.write_rm_16(databus, self.rm, v);
        self.step_ip(2);
        self.add_cycles_m(
            CYCLES_80186[TimingType::MovRi16 as usize],
            CYCLES_80186[TimingType::MovMi16 as usize],
        );
    }
    pub fn xC8(&mut self, databus: &mut DataBus) {
        /* ENTER (80186+) */
        let stack_size = databus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
        self.step_ip(2);
        let nest_level = databus.read_segment_u8(self.seg_regs[REG_CS], self.ip) & 0x1F;
        self.step_ip(1);
        let level = nest_level as u64;
        if level == 0 {
            self.add_cycles(CYCLES_80186[TimingType::Enter0 as usize]);
        } else if level == 1 {
            self.add_cycles(CYCLES_80186[TimingType::Enter1 as usize]);
        } else {
            self.add_cycles(CYCLES_80186[TimingType::EnterBase as usize]);
            self.add_cycles(CYCLES_80186[TimingType::EnterCount as usize] * level);
        }
        self.push(databus, self.regs[REG_BP]);
        let frame_temp = self.regs[REG_SP];
        if nest_level > 0 {
            for _ in 1..nest_level {
                self.regs[REG_BP] = self.regs[REG_BP].wrapping_sub(2);
                let display_ptr =
                    databus.read_segment_u16(self.seg_regs[REG_SS], self.regs[REG_BP]);
                self.push(databus, display_ptr);
            }
            self.push(databus, frame_temp);
        }
        self.regs[REG_BP] = frame_temp;
        self.regs[REG_SP] = self.regs[REG_SP].wrapping_sub(stack_size);
    }
    #[inline]
    pub fn xC9(&mut self, databus: &mut DataBus) {
        /* LEAVE (80186+) */
        self.regs[REG_SP] = self.regs[REG_BP];
        self.regs[REG_BP] = self.pop(databus);
        self.add_cycles(CYCLES_80186[TimingType::Leave as usize]);
    }
    #[inline]
    pub fn xCA(&mut self, databus: &mut DataBus) {
        /* RETF Iw */
        let pop_bytes = databus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
        self.ip = self.pop(databus);
        self.seg_regs[REG_CS] = self.pop(databus);
        self.regs[REG_SP] = self.regs[REG_SP].wrapping_add(pop_bytes);
        self.add_cycles(CYCLES_80186[TimingType::RetFarImm as usize]);
    }
    #[inline]
    pub fn xCB(&mut self, databus: &mut DataBus) {
        /* RETF */
        self.ip = self.pop(databus);
        self.seg_regs[REG_CS] = self.pop(databus);
        self.add_cycles(CYCLES_80186[TimingType::RetFar as usize]);
    }
    #[inline]
    pub fn xCC(&mut self, databus: &mut DataBus) {
        /* INT 3 */
        self.int_call(databus, 3);
        self.add_cycles(CYCLES_80186[TimingType::Int3 as usize]);
    }
    #[inline]
    pub fn xCD(&mut self, databus: &mut DataBus) {
        /* INT Ib */
        let int_num = databus.read_segment_u8(self.seg_regs[REG_CS], self.ip);
        self.step_ip(1);
        self.int_call(databus, int_num);
        self.add_cycles(CYCLES_80186[TimingType::IntImm as usize]);
    }
    #[inline]
    pub fn xCE(&mut self, databus: &mut DataBus) {
        /* INTO */
        if self.of != 0 {
            self.int_call(databus, 4);
            self.add_cycles(CYCLES_80186[TimingType::IntoT as usize]);
        } else {
            self.add_cycles(CYCLES_80186[TimingType::IntoNt as usize]);
        }
    }
    #[inline]
    pub fn xCF(&mut self, databus: &mut DataBus) {
        /* IRET */
        self.ip = self.pop(databus);
        self.seg_regs[REG_CS] = self.pop(databus);
        let v = self.pop(databus);
        self.parse_flags_word(v);
        self.add_cycles(CYCLES_80186[TimingType::Iret as usize]);
    }
    #[inline]
    pub fn xD0(&mut self, databus: &mut DataBus) {
        /* GRP2 Eb 1 */
        self.mod_reg_rm(databus);
        let val = self.read_rm_8(databus, self.rm);
        let v = self.op_group2_8(val, 1);
        self.write_rm_8(databus, self.rm, v);
        self.add_cycles_m(
            CYCLES_80186[TimingType::RotReg1 as usize],
            CYCLES_80186[TimingType::RotM8_1 as usize],
        );
    }
    #[inline]
    pub fn xD1(&mut self, databus: &mut DataBus) {
        /* GRP2 Ev 1 */
        self.mod_reg_rm(databus);
        let val = self.read_rm_16(databus, self.rm);
        let v = self.op_group2_16(val, 1);
        self.write_rm_16(databus, self.rm, v);
        self.add_cycles_m(
            CYCLES_80186[TimingType::RotReg1 as usize],
            CYCLES_80186[TimingType::RotM16_1 as usize],
        );
    }
    #[inline]
    pub fn xD2(&mut self, databus: &mut DataBus) {
        /* GRP2 Eb cpu->regs.byteregs[regcl] */
        self.mod_reg_rm(databus);
        let val = self.read_rm_8(databus, self.rm);
        let cl = self.reg8(REG_CL);
        let v = self.op_group2_8(val, cl);
        self.write_rm_8(databus, self.rm, v);
        self.add_cycles_m(
            CYCLES_80186[TimingType::RotRegBase as usize],
            CYCLES_80186[TimingType::RotM8Base as usize],
        );
        self.add_cycles(CYCLES_80186[TimingType::RotRegBit as usize] * ((cl & 0x1f) as u64));
    }
    #[inline]
    pub fn xD3(&mut self, databus: &mut DataBus) {
        /* GRP2 Ev cpu->regs.byteregs[regcl] */
        self.mod_reg_rm(databus);
        let val = self.read_rm_16(databus, self.rm);
        let cl = self.reg8(REG_CL);
        let v = self.op_group2_16(val, cl);
        self.write_rm_16(databus, self.rm, v);
        self.add_cycles_m(
            CYCLES_80186[TimingType::RotRegBase as usize],
            CYCLES_80186[TimingType::RotM16Base as usize],
        );
        self.add_cycles(CYCLES_80186[TimingType::RotRegBit as usize] * ((cl & 0x1f) as u64));
    }
    pub fn xD4(&mut self, databus: &mut DataBus) {
        /* AAM I0 */
        let base = databus.read_segment_u8(self.seg_regs[REG_CS], self.ip) as u16;
        self.step_ip(1);
        if base == 0 {
            self.raise_fault(databus, 0); /* division by zero (#DE) */
            return;
        }
        self.set_reg8(REG_AH, (self.reg8(REG_AL) as u16 / base) as u8);
        self.set_reg8(REG_AL, (self.reg8(REG_AL) as u16 % base) as u8);
        self.flag_szp8(self.reg8(REG_AL));
        self.add_cycles(CYCLES_80186[TimingType::Aam as usize]);
    }
    pub fn xD5(&mut self, databus: &mut DataBus) {
        /* AAD I0 */
        let base = databus.read_segment_u8(self.seg_regs[REG_CS], self.ip) as u16;
        self.step_ip(1);
        let v1 = self.reg8(REG_AH) as u16;
        let v2 = self.reg8(REG_AL) as u16;
        self.set_reg8(
            REG_AL,
            (v1.wrapping_mul(base).wrapping_add(v2) & 0xFF) as u8,
        );
        self.set_reg8(REG_AH, 0);
        self.flag_szp8(self.reg8(REG_AL));
        self.add_cycles(CYCLES_80186[TimingType::Aad as usize]);
    }
    #[inline]
    pub fn xD6(&mut self) {
        /* SALC */
        /* D6 XLAT on V20/V30, SALC on 8086/8088 */
        self.set_reg8(REG_AL, if self.cf == 1 { 0xFF } else { 0 });
        self.add_cycles(CYCLES_80186[TimingType::AluRr8 as usize]);
    }
    #[inline]
    pub fn xD7(&mut self, databus: &mut DataBus) {
        /* XLAT */
        let off = self.regs[REG_BX].wrapping_add(self.reg8(REG_AL) as u16);
        self.set_reg8(REG_AL, databus.read_segment_u8(self.use_seg, off));
        self.add_cycles(CYCLES_80186[TimingType::Xlat as usize]);
    }
    #[inline]
    pub fn xD8_DF(&mut self, databus: &mut DataBus) {
        /* escape to x87 FPU (unsupported) */
        self.mod_reg_rm(databus);
        self.add_cycles(CYCLES_80186[TimingType::Nop as usize]);
    }
    #[inline]
    pub fn xE0(&mut self, databus: &mut DataBus) {
        /* LOOPNZ Jb */
        let rel = Self::sign_ext(databus.read_segment_u8(self.seg_regs[REG_CS], self.ip)) as u16;
        self.step_ip(1);
        self.regs[REG_CX] = self.regs[REG_CX].wrapping_sub(1);
        if (self.regs[REG_CX] != 0) && (self.zf == 0) {
            self.ip = self.ip.wrapping_add(rel);
            self.add_cycles(CYCLES_80186[TimingType::LoopT as usize]);
        } else {
            self.add_cycles(CYCLES_80186[TimingType::LoopNt as usize]);
        }
    }
    #[inline]
    pub fn xE1(&mut self, databus: &mut DataBus) {
        /* LOOPZ Jb */
        let rel = Self::sign_ext(databus.read_segment_u8(self.seg_regs[REG_CS], self.ip)) as u16;
        self.step_ip(1);
        self.regs[REG_CX] = self.regs[REG_CX].wrapping_sub(1);
        if (self.regs[REG_CX] != 0) && (self.zf != 0) {
            self.ip = self.ip.wrapping_add(rel);
            self.add_cycles(CYCLES_80186[TimingType::LoopeT as usize]);
        } else {
            self.add_cycles(CYCLES_80186[TimingType::LoopeNt as usize]);
        }
    }
    #[inline]
    pub fn xE2(&mut self, databus: &mut DataBus) {
        /* LOOP Jb */
        let rel = Self::sign_ext(databus.read_segment_u8(self.seg_regs[REG_CS], self.ip)) as u16;
        self.step_ip(1);
        self.regs[REG_CX] = self.regs[REG_CX].wrapping_sub(1);
        if self.regs[REG_CX] != 0 {
            self.ip = self.ip.wrapping_add(rel);
            self.add_cycles(CYCLES_80186[TimingType::LoopT as usize]);
        } else {
            self.add_cycles(CYCLES_80186[TimingType::LoopNt as usize]);
        }
    }
    #[inline]
    pub fn xE3(&mut self, databus: &mut DataBus) {
        /* JCXZ Jb */
        let rel = Self::sign_ext(databus.read_segment_u8(self.seg_regs[REG_CS], self.ip)) as u16;
        self.step_ip(1);
        if self.regs[REG_CX] == 0 {
            self.ip = self.ip.wrapping_add(rel);
            self.add_cycles(CYCLES_80186[TimingType::JcxzT as usize]);
        } else {
            self.add_cycles(CYCLES_80186[TimingType::JcxzNt as usize]);
        }
    }
    #[inline]
    pub fn xE4(&mut self, databus: &mut DataBus) {
        /* IN self.regs.byte_regs[regal] Ib */
        let port = databus.read_segment_u8(self.seg_regs[REG_CS], self.ip) as u16;
        self.step_ip(1);
        self.set_reg8(REG_AL, databus.read_port_u8(port));
        self.add_cycles(CYCLES_80186[TimingType::InImm8 as usize]);
    }
    #[inline]
    pub fn xE5(&mut self, databus: &mut DataBus) {
        /* IN eAX Ib */
        let port = databus.read_segment_u8(self.seg_regs[REG_CS], self.ip) as u16;
        self.step_ip(1);
        self.regs[REG_AX] = databus.read_port_u16(port);
        self.add_cycles(CYCLES_80186[TimingType::InImm16 as usize]);
    }
    #[inline]
    pub fn xE6(&mut self, databus: &mut DataBus) {
        /* OUT Ib self.regs.byte_regs[regal] */
        let port = databus.read_segment_u8(self.seg_regs[REG_CS], self.ip) as u16;
        self.step_ip(1);
        databus.write_port_u8(port, self.reg8(REG_AL));
        self.add_cycles(CYCLES_80186[TimingType::OutImm8 as usize]);
    }
    #[inline]
    pub fn xE7(&mut self, databus: &mut DataBus) {
        /* OUT Ib eAX */
        let port = databus.read_segment_u8(self.seg_regs[REG_CS], self.ip) as u16;
        self.step_ip(1);
        databus.write_port_u16(port, self.regs[REG_AX]);
        self.add_cycles(CYCLES_80186[TimingType::OutImm16 as usize]);
    }
    #[inline]
    pub fn xE8(&mut self, databus: &mut DataBus) {
        /* CALL Jv */
        let rel = databus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
        self.step_ip(2);
        self.push(databus, self.ip);
        self.ip = self.ip.wrapping_add(rel);
        self.add_cycles(CYCLES_80186[TimingType::CallNear as usize]);
    }
    #[inline]
    pub fn xE9(&mut self, databus: &mut DataBus) {
        /* JMP Jv */
        let rel = databus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
        self.step_ip(2);
        self.ip = self.ip.wrapping_add(rel);
        self.add_cycles(CYCLES_80186[TimingType::JmpNear as usize]);
    }
    #[inline]
    pub fn xEA(&mut self, databus: &mut DataBus) {
        /* JMP Ap */
        let new_ip = databus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
        self.step_ip(2);
        let new_cs = databus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
        self.ip = new_ip;
        self.seg_regs[REG_CS] = new_cs;
        self.add_cycles(CYCLES_80186[TimingType::JmpFar as usize]);
    }
    #[inline]
    pub fn xEB(&mut self, databus: &mut DataBus) {
        /* JMP Jb */
        let rel = Self::sign_ext(databus.read_segment_u8(self.seg_regs[REG_CS], self.ip)) as u16;
        self.step_ip(1);
        self.ip = self.ip.wrapping_add(rel);
        self.add_cycles(CYCLES_80186[TimingType::JmpShort as usize]);
    }
    #[inline]
    pub fn xEC(&mut self, databus: &mut DataBus) {
        /* IN self.regs.byte_regs[regal] regdx */
        let port = self.regs[REG_DX];
        self.set_reg8(REG_AL, databus.read_port_u8(port));
        self.add_cycles(CYCLES_80186[TimingType::InDx8 as usize]);
    }
    #[inline]
    pub fn xED(&mut self, databus: &mut DataBus) {
        /* IN eAX regdx */
        let port = self.regs[REG_DX];
        self.regs[REG_AX] = databus.read_port_u16(port);
        self.add_cycles(CYCLES_80186[TimingType::InDx16 as usize]);
    }
    #[inline]
    pub fn xEE(&mut self, databus: &mut DataBus) {
        /* OUT regdx self.regs.byte_regs[regal] */
        let port = self.regs[REG_DX];
        databus.write_port_u8(port, self.reg8(REG_AL));
        self.add_cycles(CYCLES_80186[TimingType::OutDx8 as usize]);
    }
    #[inline]
    pub fn xEF(&mut self, databus: &mut DataBus) {
        /* OUT regdx eAX */
        let port = self.regs[REG_DX];
        databus.write_port_u16(port, self.regs[REG_AX]);
        self.add_cycles(CYCLES_80186[TimingType::OutDx16 as usize]);
    }
    #[inline]
    pub fn xF0(&mut self) {
        /* LOCK */
        self.add_cycles(CYCLES_80186[TimingType::Nop as usize]);
    }
    #[inline]
    pub fn xF4(&mut self) {
        /* HLT */
        self.hlt_state = true;
        self.add_cycles(CYCLES_80186[TimingType::Hlt as usize]);
    }
    #[inline]
    pub fn xF5(&mut self) {
        /* CMC */
        self.cf = if self.cf == 0 { 1 } else { 0 };
        self.add_cycles(CYCLES_80186[TimingType::FlagOps as usize]);
    }
    #[inline]
    pub fn xF6(&mut self, databus: &mut DataBus) {
        /* GRP3a Eb */
        self.mod_reg_rm(databus);
        let oper1 = self.read_rm_8(databus, self.rm);
        match self.reg {
            0 | 1 => {
                /* TEST */
                self.flag_log8(oper1 & databus.read_segment_u8(self.seg_regs[REG_CS], self.ip));
                self.ip = self.ip.wrapping_add(1);
                self.add_cycles_m(
                    CYCLES_80186[TimingType::AluRi8 as usize],
                    CYCLES_80186[TimingType::AluMi8Ro as usize],
                );
            }
            2 => {
                /* NOT */
                let res = !oper1;
                self.write_rm_8(databus, self.rm, res);
                self.add_cycles_m(
                    CYCLES_80186[TimingType::NegnotR8 as usize],
                    CYCLES_80186[TimingType::NegnotM8 as usize],
                );
            }
            3 => {
                /* NEG */
                let res = (!oper1).wrapping_add(1);
                self.flag_sub8(0, oper1);
                self.cf = if res == 0 { 0 } else { 1 };
                self.write_rm_8(databus, self.rm, res);
                self.add_cycles_m(
                    CYCLES_80186[TimingType::NegnotR8 as usize],
                    CYCLES_80186[TimingType::NegnotM8 as usize],
                );
            }
            4 => {
                /* MUL */
                let prod = oper1 as u32 * self.reg8(REG_AL) as u32;
                self.regs[REG_AX] = (prod & 0xFFFF) as u16;
                self.flag_szp8(prod as u8);
                if self.reg8(REG_AH) != 0 {
                    self.cf = 1;
                    self.of = 1;
                } else {
                    self.cf = 0;
                    self.of = 0;
                }
                self.add_cycles_m(
                    CYCLES_80186[TimingType::MulR8 as usize],
                    CYCLES_80186[TimingType::MulM8 as usize],
                );
            }
            5 => {
                /* IMUL */
                let op1 = self.reg8(REG_AL) as i8 as i16;
                let op2 = oper1 as i8 as i16;
                let prod = op1 * op2;
                let res8 = prod as i8;
                self.regs[REG_AX] = prod as u16;
                self.flag_szp8(res8 as u8);
                let overflow = prod != res8 as i16;
                self.cf = overflow as u8;
                self.of = overflow as u8;
                self.add_cycles_m(
                    CYCLES_80186[TimingType::ImulR8 as usize],
                    CYCLES_80186[TimingType::ImulM8 as usize],
                );
            }
            6 => {
                /* DIV */
                self.op_div_8(databus, self.regs[REG_AX], oper1);
                self.add_cycles_m(
                    CYCLES_80186[TimingType::DivR8 as usize],
                    CYCLES_80186[TimingType::DivM8 as usize],
                );
            }
            7 => {
                /* IDIV */
                self.op_idiv_8(databus, self.regs[REG_AX], oper1);
                self.add_cycles_m(
                    CYCLES_80186[TimingType::IdivR8 as usize],
                    CYCLES_80186[TimingType::IdivM8 as usize],
                );
            }
            _ => {}
        }
    }
    #[inline]
    pub fn xF7(&mut self, databus: &mut DataBus) {
        /* GRP3b Ev */
        self.mod_reg_rm(databus);
        let oper1 = self.read_rm_16(databus, self.rm);
        match self.reg {
            0 | 1 => {
                /* test */
                self.flag_log16(oper1 & databus.read_segment_u16(self.seg_regs[REG_CS], self.ip));
                self.ip = self.ip.wrapping_add(2);
                self.add_cycles_m(
                    CYCLES_80186[TimingType::AluRi16 as usize],
                    CYCLES_80186[TimingType::AluMi16Ro as usize],
                );
            }
            2 => {
                /* not */
                let res = !oper1;
                self.write_rm_16(databus, self.rm, res);
                self.add_cycles_m(
                    CYCLES_80186[TimingType::NegnotR16 as usize],
                    CYCLES_80186[TimingType::NegnotM16 as usize],
                );
            }
            3 => {
                /* neg */
                let res = (!oper1).wrapping_add(1);
                self.flag_sub16(0, oper1);
                self.cf = if res != 0 { 1 } else { 0 };
                self.write_rm_16(databus, self.rm, res);
                self.add_cycles_m(
                    CYCLES_80186[TimingType::NegnotR16 as usize],
                    CYCLES_80186[TimingType::NegnotM16 as usize],
                );
            }
            4 => {
                /* mul */
                let prod = oper1 as u32 * self.regs[REG_AX] as u32;
                self.regs[REG_AX] = (prod & 0xffff) as u16;
                self.regs[REG_DX] = (prod >> 16) as u16;
                self.flag_szp16(prod as u16);
                if self.regs[REG_DX] != 0 {
                    self.cf = 1;
                    self.of = 1;
                } else {
                    self.cf = 0;
                    self.of = 0;
                }
                self.add_cycles_m(
                    CYCLES_80186[TimingType::MulR16 as usize],
                    CYCLES_80186[TimingType::MulM16 as usize],
                );
            }
            5 => {
                /* imul */
                let mut t1 = self.regs[REG_AX] as u32;
                let mut t2 = oper1 as u32;
                if (t1 & 0x8000) != 0 {
                    t1 |= 0xffff0000;
                }
                if (t2 & 0x8000) != 0 {
                    t2 |= 0xffff0000;
                }
                let prod = t1.wrapping_mul(t2);
                self.regs[REG_AX] = (prod & 0xffff) as u16;
                self.regs[REG_DX] = (prod >> 16) as u16;

                let ax = self.regs[REG_AX];
                let dx = self.regs[REG_DX];
                if (dx == 0 && (ax & 0x8000) == 0) || (dx == 0xFFFF && (ax & 0x8000) != 0) {
                    self.cf = 0;
                    self.of = 0;
                } else {
                    self.cf = 1;
                    self.of = 1;
                }
                self.add_cycles_m(
                    CYCLES_80186[TimingType::ImulR16 as usize],
                    CYCLES_80186[TimingType::ImulM16 as usize],
                );
            }
            6 => {
                /* div */
                self.op_div_16(
                    databus,
                    (self.regs[REG_DX] as u32) << 16 | self.regs[REG_AX] as u32,
                    oper1,
                );
                self.add_cycles_m(
                    CYCLES_80186[TimingType::DivR16 as usize],
                    CYCLES_80186[TimingType::DivM16 as usize],
                );
            }
            7 => {
                /* idiv */
                self.op_idiv_16(
                    databus,
                    (self.regs[REG_DX] as u32) << 16 | self.regs[REG_AX] as u32,
                    oper1,
                );
                self.add_cycles_m(
                    CYCLES_80186[TimingType::IdivR16 as usize],
                    CYCLES_80186[TimingType::IdivM16 as usize],
                );
            }
            _ => {}
        }
    }
    #[inline]
    pub fn xF8(&mut self) {
        /* CLC */
        self.cf = 0;
        self.add_cycles(CYCLES_80186[TimingType::FlagOps as usize]);
    }
    #[inline]
    pub fn xF9(&mut self) {
        /* STC */
        self.cf = 1;
        self.add_cycles(CYCLES_80186[TimingType::FlagOps as usize]);
    }
    #[inline]
    pub fn xFA(&mut self) {
        /* CLI */
        self.ifl = 0;
        self.add_cycles(CYCLES_80186[TimingType::FlagOps as usize]);
    }
    #[inline]
    pub fn xFB(&mut self) {
        /* STI */
        self.ifl = 1;
        self.skip_intr = true;
        self.add_cycles(CYCLES_80186[TimingType::FlagOps as usize]);
    }
    #[inline]
    pub fn xFC(&mut self) {
        /* CLD */
        self.df = 0;
        self.add_cycles(CYCLES_80186[TimingType::FlagOps as usize]);
    }
    #[inline]
    pub fn xFD(&mut self) {
        /* STD */
        self.df = 1;
        self.add_cycles(CYCLES_80186[TimingType::FlagOps as usize]);
    }
    pub fn xFE(&mut self, databus: &mut DataBus) {
        /* GRP4 Eb */
        self.mod_reg_rm(databus);
        if self.reg >= 2 {
            self.raise_fault(databus, 6);
            return;
        }
        let oper1 = self.read_rm_8(databus, self.rm);
        let old_cf = self.cf;
        let res = if self.reg == 0 {
            self.alu_add8(oper1, 1)
        } else {
            self.alu_sub8(oper1, 1)
        };
        self.cf = old_cf;
        self.write_rm_8(databus, self.rm, res);
        self.add_cycles_m(
            CYCLES_80186[TimingType::IncdecR8 as usize],
            CYCLES_80186[TimingType::IncdecM8 as usize],
        );
    }
    #[inline]
    pub fn xFF(&mut self, databus: &mut DataBus) {
        /* GRP5 Ev */
        self.mod_reg_rm(databus);
        if self.reg == 7 {
            self.raise_fault(databus, 6);
            return;
        }
        let oper1 = self.read_rm_16(databus, self.rm);
        match self.reg {
            0 => {
                /* inc ev */
                let old_cf = self.cf;
                let res = self.alu_add16(oper1, 1);
                self.cf = old_cf;
                self.write_rm_16(databus, self.rm, res);
                self.add_cycles_m(
                    CYCLES_80186[TimingType::IncdecR16 as usize],
                    CYCLES_80186[TimingType::IncdecM16 as usize],
                );
            }
            1 => {
                /* dec ev */
                let old_cf = self.cf;
                let res = self.alu_sub16(oper1, 1);
                self.cf = old_cf;
                self.write_rm_16(databus, self.rm, res);
                self.add_cycles_m(
                    CYCLES_80186[TimingType::IncdecR16 as usize],
                    CYCLES_80186[TimingType::IncdecM16 as usize],
                );
            }
            2 => {
                /* call ev */
                self.push(databus, self.ip);
                self.ip = oper1;
                self.add_cycles_m(
                    CYCLES_80186[TimingType::CallR16 as usize],
                    CYCLES_80186[TimingType::CallM16 as usize],
                );
            }
            3 => {
                /* call mp */
                self.calculate_effective_address(self.rm);
                let v1 = databus.read8(self.ea) as u16;
                let v2 = (databus.read8(self.ea.wrapping_add(1)) as u16) << 8;
                let new_ip = v1 | v2;
                let v3 = databus.read8(self.ea.wrapping_add(2)) as u16;
                let v4 = (databus.read8(self.ea.wrapping_add(3)) as u16) << 8;
                let new_cs = v3 | v4;
                self.push(databus, self.seg_regs[REG_CS]);
                self.push(databus, self.ip);
                self.ip = new_ip;
                self.seg_regs[REG_CS] = new_cs;
                self.add_cycles(CYCLES_80186[TimingType::CallM32 as usize]);
            }
            4 => {
                /* jmp ev */
                self.ip = oper1;
                self.add_cycles_m(
                    CYCLES_80186[TimingType::JmpR16 as usize],
                    CYCLES_80186[TimingType::JmpM16 as usize],
                );
            }
            5 => {
                /* jmp mp */
                self.calculate_effective_address(self.rm);
                let v1 = databus.read8(self.ea) as u16;
                let v2 = (databus.read8(self.ea.wrapping_add(1)) as u16) << 8;
                self.ip = v1 | v2;
                let v3 = databus.read8(self.ea.wrapping_add(2)) as u16;
                let v4 = (databus.read8(self.ea.wrapping_add(3)) as u16) << 8;
                self.seg_regs[REG_CS] = v3 | v4;
                self.add_cycles(CYCLES_80186[TimingType::JmpM32 as usize]);
            }
            6 => {
                /* push ev */
                self.push(databus, oper1);
                self.add_cycles_m(
                    CYCLES_80186[TimingType::PushR16 as usize],
                    CYCLES_80186[TimingType::PushM16 as usize],
                );
            }
            _ => {}
        }
    }
}
