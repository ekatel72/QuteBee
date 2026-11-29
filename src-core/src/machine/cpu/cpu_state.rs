// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/cpu/cpu.c`, `cpu.h`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

/* these come from the Intel 80186 datasheet */
pub(super) const CYCLES_80186: [u64; 189] = [
    45, 28, /* exception, IRET */
    0, 2, 4, 3, /* INTs */
    2, /* segment overrides */
    2, 2, 3, /* flag operations */
    8, 7, 19, 15, /* arithmetic adjusts */
    4, 4, /* decimal adjusts */
    2, 4, /* sign extension */
    2, 18, 6, 2, 6, 11, /* misc */
    14, 14, 14, /* direct JMPs */
    11, 17, 26, /* indirect JMPs */
    15, 23, /* direct CALLs */
    13, 19, 38, /* indirect CALLs */
    16, 22, 18, 25, /* returns */
    4, 13, 5, 15, /* conditional JMPs */
    6, 16, 6, 16, /* loops */
    10, 10, 8, 8, /* port reads */
    9, 9, 7, 7, /* port writes */
    2, 9, 12, /* move, 8-bit */
    3, 12, /* move, 8-bit immediate */
    2, 9, 12, /* move, 16-bit */
    4, 13, /* move, 16-bit immediate */
    8, 8, 9, 9, /* move, AL/AX memory */
    2, 11, 2, 11, /* move, segment registers */
    4, 17, /* exchange, 8-bit */
    4, 17, 3, /* exchange, 16-bit */
    10, 16, 9, 9, /* pushes */
    10, 20, 8, 8, /* pops */
    3, 10, 10, /* ALU ops, 8-bit */
    4, 16, 10, /* ALU ops, 8-bit immediate */
    3, 10, 10, /* ALU ops, 16-bit */
    4, 16, 10, /* ALU ops, 16-bit immediate */
    4, 16, 10, /* ALU ops, 16-bit w/8-bit immediate */
    26, 35, 32, 41, /* MUL */
    25, 34, 31, 40, /* IMUL */
    29, 38, 35, 44, /* DIV */
    44, 53, 50, 59, /* IDIV */
    3, 3, 15, 15, /* INC/DEC */
    3, 3, 10, 10, /* NEG/NOT */
    2, 5, 1, /* reg shift/rotate */
    15, 17, 1, /* m8 shift/rotate */
    15, 17, 1, /* m16 shift/rotate */
    22, 5, 22, /* CMPS 8-bit */
    22, 5, 22, /* CMPS 16-bit */
    15, 5, 15, /* SCAS 8-bit */
    15, 5, 15, /* SCAS 16-bit */
    12, 6, 11, /* LODS 8-bit */
    12, 6, 11, /* LODS 16-bit */
    10, 6, 9, /* STOS 8-bit */
    10, 6, 9, /* STOS 16-bit */
    14, 8, 8, /* MOVS 8-bit */
    14, 8, 8, /* MOVS 16-bit */
    14, 8, 8, /* (80186) INS 8-bit */
    14, 8, 8, /* (80186) INS 16-bit */
    14, 8, 8, /* (80186) OUTS 8-bit */
    14, 8, 8, /* (80186) OUTS 16-bit */
    14, 68, 83, /* (80186) PUSH immediate, PUSHA/POPA */
    22, 29, /* (80186) IMUL immediate 8-bit */
    25, 32, /* (80186) IMUL immediate 16-bit */
    15, 25, 4, 16, 8,  /* (80186) ENTER/LEAVE */
    33, /* (80186) BOUND */
];

