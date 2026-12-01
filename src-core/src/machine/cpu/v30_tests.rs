// SPDX-License-Identifier: GPL-2.0-or-later

use super::cpu_state::{
    Cpu, TimingType, CYCLES_V30, REG_AH, REG_AL, REG_AX, REG_BX, REG_CL, REG_CS, REG_CX, REG_DI,
    REG_DS, REG_ES, REG_SI, REG_SP, REG_SS, REP_C, REP_NC,
};
use crate::machine::{
    data_bus::DataBus,
    machine_definition::{MachineConfig, MemoryConfig, MemoryType},
    modules::disk::BiosDisk,
    MachineKind, Pc98Config,
};

fn setup_test_env() -> (Cpu, DataBus) {
    let config = MachineConfig {
        kind: MachineKind::Xt,
        speed: 10.0,
        baudrate: 1200,
        attributes: vec![],
        mem_configs: vec![MemoryConfig {
            memtype: MemoryType::Ram,
            start: 0x00000,
            size: 0x100000,
            filename: None,
            data: None,
        }],
        sound_blaster: Default::default(),
        pc98: Pc98Config::default(),
    };
    let mut bus = DataBus::new();
    bus.init(&config, BiosDisk::new());

    let mut cpu = Cpu::new();
    cpu.reset();
    cpu.seg_regs[REG_CS] = 0x1000;
    cpu.seg_regs[REG_DS] = 0x2000;
    cpu.seg_regs[REG_ES] = 0x3000;
    cpu.seg_regs[REG_SS] = 0x4000;
    cpu.regs[REG_SP] = 0x0100;
    cpu.ip = 0x0000;
    cpu.use_seg = cpu.seg_regs[REG_DS];
    (cpu, bus)
}

fn write_code(bus: &mut DataBus, cs: u16, ip: u16, bytes: &[u8]) {
    for (i, &b) in bytes.iter().enumerate() {
        bus.write_segment_u8(cs, ip.wrapping_add(i as u16), b);
    }
}

#[test]
fn timing_table_matches_enum_length() {
    assert_eq!(TimingType::Brkem as usize + 1, CYCLES_V30.len());
}

#[test]
fn v30_flags_upper_bits_always_set_in_native_mode() {
    let (mut cpu, mut bus) = setup_test_env();
    // Try to clear bits 12..15 via POPF (classic 8086/V30 vs 286 detection)
    cpu.push(&mut bus, 0x0000);
    cpu.x9D(&mut bus); // POPF
    cpu.x9C(&mut bus); // PUSHF
    let pushed = cpu.pop(&mut bus);
    assert_eq!(pushed & 0xF002, 0xF002);
}

#[test]
fn v30_push_sp_pushes_decremented_sp() {
    let (mut cpu, mut bus) = setup_test_env();
    cpu.regs[REG_SP] = 0x0100;
    // Opcode 0x54: PUSH SP
    cpu.push_reg16(&mut bus, REG_SP);
    let val = bus.read_segment_u16(cpu.seg_regs[REG_SS], 0x00FE);
    assert_eq!(cpu.regs[REG_SP], 0x00FE);
    assert_eq!(val, 0x00FE);

    // Opcode 0xFF /6 (ModRM = 0xF4): PUSH SP
    cpu.regs[REG_SP] = 0x0200;
    write_code(&mut bus, cpu.seg_regs[REG_CS], 0x0000, &[0xF4]);
    cpu.ip = 0x0000;
    cpu.xFF(&mut bus);
    let val2 = bus.read_segment_u16(cpu.seg_regs[REG_SS], 0x01FE);
    assert_eq!(cpu.regs[REG_SP], 0x01FE);
    assert_eq!(val2, 0x01FE);
}

#[test]
fn v30_aad_and_aam_ignore_immediate_and_use_base_10() {
    let (mut cpu, mut bus) = setup_test_env();
    // Classic V20/V30 detection: AX=0x0100, AAD 0x00 -> AL=10 (ZF=0), not 0!
    cpu.set_reg8(REG_AH, 1);
    cpu.set_reg8(REG_AL, 0);
    write_code(&mut bus, cpu.seg_regs[REG_CS], 0x0000, &[0x00]);
    cpu.ip = 0x0000;
    cpu.xD5(&mut bus);
    assert_eq!(cpu.reg8(REG_AL), 10);
    assert_eq!(cpu.reg8(REG_AH), 0);
    assert_eq!(cpu.zf, 0);
    assert_eq!(cpu.ip, 0x0001);

    // AAM 0x00 must NOT divide by zero; must divide by 10.
    cpu.set_reg8(REG_AL, 73);
    write_code(&mut bus, cpu.seg_regs[REG_CS], 0x0010, &[0x00]);
    cpu.ip = 0x0010;
    cpu.xD4(&mut bus);
    assert_eq!(cpu.reg8(REG_AH), 7);
    assert_eq!(cpu.reg8(REG_AL), 3);
    assert_eq!(cpu.ip, 0x0011);
}

