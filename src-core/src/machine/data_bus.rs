// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/machine.c`, `memory.c`, `ports.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use crate::{
    machine::{
        chipset::{
            i8255::{I8255Response, Pc98Printer8255, Pc98SysPort8255},
            pc98_sys::{
                Pc98Artic, Pc98CpuCtrl, Pc98NecIo, Pc98Nmi, Pc98P3Stubs, Pc98SystemIo,
                PC98_DEFAULT_DIPSW,
            },
            pic8259::DualPic8259,
            pit8253::Pit8253Response,
            upd4990::Upd4990,
        },
        machine_definition::{MachineAttribute, MachineConfig, MachineKind, MemoryType},
        modules::{
            audio::{
                pcspeaker::PC_SPEAKER_GATE_TIMER2,
                sb16::{BlasterResponse, DmaDirection},
            },
            input::{
                mouse::MouseResponse,
                pc98_kbd::{Pc98KbdAction, Pc98Keyboard},
            },
        },
        rtc_init, PortsPair,
    },
    sync_state::EmuInputEvent,
    types::{
        Timer, TimerCalleeId, TimerRequest, MOUSE_BAUDRATE, PC98_FDC_INT_DELAY_CYCLES,
        PC98_KBD_XFER_HZ, PC98_VSYNC_TICK_HZ, POST_PORT, SAMPLE_RATE,
    },
};
use anyhow::Result;
use std::path::PathBuf;

#[cfg(debug_assertions)]
#[allow(unused)]
use crate::types::LOGGING_ENABLED;
#[cfg(debug_assertions)]
#[allow(unused)]
use std::sync::atomic::Ordering;

use super::{
    chipset::{i8237::I8237A, i8255::I8255, pic8259::Pic8259A, pit8253::Pit8253, uart::Uart},
    memory_map::MemoryMap,
    modules::{
        audio::{
            nukedopl::Opl3,
            pc98_sound86::{Pc98Sound86, Sound86Action, TimerUpdate},
            pcspeaker::{PcSpeaker, PC_SPEAKER_USE_DIRECT, PC_SPEAKER_USE_TIMER2},
            sb16::SbDevice,
        },
        disk::{
            bios_disk::{BiosDisk, BootDrive, Disk, DiskAccessError, DiskReadRequest},
            fdc::Pc98Fdc,
        },
        input::mouse::Mouse,
        video::{
            pc98_cgrom::Pc98CgRom, pc98_crtc::Pc98Crtc, pc98_egc::Pc98Egc, pc98_gdc::Pc98Gdc,
            pc98_grcg::Pc98Grcg, pc98_video::Pc98Video, vga::Vga,
        },
    },
    ports::{Ports, PortsCalleeId},
    rtc_read,
    timing::Timing,
};

const INS8250_BASE_CLOCK: u32 = 1_843_200;

pub struct DataBus {
    machine_kind: MachineKind,
    vga: Vga,
    mem_map: MemoryMap,
    ports: Ports,
    bios_disk: BiosDisk,
    i8237: I8237A,
    i8255: I8255,
    pic8259: Pic8259A,
    pit8253: Pit8253,
    uart: [Uart; 2usize],
    pcspeaker: PcSpeaker,
    blaster: SbDevice,
    mouse: Mouse,
    timing: Timing,
    pic_pc98: DualPic8259,
    sysport_pc98: Pc98SysPort8255,
    printer_pc98: Pc98Printer8255,
    upd4990: Upd4990,
    pc98_sys: Pc98SystemIo,
    pc98_video: Pc98Video,
    pc98_fdc: Pc98Fdc,
    pc98_fdc_timer_id: Option<u32>,
    pc98_kbd: Pc98Keyboard,
    pc98_kbd_timer_id: Option<u32>,
    pc98_sound86: Pc98Sound86,
    pc98_sound86_enabled: bool,
    pc98_opna_timer_a_id: Option<u32>,
    pc98_opna_timer_b_id: Option<u32>,
    pc98_pcm86_timer_id: Option<u32>,
    scancode: u8,
    port_60_has_new_data: bool,
    pending_key_was_read: bool,
    baudrate: u32,
    post_code: u8,
    last_pit_cpu_cycles: u64,
    last_key_read_cycle: u64,
    mouse_timer_id: Option<u32>,
}

impl DataBus {
    pub fn new() -> DataBus {
        let mem_map = MemoryMap::new();
        DataBus {
            machine_kind: MachineKind::Xt,
            vga: Vga::new(),
            mem_map,
            ports: Ports::new(),
            bios_disk: BiosDisk::new(),
            i8237: I8237A::new(),
            i8255: I8255::new(),
            pic8259: Pic8259A::new(),
            pit8253: Pit8253::new(),
            uart: [Uart::new(), Uart::new()],
            pcspeaker: PcSpeaker::new(),
            blaster: SbDevice::new(),
            mouse: Mouse::new(),
            timing: Timing::new(),
            pic_pc98: DualPic8259::new(),
            sysport_pc98: Pc98SysPort8255::new(),
            printer_pc98: Pc98Printer8255::new(),
            upd4990: Upd4990::new(),
            pc98_sys: Pc98SystemIo::new(PC98_DEFAULT_DIPSW),
            pc98_video: Pc98Video::new(),
            pc98_fdc: Pc98Fdc::new(),
            pc98_fdc_timer_id: None,
            pc98_kbd: Pc98Keyboard::new(),
            pc98_kbd_timer_id: None,
            pc98_sound86: Pc98Sound86::new(),
            pc98_sound86_enabled: false,
            pc98_opna_timer_a_id: None,
            pc98_opna_timer_b_id: None,
            pc98_pcm86_timer_id: None,
            scancode: 0,
            port_60_has_new_data: false,
            pending_key_was_read: true,
            baudrate: MOUSE_BAUDRATE,
            post_code: 0,
            last_pit_cpu_cycles: 0,
            last_key_read_cycle: 0,
            mouse_timer_id: None,
        }
    }

    pub fn is_pc98(&self) -> bool {
        self.machine_kind == MachineKind::Pc98
    }

    pub fn is_itf_bank(&self) -> bool {
        self.mem_map.is_itf_bank()
    }

    pub fn take_cpu_reset_request(&mut self) -> bool {
        if self.is_pc98() {
            self.pc98_sys.cpu_ctrl.take_reset_request()
        } else {
            false
        }
    }