/* these come from the MAME Project */
#[allow(unused)]
#[repr(u8)]
#[derive(Copy, Clone)]
pub(super) enum TimingType {
    Exception = 0,
    Iret = 1,
    Int3,
    IntImm,
    IntoNt,
    IntoT,
    Override,
    FlagOps,
    Lahf,
    Sahf,
    Aaa,
    Aas,
    Aam,
    Aad,
    Daa,
    Das,
    Cbw,
    Cwd,
    Hlt,
    LoadPtr,
    Lea,
    Nop,
    Wait,
    Xlat,
    JmpShort,
    JmpNear,
    JmpFar,
    JmpR16,
    JmpM16,
    JmpM32,
    CallNear,
    CallFar,
    CallR16,
    CallM16,
    CallM32,
    RetNear,
    RetFar,
    RetNearImm,
    RetFarImm,
    JccNt,
    JccT,
    JcxzNt,
    JcxzT,
    LoopNt,
    LoopT,
    LoopeNt,
    LoopeT,
    InImm8,
    InImm16,
    InDx8,
    InDx16,
    OutImm8,
    OutImm16,
    OutDx8,
    OutDx16,
    MovRr8,
    MovRm8,
    MovMr8,
    MovRi8,
    MovMi8,
    MovRr16,
    MovRm16,
    MovMr16,
    MovRi16,
    MovMi16,
    MovAm8,
    MovAm16,
    MovMa8,
    MovMa16,
    MovSr,
    MovSm,
    MovRs,
    MovMs,
    XchgRr8,
    XchgRm8,
    XchgRr16,
    XchgRm16,
    XchgAr16,
    PushR16,
    PushM16,
    PushSeg,
    Pushf,
    PopR16,
    PopM16,
    PopSeg,
    Popf,
    AluRr8,
    AluRm8,
    AluMr8,
    AluRi8,
    AluMi8,
    AluMi8Ro,
    AluRr16,
    AluRm16,
    AluMr16,
    AluRi16,
    AluMi16,
    AluMi16Ro,
    AluR16i8,
    AluM16i8,
    AluM16i8Ro,
    MulR8,
    MulR16,
    MulM8,
    MulM16,
    ImulR8,
    ImulR16,
    ImulM8,
    ImulM16,
    DivR8,
    DivR16,
    DivM8,
    DivM16,
    IdivR8,
    IdivR16,
    IdivM8,
    IdivM16,
    IncdecR8,
    IncdecR16,
    IncdecM8,
    IncdecM16,
    NegnotR8,
    NegnotR16,
    NegnotM8,
    NegnotM16,
    RotReg1,
    RotRegBase,
    RotRegBit,
    RotM8_1,
    RotM8Base,
    RotM8Bit,
    RotM16_1,
    RotM16Base,
    RotM16Bit,
    Cmps8,
    RepCmps8Base,
    RepCmps8Count,
    Cmps16,
    RepCmps16Base,
    RepCmps16Count,
    Scas8,
    RepScas8Base,
    RepScas8Count,
    Scas16,
    RepScas16Base,
    RepScas16Count,
    Lods8,
    RepLods8Base,
    RepLods8Count,
    Lods16,
    RepLods16Base,
    RepLods16Count,
    Stos8,
    RepStos8Base,
    RepStos8Count,
    Stos16,
    RepStos16Base,
    RepStos16Count,
    Movs8,
    RepMovs8Base,
    RepMovs8Count,
    Movs16,
    RepMovs16Base,
    RepMovs16Count,
    Ins8,
    RepIns8Base,
    RepIns8Count,
    Ins16,
    RepIns16Base,
    RepIns16Count,
    Outs8,
    RepOuts8Base,
    RepOuts8Count,
    Outs16,
    RepOuts16Base,
    RepOuts16Count,
    PushImm,
    Pusha,
    Popa,
    ImulRri8,
    ImulRmi8,
    ImulRri16,
    ImulRmi16,
    Enter0,
    Enter1,
    EnterBase,
    EnterCount,
    Leave,
    Bound,
}

pub const REG_CS: usize = 1;
pub const REG_DS: usize = 3;
pub(crate) const REG_AX: usize = 0;
pub(crate) const REG_CX: usize = 1;
pub(crate) const REG_DX: usize = 2;
pub(crate) const REG_BX: usize = 3;
pub(crate) const REG_SP: usize = 4;
pub(crate) const REG_BP: usize = 5;
pub(crate) const REG_SI: usize = 6;
pub(crate) const REG_DI: usize = 7;
pub(crate) const REG_ES: usize = 0;
pub(crate) const REG_SS: usize = 2;
pub(crate) const REG_AL: usize = 0;
pub(crate) const REG_AH: usize = 1;
pub(crate) const REG_CL: usize = 2;
pub(crate) const REG_CH: usize = 3;
pub(crate) const REG_DL: usize = 4;
pub(crate) const REG_DH: usize = 5;
pub(crate) const REG_BL: usize = 6;
pub(crate) const REG_BH: usize = 7;

pub struct Cpu {
    pub(super) regs: [u16; 8],
    pub(super) seg_override: bool,
    pub(super) rep_type: u8,
    pub(super) hlt_state: bool,
    pub(super) seg_regs: [u16; 4usize],
    pub(super) ip: u16,
    pub(super) use_seg: u16,
    pub(super) cf: u8,
    pub(super) pf: u8,
    pub(super) af: u8,
    pub(super) zf: u8,
    pub(super) sf: u8,
    pub(super) tf: u8,
    pub(super) ifl: u8,
    pub(super) df: u8,
    pub(super) of: u8,
    pub(super) mode: u8,
    pub(super) reg: u8,
    pub(super) rm: u8,
    pub(super) disp_16: u16,
    pub(super) ea: u32,
    pub(super) trap_toggle: bool,
    pub(super) first_ip: u16,
    pub(super) cycles: u64,
    pub(super) skip_intr: bool,
}

impl Cpu {
    pub fn new() -> Cpu {
        Cpu {
            regs: [0; 8],
            seg_override: false,
            rep_type: 0,
            hlt_state: false,
            seg_regs: [0; 4usize],
            ip: 0,
            use_seg: 0,
            cf: 0,
            pf: 0,
            af: 0,
            zf: 0,
            sf: 0,
            tf: 0,
            ifl: 0,
            df: 0,
            of: 0,
            mode: 0,
            reg: 0,
            rm: 0,
            disp_16: 0,
            ea: 0,
            trap_toggle: false,
            first_ip: 0,
            cycles: 0,
            skip_intr: false,
        }
    }

