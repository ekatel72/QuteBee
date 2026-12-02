// SPDX-License-Identifier: GPL-2.0-or-later

use super::{
    cpu::REG_CS, modules::disk::BiosDisk, Machine, MachineConfig, MachineKind, Pc98Config,
};
use crate::{
    machine::Pc98FddImage,
    types::{PC98_BIOS_ROM_SIZE, PC98_DEFAULT_SPEED, PC98_ITF_ROM_SIZE},
};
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
    let bios_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../roms98/mixed/bios_ux.rom");
    let itf_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../roms98/mixed/itf_ux.rom");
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

#[test]
fn pc98_p4_cg_window_and_msw_protection() {
    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    let mut m = make_pc98_machine(bios, itf);

    m.data_bus.write8(0xA2000, 0xE1);
    m.data_bus.write8(0xA2001, 0x55);
    assert_eq!(m.data_bus.read8(0xA2000), 0xE1);
    assert_eq!(m.data_bus.read8(0xA2001), 0x00);

    m.data_bus.write8(0xA3FE2, 0xAB);
    assert_eq!(m.data_bus.read8(0xA3FE2), 0x48);
    m.data_bus.write_port_u8(0x68, 0x0D);
    m.data_bus.write8(0xA3FE2, 0xAB);
    assert_eq!(m.data_bus.read8(0xA3FE2), 0xAB);
    m.data_bus.write_port_u8(0x68, 0x0C);
    m.data_bus.write8(0xA3FE2, 0x11);
    assert_eq!(m.data_bus.read8(0xA3FE2), 0xAB);

    m.data_bus.write_port_u8(0xA1, 0x21);
    m.data_bus.write_port_u8(0xA3, 0x56);
    m.data_bus.write_port_u8(0xA5, 0x20);
    m.data_bus.write8(0xA4001, 0xC3); // row 0
    assert_eq!(m.data_bus.read8(0xA4001), 0xC3);
    assert_eq!(m.data_bus.read_port_u8(0xA9), 0xC3);
}

#[test]
fn pc98_p4_real_rom_renders_japanese_bios_text() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../roms98/mixed");
    let bios_path = base.join("bios_ux.rom");
    let itf_path = base.join("itf_ux.rom");
    let font_path = base.join("font_ux.rom");
    if !bios_path.exists() || !itf_path.exists() || !font_path.exists() {
        return;
    }

    let config = MachineConfig {
        kind: MachineKind::Pc98,
        speed: PC98_DEFAULT_SPEED,
        mem_configs: Vec::new(),
        attributes: Vec::new(),
        pc98: Pc98Config {
            bios_data: Some(std::fs::read(&bios_path).expect("read bios_ux.rom")),
            itf_data: Some(std::fs::read(&itf_path).expect("read itf_ux.rom")),
            font_data: Some(std::fs::read(&font_path).expect("read font_ux.rom")),
            ..Pc98Config::default()
        },
        ..MachineConfig::default()
    };
    let mut m = Machine::new();
    m.init(config, BiosDisk::new());

    let mut events = VecDeque::new();
    let mut max_nonblack_pixels = 0usize;
    let mut saw_kanji_in_tvram = false;

    for _frame in 0..240 {
        m.execute_frame(&mut events);
        m.data_bus.render_vga();
        if let Some((fb, _stride, w, h)) = m.data_bus.vga_texture_data() {
            assert_eq!((w, h), (640, 400));
            let nonblack = fb.iter().filter(|&&px| px != 0xFF00_0000).count();
            max_nonblack_pixels = max_nonblack_pixels.max(nonblack);
        }
        if !saw_kanji_in_tvram {
            for cell in 0..2000u32 {
                let hi = m.data_bus.read8(0xA0000 + cell * 2 + 1);
                if hi != 0 {
                    saw_kanji_in_tvram = true;
                    break;
                }
            }
        }
        if !m.data_bus.is_itf_bank() && max_nonblack_pixels > 500 && saw_kanji_in_tvram {
            break;
        }
    }

    assert!(
        max_nonblack_pixels > 100,
        "Expected visible text pixels on 640x400 framebuffer, got max_nonblack={max_nonblack_pixels}"
    );
}

