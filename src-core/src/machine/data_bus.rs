// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/machine.c`, `memory.c`, `ports.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use crate::{
    machine::{
        cbus::{CbusAction, CbusDevice, CbusIoCtx, CbusManager, CbusSlotId, CbusSlotInfo},
        chipset::{
            i8237::I8237A,
            i8255::{Pc98Printer8255, Pc98SysPort8255},
            pc98_sys::{
                Pc98Artic, Pc98CpuCtrl, Pc98NecIo, Pc98Nmi, Pc98P3Stubs, Pc98SystemIo,
                PC98_DEFAULT_DIPSW,
            },
            pic8259::DualPic8259,
            pit8253::{Pit8253, Pit8253Response},
            upd4990::{RtcClockSource, Upd4990},
        },
        cpu::CpuModel,
        machine_definition::{AudioVolumeConfig, MachineConfig},
        memory_map::MemoryMap,
        modules::{
            audio::{
                pc98_mpu98ii::{Mpu98iiAction, Mpu98iiStatus},
                pc98_sound86::{Sound86Action, TimerUpdate},
                pcspeaker::{PcSpeaker, PC_SPEAKER_GATE_TIMER2, PC_SPEAKER_USE_TIMER2},
                sf2_synth::LoadedSoundFont,
            },
            disk::{
                fdc::{FddDriveStatus, Pc98Fdc},
                hdd::{DiskActivityKind, HddError, HddImage, SasiDriveStatus, MAX_HDD_SECTOR_SIZE},
                sasi::{SASI_DMACH, SASI_IRQ},
            },
            input::pc98_kbd::{Pc98KbdAction, Pc98Keyboard},
            input::pc98_mouse::Pc98Mouse,
            video::{
                pc98_cgrom::Pc98CgRom, pc98_crtc::Pc98Crtc, pc98_egc::Pc98Egc, pc98_gdc::Pc98Gdc,
                pc98_grcg::Pc98Grcg, pc98_grcg::PC98_GRAM_PLANE_SIZE, pc98_video::Pc98Video,
            },
        },
        observer::{
            BusEvent, DmaDirection, DmaTransferEvent, IoAccessEvent, IoTarget, IrqEvent,
            MemoryAccessEvent, SoftwareIntEvent, OBS_DMA, OBS_INT, OBS_IO, OBS_MEM,
        },
        ports::{Ports, PortsCalleeId},
        snapshot::{
            CbusSnapshot, DmacSnapshot, GdcSnapshot, PicSnapshot, PitSnapshot, PpiSnapshot,
            SysIoSnapshot,
        },
        timing::Timing,
    },
    types::{
        normalize_ext_mem_kb, TimerCalleeId, PC98_FDC_INT_DELAY_CYCLES, PC98_KBD_XFER_HZ,
        PC98_SASI_INT_DELAY_CYCLES, SAMPLE_RATE,
    },
};
use anyhow::Result;
use std::path::PathBuf;

pub struct DataBus {
    mem_map: MemoryMap,
    ports: Ports,
    i8237: I8237A,
    pit8253: Pit8253,
    pcspeaker: PcSpeaker,
    timing: Timing,
    pic_pc98: DualPic8259,
    sysport_pc98: Pc98SysPort8255,
    printer_pc98: Pc98Printer8255,
    upd4990: Upd4990,
    pc98_sys: Pc98SystemIo,
    pc98_video: Pc98Video,
    pc98_pit_timer_id: Option<u32>,
    pc98_vsync_timer_id: Option<u32>,
    io_wait_enabled: bool,
    pending_bus_cycles: u64,
    pc98_fdc: Pc98Fdc,
    pc98_fdc_timer_id: Option<u32>,
    cbus: CbusManager,
    pc98_sasi_timer_id: Option<u32>,
    pc98_kbd: Pc98Keyboard,
    pc98_kbd_timer_id: Option<u32>,
    pc98_mouse: Pc98Mouse,
    pc98_mouse_timer_id: Option<u32>,
    initial_dipsw: [u8; 3],
    pc98_opna_timer_a_id: Option<u32>,
    pc98_opna_timer_b_id: Option<u32>,
    pc98_pcm86_timer_id: Option<u32>,
    pc98_mpu98ii_timer_id: Option<u32>,
    audio_volumes: AudioVolumeConfig,
    last_pit_cpu_cycles: u64,
    observe_mask: u8,
    observed_events: Vec<BusEvent>,
}

impl DataBus {
    pub fn new() -> DataBus {
        DataBus {
            mem_map: MemoryMap::new(),
            ports: Ports::new(),
            i8237: I8237A::new(),
            pit8253: Pit8253::new(),
            pcspeaker: PcSpeaker::new(),
            timing: Timing::new(),
            pic_pc98: DualPic8259::new(),
            sysport_pc98: Pc98SysPort8255::new(),
            printer_pc98: Pc98Printer8255::new(),
            upd4990: Upd4990::new(),
            pc98_sys: Pc98SystemIo::new(PC98_DEFAULT_DIPSW),
            pc98_video: Pc98Video::new(),
            pc98_pit_timer_id: None,
            pc98_vsync_timer_id: None,
            io_wait_enabled: true,
            pending_bus_cycles: 0,
            pc98_fdc: Pc98Fdc::new(),
            pc98_fdc_timer_id: None,
            cbus: CbusManager::new(),
            pc98_sasi_timer_id: None,
            pc98_kbd: Pc98Keyboard::new(),
            pc98_kbd_timer_id: None,
            pc98_mouse: Pc98Mouse::new(),
            pc98_mouse_timer_id: None,
            initial_dipsw: PC98_DEFAULT_DIPSW,
            pc98_opna_timer_a_id: None,
            pc98_opna_timer_b_id: None,
            pc98_pcm86_timer_id: None,
            pc98_mpu98ii_timer_id: None,
            audio_volumes: AudioVolumeConfig::default(),
            last_pit_cpu_cycles: 0,
            observe_mask: 0,
            observed_events: Vec::new(),
        }
    }

    pub fn is_itf_bank(&self) -> bool {
        self.mem_map.is_itf_bank()
    }

    pub fn take_cpu_reset_request(&mut self) -> bool {
        self.pc98_sys.cpu_ctrl.take_reset_request()
    }

    pub fn trigger_cpu_shutdown_reset(&mut self) {
        self.pc98_sys.cpu_ctrl.disable_a20();
        self.mem_map.set_a20_enabled(false);
    }

    pub fn a20_enabled(&self) -> bool {
        self.mem_map.a20_enabled()
    }

    pub fn set_ext_ram_size(&mut self, bytes: usize) {
        self.mem_map.set_ext_ram_size(bytes);
    }

    pub fn ext_mem_kb(&self) -> u32 {
        self.mem_map.ext_ram_kb()
    }

    pub fn effective_ext_mem_128k_blocks(&self) -> u8 {
        self.mem_map.effective_ext_mem_128k_blocks()
    }

    pub fn pc98_vsync_tick(&mut self) {
        let cycles = self.timing.cycles();
        let freq = self.timing.freq();
        let (raise_irq2, next_cycle) = self.pc98_video.on_vsync_edge(cycles, freq);
        if raise_irq2 {
            self.raise_irq(2);
        }
        if let Some(id) = self.pc98_vsync_timer_id {
            self.timing.schedule_at(id, next_cycle);
        }
    }

    pub fn pc98_fdc_int_tick(&mut self) {
        if let Some(id) = self.pc98_fdc_timer_id {
            self.timing.disable_timer(id);
        }
        let irq = self.pc98_fdc.fire_delayed_irq();
        self.raise_irq(irq);
    }

    pub fn pc98_fdc_insert(
        &mut self,
        drive_num: usize,
        data: Vec<u8>,
        path: Option<PathBuf>,
    ) -> Result<()> {
        self.pc98_fdc.insert_disk(drive_num, data, path)?;
        self.pc98_fdc.notify_media_change(drive_num);
        self.sync_pc98_fdc_dreq_and_irq();
        Ok(())
    }

    pub fn pc98_fdc_insert_with_protect(
        &mut self,
        drive_num: usize,
        data: Vec<u8>,
        path: Option<PathBuf>,
        force_write_protect: bool,
    ) -> Result<()> {
        self.pc98_fdc
            .insert_disk_with_protect(drive_num, data, path, force_write_protect)?;
        self.pc98_fdc.notify_media_change(drive_num);
        self.sync_pc98_fdc_dreq_and_irq();
        Ok(())
    }

    pub fn pc98_fdc_eject(&mut self, drive_num: usize) -> Result<()> {
        self.pc98_fdc.eject_disk(drive_num)?;
        self.pc98_fdc.notify_media_change(drive_num);
        self.sync_pc98_fdc_dreq_and_irq();
        Ok(())
    }

    pub fn pc98_fdc_set_write_protected(
        &mut self,
        drive_num: usize,
        protected: bool,
    ) -> Result<()> {
        self.pc98_fdc.set_write_protected(drive_num, protected)
    }

    pub fn pc98_fdd_statuses(&self) -> [FddDriveStatus; 2] {
        self.pc98_fdc.drive_statuses()
    }

    pub fn has_dirty_pc98_fdc(&self) -> bool {
        self.pc98_fdc.has_dirty_disk()
    }

    pub fn flush_pc98_fdc_to_disk(&mut self) -> Result<()> {
        self.pc98_fdc.flush_to_disk()
    }

    pub fn pc98_sasi_int_tick(&mut self) {
        if let Some(id) = self.pc98_sasi_timer_id {
            self.timing.disable_timer(id);
        }
        if self.cbus.sasi_mut().fire_delayed_irq()
            && self
                .cbus
                .irq_router_mut()
                .assert(CbusSlotId::SASI, SASI_IRQ)
        {
            self.raise_irq(SASI_IRQ);
        }
        self.sync_pc98_sasi_dreq_and_irq();
    }

    pub fn pc98_sasi_mount_image(&mut self, unit: usize, image: HddImage) -> Result<()> {
        self.cbus.sasi_mut().mount_image(unit, image)?;
        if !self.mem_map.has_sasi_rom() {
            self.mem_map.set_pc98_default_sasi_rom();
        }
        Ok(())
    }

    pub fn pc98_hdd_statuses(&self) -> [SasiDriveStatus; 2] {
        self.cbus.sasi().drive_statuses()
    }

    pub fn has_dirty_pc98_sasi(&self) -> bool {
        self.cbus.sasi().has_dirty_disk()
    }

    pub fn flush_pc98_sasi_to_disk(&mut self) -> Result<()> {
        self.cbus.sasi_mut().flush_to_disk()
    }

    pub fn take_pc98_sasi_bios_trap(&mut self) -> bool {
        self.cbus.sasi_mut().take_bios_trap()
    }

