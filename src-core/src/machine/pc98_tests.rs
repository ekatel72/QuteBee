// SPDX-License-Identifier: GPL-2.0-or-later

use super::{cpu::REG_CS, Machine, MachineConfig, Pc98Config};
use crate::{
    machine::Pc98FddImage,
    types::{PC98_BIOS_ROM_SIZE, PC98_DEFAULT_SPEED, PC98_ITF_ROM_SIZE},
};
use std::collections::VecDeque;
use std::path::Path;

fn make_pc98_machine(bios: Vec<u8>, itf: Vec<u8>) -> Machine {
    let config = MachineConfig {
        clock_mhz: PC98_DEFAULT_SPEED,
        pc98: Pc98Config {
            bios_data: Some(bios),
            itf_data: Some(itf),
            ..Pc98Config::default()
        },
    };
    let mut m = Machine::new();
    m.init(config);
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
        clock_mhz: PC98_DEFAULT_SPEED,
        pc98: Pc98Config {
            bios_data: Some(std::fs::read(&bios_path).expect("read bios_ux.rom")),
            itf_data: Some(std::fs::read(&itf_path).expect("read itf_ux.rom")),
            font_data: Some(std::fs::read(&font_path).expect("read font_ux.rom")),
            ..Pc98Config::default()
        },
    };
    let mut m = Machine::new();
    m.init(config);

    let mut events = VecDeque::new();
    let mut max_nonblack_pixels = 0usize;
    let mut saw_kanji_in_tvram = false;

    for _frame in 0..240 {
        m.execute_frame(&mut events);
        m.data_bus.render_screen();
        let (fb, _stride, w, h) = m.data_bus.texture_data();
        assert_eq!((w, h), (640, 400));
        let nonblack = fb.iter().filter(|&&px| px != 0xFF00_0000).count();
        max_nonblack_pixels = max_nonblack_pixels.max(nonblack);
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
        clock_mhz: PC98_DEFAULT_SPEED,
        pc98: Pc98Config {
            bios_data: Some(std::fs::read(&bios_path).expect("read bios_ux.rom")),
            itf_data: Some(std::fs::read(&itf_path).expect("read itf_ux.rom")),
            font_data: Some(std::fs::read(&font_path).expect("read font_ux.rom")),
            fd0_data: Some(Pc98FddImage {
                data: std::fs::read(&fdd_path).expect("read floppy image"),
                write_protected: false,
                path: None,
            }),
            ..Pc98Config::default()
        },
    };

    let mut m = Machine::new();
    m.init(config);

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
        clock_mhz: PC98_DEFAULT_SPEED,
        pc98: Pc98Config {
            bios_data: Some(std::fs::read(&bios_path).expect("read bios_ux.rom")),
            itf_data: Some(std::fs::read(&itf_path).expect("read itf_ux.rom")),
            font_data: Some(std::fs::read(&font_path).expect("read font_ux.rom")),
            fd0_data: Some(Pc98FddImage {
                data: std::fs::read(&fdd_path).expect("read dos33-1.fdi"),
                write_protected: false,
                path: None,
            }),
            ..Pc98Config::default()
        },
    };

    let mut m = Machine::new();
    m.init(config);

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

#[test]
fn pc98_p7_grcg_tdw_rmw_tcr_and_bank_switching() {
    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    let mut m = make_pc98_machine(bios, itf);

    // Enable analog 16-color mode so E plane (0xE0000..0xE7FFF) is accessible
    m.data_bus.write_port_u8(0x6A, 0x01);

    // 1. GRCG TDW (0x80): tile = [B=0xAA, R=0x55, G=0xF0, E=0x0F]
    m.data_bus.write_port_u8(0x7C, 0x80);
    assert_eq!(m.data_bus.read_port_u8(0x7C), 0x80);
    m.data_bus.write_port_u8(0x7E, 0xAA);
    m.data_bus.write_port_u8(0x7E, 0x55);
    m.data_bus.write_port_u8(0x7E, 0xF0);
    m.data_bus.write_port_u8(0x7E, 0x0F);

    // CPU write in TDW ignores CPU data and writes tiles to all 4 unmasked planes
    m.data_bus.write8(0xA8010, 0x00);

    // TCR read (CG=1, MODE=0): all 4 planes match tiles -> 0xFF
    assert_eq!(m.data_bus.read8(0xA8010), 0xFF);

    // Disable GRCG and verify each plane directly
    m.data_bus.write_port_u8(0x7C, 0x00);
    assert_eq!(m.data_bus.read8(0xA8010), 0xAA);
    assert_eq!(m.data_bus.read8(0xB0010), 0x55);
    assert_eq!(m.data_bus.read8(0xB8010), 0xF0);
    assert_eq!(m.data_bus.read8(0xE0010), 0x0F);

    // 2. GRCG RMW (0xC0 | mask_E=0x08 -> 0xC8): tiles = [0xFF, 0x00, 0xFF, 0xFF]
    m.data_bus.write_port_u8(0x7C, 0xC8);
    m.data_bus.write_port_u8(0x7E, 0xFF);
    m.data_bus.write_port_u8(0x7E, 0x00);
    m.data_bus.write_port_u8(0x7E, 0xFF);
    m.data_bus.write_port_u8(0x7E, 0xFF);
    m.data_bus.write8(0xA8010, 0x0F); // update low nibble only, E plane masked

    m.data_bus.write_port_u8(0x7C, 0x00);
    assert_eq!(m.data_bus.read8(0xA8010), 0xAF);
    assert_eq!(m.data_bus.read8(0xB0010), 0x50);
    assert_eq!(m.data_bus.read8(0xB8010), 0xFF);
    assert_eq!(m.data_bus.read8(0xE0010), 0x0F); // unchanged (masked)

    // 3. Access bank switching (port 0xA6): bank 1 is independent of bank 0
    m.data_bus.write_port_u8(0xA6, 1);
    assert_eq!(m.data_bus.read8(0xA8010), 0x00);
    m.data_bus.write8(0xA8010, 0x3C);
    assert_eq!(m.data_bus.read8(0xA8010), 0x3C);
    m.data_bus.write_port_u8(0xA6, 0);
    assert_eq!(m.data_bus.read8(0xA8010), 0xAF);
}

#[test]
fn pc98_p7_slave_gdc_vecte_and_framebuffer_compositing() {
    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    let mut m = make_pc98_machine(bios, itf);

    // 400-line graphics + analog 16-color + custom palette 15 = pure magenta 0xFFFF00FF
    m.data_bus.write_port_u8(0x68, 0x08); // 400-line graphics
    m.data_bus.write_port_u8(0x6A, 0x01); // analog 16-color
    m.data_bus.write_port_u8(0xA8, 15);
    m.data_bus.write_port_u8(0xAA, 0x00); // G=0
    m.data_bus.write_port_u8(0xAC, 0x0F); // R=15
    m.data_bus.write_port_u8(0xAE, 0x0F); // B=15

    // Slave GDC: CSRFORM lr=1, START, TEXTW pattern=0xFFFF, WDAT op=replace
    m.data_bus.write_port_u8(0xA2, 0x4B);
    m.data_bus.write_port_u8(0xA0, 0x00);
    m.data_bus.write_port_u8(0xA0, 0x00);
    m.data_bus.write_port_u8(0xA0, 0x00);
    m.data_bus.write_port_u8(0xA2, 0x0D); // Slave START

    // Enable GRCG RMW with all planes tile=0xFF (color 15) so Slave GDC draws in color 15
    m.data_bus.write_port_u8(0x7C, 0xC0);
    for _ in 0..4 {
        m.data_bus.write_port_u8(0x7E, 0xFF);
    }

    // CSRW = (x=16, y=20) on B plane (csrw = (1<<14) | (20*40 + 1) = 0x4321)
    let word_addr: u16 = 20 * 40 + 1;
    let csrw: u32 = (1 << 14) | (word_addr as u32);
    m.data_bus.write_port_u8(0xA2, 0x49); // CSRW
    m.data_bus.write_port_u8(0xA0, (csrw & 0xFF) as u8);
    m.data_bus.write_port_u8(0xA0, ((csrw >> 8) & 0xFF) as u8);
    m.data_bus.write_port_u8(0xA0, ((csrw >> 16) & 0xFF) as u8);

    // TEXTW = 0xFFFF
    m.data_bus.write_port_u8(0xA2, 0x78);
    m.data_bus.write_port_u8(0xA0, 0xFF);
    m.data_bus.write_port_u8(0xA0, 0xFF);

    // WDAT op=replace (0x20), VECTW horizontal line (ope=0x08 | dir=2, dc=15 -> 16px)
    m.data_bus.write_port_u8(0xA2, 0x20);
    m.data_bus.write_port_u8(0xA2, 0x4C); // VECTW
    m.data_bus.write_port_u8(0xA0, 0x08 | 2); // line, dir=2 (+x)
    m.data_bus.write_port_u8(0xA0, 15); // dc lo
    m.data_bus.write_port_u8(0xA0, 0); // dc hi
    m.data_bus.write_port_u8(0xA0, 0); // d lo
    m.data_bus.write_port_u8(0xA0, 0); // d hi
    m.data_bus.write_port_u8(0xA0, 0); // d2 lo
    m.data_bus.write_port_u8(0xA0, 0); // d2 hi
    m.data_bus.write_port_u8(0xA0, 0); // d1 lo
    m.data_bus.write_port_u8(0xA0, 0); // d1 hi
    m.data_bus.write_port_u8(0xA0, 0); // dm lo
    m.data_bus.write_port_u8(0xA0, 0); // dm hi
    m.data_bus.write_port_u8(0xA2, 0x6C); // VECTE

    // Render framebuffer and verify pixels (16..32, 20) are magenta (color 15)
    m.data_bus.render_screen();
    let (fb, _stride, w, h) = m.data_bus.texture_data();
    assert_eq!((w, h), (640, 400));
    let row = 20 * 640;
    assert_eq!(fb[row + 15], 0xFF00_0000);
    for x in 16..32 {
        assert_eq!(fb[row + x], 0xFFFF_00FF, "pixel ({x}, 20) mismatch");
    }
    assert_eq!(fb[row + 32], 0xFF00_0000);
}

#[test]
fn pc98_p8_egc_mode2_gating_shifted_blit_and_render() {
    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    let mut m = make_pc98_machine(bios, itf);

    // 400-line graphics + analog 16-color + Slave GDC START (lr=1)
    m.data_bus.write_port_u8(0x68, 0x08);
    m.data_bus.write_port_u8(0x6A, 0x01);
    m.data_bus.write_port_u8(0xA2, 0x4B);
    m.data_bus.write_port_u8(0xA0, 0x00);
    m.data_bus.write_port_u8(0xA0, 0x00);
    m.data_bus.write_port_u8(0xA0, 0x00);
    m.data_bus.write_port_u8(0xA2, 0x0D);

    // Set palette 9 (B=1, E=1) to pure blue 0xFF0000FF, palette 12 (G=1, E=1) to pure green 0xFF00FF00
    m.data_bus.write_port_u8(0xA8, 9);
    m.data_bus.write_port_u8(0xAA, 0x00);
    m.data_bus.write_port_u8(0xAC, 0x00);
    m.data_bus.write_port_u8(0xAE, 0x0F);

    m.data_bus.write_port_u8(0xA8, 12);
    m.data_bus.write_port_u8(0xAA, 0x0F);
    m.data_bus.write_port_u8(0xAC, 0x00);
    m.data_bus.write_port_u8(0xAE, 0x00);

    // Paint 8 pixels at (x=0..8, y=0) with color 9 (B=0xFF, E=0xFF) via direct VRAM
    m.data_bus.write8(0xA8000, 0xFF);
    m.data_bus.write8(0xE0000, 0xFF);

    // Enable EGC mode via standard 0x6A sequence: 0x07 (unlock) -> 0x05 (EGC ON) -> 0x06 (lock)
    m.data_bus.write_port_u8(0x6A, 0x07);
    m.data_bus.write_port_u8(0x6A, 0x05);
    m.data_bus.write_port_u8(0x6A, 0x06);

    // Configure EGC registers (16-bit writes to 0x04A0..0x04AE) while 0x7C CG=0
    m.data_bus.write_port_u16(0x04A0, 0xFFF0); // enable all 4 planes
    m.data_bus.write_port_u16(0x04A2, 0x00FF); // patreg/src
    m.data_bus.write_port_u16(0x04A4, 0x08F0); // ROP=0xF0 (copy src), VRAM->shifter
    m.data_bus.write_port_u16(0x04A8, 0xFFFF); // mask all bits
    m.data_bus.write_port_u16(0x04AC, 0x0030); // asc, dstbit=3, srcbit=0 (shift right 3px)
    m.data_bus.write_port_u16(0x04AE, 7); // 8 bits

    // While 0x7C bit7 (CG) = 0, VRAM access must remain direct (not EGC)
    m.data_bus.write8(0xA8000 + 80 * 10, 0x5A);
    assert_eq!(m.data_bus.read8(0xA8000 + 80 * 10), 0x5A);
    assert_eq!(m.data_bus.read8(0xE0000 + 80 * 10), 0x00);

    // Activate EGC by setting GRCG CG=1 (0x7C <- 0x80)
    m.data_bus.write_port_u8(0x7C, 0x80);

    // VRAM-to-VRAM 16-bit shifted blit from row 0 (x=0..8) to row 5 (x=3..11)
    let _ = m.data_bus.read16(0xA8000);
    m.data_bus.write16(0xA8000 + 80 * 5, 0);

    // Next: EGC CPU-to-VRAM ROP transparent sprite blit at row 6 (x=0..16) in color 12 (green)
    // Pre-fill row 6 with color 9 via EGC FG fill
    m.data_bus.write_port_u16(0x04A2, 0x40FF); // FG color source
    m.data_bus.write_port_u16(0x04A4, 0x1000); // direct FG fill
    m.data_bus.write_port_u16(0x04A6, 9); // color 9 (blue)
    m.data_bus.write16(0xA8000 + 80 * 6, 0);

    // Overlay CPU mask 0x0FF0 (byte0=0xF0 -> x=0..4, byte1=0x0F -> x=12..16) in color 12 (green)
    m.data_bus.write_port_u16(0x04A4, 0x0CAC); // ROP 0xAC ((src & pat) | (!src & dst)), CPU->shifter
    m.data_bus.write_port_u16(0x04A6, 12); // color 12 (green)
    m.data_bus.write_port_u16(0x04AC, 0x0000);
    m.data_bus.write_port_u16(0x04AE, 15);
    m.data_bus.write16(0xA8000 + 80 * 6, 0x0FF0);

    // Turn off GRCG/EGC CG bit and render framebuffer
    m.data_bus.write_port_u8(0x7C, 0x00);
    m.data_bus.render_screen();
    let (fb, _stride, w, h) = m.data_bus.texture_data();
    assert_eq!((w, h), (640, 400));

    // Row 5: shifted 8px blue bar at x=3..11
    let row5 = 5 * 640;
    assert_eq!(fb[row5 + 2], 0xFF00_0000);
    for x in 3..11 {
        assert_eq!(fb[row5 + x], 0xFF00_00FF, "row5 pixel ({x}, 5) mismatch");
    }
    assert_eq!(fb[row5 + 11], 0xFF00_0000);

    // Row 6: x=0..4 green, x=4..12 blue, x=12..16 green
    let row6 = 6 * 640;
    for x in 0..4 {
        assert_eq!(fb[row6 + x], 0xFF00_FF00, "row6 green left ({x})");
    }
    for x in 4..12 {
        assert_eq!(fb[row6 + x], 0xFF00_00FF, "row6 blue middle ({x})");
    }
    for x in 12..16 {
        assert_eq!(fb[row6 + x], 0xFF00_FF00, "row6 green right ({x})");
    }
}