#[test]
fn v30_shift_count_is_not_masked_by_0x1f() {
    let (mut cpu, mut bus) = setup_test_env();
    // Classic 80186 vs V30 detection: AL=0xFF, CL=33, SHL AL, CL -> AL must be 0x00 (not 0xFE)
    cpu.set_reg8(REG_AL, 0xFF);
    cpu.set_reg8(REG_CL, 33);
    // D2 E0 = SHL AL, CL
    write_code(&mut bus, cpu.seg_regs[REG_CS], 0x0000, &[0xE0]);
    cpu.ip = 0x0000;
    cpu.xD2(&mut bus);
    assert_eq!(cpu.reg8(REG_AL), 0x00);
    assert_eq!(cpu.zf, 1);

    // C0 E0 20 = SHL AL, 32 -> AL must be 0x00 (on 80186, 32 & 0x1F == 0 leaves AL unchanged!)
    cpu.set_reg8(REG_AL, 0x55);
    write_code(&mut bus, cpu.seg_regs[REG_CS], 0x0010, &[0xE0, 0x20]);
    cpu.ip = 0x0010;
    cpu.xC0(&mut bus);
    assert_eq!(cpu.reg8(REG_AL), 0x00);
}

#[test]
fn v30_mul_preserves_zf() {
    let (mut cpu, mut bus) = setup_test_env();
    // Classic 8086 vs V30 detection: ZF=1 before MUL remains 1 after MUL
    cpu.zf = 1;
    cpu.set_reg8(REG_AL, 0x40);
    // F6 E0 = MUL AL
    write_code(&mut bus, cpu.seg_regs[REG_CS], 0x0000, &[0xE0]);
    cpu.ip = 0x0000;
    cpu.xF6(&mut bus);
    assert_eq!(cpu.regs[REG_AX], 0x1000);
    assert_eq!(cpu.zf, 1);
    assert_eq!(cpu.cf, 1);
    assert_eq!(cpu.of, 1);
}

#[test]
fn v30_d6_is_xlat_alias() {
    let (mut cpu, mut bus) = setup_test_env();
    cpu.regs[REG_BX] = 0x0100;
    cpu.set_reg8(REG_AL, 0x05);
    cpu.cf = 1; // If SALC were executed, AL would become 0xFF
    bus.write_segment_u8(cpu.seg_regs[REG_DS], 0x0105, 0x42);
    cpu.xD6(&mut bus);
    assert_eq!(cpu.reg8(REG_AL), 0x42);
}

#[test]
fn v30_div_zero_pushes_next_ip() {
    let (mut cpu, mut bus) = setup_test_env();
    // Install INT 0 handler at 5000:0020
    bus.write_segment_u16(0, 0x0000, 0x0020);
    bus.write_segment_u16(0, 0x0002, 0x5000);

    cpu.regs[REG_AX] = 0x0010;
    cpu.set_reg8(REG_CL, 0x00);
    // F6 F1 = DIV CL (2 bytes at 1000:0010..0012; first_ip=0x0010, after fetch ip=0x0011)
    write_code(&mut bus, cpu.seg_regs[REG_CS], 0x0011, &[0xF1]);
    cpu.first_ip = 0x0010;
    cpu.ip = 0x0011;
    cpu.xF6(&mut bus);

    assert_eq!(cpu.seg_regs[REG_CS], 0x5000);
    assert_eq!(cpu.ip, 0x0020);
    let pushed_ip = cpu.pop(&mut bus);
    assert_eq!(pushed_ip, 0x0012); // Next instruction IP, NOT first_ip (0x0010)
}