    pub fn pc98_vsync_tick(&mut self) {
        if self.pc98_video.tick_vsync() {
            self.pic_pc98.doirq(2);
        }
    }

    pub fn pc98_fdc_int_tick(&mut self) {
        if let Some(id) = self.pc98_fdc_timer_id {
            self.timing.disable_timer(id);
        }
        let irq = self.pc98_fdc.fire_delayed_irq();
        self.pic_pc98.doirq(irq);
    }

    pub fn pc98_fdc_insert(
        &mut self,
        drive_num: usize,
        data: Vec<u8>,
        path: Option<PathBuf>,
    ) -> Result<()> {
        self.pc98_fdc.insert_disk(drive_num, data, path)
    }

    pub fn flush_pc98_fdc_to_disk(&self) -> Result<()> {
        self.pc98_fdc.flush_to_disk()
    }

    pub fn init(&mut self, config: &MachineConfig, bios_disk: BiosDisk) {
        self.machine_kind = config.kind;
        self.ports.clear();
        if config.kind == MachineKind::Pc98 {
            self.bios_disk = bios_disk;
            self.init_pc98(config);
            return;
        }

        // Initialize XT machine memory map
        for mem_config in config.mem_configs.iter() {
            match mem_config.memtype {
                MemoryType::Ram => {
                    self.mem_map.register_ram(mem_config.start, mem_config.size);
                }
                MemoryType::Rom => match mem_config.data {
                    Some(ref buf) => {
                        self.mem_map.register_memory(buf, mem_config.start, true);
                    }
                    None => {
                        panic!("ROM data not loaded for {:?}", mem_config.filename);
                    }
                },
                _ => {}
            }
        }
        self.bios_disk = bios_disk;
        let num_hdds = self.bios_disk.num_hdds();
        if num_hdds > 0 {
            self.write8(0x475, num_hdds);
        }
        self.init_generic_xt(config);
    }

    pub fn render_vga(&mut self) {
        if self.is_pc98() {
            self.pc98_video.render(self.mem_map.pc98_tvram());
            return;
        }
        self.vga.render();
    }

    pub fn vga_texture_data(&mut self) -> Option<(&[u32], usize, u32, u32)> {
        if self.is_pc98() {
            return Some(self.pc98_video.texture_data());
        }
        self.vga.texture_data()
    }

    pub fn handle_mouse_event(&mut self, evt: &EmuInputEvent) {
        self.mouse.action(evt);
    }

    pub fn pending_key_was_read(&self) -> bool {
        self.pending_key_was_read
    }

    pub fn is_irq1_pending(&self) -> bool {
        if self.is_pc98() {
            self.pic_pc98.is_pending(1)
        } else {
            self.pic8259.is_pending(1)
        }
    }

    pub fn set_scancode(&mut self, code: u8) -> bool {
        if self.i8255.keyboard_disabled() {
            return false;
        }
        self.scancode = code;
        self.port_60_has_new_data = true;
        self.pending_key_was_read = false;
        true
    }

    pub fn set_baudrate(&mut self, rate: u32) {
        self.baudrate = rate;
    }

    pub fn timing_mut(&mut self) -> &mut Timing {
        &mut self.timing
    }

    pub fn timing_freq(&self) -> u64 {
        self.timing.freq()
    }

    pub fn next_fire_cycle(&self) -> u64 {
        self.timing.next_fire_cycle()
    }

    pub fn timing_timer_enable(&mut self, tnum: u32) {
        self.timing.enable_timer(tnum);
    }

    pub fn timing_timer_disable(&mut self, tnum: u32) {
        self.timing.disable_timer(tnum);
    }

    pub fn vga_blink_callback(&mut self) {
        self.vga.blink_callback();
    }

    pub fn vga_draw_callback(&mut self) {
        self.vga.draw_callback();
    }

    pub fn vga_hblank_callback(&mut self) -> Option<TimerRequest> {
        let cycles = self.timing.cycles();
        self.vga.hblank_callback(cycles)
    }

    pub fn vga_hblank_end_callback(&mut self) -> Option<TimerRequest> {
        let cycles = self.timing.cycles();
        self.vga.hblank_end_callback(cycles)
    }

    pub fn mouse_tick(&mut self) -> MouseResponse {
        self.mouse.tick()
    }

    pub fn uart_rxfifo_push(&mut self, idx: usize, value: u8) {
        self.uart[idx].rxfifo_push(value);
    }

    pub fn uart_receive_tick(&mut self, idx: usize, cycles: u64) -> Option<u8> {
        self.uart[idx].receive_tick(cycles)
    }

    pub fn timing_cycles(&self) -> u64 {
        self.timing.cycles()
    }

    pub fn pcspeaker_tick(&mut self) {
        let cpu_cycles = self.timing.cycles();
        let cpu_freq = self.timing.freq();
        let trailing = self.pit8253.sync_pit2_to(cpu_cycles);
        self.pcspeaker.add_transitions(&trailing);
        self.accumulate_pit_elapsed_samples(cpu_cycles);
        self.pcspeaker.tick(cpu_cycles, cpu_freq);
    }

    pub fn i8255_tick(&mut self) {
        self.i8255.tick();
    }

    pub fn pit8253_tick(&mut self) -> Pit8253Response {
        let cpu_cycles = self.timing.cycles();
        let res = self.pit8253.tick(cpu_cycles);
        self.pcspeaker.add_transitions(&res.transitions);
        self.accumulate_pit_elapsed_samples(cpu_cycles);
        res
    }

    pub fn pic8259_nextintr(&mut self) -> Option<u8> {
        if self.is_pc98() {
            self.pic_pc98.nextintr()
        } else {
            self.pic8259.nextintr()
        }
    }

    pub fn pic8259_doirq(&mut self, irq: u8) {
        if self.is_pc98() {
            self.pic_pc98.doirq(irq);
        } else {
            self.pic8259.doirq(irq);
        }
    }

    pub fn is_irq1_in_service(&self) -> bool {
        if self.is_pc98() {
            self.pic_pc98.is_in_service(1)
        } else {
            self.pic8259.is_in_service(1)
        }
    }

    pub fn last_key_read_cycle(&self) -> u64 {
        self.last_key_read_cycle
    }