    pub fn take_pc98_hdd_activity(&mut self) -> [DiskActivityKind; 2] {
        self.cbus.sasi_mut().take_activity()
    }

    pub fn attach_cbus_device(
        &mut self,
        dev: Box<dyn CbusDevice>,
    ) -> std::result::Result<CbusSlotId, String> {
        self.cbus
            .attach_custom(dev, &mut self.ports, &mut self.mem_map)
    }

    pub fn detach_cbus_device(&mut self, slot: CbusSlotId) -> Option<Box<dyn CbusDevice>> {
        let (dev, cleared_irqs) =
            self.cbus
                .detach_custom(slot, &mut self.ports, &mut self.mem_map)?;
        for irq in cleared_irqs {
            self.pic_pc98.clear_irq(irq);
        }
        Some(dev)
    }

    pub fn cbus_slot_infos(&self) -> Vec<CbusSlotInfo> {
        self.cbus.slot_infos(&self.mem_map)
    }

    /// Executes SASI `INT 1Bh` BIOS call trapped from `DEFAULT_SASI_BIOS_ROM` (`0x07EF`).
    /// Stack layout at `SS:BP` matches PC-98 BIOS `INT 1Bh` (`bios_ux.rom` 0xFF282 / NP2 `B1BREG`).
    pub fn exec_pc98_sasi_bios(&mut self, ss: u16, bp: u16) {
        let stack_addr = |off: u16| ((ss as u32) << 4) + (bp.wrapping_add(off) as u32);
        let ax = self.read16(stack_addr(0x00));
        let bx = self.read16(stack_addr(0x02));
        let cx = self.read16(stack_addr(0x04));
        let dx = self.read16(stack_addr(0x06));
        let caller_bp = self.read16(stack_addr(0x08));
        let es = self.read16(stack_addr(0x0A));
        let mut flags_lo = self.read8(stack_addr(0x16));

        let al = ax as u8;
        let ah = (ax >> 8) as u8;
        let cmd = ah & 0x0F;

        let ret: u8 = if cmd == 0x03 {
            // SASI 3: Initialize — update MEMW_DISK_EQUIP (0x055C..0x055D) for both SASI #0 and #1,
            // and unmask IRQ 9 on the Slave PIC (matching real SASI extension ROM initialization).
            let mut equip = self.read16(0x0055C);
            equip = (equip & 0xF0FF) | self.cbus.sasi_mut().bios_disk_equip_bits();
            self.write16(0x0055C, equip);
            if self.cbus.sasi_mut().has_any_drive() {
                let slave_imr = self.pic_pc98.read(0x0A);
                self.pic_pc98.write(0x0A, slave_imr & !0x02);
            }
            0x00
        } else {
            let unit = (al & 0x0F) as usize;
            match self.cbus.sasi_mut().drive_geometry(unit) {
                None => 0x60, // Not Ready
                Some(geom) => {
                    let sec_size = geom.sector_size as usize;
                    let calc_pos = || -> std::result::Result<u32, u8> {
                        let dl = dx as u8;
                        let dh = (dx >> 8) as u8;
                        if (al & 0x80) != 0 {
                            if dl >= geom.sectors || dh >= geom.surfaces || cx >= geom.cylinders {
                                return Err(0xD0);
                            }
                            let pos = (((cx as u32) * (geom.surfaces as u32)) + (dh as u32))
                                * (geom.sectors as u32)
                                + (dl as u32);
                            Ok(pos)
                        } else {
                            // Full 24-bit LBA (DL:CX) for >40MB drives; legacy SASI fits within 21 bits.
                            let pos = ((dl as u32) << 16) | (cx as u32);
                            if pos >= geom.total_sectors {
                                return Err(0xD0);
                            }
                            Ok(pos)
                        }
                    };

                    match cmd {
                        0x01 | 0x07 | 0x0E | 0x0F => 0x00, // Verify / Recalibrate / Mode Set / Retract
                        0x04 => {
                            // Sense: AH=84h (New Sense) populates BX=sector_size, CX=cylinders, DH=surfaces, DL=sectors.
                            if (ah & 0x80) != 0 {
                                self.write16(stack_addr(0x02), geom.sector_size);
                                self.write16(stack_addr(0x04), geom.cylinders);
                                self.write16(
                                    stack_addr(0x06),
                                    ((geom.surfaces as u16) << 8) | (geom.sectors as u16),
                                );
                            }
                            geom.sasi_media_type.map(|m| m & 0x07).unwrap_or(0x0F)
                        }
                        0x05 => {
                            // Write Data (256B or 512B sectors)
                            match calc_pos() {
                                Err(e) => e,
                                Ok(mut pos) => {
                                    let mut remain =
                                        if bx == 0 { 0x1_0000usize } else { bx as usize };
                                    let mut addr = ((es as u32) << 4) + (caller_bp as u32);
                                    let mut status = 0x00u8;
                                    let mut work = [0u8; MAX_HDD_SECTOR_SIZE];
                                    while remain > 0 {
                                        let r = remain.min(sec_size);
                                        if r < sec_size {
                                            let _ = self.cbus.sasi_mut().read_sector_direct(
                                                unit,
                                                pos,
                                                &mut work[..sec_size],
                                            );
                                        }
                                        for slot in work.iter_mut().take(r) {
                                            *slot = self.read8(addr);
                                            addr = addr.wrapping_add(1);
                                        }
                                        match self.cbus.sasi_mut().write_sector_direct(
                                            unit,
                                            pos,
                                            &work[..sec_size],
                                        ) {
                                            Ok(()) => {
                                                remain -= r;
                                                pos = pos.wrapping_add(1);
                                            }
                                            Err(HddError::WriteProtected) => {
                                                status = 0x70;
                                                break;
                                            }
                                            Err(HddError::OutOfRange) => {
                                                status = 0x40;
                                                break;
                                            }
                                            Err(HddError::NotReady) => {
                                                status = 0x60;
                                                break;
                                            }
                                            Err(HddError::IoError) => {
                                                status = 0xD0;
                                                break;
                                            }
                                        }
                                    }
                                    status
                                }
                            }
                        }
                        0x06 => {
                            // Read Data (256B or 512B sectors)
                            match calc_pos() {
                                Err(e) => e,
                                Ok(mut pos) => {
                                    let mut remain =
                                        if bx == 0 { 0x1_0000usize } else { bx as usize };
                                    let mut addr = ((es as u32) << 4) + (caller_bp as u32);
                                    let mut status = 0x00u8;
                                    let mut work = [0u8; MAX_HDD_SECTOR_SIZE];
                                    while remain > 0 {
                                        let r = remain.min(sec_size);
                                        match self.cbus.sasi_mut().read_sector_direct(
                                            unit,
                                            pos,
                                            &mut work[..sec_size],
                                        ) {
                                            Ok(()) => {
                                                for &b in work.iter().take(r) {
                                                    self.write8(addr, b);
                                                    addr = addr.wrapping_add(1);
                                                }
                                                remain -= r;
                                                pos = pos.wrapping_add(1);
                                            }
                                            Err(HddError::OutOfRange) => {
                                                status = 0x40;
                                                break;
                                            }
                                            Err(HddError::NotReady) => {
                                                status = 0x60;
                                                break;
                                            }
                                            Err(_) => {
                                                status = 0xD0;
                                                break;
                                            }
                                        }
                                    }
                                    status
                                }
                            }
                        }
                        0x0D => {
                            // Format Track
                            if (ah & 0x80) != 0 {
                                0xD0
                            } else if (dx as u8) != 0 {
                                0x30
                            } else {
                                match calc_pos() {
                                    Err(e) => e,
                                    Ok(pos) => {
                                        match self.cbus.sasi_mut().format_track_direct(unit, pos) {
                                            Ok(()) => 0x00,
                                            Err(HddError::WriteProtected) => 0x70,
                                            Err(HddError::OutOfRange) => 0x40,
                                            Err(HddError::NotReady) => 0x60,
                                            Err(HddError::IoError) => 0xD0,
                                        }
                                    }
                                }
                            }
                        }
                        _ => 0x40,
                    }
                }
            }
        };

        let new_ax = (ax & 0x00FF) | ((ret as u16) << 8);
        self.write16(stack_addr(0x00), new_ax);
        if ret >= 0x20 {
            flags_lo |= 0x01; // CF = 1
        } else {
            flags_lo &= !0x01; // CF = 0
        }
        self.write8(stack_addr(0x16), flags_lo);
    }

    pub fn on_cpu_freq_changed(&mut self, old_freq_hz: u64, new_freq_hz: u64) {
        let cycles = self.timing.cycles();
        // Flush elapsed virtual time / counters at old frequency before switching!
        self.upd4990.advance_time(cycles, old_freq_hz);
        let trailing = self.pit8253.sync_pit2_to(cycles);
        self.pcspeaker.add_transitions(&trailing);
        self.accumulate_pit_elapsed_samples_at_freq(cycles, old_freq_hz);

        self.pit8253.set_cpu_freq(new_freq_hz);
        self.pc98_video
            .on_cpu_freq_changed(cycles, old_freq_hz, new_freq_hz);
        if self.cbus.sound86_enabled() {
            self.cbus.sound86_mut().on_cpu_freq_changed(new_freq_hz);
        }
        self.reschedule_pit_ch0();
        self.reschedule_pc98_vsync();
    }

    pub fn dipsw(&self) -> [u8; 3] {
        self.pc98_sys.dipsw.sw
    }

    pub fn set_dipsw(&mut self, dipsw: [u8; 3]) {
        self.initial_dipsw = dipsw;
        self.pc98_sys.dipsw.sw = dipsw;
    }

    pub fn memsw(&self) -> [u8; 8] {
        self.mem_map.read_memsw()
    }

    pub fn set_memsw(&mut self, memsw: [u8; 8]) {
        self.mem_map.set_initial_memsw(memsw);
        self.mem_map.write_memsw(memsw);
    }

    pub fn set_audio_volumes(&mut self, volume: AudioVolumeConfig) {
        let vol = volume.clamped();
        self.audio_volumes = vol;
        self.cbus.sound86_mut().set_gains(vol.opna, vol.pcm86);
        self.cbus.mpu98ii_mut().set_gain(vol.midi);
    }

