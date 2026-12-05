// SPDX-License-Identifier: GPL-2.0-or-later
//
// PC-9801 SASI Hard Disk Image abstraction supporting HDI, IMG (raw), NHD, THD, and Virtual98 VHD.
// Geometry table and container headers referenced from NP2 (`fdd/sxsihdd.c`, `fdd/sxsihdd.h`).

use anyhow::{bail, Context, Result};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const SASI_SECTOR_SIZE: usize = 256;
pub const SASI_MAX_BYTES: u64 = 33 * 8 * 615 * 256; // 41,564,160 bytes (40MB SASI max)

const NHD_SIG: &[u8; 15] = b"T98HDDIMAGE.R0\0";
const VHD_SIG_PREFIX: &[u8; 5] = b"VHD1.";
const VHD_HEADER_SIZE: u64 = 0xDC; // 220 bytes (verified against Virtual98 .hdd)
const THD_HEADER_SIZE: u64 = 0x100; // 256 bytes

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SasiSpec {
    pub media_type: u8, // 0..=6 reported via port 0x82 (NRDSW=0) and INT 1Bh AH=04h
    pub label: &'static str,
    pub sectors: u8,
    pub surfaces: u8,
    pub cylinders: u16,
}

impl SasiSpec {
    pub const fn total_sectors(self) -> u32 {
        (self.sectors as u32) * (self.surfaces as u32) * (self.cylinders as u32)
    }

    pub const fn body_bytes(self) -> u64 {
        (self.total_sectors() as u64) * (SASI_SECTOR_SIZE as u64)
    }
}