#[test]
fn pc98_p8_egc_slave_gdc_draw_and_odd_word_access() {
    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    let mut m = make_pc98_machine(bios, itf);

    // Enable analog 16-color + EGC mode + CG=1
    m.data_bus.write_port_u8(0x6A, 0x01);
    m.data_bus.write_port_u8(0x6A, 0x07);
    m.data_bus.write_port_u8(0x6A, 0x05);
    m.data_bus.write_port_u8(0x6A, 0x06);
    m.data_bus.write_port_u8(0x7C, 0x80);

    // Configure EGC for Slave GDC drawing in color 11 (B=1, R=1, G=0, E=1) via ROP 0xAC (CPU/GDC bitmask)
    m.data_bus.write_port_u16(0x04A0, 0xFFF0);
    m.data_bus.write_port_u16(0x04A2, 0x40FF); // FG color
    m.data_bus.write_port_u16(0x04A4, 0x0CAC); // ROP 0xAC, CPU/GDC -> shifter
    m.data_bus.write_port_u16(0x04A6, 11); // color 11 (B, R, E)
    m.data_bus.write_port_u16(0x04AC, 0x0000);
    m.data_bus.write_port_u16(0x04AE, 15);

    // Slave GDC: plot single pixel at (x=0, y=0) via VECTE (dc=0)
    let csrw: u32 = 1 << 14; // word_addr=0, B plane
    m.data_bus.write_port_u8(0xA2, 0x49);
    m.data_bus.write_port_u8(0xA0, (csrw & 0xFF) as u8);
    m.data_bus.write_port_u8(0xA0, ((csrw >> 8) & 0xFF) as u8);
    m.data_bus.write_port_u8(0xA0, ((csrw >> 16) & 0xFF) as u8);
    m.data_bus.write_port_u8(0xA2, 0x78);
    m.data_bus.write_port_u8(0xA0, 0xFF);
    m.data_bus.write_port_u8(0xA0, 0xFF);
    m.data_bus.write_port_u8(0xA2, 0x20);
    m.data_bus.write_port_u8(0xA2, 0x4C);
    m.data_bus.write_port_u8(0xA0, 0x08 | 2); // line, dc=0 -> 1 pixel
    for _ in 0..10 {
        m.data_bus.write_port_u8(0xA0, 0);
    }
    m.data_bus.write_port_u8(0xA2, 0x6C); // VECTE

    // Also test odd-address 16-bit write via EGC FG fill (color 5 = B+G at 0xA8021..0xA8023)
    m.data_bus.write_port_u16(0x04A4, 0x1000);
    m.data_bus.write_port_u16(0x04A6, 5);
    m.data_bus.write16(0xA8021, 0x0000);

    // Disable CG and verify planes directly
    m.data_bus.write_port_u8(0x7C, 0x00);
    assert_eq!(m.data_bus.read8(0xA8000), 0x80); // B
    assert_eq!(m.data_bus.read8(0xB0000), 0x80); // R
    assert_eq!(m.data_bus.read8(0xB8000), 0x00); // G
    assert_eq!(m.data_bus.read8(0xE0000), 0x80); // E

    assert_eq!(m.data_bus.read16(0xA8021), 0xFFFF); // B
    assert_eq!(m.data_bus.read16(0xB0021), 0x0000); // R
    assert_eq!(m.data_bus.read16(0xB8021), 0xFFFF); // G
    assert_eq!(m.data_bus.read16(0xE0021), 0x0000); // E
}

#[test]
fn pc98_p9_sound86_id_rom_opna_fm_ssg_and_timer_irq12() {
    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    let mut sound_rom = vec![0x00; crate::types::PC98_SOUND_ROM_SIZE];
    sound_rom[0x2E00..0x2E09]
        .copy_from_slice(&[0x01, 0x00, 0x00, 0x00, 0xD2, 0x00, 0x08, 0x00, 0xCB]);

    let config = MachineConfig {
        clock_mhz: PC98_DEFAULT_SPEED,
        pc98: Pc98Config {
            bios_data: Some(bios),
            itf_data: Some(itf),
            sound_data: Some(sound_rom),
            ..Pc98Config::default()
        },
    };
    let mut m = Machine::new();
    m.init(config);

    // 1. Sound BIOS ROM at 0xCC000..=0xCFFFF is readable and write-protected
    assert_eq!(m.data_bus.read8(0xCEE00), 0x01);
    assert_eq!(m.data_bus.read8(0xCEE04), 0xD2);
    m.data_bus.write8(0xCEE00, 0x99);
    assert_eq!(m.data_bus.read8(0xCEE00), 0x01);

    // 2. Board ID (0xA460), OPNA ID (reg 0xFF = 0x01), and IRQ12 ID (SSG reg 0x0E = 0xFF)
    assert_eq!(m.data_bus.read_port_u8(0xA460), 0x40);
    assert_eq!(m.data_bus.read_port_u8(0x018C), 0xFF); // extended disabled until 0xA460 bit0=1
    m.data_bus.write_port_u8(0xA460, 0x01);
    assert_eq!(m.data_bus.read_port_u8(0xA460), 0x41);
    assert_ne!(m.data_bus.read_port_u8(0x018C), 0xFF);

    m.data_bus.write_port_u8(0x0188, 0xFF);
    assert_eq!(m.data_bus.read_port_u8(0x018A), 0x01);
    m.data_bus.write_port_u8(0x0188, 0x0E);
    assert_eq!(m.data_bus.read_port_u8(0x018A), 0xFF);

    // 3. Play FM Ch0 (Left only) + SSG ChA (Centered) and verify stereo audio output
    let write_opna_lo = |bus: &mut super::data_bus::DataBus, reg: u8, val: u8| {
        bus.write_port_u8(0x0188, reg);
        bus.write_port_u8(0x018A, val);
    };
    write_opna_lo(&mut m.data_bus, 0x3C, 0x01); // Ch0 OP4 MUL=1
    write_opna_lo(&mut m.data_bus, 0x4C, 0x00); // TL=0
    write_opna_lo(&mut m.data_bus, 0x5C, 0x1F); // AR=31
    write_opna_lo(&mut m.data_bus, 0x6C, 0x00); // D1R=0
    write_opna_lo(&mut m.data_bus, 0x7C, 0x00); // D2R=0
    write_opna_lo(&mut m.data_bus, 0x8C, 0x0F); // SL=0, RR=15
    write_opna_lo(&mut m.data_bus, 0xB0, 0x07); // Alg 7
    write_opna_lo(&mut m.data_bus, 0xB4, 0x80); // L only
    write_opna_lo(&mut m.data_bus, 0xA4, 0x22);
    write_opna_lo(&mut m.data_bus, 0xA0, 0x9A);
    write_opna_lo(&mut m.data_bus, 0x28, 0x80); // Key-ON Ch0 OP4

    // 4. Enable OPNA Timer A (fast period) and unmask ONLY IRQ12 (Master IR7 + Slave IR4)
    m.data_bus.write_port_u8(0x02, 0x7F);
    m.data_bus.write_port_u8(0x0A, 0xEF);
    write_opna_lo(&mut m.data_bus, 0x24, 0xFC); // Timer A ~0.29 ms
    write_opna_lo(&mut m.data_bus, 0x25, 0x00);
    write_opna_lo(&mut m.data_bus, 0x27, 0x05); // Load + Enable Timer A

    let mut events = VecDeque::new();
    m.execute_frame(&mut events);
    let samples = m.drain_audio_samples();
    assert!(!samples.is_empty());

    let mut peak_l = 0.0f32;
    let mut peak_r = 0.0f32;
    for chunk in samples.as_chunks::<2>().0 {
        peak_l = peak_l.max(chunk[0].abs());
        peak_r = peak_r.max(chunk[1].abs());
    }
    assert!(
        peak_l > 0.05,
        "Expected audible FM left channel, got {peak_l}"
    );
    assert!(
        peak_r < 0.001,
        "Expected silent FM right channel when panned L, got {peak_r}"
    );

    // Timer A should have overflowed and raised IRQ12 -> INT 14h
    assert_eq!(m.data_bus.read_port_u8(0x0188) & 0x01, 0x01);
    assert_eq!(m.data_bus.pic8259_nextintr(), Some(0x14));
}

#[test]
fn pc98_p9_pcm86_fifo_stereo_playback_and_irq12() {
    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    let mut m = make_pc98_machine(bios, itf);

    // Unmask only IRQ12 (Master IR7 + Slave IR4)
    m.data_bus.write_port_u8(0x02, 0x7F);
    m.data_bus.write_port_u8(0x0A, 0xEF);

    // Configure 86PCM: 0dB vol, 22.05kHz (rate idx 2), 16-bit stereo, IRQ threshold 128 bytes
    m.data_bus.write_port_u8(0xA466, 0xA0);
    m.data_bus.write_port_u8(0xA468, 0x0A); // FIFO reset + rate 2
    m.data_bus.write_port_u8(0xA468, 0x02); // release reset
    m.data_bus.write_port_u8(0xA46A, 0x30); // 16-bit stereo
    m.data_bus.write_port_u8(0xA468, 0x22); // bit5=1 -> next 0xA46A sets FIFO threshold
    m.data_bus.write_port_u8(0xA46A, 0x00); // threshold = 128 bytes

    assert_eq!(m.data_bus.read_port_u8(0xA466) & 0x40, 0x40); // empty before writes

    // Push 256 stereo 16-bit BE frames (1024 bytes): L = +20000 (0x4E20), R = -20000 (0xB1E0)
    for _ in 0..256 {
        m.data_bus.write_port_u8(0xA46C, 0x4E);
        m.data_bus.write_port_u8(0xA46C, 0x20);
        m.data_bus.write_port_u8(0xA46C, 0xB1);
        m.data_bus.write_port_u8(0xA46C, 0xE0);
    }
    assert_eq!(m.data_bus.read_port_u8(0xA466) & 0xC0, 0x00);

    // Start playback with FIFO IRQ enabled (0x80 | 0x20 | 0x02 = 0xA2)
    m.data_bus.write_port_u8(0xA468, 0xA2);

    let mut events = VecDeque::new();
    m.execute_frame(&mut events);
    let samples = m.drain_audio_samples();

    let mut max_l = 0.0f32;
    let mut min_r = 0.0f32;
    for chunk in samples.as_chunks::<2>().0 {
        max_l = max_l.max(chunk[0]);
        min_r = min_r.min(chunk[1]);
    }
    assert!(
        max_l > 0.25,
        "Expected positive L 86PCM output, got {max_l}"
    );
    assert!(
        min_r < -0.25,
        "Expected negative R 86PCM output, got {min_r}"
    );

    // Within 1 frame (16.7ms @ 22.05kHz = 368 frames consumed > 256), FIFO dropped below threshold -> IRQ12
    assert_eq!(m.data_bus.read_port_u8(0xA468) & 0x10, 0x10);
    assert_eq!(m.data_bus.pic8259_nextintr(), Some(0x14));

    // Clear FIFO IRQ via falling edge of bit 4
    m.data_bus.write_port_u8(0xA468, 0xB2);
    m.data_bus.write_port_u8(0xA468, 0xA2);
    assert_eq!(m.data_bus.read_port_u8(0xA468) & 0x10, 0x00);
}

#[test]
fn pc98_p9_real_sound_ux_rom_and_rhythm_wavs_load_and_play() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../roms98/mixed");
    let bios_path = base.join("bios_ux.rom");
    let itf_path = base.join("itf_ux.rom");
    let sound_path = base.join("sound_ux.rom");
    let bd_path = base.join("2608_bd.wav");
    if !bios_path.exists() || !itf_path.exists() || !sound_path.exists() || !bd_path.exists() {
        return;
    }

    let config = MachineConfig {
        clock_mhz: PC98_DEFAULT_SPEED,
        pc98: Pc98Config {
            bios_data: Some(std::fs::read(&bios_path).expect("read bios_ux.rom")),
            itf_data: Some(std::fs::read(&itf_path).expect("read itf_ux.rom")),
            sound_data: Some(std::fs::read(&sound_path).expect("read sound_ux.rom")),
            rhythm_wavs: [
                Some(std::fs::read(&bd_path).expect("read 2608_bd.wav")),
                None,
                None,
                None,
                None,
                None,
            ],
            ..Pc98Config::default()
        },
    };
    let mut m = Machine::new();
    m.init(config);

    // Verify real sound_ux.rom NEC Sound BIOS signature at 0xCC000 + 0x2E00
    assert_eq!(m.data_bus.read8(0xCEE00), 0x01);
    assert_eq!(m.data_bus.read8(0xCEE04), 0xD2);

    // Enable OPNA extended mode and trigger BD rhythm sample
    m.data_bus.write_port_u8(0xA460, 0x01);
    m.data_bus.write_port_u8(0x0188, 0x11);
    m.data_bus.write_port_u8(0x018A, 0x3F); // total level max
    m.data_bus.write_port_u8(0x0188, 0x18);
    m.data_bus.write_port_u8(0x018A, 0xDF); // BD L+R max
    m.data_bus.write_port_u8(0x0188, 0x10);
    m.data_bus.write_port_u8(0x018A, 0x01); // Key-ON BD

    let mut events = VecDeque::new();
    m.execute_frame(&mut events);
    let samples = m.drain_audio_samples();
    let peak = samples.iter().fold(0.0f32, |acc, &v| acc.max(v.abs()));
    assert!(
        peak > 0.05,
        "Expected audible real 2608_bd.wav rhythm output, got peak={peak}"
    );
}