#[test]
fn v30_0f_bitops_test1_set1_clr1_not1() {
    let (mut cpu, mut bus) = setup_test_env();
    cpu.set_reg8(REG_AL, 0x00);
    // 0F 1C C0 03 = SET1 AL, 3
    write_code(&mut bus, cpu.seg_regs[REG_CS], 0x0000, &[0x1C, 0xC0, 0x03]);
    cpu.ip = 0x0000;
    cpu.x0F(&mut bus);
    assert_eq!(cpu.reg8(REG_AL), 0x08);

    // 0F 18 C0 03 = TEST1 AL, 3 -> bit is 1 so ZF = 0
    write_code(&mut bus, cpu.seg_regs[REG_CS], 0x0010, &[0x18, 0xC0, 0x03]);
    cpu.ip = 0x0010;
    cpu.x0F(&mut bus);
    assert_eq!(cpu.zf, 0);
    assert_eq!(cpu.cf, 0);
    assert_eq!(cpu.of, 0);

    // 0F 1E C0 03 = NOT1 AL, 3 -> AL becomes 0x00
    write_code(&mut bus, cpu.seg_regs[REG_CS], 0x0020, &[0x1E, 0xC0, 0x03]);
    cpu.ip = 0x0020;
    cpu.x0F(&mut bus);
    assert_eq!(cpu.reg8(REG_AL), 0x00);

    // 0F 18 C0 03 = TEST1 AL, 3 -> bit is 0 so ZF = 1
    cpu.ip = 0x0010;
    cpu.x0F(&mut bus);
    assert_eq!(cpu.zf, 1);
}

#[test]
fn v30_0f_rol4_and_ror4() {
    let (mut cpu, mut bus) = setup_test_env();
    // AL = 0xA1, BL = 0x23 -> ROL4 BL => AL = 0xA2, BL = 0x31
    cpu.set_reg8(REG_AL, 0xA1);
    cpu.regs[REG_BX] = 0x0023;
    write_code(&mut bus, cpu.seg_regs[REG_CS], 0x0000, &[0x28, 0xC3]);
    cpu.ip = 0x0000;
    cpu.x0F(&mut bus);
    assert_eq!(cpu.reg8(REG_AL), 0xA2);
    assert_eq!(cpu.regs[REG_BX] & 0xFF, 0x31);

    // ROR4 BL restores AL = 0xA1, BL = 0x23
    write_code(&mut bus, cpu.seg_regs[REG_CS], 0x0010, &[0x2A, 0xC3]);
    cpu.ip = 0x0010;
    cpu.x0F(&mut bus);
    assert_eq!(cpu.reg8(REG_AL), 0xA1);
    assert_eq!(cpu.regs[REG_BX] & 0xFF, 0x23);
}

#[test]
fn v30_0f_add4s_and_sub4s() {
    let (mut cpu, mut bus) = setup_test_env();
    // 4-digit packed BCD: ES:[DI]=1234 (0x34, 0x12) + DS:[SI]=5678 (0x78, 0x56) = 6912 (0x12, 0x69)
    cpu.regs[REG_SI] = 0x0010;
    cpu.regs[REG_DI] = 0x0020;
    cpu.set_reg8(REG_CL, 4);
    bus.write_segment_u8(cpu.seg_regs[REG_DS], 0x0010, 0x78);
    bus.write_segment_u8(cpu.seg_regs[REG_DS], 0x0011, 0x56);
    bus.write_segment_u8(cpu.seg_regs[REG_ES], 0x0020, 0x34);
    bus.write_segment_u8(cpu.seg_regs[REG_ES], 0x0021, 0x12);

    write_code(&mut bus, cpu.seg_regs[REG_CS], 0x0000, &[0x20]); // ADD4S
    cpu.ip = 0x0000;
    cpu.x0F(&mut bus);
    assert_eq!(bus.read_segment_u8(cpu.seg_regs[REG_ES], 0x0020), 0x12);
    assert_eq!(bus.read_segment_u8(cpu.seg_regs[REG_ES], 0x0021), 0x69);
    assert_eq!(cpu.cf, 0);
    assert_eq!(cpu.zf, 0);
    assert_eq!(cpu.regs[REG_SI], 0x0010); // SI/DI unchanged
    assert_eq!(cpu.regs[REG_DI], 0x0020);

    // SUB4S: 6912 - 5678 = 1234
    write_code(&mut bus, cpu.seg_regs[REG_CS], 0x0002, &[0x22]); // SUB4S
    cpu.ip = 0x0002;
    cpu.x0F(&mut bus);
    assert_eq!(bus.read_segment_u8(cpu.seg_regs[REG_ES], 0x0020), 0x34);
    assert_eq!(bus.read_segment_u8(cpu.seg_regs[REG_ES], 0x0021), 0x12);
    assert_eq!(cpu.cf, 0);
    assert_eq!(cpu.zf, 0);
}

