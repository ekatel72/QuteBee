// SPDX-License-Identifier: GPL-2.0-or-later
//
// Ported to Rust and modified from XTulator (`XTulator/modules/disk/biosdisk.c`).
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Cursor, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

use crate::types::generate_temp_path_in;

pub const SECTOR_SIZE: u16 = 512;
const NUM_DISKS: usize = 4;
const HDD_SECTORS: u16 = 63;
const HDD_HEADS: u16 = 16;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DiskAccessError {
    Sector0,
    NotInserted,
    InvalidOffset,
}

#[derive(Debug, Clone, Copy)]
pub struct DiskReadRequest {
    pub drive_num: u8,
    pub dstseg: u16,
    pub dstoff: u16,
    pub cyl: u16,
    pub sect: u16,
    pub head: u16,
    pub sectcount: u16,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum BootDrive {
    Fd0 = 0x00,
    Fd1 = 0x01,
    Hd0 = 0x80,
    Hd1 = 0x81,
}

#[derive(Debug, Clone)]
pub struct Disk {
    disk_file: Cursor<Vec<u8>>,
    pub file_size: usize,
    pub cyls: u16,
    pub sects: u16,
    pub heads: u16,
    pub inserted: bool,
    pub is_hdd: bool,
    pub original_path: Option<PathBuf>,
}

#[derive(Clone)]
pub struct BiosDisk {
    boot_drive: BootDrive,
    disks: Vec<Disk>,
    last_ah: u8,
    last_cf: u8,
}

impl Default for BiosDisk {
    fn default() -> Self {
        Self::new()
    }
}

impl BiosDisk {
    pub fn new() -> BiosDisk {
        let mut ds: Vec<Disk> = Vec::new();
        for _ in 0..NUM_DISKS {
            ds.push(Disk {
                disk_file: Cursor::new(Vec::new()),
                file_size: 0,
                cyls: 0,
                sects: 0,
                heads: 0,
                inserted: false,
                is_hdd: false,
                original_path: None,
            });
        }
        BiosDisk {
            boot_drive: BootDrive::Hd0,
            disks: ds,
            last_ah: 0,
            last_cf: 0,
        }
    }

    pub fn insert(
        &mut self,
        drive_num: usize,
        data: Vec<u8>,
        path: Option<PathBuf>,
    ) -> Result<Option<(u32, u8)>> {
        let disk = self.disks.get_mut(drive_num).unwrap();
        let mut hd_count_params: Option<(u32, u8)> = None;
        let bs = data;
        disk.inserted = true;
        disk.is_hdd = false;
        disk.file_size = bs.len();
        disk.disk_file = Cursor::new(bs);
        disk.original_path = path;

        if drive_num >= 2 {
            //it's a hard disk image
            disk.is_hdd = true;
            disk.sects = HDD_SECTORS;
            disk.heads = HDD_HEADS;

            disk.cyls = (disk.file_size as u32
                / (HDD_SECTORS as u32 * HDD_HEADS as u32 * SECTOR_SIZE as u32))
                as u16;
            let cnt = self.num_hdds();
            hd_count_params = Some((0x475, cnt));
        } else {
            //it's a floppy image
            disk.cyls = 80;
            disk.sects = 18;
            disk.heads = 2;
            match disk.file_size {
                ..=163840 => {
                    disk.cyls = 40;
                    disk.sects = 8;
                    disk.heads = 1;
                }
                163841..=368640 => {
                    disk.cyls = 40;
                    disk.sects = 9;
                }
                368641..=737280 => disk.sects = 9,
                737281..=1228800 => disk.sects = 15,
                _ => {}
            }
        }
        Ok(hd_count_params)
    }

    pub fn flush_to_disk(&self) -> Result<()> {
        for disk in &self.disks {
            if let Some(ref path) = disk.original_path {
                if !disk.inserted {
                    continue;
                }
                let data: &[u8] = disk.disk_file.get_ref();
                let dir = path.parent().unwrap_or_else(|| Path::new("."));
                let temp_path = generate_temp_path_in(dir, "tmp");
                fs::write(&temp_path, data)
                    .with_context(|| format!("Failed to write disk image: {}", path.display()))?;
                fs::rename(&temp_path, path)
                    .with_context(|| {
                        format!(
                            "Failed to replace disk image: {} (temp file: {})",
                            path.display(),
                            temp_path.display()
                        )
                    })
                    .inspect_err(|_| {
                        let _ = fs::remove_file(&temp_path);
                    })?;
            }
        }
        Ok(())
    }