    pub fn init(&mut self, config: &MachineConfig) {
        self.ports.clear();
        self.timing.clear_timers();
        self.initial_dipsw = config.pc98.dipsw;
        self.cbus
            .set_sound86_flags(config.pc98.enable_sound86, config.pc98.sound86_adpcm);

        let bios_data = config
            .pc98
            .bios_data
            .as_deref()
            .expect("PC-98 bios.rom data must be loaded");
        let itf_data = config
            .pc98
            .itf_data
            .as_deref()
            .expect("PC-98 itf.rom data must be loaded");

        self.mem_map.set_initial_memsw(config.pc98.memsw);
        self.mem_map.init(bios_data, itf_data);

        self.pc98_video.reset(&config.pc98.dipsw);
        if let Some(font_data) = config.pc98.font_data.as_deref() {
            self.pc98_video.load_font(font_data);
        }

        self.io_wait_enabled = config.pc98.io_wait_enabled;
        self.pending_bus_cycles = 0;
        self.pic_pc98.init();
        self.pit8253.set_base_freq_8mhz(config.pc98.pit_clock_8mhz);
        self.pit8253.init(&mut self.timing);
        self.i8237.init();
        self.sysport_pc98.reset();
        self.printer_pc98.reset();
        self.printer_pc98.set_8mhz(config.pc98.pit_clock_8mhz);
        self.upd4990.set_clock_source(config.pc98.rtc_clock);
        self.upd4990.reset();
        self.pc98_sys.reset(config.pc98.dipsw);
        let is_i286 = config.pc98.cpu == CpuModel::I286;
        let ext_kb = if is_i286 {
            normalize_ext_mem_kb(config.pc98.ext_mem_kb)
        } else {
            0
        };
        self.printer_pc98.set_v30(!is_i286);
        self.pc98_sys.cpu_ctrl.set_i286(is_i286);
        self.pc98_sys
            .necio
            .set_initial_mem_hole_15m(config.pc98.mem_hole_15m);
        self.mem_map
            .set_initial_mem_hole_15m(config.pc98.mem_hole_15m);
        self.mem_map.set_ext_ram_size((ext_kb as usize) * 1024);
        self.mem_map.set_a20_enabled(false);
        self.i8237
            .set_1mb_boundary(self.pc98_sys.necio.dma_1mb_boundary());
        self.pc98_kbd.reset();
        self.pc98_mouse.reset();
        self.reset_pcspeaker_state();
        self.cbus.irq_router_mut().reset();
        self.cbus.sasi_mut().reset();
        self.cbus.ide_mut().reset();

        if let Some(ref img) = config.pc98.fd0_data {
            self.pc98_fdc
                .insert_disk_with_protect(
                    0,
                    img.data.clone(),
                    img.path.clone(),
                    img.write_protected || config.pc98.fd0_write_protect,
                )
                .expect("Failed to mount PC-98 fd0 image");
        }
        if let Some(ref img) = config.pc98.fd1_data {
            self.pc98_fdc
                .insert_disk_with_protect(
                    1,
                    img.data.clone(),
                    img.path.clone(),
                    img.write_protected || config.pc98.fd1_write_protect,
                )
                .expect("Failed to mount PC-98 fd1 image");
        }
        let _ = self.cbus.sasi_mut().unmount(0);
        let _ = self.cbus.sasi_mut().unmount(1);
        if let Some(ref hd0) = config.pc98.hd0_path {
            self.cbus
                .sasi_mut()
                .mount_file(0, hd0)
                .expect("Failed to mount PC-98 hd0 (SASI #0) image");
        }
        if let Some(ref hd1) = config.pc98.hd1_path {
            self.cbus
                .sasi_mut()
                .mount_file(1, hd1)
                .expect("Failed to mount PC-98 hd1 (SASI #1) image");
        }
        if self.cbus.sasi().has_extended_or_ide_drive() {
            if config.pc98.sasi_rom_data.is_some() {
                log::warn!(
                    "Mounted HDD exceeds legacy SASI (<=40MB, 256B/sec); \
                     using built-in extended INT 1Bh BIOS stub instead of external sasi.rom"
                );
            }
            self.mem_map.set_pc98_default_sasi_rom();
        } else if let Some(sasi_rom) = config.pc98.sasi_rom_data.as_deref() {
            self.mem_map.set_pc98_sasi_rom(sasi_rom);
        } else if self.cbus.sasi().has_any_drive() {
            self.mem_map.set_pc98_default_sasi_rom();
        }

        self.register_pc98_base_timers();

        self.ports.register_ports(
            DualPic8259::PC98_PORTS,
            Some(PortsCalleeId::Pc98PicRead),
            Some(PortsCalleeId::Pc98PicWrite),
        );
        self.ports.register_ports(
            Pit8253::PC98_PORTS,
            Some(PortsCalleeId::Pc98PitRead),
            Some(PortsCalleeId::Pc98PitWrite),
        );
        self.ports.register_ports(
            I8237A::PC98_DMAC_PORTS,
            Some(PortsCalleeId::Pc98DmacReadPort),
            Some(PortsCalleeId::Pc98DmacWritePort),
        );
        self.ports.register_ports(
            I8237A::PC98_PAGE_PORTS,
            Some(PortsCalleeId::Pc98DmacReadPage),
            Some(PortsCalleeId::Pc98DmacWritePage),
        );
        self.ports.register_port(
            I8237A::PC98_BOUND_PORT,
            None,
            Some(PortsCalleeId::Pc98DmacWriteBound),
        );
        self.ports.register_ports(
            Pc98SysPort8255::PC98_PORTS,
            Some(PortsCalleeId::Pc98SysPortRead),
            Some(PortsCalleeId::Pc98SysPortWrite),
        );
        self.ports.register_ports(
            Pc98Printer8255::PC98_PORTS,
            Some(PortsCalleeId::Pc98PrinterRead),
            Some(PortsCalleeId::Pc98PrinterWrite),
        );
        self.ports
            .register_port(Upd4990::PC98_PORT, None, Some(PortsCalleeId::Pc98RtcWrite));
        self.ports
            .register_ports(Pc98Nmi::PC98_PORTS, None, Some(PortsCalleeId::Pc98NmiWrite));
        self.ports.register_ports(
            Pc98CpuCtrl::PC98_PORTS,
            Some(PortsCalleeId::Pc98CpuCtrlRead),
            Some(PortsCalleeId::Pc98CpuCtrlWrite),
        );
        self.ports.register_ports(
            Pc98NecIo::PC98_PORTS,
            Some(PortsCalleeId::Pc98NecIoRead),
            Some(PortsCalleeId::Pc98NecIoWrite),
        );
        self.ports.register_ports(
            Pc98Artic::PC98_PORTS,
            Some(PortsCalleeId::Pc98ArticRead),
            Some(PortsCalleeId::Pc98ArticWrite),
        );

        // --- PC-98 Video (GDC + GRCG + EGC + CRTC + CG-ROM + Palette) ---
        self.ports.register_ports(
            Pc98Gdc::PC98_PORTS,
            Some(PortsCalleeId::Pc98GdcRead),
            Some(PortsCalleeId::Pc98GdcWrite),
        );
        self.ports.register_ports(
            Pc98Grcg::PC98_PORTS,
            Some(PortsCalleeId::Pc98GrcgRead),
            Some(PortsCalleeId::Pc98GrcgWrite),
        );
        self.ports
            .register_ports(Pc98Egc::PC98_PORTS, None, Some(PortsCalleeId::Pc98EgcWrite));
        self.ports.register_ports(
            Pc98Crtc::PC98_PORTS,
            None,
            Some(PortsCalleeId::Pc98CrtcWrite),
        );
        self.ports.register_ports(
            Pc98CgRom::PC98_PORTS,
            Some(PortsCalleeId::Pc98CgRomRead),
            Some(PortsCalleeId::Pc98CgRomWrite),
        );

        // --- PC-98 Keyboard (8251A at 0x41/0x43, IRQ1) ---
        self.ports.register_ports(
            Pc98Keyboard::PC98_PORTS,
            Some(PortsCalleeId::Pc98KbdRead),
            Some(PortsCalleeId::Pc98KbdWrite),
        );

        // --- PC-9801 Bus Mouse (8255 at 0x7FD9-0x7FDF, IRQ rate 0xBFDB) ---
        self.ports.register_ports(
            Pc98Mouse::PC98_PORTS,
            Some(PortsCalleeId::Pc98MouseRead),
            Some(PortsCalleeId::Pc98MouseWrite),
        );
        self.ports.register_port(
            Pc98Mouse::PC98_CTRL_PORT,
            None,
            Some(PortsCalleeId::Pc98MouseWrite),
        );
        self.ports.register_port(
            Pc98Mouse::PC98_IRQRATE_PORT,
            None,
            Some(PortsCalleeId::Pc98MouseWrite),
        );

        // --- RS-232C Minimal Stub ---
        self.ports.register_ports(
            Pc98P3Stubs::RS232C_STUB_PORTS,
            Some(PortsCalleeId::Pc98Rs232cStubRead),
            Some(PortsCalleeId::Pc98Rs232cStubWrite),
        );

        // --- PC-98 FDC (uPD765A) ---
        self.ports.register_ports(
            Pc98Fdc::PC98_PORTS,
            Some(PortsCalleeId::Pc98FdcRead),
            Some(PortsCalleeId::Pc98FdcWrite),
        );
        // --- PC-9801-86 Sound Board ROM & state setup ---
        if self.cbus.sound86_enabled() {
            if let Some(sound_rom) = config.pc98.sound_data.as_deref() {
                self.mem_map.set_pc98_sound_rom(sound_rom);
            } else {
                self.mem_map.set_pc98_default_sound_rom();
            }
            let freq = self.timing.freq();
            self.cbus.sound86_mut().reset(
                config.pc98.sound86_adpcm,
                config.pc98.sound86_irq,
                &config.pc98.rhythm_wavs,
                freq,
            );
            self.register_pc98_sound86_timers();
        } else {
            self.pc98_opna_timer_a_id = None;
            self.pc98_opna_timer_b_id = None;
            self.pc98_pcm86_timer_id = None;
        }

        // --- Roland MPU-PC98II MIDI Board & SoundFont 2 setup ---
        self.cbus.set_mpu98ii_enabled(config.pc98.enable_mpu98ii);
        if self.cbus.mpu98ii_enabled() {
            let mpu = self.cbus.mpu98ii_mut();
            mpu.configure(config.pc98.mpu98ii_port, config.pc98.mpu98ii_irq);
            mpu.reset_keep_soundfont();
            if let Some(ref sf2_path) = config.pc98.midi_sf2_path {
                if let Err(err) = mpu.load_soundfont_path(sf2_path) {
                    log::error!(
                        "MPU-PC98II: Failed to load SoundFont '{}': {err}",
                        sf2_path.display()
                    );
                }
            } else {
                mpu.clear_soundfont();
            }
            self.register_pc98_mpu98ii_timer();
        } else {
            self.cbus.mpu98ii_mut().clear_soundfont();
            self.pc98_mpu98ii_timer_id = None;
        }

        // --- Register all active C-Bus ports (SASI, IDE, Sound86, Custom slots) ---
        self.cbus.register_custom_ext_roms(&mut self.mem_map);
        self.cbus.register_ports(&mut self.ports);
        self.set_audio_volumes(config.pc98.volume);
    }