#[test]
fn pc98_beep_pwm_pcm_demodulates_cleanly_without_dc_drift() {
    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    let mut m = make_pc98_machine(bios, itf);

    // Configure PIT ch1 (BEEP) in Mode 0, LSB-only (0x50) and unmute BEEP (0x37 <- 0x06)
    m.data_bus.write_port_u8(0x77, 0x50);
    m.data_bus.write_port_u8(0x37, 0x06);

    // Feed 3 frames (50 ms) of 10 kHz PWM modulated by a 500 Hz sine wave,
    // interleaved with ch0 writes (0x71) to verify zero timestamp desync.
    let mut cpu_cycles = 0u64;
    let mut frame_samples: Vec<Vec<f32>> = Vec::new();
    for _frame in 0..3u64 {
        m.data_bus.reset_cycles(cpu_cycles);
        let frame_start = cpu_cycles;
        for pulse in 0..167u64 {
            let t_cyc = frame_start + pulse * 1000;
            let t_sec = t_cyc as f64 / 10_000_000.0;
            let duty = 0.5 + 0.35 * (2.0 * std::f64::consts::PI * 500.0 * t_sec).sin();
            let width = (duty * 245.0).round().clamp(5.0, 240.0) as u8;

            m.data_bus.update_timing(t_cyc);
            m.data_bus.write_port_u8(0x73, width);

            // Mid-pulse PIT tick + ch0 write to stress ch0/ch1 synchronization
            let mid_cyc = t_cyc + 500;
            m.data_bus.update_timing(mid_cyc);
            let _ = m.data_bus.pit8253_tick();
            if pulse % 4 == 0 {
                m.data_bus.write_port_u8(0x71, 0xFF);
            }
        }
        cpu_cycles = frame_start + 166_667;
        m.data_bus.update_timing(cpu_cycles);
        m.data_bus.pcspeaker_tick();
        frame_samples.push(m.data_bus.drain_audio_samples());
    }

    // Measure frames 1..3 (1600 stereo frames after startup transient)
    let mut mono: Vec<f32> = Vec::new();
    for f in &frame_samples[1..] {
        for ch in f.as_chunks::<2>().0 {
            mono.push(ch[0]);
        }
    }
    let peak = mono.iter().fold(0.0f32, |a, &v| a.max(v.abs()));
    assert!(
        peak > 0.03 && peak < 0.35,
        "Expected bounded demodulated BEEP PWM amplitude (0.03..0.35), got peak={peak}"
    );

    let dft_mag = |freq_hz: f64| -> f64 {
        let n = mono.len() as f64;
        let w = 2.0 * std::f64::consts::PI * freq_hz / crate::types::SAMPLE_RATE;
        let mut re = 0.0f64;
        let mut im = 0.0f64;
        for (i, &x) in mono.iter().enumerate() {
            let a = w * i as f64;
            re += x as f64 * a.cos();
            im -= x as f64 * a.sin();
        }
        2.0 * (re * re + im * im).sqrt() / n
    };

    let voice_500 = dft_mag(500.0);
    let carrier_10k = dft_mag(10_000.0);
    assert!(
        voice_500 > 0.03,
        "Expected strong 500Hz demodulated voice tone, got {voice_500}"
    );
    assert!(
        carrier_10k < voice_500 * 0.25,
        "Expected 10kHz PWM carrier suppressed relative to 500Hz voice: voice={voice_500:.4}, carrier={carrier_10k:.4}"
    );
}

#[test]
fn pc98_p14_bus_mouse_ports_nibbles_and_irq15h() {
    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    let mut m = make_pc98_machine(bios, itf);

    // Default: all buttons released (active low upper nibble).
    assert_eq!(m.data_bus.read_port_u8(0x7FD9) & 0xF0, 0xF0);

    // Advance the clock, move +0x23 in X, and latch via HC (Port C bit7)
    // rising edge after calc_mousexy() has delivered the movement.
    m.data_bus.update_timing(1_000_000);
    m.data_bus.pc98_mouse_move_event(0x23, 0x00);
    m.data_bus.write_port_u8(0x7FDD, 0x00); // HC=0
    m.data_bus.update_timing(11_000_000); // +1 second: full movement delivered
    m.data_bus.write_port_u8(0x7FDD, 0x80); // HC=1 -> latch
    assert_eq!(m.data_bus.read_port_u8(0x7FD9) & 0x0F, 0x03); // lower nibble
    m.data_bus.write_port_u8(0x7FDD, 0xA0); // HC=1 + upper nibble select
    assert_eq!(m.data_bus.read_port_u8(0x7FD9) & 0x0F, 0x02); // upper nibble

    // IRQ 13 fires while unmasked; slave ICW2=0x10 -> INT 10h+5 = 15h.
    m.data_bus.write_port_u8(0x0A, 0x51); // slave IMR: unmask IRQ13 (0x71 & !0x20)
    m.data_bus.pc98_mouse_tick();
    assert_eq!(m.data_bus.pic8259_nextintr(), Some(0x15));
}

#[test]
fn pc98_p12_soft_and_hard_reset_behavior() {
    use super::ResetKind;

    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    let mut m = make_pc98_machine(bios, itf);

    // Switch off ITF bank, modify RAM and Memory Switch (MSW)
    m.data_bus.write_port_u8(0x043D, 0x12);
    assert!(!m.data_bus.is_itf_bank());
    m.data_bus.write8(0x01000, 0x77);
    m.data_bus.write_port_u8(0x68, 0x0D); // enable MSW write
    m.data_bus.write8(0xA3FE2, 0xAB);
    assert_eq!(m.data_bus.read8(0xA3FE2), 0xAB);

    // Soft reset: ITF bank returns ON, CPU resets to FFFF:0000, main RAM cleared, MSW preserved
    m.reset(ResetKind::Soft).unwrap();
    assert!(m.data_bus.is_itf_bank());
    assert_eq!(m.cpu.seg_regs(REG_CS), 0xFFFF);
    assert_eq!(m.cpu.ip(), 0x0000);
    assert_eq!(m.data_bus.read8(0x01000), 0x00);
    assert_eq!(m.data_bus.read8(0xA3FE2), 0xAB);

    // Hard reset: MSW restored to PC98_DEFAULT_MEMSW (0x48)
    m.reset(ResetKind::Hard).unwrap();
    assert!(m.data_bus.is_itf_bank());
    assert_eq!(m.data_bus.read8(0xA3FE2), 0x48);
}

#[test]
fn pc98_p12_dmac_fdc_write_sector_and_flush_on_eject() {
    use crate::types::generate_temp_path_in;

    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    let mut m = make_pc98_machine(bios, itf);

    // Prepare a synthetic formatted 2HD FDI image on disk
    let tmp_path = generate_temp_path_in(&std::env::temp_dir(), "pc98_p12_dma_write");
    let mut fdi = vec![0u8; 4096 + 77 * 2 * 8 * 1024];
    fdi[4..8].copy_from_slice(&0x90u32.to_le_bytes());
    fdi[8..12].copy_from_slice(&4096u32.to_le_bytes());
    fdi[12..16].copy_from_slice(&(77 * 2 * 8 * 1024u32).to_le_bytes());
    fdi[16..20].copy_from_slice(&1024u32.to_le_bytes());
    fdi[20..24].copy_from_slice(&8u32.to_le_bytes());
    fdi[24..28].copy_from_slice(&2u32.to_le_bytes());
    fdi[28..32].copy_from_slice(&77u32.to_le_bytes());
    std::fs::write(&tmp_path, &fdi).unwrap();

    m.insert_disk(0, fdi, Some(tmp_path.clone())).unwrap();

    // Fill source buffer in conventional RAM at 0x02000 (1024 bytes)
    for i in 0..1024u32 {
        m.data_bus.write8(0x02000 + i, ((i * 7 + 3) & 0xFF) as u8);
    }

    // Configure DMAC ch2 (1MB FDD): page=0, addr=0x2000, count=1023, mode=0x4A (read from memory)
    m.data_bus.write_port_u8(0x19, 0x00); // clear flip-flop
    m.data_bus.write_port_u8(0x23, 0x00); // ch2 page = 0
    m.data_bus.write_port_u8(0x09, 0x00); // addr lo
    m.data_bus.write_port_u8(0x09, 0x20); // addr hi -> 0x2000
    m.data_bus.write_port_u8(0x0B, 0xFF); // count lo
    m.data_bus.write_port_u8(0x0B, 0x03); // count hi -> 1024 bytes
    m.data_bus.write_port_u8(0x17, 0x4A); // single, inc, non-auto, mem->dev (0x08), ch2
    m.data_bus.write_port_u8(0x15, 0x02); // unmask ch2

    // Issue FDC Write Data (MFM, 0x45) to C=0, H=0, R=3, N=3
    m.data_bus.write_port_u8(0x94, 0x18);
    for b in [0x45u8, 0x00, 0x00, 0x00, 0x03, 0x03, 0x08, 0x35, 0xFF] {
        m.data_bus.write_port_u8(0x92, b);
    }
    assert!(m.has_dirty_disk());

    // Ejecting drive 0 must flush modified sector to tmp_path automatically
    m.eject_disk(0).unwrap();
    assert!(!m.fdd_statuses()[0].inserted);

    let saved = std::fs::read(&tmp_path).unwrap();
    let _ = std::fs::remove_file(&tmp_path);
    // Sector R=3 starts at header (4096) + 2 * 1024
    let off = 4096 + 2 * 1024;
    for i in 0..1024usize {
        assert_eq!(saved[off + i], ((i * 7 + 3) & 0xFF) as u8);
    }
}

#[test]
fn pc98_p13_clock_fixed_bounds_clamp_and_live_update() {
    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    let config = MachineConfig {
        clock_mhz: 200.0,
        pc98: Pc98Config {
            bios_data: Some(bios),
            itf_data: Some(itf),
            ..Pc98Config::default()
        },
    };
    let mut m = Machine::new();
    m.init(config);

    // Clamped to fixed upper bound (100 MHz) at init
    assert_eq!(m.clock_mhz(), 100.0);
    assert_eq!(m.spd_ctrl.max_cycles_per_sec(), 100_000_000);

    // Live update below fixed lower bound clamps to 5 MHz
    assert_eq!(m.set_clock_mhz(2.5), 5.0);
    assert_eq!(m.clock_mhz(), 5.0);
    assert_eq!(m.spd_ctrl.max_cycles_per_sec(), 5_000_000);

    // Valid mid-range clock (40 MHz) applies directly
    assert_eq!(m.set_clock_mhz(40.0), 40.0);
    assert_eq!(m.spd_ctrl.max_cycles_per_sec(), 40_000_000);
}

#[test]
fn pc98_p13_fdd_config_write_protect() {
    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    // Minimal 1.25MB 2HD raw image (77*2*8*1024 = 1_261_568 bytes)
    let raw_2hd = vec![0u8; 77 * 2 * 8 * 1024];
    let config = MachineConfig {
        pc98: Pc98Config {
            bios_data: Some(bios),
            itf_data: Some(itf),
            fd0_write_protect: true,
            fd1_write_protect: false,
            fd0_data: Some(Pc98FddImage {
                data: raw_2hd.clone(),
                path: None,
                write_protected: false,
            }),
            fd1_data: Some(Pc98FddImage {
                data: raw_2hd,
                path: None,
                write_protected: false,
            }),
            ..Pc98Config::default()
        },
        ..MachineConfig::default()
    };
    let mut m = Machine::new();
    m.init(config);

    let statuses = m.fdd_statuses();
    assert!(statuses[0].inserted && statuses[0].write_protected);
    assert!(statuses[1].inserted && !statuses[1].write_protected);
}

#[test]
fn pc98_p13_memsw_persistence_and_hard_reset() {
    use super::ResetKind;

    let custom_memsw = [0x4A, 0x05, 0x04, 0x01, 0x02, 0x00, 0x00, 0x6E];
    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    let config = MachineConfig {
        pc98: Pc98Config {
            memsw: custom_memsw,
            bios_data: Some(bios),
            itf_data: Some(itf),
            ..Pc98Config::default()
        },
        ..MachineConfig::default()
    };
    let mut m = Machine::new();
    m.init(config);

    // Configured memsw is loaded at 0xA3FE2 + i*4
    assert_eq!(m.memsw(), custom_memsw);
    assert_eq!(m.data_bus.read8(0xA3FE2), 0x4A);
    assert_eq!(m.data_bus.read8(0xA3FF2), 0x02);

    // Guest modifies MSW (e.g. via HELP setup screen or SWITCH.EXE)
    m.data_bus.write_port_u8(0x68, 0x0D); // enable MSW write
    m.data_bus.write8(0xA3FE2, 0x55);
    assert_eq!(m.memsw()[0], 0x55);

    // Soft reset preserves live guest MSW modification
    m.reset(ResetKind::Soft).unwrap();
    assert_eq!(m.memsw()[0], 0x55);

    // Hard reset restores configured initial_memsw
    m.reset(ResetKind::Hard).unwrap();
    assert_eq!(m.memsw(), custom_memsw);
}

#[test]
fn pc98_p13_audio_volume_balance() {
    use super::AudioVolumeConfig;

    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    let mut m = make_pc98_machine(bios, itf);

    // Enable BEEP (unmute via SysPort Port C bit3=0) and advance 1 frame
    m.data_bus.write_port_u8(0x37, 0x06);
    m.set_audio_volumes(AudioVolumeConfig {
        master: 0.0,
        opna: 1.0,
        pcm86: 1.0,
        beep: 1.0,
        midi: 1.0,
    });
    let mut events = VecDeque::new();
    m.execute_frame(&mut events);
    let muted = m.drain_audio_samples();
    assert!(
        muted.iter().all(|&s| s == 0.0),
        "master=0.0 must produce silence"
    );
}

#[test]
fn pc98_sasi_dma_ch0_read_write_and_irq9() {
    use crate::machine::modules::disk::hdd::{HddImage, SASI_SPECS};
    use crate::types::PC98_SASI_INT_DELAY_CYCLES;

    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    let mut m = make_pc98_machine(bios, itf);

    // Mount synthetic 5MB SASI HDD with known pattern at LBA 2
    let mut raw = vec![0u8; SASI_SPECS[0].body_bytes() as usize];
    for i in 0..256 {
        raw[2 * 256 + i] = (i as u8).wrapping_mul(3).wrapping_add(7);
    }
    let hdd = HddImage::from_bytes_sasi(raw, None).unwrap();
    m.data_bus.pc98_sasi_mount_image(0, hdd).unwrap();

    // Default SASI BIOS ROM is now mapped at 0xD0000 with 0x55 0xAA at +0x09
    assert_eq!(m.data_bus.read8(0xD0009), 0x55);
    assert_eq!(m.data_bus.read8(0xD000A), 0xAA);

    // Program DMAC ch0 to write 256 bytes from SASI -> RAM 0x20000
    m.data_bus.write_port_u8(0x19, 0x00); // clear flip-flop
    m.data_bus.write_port_u8(0x27, 0x02); // ch0 page = 0x20000
    m.data_bus.write_port_u8(0x01, 0x00); // ch0 addr lo
    m.data_bus.write_port_u8(0x01, 0x00); // ch0 addr hi
    m.data_bus.write_port_u8(0x03, 0xFF); // ch0 count lo (255 -> 256 bytes)
    m.data_bus.write_port_u8(0x03, 0x00); // ch0 count hi
    m.data_bus.write_port_u8(0x17, 0x44); // ch0 mode: single, inc, write-to-memory
    m.data_bus.write_port_u8(0x15, 0x00); // unmask ch0

    // Issue SASI Read Data (0x08) for LBA 2, 1 block with DMAE + INTE + NRDSW
    m.data_bus.write_port_u8(0x82, 0x43); // NRDSW | DMAE | INTE
    m.data_bus.write_port_u8(0x80, 0x01); // select
    for b in [0x08u8, 0x00, 0x00, 0x02, 0x01, 0x00] {
        m.data_bus.write_port_u8(0x80, b);
    }

    // Verify RAM received all 256 bytes via DMA ch0
    for i in 0..256u32 {
        assert_eq!(
            m.data_bus.read8(0x20000 + i),
            (i as u8).wrapping_mul(3).wrapping_add(7)
        );
    }

    // Advance timing past 4000 cycles to fire SASI completion timer (IRQ 9)
    let start_cyc = m.cpu.cycles();
    m.data_bus
        .update_timing(start_cyc + PC98_SASI_INT_DELAY_CYCLES + 10);
    let callees = m.data_bus.take_callees();
    assert!(callees
        .iter()
        .any(|c| matches!(c, crate::types::TimerCalleeId::Pc98SasiInt)));
    m.data_bus.pc98_sasi_int_tick();
    assert_eq!(m.data_bus.read_port_u8(0x80), 0x00); // STAT = OK
    assert_eq!(m.data_bus.read_port_u8(0x80), 0x00); // MSG -> Free
}

