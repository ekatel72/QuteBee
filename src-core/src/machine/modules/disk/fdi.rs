// SPDX-License-Identifier: GPL-2.0-or-later
//
// PC-9801 Floppy Disk Image loader/writer supporting D88, Anex86 FDI, and Raw images.
// Behavior referenced from NP2 (`fdd/fdd_d88.c`, `fdd/fdd_xdf.c`).

use crate::types::generate_temp_path_in;
use anyhow::{bail, Context, Result};
use std::fs;
use std::path::{Path, PathBuf};

const D88_HEADER_MIN: usize = 0x2B0; // 32B header + 164 * 4B track table
const D88_MAX_TRACKS: usize = 164;
const D88_SEC_HEADER_SIZE: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskMediaType {
    Disk2D = 0x00,
    Disk2DD = 0x10,
    Disk2HD = 0x20,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SectorId {
    pub c: u8,
    pub h: u8,
    pub r: u8,
    pub n: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FddError {
    NotReady,
    MediaMismatch,
    WriteProtected,
    SectorNotFound,
    IoError,
}

#[derive(Debug, Clone)]
struct D88SectorEntry {
    c: u8,
    h: u8,
    r: u8,
    n: u8,
    density: u8, // 0x00=MFM, 0x40=FM
    deleted: u8,
    status: u8,
    data_offset: usize,
    data_size: usize,
}

#[derive(Debug, Clone)]
enum ImageFormat {
    Flat {
        header_size: usize,
        cylinders: u8,
        surfaces: u8,
        sectors_per_track: u8,
        sector_size: usize,
        n: u8,
    },
    D88 {
        tracks: Vec<Vec<D88SectorEntry>>, // len = 164
    },
}

#[derive(Debug, Clone)]
pub struct FloppyDiskImage {
    data: Vec<u8>,
    path: Option<PathBuf>,
    media_type: DiskMediaType,
    write_protected: bool,
    dirty: bool,
    format: ImageFormat,
}

impl FloppyDiskImage {
    pub fn from_bytes(data: Vec<u8>, path: Option<PathBuf>) -> Result<Self> {
        if let Some(img) = Self::try_parse_fdi(&data, path.clone()) {
            return Ok(img);
        }
        if let Some(img) = Self::try_parse_d88(&data, path.clone()) {
            return Ok(img);
        }
        if let Some(img) = Self::try_parse_raw(&data, path.clone()) {
            return Ok(img);
        }
        bail!(
            "Unsupported PC-98 floppy image format (size={} bytes, path={:?})",
            data.len(),
            path
        );
    }

    fn try_parse_fdi(data: &[u8], path: Option<PathBuf>) -> Option<Self> {
        if data.len() < 32 {
            return None;
        }
        let fdd_type = u32::from_le_bytes(data[4..8].try_into().ok()?);
        let header_size = u32::from_le_bytes(data[8..12].try_into().ok()?) as usize;
        let _fdd_size = u32::from_le_bytes(data[12..16].try_into().ok()?) as usize;
        let sector_size = u32::from_le_bytes(data[16..20].try_into().ok()?) as usize;
        let sectors = u32::from_le_bytes(data[20..24].try_into().ok()?) as usize;
        let surfaces = u32::from_le_bytes(data[24..28].try_into().ok()?) as usize;
        let cylinders = u32::from_le_bytes(data[28..32].try_into().ok()?) as usize;

        if header_size < 32
            || !sector_size.is_power_of_two()
            || !(128..=8192).contains(&sector_size)
            || sectors == 0
            || sectors >= 256
            || surfaces != 2
            || cylinders == 0
            || cylinders >= 128
        {
            return None;
        }

        let body_size = sector_size
            .checked_mul(sectors)?
            .checked_mul(surfaces)?
            .checked_mul(cylinders)?;
        if header_size.checked_add(body_size)? != data.len() {
            return None;
        }

        let media_type = match fdd_type & 0xF0 {
            0x10 | 0x70 | 0xF0 => DiskMediaType::Disk2DD,
            0x50 | 0xD0 => DiskMediaType::Disk2D,
            0x30 | 0x90 | 0xB0 => DiskMediaType::Disk2HD,
            _ => return None,
        };

        let n = (sector_size >> 7).trailing_zeros() as u8;
        Some(Self {
            data: data.to_vec(),
            path,
            media_type,
            write_protected: false,
            dirty: false,
            format: ImageFormat::Flat {
                header_size,
                cylinders: cylinders as u8,
                surfaces: surfaces as u8,
                sectors_per_track: sectors as u8,
                sector_size,
                n,
            },
        })
    }

    fn try_parse_d88(data: &[u8], path: Option<PathBuf>) -> Option<Self> {
        if data.len() < D88_HEADER_MIN {
            return None;
        }
        let write_protect = (data[0x1A] & 0x10) != 0;
        let disk_type_raw = data[0x1B];
        let media_type = match disk_type_raw & 0xF0 {
            0x00 => DiskMediaType::Disk2D,
            0x10 => DiskMediaType::Disk2DD,
            0x20 | 0x30 => DiskMediaType::Disk2HD,
            _ => return None,
        };
        let declared_size = u32::from_le_bytes(data[0x1C..0x20].try_into().ok()?) as usize;
        if declared_size < D88_HEADER_MIN || declared_size > data.len() {
            return None;
        }

        let mut track_offsets = [0usize; D88_MAX_TRACKS];
        for (i, slot) in track_offsets.iter_mut().enumerate() {
            let off = 0x20 + i * 4;
            let ptr = u32::from_le_bytes(data[off..off + 4].try_into().ok()?) as usize;
            if ptr != 0 && (ptr < 0x20 || ptr >= declared_size) {
                return None;
            }
            *slot = ptr;
        }

        let mut tracks = vec![Vec::new(); D88_MAX_TRACKS];
        for t in 0..D88_MAX_TRACKS {
            let start = track_offsets[t];
            if start == 0 {
                continue;
            }
            let mut end = declared_size;
            for &other in &track_offsets {
                if other > start && other < end {
                    end = other;
                }
            }

            let mut pos = start;
            let mut sec_idx = 0usize;
            while pos + D88_SEC_HEADER_SIZE <= end && sec_idx < 64 {
                let c = data[pos];
                let h = data[pos + 1];
                let r = data[pos + 2];
                let n = data[pos + 3];
                let num_sectors = u16::from_le_bytes([data[pos + 4], data[pos + 5]]) as usize;
                let density = data[pos + 6];
                let deleted = data[pos + 7];
                let status = data[pos + 8];
                let data_size = u16::from_le_bytes([data[pos + 14], data[pos + 15]]) as usize;
                let data_offset = pos + D88_SEC_HEADER_SIZE;
                if data_offset + data_size > end {
                    break;
                }
                tracks[t].push(D88SectorEntry {
                    c,
                    h,
                    r,
                    n,
                    density,
                    deleted,
                    status,
                    data_offset,
                    data_size,
                });
                pos = data_offset + data_size;
                sec_idx += 1;
                if num_sectors > 0 && sec_idx >= num_sectors {
                    break;
                }
            }
        }

        Some(Self {
            data: data.to_vec(),
            path,
            media_type,
            write_protected: write_protect,
            dirty: false,
            format: ImageFormat::D88 { tracks },
        })
    }

    fn try_parse_raw(data: &[u8], path: Option<PathBuf>) -> Option<Self> {
        let (cylinders, sectors, sector_size, n, media_type) = match data.len() {
            1_261_568 => (77u8, 8u8, 1024usize, 3u8, DiskMediaType::Disk2HD), // 1.25MB 2HD
            1_228_800 => (80, 15, 512, 2, DiskMediaType::Disk2HD),            // 1.2MB 2HD
            1_474_560 => (80, 18, 512, 2, DiskMediaType::Disk2HD),            // 1.44MB 2HD
            655_360 => (80, 8, 512, 2, DiskMediaType::Disk2DD),               // 640KB 2DD
            737_280 => (80, 9, 512, 2, DiskMediaType::Disk2DD),               // 720KB 2DD
            327_680 => (40, 8, 512, 2, DiskMediaType::Disk2D),                // 320KB 2D
            _ => return None,
        };
        Some(Self {
            data: data.to_vec(),
            path,
            media_type,
            write_protected: false,
            dirty: false,
            format: ImageFormat::Flat {
                header_size: 0,
                cylinders,
                surfaces: 2,
                sectors_per_track: sectors,
                sector_size,
                n,
            },
        })
    }

    pub fn media_type(&self) -> DiskMediaType {
        self.media_type
    }

    pub fn is_write_protected(&self) -> bool {
        self.write_protected
    }

    pub fn set_write_protected(&mut self, protected: bool) {
        self.write_protected = protected;
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn media_matches(&self, ctrl_media: DiskMediaType) -> bool {
        match self.media_type {
            DiskMediaType::Disk2HD => ctrl_media == DiskMediaType::Disk2HD,
            DiskMediaType::Disk2DD | DiskMediaType::Disk2D => ctrl_media == DiskMediaType::Disk2DD,
        }
    }

    fn d88_track_index(&self, cyl: u8, head: u8) -> Option<usize> {
        let mut track = ((cyl as usize) << 1) | ((head as usize) & 1);
        if self.media_type == DiskMediaType::Disk2D {
            if (track & 2) != 0 {
                return None;
            }
            track = ((track >> 1) & !1) | (track & 1);
        }
        if track < D88_MAX_TRACKS {
            Some(track)
        } else {
            None
        }
    }

    pub fn seek_check(&self, cyl: u8, ctrl_media: DiskMediaType) -> bool {
        if !self.media_matches(ctrl_media) {
            return false;
        }
        match &self.format {
            ImageFormat::Flat { cylinders, .. } => cyl < *cylinders,
            ImageFormat::D88 { .. } => self.d88_track_index(cyl, 0).is_some(),
        }
    }

    pub fn sector_exists(
        &self,
        cyl: u8,
        head: u8,
        id: SectorId,
        ctrl_media: DiskMediaType,
    ) -> bool {
        if !self.media_matches(ctrl_media) {
            return false;
        }
        match &self.format {
            ImageFormat::Flat {
                cylinders,
                sectors_per_track,
                n,
                ..
            } => cyl < *cylinders && id.r >= 1 && id.r <= *sectors_per_track && id.n == *n,
            ImageFormat::D88 { tracks } => {
                let Some(tidx) = self.d88_track_index(cyl, head) else {
                    return false;
                };
                tracks[tidx]
                    .iter()
                    .any(|s| s.c == id.c && s.h == id.h && s.r == id.r && s.n == id.n)
            }
        }
    }

    pub fn read_sector(
        &self,
        cyl: u8,
        head: u8,
        id: SectorId,
        mfm: bool,
        ctrl_media: DiskMediaType,
        out: &mut [u8],
    ) -> std::result::Result<usize, FddError> {
        if !self.media_matches(ctrl_media) {
            return Err(FddError::MediaMismatch);
        }
        match &self.format {
            ImageFormat::Flat {
                header_size,
                cylinders,
                surfaces,
                sectors_per_track,
                sector_size,
                n,
            } => {
                if !mfm || cyl >= *cylinders || head >= *surfaces {
                    return Err(FddError::SectorNotFound);
                }
                if id.r == 0 || id.r > *sectors_per_track || id.n != *n {
                    return Err(FddError::SectorNotFound);
                }
                let lba = (((cyl as usize) * (*surfaces as usize)) + (head as usize))
                    * (*sectors_per_track as usize)
                    + (id.r as usize - 1);
                let off = *header_size + lba * *sector_size;
                if off + *sector_size > self.data.len() || *sector_size > out.len() {
                    return Err(FddError::IoError);
                }
                out[..*sector_size].copy_from_slice(&self.data[off..off + *sector_size]);
                Ok(*sector_size)
            }
            ImageFormat::D88 { tracks } => {
                let tidx = self
                    .d88_track_index(cyl, head)
                    .ok_or(FddError::SectorNotFound)?;
                let sec = tracks[tidx]
                    .iter()
                    .find(|s| {
                        let sec_is_fm = (s.density & 0x40) != 0;
                        let density_ok = sec_is_fm != mfm;
                        s.c == id.c && s.h == id.h && s.r == id.r && s.n == id.n && density_ok
                    })
                    .ok_or(FddError::SectorNotFound)?;
                let req_size = 128usize << (id.n.min(7));
                if req_size > out.len() {
                    return Err(FddError::IoError);
                }
                let copy_len = req_size.min(sec.data_size);
                out[..copy_len]
                    .copy_from_slice(&self.data[sec.data_offset..sec.data_offset + copy_len]);
                if copy_len < req_size {
                    out[copy_len..req_size].fill(0);
                }
                let _ = (sec.deleted, sec.status);
                Ok(req_size)
            }
        }
    }

    pub fn write_sector(
        &mut self,
        cyl: u8,
        head: u8,
        id: SectorId,
        mfm: bool,
        ctrl_media: DiskMediaType,
        src: &[u8],
    ) -> std::result::Result<(), FddError> {
        if self.write_protected {
            return Err(FddError::WriteProtected);
        }
        if !self.media_matches(ctrl_media) {
            return Err(FddError::MediaMismatch);
        }
        match &self.format {
            ImageFormat::Flat {
                header_size,
                cylinders,
                surfaces,
                sectors_per_track,
                sector_size,
                n,
            } => {
                if !mfm || cyl >= *cylinders || head >= *surfaces {
                    return Err(FddError::SectorNotFound);
                }
                if id.r == 0 || id.r > *sectors_per_track || id.n != *n {
                    return Err(FddError::SectorNotFound);
                }
                let lba = (((cyl as usize) * (*surfaces as usize)) + (head as usize))
                    * (*sectors_per_track as usize)
                    + (id.r as usize - 1);
                let off = *header_size + lba * *sector_size;
                if off + *sector_size > self.data.len() || src.len() < *sector_size {
                    return Err(FddError::IoError);
                }
                self.data[off..off + *sector_size].copy_from_slice(&src[..*sector_size]);
                self.dirty = true;
                Ok(())
            }
            ImageFormat::D88 { tracks } => {
                let tidx = self
                    .d88_track_index(cyl, head)
                    .ok_or(FddError::SectorNotFound)?;
                let (data_offset, data_size) = tracks[tidx]
                    .iter()
                    .find(|s| {
                        let sec_is_fm = (s.density & 0x40) != 0;
                        let density_ok = sec_is_fm != mfm;
                        s.c == id.c && s.h == id.h && s.r == id.r && s.n == id.n && density_ok
                    })
                    .map(|s| (s.data_offset, s.data_size))
                    .ok_or(FddError::SectorNotFound)?;
                let req_size = 128usize << (id.n.min(7));
                let copy_len = req_size.min(data_size).min(src.len());
                self.data[data_offset..data_offset + copy_len].copy_from_slice(&src[..copy_len]);
                self.dirty = true;
                Ok(())
            }
        }
    }

    pub fn read_id(
        &self,
        cyl: u8,
        head: u8,
        index: usize,
        mfm: bool,
        ctrl_media: DiskMediaType,
    ) -> std::result::Result<(SectorId, usize), FddError> {
        if !self.media_matches(ctrl_media) {
            return Err(FddError::MediaMismatch);
        }
        match &self.format {
            ImageFormat::Flat {
                cylinders,
                surfaces,
                sectors_per_track,
                n,
                ..
            } => {
                if !mfm || cyl >= *cylinders || head >= *surfaces || *sectors_per_track == 0 {
                    return Err(FddError::SectorNotFound);
                }
                let total = *sectors_per_track as usize;
                let r = ((index % total) + 1) as u8;
                Ok((
                    SectorId {
                        c: cyl,
                        h: head,
                        r,
                        n: *n,
                    },
                    total,
                ))
            }
            ImageFormat::D88 { tracks } => {
                let tidx = self
                    .d88_track_index(cyl, head)
                    .ok_or(FddError::SectorNotFound)?;
                let matching: Vec<&D88SectorEntry> = tracks[tidx]
                    .iter()
                    .filter(|s| ((s.density & 0x40) != 0) != mfm)
                    .collect();
                if matching.is_empty() {
                    return Err(FddError::SectorNotFound);
                }
                let sec = matching[index % matching.len()];
                Ok((
                    SectorId {
                        c: sec.c,
                        h: sec.h,
                        r: sec.r,
                        n: sec.n,
                    },
                    matching.len(),
                ))
            }
        }
    }

    pub fn format_sector(
        &mut self,
        cyl: u8,
        head: u8,
        id: SectorId,
        fill_byte: u8,
        mfm: bool,
        ctrl_media: DiskMediaType,
    ) -> std::result::Result<(), FddError> {
        let size = 128usize << (id.n.min(7));
        let buf = vec![fill_byte; size];
        self.write_sector(cyl, head, id, mfm, ctrl_media, &buf)
    }

    pub fn flush_to_disk(&mut self) -> Result<()> {
        if !self.dirty {
            return Ok(());
        }
        let Some(ref path) = self.path else {
            return Ok(());
        };
        let parent = path.parent().unwrap_or_else(|| std::path::Path::new("."));
        let tmp = generate_temp_path_in(parent, "fdd");
        fs::write(&tmp, &self.data)
            .with_context(|| format!("Failed to write temp FDD image: {}", tmp.display()))?;
        fs::rename(&tmp, path).with_context(|| {
            let _ = fs::remove_file(&tmp);
            format!("Failed to replace FDD image: {}", path.display())
        })?;
        self.dirty = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn make_synthetic_fdi_2hd() -> Vec<u8> {
        let mut buf = vec![0u8; 4096 + 77 * 2 * 8 * 1024];
        buf[4..8].copy_from_slice(&0x90u32.to_le_bytes());
        buf[8..12].copy_from_slice(&4096u32.to_le_bytes());
        buf[12..16].copy_from_slice(&(77 * 2 * 8 * 1024u32).to_le_bytes());
        buf[16..20].copy_from_slice(&1024u32.to_le_bytes());
        buf[20..24].copy_from_slice(&8u32.to_le_bytes());
        buf[24..28].copy_from_slice(&2u32.to_le_bytes());
        buf[28..32].copy_from_slice(&77u32.to_le_bytes());
        buf[4096] = 0xEB;
        buf[4097] = 0x1C;
        buf
    }

    #[test]
    fn synthetic_fdi_read_write_and_media_check() {
        let mut img = FloppyDiskImage::from_bytes(make_synthetic_fdi_2hd(), None).unwrap();
        assert_eq!(img.media_type(), DiskMediaType::Disk2HD);

        let mut sec = [0u8; 1024];
        let id = SectorId {
            c: 0,
            h: 0,
            r: 1,
            n: 3,
        };
        let len = img
            .read_sector(0, 0, id, true, DiskMediaType::Disk2HD, &mut sec)
            .unwrap();
        assert_eq!(len, 1024);
        assert_eq!(&sec[0..2], &[0xEB, 0x1C]);

        assert_eq!(
            img.read_sector(0, 0, id, true, DiskMediaType::Disk2DD, &mut sec),
            Err(FddError::MediaMismatch)
        );

        sec[0] = 0x90;
        img.write_sector(0, 0, id, true, DiskMediaType::Disk2HD, &sec)
            .unwrap();
        let mut verify = [0u8; 1024];
        img.read_sector(0, 0, id, true, DiskMediaType::Disk2HD, &mut verify)
            .unwrap();
        assert_eq!(verify[0], 0x90);
    }

    #[test]
    fn real_msdos33_fdi_and_d88_match_ipl_sector() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../bin98/msdos33");
        let fdi_path = dir.join("dos33-1.fdi");
        let d88_path = dir.join("dos33-1.D88");
        if !fdi_path.exists() || !d88_path.exists() {
            return;
        }
        let fdi = FloppyDiskImage::from_bytes(fs::read(&fdi_path).unwrap(), None).unwrap();
        let d88 = FloppyDiskImage::from_bytes(fs::read(&d88_path).unwrap(), None).unwrap();

        let id = SectorId {
            c: 0,
            h: 0,
            r: 1,
            n: 3,
        };
        let mut b_fdi = [0u8; 1024];
        let mut b_d88 = [0u8; 1024];
        fdi.read_sector(0, 0, id, true, DiskMediaType::Disk2HD, &mut b_fdi)
            .unwrap();
        d88.read_sector(0, 0, id, true, DiskMediaType::Disk2HD, &mut b_d88)
            .unwrap();
        assert_eq!(b_fdi, b_d88);
        assert_eq!(&b_fdi[3..11], b"NEC 2.00");
    }

    #[test]
    fn write_protect_toggle_and_flush_persists_fdi_and_clears_dirty() {
        let tmp_path = generate_temp_path_in(&std::env::temp_dir(), "fdi_flush_test");
        let initial = make_synthetic_fdi_2hd();
        fs::write(&tmp_path, &initial).unwrap();

        let mut img = FloppyDiskImage::from_bytes(initial, Some(tmp_path.clone())).unwrap();
        let id = SectorId {
            c: 0,
            h: 0,
            r: 2,
            n: 3,
        };
        let payload = [0x5Au8; 1024];

        // Write protect blocks writes
        img.set_write_protected(true);
        assert_eq!(
            img.write_sector(0, 0, id, true, DiskMediaType::Disk2HD, &payload),
            Err(FddError::WriteProtected)
        );
        assert!(!img.is_dirty());

        // Unprotect, write, flush, and reload from host file
        img.set_write_protected(false);
        img.write_sector(0, 0, id, true, DiskMediaType::Disk2HD, &payload)
            .unwrap();
        assert!(img.is_dirty());

        img.flush_to_disk().unwrap();
        assert!(!img.is_dirty());

        let reloaded_bytes = fs::read(&tmp_path).unwrap();
        let _ = fs::remove_file(&tmp_path);
        let reloaded = FloppyDiskImage::from_bytes(reloaded_bytes, None).unwrap();
        let mut verify = [0u8; 1024];
        reloaded
            .read_sector(0, 0, id, true, DiskMediaType::Disk2HD, &mut verify)
            .unwrap();
        assert_eq!(verify, payload);
    }
}