    /// System reset (ITF reboot) preserving mounted ROMs, font, rhythm WAVs, and FDD media.
    /// Flushes dirty floppy writes before resetting hardware state.
    pub fn reset(&mut self, hard: bool) -> Result<()> {
        self.pc98_fdc.flush_to_disk()?;
        self.cbus.sasi_mut().flush_to_disk()?;

        let dipsw = if hard {
            self.initial_dipsw
        } else {
            self.pc98_sys.dipsw.sw
        };

        self.pending_bus_cycles = 0;
        self.timing.clear_timers();
        self.mem_map.reset(hard);
        self.pc98_video.reset(&dipsw);
        self.pc98_video.sync_frame_origin(0);
        self.pic_pc98.init();
        self.pit8253.init(&mut self.timing);
        self.i8237.init();
        self.sysport_pc98.reset();
        self.printer_pc98.reset();
        self.upd4990.reset();
        self.upd4990.reset_cpu_cycles(0);
        self.pc98_sys.reset(dipsw);
        self.pc98_kbd.reset();
        self.pc98_mouse.reset();
        self.pc98_fdc.reset();
        self.cbus.reset(self.timing.freq());
        self.reset_pcspeaker_state();
        self.register_pc98_base_timers();

        if self.cbus.sound86_enabled() {
            self.register_pc98_sound86_timers();
        } else {
            self.pc98_opna_timer_a_id = None;
            self.pc98_opna_timer_b_id = None;
            self.pc98_pcm86_timer_id = None;
        }
        if self.cbus.mpu98ii_enabled() {
            self.register_pc98_mpu98ii_timer();
        } else {
            self.pc98_mpu98ii_timer_id = None;
        }
        self.last_pit_cpu_cycles = 0;
        Ok(())
    }

    pub fn render_screen(&mut self) {
        self.pc98_video.render(self.mem_map.pc98_tvram());
    }

    pub fn texture_data(&self) -> (&[u32], usize, u32, u32) {
        self.pc98_video.texture_data()
    }

    pub fn timing_mut(&mut self) -> &mut Timing {
        &mut self.timing
    }

    pub fn next_fire_cycle(&self) -> u64 {
        self.timing.next_fire_cycle()
    }

    pub fn pcspeaker_tick(&mut self) {
        let cpu_cycles = self.timing.cycles();
        let cpu_freq = self.timing.freq();
        let trailing = self.pit8253.sync_pit2_to(cpu_cycles);
        self.pcspeaker.add_transitions(&trailing);
        self.accumulate_pit_elapsed_samples(cpu_cycles);
        self.pcspeaker.tick(cpu_cycles, cpu_freq);
    }

    pub fn pit8253_tick(&mut self) -> Pit8253Response {
        let cpu_cycles = self.timing.cycles();
        let res = self.pit8253.tick(cpu_cycles);
        self.pcspeaker.add_transitions(&res.transitions);
        self.accumulate_pit_elapsed_samples(cpu_cycles);
        self.reschedule_pit_ch0();
        res
    }

    pub fn pic8259_nextintr(&mut self) -> Option<u8> {
        self.pic_pc98.nextintr()
    }

    pub fn pic8259_nextintr_with_irq(&mut self) -> Option<(u8, u8)> {
        self.pic_pc98.nextintr_with_irq()
    }

    #[inline]
    pub fn has_ready_event(&self) -> bool {
        self.timing.has_ready_event()
    }

    pub fn pic8259_doirq(&mut self, irq: u8) {
        self.raise_irq(irq);
    }

    pub fn drain_audio_samples(&mut self) -> Vec<f32> {
        self.pcspeaker.flush_samples();
        let mut beep_samples = self.pcspeaker.drain_samples();
        let beep_gain = self.audio_volumes.beep;
        if (beep_gain - 1.0).abs() > f32::EPSILON {
            for s in &mut beep_samples {
                *s *= beep_gain;
            }
        }
        let cpu_cycles = self.timing.cycles();
        let cpu_freq = self.timing.freq();
        let mut out = if self.cbus.sound86_enabled() {
            self.cbus
                .sound86_mut()
                .drain_mixed_samples(cpu_cycles, cpu_freq, beep_samples)
        } else {
            beep_samples
        };
        if self.cbus.mpu98ii_enabled() {
            self.cbus
                .mpu98ii_mut()
                .mix_into_samples(cpu_cycles, cpu_freq, &mut out);
        }
        let master = self.audio_volumes.master;
        if (master - 1.0).abs() > f32::EPSILON {
            for s in &mut out {
                *s = (*s * master).clamp(-1.0, 1.0);
            }
        }
        out
    }

    pub fn reset_cycles(&mut self, cpu_cycles: u64) {
        self.timing
            .set_frame_rate_hz(self.pc98_video.frame_rate_hz());
        self.timing.reset_cycles(cpu_cycles);
        self.pit8253.reset_cpu_cycles(cpu_cycles);
        self.pcspeaker.reset_cpu_cycles(cpu_cycles);
        self.upd4990.reset_cpu_cycles(cpu_cycles);
        if self.cbus.sound86_enabled() {
            self.cbus.sound86_mut().on_reset_cycles(cpu_cycles);
        }
        if self.cbus.mpu98ii_enabled() {
            self.cbus.mpu98ii_mut().on_reset_cycles(cpu_cycles);
        }
        self.last_pit_cpu_cycles = cpu_cycles;
    }

    pub fn update_timing(&mut self, cpu_cycles: u64) {
        self.timing.update(cpu_cycles);
    }

    pub fn remaining_cycles(&self) -> u64 {
        self.timing.remaining_cycles()
    }

    pub fn can_continue_exec(&self) -> bool {
        if self.timing.remaining_cycles() == 0 {
            return false;
        }
        !self.timing.has_ready_event()
    }

    pub fn take_callees(&mut self) -> Vec<TimerCalleeId> {
        self.timing.take_callees()
    }

    #[inline]
    fn read8_raw(&mut self, addr32: u32) -> u8 {
        match self.mem_map.read(addr32) {
            Ok((value, is_vram)) => {
                if is_vram {
                    let addr = addr32 & 0x0F_FFFF;
                    if (0xA4000..0xA5000).contains(&addr) {
                        return self.pc98_video.read_cg_window(addr32);
                    }
                    return self.pc98_video.read_gram_u8(addr32);
                }
                value
            }
            Err(_) => 0xFF,
        }
    }

    #[inline]
    fn write8_raw(&mut self, addr32: u32, value: u8) {
        if let Ok(true) = self.mem_map.write(addr32, value) {
            let addr = addr32 & 0x0F_FFFF;
            if (0xA4000..0xA5000).contains(&addr) {
                self.pc98_video.write_cg_window(addr32, value);
            } else {
                self.pc98_video.write_gram_u8(addr32, value);
            }
        }
    }

    /// Instruction-stream code/prefetch read (`is_fetch = true` when memory observation is active).
    #[inline]
    pub fn read8_fetch(&mut self, addr32: u32) -> u8 {
        let val = self.read8_raw(addr32);
        if (self.observe_mask & OBS_MEM) != 0 {
            let phys_addr24 = self.mem_map.resolve_addr24(addr32);
            self.observed_events
                .push(BusEvent::Memory(MemoryAccessEvent {
                    phys_addr24,
                    width: 1,
                    value: val as u16,
                    is_write: false,
                    is_fetch: true,
                }));
        }
        val
    }

    pub fn read8(&mut self, addr32: u32) -> u8 {
        let val = self.read8_raw(addr32);
        if (self.observe_mask & OBS_MEM) != 0 {
            let phys_addr24 = self.mem_map.resolve_addr24(addr32);
            self.observed_events
                .push(BusEvent::Memory(MemoryAccessEvent {
                    phys_addr24,
                    width: 1,
                    value: val as u16,
                    is_write: false,
                    is_fetch: false,
                }));
        }
        val
    }

    pub fn read16(&mut self, addr32: u32) -> u16 {
        let val = if self.mem_map.is_gram_mapped(addr32)
            && self.mem_map.is_gram_mapped(addr32.wrapping_add(1))
        {
            self.pc98_video.read_gram_u16(addr32)
        } else {
            let v1 = self.read8_raw(addr32) as u16;
            let v2 = (self.read8_raw(addr32.wrapping_add(1)) as u16) << 8;
            v1 | v2
        };
        if (self.observe_mask & OBS_MEM) != 0 {
            let phys_addr24 = self.mem_map.resolve_addr24(addr32);
            self.observed_events
                .push(BusEvent::Memory(MemoryAccessEvent {
                    phys_addr24,
                    width: 2,
                    value: val,
                    is_write: false,
                    is_fetch: false,
                }));
        }
        val
    }

    pub fn write8(&mut self, addr32: u32, value: u8) {
        self.write8_raw(addr32, value);
        if (self.observe_mask & OBS_MEM) != 0 {
            let phys_addr24 = self.mem_map.resolve_addr24(addr32);
            self.observed_events
                .push(BusEvent::Memory(MemoryAccessEvent {
                    phys_addr24,
                    width: 1,
                    value: value as u16,
                    is_write: true,
                    is_fetch: false,
                }));
        }
    }

    pub fn write16(&mut self, addr32: u32, value: u16) {
        if self.mem_map.is_gram_mapped(addr32)
            && self.mem_map.is_gram_mapped(addr32.wrapping_add(1))
        {
            self.pc98_video.write_gram_u16(addr32, value);
        } else {
            self.write8_raw(addr32, value as u8);
            self.write8_raw(addr32.wrapping_add(1), (value >> 8) as u8);
        }
        if (self.observe_mask & OBS_MEM) != 0 {
            let phys_addr24 = self.mem_map.resolve_addr24(addr32);
            self.observed_events
                .push(BusEvent::Memory(MemoryAccessEvent {
                    phys_addr24,
                    width: 2,
                    value,
                    is_write: true,
                    is_fetch: false,
                }));
        }
    }

    pub fn read_segment_u8(&mut self, x: u16, y: u16) -> u8 {
        self.read8(Self::segment_base(x) + y as u32)
    }

    pub fn read_segment_u16(&mut self, x: u16, y: u16) -> u16 {
        self.read16(Self::segment_base(x) + y as u32)
    }

    pub fn write_segment_u8(&mut self, x: u16, y: u16, z: u8) {
        self.write8(Self::segment_base(x) + y as u32, z);
    }

    pub fn write_segment_u16(&mut self, x: u16, y: u16, z: u16) {
        self.write16(Self::segment_base(x) + y as u32, z);
    }

    #[inline]
    fn classify_io_target(callee: Option<PortsCalleeId>) -> IoTarget {
        match callee {
            Some(PortsCalleeId::Pc98CbusRead(slot)) | Some(PortsCalleeId::Pc98CbusWrite(slot)) => {
                IoTarget::Cbus(slot.0)
            }
            Some(_) => IoTarget::Onboard,
            None => IoTarget::Unmapped,
        }
    }