#[test]
fn pc98_sasi_bios_int1b_init_sense_read_write() {
    use crate::machine::modules::disk::hdd::{HddImage, SASI_SPECS};

    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    let mut m = make_pc98_machine(bios, itf);

    // Mount only SASI #1 (unit 1) to also verify unit-0-absent INIT works properly
    let mut raw = vec![0u8; SASI_SPECS[0].body_bytes() as usize];
    raw[0] = 0xDE;
    raw[1] = 0xAD;
    m.data_bus
        .pc98_sasi_mount_image(1, HddImage::from_bytes_sasi(raw, None).unwrap())
        .unwrap();

    // Helper to invoke exec_pc98_sasi_bios with synthetic SS:BP B1BREG frame at 0x1000:0x0000
    let call_sasi =
        |m: &mut Machine, ax: u16, bx: u16, cx: u16, dx: u16, es: u16, cbp: u16| -> (u8, bool) {
            let base = 0x10000u32;
            m.data_bus.write16(base, ax);
            m.data_bus.write16(base + 0x02, bx);
            m.data_bus.write16(base + 0x04, cx);
            m.data_bus.write16(base + 0x06, dx);
            m.data_bus.write16(base + 0x08, cbp);
            m.data_bus.write16(base + 0x0A, es);
            m.data_bus.write8(base + 0x16, 0x02); // FLAGS_LO (CF=0)
            m.data_bus.exec_pc98_sasi_bios(0x1000, 0x0000);
            let out_ax = m.data_bus.read16(base);
            let out_flags = m.data_bus.read8(base + 0x16);
            ((out_ax >> 8) as u8, (out_flags & 1) != 0)
        };

    // AH=03h INIT (called with AL=00h even though only unit 1 is mounted)
    let (ah, cf) = call_sasi(&mut m, 0x0300, 0, 0, 0, 0, 0);
    assert_eq!(ah, 0x00);
    assert!(!cf);
    assert_eq!(m.data_bus.read16(0x0055C) & 0x0300, 0x0200); // bit 9 set (SASI #1)

    // AH=04h SENSE on unit 1 (5MB -> media type 0)
    let (ah, cf) = call_sasi(&mut m, 0x0401, 0, 0, 0, 0, 0);
    assert_eq!(ah, 0x00);
    assert!(!cf);

    // AH=06h READ LBA 0 (256B) from unit 1 into 0x2000:0x0000
    let (ah, cf) = call_sasi(&mut m, 0x0601, 256, 0, 0, 0x2000, 0);
    assert_eq!(ah, 0x00);
    assert!(!cf);
    assert_eq!(m.data_bus.read8(0x20000), 0xDE);
    assert_eq!(m.data_bus.read8(0x20001), 0xAD);

    // AH=05h WRITE CHS (AL=0x81, cyl=0, head=0, sec=1 -> LBA 1) from 0x2000:0x0000
    m.data_bus.write8(0x20000, 0xBE);
    m.data_bus.write8(0x20001, 0xEF);
    let (ah, cf) = call_sasi(&mut m, 0x0581, 256, 0, 0x0001, 0x2000, 0);
    assert_eq!(ah, 0x00);
    assert!(!cf);

    // Read back LBA 1 via linear mode (AL=0x01) into 0x2100:0x0000
    let (ah, cf) = call_sasi(&mut m, 0x0601, 256, 1, 0, 0x2100, 0);
    assert_eq!(ah, 0x00);
    assert!(!cf);
    assert_eq!(m.data_bus.read8(0x21000), 0xBE);
    assert_eq!(m.data_bus.read8(0x21001), 0xEF);
}

#[test]
fn pc98_real_bios_detects_sasi_40mb_hdi_if_present() {
    let bios_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../roms98/mixed/bios_ux.rom");
    let itf_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../roms98/mixed/itf_ux.rom");
    let hdi_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../bin98/games/new33d_HDDs/new40.hdi");
    if !bios_path.exists() || !itf_path.exists() || !hdi_path.exists() {
        return;
    }

    let config = MachineConfig {
        clock_mhz: PC98_DEFAULT_SPEED,
        pc98: Pc98Config {
            bios_data: Some(std::fs::read(&bios_path).unwrap()),
            itf_data: Some(std::fs::read(&itf_path).unwrap()),
            hd0_path: Some(hdi_path),
            ..Pc98Config::default()
        },
    };
    let mut m = Machine::new();
    m.init(config);

    let mut events = VecDeque::new();
    let mut sasi_detected = false;
    let mut sasi_booted = false;
    for _frame in 0..900 {
        m.execute_frame(&mut events);
        if !m.data_bus.is_itf_bank() {
            if (m.data_bus.read8(0x0055D) & 0x01) != 0 {
                sasi_detected = true;
            }
            if m.data_bus.read8(0x00584) == 0x80 {
                sasi_booted = true;
                break;
            }
        }
    }
    assert!(
        sasi_detected,
        "Expected bios_ux.rom to initialize SASI BIOS at 0xD0000 and set 0x055D bit0 \
         (CS:IP={:04X}:{:04X}, itf={}, [0x04D0]={:#04X}, [0x04B0]={:#04X}, [0x055C]={:#06X})",
        m.cpu.seg_regs(REG_CS),
        m.cpu.ip(),
        m.data_bus.is_itf_bank(),
        m.data_bus.read8(0x004D0),
        m.data_bus.read8(0x004B0),
        m.data_bus.read16(0x0055C),
    );
    assert!(
        sasi_booted,
        "Expected bios_ux.rom to boot IPL from SASI #0 (new40.hdi) and set DISK_BOOT [0x0584]=0x80 \
         (got {:#04X}, CS:IP={:04X}:{:04X})",
        m.data_bus.read8(0x00584),
        m.cpu.seg_regs(REG_CS),
        m.cpu.ip(),
    );
}

#[test]
fn pc98_real_fdd_boots_msdos33_with_blank_sasi_40mb_hdd() {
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
        clock_mhz: 16.0,
        pc98: Pc98Config {
            bios_data: Some(std::fs::read(&bios_path).unwrap()),
            itf_data: Some(std::fs::read(&itf_path).unwrap()),
            font_data: Some(std::fs::read(&font_path).unwrap()),
            fd0_data: Some(Pc98FddImage {
                data: std::fs::read(&fdd_path).unwrap(),
                write_protected: false,
                path: None,
            }),
            ..Pc98Config::default()
        },
    };
    let mut m = Machine::new();
    m.init(config);
    let blank_hdd = crate::machine::modules::disk::hdd::HddImage::from_bytes_sasi(
        vec![0xE5u8; crate::machine::modules::disk::hdd::SASI_SPECS[6].body_bytes() as usize],
        None,
    )
    .unwrap();
    m.data_bus.pc98_sasi_mount_image(0, blank_hdd).unwrap();

    let mut events = VecDeque::new();
    let mut saw_instdos = false;
    for frame in 0..720 {
        m.execute_frame(&mut events);
        if frame % 30 == 29 {
            let tv = read_pc98_tvram_ascii(&mut m);
            if tv.contains("NEC Corporation") {
                saw_instdos = true;
                break;
            }
        }
    }
    assert_eq!(
        m.data_bus.read8(0x00584),
        0x90,
        "Expected boot from FDD1 (0x90), not blank SASI HDD"
    );
    assert!(
        saw_instdos,
        "Expected MS-DOS 3.3 (INSTDOS) to boot from FDD1 with a blank 40MB SASI HDD attached \
         (CS:IP={:04X}:{:04X}, PIC_S_IMR={:#04X})\n{}",
        m.cpu.seg_regs(REG_CS),
        m.cpu.ip(),
        m.data_bus.read_port_u8(0x0A),
        read_pc98_tvram_ascii(&mut m),
    );
}

#[test]
fn pc98_p17_i286_ports_and_real_itf_ux_boot() {
    let config_smoke = MachineConfig {
        clock_mhz: PC98_DEFAULT_SPEED,
        pc98: Pc98Config {
            cpu: super::CpuModel::I286,
            bios_data: Some(vec![0x90; PC98_BIOS_ROM_SIZE]),
            itf_data: Some(vec![0x90; PC98_ITF_ROM_SIZE]),
            ..Pc98Config::default()
        },
    };
    let mut m_smoke = Machine::new();
    m_smoke.init(config_smoke);

    // Port 0x42 bit1 == 0 (80286)
    assert_eq!(m_smoke.data_bus.read_port_u8(0x42), 0x94);
    // Port 0xF6 A20 control
    assert_eq!(m_smoke.data_bus.read_port_u8(0xF6) & 0x01, 0x01); // A20 OFF
    m_smoke.data_bus.write_port_u8(0xF6, 0x02);
    assert_eq!(m_smoke.data_bus.read_port_u8(0xF6) & 0x01, 0x00); // A20 ON
    assert_eq!(m_smoke.data_bus.read_port_u8(0xF2), 0xFE);
    m_smoke.data_bus.write_port_u8(0xF6, 0x03);
    assert_eq!(m_smoke.data_bus.read_port_u8(0xF6) & 0x01, 0x01); // A20 OFF

    // Real PC-9801UX ROM boot test in 80286 mode (executes UX ITF protected-mode self-test!)
    let bios_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../roms98/mixed/bios_ux.rom");
    let itf_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../roms98/mixed/itf_ux.rom");
    if !bios_path.exists() || !itf_path.exists() {
        return;
    }

    let config = MachineConfig {
        clock_mhz: PC98_DEFAULT_SPEED,
        pc98: Pc98Config {
            cpu: super::CpuModel::I286,
            bios_data: Some(std::fs::read(&bios_path).expect("read bios_ux.rom")),
            itf_data: Some(std::fs::read(&itf_path).expect("read itf_ux.rom")),
            ..Pc98Config::default()
        },
    };
    let mut m = Machine::new();
    m.init(config);
    assert_eq!(m.cpu.seg_regs(REG_CS), 0xF000);
    assert_eq!(m.cpu.ip(), 0xFFF0);

    let mut events = VecDeque::new();
    let mut reached_bios = false;
    for _frame in 0..240 {
        m.execute_frame(&mut events);
        if !m.data_bus.is_itf_bank() {
            reached_bios = true;
            break;
        }
    }
    assert!(
        reached_bios,
        "PC-9801UX ITF did not finish 80286 POST and switch to BIOS bank (CS:IP={:04X}:{:04X}, PM={})",
        m.cpu.seg_regs(REG_CS),
        m.cpu.ip(),
        m.cpu.is_protected_mode()
    );
}

#[test]
fn pc98_p18_ext_ram_14_6mb_a20_hole_and_bank_windows() {
    use crate::types::{PC98_EXT_MEM_14M_KB, PC98_EXT_MEM_MAX_KB};

    let config = MachineConfig {
        clock_mhz: PC98_DEFAULT_SPEED,
        pc98: Pc98Config {
            cpu: super::CpuModel::I286,
            ext_mem_kb: PC98_EXT_MEM_MAX_KB, // 14.6MB = 14,976KB (117 * 128KB)
            mem_hole_15m: false,
            bios_data: Some(vec![0xBB; PC98_BIOS_ROM_SIZE]),
            itf_data: Some(vec![0xAA; PC98_ITF_ROM_SIZE]),
            ..Pc98Config::default()
        },
    };
    let mut m = Machine::new();
    m.init(config);

    assert_eq!(m.ext_mem_kb(), PC98_EXT_MEM_MAX_KB);
    assert_eq!(m.effective_ext_mem_128k_blocks(), 117); // 0x75

    // 1. A20 OFF: 0x100000 wraps to 0x000000
    m.data_bus.write8(0x00_0010, 0x11);
    assert!(!m.data_bus.a20_enabled());
    assert_eq!(m.data_bus.read8(0x10_0010), 0x11);

    // 2. A20 ON: 0x100000..=0xEFFFFF and 0xF00000..=0xF9FFFF are independent extended RAM
    m.data_bus.write_port_u8(0xF6, 0x02);
    assert!(m.data_bus.a20_enabled());
    m.data_bus.write8(0x10_0010, 0x22);
    m.data_bus.write8(0xEF_FFFF, 0x33);
    m.data_bus.write8(0xF0_0000, 0x44);
    m.data_bus.write8(0xF9_FFFF, 0x55);
    assert_eq!(m.data_bus.read8(0x00_0010), 0x11);
    assert_eq!(m.data_bus.read8(0x10_0010), 0x22);
    assert_eq!(m.data_bus.read8(0xEF_FFFF), 0x33);
    assert_eq!(m.data_bus.read8(0xF0_0000), 0x44);
    assert_eq!(m.data_bus.read8(0xF9_FFFF), 0x55);
    // 0xFA0000..0xFE7FFF is hardware reserve (open bus 0xFF)
    m.data_bus.write8(0xFA_0000, 0x99);
    assert_eq!(m.data_bus.read8(0xFA_0000), 0xFF);
    // 0xFE8000..=0xFFFFFF mirrors BIOS / ITF ROM
    assert_eq!(m.data_bus.read8(0xFF_FFF0), 0xAA); // ITF bank active

    // 3. Port 0x043B bit2 = 1 enables 15MB memory hole (disconnects 0xF00000..=0xF9FFFF)
    m.data_bus.write_port_u8(0x043B, 0x04);
    assert_eq!(m.data_bus.read_port_u8(0x043B), 0x04);
    assert_eq!(
        m.effective_ext_mem_128k_blocks(),
        (PC98_EXT_MEM_14M_KB / 128) as u8
    ); // 112 (0x70)
    assert_eq!(m.data_bus.read8(0xEF_FFFF), 0x33); // below 15MB unaffected
    assert_eq!(m.data_bus.read8(0xF0_0000), 0xFF); // inside hole -> open bus
    assert_eq!(m.data_bus.read8(0xF9_FFFF), 0xFF);
    m.data_bus.write8(0xF0_0000, 0xEE); // ignored while hole active
    m.data_bus.write_port_u8(0x043B, 0x00); // disable hole -> old RAM intact
    assert_eq!(m.data_bus.read8(0xF0_0000), 0x44);
    assert_eq!(m.effective_ext_mem_128k_blocks(), 117);

    // 4. Port 0x0461: 0x080000..=0x09FFFF (128KB) bank window into extended RAM
    m.data_bus.write8(0x08_0010, 0x77); // conventional RAM
    m.data_bus.write_port_u8(0x0461, 0x10); // map 0x100000..=0x11FFFF at 0x080000..=0x09FFFF
    assert_eq!(m.data_bus.read8(0x08_0010), 0x22); // reads 0x100010!
    m.data_bus.write8(0x08_0020, 0x66);
    assert_eq!(m.data_bus.read8(0x10_0020), 0x66);
    m.data_bus.write_port_u8(0x0461, 0x08); // restore conventional RAM
    assert_eq!(m.data_bus.read8(0x08_0010), 0x77);

    // 5. Soft reset clears ext_ram and restores A20 OFF & bank defaults
    m.reset(super::ResetKind::Soft).unwrap();
    assert!(!m.data_bus.a20_enabled());
    m.data_bus.write_port_u8(0xF2, 0x00);
    assert_eq!(m.data_bus.read8(0x10_0010), 0x00);
}