    pub fn set_boot(&mut self, drive: BootDrive) {
        self.boot_drive = drive;
    }

    pub fn read(&mut self, req: DiskReadRequest) -> Result<(Vec<u8>, u32, u32), DiskAccessError> {
        let DiskReadRequest {
            drive_num,
            dstseg,
            dstoff,
            cyl,
            sect,
            head,
            sectcount,
        } = req;
        let disk = self.disks.get_mut(drive_num as usize).unwrap();
        if sect == 0 {
            return Err(DiskAccessError::Sector0);
        }
        if !disk.inserted {
            return Err(DiskAccessError::NotInserted);
        }
        let lba = ((cyl as u64) * (disk.heads as u64) + (head as u64)) * (disk.sects as u64)
            + (sect as u64)
            - 1;
        let fileoffset = lba * SECTOR_SIZE as u64;
        if fileoffset >= disk.file_size as u64 {
            return Err(DiskAccessError::InvalidOffset);
        }

        let memdest = ((dstseg as u32) << 4) + (dstoff as u32);
        let sector_size = SECTOR_SIZE as usize;
        let offset = fileoffset as usize;
        let raw = disk.disk_file.get_ref();
        let avail_sectors = raw.len().saturating_sub(offset) / sector_size;
        let cursect = avail_sectors.min(sectcount as usize);
        let byte_len = cursect * sector_size;
        let data = raw[offset..offset + byte_len].to_vec();
        disk.disk_file.set_position((offset + byte_len) as u64);
        Ok((data, memdest, cursect as u32))
    }

    pub fn write(
        &mut self,
        data: Vec<u8>,
        drive_num: u8,
        cyl: u16,
        sect: u16,
        head: u16,
    ) -> Result<(), DiskAccessError> {
        let fileoffset = {
            let disk = self.disk_ref(drive_num as usize);
            if sect == 0 {
                return Err(DiskAccessError::Sector0);
            }
            if !disk.inserted {
                return Err(DiskAccessError::NotInserted);
            }
            let lba = ((cyl as u64) * (disk.heads as u64) + (head as u64)) * (disk.sects as u64)
                + (sect as u64)
                - 1;
            let fileoffset = lba * SECTOR_SIZE as u64;
            let end_offset = fileoffset
                .checked_add(data.len() as u64)
                .ok_or(DiskAccessError::InvalidOffset)?;
            if fileoffset >= disk.file_size as u64 || end_offset > disk.file_size as u64 {
                return Err(DiskAccessError::InvalidOffset);
            }
            fileoffset
        };
        if self.disks[drive_num as usize]
            .disk_file
            .seek(SeekFrom::Start(fileoffset))
            .is_err()
        {
            panic!("Cursor::seek() failed");
        }
        if self.disks[drive_num as usize]
            .disk_file
            .write_all(data.as_slice())
            .is_err()
        {
            panic!("Cursor::write_all() failed");
        }
        Ok(())
    }

    pub fn last_ah(&self) -> u8 {
        self.last_ah
    }

    pub fn set_last_ah(&mut self, value: u8) {
        self.last_ah = value
    }

    pub fn last_cf(&self) -> u8 {
        self.last_cf
    }

    pub fn set_last_cf(&mut self, value: u8) {
        self.last_cf = value
    }

    pub fn inserted(&self, disk_idx: usize) -> bool {
        self.disks[disk_idx].inserted
    }

    pub fn disk_ref(&self, disk_idx: usize) -> &Disk {
        &self.disks[disk_idx]
    }

    pub fn boot_drive(&self) -> BootDrive {
        self.boot_drive
    }

    pub fn get_disk_data(&self, drive: usize) -> Option<Vec<u8>> {
        self.disks.get(drive).map(|disk| {
            if disk.inserted {
                disk.disk_file.clone().into_inner()
            } else {
                Vec::new()
            }
        })
    }

    pub fn num_hdds(&mut self) -> u8 {
        self.disks
            .iter()
            .filter(|&v| v.inserted && v.is_hdd)
            .count() as u8
    }
}