#[test]
fn v30_0f_ins_and_ext_bitfield_across_word_boundary() {
    let (mut cpu, mut bus) = setup_test_env();
    // Insert 8 bits (0x00AB) at bit pos 12 of ES:[0000] -> spans w0[15:12]=0xB and w1[3:0]=0xA
    cpu.regs[REG_DI] = 0x0000;
    cpu.regs[REG_AX] = 0x00AB;
    cpu.set_reg8(REG_CL, 12); // pos = 12
    bus.write_segment_u16(cpu.seg_regs[REG_ES], 0x0000, 0x0000);
    bus.write_segment_u16(cpu.seg_regs[REG_ES], 0x0002, 0x0000);

    // 0F 39 C1 07 = INS CL, 7 (len = 8)
    write_code(&mut bus, cpu.seg_regs[REG_CS], 0x0000, &[0x39, 0xC1, 0x07]);
    cpu.ip = 0x0000;
    cpu.x0F(&mut bus);
    assert_eq!(bus.read_segment_u16(cpu.seg_regs[REG_ES], 0x0000), 0xB000);
    assert_eq!(bus.read_segment_u16(cpu.seg_regs[REG_ES], 0x0002), 0x000A);
    assert_eq!(cpu.regs[REG_DI], 0x0002);
    assert_eq!(cpu.reg8(REG_CL), 4); // (12 + 8) & 15 == 4

    // Extract back via EXT CL, 7 from DS=ES:[0000]
    cpu.use_seg = cpu.seg_regs[REG_ES];
    cpu.regs[REG_SI] = 0x0000;
    cpu.regs[REG_AX] = 0xFFFF;
    cpu.set_reg8(REG_CL, 12);
    write_code(&mut bus, cpu.seg_regs[REG_CS], 0x0010, &[0x3B, 0xC1, 0x07]);
    cpu.ip = 0x0010;
    cpu.x0F(&mut bus);
    assert_eq!(cpu.regs[REG_AX], 0x00AB);
    assert_eq!(cpu.regs[REG_SI], 0x0002);
    assert_eq!(cpu.reg8(REG_CL), 4);
}

#[test]
fn v30_repnc_and_repc_string_behavior() {
    let (mut cpu, mut bus) = setup_test_env();
    // REPNC CMPSB: stops when CF == 1 (i.e. [DS:SI] < [ES:DI])
    cpu.regs[REG_SI] = 0x0000;
    cpu.regs[REG_DI] = 0x0000;
    cpu.regs[REG_CX] = 3;
    bus.write_segment_u8(cpu.seg_regs[REG_DS], 0x0000, 10);
    bus.write_segment_u8(cpu.seg_regs[REG_ES], 0x0000, 5); // 10 - 5 => CF=0 (continue)
    bus.write_segment_u8(cpu.seg_regs[REG_DS], 0x0001, 2);
    bus.write_segment_u8(cpu.seg_regs[REG_ES], 0x0001, 8); // 2 - 8 => CF=1 (stop!)

    cpu.first_ip = 0x0050;
    cpu.ip = 0x0052;
    cpu.rep_type = REP_NC;
    cpu.xA6(&mut bus);
    assert_eq!(cpu.regs[REG_CX], 2);
    assert_eq!(cpu.ip, 0x0050); // rewound to continue

    cpu.ip = 0x0052;
    cpu.rep_type = REP_NC;
    cpu.xA6(&mut bus);
    assert_eq!(cpu.regs[REG_CX], 1);
    assert_eq!(cpu.cf, 1);
    assert_eq!(cpu.ip, 0x0052); // stopped because CF==1

    // REPC CMPSB: stops when CF == 0
    cpu.regs[REG_SI] = 0x0000;
    cpu.regs[REG_DI] = 0x0000;
    cpu.regs[REG_CX] = 2;
    cpu.ip = 0x0062;
    cpu.first_ip = 0x0060;
    cpu.rep_type = REP_C;
    cpu.xA6(&mut bus);
    assert_eq!(cpu.cf, 0);
    assert_eq!(cpu.regs[REG_CX], 1);
    assert_eq!(cpu.ip, 0x0062); // stopped immediately because CF==0
}