#[test]
fn pc98_p18_v30_mode_ignores_ext_mem_config() {
    let config = MachineConfig {
        clock_mhz: PC98_DEFAULT_SPEED,
        pc98: Pc98Config {
            cpu: super::CpuModel::V30,
            ext_mem_kb: 4096,
            bios_data: Some(vec![0x90; PC98_BIOS_ROM_SIZE]),
            itf_data: Some(vec![0x90; PC98_ITF_ROM_SIZE]),
            ..Pc98Config::default()
        },
    };
    let mut m = Machine::new();
    m.init(config);
    assert_eq!(m.ext_mem_kb(), 0);
    assert_eq!(m.effective_ext_mem_128k_blocks(), 0);
}

#[test]
fn pc98_p18_real_itf_ux_counts_1mb_extended_memory_into_0401h() {
    let bios_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../roms98/mixed/bios_ux.rom");
    let itf_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../roms98/mixed/itf_ux.rom");
    if !bios_path.exists() || !itf_path.exists() {
        return;
    }

    let config = MachineConfig {
        clock_mhz: PC98_DEFAULT_SPEED,
        pc98: Pc98Config {
            cpu: super::CpuModel::I286,
            ext_mem_kb: 1024, // 1MB = 8 * 128KB
            mem_hole_15m: false,
            bios_data: Some(std::fs::read(&bios_path).expect("read bios_ux.rom")),
            itf_data: Some(std::fs::read(&itf_path).expect("read itf_ux.rom")),
            ..Pc98Config::default()
        },
    };
    let mut m = Machine::new();
    m.init(config);

    let mut events = VecDeque::new();
    let mut reached_bios = false;
    // Note: itf_ux.rom temporarily switches to BIOS bank (0x043D=0x12) early on to checksum
    // bios_ux.rom before the RAM test, then switches back to ITF. Wait until ITF has written
    // conventional memory size to 0000:0501h and handed off to BIOS.
    for _frame in 0..600 {
        m.execute_frame(&mut events);
        if !m.data_bus.is_itf_bank() && m.data_bus.read8(0x00501) != 0 {
            reached_bios = true;
            break;
        }
    }
    assert!(
        reached_bios,
        "PC-9801UX ITF did not finish 1MB extended memory POST"
    );
    // Real PC-9801UX ITF writes detected 128KB block count to 0000:0401h (1MB -> 0x08).
    assert_eq!(m.data_bus.read8(0x00401), 0x08);
}

#[test]
fn pc98_p16_ide_int1b_extended_sense_512b_rw_and_16bit_port_pio() {
    use crate::machine::modules::disk::hdd::{DiskActivityKind, HddImage, HddInterface};

    let mut m = make_pc98_machine(
        vec![0x90; PC98_BIOS_ROM_SIZE],
        vec![0x90; PC98_ITF_ROM_SIZE],
    );

    // Synthetic 512B/sec NHD (16C x 4H x 8S x 512B = 256KB) -> HddInterface::Ide
    let body = 16 * 4 * 8 * 512;
    let mut nhd = vec![0u8; 512 + body];
    nhd[0..15].copy_from_slice(b"T98HDDIMAGE.R0\0");
    nhd[0x110..0x114].copy_from_slice(&512u32.to_le_bytes());
    nhd[0x114..0x118].copy_from_slice(&16u32.to_le_bytes());
    nhd[0x118..0x11A].copy_from_slice(&4u16.to_le_bytes());
    nhd[0x11A..0x11C].copy_from_slice(&8u16.to_le_bytes());
    nhd[0x11C..0x11E].copy_from_slice(&512u16.to_le_bytes());
    nhd[512] = 0x55;
    nhd[512 + 511] = 0xAA;

    let img = HddImage::from_bytes(nhd, None).unwrap();
    assert_eq!(img.geometry().interface, HddInterface::Ide);
    m.data_bus.pc98_sasi_mount_image(0, img).unwrap();

    // Helper invoking exec_pc98_sasi_bios with synthetic SS:BP frame at 0x1000:0x0000
    let call_int1b = |m: &mut Machine, ax: u16, bx: u16, cx: u16, dx: u16, es: u16, bp: u16| {
        let base = 0x10000u32;
        m.data_bus.write16(base, ax);
        m.data_bus.write16(base + 0x02, bx);
        m.data_bus.write16(base + 0x04, cx);
        m.data_bus.write16(base + 0x06, dx);
        m.data_bus.write16(base + 0x08, bp);
        m.data_bus.write16(base + 0x0A, es);
        m.data_bus.write8(base + 0x16, 0x00);
        m.data_bus.exec_pc98_sasi_bios(0x1000, 0x0000);
        (
            (m.data_bus.read16(base) >> 8) as u8,
            m.data_bus.read16(base + 0x02),
            m.data_bus.read16(base + 0x04),
            m.data_bus.read16(base + 0x06),
            (m.data_bus.read8(base + 0x16) & 0x01) != 0,
        )
    };

    // 1. AH=8Eh / AH=0Eh (Mode Set) returns 0x00, CF=0
    let (ah, _, _, _, cf) = call_int1b(&mut m, 0x8E80, 0, 0, 0, 0, 0);
    assert_eq!((ah, cf), (0x00, false));
    let (ah, _, _, _, cf) = call_int1b(&mut m, 0x0E80, 0, 0, 0, 0, 0);
    assert_eq!((ah, cf), (0x00, false));

    // 2. AH=84h (Extended Sense) populates BX=512, CX=16, DH=4, DL=8 and returns AH=0x0F, CF=0
    let (ah, bx, cx, dx, cf) = call_int1b(&mut m, 0x8480, 0x0100, 0, 0, 0, 0);
    assert_eq!((ah, cf), (0x0F, false));
    assert_eq!(bx, 512);
    assert_eq!(cx, 16);
    assert_eq!(dx, (4u16 << 8) | 8u16);

    // 3. AH=06h reads 512B sector 0 and lights HDD1 Read activity
    let (ah, _, _, _, cf) = call_int1b(&mut m, 0x0600, 512, 0, 0, 0x2000, 0);
    assert_eq!((ah, cf), (0x00, false));
    assert_eq!(m.data_bus.read8(0x20000), 0x55);
    assert_eq!(m.data_bus.read8(0x201FF), 0xAA);
    assert_eq!(
        m.take_hdd_activity(),
        [DiskActivityKind::Read, DiskActivityKind::Idle]
    );

    // 4. AH=05h writes 512B to CHS (C=1, H=2, S=3 => LBA = (1*4+2)*8+3 = 51)
    m.data_bus.write8(0x20000, 0xDE);
    m.data_bus.write8(0x201FF, 0xAD);
    let (ah, _, _, _, cf) = call_int1b(&mut m, 0x0580, 512, 1, (2 << 8) | 3, 0x2000, 0);
    assert_eq!((ah, cf), (0x00, false));
    assert_eq!(
        m.take_hdd_activity(),
        [DiskActivityKind::Write, DiskActivityKind::Idle]
    );

    // 5. Read back LBA 51 via PC-98 IDE 16-bit PIO port 0x0640!
    m.data_bus.write_port_u8(0x0644, 1);
    m.data_bus.write_port_u8(0x0646, 51);
    m.data_bus.write_port_u8(0x0648, 0);
    m.data_bus.write_port_u8(0x064A, 0);
    m.data_bus.write_port_u8(0x064C, 0xE0); // Master + LBA
    m.data_bus.write_port_u8(0x064E, 0x20); // READ SECTORS
    let first_word = m.data_bus.read_port_u16(0x0640);
    assert_eq!((first_word & 0xFF) as u8, 0xDE);
    let mut last_word = 0u16;
    for _ in 1..256 {
        last_word = m.data_bus.read_port_u16(0x0640);
    }
    assert_eq!((last_word >> 8) as u8, 0xAD);
    assert_eq!(
        m.take_hdd_activity(),
        [DiskActivityKind::Read, DiskActivityKind::Idle]
    );
}

#[test]
fn pc98_p16_real_bios_boots_ide_80mb_nhd_and_128mb_thd_if_present() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let bios_path = root.join("roms98/mixed/bios_ux.rom");
    let itf_path = root.join("roms98/mixed/itf_ux.rom");
    if !bios_path.exists() || !itf_path.exists() {
        return;
    }

    for rel in [
        "bin98/new33d_HDDs/new80.nhd",
        "bin98/new33d_HDDs/new128.thd",
    ] {
        let hdd_path = root.join(rel);
        if !hdd_path.exists() {
            continue;
        }
        let config = MachineConfig {
            clock_mhz: PC98_DEFAULT_SPEED,
            pc98: Pc98Config {
                bios_data: Some(std::fs::read(&bios_path).unwrap()),
                itf_data: Some(std::fs::read(&itf_path).unwrap()),
                hd0_path: Some(hdd_path),
                ..Pc98Config::default()
            },
        };
        let mut m = Machine::new();
        m.init(config);

        let mut events = VecDeque::new();
        let mut booted = false;
        let mut saw_hdd_activity = false;
        for _frame in 0..900 {
            m.execute_frame(&mut events);
            let act = m.take_hdd_activity();
            if act[0] != crate::machine::modules::disk::hdd::DiskActivityKind::Idle {
                saw_hdd_activity = true;
            }
            if !m.data_bus.is_itf_bank() && m.data_bus.read8(0x00584) == 0x80 {
                booted = true;
                break;
            }
        }
        assert!(
            booted,
            "Expected bios_ux.rom to boot IPL from {rel} (DISK_BOOT={:#04X})",
            m.data_bus.read8(0x00584)
        );
        assert!(
            saw_hdd_activity,
            "Expected HDD1 activity LED during {rel} boot"
        );
    }
}

#[test]
fn pc98_p16_msdos_dir_detects_floppy_hotswap() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let rom_dir = root.join("roms98/mixed");
    let bios_path = rom_dir.join("bios_ux.rom");
    let itf_path = rom_dir.join("itf_ux.rom");
    let font_path = rom_dir.join("font_ux.rom");
    let fd0_path = root.join("bin98/msdos33/dos33-1.fdi");
    let fd1_a_path = root.join("bin98/msdos33/dos33-2.fdi");
    let fd1_b_path = root.join("bin98/msdos33/dos33-3.fdi");
    if !bios_path.exists()
        || !itf_path.exists()
        || !font_path.exists()
        || !fd0_path.exists()
        || !fd1_a_path.exists()
        || !fd1_b_path.exists()
    {
        return;
    }

    let config = MachineConfig {
        clock_mhz: PC98_DEFAULT_SPEED,
        pc98: Pc98Config {
            bios_data: Some(std::fs::read(&bios_path).unwrap()),
            itf_data: Some(std::fs::read(&itf_path).unwrap()),
            font_data: Some(std::fs::read(&font_path).unwrap()),
            fd0_data: Some(Pc98FddImage {
                data: std::fs::read(&fd0_path).unwrap(),
                write_protected: false,
                path: Some(fd0_path),
            }),
            fd1_data: Some(Pc98FddImage {
                data: std::fs::read(&fd1_a_path).unwrap(),
                write_protected: false,
                path: Some(fd1_a_path),
            }),
            ..Pc98Config::default()
        },
    };
    let mut m = Machine::new();
    m.init(config);
    let mut events = VecDeque::new();

    // Boot MS-DOS 3.3 -> abort INSTDOS -> CTRL+C out of MENU to A>
    for _ in 0..360 {
        m.execute_frame(&mut events);
    }
    push_pc98_key_tap(&mut events, 0x00); // ESC
    for _ in 0..30 {
        m.execute_frame(&mut events);
    }
    push_pc98_key_tap(&mut events, 0x1C); // Enter
    for _ in 0..60 {
        m.execute_frame(&mut events);
    }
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
    push_pc98_key_tap(&mut events, 0x2B); // C
    for _ in 0..5 {
        m.execute_frame(&mut events);
    }
    push_key(&mut events, 0x74, false); // CTRL up
    for _ in 0..60 {
        m.execute_frame(&mut events);
    }

    // Type "DIR B:" + Enter (D=0x1F, I=0x17, R=0x13, Space=0x34, B=0x2D, Colon=0x27, Enter=0x1C)
    let type_dir_b = |m: &mut Machine, events: &mut VecDeque<EmuInputEvent>| {
        for &code in &[0x1Fu8, 0x17, 0x13, 0x34, 0x2D, 0x27, 0x1C] {
            push_pc98_key_tap(events, code);
            for _ in 0..5 {
                m.execute_frame(events);
            }
        }
        for _ in 0..120 {
            m.execute_frame(events);
        }
    };

    type_dir_b(&mut m, &mut events);
    let before = read_pc98_tvram_ascii(&mut m);
    assert!(
        before.contains("APPEND") || before.contains("NECAI"),
        "Expected dos33-2 files in DIR B: before swap, got:\n{before}"
    );

    // Hot-swap FDD2 (drive 1) to dos33-3.fdi!
    let fd1_b_bytes = std::fs::read(&fd1_b_path).unwrap();
    m.insert_disk_with_protect(1, fd1_b_bytes, Some(fd1_b_path), false)
        .unwrap();
    for _ in 0..10 {
        m.execute_frame(&mut events);
    }

    type_dir_b(&mut m, &mut events);
    let after = read_pc98_tvram_ascii(&mut m);
    assert!(
        after.contains("COPY2") || after.contains("EMSMNT") || after.contains("FONT"),
        "Expected dos33-3 files in DIR B: after hot-swap, got:\n{after}"
    );
}

fn make_p20_test_config(enable_sound86: bool) -> MachineConfig {
    MachineConfig {
        clock_mhz: PC98_DEFAULT_SPEED,
        pc98: Pc98Config {
            bios_data: Some(vec![0x90; PC98_BIOS_ROM_SIZE]),
            itf_data: Some(vec![0x90; PC98_ITF_ROM_SIZE]),
            enable_sound86,
            ..Pc98Config::default()
        },
    }
}

#[test]
fn p20_cbus_sound86_enable_toggle_controls_ports_and_ext_rom() {
    // Sound86 disabled -> Sound ROM 0xCC000 and OPNA/86PCM ports are unmapped (0xFF)
    let mut m = Machine::new();
    m.init(make_p20_test_config(false));

    assert_eq!(m.data_bus.read8(0xCC000 + 0x2E00), 0xFF);
    assert_eq!(m.data_bus.read_port_u8(0xA460), 0xFF);
    let infos = m.data_bus.cbus_slot_infos();
    let s86 = infos
        .iter()
        .find(|i| i.slot == crate::machine::CbusSlotId::SOUND86)
        .unwrap();
    assert!(!s86.enabled);
    assert!(s86.ext_rom.is_none());

    // Sound86 enabled -> Sound ROM 0xCC000 (16KB) and 0xA460 board ID respond
    let mut m_on = Machine::new();
    m_on.init(make_p20_test_config(true));

    assert_eq!(m_on.data_bus.read8(0xCC000 + 0x2E00), 0x01);
    assert_eq!(m_on.data_bus.read_port_u8(0xA460) & 0xF0, 0x40);
    let infos_on = m_on.data_bus.cbus_slot_infos();
    let s86_on = infos_on
        .iter()
        .find(|i| i.slot == crate::machine::CbusSlotId::SOUND86)
        .unwrap();
    assert!(s86_on.enabled);
    assert_eq!(s86_on.ext_rom, Some((0xCC000, 0x4000)));
}

