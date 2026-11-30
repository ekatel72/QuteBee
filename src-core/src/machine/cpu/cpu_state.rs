// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/cpu/cpu.c`, `cpu.h`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).
// NEC V30 (uPD70116) cycle timings referenced from MAME (`devices/cpu/nec/necinstr.hxx`).

pub(super) const CYCLES_V30: [u64; 212] = [
    50, 39, /* exception, IRET */
    0, 0, 3, 2, /* INT3 (+50=50), INT imm (+50=50), INTO nt (3), INTO t (+50=52) */
    2, /* segment / REP / LOCK prefix overrides */
    2, 3, 3, /* flag operations, LAHF, SAHF */
    7, 7, 15, 7, /* arithmetic adjusts: AAA, AAS, AAM, AAD */
    3, 3, /* decimal adjusts: DAA, DAS */
    2, 4, /* sign extension: CBW, CWD */
    2, 18, 4, 3, 5, 9, /* misc: HLT, LES/LDS, LEA, NOP, WAIT, XLAT */
    12, 15, 27, /* direct JMPs: short, near, far */
    13, 15, 26, /* indirect JMPs: r16, m16, m32 */
    24, 21, /* direct CALLs: near, far */
    16, 20, 26, /* indirect CALLs: r16, m16, m32 */
    19, 29, 24, 32, /* returns: RET near, RET far, RET near imm, RET far imm */
    4, 10, 5, 13, /* conditional JMPs: Jcc nt/t, JCXZ nt/t */
    5, 13, 5, 14, /* loops: LOOP nt/t, LOOPE/LOOPNE nt/t */
    9, 9, 8, 8, /* port reads: IN imm8/16, IN DX 8/16 */
    8, 8, 8, 8, /* port writes: OUT imm8/16, OUT DX 8/16 */
    2, 11, 9, /* move, 8-bit: r<-r, r<-m, m<-r */
    4, 11, /* move, 8-bit immediate: r<-i, m<-i */
    2, 11, 9, /* move, 16-bit: r<-r, r<-m, m<-r */
    4, 15, /* move, 16-bit immediate: r<-i, m<-i */
    10, 10, 9, 9, /* move, AL/AX memory: AL<-m, AX<-m, m<-AL, m<-AX */
    2, 11, 2, 10, /* move, segment registers: s<-r, s<-m, r<-s, m<-s */
    3, 16, /* exchange, 8-bit: r<->r, r<->m */
    3, 16, 3, /* exchange, 16-bit: r<->r, r<->m, AX<->r */
    8, 16, 8, 8, /* pushes: r16, m16, seg, flags */
    8, 21, 8, 8, /* pops: r16, m16, seg, flags */
    2, 11, 16, /* ALU ops, 8-bit: r<-r, r<-m, m<-r */
    4, 18, 13, /* ALU ops, 8-bit immediate: r<-i, m<-i, m<-i(CMP/TEST) */
    2, 11, 16, /* ALU ops, 16-bit: r<-r, r<-m, m<-r */
    4, 18, 13, /* ALU ops, 16-bit immediate: r<-i, m<-i, m<-i(CMP/TEST) */
    4, 18, 13, /* ALU ops, 16-bit w/8-bit immediate: r<-i8, m<-i8, m<-i8(CMP) */
    30, 30, 36, 36, /* MUL: r8, r16, m8, m16 */
    47, 47, 53, 53, /* IMUL: r8, r16, m8, m16 */
    25, 25, 31, 31, /* DIV: r8, r16, m8, m16 */
    43, 43, 49, 49, /* IDIV: r8, r16, m8, m16 */
    2, 2, 16, 16, /* INC/DEC: r8, r16, m8, m16 */
    2, 2, 16, 16, /* NEG/NOT: r8, r16, m8, m16 */
    2, 7, 1, /* reg shift/rotate: 1, base, per-bit */
    16, 19, 1, /* m8 shift/rotate: 1, base, per-bit */
    16, 19, 1, /* m16 shift/rotate: 1, base, per-bit */
    14, 7, 14, /* CMPS 8-bit: single, REP base, REP per-iter */
    14, 7, 14, /* CMPS 16-bit */
    11, 7, 9, /* SCAS 8-bit */
    11, 7, 9, /* SCAS 16-bit */
    9, 7, 9, /* LODS 8-bit */
    9, 7, 9, /* LODS 16-bit */
    8, 7, 4, /* STOS 8-bit */
    8, 7, 4, /* STOS 16-bit */
    11, 7, 8, /* MOVS 8-bit */
    11, 7, 8, /* MOVS 16-bit */
    10, 7, 8, /* INS 8-bit */
    10, 7, 10, /* INS 16-bit */
    10, 7, 8, /* OUTS 8-bit */
    10, 7, 10, /* OUTS 16-bit */
    8, 35, 43, /* PUSH immediate, PUSHA(PUSH R), POPA(POP R) */
    34, 40, /* IMUL immediate 8-bit: r, m */
    42, 48, /* IMUL immediate 16-bit: r, m */
    23, 39, 23, 16, 8,  /* ENTER(PREPARE) 0/1/base/per-level, LEAVE(DISPOSE) */
    20, /* BOUND(CHKIND) */
    /* --- NEC V30 (0x0F) extended instructions --- */
    3, 12, 4, 13, /* TEST1: CL reg/mem, imm reg/mem */
    5, 14, 6, 15, /* CLR1:  CL reg/mem, imm reg/mem */
    4, 14, 5, 15, /* SET1/NOT1: CL reg/mem, imm reg/mem */
    7, 19, /* ADD4S/SUB4S/CMP4S: base, per-byte */
    13, 28, 17, 32, /* ROL4 reg/mem, ROR4 reg/mem */
    113, 87, 55, 44, /* INS reg/imm, EXT reg/imm */
    50, /* BRKEM */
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
    /* NEC V30 0x0F extended instructions */
    Test1ClReg,
    Test1ClMem,
    Test1ImmReg,
    Test1ImmMem,
    Clr1ClReg,
    Clr1ClMem,
    Clr1ImmReg,
    Clr1ImmMem,
    SetNot1ClReg,
    SetNot1ClMem,
    SetNot1ImmReg,
    SetNot1ImmMem,
    Bcd4sBase,
    Bcd4sByte,
    Rol4Reg,
    Rol4Mem,
    Ror4Reg,
    Ror4Mem,
    InsBitReg,
    InsBitImm,
    ExtBitReg,
    ExtBitImm,
    Brkem,
}