    #[inline]
    fn cbus_io_ctx(&self) -> CbusIoCtx {
        CbusIoCtx {
            cpu_cycles: self.timing.cycles(),
            cpu_freq: self.timing.freq(),
        }
    }

    pub fn read_port_u8(&mut self, portnum: u16) -> u8 {
        let callee = self.ports.callee_id_r8(portnum);
        self.pending_bus_cycles = self
            .pending_bus_cycles
            .saturating_add(self.io_wait_cycles(portnum, false, callee));
        let val = self.read_port_u8_inner(portnum);
        if (self.observe_mask & OBS_IO) != 0 {
            self.observed_events.push(BusEvent::Io(IoAccessEvent {
                port: portnum,
                width: 1,
                value: val as u16,
                is_write: false,
                target: Self::classify_io_target(callee),
            }));
        }
        val
    }

    fn read_port_u8_inner(&mut self, portnum: u16) -> u8 {
        if let Some(id) = self.ports.callee_id_r8(portnum) {
            match id {
                PortsCalleeId::Pc98PicRead => return self.pic_pc98.read(portnum),
                PortsCalleeId::Pc98PitRead => {
                    return self.pit8253.read(portnum, self.timing.cycles());
                }
                PortsCalleeId::Pc98DmacReadPort => return self.i8237.read_port(portnum),
                PortsCalleeId::Pc98DmacReadPage => return self.i8237.read_page(portnum),
                PortsCalleeId::Pc98SysPortRead => {
                    return self.sysport_pc98.read_port(
                        portnum,
                        &self.pc98_sys.dipsw.sw,
                        self.upd4990.cdat(),
                        self.pc98_sys.stubs.rs232c_stat(),
                    );
                }
                PortsCalleeId::Pc98PrinterRead => {
                    return self
                        .printer_pc98
                        .read_port(portnum, &self.pc98_sys.dipsw.sw);
                }
                PortsCalleeId::Pc98CpuCtrlRead => {
                    return self
                        .pc98_sys
                        .cpu_ctrl
                        .read(portnum, self.pc98_sys.nmi.enabled);
                }
                PortsCalleeId::Pc98DipSwRead => return self.pc98_sys.dipsw.read(portnum),
                PortsCalleeId::Pc98NecIoRead => return self.pc98_sys.necio.read(portnum),
                PortsCalleeId::Pc98ArticRead => {
                    return self.pc98_sys.artic.read(
                        portnum,
                        self.timing.cycles(),
                        self.timing.freq(),
                    );
                }
                PortsCalleeId::Pc98GdcRead => {
                    return self.pc98_video.read_gdc_port(
                        portnum,
                        self.timing.cycles(),
                        self.timing.freq(),
                    );
                }
                PortsCalleeId::Pc98GrcgRead => return self.pc98_video.read_grcg_port(portnum),
                PortsCalleeId::Pc98CgRomRead => return self.pc98_video.read_cgrom_port(portnum),
                PortsCalleeId::Pc98KbdRead => {
                    let (val, clear_irq1) = self.pc98_kbd.read_port(portnum);
                    if clear_irq1 {
                        self.pic_pc98.clear_irq(1);
                    }
                    return val;
                }
                PortsCalleeId::Pc98MouseRead => {
                    return self.pc98_mouse.read_port(
                        portnum,
                        self.timing.cycles(),
                        self.timing.freq(),
                        &self.pc98_sys.dipsw.sw,
                    );
                }
                PortsCalleeId::Pc98Rs232cStubRead => {
                    return self.pc98_sys.stubs.read_rs232c(portnum);
                }
                PortsCalleeId::Pc98FdcRead => {
                    return self.pc98_fdc.read_port(portnum, self.pc98_sys.dipsw.sw[0]);
                }
                PortsCalleeId::Pc98CbusRead(slot) => {
                    let ctx = self.cbus_io_ctx();
                    let (val, action) = self.cbus.read_io8(slot, portnum, ctx);
                    self.apply_cbus_action(slot, action);
                    return val;
                }
                _ => {}
            }
        }
        0xFF
    }

    pub fn read_port_u16(&mut self, portnum: u16) -> u16 {
        let callee = self.ports.callee_id_r8(portnum);
        if let Some(PortsCalleeId::Pc98CbusRead(slot)) = callee {
            let ctx = self.cbus_io_ctx();
            if let Some((val, action)) = self.cbus.read_io16(slot, portnum, ctx) {
                self.pending_bus_cycles = self
                    .pending_bus_cycles
                    .saturating_add(self.io_wait_cycles(portnum, false, callee));
                if (self.observe_mask & OBS_IO) != 0 {
                    self.observed_events.push(BusEvent::Io(IoAccessEvent {
                        port: portnum,
                        width: 2,
                        value: val,
                        is_write: false,
                        target: IoTarget::Cbus(slot.0),
                    }));
                }
                self.apply_cbus_action(slot, action);
                return val;
            }
        }
        let lo = self.read_port_u8(portnum) as u16;
        lo | ((self.read_port_u8(portnum.wrapping_add(1)) as u16) << 8)
    }

    pub fn write_port_u8(&mut self, portnum: u16, value: u8) {
        let callee = self.ports.callee_id_w8(portnum);
        self.pending_bus_cycles = self
            .pending_bus_cycles
            .saturating_add(self.io_wait_cycles(portnum, true, callee));
        if (self.observe_mask & OBS_IO) != 0 {
            self.observed_events.push(BusEvent::Io(IoAccessEvent {
                port: portnum,
                width: 1,
                value: value as u16,
                is_write: true,
                target: Self::classify_io_target(callee),
            }));
        }
        if let Some(id) = callee {
            match id {
                PortsCalleeId::Pc98PicWrite => {
                    self.pic_pc98.write(portnum, value);
                }
                PortsCalleeId::Pc98PitWrite => {
                    let cpu_cycles = self.timing.cycles();
                    let res = self.pit8253.write(portnum, value, cpu_cycles);
                    if res.clear_irq0 {
                        self.pic_pc98.clear_irq(0);
                    }
                    self.pcspeaker.add_transitions(&res.transitions);
                    self.accumulate_pit_elapsed_samples(cpu_cycles);
                    self.reschedule_pit_ch0();
                }
                PortsCalleeId::Pc98DmacWritePort => {
                    self.i8237.write_port(portnum, value);
                    self.pump_pc98_fdc_dma();
                    self.pump_pc98_sasi_dma();
                }
                PortsCalleeId::Pc98DmacWritePage => {
                    self.i8237.write_page(portnum, value);
                }
                PortsCalleeId::Pc98DmacWriteBound => {
                    self.i8237.write_bound(value);
                }
                PortsCalleeId::Pc98SysPortWrite => {
                    let was_muted = self.sysport_pc98.beep_muted();
                    self.sysport_pc98.write_port(portnum, value);
                    let is_muted = self.sysport_pc98.beep_muted();
                    if was_muted != is_muted {
                        self.sync_pc98_beep_gate(!is_muted);
                    }
                }
                PortsCalleeId::Pc98PrinterWrite => {
                    self.printer_pc98.write_port(portnum, value);
                }
                PortsCalleeId::Pc98RtcWrite => {
                    self.upd4990
                        .write_port(value, self.timing.cycles(), self.timing.freq());
                }
                PortsCalleeId::Pc98NmiWrite => {
                    self.pc98_sys.nmi.write(portnum, value);
                }
                PortsCalleeId::Pc98CpuCtrlWrite => {
                    self.pc98_sys.cpu_ctrl.write(portnum, value);
                    self.mem_map
                        .set_a20_enabled(self.pc98_sys.cpu_ctrl.a20_enabled);
                }
                PortsCalleeId::Pc98DipSwWrite => {
                    self.pc98_sys.dipsw.write(portnum, value);
                    self.pcspeaker
                        .set_volume(Self::pc98_beep_volume(self.pc98_sys.dipsw.beep_vol));
                }
                PortsCalleeId::Pc98NecIoWrite => {
                    let action = self.pc98_sys.necio.write(portnum, value);
                    if let Some(itf_bank) = action.itf_bank {
                        self.mem_map.set_itf_bank(itf_bank);
                    }
                    if let Some(dma_1mb) = action.dma_1mb_boundary {
                        self.i8237.set_1mb_boundary(dma_1mb);
                    }
                    if let Some(hole) = action.mem_hole_15m {
                        self.mem_map.set_mem_hole_15m(hole);
                    }
                    if let Some(bank) = action.bank_80000 {
                        self.mem_map.set_bank_80000(bank);
                    }
                    if let Some(bank) = action.bank_a0000 {
                        self.mem_map.set_bank_a0000(bank);
                    }
                }
                PortsCalleeId::Pc98ArticWrite => {
                    self.pc98_sys.artic.write(portnum, value);
                }
                PortsCalleeId::Pc98GdcWrite => {
                    let eff = self.pc98_video.write_gdc_port(
                        portnum,
                        value,
                        self.timing.cycles(),
                        self.timing.freq(),
                    );
                    if let Some(analog_16color) = eff.analog_16color {
                        self.mem_map.set_analog_16color(analog_16color);
                    }
                    if let Some(msw_accessable) = eff.msw_accessable {
                        self.mem_map.set_msw_accessable(msw_accessable);
                    }
                    if eff.timing_changed {
                        self.reschedule_pc98_vsync();
                    }
                }
                PortsCalleeId::Pc98GrcgWrite => {
                    self.pc98_video.write_grcg_port(portnum, value);
                }
                PortsCalleeId::Pc98EgcWrite => {
                    self.pc98_video.write_egc_port_u8(portnum, value);
                }
                PortsCalleeId::Pc98CrtcWrite => {
                    self.pc98_video.write_crtc_port(portnum, value);
                }
                PortsCalleeId::Pc98CgRomWrite => {
                    self.pc98_video.write_cgrom_port(portnum, value);
                }
                PortsCalleeId::Pc98KbdWrite => {
                    let action = self.pc98_kbd.write_port(portnum, value);
                    self.apply_pc98_kbd_action(action);
                }
                PortsCalleeId::Pc98MouseWrite => {
                    let action = self.pc98_mouse.write_port(
                        portnum,
                        value,
                        self.timing.cycles(),
                        self.timing.freq(),
                    );
                    if action.raise_irq13 {
                        self.raise_irq(Pc98Mouse::IRQ_NUMBER);
                    }
                    if let Some(hz) = action.set_irq_hz {
                        if let Some(id) = self.pc98_mouse_timer_id {
                            self.timing.update_interval_freq(id, hz as f64);
                        }
                    }
                }
                PortsCalleeId::Pc98Rs232cStubWrite => {
                    self.pc98_sys.stubs.write_rs232c(portnum, value);
                }
                PortsCalleeId::Pc98FdcWrite => {
                    self.pc98_fdc.write_port(portnum, value);
                    self.pump_pc98_fdc_dma();
                }
                PortsCalleeId::Pc98CbusWrite(slot) => {
                    let ctx = self.cbus_io_ctx();
                    let action = self.cbus.write_io8(slot, portnum, value, ctx);
                    self.apply_cbus_action(slot, action);
                }
                _ => {}
            }
        }
    }

