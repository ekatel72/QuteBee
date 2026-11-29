// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/cpu/cpu.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use super::cpu_state::{
    Cpu, REG_AH, REG_AL, REG_AX, REG_BP, REG_BX, REG_CS, REG_CX, REG_DI, REG_DS, REG_DX, REG_ES,
    REG_SI, REG_SP, REG_SS,
};
use crate::machine::{
    cpu::{TimingType, CYCLES_80186},
    data_bus::DataBus,
};

#[allow(non_snake_case)]
impl Cpu {
    #[inline]
    pub fn x2E(&mut self) {
        /* segment self.seg_regs[regcs] */
        self.use_seg = self.seg_regs[REG_CS];
        self.seg_override = true;
        self.add_cycles(CYCLES_80186[TimingType::Override as usize]);
    }
    #[inline]
    pub fn x3E(&mut self) {
        /* segment self.seg_regs[regds] */
        self.use_seg = self.seg_regs[REG_DS];
        self.seg_override = true;
        self.add_cycles(CYCLES_80186[TimingType::Override as usize]);
    }
    #[inline]
    pub fn x26(&mut self) {
        /* segment self.seg_regs[reges] */
        self.use_seg = self.seg_regs[REG_ES];
        self.seg_override = true;
        self.add_cycles(CYCLES_80186[TimingType::Override as usize]);
    }
    #[inline]
    pub fn x36(&mut self) {
        /* segment self.seg_regs[regss] */
        self.use_seg = self.seg_regs[REG_SS];
        self.seg_override = true;
        self.add_cycles(CYCLES_80186[TimingType::Override as usize]);
    }
    #[inline]
    pub fn xF3(&mut self) {
        /* REP/REPE/REPZ */
        self.rep_type = 1;
        self.add_cycles(CYCLES_80186[TimingType::Override as usize]);
    }
    #[inline]
    pub fn xF2(&mut self) {
        /* REPNE/REPNZ */
        self.rep_type = 2;
        self.add_cycles(CYCLES_80186[TimingType::Override as usize]);
    }
    #[inline]
    pub fn x00(&mut self, databus: &mut DataBus) {
        /* 00 ADD Eb Gb */
        self.alu_rm8_r8(databus, Self::alu_add8);
    }
    #[inline]
    pub fn x01(&mut self, databus: &mut DataBus) {
        /* 01 ADD Ev Gv */
        self.alu_rm16_r16(databus, Self::alu_add16);
    }
    #[inline]
    pub fn x02(&mut self, databus: &mut DataBus) {
        /* 02 ADD Gb Eb */
        self.alu_r8_rm8(databus, Self::alu_add8);
    }
    #[inline]
    pub fn x03(&mut self, databus: &mut DataBus) {
        /* 03 ADD Gv Ev */
        self.alu_r16_rm16(databus, Self::alu_add16);
    }
    #[inline]
    pub fn x04(&mut self, databus: &mut DataBus) {
        /* 04 ADD AL Ib */
        self.alu_al_imm8(databus, Self::alu_add8);
    }
    #[inline]
    pub fn x05(&mut self, databus: &mut DataBus) {
        /* 05 ADD AX Iv */
        self.alu_ax_imm16(databus, Self::alu_add16);
    }
    #[inline]
    pub fn x06(&mut self, databus: &mut DataBus) {
        /* 06 PUSH self.seg_regs[reges] */
        self.push(databus, self.seg_regs[REG_ES]);
        self.add_cycles(CYCLES_80186[TimingType::PushSeg as usize]);
    }
    #[inline]
    pub fn x07(&mut self, databus: &mut DataBus) {
        /* 07 POP self.seg_regs[reges] */
        let v = self.pop(databus);
        self.seg_regs[REG_ES] = v;
        self.add_cycles(CYCLES_80186[TimingType::PopSeg as usize]);
    }
    #[inline]
    pub fn x08(&mut self, databus: &mut DataBus) {
        /* 08 OR Eb Gb */
        self.alu_rm8_r8(databus, Self::alu_or8);
    }
    #[inline]
    pub fn x09(&mut self, databus: &mut DataBus) {
        /* 09 OR Ev Gv */
        self.alu_rm16_r16(databus, Self::alu_or16);
    }
    #[inline]
    pub fn x0A(&mut self, databus: &mut DataBus) {
        /* 0A OR Gb Eb */
        self.alu_r8_rm8(databus, Self::alu_or8);
    }
    #[inline]
    pub fn x0B(&mut self, databus: &mut DataBus) {
        /* 0B OR Gv Ev */
        self.alu_r16_rm16(databus, Self::alu_or16);
    }
    #[inline]
    pub fn x0C(&mut self, databus: &mut DataBus) {
        /* 0C OR AL Ib */
        self.alu_al_imm8(databus, Self::alu_or8);
    }
    #[inline]
    pub fn x0D(&mut self, databus: &mut DataBus) {
        /* 0D OR AX Iv */
        self.alu_ax_imm16(databus, Self::alu_or16);
    }
    #[inline]
    pub fn x0E(&mut self, databus: &mut DataBus) {
        /* 0E PUSH self.seg_regs[regcs] */
        self.push(databus, self.seg_regs[REG_CS]);
        self.add_cycles(CYCLES_80186[TimingType::PushSeg as usize]);
    }
    #[inline]
    pub fn x10(&mut self, databus: &mut DataBus) {
        /* 10 ADC Eb Gb */
        self.alu_rm8_r8(databus, Self::alu_adc8);
    }
    #[inline]
    pub fn x11(&mut self, databus: &mut DataBus) {
        /* 11 ADC Ev Gv */
        self.alu_rm16_r16(databus, Self::alu_adc16);
    }
    #[inline]
    pub fn x12(&mut self, databus: &mut DataBus) {
        /* 12 ADC Gb Eb */
        self.alu_r8_rm8(databus, Self::alu_adc8);
    }
    #[inline]
    pub fn x13(&mut self, databus: &mut DataBus) {
        /* 13 ADC Gv Ev */
        self.alu_r16_rm16(databus, Self::alu_adc16);
    }
    #[inline]
    pub fn x14(&mut self, databus: &mut DataBus) {
        /* 14 ADC AL Ib */
        self.alu_al_imm8(databus, Self::alu_adc8);
    }
    #[inline]
    pub fn x15(&mut self, databus: &mut DataBus) {
        /* 15 ADC AX Iv */
        self.alu_ax_imm16(databus, Self::alu_adc16);
    }
    #[inline]
    pub fn x16(&mut self, databus: &mut DataBus) {
        /* 16 PUSH self.seg_regs[regss] */
        self.push(databus, self.seg_regs[REG_SS]);
        self.add_cycles(CYCLES_80186[TimingType::PushSeg as usize]);
    }
    #[inline]
    pub fn x17(&mut self, databus: &mut DataBus) {
        /* 17 POP self.seg_regs[regss] */
        let v = self.pop(databus);
        self.seg_regs[REG_SS] = v;
        self.skip_intr = true;
        self.add_cycles(CYCLES_80186[TimingType::PopSeg as usize]);
    }
    #[inline]
    pub fn x18(&mut self, databus: &mut DataBus) {
        /* 18 SBB Eb Gb */
        self.alu_rm8_r8(databus, Self::alu_sbb8);
    }
    #[inline]
    pub fn x19(&mut self, databus: &mut DataBus) {
        /* 19 SBB Ev Gv */
        self.alu_rm16_r16(databus, Self::alu_sbb16);
    }
    #[inline]
    pub fn x1A(&mut self, databus: &mut DataBus) {
        /* 1A SBB Gb Eb */
        self.alu_r8_rm8(databus, Self::alu_sbb8);
    }
    #[inline]
    pub fn x1B(&mut self, databus: &mut DataBus) {
        /* 1B SBB Gv Ev */
        self.alu_r16_rm16(databus, Self::alu_sbb16);
    }
    #[inline]
    pub fn x1C(&mut self, databus: &mut DataBus) {
        /* 1C SBB AL Ib */
        self.alu_al_imm8(databus, Self::alu_sbb8);
    }
    #[inline]
    pub fn x1D(&mut self, databus: &mut DataBus) {
        /* 1D SBB AX Iv */
        self.alu_ax_imm16(databus, Self::alu_sbb16);
    }
    #[inline]
    pub fn x1E(&mut self, databus: &mut DataBus) {
        /* 1E PUSH self.seg_regs[regds] */
        self.push(databus, self.seg_regs[REG_DS]);
        self.add_cycles(CYCLES_80186[TimingType::PushSeg as usize]);
    }
    #[inline]
    pub fn x1F(&mut self, databus: &mut DataBus) {
        /* 1F POP self.seg_regs[regds] */
        let v = self.pop(databus);
        self.seg_regs[REG_DS] = v;
        self.add_cycles(CYCLES_80186[TimingType::PopSeg as usize]);
    }
    #[inline]
    pub fn x20(&mut self, databus: &mut DataBus) {
        /* 20 AND Eb Gb */
        self.alu_rm8_r8(databus, Self::alu_and8);
    }
    #[inline]
    pub fn x21(&mut self, databus: &mut DataBus) {
        /* 21 AND Ev Gv */
        self.alu_rm16_r16(databus, Self::alu_and16);
    }
    #[inline]
    pub fn x22(&mut self, databus: &mut DataBus) {
        /* 22 AND Gb Eb */
        self.alu_r8_rm8(databus, Self::alu_and8);
    }
    #[inline]
    pub fn x23(&mut self, databus: &mut DataBus) {
        /* 23 AND Gv Ev */
        self.alu_r16_rm16(databus, Self::alu_and16);
    }
    #[inline]
    pub fn x24(&mut self, databus: &mut DataBus) {
        /* 24 AND AL Ib */
        self.alu_al_imm8(databus, Self::alu_and8);
    }
    #[inline]
    pub fn x25(&mut self, databus: &mut DataBus) {
        /* 25 AND AX Iv */
        self.alu_ax_imm16(databus, Self::alu_and16);
    }
    pub fn x27(&mut self) {
        /* 27 DAA */
        let old_al = self.reg8(REG_AL);
        let old_cf = self.cf;
        self.cf = 0;
        if (old_al & 0x0F) > 9 || self.af != 0 {
            let (new_al, carry) = old_al.overflowing_add(0x06);
            self.set_reg8(REG_AL, new_al);
            self.cf = if old_cf != 0 || carry { 1 } else { 0 };
            self.af = 1;
        } else {
            self.af = 0;
        }
        if old_al > 0x99 || old_cf != 0 {
            self.set_reg8(REG_AL, self.reg8(REG_AL).wrapping_add(0x60));
            self.cf = 1;
        } else {
            self.cf = 0;
        }
        self.flag_szp8(self.reg8(REG_AL));
        self.add_cycles(CYCLES_80186[TimingType::Daa as usize]);
    }
    #[inline]
    pub fn x28(&mut self, databus: &mut DataBus) {
        /* 28 SUB Eb Gb */
        self.alu_rm8_r8(databus, Self::alu_sub8);
    }
    #[inline]
    pub fn x29(&mut self, databus: &mut DataBus) {
        /* 29 SUB Ev Gv */
        self.alu_rm16_r16(databus, Self::alu_sub16);
    }
    #[inline]
    pub fn x2A(&mut self, databus: &mut DataBus) {
        /* 2A SUB Gb Eb */
        self.alu_r8_rm8(databus, Self::alu_sub8);
    }
    #[inline]
    pub fn x2B(&mut self, databus: &mut DataBus) {
        /* 2B SUB Gv Ev */
        self.alu_r16_rm16(databus, Self::alu_sub16);
    }
    #[inline]
    pub fn x2C(&mut self, databus: &mut DataBus) {
        /* 2C SUB AL Ib */
        self.alu_al_imm8(databus, Self::alu_sub8);
    }
    #[inline]
    pub fn x2D(&mut self, databus: &mut DataBus) {
        /* 2D SUB AX Iv */
        self.alu_ax_imm16(databus, Self::alu_sub16);
    }
    pub fn x2F(&mut self) {
        /* 2F DAS */
        let old_al = self.reg8(REG_AL);
        let old_cf = self.cf;
        self.cf = 0;
        if (old_al & 0x0F) > 9 || self.af != 0 {
            let (new_al, borrow) = old_al.overflowing_sub(0x06);
            self.set_reg8(REG_AL, new_al);
            self.cf = if old_cf != 0 || borrow { 1 } else { 0 };
            self.af = 1;
        } else {
            self.af = 0;
        }
        if old_al > 0x99 || old_cf != 0 {
            self.set_reg8(REG_AL, self.reg8(REG_AL).wrapping_sub(0x60));
            self.cf = 1;
        }
        self.flag_szp8(self.reg8(REG_AL));
        self.add_cycles(CYCLES_80186[TimingType::Das as usize]);
    }
    #[inline]
    pub fn x30(&mut self, databus: &mut DataBus) {
        /* 30 XOR Eb Gb */
        self.alu_rm8_r8(databus, Self::alu_xor8);
    }
    #[inline]
    pub fn x31(&mut self, databus: &mut DataBus) {
        /* 31 XOR Ev Gv */
        self.alu_rm16_r16(databus, Self::alu_xor16);
    }
    #[inline]
    pub fn x32(&mut self, databus: &mut DataBus) {
        /* 32 XOR Gb Eb */
        self.alu_r8_rm8(databus, Self::alu_xor8);
    }
    #[inline]
    pub fn x33(&mut self, databus: &mut DataBus) {
        /* 33 XOR Gv Ev */
        self.alu_r16_rm16(databus, Self::alu_xor16);
    }
    #[inline]
    pub fn x34(&mut self, databus: &mut DataBus) {
        /* 34 XOR AL Ib */
        self.alu_al_imm8(databus, Self::alu_xor8);
    }
    #[inline]
    pub fn x35(&mut self, databus: &mut DataBus) {
        /* 35 XOR AX Iv */
        self.alu_ax_imm16(databus, Self::alu_xor16);
    }
    pub fn x37(&mut self) {
        /* 37 AAA ASCII */
        if ((self.reg8(REG_AL) & 0x0F) > 9) || (self.af != 0) {
            self.regs[REG_AX] = self.regs[REG_AX].wrapping_add(0x0106);
            self.af = 1;
            self.cf = 1;
        } else {
            self.af = 0;
            self.cf = 0;
        }
        let al = self.reg8(REG_AL) & 0x0F;
        self.set_reg8(REG_AL, al);
        self.flag_szp8(al);
        self.add_cycles(CYCLES_80186[TimingType::Aaa as usize]);
    }
    #[inline]
    pub fn x38(&mut self, databus: &mut DataBus) {
        /* 38 CMP Eb Gb */
        self.mod_reg_rm(databus);
        let lhs = self.read_rm_8(databus, self.rm);
        let rhs = self.modrm_reg_8(self.reg);
        self.flag_sub8(lhs, rhs);
        self.add_cycles_m(
            CYCLES_80186[TimingType::AluRr8 as usize],
            CYCLES_80186[TimingType::AluRm8 as usize],
        );
    }
    #[inline]
    pub fn x39(&mut self, databus: &mut DataBus) {
        /* 39 CMP Ev Gv */
        self.mod_reg_rm(databus);
        let lhs = self.read_rm_16(databus, self.rm);
        let rhs = self.modrm_reg_16(self.reg);
        self.flag_sub16(lhs, rhs);
        self.add_cycles_m(
            CYCLES_80186[TimingType::AluRr16 as usize],
            CYCLES_80186[TimingType::AluRm16 as usize],
        );
    }
    #[inline]
    pub fn x3A(&mut self, databus: &mut DataBus) {
        /* 3A CMP Gb Eb */
        self.mod_reg_rm(databus);
        let lhs = self.modrm_reg_8(self.reg);
        let rhs = self.read_rm_8(databus, self.rm);
        self.flag_sub8(lhs, rhs);
        self.add_cycles_m(
            CYCLES_80186[TimingType::AluRr8 as usize],
            CYCLES_80186[TimingType::AluRm8 as usize],
        );
    }
    #[inline]
    pub fn x3B(&mut self, databus: &mut DataBus) {
        /* 3B CMP Gv Ev */
        self.mod_reg_rm(databus);
        let lhs = self.modrm_reg_16(self.reg);
        let rhs = self.read_rm_16(databus, self.rm);
        self.flag_sub16(lhs, rhs);
        self.add_cycles_m(
            CYCLES_80186[TimingType::AluRr16 as usize],
            CYCLES_80186[TimingType::AluRm16 as usize],
        );
    }
    #[inline]
    pub fn x3C(&mut self, databus: &mut DataBus) {
        /* 3C CMP AL Ib */
        let lhs = self.reg8(REG_AL);
        let rhs = databus.read_segment_u8(self.seg_regs[REG_CS], self.ip);
        self.step_ip(1);
        self.flag_sub8(lhs, rhs);
        self.add_cycles(CYCLES_80186[TimingType::AluRi8 as usize]);
    }
    #[inline]
    pub fn x3D(&mut self, databus: &mut DataBus) {
        /* 3D CMP AX Iv */
        let lhs = self.regs[REG_AX];
        let rhs = databus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
        self.step_ip(2);
        self.flag_sub16(lhs, rhs);
        self.add_cycles(CYCLES_80186[TimingType::AluRi16 as usize]);
    }
    pub fn x3F(&mut self) {
        /* 3F AAS ASCII */
        if ((self.reg8(REG_AL) & 0x0F) > 9) || (self.af == 1) {
            self.regs[REG_AX] = self.regs[REG_AX].wrapping_sub(6);
            let ah = self.reg8(REG_AH).wrapping_sub(1);
            self.set_reg8(REG_AH, ah);
            self.af = 1;
            self.cf = 1;
        } else {
            self.af = 0;
            self.cf = 0;
        }
        let al = self.reg8(REG_AL) & 0x0F;
        self.set_reg8(REG_AL, al);
        self.add_cycles(CYCLES_80186[TimingType::Aas as usize]);
    }
    pub fn x60(&mut self, databus: &mut DataBus) {
        /* 60 PUSHA (80186+) */
        let old_sp = self.regs[REG_SP];
        self.push(databus, self.regs[REG_AX]);
        self.push(databus, self.regs[REG_CX]);
        self.push(databus, self.regs[REG_DX]);
        self.push(databus, self.regs[REG_BX]);
        self.push(databus, old_sp);
        self.push(databus, self.regs[REG_BP]);
        self.push(databus, self.regs[REG_SI]);
        self.push(databus, self.regs[REG_DI]);
        self.add_cycles(CYCLES_80186[TimingType::Pusha as usize]);
    }
    pub fn x61(&mut self, databus: &mut DataBus) {
        /* 61 POPA (80186+) */
        self.regs[REG_DI] = self.pop(databus);
        self.regs[REG_SI] = self.pop(databus);
        self.regs[REG_BP] = self.pop(databus);
        self.regs[REG_SP] = self.regs[REG_SP].wrapping_add(2);
        self.regs[REG_BX] = self.pop(databus);
        self.regs[REG_DX] = self.pop(databus);
        self.regs[REG_CX] = self.pop(databus);
        self.regs[REG_AX] = self.pop(databus);
        self.add_cycles(CYCLES_80186[TimingType::Popa as usize]);
    }
    pub fn x62(&mut self, databus: &mut DataBus) {
        /* 62 BOUND Gv, Ev (80186+) */
        self.mod_reg_rm(databus);
        self.calculate_effective_address(self.rm);
        let index = self.modrm_reg_16(self.reg) as i16;
        let lower = databus.read_segment_u16((self.ea >> 4) as u16, (self.ea & 15) as u16) as i16;
        if index < lower {
            self.raise_fault(databus, 5); //bounds check exception
        } else {
            self.ea = self.ea.wrapping_add(2);
            let upper =
                databus.read_segment_u16((self.ea >> 4) as u16, (self.ea & 15) as u16) as i16;
            if index > upper {
                self.raise_fault(databus, 5); //bounds check exception
            }
        }
        self.add_cycles(CYCLES_80186[TimingType::Bound as usize]);
    }
    #[inline]
    pub fn x68(&mut self, databus: &mut DataBus) {
        /* 68 PUSH Iv (80186+) */
        let v = databus.read_segment_u16(self.seg_regs[REG_CS], self.ip);
        self.push(databus, v);
        self.step_ip(2);
        self.add_cycles(CYCLES_80186[TimingType::PushImm as usize]);
    }
    pub fn x69(&mut self, databus: &mut DataBus) {
        /* 69 IMUL Gv Ev Iv (80186+) */
        self.mod_reg_rm(databus);
        let op1 = self.read_rm_16(databus, self.rm) as i16 as i32;
        let op2 = databus.read_segment_u16(self.seg_regs[REG_CS], self.ip) as i16 as i32;
        self.step_ip(2);
        let prod = op1 * op2;
        let res16 = prod as i16;
        self.set_modrm_reg_16(self.reg, res16 as u16);
        let overflow = prod != res16 as i32;
        self.cf = overflow as u8;
        self.of = overflow as u8;
        self.add_cycles_m(
            CYCLES_80186[TimingType::ImulRri16 as usize],
            CYCLES_80186[TimingType::ImulRmi16 as usize],
        );
    }
    #[inline]
    pub fn x6A(&mut self, databus: &mut DataBus) {
        /* 6A PUSH Ib (80186+) */
        let v = databus.read_segment_u8(self.seg_regs[REG_CS], self.ip);
        self.push(databus, Self::sign_ext(v) as u16);
        self.step_ip(1);
        self.add_cycles(CYCLES_80186[TimingType::PushImm as usize]);
    }
    pub fn x6B(&mut self, databus: &mut DataBus) {
        /* 6B IMUL Gv Ev Ib (80186+) */
        self.mod_reg_rm(databus);
        let op1 = self.read_rm_16(databus, self.rm) as i16 as i32;
        let op2 = databus.read_segment_u8(self.seg_regs[REG_CS], self.ip) as i8 as i32;
        self.step_ip(1);
        let prod = op1 * op2;
        let res16 = prod as i16;
        self.set_modrm_reg_16(self.reg, res16 as u16);
        let overflow = prod != res16 as i32;
        self.cf = overflow as u8;
        self.of = overflow as u8;
        self.add_cycles_m(
            CYCLES_80186[TimingType::ImulRri8 as usize],
            CYCLES_80186[TimingType::ImulRmi8 as usize],
        );
    }
    pub fn x6C(&mut self, databus: &mut DataBus) {
        /* 6C INSB */
        if self.rep_type != 0 && (self.regs[REG_CX] == 0) {
            self.add_cycles(CYCLES_80186[TimingType::Ins8 as usize]);
            return;
        }
        let z = databus.read_port_u8(self.regs[REG_DX]);
        databus.write_segment_u8(self.seg_regs[REG_ES], self.regs[REG_DI], z);
        if self.df != 0 {
            self.regs[REG_DI] = self.regs[REG_DI].wrapping_sub(1);
        } else {
            self.regs[REG_DI] = self.regs[REG_DI].wrapping_add(1);
        }
        self.add_cycles(CYCLES_80186[TimingType::Ins8 as usize]);
        if self.rep_type != 0 {
            self.regs[REG_CX] = self.regs[REG_CX].wrapping_sub(1);
            if self.regs[REG_CX] != 0 {
                self.ip = self.first_ip;
            }
        }
    }
    pub fn x6D(&mut self, databus: &mut DataBus) {
        /* 6D INSW */
        if self.rep_type != 0 && (self.regs[REG_CX] == 0) {
            self.add_cycles(CYCLES_80186[TimingType::Ins16 as usize]);
            return;
        }
        let z = databus.read_port_u16(self.regs[REG_DX]);
        databus.write_segment_u16(self.seg_regs[REG_ES], self.regs[REG_DI], z);
        if self.df != 0 {
            self.regs[REG_DI] = self.regs[REG_DI].wrapping_sub(2);
        } else {
            self.regs[REG_DI] = self.regs[REG_DI].wrapping_add(2);
        }
        self.add_cycles(CYCLES_80186[TimingType::Ins16 as usize]);
        if self.rep_type != 0 {
            self.regs[REG_CX] = self.regs[REG_CX].wrapping_sub(1);
            if self.regs[REG_CX] != 0 {
                self.ip = self.first_ip;
            }
        }
    }
    pub fn x6E(&mut self, databus: &mut DataBus) {
        /* 6E OUTSB */
        if self.rep_type != 0 && (self.regs[REG_CX] == 0) {
            self.add_cycles(CYCLES_80186[TimingType::Outs8 as usize]);
            return;
        }
        let v = databus.read_segment_u8(self.use_seg, self.regs[REG_SI]);
        databus.write_port_u8(self.regs[REG_DX], v);
        if self.df != 0 {
            self.regs[REG_SI] = self.regs[REG_SI].wrapping_sub(1);
        } else {
            self.regs[REG_SI] = self.regs[REG_SI].wrapping_add(1);
        }
        self.add_cycles(CYCLES_80186[TimingType::Outs8 as usize]);
        if self.rep_type != 0 {
            self.regs[REG_CX] = self.regs[REG_CX].wrapping_sub(1);
            if self.regs[REG_CX] != 0 {
                self.ip = self.first_ip;
            }
        }
    }
    pub fn x6F(&mut self, databus: &mut DataBus) {
        /* 6F OUTSW */
        if self.rep_type != 0 && (self.regs[REG_CX] == 0) {
            self.add_cycles(CYCLES_80186[TimingType::Outs16 as usize]);
            return;
        }
        let v = databus.read_segment_u16(self.use_seg, self.regs[REG_SI]);
        databus.write_port_u16(self.regs[REG_DX], v);
        if self.df != 0 {
            self.regs[REG_SI] = self.regs[REG_SI].wrapping_sub(2);
        } else {
            self.regs[REG_SI] = self.regs[REG_SI].wrapping_add(2);
        }
        self.add_cycles(CYCLES_80186[TimingType::Outs16 as usize]);
        if self.rep_type != 0 {
            self.regs[REG_CX] = self.regs[REG_CX].wrapping_sub(1);
            if self.regs[REG_CX] != 0 {
                self.ip = self.first_ip;
            }
        }
    }
    #[inline]
    pub fn x70(&mut self, d: &mut DataBus) {
        self.jcc(d, self.of != 0);
    }
    #[inline]
    pub fn x71(&mut self, d: &mut DataBus) {
        self.jcc(d, self.of == 0);
    }
    #[inline]
    pub fn x72(&mut self, d: &mut DataBus) {
        self.jcc(d, self.cf != 0);
    }
    #[inline]
    pub fn x73(&mut self, d: &mut DataBus) {
        self.jcc(d, self.cf == 0);
    }
    #[inline]
    pub fn x74(&mut self, d: &mut DataBus) {
        self.jcc(d, self.zf != 0);
    }
    #[inline]
    pub fn x75(&mut self, d: &mut DataBus) {
        self.jcc(d, self.zf == 0);
    }
    #[inline]
    pub fn x76(&mut self, d: &mut DataBus) {
        self.jcc(d, self.cf != 0 || self.zf != 0);
    }
    #[inline]
    pub fn x77(&mut self, d: &mut DataBus) {
        self.jcc(d, self.cf == 0 && self.zf == 0);
    }
    #[inline]
    pub fn x78(&mut self, d: &mut DataBus) {
        self.jcc(d, self.sf != 0);
    }
    #[inline]
    pub fn x79(&mut self, d: &mut DataBus) {
        self.jcc(d, self.sf == 0);
    }
    #[inline]
    pub fn x7A(&mut self, d: &mut DataBus) {
        self.jcc(d, self.pf != 0);
    }
    #[inline]
    pub fn x7B(&mut self, d: &mut DataBus) {
        self.jcc(d, self.pf == 0);
    }
    #[inline]
    pub fn x7C(&mut self, d: &mut DataBus) {
        self.jcc(d, self.sf != self.of);
    }
    #[inline]
    pub fn x7D(&mut self, d: &mut DataBus) {
        self.jcc(d, self.sf == self.of);
    }
    #[inline]
    pub fn x7E(&mut self, d: &mut DataBus) {
        self.jcc(d, self.sf != self.of || self.zf != 0);
    }
    #[inline]
    pub fn x7F(&mut self, d: &mut DataBus) {
        self.jcc(d, self.zf == 0 && self.sf == self.of);
    }

    #[inline]
    fn jcc(&mut self, databus: &mut DataBus, cond: bool) {
        let rel = Self::sign_ext(databus.read_segment_u8(self.seg_regs[REG_CS], self.ip)) as u16;
        self.step_ip(1);
        if cond {
            self.ip = self.ip.wrapping_add(rel);
            self.add_cycles(CYCLES_80186[TimingType::JccT as usize]);
        } else {
            self.add_cycles(CYCLES_80186[TimingType::JccNt as usize]);
        }
    }
}