#[test]
fn p20_cbus_custom_device_attach_io16_ext_rom_irq_and_detach() {
    use crate::machine::{CbusAction, CbusDevice, CbusIoCtx};

    struct DummyCbusBoard {
        reg16: u16,
        rom: Vec<u8>,
    }

    impl CbusDevice for DummyCbusBoard {
        fn name(&self) -> &str {
            "Test C-Bus Board"
        }
        fn io_ports(&self) -> &[u16] {
            &[0xD000, 0xD002]
        }
        fn irq(&self) -> Option<u8> {
            Some(6)
        }
        fn ext_rom(&self) -> Option<(u32, &[u8])> {
            Some((0xD8000, &self.rom))
        }
        fn reset(&mut self) {
            self.reg16 = 0;
        }
        fn read_io8(&mut self, port: u16, _ctx: CbusIoCtx) -> (u8, CbusAction) {
            match port {
                0xD000 => (self.reg16 as u8, CbusAction::default()),
                0xD002 => (
                    (self.reg16 >> 8) as u8,
                    CbusAction {
                        deassert_irq: Some(6),
                        ..Default::default()
                    },
                ),
                _ => (0xFF, CbusAction::default()),
            }
        }
        fn write_io8(&mut self, port: u16, value: u8, _ctx: CbusIoCtx) -> CbusAction {
            match port {
                0xD000 => {
                    self.reg16 = (self.reg16 & 0xFF00) | value as u16;
                    CbusAction::default()
                }
                0xD002 => {
                    self.reg16 = (self.reg16 & 0x00FF) | ((value as u16) << 8);
                    CbusAction {
                        assert_irq: Some(6),
                        ..Default::default()
                    }
                }
                _ => CbusAction::default(),
            }
        }
        fn read_io16(&mut self, port: u16, _ctx: CbusIoCtx) -> Option<(u16, CbusAction)> {
            if port == 0xD000 {
                Some((self.reg16, CbusAction::default()))
            } else {
                None
            }
        }
        fn write_io16(&mut self, port: u16, value: u16, _ctx: CbusIoCtx) -> Option<CbusAction> {
            if port == 0xD000 {
                self.reg16 = value;
                Some(CbusAction::default())
            } else {
                None
            }
        }
    }

    let mut rom = vec![0x90u8; 0x1000];
    rom[0] = 0x55;
    rom[1] = 0xAA;

    let mut m = Machine::new();
    m.init(make_p20_test_config(true));

    let slot = m
        .data_bus
        .attach_cbus_device(Box::new(DummyCbusBoard { reg16: 0, rom }))
        .expect("custom C-Bus board should attach cleanly");

    // Extension ROM is readable and write-protected
    assert_eq!(m.data_bus.read8(0xD8000), 0x55);
    assert_eq!(m.data_bus.read8(0xD8001), 0xAA);
    m.data_bus.write8(0xD8000, 0x00);
    assert_eq!(m.data_bus.read8(0xD8000), 0x55);

    // Native 16-bit I/O works through C-Bus dispatch
    m.data_bus.write_port_u16(0xD000, 0xBEEF);
    assert_eq!(m.data_bus.read_port_u16(0xD000), 0xBEEF);

    // Writing 0xD002 raises IRQ 6 on master PIC (unmask IRQ 6 first)
    m.data_bus.write_port_u8(0x02, 0x00);
    m.data_bus.write_port_u8(0xD002, 0x12);
    assert_eq!(m.data_bus.pic8259_nextintr(), Some(0x0E)); // INT 0Eh = IRQ 6

    // Detaching restores open bus for both I/O ports and extension ROM
    assert!(m.data_bus.detach_cbus_device(slot).is_some());
    assert_eq!(m.data_bus.read_port_u8(0xD000), 0xFF);
    assert_eq!(m.data_bus.read8(0xD8000), 0xFF);
}

#[test]
fn p20_cbus_ext_rom_overlap_is_rejected() {
    use crate::machine::{CbusAction, CbusDevice, CbusIoCtx};

    struct OverlapBoard(Vec<u8>);
    impl CbusDevice for OverlapBoard {
        fn name(&self) -> &str {
            "Overlap Board"
        }
        fn io_ports(&self) -> &[u16] {
            &[0xD100]
        }
        fn ext_rom(&self) -> Option<(u32, &[u8])> {
            Some((0xCC000, &self.0)) // Collides with PC-9801-86 Sound ROM
        }
        fn reset(&mut self) {}
        fn read_io8(&mut self, _port: u16, _ctx: CbusIoCtx) -> (u8, CbusAction) {
            (0xFF, CbusAction::default())
        }
        fn write_io8(&mut self, _port: u16, _value: u8, _ctx: CbusIoCtx) -> CbusAction {
            CbusAction::default()
        }
    }

    let mut m = Machine::new();
    m.init(make_p20_test_config(true));

    let err = m
        .data_bus
        .attach_cbus_device(Box::new(OverlapBoard(vec![0xAA; 0x1000])))
        .expect_err("overlapping extension ROM must be rejected");
    assert!(err.contains("overlaps"), "unexpected error: {err}");
    // Port 0xD100 must NOT remain registered after failed attach
    assert_eq!(m.data_bus.read_port_u8(0xD100), 0xFF);
}

#[test]
fn p19_mpu98ii_cbus_slot_io_irq_and_disabled_open_bus() {
    use crate::machine::{CbusDeviceKind, CbusSlotId};

    // 1. Disabled by default: 0xE0D0 / 0xE0D2 return 0xFF (open bus)
    let mut cfg_off = make_p20_test_config(true);
    cfg_off.pc98.enable_mpu98ii = false;
    let mut m_off = Machine::new();
    m_off.init(cfg_off);
    assert_eq!(m_off.data_bus.read_port_u8(0xE0D0), 0xFF);
    assert_eq!(m_off.data_bus.read_port_u8(0xE0D2), 0xFF);

    // 2. Enabled on default port 0xE0D0 / IRQ 6 (INT 0Eh)
    let mut cfg_on = make_p20_test_config(true);
    cfg_on.pc98.enable_mpu98ii = true;
    cfg_on.pc98.mpu98ii_port = 0xE0D0;
    cfg_on.pc98.mpu98ii_irq = 6;
    let mut m = Machine::new();
    m.init(cfg_on);

    // Verify Slot 3 metadata via CbusManager
    let infos = m.data_bus.cbus_slot_infos();
    let mpu_info = infos
        .iter()
        .find(|i| i.slot == CbusSlotId::MPU98II)
        .expect("MPU98II slot info must exist");
    assert_eq!(mpu_info.kind, CbusDeviceKind::Mpu98ii);
    assert!(mpu_info.enabled);
    assert_eq!(mpu_info.irq, Some(6));
    assert_eq!(mpu_info.io_ports, vec![0xE0D0, 0xE0D2]);

    // Unmask IRQ 6 on Master PIC (port 0x02)
    m.data_bus.write_port_u8(0x02, 0x00);

    // Status initially 0x80 (RX empty, TX ready)
    assert_eq!(m.data_bus.read_port_u8(0xE0D2), 0x80);

    // Enter UART mode (0x3F) -> status 0x00, IRQ 6 (INT 0Eh), Data 0xFE
    m.data_bus.write_port_u8(0xE0D2, 0x3F);
    assert_eq!(m.data_bus.read_port_u8(0xE0D2), 0x00);
    assert_eq!(m.data_bus.pic8259_nextintr(), Some(0x0E));
    assert_eq!(m.data_bus.read_port_u8(0xE0D0), 0xFE);
    assert_eq!(m.data_bus.read_port_u8(0xE0D2), 0x80);

    // Custom port 0xD0D0 + IRQ 5 (INT 0Dh)
    let mut cfg_alt = make_p20_test_config(false);
    cfg_alt.pc98.enable_mpu98ii = true;
    cfg_alt.pc98.mpu98ii_port = 0xD0D0;
    cfg_alt.pc98.mpu98ii_irq = 5;
    let mut m_alt = Machine::new();
    m_alt.init(cfg_alt);
    m_alt.data_bus.write_port_u8(0x02, 0x00);
    assert_eq!(m_alt.data_bus.read_port_u8(0xE0D2), 0xFF);
    m_alt.data_bus.write_port_u8(0xD0D2, 0xFF);
    assert_eq!(m_alt.data_bus.pic8259_nextintr(), Some(0x0D));
    assert_eq!(m_alt.data_bus.read_port_u8(0xD0D0), 0xFE);
}

#[test]
fn p19_mpu98ii_uart_midi_synthesizes_mixed_audio_if_sf2_present() {
    let sf2_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../bin98/sound_font2/2MBGMGSMT.sf2");
    if !sf2_path.is_file() {
        return;
    }

    let mut cfg = make_p20_test_config(false);
    cfg.pc98.enable_mpu98ii = true;
    cfg.pc98.midi_sf2_path = Some(sf2_path);
    let mut m = Machine::new();
    m.init(cfg);
    assert!(m.midi_sf2_error().is_none());

    // Enter UART mode, send GM System On, Program 0, Note On C4 vel 120
    m.data_bus.write_port_u8(0xE0D2, 0x3F);
    assert_eq!(m.data_bus.read_port_u8(0xE0D0), 0xFE);
    for b in [
        0xF0, 0x7E, 0x7F, 0x09, 0x01, 0xF7, 0xC0, 0x00, 0x90, 60, 120,
    ] {
        m.data_bus.write_port_u8(0xE0D0, b);
    }

    let mut events = VecDeque::new();
    let mut peak = 0.0f32;
    for _ in 0..4 {
        m.execute_frame(&mut events);
        let samples = m.drain_audio_samples();
        for s in samples {
            peak = peak.max(s.abs());
        }
    }
    assert!(
        peak > 0.01,
        "Expected audible MIDI output from MPU-PC98II, got peak={peak}"
    );
}

// ============================================================================
// P21: Event-Driven Timing, I/O Wait, PIT/DMAC/GDC/PIC/RTC Accuracy Tests
// ============================================================================

#[test]
fn p21_pit_ch0_event_driven_zero_jitter_irq0() {
    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    let mut m = make_pc98_machine(bios, itf);

    // Program PIT ch0 Mode 0, reload = 24576 -> exactly 100,000 CPU cycles @ 10MHz / 2.4576MHz
    m.data_bus.write_port_u8(0x77, 0x30);
    m.data_bus.write_port_u8(0x71, (24576 & 0xFF) as u8);
    m.data_bus.write_port_u8(0x71, (24576 >> 8) as u8);

    // Confirm event scheduler directly scheduled PIT ch0 at exact cycle 100,000
    // (no 48kHz polling every ~208 cycles!)
    assert!(
        m.data_bus.next_fire_cycle() >= 10_000,
        "48kHz polling must be gone; next_fire={}",
        m.data_bus.next_fire_cycle()
    );

    // Advance to 1 cycle before deadline -> no I8253 event yet
    m.data_bus.update_timing(99_999);
    let early = m.data_bus.take_callees();
    assert!(
        !early
            .iter()
            .any(|c| matches!(c, crate::types::TimerCalleeId::I8253)),
        "PIT ch0 must not fire before exact cycle 100,000"
    );

    // Advance to exact cycle 100,000 -> fires with zero jitter
    m.data_bus.update_timing(100_000);
    let exact = m.data_bus.take_callees();
    assert!(
        exact
            .iter()
            .any(|c| matches!(c, crate::types::TimerCalleeId::I8253)),
        "PIT ch0 must fire at exact cycle 100,000"
    );
    let resp = m.data_bus.pit8253_tick();
    assert_eq!(resp.i8259_irq, Some(0));
}

#[test]
fn p21_pit_8mhz_base_clock_syncs_with_port42_bit5() {
    let mut cfg = MachineConfig {
        clock_mhz: 8.0,
        pc98: Pc98Config {
            bios_data: Some(vec![0x90; PC98_BIOS_ROM_SIZE]),
            itf_data: Some(vec![0x90; PC98_ITF_ROM_SIZE]),
            pit_clock_8mhz: true,
            ..Pc98Config::default()
        },
    };
    let mut m = Machine::new();
    m.init(cfg.clone());

    // Port 0x42 bit5 (0x20) must be set in 8MHz base clock mode
    assert_eq!(m.data_bus.read_port_u8(0x42) & 0x20, 0x20);

    // Program ch0 Mode 2, reload = 19968 -> 100 Hz @ 1.9968MHz -> 80,000 cycles @ 8MHz
    m.data_bus.write_port_u8(0x77, 0x34);
    m.data_bus.write_port_u8(0x71, (19968 & 0xFF) as u8);
    m.data_bus.write_port_u8(0x71, (19968 >> 8) as u8);

    m.data_bus.update_timing(79_999);
    assert!(!m
        .data_bus
        .take_callees()
        .iter()
        .any(|c| matches!(c, crate::types::TimerCalleeId::I8253)));
    m.data_bus.update_timing(80_000);
    assert!(m
        .data_bus
        .take_callees()
        .iter()
        .any(|c| matches!(c, crate::types::TimerCalleeId::I8253)));

    // Compare with 10MHz base mode: port 0x42 bit5 must be 0
    cfg.pc98.pit_clock_8mhz = false;
    let mut m10 = Machine::new();
    m10.init(cfg);
    assert_eq!(m10.data_bus.read_port_u8(0x42) & 0x20, 0x00);
}

#[test]
fn p21_io_wait_out_5fh_and_toggle_on_off() {
    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];

    let measure_out5f = |clock_mhz: f64, io_wait: bool| -> u64 {
        let cfg = MachineConfig {
            clock_mhz,
            pc98: Pc98Config {
                bios_data: Some(bios.clone()),
                itf_data: Some(itf.clone()),
                io_wait_enabled: io_wait,
                ..Pc98Config::default()
            },
        };
        let mut m = Machine::new();
        m.init(cfg);
        let _ = m.data_bus.take_pending_bus_cycles();
        m.data_bus.write_port_u8(0x5F, 0x00);
        m.data_bus.take_pending_bus_cycles()
    };

    // At 10MHz: 0.6us == 6 cycles; at 20MHz: 0.6us == 12 cycles; disabled: 0 cycles
    assert_eq!(measure_out5f(10.0, true), 6);
    assert_eq!(measure_out5f(20.0, true), 12);
    assert_eq!(measure_out5f(10.0, false), 0);
}