    pub fn write_port_u16(&mut self, portnum: u16, value: u16) {
        let callee = self.ports.callee_id_w8(portnum);
        if let Some(PortsCalleeId::Pc98CbusWrite(slot)) = callee {
            let ctx = self.cbus_io_ctx();
            if let Some(action) = self.cbus.write_io16(slot, portnum, value, ctx) {
                self.pending_bus_cycles = self
                    .pending_bus_cycles
                    .saturating_add(self.io_wait_cycles(portnum, true, callee));
                if (self.observe_mask & OBS_IO) != 0 {
                    self.observed_events.push(BusEvent::Io(IoAccessEvent {
                        port: portnum,
                        width: 2,
                        value,
                        is_write: true,
                        target: IoTarget::Cbus(slot.0),
                    }));
                }
                self.apply_cbus_action(slot, action);
                return;
            }
        }
        if (portnum & 0xFFF1) == 0x04A0 {
            self.pending_bus_cycles = self.pending_bus_cycles.saturating_add(self.io_wait_cycles(
                portnum,
                true,
                Some(PortsCalleeId::Pc98EgcWrite),
            ));
            if (self.observe_mask & OBS_IO) != 0 {
                self.observed_events.push(BusEvent::Io(IoAccessEvent {
                    port: portnum,
                    width: 2,
                    value,
                    is_write: true,
                    target: IoTarget::Onboard,
                }));
            }
            self.pc98_video.write_egc_port_u16(portnum, value);
            return;
        }
        self.write_port_u8(portnum, value as u8);
        self.write_port_u8(portnum.wrapping_add(1), (value >> 8) as u8);
    }

    pub fn pc98_kbd_tick(&mut self) {
        let res = self.pc98_kbd.tick();
        if res.raise_irq1 {
            self.raise_irq(1);
        }
        if !res.keep_timer {
            if let Some(id) = self.pc98_kbd_timer_id {
                self.timing.disable_timer(id);
            }
        }
    }

    pub fn pc98_mouse_move_event(&mut self, x_rel: i32, y_rel: i32) {
        let cycles = self.timing.cycles();
        self.pc98_mouse.sync_event(x_rel, y_rel, cycles);
    }

    pub fn pc98_mouse_button_event(&mut self, left: bool, pressed: bool) {
        self.pc98_mouse.button_event(left, pressed);
    }

    pub fn pc98_mouse_tick(&mut self) {
        if self.pc98_mouse.tick() {
            self.raise_irq(Pc98Mouse::IRQ_NUMBER);
        }
    }

    pub fn pc98_opna_timer_a_tick(&mut self) {
        let cycles = self.timing.cycles();
        let freq = self.timing.freq();
        let action = self.cbus.sound86_mut().on_timer_a(cycles, freq);
        self.apply_pc98_sound86_action(action);
    }

    pub fn pc98_opna_timer_b_tick(&mut self) {
        let cycles = self.timing.cycles();
        let freq = self.timing.freq();
        let action = self.cbus.sound86_mut().on_timer_b(cycles, freq);
        self.apply_pc98_sound86_action(action);
    }

    pub fn pc98_pcm86_irq_tick(&mut self) {
        let cycles = self.timing.cycles();
        let freq = self.timing.freq();
        let action = self.cbus.sound86_mut().on_pcm86_irq_timer(cycles, freq);
        self.apply_pc98_sound86_action(action);
    }

    pub fn pc98_key_event(&mut self, scan_code: u8, pressed: bool) {
        let action = self.pc98_kbd.key_event(scan_code, pressed);
        self.apply_pc98_kbd_action(action);
    }

    pub fn take_pc98_fdd_activity(&mut self) -> [DiskActivityKind; 2] {
        self.pc98_fdc.take_activity()
    }

    pub fn pc98_mpu98ii_tick(&mut self) {
        let cycles = self.timing.cycles();
        let freq = self.timing.freq();
        let action = self.cbus.mpu98ii_mut().on_timer_tick(cycles, freq);
        self.apply_pc98_mpu98ii_action(action);
    }

    pub fn set_midi_soundfont(
        &mut self,
        loaded: Option<LoadedSoundFont>,
    ) -> std::result::Result<(), String> {
        self.cbus.mpu98ii_mut().set_loaded_soundfont(loaded)
    }

    pub fn midi_sf2_error(&self) -> Option<String> {
        self.cbus.mpu98ii().last_sf2_error().map(str::to_string)
    }

    pub fn mpu98ii_status(&self) -> Mpu98iiStatus {
        self.cbus.mpu98ii().status(self.cbus.mpu98ii_enabled())
    }

    /// Enables or disables PC-9801 hardware I/O wait states and DMA bus-hold cycle accounting.
    pub fn set_io_wait_enabled(&mut self, enabled: bool) {
        self.io_wait_enabled = enabled;
    }

    #[inline]
    pub fn io_wait_enabled(&self) -> bool {
        self.io_wait_enabled
    }

    /// Consumes bus wait cycles (I/O waits + DMA bus-hold) accumulated during the last instruction.
    #[inline]
    pub fn take_pending_bus_cycles(&mut self) -> u64 {
        std::mem::take(&mut self.pending_bus_cycles)
    }

    /// Switches PIT base clock (`1.9968MHz` vs `2.4576MHz`) and port `0x42` bit5 together.
    pub fn set_system_clock_8mhz(&mut self, is_8mhz: bool) {
        self.pit8253.set_base_freq_8mhz(is_8mhz);
        self.printer_pc98.set_8mhz(is_8mhz);
        self.reschedule_pit_ch0();
    }

    pub fn set_rtc_clock_source(&mut self, source: RtcClockSource) {
        self.upd4990.set_clock_source(source);
        self.upd4990.reset_cpu_cycles(self.timing.cycles());
    }

    #[inline]
    pub fn target_frame_rate_hz(&self) -> f64 {
        self.timing.frame_rate_hz()
    }

    #[inline]
    pub(crate) fn observe_mask(&self) -> u8 {
        self.observe_mask
    }

    #[inline]
    pub(crate) fn set_observe_mask(&mut self, mask: u8) {
        self.observe_mask = mask;
        if mask == 0 {
            self.observed_events.clear();
        }
    }

    #[inline]
    pub(crate) fn has_observed_events(&self) -> bool {
        !self.observed_events.is_empty()
    }

    #[inline]
    pub(crate) fn take_observed_events(&mut self) -> Vec<BusEvent> {
        std::mem::take(&mut self.observed_events)
    }

    #[inline]
    pub(crate) fn restore_observed_events_buf(&mut self, mut buf: Vec<BusEvent>) {
        buf.clear();
        if self.observed_events.capacity() < buf.capacity() {
            self.observed_events = buf;
        }
    }

    /// Asserts `irq` on the PIC and emits `BusEvent::IrqRaised` when `OBS_INT` is active.
    #[inline]
    pub fn raise_irq(&mut self, irq: u8) {
        self.pic_pc98.doirq(irq);
        if (self.observe_mask & OBS_INT) != 0 {
            self.observed_events
                .push(BusEvent::IrqRaised(IrqEvent { irq }));
        }
    }

    /// Records a software `INT` event (`INT imm8`, `INT 3`, `INTO`) when `OBS_INT` is active.
    #[inline]
    pub(crate) fn record_software_int(&mut self, int_num: u8, ax: u16, cs: u16, ip: u16) {
        if (self.observe_mask & OBS_INT) != 0 {
            self.observed_events
                .push(BusEvent::SoftwareInt(SoftwareIntEvent {
                    int_num,
                    ax,
                    cs,
                    ip,
                }));
        }
    }

    /// Hardware `OUT 5Fh, AL` wait (~0.6us, independent of CPU clock speed).
    #[inline]
    fn wait_cycles_for_ns(&self, ns: u64, min_cycles: u64) -> u64 {
        let freq = self.timing.freq();
        if freq == 0 {
            return min_cycles;
        }
        let cycles = ((freq as u128) * (ns as u128)).div_ceil(1_000_000_000) as u64;
        cycles.max(min_cycles)
    }

    /// Computes I/O wait cycles for an 8-bit or native 16-bit port access.
    #[inline]
    fn io_wait_cycles(&self, portnum: u16, is_write: bool, callee: Option<PortsCalleeId>) -> u64 {
        if !self.io_wait_enabled {
            return 0;
        }
        // PC-9801 dedicated ~0.6us hardware wait port (`OUT 5Fh, AL`)
        if is_write && portnum == 0x005F {
            return self.wait_cycles_for_ns(600, 1);
        }
        match callee {
            // C-Bus expansion slot (~0.6us external bus cycle, minimum 4 cycles)
            Some(PortsCalleeId::Pc98CbusRead(_)) | Some(PortsCalleeId::Pc98CbusWrite(_)) => {
                self.wait_cycles_for_ns(600, 4)
            }
            // Fast CPU/A20/ITF/memory-bank control ports (minimal onboard wait)
            Some(PortsCalleeId::Pc98CpuCtrlRead)
            | Some(PortsCalleeId::Pc98CpuCtrlWrite)
            | Some(PortsCalleeId::Pc98NecIoRead)
            | Some(PortsCalleeId::Pc98NecIoWrite) => self.wait_cycles_for_ns(200, 1),
            // Standard onboard peripheral chips (PIC/PIT/DMAC/PPI/GDC/FDC/KBD/Mouse/RTC)
            Some(_) => self.wait_cycles_for_ns(400, 2),
            // Unmapped I/O port probe (bus timeout / default decode cycle)
            None => self.wait_cycles_for_ns(400, 2),
        }
    }

    /// Bus-hold CPU cycles per DMA byte transferred (~0.8us = 4-5 DMAC clocks, min 4 cycles).
    #[inline]
    fn dma_cycles_per_byte(&self) -> u64 {
        if !self.io_wait_enabled {
            return 0;
        }
        self.wait_cycles_for_ns(800, 4)
    }

    fn reschedule_pit_ch0(&mut self) {
        let Some(id) = self.pc98_pit_timer_id else {
            return;
        };
        let now = self.timing.cycles();
        if let Some(target) = self.pit8253.next_irq0_cycle(now) {
            self.timing.schedule_at(id, target);
        } else {
            self.timing.disable_timer(id);
        }
    }