/// Standard NEC PC-9801 SASI HDD geometries (matching NP2 `sasihdd[7]`).
pub const SASI_SPECS: [SasiSpec; 7] = [
    SasiSpec {
        media_type: 0,
        label: "5MB",
        sectors: 33,
        surfaces: 4,
        cylinders: 153,
    },
    SasiSpec {
        media_type: 1,
        label: "10MB",
        sectors: 33,
        surfaces: 4,
        cylinders: 310,
    },
    SasiSpec {
        media_type: 2,
        label: "15MB",
        sectors: 33,
        surfaces: 6,
        cylinders: 310,
    },
    SasiSpec {
        media_type: 3,
        label: "20MB",
        sectors: 33,
        surfaces: 8,
        cylinders: 310,
    },
    SasiSpec {
        media_type: 4,
        label: "20MB (4H)",
        sectors: 33,
        surfaces: 4,
        cylinders: 615,
    },
    SasiSpec {
        media_type: 5,
        label: "30MB",
        sectors: 33,
        surfaces: 6,
        cylinders: 615,
    },
    SasiSpec {
        media_type: 6,
        label: "40MB",
        sectors: 33,
        surfaces: 8,
        cylinders: 615,
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HddImageFormat {
    Hdi,
    Nhd,
    Thd,
    Vhd,
    RawImg,
}

impl HddImageFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Hdi => "HDI",
            Self::Nhd => "NHD",
            Self::Thd => "THD",
            Self::Vhd => "VHD",
            Self::RawImg => "IMG",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HddGeometry {
    pub format: HddImageFormat,
    pub header_size: u64,
    pub sector_size: u16,
    pub sectors: u8,
    pub surfaces: u8,
    pub cylinders: u16,
    pub total_sectors: u32,
    pub sasi_media_type: u8, // 0..=6
}

impl HddGeometry {
    pub fn capacity_mb_approx(&self) -> f64 {
        (self.total_sectors as f64 * self.sector_size as f64) / (1024.0 * 1024.0)
    }

    pub fn sasi_label(&self) -> &'static str {
        SASI_SPECS
            .get(self.sasi_media_type as usize)
            .map(|s| s.label)
            .unwrap_or("SASI")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SasiDriveStatus {
    pub mounted: bool,
    pub path: Option<PathBuf>,
    pub write_protected: bool,
    pub dirty: bool,
    pub geometry: Option<HddGeometry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HddError {
    NotReady,
    OutOfRange,
    WriteProtected,
    IoError,
}

enum HddStorage {
    File(File),
    Memory(Vec<u8>),
}

pub struct HddImage {
    storage: HddStorage,
    path: Option<PathBuf>,
    geometry: HddGeometry,
    write_protected: bool,
    dirty: bool,
}

fn find_sasi_media_type(
    sector_size: u32,
    sectors: u32,
    surfaces: u32,
    cylinders: u32,
) -> Result<u8> {
    if sector_size != SASI_SECTOR_SIZE as u32 {
        bail!(
            "Unsupported HDD sector size {sector_size}B for SASI mode \
             (SASI requires 256B/sector; 512B/sector IDE/SCSI support is reserved for a later phase)."
        );
    }
    for spec in SASI_SPECS {
        if sectors == spec.sectors as u32
            && surfaces == spec.surfaces as u32
            && cylinders == spec.cylinders as u32
        {
            return Ok(spec.media_type);
        }
    }
    let total_bytes = (cylinders as u64)
        .saturating_mul(surfaces as u64)
        .saturating_mul(sectors as u64)
        .saturating_mul(sector_size as u64);
    if total_bytes > SASI_MAX_BYTES {
        bail!(
            "HDD image size ({:.1} MB, C={cylinders} H={surfaces} S={sectors}) exceeds the \
             PC-98 SASI 40MB limit (33x8x615x256 = 41,564,160 bytes). \
             IDE/SCSI >40MB support is currently reserved.",
            total_bytes as f64 / (1024.0 * 1024.0)
        );
    }
    bail!(
        "Non-standard SASI HDD geometry (C={cylinders}, H={surfaces}, S={sectors}, {sector_size}B/sector). \
         Supported SASI capacities: 5MB, 10MB, 15MB, 20MB, 30MB, 40MB."
    );
}

fn parse_header_for_sasi(
    header: &[u8],
    file_len: u64,
    ext_lower: Option<&str>,
) -> Result<HddGeometry> {
    // 1. NHD ("T98HDDIMAGE.R0\0")
    if header.len() >= 0x11E && &header[0..15] == NHD_SIG {
        let header_size = u32::from_le_bytes(header[0x110..0x114].try_into().unwrap()) as u64;
        let cylinders = u32::from_le_bytes(header[0x114..0x118].try_into().unwrap());
        let surfaces = u16::from_le_bytes(header[0x118..0x11A].try_into().unwrap()) as u32;
        let sectors = u16::from_le_bytes(header[0x11A..0x11C].try_into().unwrap()) as u32;
        let sector_size = u16::from_le_bytes(header[0x11C..0x11E].try_into().unwrap()) as u32;
        return validate_sasi_geometry(
            HddImageFormat::Nhd,
            header_size,
            sector_size,
            sectors,
            surfaces,
            cylinders,
            file_len,
        );
    }

    // 2. Virtual98 VHD ("VHD1.")
    if header.len() >= VHD_HEADER_SIZE as usize && &header[0..5] == VHD_SIG_PREFIX {
        let sector_size = u16::from_le_bytes(header[0x8E..0x90].try_into().unwrap()) as u32;
        let sectors = header[0x90] as u32;
        let surfaces = header[0x91] as u32;
        let cylinders = u16::from_le_bytes(header[0x92..0x94].try_into().unwrap()) as u32;
        return validate_sasi_geometry(
            HddImageFormat::Vhd,
            VHD_HEADER_SIZE,
            sector_size,
            sectors,
            surfaces,
            cylinders,
            file_len,
        );
    }

    // 3. Raw SASI IMG (exact match against one of the 7 standard SASI byte sizes)
    for spec in SASI_SPECS {
        if file_len == spec.body_bytes() {
            return Ok(HddGeometry {
                format: HddImageFormat::RawImg,
                header_size: 0,
                sector_size: SASI_SECTOR_SIZE as u16,
                sectors: spec.sectors,
                surfaces: spec.surfaces,
                cylinders: spec.cylinders,
                total_sectors: spec.total_sectors(),
                sasi_media_type: spec.media_type,
            });
        }
    }

    // 4. Anex86 HDI (32B fields, typically 4096B header)
    if header.len() >= 32 {
        let header_size = u32::from_le_bytes(header[8..12].try_into().unwrap()) as u64;
        let sector_size = u32::from_le_bytes(header[16..20].try_into().unwrap());
        let sectors = u32::from_le_bytes(header[20..24].try_into().unwrap());
        let surfaces = u32::from_le_bytes(header[24..28].try_into().unwrap());
        let cylinders = u32::from_le_bytes(header[28..32].try_into().unwrap());

        let looks_like_hdi = header_size >= 32
            && header_size <= file_len
            && sector_size.is_power_of_two()
            && (256..=4096).contains(&sector_size)
            && sectors > 0
            && sectors < 256
            && surfaces > 0
            && surfaces < 256
            && cylinders > 0
            && cylinders < 65536;
        if looks_like_hdi {
            let expected_body = (cylinders as u64)
                .saturating_mul(surfaces as u64)
                .saturating_mul(sectors as u64)
                .saturating_mul(sector_size as u64);
            if header_size.saturating_add(expected_body) <= file_len {
                return validate_sasi_geometry(
                    HddImageFormat::Hdi,
                    header_size,
                    sector_size,
                    sectors,
                    surfaces,
                    cylinders,
                    file_len,
                );
            }
        }
    }

    // 5. T98 THD (256B header: u16 cylinders, fixed H=8, S=33, 256B/sector)
    if header.len() >= 2 && file_len > THD_HEADER_SIZE {
        let cylinders = u16::from_le_bytes([header[0], header[1]]) as u32;
        let expected_body = (cylinders as u64) * 8 * 33 * (SASI_SECTOR_SIZE as u64);
        if cylinders > 0
            && (THD_HEADER_SIZE + expected_body == file_len || ext_lower == Some("thd"))
        {
            return validate_sasi_geometry(
                HddImageFormat::Thd,
                THD_HEADER_SIZE,
                SASI_SECTOR_SIZE as u32,
                33,
                8,
                cylinders,
                file_len,
            );
        }
    }

    bail!(
        "Unsupported PC-98 SASI HDD image (size={file_len} bytes). \
         Supported SASI (<=40MB, 256B/sector) formats: HDI, IMG, NHD, THD, VHD."
    );
}

fn validate_sasi_geometry(
    format: HddImageFormat,
    header_size: u64,
    sector_size: u32,
    sectors: u32,
    surfaces: u32,
    cylinders: u32,
    file_len: u64,
) -> Result<HddGeometry> {
    let media_type = find_sasi_media_type(sector_size, sectors, surfaces, cylinders)?;
    let total_sectors = cylinders
        .checked_mul(surfaces)
        .and_then(|v| v.checked_mul(sectors))
        .context("HDD geometry overflow")?;
    let required_len = header_size
        .checked_add((total_sectors as u64) * (sector_size as u64))
        .context("HDD size overflow")?;
    if file_len < required_len {
        bail!(
            "Truncated {} HDD image: expected at least {required_len} bytes, got {file_len} bytes",
            format.label()
        );
    }
    Ok(HddGeometry {
        format,
        header_size,
        sector_size: sector_size as u16,
        sectors: sectors as u8,
        surfaces: surfaces as u8,
        cylinders: cylinders as u16,
        total_sectors,
        sasi_media_type: media_type,
    })
}

impl HddImage {
    /// Inspects a host HDD file header without keeping the file open (used by GUI validation).
    pub fn probe_sasi(path: &Path) -> Result<HddGeometry> {
        let mut f = File::open(path)
            .with_context(|| format!("Failed to open HDD image: {}", path.display()))?;
        let file_len = f
            .metadata()
            .with_context(|| format!("Failed to stat HDD image: {}", path.display()))?
            .len();
        let mut hdr = vec![0u8; 512.min(file_len as usize)];
        f.read_exact(&mut hdr)
            .with_context(|| format!("Failed to read HDD header: {}", path.display()))?;
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase());
        parse_header_for_sasi(&hdr, file_len, ext.as_deref())
    }

    /// Opens a host HDD image file for random-access SASI sector I/O.
    pub fn open_sasi(path: &Path) -> Result<Self> {
        let geometry = Self::probe_sasi(path)?;
        let readonly_meta = std::fs::metadata(path)
            .map(|m| m.permissions().readonly())
            .unwrap_or(false);

        let (file, write_protected) = if readonly_meta {
            let f = File::open(path).with_context(|| {
                format!("Failed to open read-only HDD image: {}", path.display())
            })?;
            (f, true)
        } else {
            match OpenOptions::new().read(true).write(true).open(path) {
                Ok(f) => (f, false),
                Err(_) => {
                    let f = File::open(path)
                        .with_context(|| format!("Failed to open HDD image: {}", path.display()))?;
                    (f, true)
                }
            }
        };

        Ok(Self {
            storage: HddStorage::File(file),
            path: Some(path.to_path_buf()),
            geometry,
            write_protected,
            dirty: false,
        })
    }

    /// Creates an in-memory SASI HDD image from raw bytes (primarily for tests).
    pub fn from_bytes_sasi(data: Vec<u8>, path: Option<PathBuf>) -> Result<Self> {
        let ext = path
            .as_deref()
            .and_then(|p| p.extension())
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase());
        let hdr_len = data.len().min(512);
        let geometry = parse_header_for_sasi(&data[..hdr_len], data.len() as u64, ext.as_deref())?;
        Ok(Self {
            storage: HddStorage::Memory(data),
            path,
            geometry,
            write_protected: false,
            dirty: false,
        })
    }

    pub fn geometry(&self) -> HddGeometry {
        self.geometry
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn is_write_protected(&self) -> bool {
        self.write_protected
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn sector_byte_offset(&self, lba: u32) -> std::result::Result<u64, HddError> {
        if lba >= self.geometry.total_sectors {
            return Err(HddError::OutOfRange);
        }
        Ok(self.geometry.header_size + (lba as u64) * (self.geometry.sector_size as u64))
    }

    pub fn read_sector(&mut self, lba: u32, out: &mut [u8]) -> std::result::Result<(), HddError> {
        let sec_len = self.geometry.sector_size as usize;
        if out.len() < sec_len {
            return Err(HddError::IoError);
        }
        let off = self.sector_byte_offset(lba)?;
        match &mut self.storage {
            HddStorage::File(file) => {
                file.seek(SeekFrom::Start(off))
                    .map_err(|_| HddError::IoError)?;
                file.read_exact(&mut out[..sec_len])
                    .map_err(|_| HddError::IoError)?;
            }
            HddStorage::Memory(buf) => {
                let start = off as usize;
                let end = start + sec_len;
                if end > buf.len() {
                    return Err(HddError::IoError);
                }
                out[..sec_len].copy_from_slice(&buf[start..end]);
            }
        }
        Ok(())
    }

    pub fn write_sector(&mut self, lba: u32, src: &[u8]) -> std::result::Result<(), HddError> {
        if self.write_protected {
            return Err(HddError::WriteProtected);
        }
        let sec_len = self.geometry.sector_size as usize;
        if src.len() < sec_len {
            return Err(HddError::IoError);
        }
        let off = self.sector_byte_offset(lba)?;
        match &mut self.storage {
            HddStorage::File(file) => {
                file.seek(SeekFrom::Start(off))
                    .map_err(|_| HddError::IoError)?;
                file.write_all(&src[..sec_len])
                    .map_err(|_| HddError::IoError)?;
            }
            HddStorage::Memory(buf) => {
                let start = off as usize;
                let end = start + sec_len;
                if end > buf.len() {
                    return Err(HddError::IoError);
                }
                buf[start..end].copy_from_slice(&src[..sec_len]);
            }
        }
        self.dirty = true;
        Ok(())
    }

    /// Formats one track starting at `lba` (`sectors` sectors filled with `0xE5`, matching NP2 `hdd_format`).
    pub fn format_track(&mut self, lba: u32) -> std::result::Result<(), HddError> {
        if self.write_protected {
            return Err(HddError::WriteProtected);
        }
        if lba >= self.geometry.total_sectors {
            return Err(HddError::OutOfRange);
        }
        let fill = [0xE5u8; SASI_SECTOR_SIZE];
        let count = self.geometry.sectors as u32;
        for i in 0..count {
            let target = lba.saturating_add(i);
            if target >= self.geometry.total_sectors {
                break;
            }
            self.write_sector(target, &fill)?;
        }
        Ok(())
    }

    pub fn flush(&mut self) -> Result<()> {
        if !self.dirty {
            return Ok(());
        }
        if let HddStorage::File(ref mut file) = self.storage {
            file.flush()
                .with_context(|| format!("Failed to flush HDD image: {:?}", self.path))?;
            file.sync_data()
                .with_context(|| format!("Failed to sync HDD image: {:?}", self.path))?;
        }
        self.dirty = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_hdi_5mb() -> Vec<u8> {
        let body = SASI_SPECS[0].body_bytes() as usize;
        let mut buf = vec![0u8; 4096 + body];
        buf[8..12].copy_from_slice(&4096u32.to_le_bytes());
        buf[12..16].copy_from_slice(&(body as u32).to_le_bytes());
        buf[16..20].copy_from_slice(&256u32.to_le_bytes());
        buf[20..24].copy_from_slice(&33u32.to_le_bytes());
        buf[24..28].copy_from_slice(&4u32.to_le_bytes());
        buf[28..32].copy_from_slice(&153u32.to_le_bytes());
        buf[4096] = 0xEB;
        buf
    }

    fn make_nhd_5mb() -> Vec<u8> {
        let body = SASI_SPECS[0].body_bytes() as usize;
        let mut buf = vec![0u8; 512 + body];
        buf[0..15].copy_from_slice(NHD_SIG);
        buf[0x110..0x114].copy_from_slice(&512u32.to_le_bytes());
        buf[0x114..0x118].copy_from_slice(&153u32.to_le_bytes());
        buf[0x118..0x11A].copy_from_slice(&4u16.to_le_bytes());
        buf[0x11A..0x11C].copy_from_slice(&33u16.to_le_bytes());
        buf[0x11C..0x11E].copy_from_slice(&256u16.to_le_bytes());
        buf[512] = 0x5A;
        buf
    }

    fn make_thd_20mb() -> Vec<u8> {
        // THD has fixed H=8, S=33, 256B -> cyl=310 matches SASI 20MB (type 3)
        let body = SASI_SPECS[3].body_bytes() as usize;
        let mut buf = vec![0u8; 256 + body];
        buf[0..2].copy_from_slice(&310u16.to_le_bytes());
        buf[256] = 0xA5;
        buf
    }

    fn make_vhd_5mb() -> Vec<u8> {
        let body = SASI_SPECS[0].body_bytes() as usize;
        let mut buf = vec![0u8; VHD_HEADER_SIZE as usize + body];
        buf[0..7].copy_from_slice(b"VHD1.00");
        buf[0x8E..0x90].copy_from_slice(&256u16.to_le_bytes());
        buf[0x90] = 33;
        buf[0x91] = 4;
        buf[0x92..0x94].copy_from_slice(&153u16.to_le_bytes());
        buf[0x94..0x98].copy_from_slice(&SASI_SPECS[0].total_sectors().to_le_bytes());
        buf[VHD_HEADER_SIZE as usize] = 0x33;
        buf
    }

    #[test]
    fn parse_hdi_nhd_thd_vhd_and_raw_img_for_sasi() {
        let mut hdi = HddImage::from_bytes_sasi(make_hdi_5mb(), None).unwrap();
        assert_eq!(hdi.geometry().format, HddImageFormat::Hdi);
        assert_eq!(hdi.geometry().sasi_media_type, 0);
        let mut sec = [0u8; 256];
        hdi.read_sector(0, &mut sec).unwrap();
        assert_eq!(sec[0], 0xEB);
        sec[0] = 0x99;
        hdi.write_sector(0, &sec).unwrap();
        assert!(hdi.is_dirty());
        let mut verify = [0u8; 256];
        hdi.read_sector(0, &mut verify).unwrap();
        assert_eq!(verify[0], 0x99);

        let mut nhd = HddImage::from_bytes_sasi(make_nhd_5mb(), None).unwrap();
        assert_eq!(nhd.geometry().format, HddImageFormat::Nhd);
        nhd.read_sector(0, &mut sec).unwrap();
        assert_eq!(sec[0], 0x5A);

        let mut thd =
            HddImage::from_bytes_sasi(make_thd_20mb(), Some(PathBuf::from("test.thd"))).unwrap();
        assert_eq!(thd.geometry().format, HddImageFormat::Thd);
        assert_eq!(thd.geometry().sasi_media_type, 3);
        thd.read_sector(0, &mut sec).unwrap();
        assert_eq!(sec[0], 0xA5);

        let mut vhd = HddImage::from_bytes_sasi(make_vhd_5mb(), None).unwrap();
        assert_eq!(vhd.geometry().format, HddImageFormat::Vhd);
        vhd.read_sector(0, &mut sec).unwrap();
        assert_eq!(sec[0], 0x33);

        let raw_5mb = vec![0x7Eu8; SASI_SPECS[0].body_bytes() as usize];
        let mut raw = HddImage::from_bytes_sasi(raw_5mb, Some(PathBuf::from("sasi5.img"))).unwrap();
        assert_eq!(raw.geometry().format, HddImageFormat::RawImg);
        raw.read_sector(0, &mut sec).unwrap();
        assert_eq!(sec[0], 0x7E);
    }

    #[test]
    fn rejects_512b_sector_and_over_40mb_images_for_sasi() {
        // 512B/sector NHD header (rejected with clear message)
        let mut hdr = vec![0u8; 512];
        hdr[0..15].copy_from_slice(NHD_SIG);
        hdr[0x110..0x114].copy_from_slice(&512u32.to_le_bytes());
        hdr[0x114..0x118].copy_from_slice(&1200u32.to_le_bytes());
        hdr[0x118..0x11A].copy_from_slice(&8u16.to_le_bytes());
        hdr[0x11A..0x11C].copy_from_slice(&17u16.to_le_bytes());
        hdr[0x11C..0x11E].copy_from_slice(&512u16.to_le_bytes());
        let err = parse_header_for_sasi(&hdr, 512 + 1200 * 8 * 17 * 512, Some("nhd")).unwrap_err();
        assert!(err.to_string().contains("256B/sector"));

        // 128MB THD (cyl=1920, H=8, S=33, 256B -> exceeds 40MB SASI limit)
        let mut thd_hdr = vec![0u8; 256];
        thd_hdr[0..2].copy_from_slice(&1920u16.to_le_bytes());
        let err2 =
            parse_header_for_sasi(&thd_hdr, 256 + 1920 * 8 * 33 * 256, Some("thd")).unwrap_err();
        assert!(err2.to_string().contains("40MB"));
    }

    #[test]
    fn probe_real_new40_hdi_if_present() {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../bin98/games/new33d_HDDs/new40.hdi");
        if !p.exists() {
            return;
        }
        let geom = HddImage::probe_sasi(&p).unwrap();
        assert_eq!(geom.format, HddImageFormat::Hdi);
        assert_eq!(geom.sector_size, 256);
        assert_eq!(geom.sectors, 33);
        assert_eq!(geom.surfaces, 8);
        assert_eq!(geom.cylinders, 615);
        assert_eq!(geom.sasi_media_type, 6);
    }
}
