// SPDX-License-Identifier: GPL-2.0-or-later

use super::{
    cpu::REG_CS, modules::disk::BiosDisk, Machine, MachineConfig, MachineKind, Pc98Config,
};
use crate::types::{PC98_BIOS_ROM_SIZE, PC98_DEFAULT_SPEED, PC98_ITF_ROM_SIZE};
use std::collections::VecDeque;
use std::path::Path;

fn make_pc98_machine(bios: Vec<u8>, itf: Vec<u8>) -> Machine {
    let config = MachineConfig {
        kind: MachineKind::Pc98,
        speed: PC98_DEFAULT_SPEED,
        mem_configs: Vec::new(),
        attributes: Vec::new(),
        pc98: Pc98Config {
            bios_data: Some(bios),
            itf_data: Some(itf),
            ..Pc98Config::default()
        },
        ..MachineConfig::default()
    };
    let mut m = Machine::new();
    m.init(config, BiosDisk::new());
    m
}

#[test]
fn pc98_memory_map_rom_protection_itf_bank_and_plane_e() {
    let mut bios = vec![0xBB; PC98_BIOS_ROM_SIZE];
    bios[0x00000] = 0xB1; // 0xE8000
    bios[0x10000] = 0xB2; // 0xF8000 (BIOS)

    let mut itf = vec![0xAA; PC98_ITF_ROM_SIZE];
    itf[0x0000] = 0x1F; // 0xF8000 (ITF)
    itf[0x7FF0..0x7FF5].copy_from_slice(&[0xEA, 0x00, 0x00, 0x00, 0xF8]);

    let mut m = make_pc98_machine(bios, itf);

    m.data_bus.write8(0x00000, 0x5A);
    m.data_bus.write8(0x9FFFF, 0xA5);
    assert_eq!(m.data_bus.read8(0x00000), 0x5A);
    assert_eq!(m.data_bus.read8(0x9FFFF), 0xA5);

    m.data_bus.write8(0xA0000, 0x41);
    m.data_bus.write8(0xA8000, 0x11);
    m.data_bus.write8(0xB8000, 0x22);
    assert_eq!(m.data_bus.read8(0xA0000), 0x41);
    assert_eq!(m.data_bus.read8(0xA8000), 0x11);
    assert_eq!(m.data_bus.read8(0xB8000), 0x22);

    m.data_bus.write8(0xE0000, 0x77);
    assert_eq!(m.data_bus.read8(0xE0000), 0xFF);
    m.data_bus.write_port_u8(0x6A, 0x01);
    m.data_bus.write8(0xE0000, 0x77);
    assert_eq!(m.data_bus.read8(0xE0000), 0x77);
    m.data_bus.write_port_u8(0x6A, 0x00);
    assert_eq!(m.data_bus.read8(0xE0000), 0xFF);

    assert!(m.data_bus.is_itf_bank());
    assert_eq!(m.data_bus.read8(0xE8000), 0xB1);
    assert_eq!(m.data_bus.read8(0xF8000), 0x1F);
    assert_eq!(m.data_bus.read8(0xFFFF0), 0xEA);
    m.data_bus.write8(0xF8000, 0x00);
    assert_eq!(m.data_bus.read8(0xF8000), 0x1F);

    m.data_bus.write_port_u8(0x043D, 0x12);
    assert!(!m.data_bus.is_itf_bank());
    assert_eq!(m.data_bus.read8(0xF8000), 0xB2);

    m.data_bus.write_port_u8(0x043D, 0x10);
    assert!(m.data_bus.is_itf_bank());
    assert_eq!(m.data_bus.read8(0xF8000), 0x1F);
}

#[test]
fn pc98_chipset_wiring_smoke_test() {
    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    let mut m = make_pc98_machine(bios, itf);

    assert_eq!(m.data_bus.read_port_u8(0x42), 0x96);
    assert_eq!(m.data_bus.read_port_u8(0x31), 0xE3);
    assert_eq!(m.data_bus.read_port_u8(0x35), 0xF9);
    assert_eq!(m.data_bus.read_port_u8(0xF2), 0xFF);
    m.data_bus.write_port_u8(0xF2, 0x00);
    assert_eq!(m.data_bus.read_port_u8(0xF2), 0xFE);
    assert_eq!(m.data_bus.read_port_u8(0x90), 0x80);
    assert_eq!(m.data_bus.read_port_u8(0x94), 0x44);
    assert_eq!(m.data_bus.read_port_u8(0xBE), 0xFB);
    assert_eq!(m.data_bus.read_port_u8(0x43), 0x85);
}

#[test]
fn pc98_real_itf_ux_post_advances() {
    let bios_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../roms98/pc9801ux/bios_ux.rom");
    let itf_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../roms98/pc9801ux/itf_ux.rom");
    if !bios_path.exists() || !itf_path.exists() {
        // Skip if the ROM environment is not configured
        return;
    }

    let bios = std::fs::read(&bios_path).expect("read bios_ux.rom");
    let itf = std::fs::read(&itf_path).expect("read itf_ux.rom");
    let mut m = make_pc98_machine(bios, itf);

    assert_eq!(m.cpu.seg_regs(REG_CS), 0xFFFF);
    assert_eq!(m.cpu.ip(), 0x0000);
    assert!(m.data_bus.is_itf_bank());

    let mut events = VecDeque::new();
    let mut saw_bios_bank = false;
    let mut saw_tvram_write = false;

    for _frame in 0..180 {
        m.execute_frame(&mut events);
        if !m.data_bus.is_itf_bank() {
            saw_bios_bank = true;
            break;
        }
        if !saw_tvram_write {
            for off in (0..0x1000u32).step_by(2) {
                let ch = m.data_bus.read8(0xA0000 + off);
                if ch != 0x00 && ch != 0x20 {
                    saw_tvram_write = true;
                    break;
                }
            }
        }
    }

    let mem_count_b = m.data_bus.read8(0x00401);
    assert!(
        saw_bios_bank || saw_tvram_write || mem_count_b > 0,
        "ITF POST did not advance: CS:IP={:04X}:{:04X}, itf_bank={}, [0:0401h]={:#04X}",
        m.cpu.seg_regs(REG_CS),
        m.cpu.ip(),
        m.data_bus.is_itf_bank(),
        mem_count_b
    );
}