fn verify_pc98_bios_reads_ipl_from_image(image_rel: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let rom_dir = root.join("roms98/mixed");
    let bios_path = rom_dir.join("bios_ux.rom");
    let itf_path = rom_dir.join("itf_ux.rom");
    let font_path = rom_dir.join("font_ux.rom");
    let fdd_path = root.join(image_rel);
    if !bios_path.exists() || !itf_path.exists() || !font_path.exists() || !fdd_path.exists() {
        return;
    }

    let config = MachineConfig {
        kind: MachineKind::Pc98,
        speed: PC98_DEFAULT_SPEED,
        mem_configs: Vec::new(),
        attributes: Vec::new(),
        pc98: Pc98Config {
            bios_data: Some(std::fs::read(&bios_path).expect("read bios_ux.rom")),
            itf_data: Some(std::fs::read(&itf_path).expect("read itf_ux.rom")),
            font_data: Some(std::fs::read(&font_path).expect("read font_ux.rom")),
            fd0_data: Some(Pc98FddImage {
                data: std::fs::read(&fdd_path).expect("read floppy image"),
                path: None,
            }),
            ..Pc98Config::default()
        },
        ..MachineConfig::default()
    };

    let mut m = Machine::new();
    m.init(config, BiosDisk::new());

    let mut events = VecDeque::new();
    let mut ipl_loaded = false;

    for _frame in 0..360 {
        m.execute_frame(&mut events);
        let sig: [u8; 8] = std::array::from_fn(|i| m.data_bus.read8(0x1FC03 + i as u32));
        if &sig == b"NEC 2.00" {
            ipl_loaded = true;
            break;
        }
    }

    assert!(
        ipl_loaded,
        "BIOS did not load MS-DOS 3.3 IPL to 1FC0:0000 from {image_rel} (CS:IP={:04X}:{:04X}, itf={})",
        m.cpu.seg_regs(REG_CS),
        m.cpu.ip(),
        m.data_bus.is_itf_bank()
    );
}

#[test]
fn pc98_p5_bios_boots_msdos33_from_fdi() {
    verify_pc98_bios_reads_ipl_from_image("bin98/msdos33/dos33-1.fdi");
}

#[test]
fn pc98_p5_bios_boots_msdos33_from_d88() {
    verify_pc98_bios_reads_ipl_from_image("bin98/msdos33/dos33-1.D88");
}

fn push_pc98_key_tap(events: &mut VecDeque<crate::sync_state::EmuInputEvent>, make_code: u8) {
    use crate::sync_state::{EmuInputEvent, EmuInputKind};
    events.push_back(EmuInputEvent {
        kind: EmuInputKind::Key,
        timestamp_ms: 0,
        fire_cycle: 0,
        scan_code: make_code,
        pressed: true,
        x_rel: 0,
        y_rel: 0,
    });
    events.push_back(EmuInputEvent {
        kind: EmuInputKind::Key,
        timestamp_ms: 0,
        fire_cycle: 0,
        scan_code: make_code | 0x80,
        pressed: false,
        x_rel: 0,
        y_rel: 0,
    });
}

fn read_pc98_tvram_ascii(m: &mut Machine) -> String {
    let mut out = String::new();
    for row in 0..25u32 {
        let mut line = String::new();
        for col in 0..80u32 {
            let addr = 0xA0000 + (row * 80 + col) * 2;
            let lo = m.data_bus.read8(addr);
            let hi = m.data_bus.read8(addr + 1);
            if hi == 0 && (0x20..=0x7E).contains(&lo) {
                line.push(lo as char);
            } else {
                line.push(' ');
            }
        }
        let trimmed = line.trim_end();
        if !trimmed.is_empty() {
            out.push_str(trimmed);
            out.push('\n');
        }
    }
    out
}

#[test]
fn pc98_p6_beep_produces_audible_waveform_during_bios_boot() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let rom_dir = root.join("roms98/mixed");
    let bios_path = rom_dir.join("bios_ux.rom");
    let itf_path = rom_dir.join("itf_ux.rom");
    if !bios_path.exists() || !itf_path.exists() {
        return;
    }

    let mut m = make_pc98_machine(
        std::fs::read(&bios_path).expect("read bios_ux.rom"),
        std::fs::read(&itf_path).expect("read itf_ux.rom"),
    );

    let mut events = VecDeque::new();
    let mut peak_beep = 0.0f32;
    let mut audible_frames = 0usize;
    let mut silent_frames_after_beep = 0usize;

    for _frame in 0..240 {
        m.execute_frame(&mut events);
        let samples = m.drain_audio_samples();
        assert!(
            !samples.is_empty(),
            "PC-98 audio stream should produce samples"
        );
        let frame_peak = samples.iter().fold(0.0f32, |acc, &v| acc.max(v.abs()));
        if frame_peak > 0.05 {
            audible_frames += 1;
            peak_beep = peak_beep.max(frame_peak);
        } else if audible_frames > 0 && frame_peak < 0.01 {
            silent_frames_after_beep += 1;
        }
    }

    assert!(
        peak_beep > 0.05 && audible_frames >= 2,
        "Expected audible BIOS startup Pi-Po beep, got peak={peak_beep}, audible_frames={audible_frames}"
    );
    assert!(
        silent_frames_after_beep >= 5,
        "Expected beep to mute back to silence after BIOS startup, got silent_after={silent_frames_after_beep}"
    );
}