    pub fn drain_audio_samples(&mut self) -> Vec<f32> {
        if self.is_pc98() {
            self.pcspeaker.flush_samples();
            let beep_samples = self.pcspeaker.drain_samples();
            if self.pc98_sound86_enabled {
                let cpu_cycles = self.timing.cycles();
                let cpu_freq = self.timing.freq();
                return self
                    .pc98_sound86
                    .drain_mixed_samples(cpu_cycles, cpu_freq, beep_samples);
            }
            return beep_samples;
        }
        self.pcspeaker.flush_samples();
        let pc_samples = self.pcspeaker.drain_samples();
        let cpu_cycles = self.timing.cycles();
        self.blaster.drain_mixed_samples(cpu_cycles, pc_samples)
    }

    pub fn bios_disk_last_ah(&self) -> u8 {
        self.bios_disk.last_ah()
    }

    pub fn bios_disk_last_cf(&self) -> u8 {
        self.bios_disk.last_cf()
    }

    pub fn set_bios_disk_last_ah(&mut self, value: u8) {
        self.bios_disk.set_last_ah(value);
    }

    pub fn set_bios_disk_last_cf(&mut self, value: u8) {
        self.bios_disk.set_last_cf(value);
    }

    pub fn bios_disk_boot_drive(&self) -> BootDrive {
        self.bios_disk.boot_drive()
    }

    pub fn set_bios_disk_boot_drive(&mut self, drive: BootDrive) {
        self.bios_disk.set_boot(drive);
    }

    pub fn bios_disk_disk_ref(&self, disk_idx: usize) -> &Disk {
        self.bios_disk.disk_ref(disk_idx)
    }

    pub fn bios_disk_num_hdds(&mut self) -> u8 {
        self.bios_disk.num_hdds()
    }

    pub fn bios_disk_inserted(&self, curdisk: usize) -> bool {
        self.bios_disk.inserted(curdisk)
    }

    pub fn reset_cycles(&mut self, cpu_cycles: u64) {
        self.timing.reset_cycles(cpu_cycles);
        self.pit8253.reset_cpu_cycles(cpu_cycles);
        self.pcspeaker.reset_cpu_cycles(cpu_cycles);
        if self.is_pc98() && self.pc98_sound86_enabled {
            self.pc98_sound86.on_reset_cycles(cpu_cycles);
        }
        self.last_pit_cpu_cycles = cpu_cycles;
    }

