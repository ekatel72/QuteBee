use crate::machine::{
    cpu::{Cpu, REG_AH, REG_AL, REG_BL, REG_BX, REG_CH, REG_CL, REG_CS, REG_DH, REG_DL, REG_ES},
    data_bus::DataBus,
    modules::disk::bios_disk::{DiskAccessError, DiskReadRequest, SECTOR_SIZE},
};

pub(crate) fn handle_int_13h(cpu: &mut Cpu, data_bus: &mut DataBus) {
    let orig_dl = cpu.register_8(REG_DL);
    let mut cur_disk = orig_dl;
    if (cur_disk & 0x80) != 0 {
        cur_disk -= 126;
    }
    if cur_disk > 3 {
        cpu.set_cf(1);
        cpu.set_register_8(REG_AH, 1);
        return;
    }
    match cpu.register_8(REG_AH) {
        0 => {
            cpu.set_register_8(REG_AH, 0);
            cpu.set_cf(0);
        }
        1 => {
            cpu.set_register_8(REG_AH, data_bus.bios_disk_last_ah());
            cpu.set_cf(data_bus.bios_disk_last_cf());
            return;
        }
        2 => {
            if data_bus.bios_disk_inserted(cur_disk as usize) {
                let cyl =
                    (cpu.register_8(REG_CH) as u16) + (((cpu.register_8(REG_CL) as u16) >> 6) << 8);
                let sect = (cpu.register_8(REG_CL) as u16) & 63;
                let head = cpu.register_8(REG_DH) as u16;
                let sectcount = cpu.register_8(REG_AL) as u16;
                let req = DiskReadRequest {
                    drive_num: cur_disk,
                    dstseg: cpu.seg_regs(REG_ES),
                    dstoff: cpu.register_16(REG_BX),
                    cyl,
                    sect,
                    head,
                    sectcount,
                };
                match data_bus.bios_disk_read(req) {
                    Ok((data, start_addr, cur_sect)) => {
                        for (addr, val) in (start_addr..).zip(data) {
                            data_bus.write8(addr, val);
                        }
                        cpu.set_register_8(REG_AL, cur_sect as u8);
                        cpu.set_cf(0);
                        cpu.set_register_8(REG_AH, 0);
                    }
                    Err(e) => set_disk_error(cpu, e),
                }
            } else {
                cpu.set_cf(1);
                cpu.set_register_8(REG_AH, 1);
            }
        }
        3 => {
            if data_bus.bios_disk_inserted(cur_disk as usize) {
                let cyl =
                    (cpu.register_8(REG_CH) as u16) + (((cpu.register_8(REG_CL) as u16) >> 6) << 8);
                let sect = (cpu.register_8(REG_CL) as u16) & 63;
                let head = cpu.register_8(REG_DH) as u16;
                let sectcount = cpu.register_8(REG_AL) as u16;
                let start_addr =
                    ((cpu.seg_regs(REG_ES) as u32) << 4) + (cpu.register_16(REG_BX) as u32);
                let byte_len = sectcount as usize * SECTOR_SIZE as usize;
                let mut data = Vec::with_capacity(byte_len);
                for addr in (start_addr..).take(byte_len) {
                    data.push(data_bus.read8(addr));
                }
                match data_bus.bios_disk_write(data, cur_disk, cyl, sect, head) {
                    Ok(_) => {
                        cpu.set_register_8(REG_AL, sectcount as u8);
                        cpu.set_cf(0);
                        cpu.set_register_8(REG_AH, 0);
                    }
                    Err(e) => set_disk_error(cpu, e),
                }
            } else {
                cpu.set_cf(1);
                cpu.set_register_8(REG_AH, 1);
            }
        }
        4 | 5 => {
            cpu.set_cf(0);
            cpu.set_register_8(REG_AH, 0);
        }
        8 => {
            let disk = data_bus.bios_disk_disk_ref(cur_disk as usize);
            if disk.inserted {
                let max_cyl = disk.cyls.saturating_sub(1).min(1023);
                let max_head = disk.heads.saturating_sub(1);
                let max_sect = (disk.sects & 0x3F) as u8;
                cpu.set_cf(0);
                cpu.set_register_8(REG_AH, 0);
                cpu.set_register_8(REG_CH, (max_cyl & 0xFF) as u8);
                cpu.set_register_8(REG_CL, max_sect | (((max_cyl >> 8) as u8 & 0x03) << 6));
                cpu.set_register_8(REG_DH, max_head as u8);
                if cur_disk < 2 {
                    cpu.set_register_8(REG_BL, 4);
                    cpu.set_register_8(REG_DL, 2);
                } else {
                    cpu.set_register_8(REG_DL, data_bus.bios_disk_num_hdds());
                }
            } else {
                cpu.set_cf(1);
                cpu.set_register_8(REG_AH, 0xAA);
            }
        }
        _ => cpu.set_cf(1),
    }

    data_bus.set_bios_disk_last_ah(cpu.register_8(REG_AH));
    data_bus.set_bios_disk_last_cf(cpu.cf());
    if (orig_dl & 0x80) != 0 {
        data_bus.write8(0x474, cpu.register_8(REG_AH));
    }
}

pub(crate) fn handle_int_19h(cpu: &mut Cpu, data_bus: &mut DataBus) {
    let count = data_bus.bios_disk_num_hdds();
    data_bus.write8(0x475, count);
    data_bus.write8(0x07C00, 0xFB);
    data_bus.write8(0x07C01, 0xEB);
    data_bus.write8(0x07C02, 0xFE);

    let boot_dl = data_bus.bios_disk_boot_drive() as u8;
    cpu.set_register_8(REG_DL, boot_dl);
    let drive_num = if (boot_dl & 0x80) != 0 {
        boot_dl - 126
    } else {
        boot_dl
    };

    let req = DiskReadRequest {
        drive_num,
        dstseg: 0x0000,
        dstoff: 0x7C00,
        cyl: 0,
        sect: 1,
        head: 0,
        sectcount: 1,
    };
    match data_bus.bios_disk_read(req) {
        Ok((data, start_addr, cur_sect)) => {
            for (addr, val) in (start_addr..).zip(data) {
                data_bus.write8(addr, val);
            }
            cpu.set_register_8(REG_AL, cur_sect as u8);
            cpu.set_register_8(REG_AH, 0);
            cpu.set_cf(0);
        }
        Err(e) => log::warn!("{:?}", e),
    }
    cpu.set_seg_regs(REG_CS, 0x0000);
    cpu.set_ip(0x7C00);
}

fn set_disk_error(cpu: &mut Cpu, e: DiskAccessError) {
    log::warn!("{:?}", e);
    let err_code = match e {
        DiskAccessError::NotInserted => 0x80,
        DiskAccessError::Sector0 | DiskAccessError::InvalidOffset => 0x04,
    };
    cpu.set_register_8(REG_AL, 0);
    cpu.set_cf(1);
    cpu.set_register_8(REG_AH, err_code);
}