pub(crate) const REP_NONE: u8 = 0;
pub(crate) const REP_E: u8 = 1; // 0xF3 REP / REPE / REPZ
pub(crate) const REP_NE: u8 = 2; // 0xF2 REPNE / REPNZ
pub(crate) const REP_NC: u8 = 3; // 0x64 REPNC (NEC V30)
pub(crate) const REP_C: u8 = 4; // 0x65 REPC  (NEC V30)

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
    pub(super) md: u8, // NEC V30 Mode Flag (bit 15): 1 = Native V30 mode, 0 = 8080 emulation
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
            rep_type: REP_NONE,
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
            md: 1,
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
        self.regs = [0; 8];
        // V30 (uPD70116) reset state: PS(CS)=0xFFFF, PC(IP)=0x0000, DS0/DS1/SS=0x0000, MD=1
        self.seg_regs = [0, 0xFFFF, 0, 0]; // [ES, CS, SS, DS]
        self.ip = 0x0000;
        self.first_ip = 0x0000;
        self.use_seg = 0x0000;
        self.seg_override = false;
        self.rep_type = REP_NONE;
        self.cf = 0;
        self.pf = 0;
        self.af = 0;
        self.zf = 0;
        self.sf = 0;
        self.tf = 0;
        self.ifl = 0;
        self.df = 0;
        self.of = 0;
        self.md = 1;
        self.hlt_state = false;
        self.trap_toggle = false;
        self.skip_intr = false;
    }

    pub fn step_ip(&mut self, x: u16) {
        self.ip = self.ip.wrapping_add(x);
    }

    pub(super) fn build_flags_word(&self) -> u16 {
        // NEC V30 (uPD70116) PSW:
        // - bit 1 is always 1; bits 3, 5 are always 0
        // - bits 12..14 are always 1 (0x7000)
        // - bit 15 is MD (Mode Flag: 1 = Native V30 mode, 0 = 8080 emulation mode)
        // In Native mode, PUSHF/INT always yields 0xF002 | flags.
        0x7002
            | ((self.md as u16) << 15)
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