    fn reschedule_pc98_vsync(&mut self) {
        let Some(id) = self.pc98_vsync_timer_id else {
            return;
        };
        let now = self.timing.cycles();
        let freq = self.timing.freq();
        let target = self.pc98_video.next_vsync_cycle(now, freq);
        self.timing
            .set_frame_rate_hz(self.pc98_video.frame_rate_hz());
        self.timing.schedule_at(id, target);
    }

    fn apply_pc98_mpu98ii_action(&mut self, action: Mpu98iiAction) {
        self.apply_pc98_sound86_timer(self.pc98_mpu98ii_timer_id, action.timer);
        if let Some(irq) = action.clear_irq {
            if self
                .cbus
                .irq_router_mut()
                .deassert(CbusSlotId::MPU98II, irq)
            {
                self.pic_pc98.clear_irq(irq);
            }
        }
        if let Some(irq) = action.raise_irq {
            if self.cbus.irq_router_mut().assert(CbusSlotId::MPU98II, irq) {
                self.raise_irq(irq);
            }
        }
    }

    fn read_dma_u8(&mut self, addr24: u32) -> u8 {
        match self.mem_map.read_phys(addr24) {
            Ok((value, is_vram)) => {
                if is_vram {
                    let addr = addr24 & 0x0F_FFFF;
                    if (0xA4000..0xA5000).contains(&addr) {
                        return self.pc98_video.read_cg_window(addr24);
                    }
                    return self.pc98_video.read_gram_u8(addr24);
                }
                value
            }
            Err(_) => 0xFF,
        }
    }

    fn write_dma_u8(&mut self, addr24: u32, value: u8) {
        if let Ok(true) = self.mem_map.write_phys(addr24, value) {
            let addr = addr24 & 0x0F_FFFF;
            if (0xA4000..0xA5000).contains(&addr) {
                self.pc98_video.write_cg_window(addr24, value);
            } else {
                self.pc98_video.write_gram_u8(addr24, value);
            }
        }
    }

    fn reset_pcspeaker_state(&mut self) {
        self.pcspeaker = PcSpeaker::new();
        self.pcspeaker
            .set_volume(Self::pc98_beep_volume(self.pc98_sys.dipsw.beep_vol));
        self.pcspeaker.select_gate(PC_SPEAKER_USE_TIMER2);
        self.pcspeaker.set_gate_state(PC_SPEAKER_GATE_TIMER2, 1);
        self.pcspeaker.reset_muted();
        self.pcspeaker.set_output_filter_enabled(true);
    }

    fn register_pc98_base_timers(&mut self) {
        let pit_id = self.timing.add_oneshot_timer(TimerCalleeId::I8253);
        self.pc98_pit_timer_id = Some(pit_id);
        self.reschedule_pit_ch0();

        let vsync_id = self.timing.add_oneshot_timer(TimerCalleeId::Pc98Vsync);
        self.pc98_vsync_timer_id = Some(vsync_id);
        self.pc98_video.sync_frame_origin(self.timing.cycles());
        self.reschedule_pc98_vsync();

        let fdc_timer_id = self.timing.add_oneshot_timer(TimerCalleeId::Pc98FdcInt);
        self.pc98_fdc_timer_id = Some(fdc_timer_id);

        let sasi_timer_id = self.timing.add_oneshot_timer(TimerCalleeId::Pc98SasiInt);
        self.pc98_sasi_timer_id = Some(sasi_timer_id);

        let kbd_timer_id =
            self.timing
                .add_periodic_freq_timer(TimerCalleeId::Pc98Kbd, PC98_KBD_XFER_HZ, false);
        self.pc98_kbd_timer_id = Some(kbd_timer_id);

        let mouse_timer_id =
            self.timing
                .add_periodic_freq_timer(TimerCalleeId::Pc98Mouse, 120.0, true);
        self.pc98_mouse_timer_id = Some(mouse_timer_id);
    }

    fn register_pc98_sound86_timers(&mut self) {
        self.pc98_opna_timer_a_id = Some(self.timing.add_periodic_cycle_timer(
            TimerCalleeId::Pc98OpnaTimerA,
            1000,
            false,
        ));
        self.pc98_opna_timer_b_id = Some(self.timing.add_periodic_cycle_timer(
            TimerCalleeId::Pc98OpnaTimerB,
            1000,
            false,
        ));
        self.pc98_pcm86_timer_id = Some(self.timing.add_periodic_cycle_timer(
            TimerCalleeId::Pc98Pcm86Irq,
            1000,
            false,
        ));
    }

    fn register_pc98_mpu98ii_timer(&mut self) {
        self.pc98_mpu98ii_timer_id = Some(self.timing.add_periodic_cycle_timer(
            TimerCalleeId::Pc98Mpu98ii,
            1000,
            false,
        ));
    }

    fn apply_pc98_sound86_timer(&mut self, timer_id: Option<u32>, upd: TimerUpdate) {
        let Some(id) = timer_id else {
            return;
        };
        match upd {
            TimerUpdate::None => {}
            TimerUpdate::Start(cycles) => {
                self.timing.update_interval(id, cycles.max(1));
                self.timing.enable_timer(id);
            }
            TimerUpdate::SetInterval(cycles) => {
                self.timing.update_interval(id, cycles.max(1));
            }
            TimerUpdate::Stop => {
                self.timing.disable_timer(id);
            }
        }
    }

    fn apply_pc98_sound86_action(&mut self, action: Sound86Action) {
        self.apply_pc98_sound86_timer(self.pc98_opna_timer_a_id, action.timer_a);
        self.apply_pc98_sound86_timer(self.pc98_opna_timer_b_id, action.timer_b);
        self.apply_pc98_sound86_timer(self.pc98_pcm86_timer_id, action.pcm86_timer);
        if let Some(irq) = action.clear_irq {
            if self
                .cbus
                .irq_router_mut()
                .deassert(CbusSlotId::SOUND86, irq)
            {
                self.pic_pc98.clear_irq(irq);
            }
        }
        if let Some(irq) = action.raise_irq {
            if self.cbus.irq_router_mut().assert(CbusSlotId::SOUND86, irq) {
                self.raise_irq(irq);
            }
        }
    }

    fn sync_pc98_fdc_dreq_and_irq(&mut self) {
        let ch = self.pc98_fdc.active_dma_channel();
        let other = if ch == 2 { 3 } else { 2 };
        self.i8237.set_dreq(other, false);
        self.i8237.set_dreq(ch, self.pc98_fdc.dma_ready());

        if self.pc98_fdc.take_irq_schedule().is_some() {
            if let Some(id) = self.pc98_fdc_timer_id {
                self.timing.schedule_after(id, PC98_FDC_INT_DELAY_CYCLES);
            }
        }
    }

    fn pump_pc98_fdc_dma(&mut self) {
        self.sync_pc98_fdc_dreq_and_irq();
        let ch = self.pc98_fdc.active_dma_channel();
        let mut transferred = 0usize;
        while self.pc98_fdc.dma_ready() && self.i8237.can_transfer(ch) && transferred < 0x1_0000 {
            let mode = self.i8237.channel_mode(ch) & 0x0C;
            let (addr, is_tc) = self.i8237.next_address(ch);
            if is_tc {
                self.pc98_fdc.set_tc();
            }
            let (byte_val, dir) = match mode {
                0x00 => (self.pc98_fdc.dma_read_byte(), DmaDirection::Verify),
                0x04 => {
                    let byte = self.pc98_fdc.dma_read_byte();
                    self.write_dma_u8(addr, byte);
                    (byte, DmaDirection::WriteToMemory)
                }
                _ => {
                    let byte = self.read_dma_u8(addr);
                    self.pc98_fdc.dma_write_byte(byte);
                    (byte, DmaDirection::ReadFromMemory)
                }
            };
            if (self.observe_mask & OBS_DMA) != 0 {
                self.observed_events.push(BusEvent::Dma(DmaTransferEvent {
                    ch,
                    phys_addr24: addr & 0xFF_FFFF,
                    byte_val,
                    dir,
                    is_tc,
                }));
            }
            transferred += 1;
        }
        if transferred > 0 {
            let hold = (transferred as u64).saturating_mul(self.dma_cycles_per_byte());
            self.pending_bus_cycles = self.pending_bus_cycles.saturating_add(hold);
        }
        self.sync_pc98_fdc_dreq_and_irq();
    }

    fn sync_pc98_sasi_dreq_and_irq(&mut self) {
        self.i8237
            .set_dreq(SASI_DMACH, self.cbus.sasi().dma_ready());
        if self.cbus.sasi_mut().take_irq_schedule() {
            if let Some(id) = self.pc98_sasi_timer_id {
                self.timing.schedule_after(id, PC98_SASI_INT_DELAY_CYCLES);
            }
        }
    }

    fn pump_pc98_sasi_dma(&mut self) {
        self.sync_pc98_sasi_dreq_and_irq();
        let mut transferred = 0usize;
        while self.cbus.sasi().dma_ready()
            && self.i8237.can_transfer(SASI_DMACH)
            && transferred < 0x1_0000
        {
            let mode = self.i8237.channel_mode(SASI_DMACH) & 0x0C;
            let (addr, is_tc) = self.i8237.next_address(SASI_DMACH);
            let (byte_val, dir) = match mode {
                0x00 => (self.cbus.sasi_mut().dma_read_byte(), DmaDirection::Verify),
                0x04 => {
                    let byte = self.cbus.sasi_mut().dma_read_byte();
                    self.write_dma_u8(addr, byte);
                    (byte, DmaDirection::WriteToMemory)
                }
                _ => {
                    let byte = self.read_dma_u8(addr);
                    self.cbus.sasi_mut().dma_write_byte(byte);
                    (byte, DmaDirection::ReadFromMemory)
                }
            };
            if (self.observe_mask & OBS_DMA) != 0 {
                self.observed_events.push(BusEvent::Dma(DmaTransferEvent {
                    ch: SASI_DMACH,
                    phys_addr24: addr & 0xFF_FFFF,
                    byte_val,
                    dir,
                    is_tc,
                }));
            }
            transferred += 1;
        }
        if transferred > 0 {
            let hold = (transferred as u64).saturating_mul(self.dma_cycles_per_byte());
            self.pending_bus_cycles = self.pending_bus_cycles.saturating_add(hold);
        }
        self.sync_pc98_sasi_dreq_and_irq();
    }

    fn segment_base(x: u16) -> u32 {
        (x as u32) << 4
    }

    fn accumulate_pit_elapsed_samples(&mut self, cpu_cycles: u64) {
        let cpu_freq = self.timing.freq();
        self.accumulate_pit_elapsed_samples_at_freq(cpu_cycles, cpu_freq);
    }