#[test]
fn p21_dmac_bus_hold_cycles_charged_on_sasi_transfer() {
    use crate::machine::modules::disk::hdd::{HddImage, SASI_SPECS};

    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    let mut m = make_pc98_machine(bios, itf);

    let raw = vec![0x5A; SASI_SPECS[0].body_bytes() as usize];
    m.data_bus
        .pc98_sasi_mount_image(0, HddImage::from_bytes_sasi(raw, None).unwrap())
        .unwrap();

    // Program DMAC ch0 for 256-byte write to 0x20000
    m.data_bus.write_port_u8(0x19, 0x00);
    m.data_bus.write_port_u8(0x27, 0x02);
    m.data_bus.write_port_u8(0x01, 0x00);
    m.data_bus.write_port_u8(0x01, 0x00);
    m.data_bus.write_port_u8(0x03, 0xFF);
    m.data_bus.write_port_u8(0x03, 0x00);
    m.data_bus.write_port_u8(0x17, 0x44); // single, write-to-mem, ch0
    m.data_bus.write_port_u8(0x15, 0x00); // unmask ch0

    // Drain setup I/O wait cycles before issuing SASI Read command
    let _ = m.data_bus.take_pending_bus_cycles();
    m.data_bus.write_port_u8(0x82, 0x43); // NRDSW | DMAE | INTE
    m.data_bus.write_port_u8(0x80, 0x01); // select
    for b in [0x08u8, 0x00, 0x00, 0x00, 0x01, 0x00] {
        m.data_bus.write_port_u8(0x80, b);
    }

    // 256 bytes * 8 cycles/byte (@10MHz) = 2048 DMA bus-hold cycles + C-Bus I/O waits
    let charged = m.data_bus.take_pending_bus_cycles();
    assert!(
        charged >= 2048,
        "Expected >= 2048 DMA bus-hold cycles for 256B transfer, got {charged}"
    );
}

#[test]
fn p21_gdc_vsync_hsync_raster_phase_and_frame_rate_sync() {
    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    let mut m = make_pc98_machine(bios, itf);

    // 24.83kHz default mode: target frame rate ≈ 56.42 Hz
    assert!(
        (m.target_frame_rate_hz() - 56.423).abs() < 0.05,
        "unexpected 24kHz VSYNC Hz: {}",
        m.target_frame_rate_hz()
    );

    // At cycle 0 (scanline 0, dot 0): VSYNC=1 (bit5), HSYNC=0 (bit6)
    let st0 = m.data_bus.read_port_u8(0x60);
    assert_ne!(st0 & 0x20, 0);
    assert_eq!(st0 & 0x40, 0);

    // Halfway through active display (cycle 90,000 @ 10MHz ≈ line 223): VSYNC=0
    m.data_bus.update_timing(90_000);
    let st_mid = m.data_bus.read_port_u8(0x60);
    assert_eq!(st_mid & 0x20, 0);

    // Arm VSYNC IRQ2 via port 0x64 and unmask IRQ2 on Master PIC
    m.data_bus.write_port_u8(0x02, 0x00);
    m.data_bus.write_port_u8(0x64, 0x00);

    // Advance past 1 full frame (~177,232 cycles @ 10MHz) -> Pc98Vsync fires -> IRQ2 (INT 0Ah)
    m.data_bus.update_timing(178_000);
    let callees = m.data_bus.take_callees();
    assert!(callees
        .iter()
        .any(|c| matches!(c, crate::types::TimerCalleeId::Pc98Vsync)));
    m.data_bus.pc98_vsync_tick();
    assert_eq!(m.data_bus.pic8259_nextintr(), Some(0x0A));
}

#[test]
fn p21_rtc_deterministic_mode_reproducible_across_instances() {
    use crate::machine::{RtcClockSource, RtcDateTime};

    let read_rtc = |m: &mut Machine| -> [u8; 6] {
        // Time Read (0x03) -> Register Shift (0x01) -> shift out 48 bits via port 0x33 bit0
        m.data_bus.write_port_u8(0x20, 0x03);
        m.data_bus.write_port_u8(0x20, 0x0B);
        m.data_bus.write_port_u8(0x20, 0x03);
        m.data_bus.write_port_u8(0x20, 0x01);
        m.data_bus.write_port_u8(0x20, 0x09);
        m.data_bus.write_port_u8(0x20, 0x01);

        let mut bytes = [0u8; 6];
        for byte_idx in (0..6).rev() {
            let mut b = 0u8;
            for bit in 0..8 {
                b |= (m.data_bus.read_port_u8(0x33) & 0x01) << bit;
                m.data_bus.write_port_u8(0x20, 0x11);
                m.data_bus.write_port_u8(0x20, 0x01);
            }
            bytes[byte_idx] = b;
        }
        bytes
    };

    let make_det = || {
        let cfg = MachineConfig {
            clock_mhz: 10.0,
            pc98: Pc98Config {
                bios_data: Some(vec![0x90; PC98_BIOS_ROM_SIZE]),
                itf_data: Some(vec![0x90; PC98_ITF_ROM_SIZE]),
                rtc_clock: RtcClockSource::Deterministic {
                    base: RtcDateTime {
                        year: 1993,
                        month: 11,
                        day: 20,
                        hour: 10,
                        minute: 20,
                        second: 30,
                    },
                },
                ..Pc98Config::default()
            },
        };
        let mut m = Machine::new();
        m.init(cfg);
        m
    };

    let mut m1 = make_det();
    let mut m2 = make_det();
    m1.data_bus.update_timing(50_000_000); // +5.0 seconds
    m2.data_bus.update_timing(50_000_000);

    let t1 = read_rtc(&mut m1);
    let t2 = read_rtc(&mut m2);
    assert_eq!(t1, t2);
    assert_eq!(t1[0], 0x93);
    assert_eq!(t1[2], 0x20);
    assert_eq!(t1[3], 0x10);
    assert_eq!(t1[4], 0x20);
    assert_eq!(t1[5], 0x35); // 30s + 5s = 35s
}

fn make_p22_emu_core(itf_code: &[u8], rtc_det: bool) -> crate::emu_api::EmuCore {
    use crate::emu_api::{EmuCore, RtcClockSource, RtcDateTime};
    let bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    let mut itf = vec![0x90; PC98_ITF_ROM_SIZE];
    // Reset vector at 0xFFFF:0x0000 -> itf offset 0x7FF0: JMP FAR F800:0000
    itf[0x7FF0..0x7FF5].copy_from_slice(&[0xEA, 0x00, 0x00, 0x00, 0xF8]);
    itf[..itf_code.len()].copy_from_slice(itf_code);

    let mut cfg = MachineConfig {
        clock_mhz: PC98_DEFAULT_SPEED,
        pc98: Pc98Config {
            bios_data: Some(bios),
            itf_data: Some(itf),
            rtc_clock: if rtc_det {
                RtcClockSource::Deterministic {
                    base: RtcDateTime {
                        year: 1995,
                        month: 1,
                        day: 1,
                        hour: 12,
                        minute: 0,
                        second: 0,
                    },
                }
            } else {
                RtcClockSource::HostLocal
            },
            ..Pc98Config::default()
        },
    };
    cfg.pc98.enable_sound86 = true;
    let mut core = EmuCore::new();
    core.init_machine(cfg).expect("init_machine");
    core
}

#[test]
fn p22_step_instruction_and_run_cycles_stop_reasons() {
    use crate::emu_api::StopReason;
    // F800:0000:
    //   B8 34 12  MOV AX, 1234h
    //   40        INC AX
    //   F4        HLT
    //   EB FE     JMP $
    let code = [0xB8, 0x34, 0x12, 0x40, 0xF4, 0xEB, 0xFE];
    let mut core = make_p22_emu_core(&code, true);

    // Step 1: JMP FAR F800:0000 at FFFF:0000
    let r1 = core.step_instruction();
    assert_eq!(r1.stop_reason, StopReason::StepComplete);
    assert_eq!(r1.executed_instructions, 1);
    assert_eq!(core.snapshot().cpu.cs, 0xF800);
    assert_eq!(core.snapshot().cpu.ip, 0x0000);

    // Step 2: MOV AX, 1234h
    let r2 = core.step_instruction();
    assert_eq!(r2.stop_reason, StopReason::StepComplete);
    assert_eq!(core.snapshot().cpu.ax, 0x1234);

    // Step 3: INC AX
    let r3 = core.step_instruction();
    assert_eq!(r3.stop_reason, StopReason::StepComplete);
    assert_eq!(core.snapshot().cpu.ax, 0x1235);

    // Step 4: HLT -> executes HLT instruction
    let r4 = core.step_instruction();
    assert_eq!(r4.stop_reason, StopReason::StepComplete);
    assert_eq!(core.snapshot().cpu.hlt_state, 1);

    // Step 5: CPU is halted -> CpuHalted
    let r5 = core.step_instruction();
    assert_eq!(r5.stop_reason, StopReason::CpuHalted);
    assert_eq!(r5.executed_instructions, 0);

    // run_cycles budget stop on a tight NOP loop
    let loop_code = [0x90, 0xEB, 0xFD]; // NOP; JMP -3
    let mut core2 = make_p22_emu_core(&loop_code, true);
    let rc = core2.run_cycles(200);
    assert_eq!(rc.stop_reason, StopReason::CycleBudget);
    assert!(rc.executed_cycles >= 200);
    assert!(rc.executed_instructions > 10);
}

#[test]
fn p22_observer_pc_breakpoint_stops_before_instruction() {
    use crate::emu_api::{
        ExecutionObserver, InstructionEvent, ObserverControl, RunOptions, StopReason,
    };

    struct PcBreakObserver {
        target_cs: u16,
        target_ip: u16,
    }
    impl ExecutionObserver for PcBreakObserver {
        const WANTS_INSTRUCTION: bool = true;
        fn on_instruction_pre(&mut self, evt: &InstructionEvent) -> ObserverControl {
            if evt.cs == self.target_cs && evt.ip == self.target_ip {
                ObserverControl::Break(42)
            } else {
                ObserverControl::Continue
            }
        }
    }

    // F800:0000: MOV AX, 0x1111 (3B)
    // F800:0003: MOV AX, 0x2222 (3B) <- breakpoint here
    // F800:0006: JMP $
    let code = [0xB8, 0x11, 0x11, 0xB8, 0x22, 0x22, 0xEB, 0xFE];
    let mut core = make_p22_emu_core(&code, true);
    let mut obs = PcBreakObserver {
        target_cs: 0xF800,
        target_ip: 0x0003,
    };

    let res = core.run_cycles_with_observer(10_000, RunOptions::default(), &mut obs);
    assert_eq!(res.stop_reason, StopReason::ObserverBreak(42));
    // Stopped BEFORE executing MOV AX, 0x2222 -> AX must still be 0x1111 and IP == 0x0003!
    let snap = core.snapshot();
    assert_eq!(snap.cpu.cs, 0xF800);
    assert_eq!(snap.cpu.ip, 0x0003);
    assert_eq!(snap.cpu.ax, 0x1111);

    // Resuming with step_instruction executes MOV AX, 0x2222 cleanly!
    let r_step = core.step_instruction();
    assert_eq!(r_step.stop_reason, StopReason::StepComplete);
    assert_eq!(core.snapshot().cpu.ax, 0x2222);
    assert_eq!(core.snapshot().cpu.ip, 0x0006);
}

#[test]
fn p22_observer_memory_io_and_cbus_breakpoints() {
    use crate::emu_api::{
        ExecutionObserver, IoAccessEvent, IoTarget, MemoryAccessEvent, ObserverControl, RunOptions,
        StopReason,
    };

    struct BusWatchObserver {
        saw_mem_write: bool,
        saw_onboard_io: bool,
        saw_cbus_io: bool,
        saw_unmapped_io: bool,
        break_on_cbus: bool,
    }
    impl ExecutionObserver for BusWatchObserver {
        const WANTS_INSTRUCTION: bool = false;
        const WANTS_MEMORY: bool = true;
        const WANTS_IO: bool = true;

        fn on_memory_access(&mut self, evt: &MemoryAccessEvent) -> ObserverControl {
            if evt.is_write && !evt.is_fetch && evt.phys_addr24 == 0x000500 && evt.value == 0x5A {
                self.saw_mem_write = true;
            }
            ObserverControl::Continue
        }

        fn on_io_access(&mut self, evt: &IoAccessEvent) -> ObserverControl {
            match evt.target {
                IoTarget::Onboard if evt.port == 0x0031 && !evt.is_write => {
                    self.saw_onboard_io = true;
                }
                IoTarget::Unmapped if evt.port == 0x0333 && !evt.is_write => {
                    self.saw_unmapped_io = true;
                }
                IoTarget::Cbus(0) if evt.port == 0x0188 && !evt.is_write => {
                    self.saw_cbus_io = true;
                    if self.break_on_cbus {
                        return ObserverControl::Break(99);
                    }
                }
                _ => {}
            }
            ObserverControl::Continue
        }
    }

    // F800:0000:
    //   31 C0        XOR AX, AX
    //   8E D8        MOV DS, AX
    //   C6 06 00 05 5A  MOV BYTE PTR [0500h], 5Ah
    //   E4 31        IN AL, 31h            (Onboard PPI)
    //   BA 33 03     MOV DX, 0333h
    //   EC           IN AL, DX             (Unmapped)
    //   BA 88 01     MOV DX, 0188h
    //   EC           IN AL, DX             (C-Bus Slot 0 Sound86)
    //   EB FE        JMP $
    let code = [
        0x31, 0xC0, 0x8E, 0xD8, 0xC6, 0x06, 0x00, 0x05, 0x5A, 0xE4, 0x31, 0xBA, 0x33, 0x03, 0xEC,
        0xBA, 0x88, 0x01, 0xEC, 0xEB, 0xFE,
    ];
    let mut core = make_p22_emu_core(&code, true);
    let mut obs = BusWatchObserver {
        saw_mem_write: false,
        saw_onboard_io: false,
        saw_cbus_io: false,
        saw_unmapped_io: false,
        break_on_cbus: true,
    };

    let res = core.run_cycles_with_observer(10_000, RunOptions::default(), &mut obs);
    assert_eq!(res.stop_reason, StopReason::ObserverBreak(99));
    assert!(obs.saw_mem_write);
    assert!(obs.saw_onboard_io);
    assert!(obs.saw_unmapped_io);
    assert!(obs.saw_cbus_io);
}