#[test]
fn pc98_p6_msdos33_boots_to_prompt_and_executes_command() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let rom_dir = root.join("roms98/mixed");
    let bios_path = rom_dir.join("bios_ux.rom");
    let itf_path = rom_dir.join("itf_ux.rom");
    let font_path = rom_dir.join("font_ux.rom");
    let fdd_path = root.join("bin98/msdos33/dos33-1.fdi");
    if !bios_path.exists() || !itf_path.exists() || !font_path.exists() || !fdd_path.exists() {
        return;
    }

    let config = MachineConfig {
        kind: MachineKind::Pc98,
        speed: PC98_DEFAULT_SPEED,
        mem_configs: Vec::new(),
        attributes: Vec::new(),
        pc98: Pc98Config {
            bios_data: Some(std::fs::read(&bios_path).expect("read bios_ux.rom")),
            itf_data: Some(std::fs::read(&itf_path).expect("read itf_ux.rom")),
            font_data: Some(std::fs::read(&font_path).expect("read font_ux.rom")),
            fd0_data: Some(Pc98FddImage {
                data: std::fs::read(&fdd_path).expect("read dos33-1.fdi"),
                path: None,
            }),
            ..Pc98Config::default()
        },
        ..MachineConfig::default()
    };

    let mut m = Machine::new();
    m.init(config, BiosDisk::new());

    let mut events = VecDeque::new();
    // 1. Boot through ITF -> BIOS -> MS-DOS 3.3 -> INSTDOS
    for _ in 0..360 {
        m.execute_frame(&mut events);
    }

    // 2. Press ESC (0x00) -> Enter (0x1C) to abort INSTDOS, which starts MENU v2.41
    push_pc98_key_tap(&mut events, 0x00);
    for _ in 0..30 {
        m.execute_frame(&mut events);
    }
    push_pc98_key_tap(&mut events, 0x1C);
    for _ in 0..60 {
        m.execute_frame(&mut events);
    }

    // 3. Exit MENU v2.41 via CTRL+C (CTRL=0x74, C=0x2B) to reach raw COMMAND.COM A> prompt
    use crate::sync_state::{EmuInputEvent, EmuInputKind};
    let push_key = |q: &mut VecDeque<EmuInputEvent>, code: u8, pressed: bool| {
        q.push_back(EmuInputEvent {
            kind: EmuInputKind::Key,
            timestamp_ms: 0,
            fire_cycle: 0,
            scan_code: if pressed { code } else { code | 0x80 },
            pressed,
            x_rel: 0,
            y_rel: 0,
        });
    };
    push_key(&mut events, 0x74, true); // CTRL down
    for _ in 0..3 {
        m.execute_frame(&mut events);
    }
    push_pc98_key_tap(&mut events, 0x2B); // C tap
    for _ in 0..5 {
        m.execute_frame(&mut events);
    }
    push_key(&mut events, 0x74, false); // CTRL up
    for _ in 0..60 {
        m.execute_frame(&mut events);
    }
    let prompt_screen = read_pc98_tvram_ascii(&mut m);
    assert!(
        prompt_screen.contains("A>"),
        "Expected A> prompt after exiting MENU via CTRL+C, got:\n{prompt_screen}"
    );

    // 4. Type "VER" + Enter (V=0x2C, E=0x12, R=0x13, Enter=0x1C)
    for &code in &[0x2Cu8, 0x12, 0x13, 0x1C] {
        push_pc98_key_tap(&mut events, code);
        for _ in 0..5 {
            m.execute_frame(&mut events);
        }
    }
    for _ in 0..60 {
        m.execute_frame(&mut events);
    }
    let ver_screen = read_pc98_tvram_ascii(&mut m);
    assert!(
        ver_screen.contains("MS-DOS") && ver_screen.contains("3.30"),
        "Expected MS-DOS 3.30 version output after typing VER, got:\n{ver_screen}"
    );

    // 5. Type "DIR" + Enter (D=0x1F, I=0x17, R=0x13, Enter=0x1C)
    for &code in &[0x1Fu8, 0x17, 0x13, 0x1C] {
        push_pc98_key_tap(&mut events, code);
        for _ in 0..5 {
            m.execute_frame(&mut events);
        }
    }
    for _ in 0..180 {
        m.execute_frame(&mut events);
    }
    let dir_screen = read_pc98_tvram_ascii(&mut m);
    assert!(
        dir_screen.contains("AUTOEXEC") && dir_screen.contains("README"),
        "Expected directory listing after typing DIR, got:\n{dir_screen}"
    );
}