    fn accumulate_pit_elapsed_samples_at_freq(&mut self, cpu_cycles: u64, cpu_freq: u64) {
        let pit_elapsed_cpu = cpu_cycles.saturating_sub(self.last_pit_cpu_cycles);
        self.last_pit_cpu_cycles = cpu_cycles;
        let pit_elapsed_samples = if cpu_freq == 0 {
            0.0
        } else {
            pit_elapsed_cpu as f64 / cpu_freq as f64 * SAMPLE_RATE
        };
        self.pcspeaker
            .accumulate_pit_tick_samples(pit_elapsed_samples);
    }

    fn apply_pc98_kbd_action(&mut self, action: Pc98KbdAction) {
        if let Some(id) = self.pc98_kbd_timer_id {
            if action.enable_timer {
                self.timing.enable_timer(id);
            } else if action.disable_timer {
                self.timing.disable_timer(id);
            }
        }
    }

    #[inline]
    fn pc98_beep_volume(vol: u8) -> f32 {
        match vol & 0x03 {
            0 => 0.0,
            1 => 0.33,
            2 => 0.67,
            _ => 1.0,
        }
    }

    fn sync_pc98_beep_gate(&mut self, enabled: bool) {
        let cycles = self.timing.cycles();
        let pre_transitions = self.pit8253.sync_pit2_to(cycles);
        self.pcspeaker.add_transitions(&pre_transitions);
        self.accumulate_pit_elapsed_samples(cycles);

        self.pcspeaker.select_gate(PC_SPEAKER_USE_TIMER2);
        self.pcspeaker.set_gate_state(PC_SPEAKER_GATE_TIMER2, 1);
        let gate_val = if enabled { 1 } else { 0 };
        self.pcspeaker
            .record_direct_event(cycles, gate_val, enabled);
    }

    fn apply_cbus_action(&mut self, slot: CbusSlotId, action: CbusAction) {
        if let Some(sound_action) = action.sound86 {
            self.apply_pc98_sound86_action(sound_action);
        }
        if action.mpu98ii_timer != TimerUpdate::None {
            self.apply_pc98_sound86_timer(self.pc98_mpu98ii_timer_id, action.mpu98ii_timer);
        }
        if let Some(irq) = action.deassert_irq {
            if self.cbus.irq_router_mut().deassert(slot, irq) {
                self.pic_pc98.clear_irq(irq);
            }
        }
        if let Some(irq) = action.assert_irq {
            if self.cbus.irq_router_mut().assert(slot, irq) {
                self.raise_irq(irq);
            }
        }
        if action.pump_sasi_dma {
            self.pump_pc98_sasi_dma();
        } else if action.sync_sasi_dma {
            self.sync_pc98_sasi_dreq_and_irq();
        }
    }

    pub fn timing_freq(&self) -> u64 {
        self.timing.freq()
    }

    pub fn pic_irq_counts(&self) -> ([u64; 16], [u64; 16]) {
        self.pic_pc98.irq_counts()
    }

    /// Side-effect-free physical 24-bit single-byte read (bypasses A20 mask, GRCG/EGC, and observer hooks).
    pub fn peek_phys_u8(&self, addr24: u32) -> u8 {
        match self.mem_map.read_phys(addr24) {
            Ok((value, false)) => value,
            Ok((_, true)) => {
                let addr = addr24 & 0x0F_FFFF;
                if (0xA4000..0xA5000).contains(&addr) {
                    self.pc98_video.read_cg_window(addr24)
                } else {
                    self.pc98_video.peek_gram_u8(addr24)
                }
            }
            Err(_) => 0xFF,
        }
    }

    /// Side-effect-free physical 24-bit memory read into `dst`.
    pub fn peek_phys(&self, addr24: u32, dst: &mut [u8]) {
        for (i, slot) in dst.iter_mut().enumerate() {
            *slot = self.peek_phys_u8(addr24.wrapping_add(i as u32) & 0xFF_FFFF);
        }
    }

    /// Side-effect-free physical 24-bit memory write from `src`.
    /// Writes conventional RAM, TVRAM, extended RAM, and G-RAM without triggering observer or EGC/GRCG hooks.
    pub fn poke_phys(&mut self, addr24: u32, src: &[u8]) {
        for (i, &byte) in src.iter().enumerate() {
            let addr = addr24.wrapping_add(i as u32) & 0xFF_FFFF;
            if let Ok(true) = self.mem_map.poke_phys_u8(addr, byte) {
                let lo = addr & 0x0F_FFFF;
                if (0xA4000..0xA5000).contains(&lo) {
                    self.pc98_video.write_cg_window(addr, byte);
                } else {
                    self.pc98_video.poke_gram_u8(addr, byte);
                }
            }
        }
    }

    /// Side-effect-free real-mode `seg:off` read (wraps offset within 64KB segment, respects A20 via `peek_u8`).
    pub fn peek_seg_off(&self, seg: u16, off: u16, dst: &mut [u8]) {
        let base = Self::segment_base(seg);
        for (i, slot) in dst.iter_mut().enumerate() {
            let cur_off = off.wrapping_add(i as u16);
            *slot = self.peek_u8(base.wrapping_add(cur_off as u32));
        }
    }

    pub fn peek_u8(&self, addr32: u32) -> u8 {
        let phys = self.mem_map.resolve_addr24(addr32);
        self.peek_phys_u8(phys)
    }

    pub fn peek_segment_u8(&self, seg: u16, off: u16) -> u8 {
        self.peek_u8(Self::segment_base(seg) + off as u32)
    }

    pub fn peek_segment_u16(&self, seg: u16, off: u16) -> u16 {
        let lo = self.peek_segment_u8(seg, off) as u16;
        let hi = self.peek_segment_u8(seg, off.wrapping_add(1)) as u16;
        lo | (hi << 8)
    }

    /// Side-effect-free copy of the 16KB PC-9801 TVRAM (`0xA0000..=0xA3FFF`).
    pub fn read_tvram(&self) -> [u8; 0x4000] {
        let mut out = [0u8; 0x4000];
        out.copy_from_slice(self.mem_map.pc98_tvram());
        out
    }

    /// Side-effect-free copy of a 32KB G-RAM plane (`bank`: 0..2, `plane`: 0=B, 1=R, 2=G, 3=E).
    pub fn read_gram_plane(&self, bank: usize, plane: usize) -> Option<[u8; PC98_GRAM_PLANE_SIZE]> {
        self.pc98_video.read_gram_plane(bank, plane).copied()
    }

    /// Extracts visible PC-9801 text screen rows as UTF-8 strings without side effects.
    pub fn read_text_screen_lines(&self, include_when_display_off: bool) -> Vec<String> {
        self.pc98_video
            .read_text_screen_lines(self.mem_map.pc98_tvram(), include_when_display_off)
    }

    /// Extracts the visible PC-9801 text screen as a `\n`-joined UTF-8 string without side effects.
    pub fn read_text_screen_utf8(&self) -> String {
        self.pc98_video
            .read_text_screen_utf8(self.mem_map.pc98_tvram())
    }

    pub fn palette_raw(&self) -> (bool, [u8; 4], [[u8; 3]; 16]) {
        (
            self.pc98_video.gdc.analog_16color(),
            self.pc98_video.gdc.palette.degpal,
            self.pc98_video.gdc.palette.anapal_grb,
        )
    }

    pub fn pic_snapshot(&self) -> PicSnapshot {
        self.pic_pc98.snapshot()
    }

    pub fn pit_snapshot(&self) -> PitSnapshot {
        self.pit8253.snapshot()
    }

    pub fn dmac_snapshot(&self) -> DmacSnapshot {
        self.i8237.snapshot()
    }

    pub fn ppi_snapshot(&self) -> PpiSnapshot {
        PpiSnapshot {
            sys_port_c: self.sysport_pc98.port_c(),
            beep_muted: u8::from(self.sysport_pc98.beep_muted()),
            printer_data_latch: self.printer_pc98.data_latch(),
            printer_port_c: self.printer_pc98.port_c(),
            printer_is_8mhz: u8::from(self.printer_pc98.is_8mhz()),
            printer_is_v30: u8::from(self.printer_pc98.is_v30()),
            _pad: 0,
        }
    }

    pub fn sys_io_snapshot(&self) -> SysIoSnapshot {
        SysIoSnapshot {
            dipsw: self.pc98_sys.dipsw.sw,
            beep_vol: self.pc98_sys.dipsw.beep_vol,
            memsw: self.mem_map.read_memsw(),
            nmi_enabled: u8::from(self.pc98_sys.nmi.enabled),
            a20_enabled: u8::from(self.mem_map.a20_enabled()),
            itf_bank: u8::from(self.mem_map.is_itf_bank()),
            mem_hole_15m: u8::from(self.mem_map.mem_hole_15m()),
            bank_80000: self.mem_map.bank_80000(),
            bank_a0000: self.mem_map.bank_a0000(),
            port0439: self.pc98_sys.necio.port0439,
            port043b: self.pc98_sys.necio.port043b,
            port0467: self.pc98_sys.necio.port0467,
            ext_mem_128k_blocks: self.mem_map.effective_ext_mem_128k_blocks(),
            msw_accessable: u8::from(self.mem_map.msw_accessable()),
            _pad: 0,
            ext_mem_kb: self.mem_map.ext_ram_kb(),
        }
    }

    pub fn gdc_snapshot(&self) -> GdcSnapshot {
        self.pc98_video
            .snapshot(self.timing.cycles(), self.timing.freq())
    }

    pub fn cbus_snapshot(&self) -> CbusSnapshot {
        self.cbus.snapshot(&self.mem_map)
    }

    pub fn debug_devices_summary(&self) -> String {
        format!(
            "  PIC     : {}\n  GDC     : {}\n  FDC     : {}\n  DMAC    : {}\n  PIT     : {}\n  KBD     : {}\n  Mouse   : {}\n  Sound86 : enabled={} {}\n  MPU98II : enabled={} {}\n  C-Bus   : {}\n  ITF/A20 : itf_bank={} a20={}",
            self.pic_pc98.debug_summary(),
            self.pc98_video.gdc.debug_summary(),
            self.pc98_fdc.debug_summary(),
            self.i8237.debug_summary(),
            self.pit8253.debug_summary(),
            self.pc98_kbd.debug_summary(),
            self.pc98_mouse.debug_summary(),
            self.cbus.sound86_enabled(),
            self.cbus.sound86().debug_summary(),
            self.cbus.mpu98ii_enabled(),
            self.cbus.mpu98ii().debug_summary(),
            self.cbus.debug_summary(&self.mem_map),
            self.mem_map.is_itf_bank(),
            self.pc98_sys.cpu_ctrl.a20_enabled,
        )
    }
}

#[cfg(debug_assertions)]
#[allow(unused)]
impl DataBus {
    pub fn dump_memory(&self) -> &[u8] {
        self.mem_map.dump_memory()
    }
}