    pub fn update_timing(&mut self, cpu_cycles: u64) {
        self.timing.update(cpu_cycles);
        if !self.is_pc98() {
            self.blaster
                .update_opl3_timer(cpu_cycles, self.timing.freq());
        }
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

    pub fn bios_disk_insert(
        &mut self,
        drive_num: usize,
        data: Vec<u8>,
        path: Option<PathBuf>,
    ) -> Result<Option<(u32, u8)>> {
        self.bios_disk.insert(drive_num, data, path)
    }

    pub fn bios_disk_read(
        &mut self,
        req: DiskReadRequest,
    ) -> Result<(Vec<u8>, u32, u32), DiskAccessError> {
        self.bios_disk.read(req)
    }

    pub fn bios_disk_write(
        &mut self,
        data: Vec<u8>,
        drive_num: u8,
        cyl: u16,
        sect: u16,
        head: u16,
    ) -> Result<(), DiskAccessError> {
        self.bios_disk.write(data, drive_num, cyl, sect, head)
    }

    pub fn flush_bios_disk_to_disk(&self) -> Result<()> {
        self.bios_disk.flush_to_disk()
    }

    pub fn read8(&mut self, addr32: u32) -> u8 {
        match self.mem_map.read(addr32) {
            Ok((value, is_vram)) => {
                if is_vram {
                    if self.is_pc98() {
                        let addr = addr32 & 0x0F_FFFF;
                        if (0xA4000..0xA5000).contains(&addr) {
                            return self.pc98_video.read_cg_window(addr32);
                        }
                        return self.pc98_video.read_gram_u8(addr32);
                    }
                    return self.vga.read_memory(addr32);
                }
                value
            }
            Err(_) => 0xFF,
        }
    }

    pub fn read16(&mut self, addr32: u32) -> u16 {
        if self.is_pc98()
            && self.mem_map.is_pc98_gram_mapped(addr32)
            && self.mem_map.is_pc98_gram_mapped(addr32.wrapping_add(1))
        {
            return self.pc98_video.read_gram_u16(addr32);
        }
        let v1 = self.read8(addr32) as u16;
        let v2 = (self.read8(addr32 + 1) as u16) << 8;
        v1 | v2
    }

    pub fn write8(&mut self, addr32: u32, value: u8) {
        match self.mem_map.write(addr32, value) {
            Ok(is_vram) => {
                if is_vram {
                    if self.is_pc98() {
                        let addr = addr32 & 0x0F_FFFF;
                        if (0xA4000..0xA5000).contains(&addr) {
                            self.pc98_video.write_cg_window(addr32, value);
                        } else {
                            self.pc98_video.write_gram_u8(addr32, value);
                        }
                    } else {
                        self.vga.write_memory(addr32, value);
                    }
                }
            }
            #[allow(unused)]
            Err(e) => {}
        }
    }

    pub fn write16(&mut self, addr32: u32, value: u16) {
        if self.is_pc98()
            && self.mem_map.is_pc98_gram_mapped(addr32)
            && self.mem_map.is_pc98_gram_mapped(addr32.wrapping_add(1))
        {
            self.pc98_video.write_gram_u16(addr32, value);
            return;
        }
        self.write8(addr32, value as u8);
        self.write8(addr32 + 1, (value >> 8) as u8);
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

    pub fn read_port_u8(&mut self, portnum: u16) -> u8 {
        let id = self.ports.callee_id_r8(portnum);
        if let Some(id) = id {
            match id {
                PortsCalleeId::PostRead => return self.post_code,
                PortsCalleeId::I8237ReadPort => return self.i8237.read_port(portnum),
                PortsCalleeId::I8237ReadPage => return self.i8237.read_page(portnum),
                PortsCalleeId::Pit8253Read => {
                    return self.pit8253.read(portnum, self.timing.cycles())
                }
                PortsCalleeId::I8255ReadPort => {
                    let pit2_out = self.pit8253.pit2_output_state();
                    if let Some(v) = self.i8255.read_port(portnum, pit2_out) {
                        return v;
                    }
                    // Port 0x60 read: IRQ1 clear is handled inside scancode()
                    return self.scancode();
                }
                PortsCalleeId::Pic8259Read => return self.pic8259.read(portnum),
                PortsCalleeId::UartReadPort => {
                    let idx: usize = if (0x3F8..0x400).contains(&portnum) {
                        0
                    } else {
                        1
                    };
                    let (val, irq) = self.uart[idx].read_port(portnum);
                    if let Some(irq) = irq {
                        self.pic8259.doirq(irq);
                    }
                    return val;
                }
                PortsCalleeId::BlasterRead1 | PortsCalleeId::BlasterRead2 => {
                    let cycles = self.timing.cycles();
                    let res = self.blaster.read(portnum, cycles);
                    if res.clear_irq {
                        self.pic8259.clear_irq(res.irq);
                    }
                    return res.value;
                }
                PortsCalleeId::Mpu401Read => {
                    let res = self.blaster.read_mpu401(portnum);
                    return res.value;
                }
                PortsCalleeId::AdlibRead
                | PortsCalleeId::SbOpl3Read
                | PortsCalleeId::SbOpl2Read => return self.blaster.opl3_read(portnum),
                PortsCalleeId::RtcRead => return rtc_read(portnum),
                PortsCalleeId::VgaReadPort => {
                    let cycles = self.timing.cycles();
                    return self.vga.read_port(portnum, cycles);
                }
                PortsCalleeId::Pc98PicRead => return self.pic_pc98.read(portnum),
                PortsCalleeId::Pc98PitRead => {
                    return self.pit8253.read_pc98(portnum, self.timing.cycles());
                }
                PortsCalleeId::Pc98DmacReadPort => return self.i8237.read_port_pc98(portnum),
                PortsCalleeId::Pc98DmacReadPage => return self.i8237.read_page_pc98(portnum),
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
                PortsCalleeId::Pc98CpuCtrlRead => return self.pc98_sys.cpu_ctrl.read(portnum),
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
                PortsCalleeId::Pc98Rs232cStubRead => {
                    return self.pc98_sys.stubs.read_rs232c(portnum);
                }
                PortsCalleeId::Pc98FdcRead => {
                    return self.pc98_fdc.read_port(portnum, self.pc98_sys.dipsw.sw[0]);
                }
                PortsCalleeId::Pc98Sound86Read => {
                    return self.pc98_sound86.read_port(
                        portnum,
                        self.timing.cycles(),
                        self.timing.freq(),
                    );
                }
                _ => {}
            };
        }
        0xFF
    }

    pub fn read_port_u16(&mut self, portnum: u16) -> u16 {
        if self.is_pc98() {
            let lo = self.read_port_u8(portnum) as u16;
            return lo | ((self.read_port_u8(portnum.wrapping_add(1)) as u16) << 8);
        }
        let portnum = portnum & 0x0FFF;
        if portnum == POST_PORT {
            return self.post_code as u16 | ((self.read_port_u8(portnum + 1) as u16) << 8);
        }
        let lo = self.read_port_u8(portnum) as u16;
        lo | ((self.read_port_u8(portnum + 1) as u16) << 8)
    }

    pub fn write_port_u8(&mut self, portnum: u16, value: u8) {
        let id = self.ports.callee_id_w8(portnum);
        if let Some(id) = id {
            match id {
                PortsCalleeId::PostWrite => {
                    self.post_code = value;
                }
                PortsCalleeId::I8237WritePort => {
                    self.i8237.write_port(portnum, value);
                    self.flush_dma_events_to_blaster();
                    let dma_reg = if portnum >= 0xC0 {
                        ((portnum - 0xC0) >> 1) & 0x0F
                    } else {
                        portnum & 0x0F
                    };
                    if matches!(dma_reg, 0x0A | 0x0D | 0x0E | 0x0F) {
                        self.sync_blaster_dma_mask();
                    }
                }
                PortsCalleeId::I8237WritePage => {
                    self.i8237.write_page(portnum, value);
                }
                PortsCalleeId::Pit8253Write => {
                    let cpu_cycles = self.timing.cycles();
                    let transitions = self.pit8253.write(portnum, value, cpu_cycles);
                    self.pcspeaker.add_transitions(&transitions);
                    self.accumulate_pit_elapsed_samples(cpu_cycles);
                }
                PortsCalleeId::I8255WritePort => {
                    let responses = self.i8255.write_port(portnum, value);
                    for res in responses {
                        match res {
                            I8255Response::SetScancode(code) => {
                                let _ = self.set_scancode(code);
                            }
                            I8255Response::PcSpeakerGate(req) => {
                                let cycles = self.timing.cycles();
                                let pre_transitions = self.pit8253.sync_pit2_to(cycles);
                                self.pcspeaker.add_transitions(&pre_transitions);
                                self.accumulate_pit_elapsed_samples(cycles);

                                self.pcspeaker.select_gate(if req.use_timer2 {
                                    PC_SPEAKER_USE_TIMER2
                                } else {
                                    PC_SPEAKER_USE_DIRECT
                                });
                                let timer2_gate = if req.use_timer2 { 1 } else { 0 };
                                self.pcspeaker
                                    .set_gate_state(PC_SPEAKER_GATE_TIMER2, timer2_gate);
                                self.pcspeaker.record_direct_event(
                                    cycles,
                                    req.direct_gate,
                                    req.direct_gate != 0,
                                );

                                let post_transitions =
                                    self.pit8253.set_gate(2, req.use_timer2, cycles);
                                self.pcspeaker.add_transitions(&post_transitions);
                            }
                        }
                    }
                }
                PortsCalleeId::Pic8259Write => {
                    self.pic8259.write(portnum, value);
                }
                PortsCalleeId::UartWritePort => {
                    let idx: usize = if (0x3F8..0x400).contains(&portnum) {
                        0
                    } else {
                        1
                    };
                    let response = self.uart[idx].write_port(portnum, value);

                    if let Some(id) = self.mouse_timer_id {
                        if idx == self.mouse.uart_index().unwrap_or(99)
                            && (portnum & 0x07 == 0x00
                                || portnum & 0x07 == 0x01
                                || portnum & 0x07 == 0x03)
                        {
                            let bits_per_byte = 10.0;
                            let divisor = self.uart[idx].divisor().max(1);
                            let baudrate = INS8250_BASE_CLOCK / (16 * divisor as u32);
                            let hz = baudrate as f64 / bits_per_byte;
                            let period_cycles = (self.timing.freq() as f64 / hz) as u64;
                            self.uart[idx].set_receive_period(period_cycles);
                            self.timing.update_interval_freq(id, hz);
                        }
                    }
                    if let Some(mcr) = response.mouse_mcr {
                        if self.mouse.uart_index() == Some(idx) {
                            self.mouse.toggle_reset(mcr);
                            let new_msr = self.mouse.update_msr(mcr);
                            self.uart[idx].set_msr(new_msr);
                        }
                    }
                }
                PortsCalleeId::BlasterWrite1 | PortsCalleeId::BlasterWrite2 => {
                    let res = self.blaster.write(portnum, value, self.timing.cycles());
                    if res.is_none() {
                        return;
                    }
                    let res = res.unwrap();
                    if res.clear_irq {
                        self.pic8259.clear_irq(res.irq);
                    }
                    if res.needs_interval_update {
                        let samplerate = self.blaster.samplerate();
                        self.timing
                            .update_interval_freq(res.interval_timer_id, samplerate);
                    }
                    self.apply_blaster_timer_and_irq(&res);
                    let dma8_chan = self.blaster.dmachan();
                    self.i8237_set_dreq(dma8_chan, self.blaster.dreq_8bit());
                    let dma16_chan = self.blaster.dma16chan();
                    if dma16_chan != 0 {
                        self.i8237_set_dreq(dma16_chan, self.blaster.dreq_16bit());
                    }
                    if let Some(dma_write_value) = res.dma_write_value {
                        let active_dmachan = res.active_dmachan.unwrap_or_else(|| {
                            if self.blaster.dma16bit() {
                                self.blaster.dma16chan()
                            } else {
                                self.blaster.dmachan()
                            }
                        });
                        if self.blaster.dma_direction() == DmaDirection::SbToMemory
                            && self.i8237.can_transfer(active_dmachan)
                        {
                            let is_16bit_transfer = (5..=7).contains(&active_dmachan);
                            self.perform_blaster_dma_step(
                                active_dmachan,
                                is_16bit_transfer,
                                Some(dma_write_value),
                            );
                            self.flush_dma_events_to_blaster();
                        }
                    }
                }
                PortsCalleeId::Mpu401Write => {
                    self.blaster.write_mpu401(portnum, value);
                }
                PortsCalleeId::AdlibWrite
                | PortsCalleeId::SbOpl3Write
                | PortsCalleeId::SbOpl2Write => {
                    self.blaster.opl3_write(portnum, value);
                }
                PortsCalleeId::VgaWritePort => {
                    if let Some(req) = self.vga.write_port(portnum, value) {
                        self.timing.update_interval(
                            req.interval_update_values[0].0,
                            req.interval_update_values[0].1,
                        );
                        self.timing.update_interval(
                            req.interval_update_values[1].0,
                            req.interval_update_values[1].1,
                        );
                        assert!(req.timer_requests[0].enabled);
                        self.timing.enable_timer(req.timer_requests[0].id);
                        assert!(!req.timer_requests[1].enabled);
                        self.timing.disable_timer(req.timer_requests[1].id);
                    }
                }
                PortsCalleeId::Pc98PicWrite => {
                    self.pic_pc98.write(portnum, value);
                }
                PortsCalleeId::Pc98PitWrite => {
                    let cpu_cycles = self.timing.cycles();
                    let res = self.pit8253.write_pc98(portnum, value, cpu_cycles);
                    if res.clear_irq0 {
                        self.pic_pc98.clear_irq(0);
                    }
                    self.pcspeaker.add_transitions(&res.transitions);
                    self.accumulate_pit_elapsed_samples(cpu_cycles);
                }
                PortsCalleeId::Pc98DmacWritePort => {
                    self.i8237.write_port_pc98(portnum, value);
                    self.pump_pc98_fdc_dma();
                }
                PortsCalleeId::Pc98DmacWritePage => {
                    self.i8237.write_page_pc98(portnum, value);
                }
                PortsCalleeId::Pc98DmacWriteBound => {
                    self.i8237.write_bound_pc98(value);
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
                    self.upd4990.write_port(value);
                }
                PortsCalleeId::Pc98NmiWrite => {
                    self.pc98_sys.nmi.write(portnum, value);
                }
                PortsCalleeId::Pc98CpuCtrlWrite => {
                    self.pc98_sys.cpu_ctrl.write(portnum, value);
                }
                PortsCalleeId::Pc98DipSwWrite => {
                    self.pc98_sys.dipsw.write(portnum, value);
                    self.pcspeaker
                        .set_volume(Self::pc98_beep_volume(self.pc98_sys.dipsw.beep_vol));
                }
                PortsCalleeId::Pc98NecIoWrite => {
                    if let Some(itf_bank) = self.pc98_sys.necio.write(portnum, value) {
                        self.mem_map.set_itf_bank(itf_bank);
                    }
                }
                PortsCalleeId::Pc98ArticWrite => {
                    self.pc98_sys.artic.write(portnum, value);
                }
                PortsCalleeId::Pc98GdcWrite => {
                    let eff = self.pc98_video.write_gdc_port(portnum, value);
                    if let Some(analog_16color) = eff.analog_16color {
                        self.mem_map.set_analog_16color(analog_16color);
                    }
                    if let Some(msw_accessable) = eff.msw_accessable {
                        self.mem_map.set_msw_accessable(msw_accessable);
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
                PortsCalleeId::Pc98Rs232cStubWrite => {
                    self.pc98_sys.stubs.write_rs232c(portnum, value);
                }
                PortsCalleeId::Pc98FdcWrite => {
                    self.pc98_fdc.write_port(portnum, value);
                    self.pump_pc98_fdc_dma();
                }
                PortsCalleeId::Pc98Sound86Write => {
                    let action = self.pc98_sound86.write_port(
                        portnum,
                        value,
                        self.timing.cycles(),
                        self.timing.freq(),
                    );
                    self.apply_pc98_sound86_action(action);
                }
                _ => {}
            };
        }
    }

    pub fn tick_blaster(&mut self) {
        self.sync_blaster_dma_mask();
        let active_dmachan = self.blaster.active_dmachan();
        let dma16bit = active_dmachan == self.blaster.dma16chan() && self.blaster.dma16bit();
        if self.i8237.can_transfer(active_dmachan) {
            let dma_loops = if self.blaster.stereo() { 2 } else { 1 };
            for _ in 0..dma_loops {
                self.perform_blaster_dma_step(active_dmachan, dma16bit, None);
                if !self.i8237.can_transfer(active_dmachan) {
                    break;
                }
            }
        }
        self.flush_dma_events_to_blaster();
        let tick_res = self.blaster.tick();
        self.i8237
            .set_dreq(active_dmachan, tick_res.dma_dreq_active);
        self.apply_blaster_timer_and_irq(&tick_res);
    }

    pub fn write_port_u16(&mut self, portnum: u16, value: u16) {
        if self.is_pc98() {
            if (portnum & 0xFFF1) == 0x04A0 {
                self.pc98_video.write_egc_port_u16(portnum, value);
                return;
            }
            self.write_port_u8(portnum, value as u8);
            self.write_port_u8(portnum.wrapping_add(1), (value >> 8) as u8);
            return;
        }
        let portnum = portnum & 0x0FFF;
        if portnum == POST_PORT {
            self.post_code = value as u8;
            self.write_port_u8(portnum + 1, (value >> 8) as u8);
            return;
        }
        self.write_port_u8(portnum, value as u8);
        self.write_port_u8(portnum + 1, (value >> 8) as u8);
    }

    pub fn pc98_kbd_tick(&mut self) {
        let res = self.pc98_kbd.tick();
        if res.raise_irq1 {
            self.pic_pc98.doirq(1);
        }
        if !res.keep_timer {
            if let Some(id) = self.pc98_kbd_timer_id {
                self.timing.disable_timer(id);
            }
        }
    }

    pub fn pc98_opna_timer_a_tick(&mut self) {
        let action = self
            .pc98_sound86
            .on_timer_a(self.timing.cycles(), self.timing.freq());
        self.apply_pc98_sound86_action(action);
    }

    pub fn pc98_opna_timer_b_tick(&mut self) {
        let action = self
            .pc98_sound86
            .on_timer_b(self.timing.cycles(), self.timing.freq());
        self.apply_pc98_sound86_action(action);
    }

    pub fn pc98_pcm86_irq_tick(&mut self) {
        let action = self
            .pc98_sound86
            .on_pcm86_irq_timer(self.timing.cycles(), self.timing.freq());
        self.apply_pc98_sound86_action(action);
    }

    pub fn pc98_key_event(&mut self, scan_code: u8, pressed: bool) {
        let action = self.pc98_kbd.key_event(scan_code, pressed);
        self.apply_pc98_kbd_action(action);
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
            self.pic_pc98.clear_irq(irq);
        }
        if let Some(irq) = action.raise_irq {
            self.pic_pc98.doirq(irq);
        }
    }

    fn sync_pc98_fdc_dreq_and_irq(&mut self) {
        let ch = self.pc98_fdc.active_dma_channel();
        let other = if ch == 2 { 3 } else { 2 };
        self.i8237.set_dreq(other, false);
        self.i8237.set_dreq(ch, self.pc98_fdc.dma_ready());

        if self.pc98_fdc.take_irq_schedule().is_some() {
            if let Some(id) = self.pc98_fdc_timer_id {
                self.timing.update_interval(id, PC98_FDC_INT_DELAY_CYCLES);
                self.timing.enable_timer(id);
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
            match mode {
                0x00 => {
                    // Verify
                    let _ = self.pc98_fdc.dma_read_byte();
                }
                0x04 => {
                    // Write to memory (FDC -> RAM)
                    let byte = self.pc98_fdc.dma_read_byte();
                    self.write8(addr, byte);
                }
                _ => {
                    // Read from memory (RAM -> FDC)
                    let byte = self.read8(addr);
                    self.pc98_fdc.dma_write_byte(byte);
                }
            }
            transferred += 1;
        }
        self.sync_pc98_fdc_dreq_and_irq();
    }

    fn i8237_set_dreq(&mut self, ch: u8, active: bool) {
        self.i8237.set_dreq(ch, active);
    }

    fn sync_blaster_dma_mask(&mut self) {
        let dma8 = self.blaster.dmachan();
        self.blaster
            .set_dma_masked(dma8, self.i8237.is_channel_masked(dma8));
        let dma16 = self.blaster.dma16chan();
        if dma16 != 0 {
            self.blaster
                .set_dma_masked(dma16, self.i8237.is_channel_masked(dma16));
        }
    }

    fn scancode(&mut self) -> u8 {
        let code = self.scancode;
        if self.port_60_has_new_data {
            self.port_60_has_new_data = false;
            self.pending_key_was_read = true;
            self.pic8259.clear_irq(1);
            self.last_key_read_cycle = self.timing.cycles();
        }
        code
    }

    fn init_pc98(&mut self, config: &MachineConfig) {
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

        self.mem_map.init_pc98(bios_data, itf_data);

        // 2. Allocation of a provisional 640x400 black frame buffer (Connecting rendering/drawing to TVRAM via P4).
        self.pc98_video.reset(&config.pc98.dipsw);
        if let Some(font_data) = config.pc98.font_data.as_deref() {
            self.pc98_video.load_font(font_data);
        }

        self.pic_pc98.init();
        self.pit8253.init_pc98(&mut self.timing);
        self.i8237.init_pc98();
        self.sysport_pc98.reset();
        self.printer_pc98.reset();
        self.upd4990.reset();
        self.pc98_sys.reset(config.pc98.dipsw);
        self.pc98_kbd.reset();
        self.pcspeaker = PcSpeaker::new();
        self.pcspeaker
            .set_volume(Self::pc98_beep_volume(self.pc98_sys.dipsw.beep_vol));
        self.pcspeaker.select_gate(PC_SPEAKER_USE_TIMER2);
        self.pcspeaker.set_gate_state(PC_SPEAKER_GATE_TIMER2, 1);
        self.pcspeaker.reset_muted();
        self.pcspeaker.set_output_filter_enabled(true);
        if let Some(ref img) = config.pc98.fd0_data {
            self.pc98_fdc
                .insert_disk(0, img.data.clone(), img.path.clone())
                .expect("Failed to mount PC-98 fd0 image");
        }
        if let Some(ref img) = config.pc98.fd1_data {
            self.pc98_fdc
                .insert_disk(1, img.data.clone(), img.path.clone())
                .expect("Failed to mount PC-98 fd1 image");
        }
        let vsync_timer = Timer {
            interval: 564,
            previous: 0,
            callee_id: TimerCalleeId::Pc98Vsync,
            enabled: true,
            hz: 0,
        };
        let vsync_id = self.timing.add_timer(vsync_timer);
        self.timing
            .update_interval_freq(vsync_id, PC98_VSYNC_TICK_HZ);
        let fdc_timer = Timer {
            interval: 1000,
            previous: 0,
            callee_id: TimerCalleeId::Pc98FdcInt,
            enabled: false,
            hz: 0,
        };
        let fdc_timer_id = self.timing.add_timer(fdc_timer);
        self.timing
            .update_interval(fdc_timer_id, PC98_FDC_INT_DELAY_CYCLES);
        self.pc98_fdc_timer_id = Some(fdc_timer_id);
        let kbd_timer = Timer {
            interval: 1920,
            previous: 0,
            callee_id: TimerCalleeId::Pc98Kbd,
            enabled: false,
            hz: 0,
        };
        let kbd_timer_id = self.timing.add_timer(kbd_timer);
        self.timing
            .update_interval_freq(kbd_timer_id, PC98_KBD_XFER_HZ);
        self.pc98_kbd_timer_id = Some(kbd_timer_id);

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
        self.ports.enable_pc98_dipsw();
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

        // --- PC-98 Video (P4/P7: GDC + GRCG + CRTC + CG-ROM + Palette) ---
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
        // --- PC-98 Keyboard (P6: 8251A at 0x41/0x43, IRQ1) ---
        self.ports.register_ports(
            Pc98Keyboard::PC98_PORTS,
            Some(PortsCalleeId::Pc98KbdRead),
            Some(PortsCalleeId::Pc98KbdWrite),
        );
        // --- RS-232C Minimal Stub (out of scope) ---
        self.ports.register_ports(
            Pc98P3Stubs::RS232C_STUB_PORTS,
            Some(PortsCalleeId::Pc98Rs232cStubRead),
            Some(PortsCalleeId::Pc98Rs232cStubWrite),
        );
        self.ports.register_ports(
            Pc98Fdc::PC98_PORTS,
            Some(PortsCalleeId::Pc98FdcRead),
            Some(PortsCalleeId::Pc98FdcWrite),
        );
        // --- PC-9801-86 Sound Board (P9: YM2608 OPNA + 86PCM + Sound ROM) ---
        self.pc98_sound86_enabled = config.pc98.enable_sound86;
        if self.pc98_sound86_enabled {
            if let Some(sound_rom) = config.pc98.sound_data.as_deref() {
                self.mem_map.set_pc98_sound_rom(sound_rom);
            } else {
                self.mem_map.set_pc98_default_sound_rom();
            }
            self.pc98_sound86.reset(
                config.pc98.sound86_adpcm,
                config.pc98.sound86_irq,
                &config.pc98.rhythm_wavs,
                self.timing.freq(),
            );
            let opna_ta_id = self.timing.add_timer(Timer {
                interval: 1000,
                previous: 0,
                callee_id: TimerCalleeId::Pc98OpnaTimerA,
                enabled: false,
                hz: 0,
            });
            let opna_tb_id = self.timing.add_timer(Timer {
                interval: 1000,
                previous: 0,
                callee_id: TimerCalleeId::Pc98OpnaTimerB,
                enabled: false,
                hz: 0,
            });
            let pcm86_id = self.timing.add_timer(Timer {
                interval: 1000,
                previous: 0,
                callee_id: TimerCalleeId::Pc98Pcm86Irq,
                enabled: false,
                hz: 0,
            });
            self.pc98_opna_timer_a_id = Some(opna_ta_id);
            self.pc98_opna_timer_b_id = Some(opna_tb_id);
            self.pc98_pcm86_timer_id = Some(pcm86_id);

            self.ports.register_ports(
                Pc98Sound86::OPNA_PORTS,
                Some(PortsCalleeId::Pc98Sound86Read),
                Some(PortsCalleeId::Pc98Sound86Write),
            );
            self.ports.register_ports(
                Pc98Sound86::PCM86_PORTS,
                Some(PortsCalleeId::Pc98Sound86Read),
                Some(PortsCalleeId::Pc98Sound86Write),
            );
        } else {
            self.pc98_opna_timer_a_id = None;
            self.pc98_opna_timer_b_id = None;
            self.pc98_pcm86_timer_id = None;
        }
    }

    fn init_generic_xt(&mut self, config: &MachineConfig) {
        {
            let timing = &mut self.timing;

            let (rp, wp) = Self::post_port_ranges();
            self.ports.register_ranges(rp, Some(wp));

            self.pic8259.init();
            let (rp, wp) = Pic8259A::port_ranges();
            self.ports.register_ranges(rp, Some(wp));

            self.pit8253.init(timing);
            let (rp, wp) = Pit8253::port_ranges();
            self.ports.register_ranges(rp, Some(wp));

            self.i8237.init();
            for (rp, wp) in I8237A::port_ranges() {
                self.ports.register_ranges(rp, Some(wp));
            }

            self.i8255.init(timing);
            let (rp, wp) = I8255::port_ranges();
            self.ports.register_ranges(rp, Some(wp));

            //check machine HW flags and init devices accordingly
            if config.attributes.contains(&MachineAttribute::HasBlaster) {
                let sb_cfg = &config.sound_blaster;
                let sb_base = sb_cfg.base_port;
                let mpu_base = sb_cfg.mpu_base_port;
                self.blaster.init(
                    timing,
                    sb_cfg.dma,
                    sb_cfg.dma16,
                    sb_cfg.irq,
                    Some(sb_base),
                    Some(mpu_base),
                    true,
                    true,
                );

                let ((rp1, wp1), (rp2, wp2)) = SbDevice::dsp_port_ranges(sb_base);
                self.ports.register_ranges(rp1, Some(wp1));
                self.ports.register_ranges(rp2, Some(wp2));

                let (rp1, wp1) = Opl3::adlib_port_ranges();
                self.ports.register_ranges(rp1, Some(wp1));
                let ((rp2, wp2), (rp3, wp3)) = Opl3::sb_port_ranges(sb_base);
                self.ports.register_ranges(rp2, Some(wp2));
                self.ports.register_ranges(rp3, Some(wp3));

                let (rp, wp) = SbDevice::mpu_port_ranges(mpu_base);
                self.ports.register_ranges(rp, Some(wp));
            } else if config.attributes.contains(&MachineAttribute::HasOpl) {
                // Adlib-only: DSP disabled, OPL enabled.
                self.blaster.init(timing, 0, 0, 0, None, None, true, false);
                let (rp, wp) = Opl3::adlib_port_ranges();
                self.ports.register_ranges(rp, Some(wp));
            } else {
                // PC Speaker-only
                self.blaster.init(timing, 0, 0, 0, None, None, false, false);
            }
            if config.attributes.contains(&MachineAttribute::HasRtc) {
                let read8_pair = rtc_init();
                self.ports.register_ranges(read8_pair, None);
            }
        }
        let mut has_mouse = false;
        if config.attributes.contains(&MachineAttribute::HasMouseUart0) {
            self.init_mouse_uart(true, 0, 4, 0x3F8);
            has_mouse = true;
        } else {
            self.init_mouse_uart(false, 0, 4, 0x3F8);
        }
        if !has_mouse && config.attributes.contains(&MachineAttribute::HasMouseUart1) {
            self.init_mouse_uart(true, 1, 3, 0x2F8);
        } else {
            self.init_mouse_uart(false, 1, 3, 0x2F8);
        }

        let timing = &mut self.timing;
        self.vga.init(timing);
        let (rp, wp) = Vga::port_ranges();
        self.ports.register_ranges(rp, Some(wp));
        for mem_config in config.mem_configs.iter() {
            match mem_config.memtype {
                MemoryType::VideoRam => {
                    self.mem_map
                        .register_vram_range(mem_config.start, mem_config.size);
                }
                MemoryType::VideoRom => {
                    if let Some(ref buf) = mem_config.data {
                        if buf.len() == mem_config.size as usize {
                            self.mem_map.register_memory(buf, mem_config.start, true);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn init_mouse_uart(&mut self, has_mouse: bool, mouse_uart_idx: usize, irq: u8, port_base: u16) {
        if !has_mouse {
            self.uart[mouse_uart_idx].init(irq, false);
            let (rp, wp) = Uart::port_ranges(port_base);
            self.ports.register_ranges(rp, Some(wp));
            return;
        }

        let interval = {
            let bits_per_byte = 10.0; // 1 start + 8 data + 1 stop (default LCR)
            (MOUSE_BAUDRATE as f64 / bits_per_byte) as u64
        };
        self.uart[mouse_uart_idx].init(irq, true);
        let (rp, wp) = Uart::port_ranges(port_base);
        self.ports.register_ranges(rp, Some(wp));

        let bits_per_byte = 10.0;
        let divisor = self.uart[mouse_uart_idx].divisor().max(1);
        let baudrate = INS8250_BASE_CLOCK / (16 * divisor as u32);
        let hz = baudrate as f64 / bits_per_byte;
        let period_cycles = (self.timing.freq() as f64 / hz) as u64;
        self.uart[mouse_uart_idx].set_receive_period(period_cycles);

        self.mouse.init(mouse_uart_idx);
        let timer = Timer {
            interval,
            previous: 0,
            callee_id: TimerCalleeId::Mouse,
            enabled: true,
            hz: 0,
        };
        let timer_id = Some(self.timing.add_timer(timer));
        self.mouse_timer_id = timer_id;
    }

    fn segment_base(x: u16) -> u32 {
        (x as u32) << 4
    }

    fn post_port_ranges() -> (PortsPair, PortsPair) {
        let start: u16 = POST_PORT;
        let range = start..start + 1;
        let read8_pair: PortsPair = (range.clone(), PortsCalleeId::PostRead);
        let write8_pair: PortsPair = (range, PortsCalleeId::PostWrite);
        (read8_pair, write8_pair)
    }

    fn accumulate_pit_elapsed_samples(&mut self, cpu_cycles: u64) {
        let cpu_freq = self.timing.freq();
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

    fn apply_blaster_timer_and_irq(&mut self, res: &BlasterResponse) {
        if res.do_irq {
            self.pic8259.doirq(res.irq);
        }
        if let Some(t_req) = res.timer_request {
            if t_req.enabled {
                self.timing.enable_timer(t_req.id);
            } else {
                self.timing.disable_timer(t_req.id);
            }
        }
    }

    fn flush_dma_events_to_blaster(&mut self) {
        let events = self.i8237.drain_events();
        for ev in events {
            self.blaster.handle_dma_event(ev);
        }
    }

    fn perform_blaster_dma_step(
        &mut self,
        active_dmachan: u8,
        is_16bit: bool,
        override_write_value: Option<u16>,
    ) {
        let (addr, is_last) = self.i8237.next_address(active_dmachan);
        let dack_res = if is_16bit {
            if self.blaster.dma_direction() == DmaDirection::SbToMemory {
                if let Some(val) = override_write_value {
                    self.write16(addr, val);
                    self.blaster.dack16_w(0, is_last)
                } else {
                    let res = self.blaster.dack16_w(0, is_last);
                    if let Some(val) = res.dma_write_value {
                        self.write16(addr, val);
                    }
                    res
                }
            } else {
                let raw = self.read16(addr);
                self.blaster.dack16_w(raw, is_last)
            }
        } else if self.blaster.dma_direction() == DmaDirection::SbToMemory {
            if let Some(val) = override_write_value {
                self.write8(addr, val as u8);
                self.blaster.dack_w(0, is_last)
            } else {
                let res = self.blaster.dack_w(0, is_last);
                if let Some(val) = res.dma_write_value {
                    self.write8(addr, val as u8);
                }
                res
            }
        } else {
            let raw = self.read8(addr);
            self.blaster.dack_w(raw, is_last)
        };
        self.i8237
            .set_dreq(active_dmachan, dack_res.dma_dreq_active);
        self.apply_blaster_timer_and_irq(&dack_res);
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
}

#[cfg(debug_assertions)]
#[allow(unused)]
impl DataBus {
    pub fn post_code(&self) -> u8 {
        self.post_code
    }

    pub fn dump_memory(&self) -> &[u8] {
        self.mem_map.dump_memory()
    }
}