#[test]
fn p22_observer_irq_and_software_int_breakpoints() {
    use crate::emu_api::{
        ExecutionObserver, IrqDeliveredEvent, IrqEvent, ObserverControl, RunOptions,
        SoftwareIntEvent, StopReason,
    };

    struct IntObserver {
        sw_ints: Vec<(u8, u16)>,
        irqs_raised: Vec<u8>,
        irqs_delivered: Vec<(u8, u8)>,
        break_on_sw_int: Option<u8>,
        break_on_irq: Option<u8>,
    }
    impl ExecutionObserver for IntObserver {
        const WANTS_INSTRUCTION: bool = false;
        const WANTS_INTERRUPT: bool = true;

        fn on_software_int(&mut self, evt: &SoftwareIntEvent) -> ObserverControl {
            self.sw_ints.push((evt.int_num, evt.ax));
            if self.break_on_sw_int == Some(evt.int_num) {
                ObserverControl::Break(21)
            } else {
                ObserverControl::Continue
            }
        }

        fn on_irq_raised(&mut self, evt: &IrqEvent) -> ObserverControl {
            self.irqs_raised.push(evt.irq);
            if self.break_on_irq == Some(evt.irq) {
                ObserverControl::Break(100 + evt.irq as u32)
            } else {
                ObserverControl::Continue
            }
        }

        fn on_irq_delivered(&mut self, evt: &IrqDeliveredEvent) -> ObserverControl {
            self.irqs_delivered.push((evt.irq, evt.vector));
            ObserverControl::Continue
        }
    }

    // F800:0000:
    //   B8 00 4C  MOV AX, 4C00h
    //   CD 21     INT 21h
    //   FB        STI
    //   EB FE     JMP $
    let code = [0xB8, 0x00, 0x4C, 0xCD, 0x21, 0xFB, 0xEB, 0xFE];
    let mut core = make_p22_emu_core(&code, true);
    // Point INT 21h (0000:0084) to an IRET at 0000:0600
    core.poke_phys(0x000600, &[0xCF]); // IRET
    core.poke_phys(0x000084, &[0x00, 0x06, 0x00, 0x00]); // 0000:0600

    let mut obs = IntObserver {
        sw_ints: Vec::new(),
        irqs_raised: Vec::new(),
        irqs_delivered: Vec::new(),
        break_on_sw_int: Some(0x21),
        break_on_irq: None,
    };

    let res = core.run_cycles_with_observer(5_000, RunOptions::default(), &mut obs);
    assert_eq!(res.stop_reason, StopReason::ObserverBreak(21));
    assert_eq!(obs.sw_ints, vec![(0x21, 0x4C00)]);

    // Now break on IRQ 1 (Keyboard) raised by pushing a deterministic key press!
    obs.break_on_sw_int = None;
    obs.break_on_irq = Some(1);
    core.push_key(0x1D, true);
    let res2 = core.run_cycles_with_observer(200_000, RunOptions::default(), &mut obs);
    assert_eq!(res2.stop_reason, StopReason::ObserverBreak(101));
    assert!(obs.irqs_raised.contains(&1));
}

#[test]
fn p22_observer_dma_transfer_hook() {
    use crate::emu_api::{DmaDirection, DmaTransferEvent, ExecutionObserver, ObserverControl};
    use crate::machine::observer::OBS_DMA;

    // Verify FDC DMA read emits DmaTransferEvent when OBS_DMA is active on DataBus
    let mut bios = vec![0x90; PC98_BIOS_ROM_SIZE];
    bios[0] = 0x90;
    let itf = vec![0x90; PC98_ITF_ROM_SIZE];
    let mut m = make_pc98_machine(bios, itf);

    // Mount a minimal 1.2MB (2HD) floppy with known sector 0 signature
    let mut fdd = vec![0u8; 1_261_568];
    fdd[0] = 0xDE;
    fdd[1] = 0xAD;
    m.insert_disk(0, fdd, None).expect("insert 2HD");

    // Program DMAC ch2 (1MB FDC): write-to-memory (0x46), addr=0x2000, count=1 (2 bytes), unmask ch2
    m.data_bus.write_port_u8(0x19, 0x00); // clear flipflop
    m.data_bus.write_port_u8(0x09, 0x00); // addr lo
    m.data_bus.write_port_u8(0x09, 0x20); // addr hi = 0x2000
    m.data_bus.write_port_u8(0x0B, 0x01); // count lo = 1 (2 bytes)
    m.data_bus.write_port_u8(0x0B, 0x00); // count hi
    m.data_bus.write_port_u8(0x23, 0x00); // ch2 page = 0
    m.data_bus.write_port_u8(0x17, 0x46); // single, write-to-mem, ch2
    m.data_bus.write_port_u8(0x15, 0x02); // unmask ch2

    // Enable DMA observation on DataBus and trigger FDC Read Data (C=0,H=0,R=1,N=3)
    m.data_bus.set_observe_mask(OBS_DMA);
    m.data_bus.write_port_u8(0x94, 0x18);
    for &b in &[0x46u8, 0x00, 0x00, 0x00, 0x01, 0x03, 0x08, 0x35, 0xFF] {
        m.data_bus.write_port_u8(0x92, b);
    }

    struct DmaCollector(Vec<DmaTransferEvent>);
    impl ExecutionObserver for DmaCollector {
        const WANTS_INSTRUCTION: bool = false;
        const WANTS_DMA: bool = true;
        fn on_dma_transfer(&mut self, evt: &DmaTransferEvent) -> ObserverControl {
            self.0.push(*evt);
            ObserverControl::Continue
        }
    }

    let events = m.data_bus.take_observed_events();
    let mut collector = DmaCollector(Vec::new());
    for evt in &events {
        if let crate::machine::observer::BusEvent::Dma(d) = evt {
            collector.on_dma_transfer(d);
        }
    }
    m.data_bus.set_observe_mask(0);

    assert_eq!(collector.0.len(), 2);
    assert_eq!(collector.0[0].ch, 2);
    assert_eq!(collector.0[0].phys_addr24, 0x002000);
    assert_eq!(collector.0[0].byte_val, 0xDE);
    assert_eq!(collector.0[0].dir, DmaDirection::WriteToMemory);
    assert!(!collector.0[0].is_tc);
    assert_eq!(collector.0[1].phys_addr24, 0x002001);
    assert_eq!(collector.0[1].byte_val, 0xAD);
    assert!(collector.0[1].is_tc);
}

#[test]
fn p22_system_snapshot_pod_and_side_effect_free_memory_api() {
    use crate::emu_api::{CBUS_KIND_SOUND86, CPU_MODEL_V30};

    let code = [0x90, 0xEB, 0xFD];
    let mut core = make_p22_emu_core(&code, true);
    let _ = core.step_instruction();

    // Side-effect-free poke_phys / peek_phys / peek_seg_off
    core.poke_phys(0x001234, &[0x11, 0x22, 0x33, 0x44]);
    let mut buf = [0u8; 4];
    core.peek_phys(0x001234, &mut buf);
    assert_eq!(buf, [0x11, 0x22, 0x33, 0x44]);

    let mut seg_buf = [0u8; 4];
    core.peek_seg_off(0x0123, 0x0004, &mut seg_buf);
    assert_eq!(seg_buf, [0x11, 0x22, 0x33, 0x44]);

    // TVRAM & G-RAM side-effect-free inspection
    core.poke_phys(0x0A0000, &[0x41, 0x00]);
    let tvram = core.read_tvram();
    assert_eq!(tvram[0], 0x41);
    core.poke_phys(0x0A8000, &[0xAA]);
    let plane_b = core.read_gram_plane(0, 0).expect("bank 0 plane B");
    assert_eq!(plane_b[0], 0xAA);
    assert!(core.read_gram_plane(2, 0).is_none());

    // SystemSnapshot consistency
    let snap = core.snapshot();
    assert_eq!(snap.cpu.cpu_model, CPU_MODEL_V30);
    assert_eq!(snap.cpu.cs, 0xF800);
    assert_eq!(snap.cpu.ip, 0x0000);
    assert_eq!(snap.cpu.phys_pc, 0x0F8000);
    assert_eq!(snap.pic.master.int_offset, 0x08);
    assert_eq!(snap.pic.slave.int_offset, 0x10);
    assert_eq!(snap.sys_io.itf_bank, 1);
    assert_eq!(snap.cbus.slots[0].kind, CBUS_KIND_SOUND86);
    assert_eq!(snap.cbus.slots[0].enabled, 1);
}

#[test]
fn p22_text_screen_utf8_ank_kana_box_and_kanji() {
    // Enable Master GDC text display (0x0D to port 0x62) and inspect UTF-8 text screen!
    // F800:0000: B0 0D E6 62 EB FE (MOV AL, 0Dh; OUT 62h, AL; JMP $)
    let code = [0xB0, 0x0D, 0xE6, 0x62, 0xEB, 0xFE];
    let mut core = make_p22_emu_core(&code, true);
    let _ = core.run_cycles(200);

    // Helper to write an ANK cell at (row, col) with visible attribute (0xE1)
    let write_ank = |core: &mut crate::emu_api::EmuCore, row: u32, col: u32, ch: u8, attr: u8| {
        let cell = row * 80 + col;
        core.poke_phys(0x0A0000 + cell * 2, &[ch, 0x00]);
        core.poke_phys(0x0A2000 + cell * 2, &[attr, 0x00]);
    };
    // Helper to write a PC-98 2-cell JIS X 0208 Kanji at (row, col..col+1)
    let write_jis = |core: &mut crate::emu_api::EmuCore, row: u32, col: u32, jis1: u8, jis2: u8| {
        let ku = jis1 - 0x20;
        let c0 = row * 80 + col;
        let c1 = c0 + 1;
        core.poke_phys(0x0A0000 + c0 * 2, &[ku, jis2]);
        core.poke_phys(0x0A0000 + c1 * 2, &[ku | 0x80, jis2]);
        core.poke_phys(0x0A2000 + c0 * 2, &[0xE1, 0x00]);
        core.poke_phys(0x0A2000 + c1 * 2, &[0xE1, 0x00]);
    };

    // Row 0: "PC-98 " + hidden 'X' (attr=0xE0, ST=0 -> space) + "ｱｲ" (0xB1, 0xB2)
    for (i, &b) in b"PC-98 ".iter().enumerate() {
        write_ank(&mut core, 0, i as u32, b, 0xE1);
    }
    write_ank(&mut core, 0, 6, b'X', 0xE0); // hidden!
    write_ank(&mut core, 0, 7, 0xB1, 0xE1); // ｱ
    write_ank(&mut core, 0, 8, 0xB2, 0xE1); // ｲ

    // Row 1: Kanji "あ漢①" (JIS 0x2422, 0x3441, NEC row13 0x2D21)
    write_jis(&mut core, 1, 0, 0x24, 0x22); // あ
    write_jis(&mut core, 1, 2, 0x34, 0x41); // 漢
    write_jis(&mut core, 1, 4, 0x2D, 0x21); // ①

    // Row 2: PC-98 ANK box drawing "┌─┐" (0x98, 0x95, 0x99) + "円" (0xF1)
    write_ank(&mut core, 2, 0, 0x98, 0xE1);
    write_ank(&mut core, 2, 1, 0x95, 0xE1);
    write_ank(&mut core, 2, 2, 0x99, 0xE1);
    write_ank(&mut core, 2, 3, 0xF1, 0xE1);

    let lines = core.read_text_screen_lines(false);
    assert!(lines.len() >= 25);
    assert_eq!(lines[0], "PC-98  ｱｲ");
    assert_eq!(lines[1], "あ漢①");
    assert_eq!(lines[2], "┌─┐円");

    let utf8 = core.read_text_screen_utf8();
    assert!(utf8.contains("PC-98  ｱｲ"));
    assert!(utf8.contains("あ漢①"));
    assert!(utf8.contains("┌─┐円"));
}

#[test]
fn p22_frame_output_and_headless_determinism() {
    use crate::emu_api::{FrameCaptureOptions, StopReason};

    // Simple deterministic loop exercising memory, I/O, and CPU registers
    // F800:0000: 40 (INC AX); E6 5F (OUT 5Fh, AL); EB FB (JMP -5)
    let code = [0x40, 0xE6, 0x5F, 0xEB, 0xFB];
    let mut core_a = make_p22_emu_core(&code, true);
    let mut core_b = make_p22_emu_core(&code, true);

    let capture = FrameCaptureOptions {
        include_tvram: true,
        include_palette: true,
        include_snapshot: true,
        include_text_utf8: true,
    };

    core_a.push_key(0x1D, true);
    core_b.push_key(0x1D, true);

    let out_a = core_a.step_frame_queued(capture);
    let out_b = core_b.step_frame_queued(capture);

    assert_eq!(out_a.run_result.stop_reason, StopReason::FrameComplete);
    assert_eq!(out_a.frame_number, 1);
    assert!(out_a.total_cycles > 0);
    assert_eq!(out_a.framebuffer.width, 640);
    assert_eq!(out_a.framebuffer.height, 400);
    assert!(!out_a.audio_samples.is_empty());
    assert!(out_a.tvram.as_ref().is_some_and(|v| v.len() == 0x4000));
    assert!(out_a.palette.is_some());
    assert!(out_a.snapshot.is_some());
    assert!(out_a.text_utf8.is_some());

    // Strict headless determinism across two independent EmuCore instances
    assert_eq!(out_a.run_result, out_b.run_result);
    assert_eq!(out_a.total_cycles, out_b.total_cycles);
    assert_eq!(out_a.snapshot, out_b.snapshot);
    assert_eq!(out_a.framebuffer.pixels, out_b.framebuffer.pixels);
    assert_eq!(out_a.audio_samples, out_b.audio_samples);
}

#[test]
fn p22_debug_probe_observer_generates_report() {
    let code = [0xE4, 0x31, 0x90, 0xEB, 0xFB]; // IN AL, 31h; NOP; JMP -5
    let mut core = make_p22_emu_core(&code, true);
    core.start_debug_probe(2, false);

    let mut events = VecDeque::new();
    let _ = core.run_frame(&mut events);
    assert!(core.take_debug_probe_report().is_none()); // still profiling frame 2/2

    let _ = core.run_frame(&mut events);
    let report = core
        .take_debug_probe_report()
        .expect("report ready after 2 frames");
    assert!(report.contains("QuteBee Debug Snapshot #001"));
    assert!(report.contains("0x0031"));
    assert!(report.contains("## 11. Text Screen (UTF-8)"));
}

#[test]
fn p22_poke_phys_respects_extended_bank_windows() {
    let config = MachineConfig {
        clock_mhz: PC98_DEFAULT_SPEED,
        pc98: Pc98Config {
            cpu: super::CpuModel::I286,
            ext_mem_kb: 1024,
            bios_data: Some(vec![0x90; PC98_BIOS_ROM_SIZE]),
            itf_data: Some(vec![0x90; PC98_ITF_ROM_SIZE]),
            ..Pc98Config::default()
        },
    };
    let mut m = Machine::new();
    m.init(config);

    // Seed conventional RAM (0x080010) and TVRAM (0x0A0010)
    m.poke_phys(0x08_0010, &[0x11]);
    m.poke_phys(0x0A_0010, &[0x22]);

    // Map 0x100000..=0x11FFFF into 0x080000..=0x09FFFF (port 0x0461)
    // and 0x120000..=0x13FFFF into 0x0A0000..=0x0BFFFF (port 0x0463)
    m.data_bus.write_port_u8(0x0461, 0x10);
    m.data_bus.write_port_u8(0x0463, 0x12);

    m.poke_phys(0x08_0010, &[0xAA]);
    m.poke_phys(0x0A_0010, &[0xBB]);

    let mut b = [0u8; 1];
    m.peek_phys(0x08_0010, &mut b);
    assert_eq!(b, [0xAA]);
    m.peek_phys(0x10_0010, &mut b);
    assert_eq!(b, [0xAA]);

    m.peek_phys(0x0A_0010, &mut b);
    assert_eq!(b, [0xBB]);
    m.peek_phys(0x12_0010, &mut b);
    assert_eq!(b, [0xBB]);

    // Restoring default banks must leave underlying conventional RAM / TVRAM untouched
    m.data_bus.write_port_u8(0x0461, 0x08);
    m.data_bus.write_port_u8(0x0463, 0x0A);
    m.peek_phys(0x08_0010, &mut b);
    assert_eq!(b, [0x11]);
    m.peek_phys(0x0A_0010, &mut b);
    assert_eq!(b, [0x22]);
}