    #[inline]
    pub(super) fn reg16(&self, reg: usize) -> u16 {
        self.regs[reg]
    }

    #[inline]
    pub(super) fn reg8(&self, reg: usize) -> u8 {
        let word = self.regs[reg >> 1];
        if (reg & 1) == 0 {
            word as u8
        } else {
            (word >> 8) as u8
        }
    }

    #[inline]
    pub(super) fn set_reg8(&mut self, reg: usize, value: u8) {
        let w = &mut self.regs[reg >> 1];
        if (reg & 1) == 0 {
            *w = (*w & 0xFF00) | (value as u16);
        } else {
            *w = (*w & 0x00FF) | ((value as u16) << 8);
        }
    }

    pub(super) fn segbase(x: u16) -> u32 {
        (x as u32) << 4
    }

    #[inline]
    pub(crate) fn register_8(&self, reg: usize) -> u8 {
        self.reg8(reg)
    }

    #[inline]
    pub(crate) fn set_register_8(&mut self, reg: usize, value: u8) {
        self.set_reg8(reg, value);
    }

    #[inline]
    pub(crate) fn register_16(&self, reg: usize) -> u16 {
        self.reg16(reg)
    }

    pub(crate) fn cf(&self) -> u8 {
        self.cf
    }

    pub fn ip(&self) -> u16 {
        self.ip
    }

    pub fn ifl(&self) -> u8 {
        self.ifl
    }

    pub fn trap_toggle(&self) -> bool {
        self.trap_toggle
    }

    pub fn seg_regs(&self, reg: usize) -> u16 {
        self.seg_regs[reg]
    }

    pub fn skip_intr(&mut self) -> bool {
        if self.skip_intr {
            self.skip_intr = false;
            return true;
        }
        false
    }

    pub(crate) fn set_seg_regs(&mut self, reg: usize, value: u16) {
        self.seg_regs[reg] = value;
    }

    pub(crate) fn set_cf(&mut self, value: u8) {
        self.cf = value;
    }

    pub fn set_hlt_state(&mut self, value: bool) {
        self.hlt_state = value;
    }

    pub(crate) fn set_ip(&mut self, value: u16) {
        self.ip = value;
    }

    pub(super) fn set_ifl(&mut self, value: u8) {
        self.ifl = value;
    }

    pub(super) fn set_tf(&mut self, value: u8) {
        self.tf = value;
    }

    pub fn set_trap_toggle(&mut self, value: bool) {
        self.trap_toggle = value;
    }

    pub fn tf(&self) -> u8 {
        self.tf
    }

    pub fn hltstate(&self) -> bool {
        self.hlt_state
    }

    pub fn first_ip(&self) -> u16 {
        self.first_ip
    }

    pub fn set_rep_type(&mut self, value: u8) {
        self.rep_type = value
    }

    pub fn set_seg_override(&mut self, value: bool) {
        self.seg_override = value;
    }

    pub fn set_use_seg(&mut self, value: u16) {
        self.use_seg = value;
    }

    pub fn set_first_ip(&mut self, value: u16) {
        self.first_ip = value;
    }

    pub fn reset(&mut self) {
        self.seg_regs[REG_CS] = 0xFFFF;
        self.ip = 0x0000;
        self.hlt_state = false;
        self.trap_toggle = false;
    }

    pub fn step_ip(&mut self, x: u16) {
        self.ip = self.ip.wrapping_add(x);
    }

    pub(super) fn build_flags_word(&self) -> u16 {
        // Real 8086/80186 fixes bits 12..15 to 1 (0xF002), but intentionally keep
        // them 0 (0x0002, matching 80286 real mode / XTulator) so DOS programs that
        // check for 286+ while only using 80186 real-mode instructions can run.
        0x0002
            | self.cf as u16
            | (self.pf as u16) << 2
            | (self.af as u16) << 4
            | (self.zf as u16) << 6
            | (self.sf as u16) << 7
            | (self.tf as u16) << 8
            | (self.ifl as u16) << 9
            | (self.df as u16) << 10
            | (self.of as u16) << 11
    }

    pub fn cycles(&self) -> u64 {
        self.cycles
    }

    pub fn add_cycles(&mut self, cycles: u64) {
        self.cycles += cycles;
    }

    pub(super) fn add_cycles_m(&mut self, reg_cyl: u64, mem_cyl: u64) {
        let cycles = if self.mode == 0b11 { reg_cyl } else { mem_cyl };
        self.cycles += cycles;
    }

    #[cfg(debug_assertions)]
    pub fn debug_regs(&self) -> (u16, u16, u16, u16, u16, u16) {
        (
            self.regs[REG_AX],
            self.regs[REG_BX],
            self.regs[REG_CX],
            self.regs[REG_DX],
            self.seg_regs[REG_DS],
            self.seg_regs[REG_ES],
        )
    }
}
