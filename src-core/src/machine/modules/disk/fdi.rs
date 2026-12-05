// SPDX-License-Identifier: GPL-2.0-or-later
//
// PC-9801 Floppy Disk Image loader/writer supporting formats:
// - FDI (Anex86 4096B header)
// - D88 (generic track/sector container)
// - NFD (T98-Next Revision 0 & Revision 1)
// - DCU / DCP (Disk Copy Utility 162B header, full/sparse/HDB)
// - DIP (raw or 256B header auto-detected)
// - HDM / FLP / BIN / IMG (raw sector images, size-detected)
//
// Format layouts referenced from NP2 (`fdd/fdd_d88.c`, `fdd/fdd_xdf.c`) and
// MAME (`src/lib/formats/nfd_dsk.cpp`, `dcp_dsk.cpp`, `dip_dsk.cpp`, `pc98_dsk.cpp`).

use crate::types::generate_temp_path_in;
use anyhow::{bail, Context, Result};
use std::fs;
use std::path::{Path, PathBuf};

const D88_HEADER_MIN: usize = 0x2B0; // 32B header + 164 * 4B track table
const MAX_TRACKS: usize = 164;
const D88_SEC_HEADER_SIZE: usize = 16;

const NFD_HEADER_COMMON_SIZE: usize = 0x120;
const NFD_R0_SIG: &[u8; 14] = b"T98FDDIMAGE.R0";
const NFD_R1_SIG: &[u8; 14] = b"T98FDDIMAGE.R1";
const NFD_R0_MAX_TRACKS: usize = 163;
const NFD_R0_SECTORS_PER_TRACK: usize = 26;

const DCU_HEADER_SIZE: usize = 0xA2; // 162 bytes
const DIP_HEADER_SIZE: usize = 0x100; // 256 bytes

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
struct TrackSectorEntry {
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
    /// Generic track/sector indexed format used by D88, NFD (R0/R1), sparse/HDB DCU, and HDB raw.
    IndexedTracks {
        tracks: Vec<Vec<TrackSectorEntry>>, // len = MAX_TRACKS (164)
        double_step_2d: bool,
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

#[derive(Debug, Clone, Copy)]
struct RawGeometry {
    cylinders: u8,
    sectors_per_track: u8,
    sector_size: usize,
    n: u8,
    media_type: DiskMediaType,
}

fn match_raw_geometry(body_len: usize) -> Option<RawGeometry> {
    let (cylinders, sectors_per_track, sector_size, n, media_type) = match body_len {
        1_261_568 => (77u8, 8u8, 1024usize, 3u8, DiskMediaType::Disk2HD), // 1.25MB 2HD (HDM/IMG/FLP/BIN)
        1_228_800 => (80, 15, 512, 2, DiskMediaType::Disk2HD),            // 1.2MB 2HD (2HC)
        1_474_560 => (80, 18, 512, 2, DiskMediaType::Disk2HD),            // 1.44MB 2HD (2HQ)
        655_360 => (80, 8, 512, 2, DiskMediaType::Disk2DD),               // 640KB 2DD
        737_280 => (80, 9, 512, 2, DiskMediaType::Disk2DD),               // 720KB 2DD
        327_680 => (40, 8, 512, 2, DiskMediaType::Disk2D),                // 320KB 2D
        368_640 => (40, 9, 512, 2, DiskMediaType::Disk2D),                // 360KB 2D
        _ => return None,
    };
    Some(RawGeometry {
        cylinders,
        sectors_per_track,
        sector_size,
        n,
        media_type,
    })
}

fn media_type_from_pda(pda: u8) -> Option<DiskMediaType> {
    match pda & 0xF0 {
        0x10 | 0x70 | 0xF0 => Some(DiskMediaType::Disk2DD),
        0x50 | 0xD0 => Some(DiskMediaType::Disk2D),
        0x30 | 0x90 | 0xB0 => Some(DiskMediaType::Disk2HD),
        _ => None,
    }
}

fn infer_media_type_from_tracks(tracks: &[Vec<TrackSectorEntry>]) -> DiskMediaType {
    let mut max_track = 0usize;
    let mut max_sec_size = 0usize;
    let mut max_spt = 0usize;
    for (tidx, secs) in tracks.iter().enumerate() {
        if !secs.is_empty() {
            max_track = tidx;
            max_spt = max_spt.max(secs.len());
            for s in secs {
                max_sec_size = max_sec_size.max(s.data_size);
            }
        }
    }
    if max_sec_size >= 1024 || max_spt >= 15 {
        DiskMediaType::Disk2HD
    } else if max_track < 84 {
        DiskMediaType::Disk2D
    } else {
        DiskMediaType::Disk2DD
    }
}

/// Builds a 77-cylinder N88-BASIC 2HD (`.HDB`) track layout starting at `body_offset`:
/// - Track 0 Head 0: 26 sectors × 128B (FM, density=0x40, N=0)
/// - Track 0 Head 1 .. Track 76 Head 1: 26 sectors × 256B (MFM, density=0x00, N=1)
fn build_hdb_tracks(
    body_offset: usize,
    data_len: usize,
    track_map: Option<&[u8]>,
) -> Option<Vec<Vec<TrackSectorEntry>>> {
    let mut tracks = vec![Vec::new(); MAX_TRACKS];
    let mut cursor = body_offset;
    for (tidx, track) in tracks.iter_mut().enumerate().take(154usize) {
        if let Some(map) = track_map {
            if map.get(tidx).copied().unwrap_or(0) == 0 {
                continue;
            }
        }
        let cyl = (tidx / 2) as u8;
        let head = (tidx % 2) as u8;
        let (sec_size, n, density) = if tidx == 0 {
            (128usize, 0u8, 0x40u8) // FM
        } else {
            (256usize, 1u8, 0x00u8) // MFM
        };
        let mut secs = Vec::with_capacity(26);
        for r in 1..=26u8 {
            if cursor.checked_add(sec_size)? > data_len {
                return None;
            }
            secs.push(TrackSectorEntry {
                c: cyl,
                h: head,
                r,
                n,
                density,
                deleted: 0,
                status: 0,
                data_offset: cursor,
                data_size: sec_size,
            });
            cursor += sec_size;
        }
        *track = secs;
    }
    if cursor != data_len {
        return None;
    }
    Some(tracks)
}

impl FloppyDiskImage {
    pub fn from_bytes(data: Vec<u8>, path: Option<PathBuf>) -> Result<Self> {
        // 1. Magic-signature / strict header formats first
        if let Some(img) = Self::try_parse_nfd(&data, path.clone()) {
            return Ok(img);
        }
        if let Some(img) = Self::try_parse_fdi(&data, path.clone()) {
            return Ok(img);
        }
        if let Some(img) = Self::try_parse_d88(&data, path.clone()) {
            return Ok(img);
        }
        // 2. Fixed-header PC-98 container formats
        if let Some(img) = Self::try_parse_dcu(&data, path.clone()) {
            return Ok(img);
        }
        if let Some(img) = Self::try_parse_dip(&data, path.clone()) {
            return Ok(img);
        }
        // 3. Raw sector images (HDM / FLP / BIN / IMG / headerless DIP)
        if let Some(img) = Self::try_parse_raw(&data, path.clone()) {
            return Ok(img);
        }
        bail!(
            "Unsupported PC-98 floppy image format (size={} bytes, path={:?}). \
             Supported formats: FDI, D88, NFD (R0/R1), DCU/DCP, DIP, HDM, FLP, BIN, IMG.",
            data.len(),
            path
        );
    }

    fn try_parse_nfd(data: &[u8], path: Option<PathBuf>) -> Option<Self> {
        if data.len() < NFD_HEADER_COMMON_SIZE {
            return None;
        }
        let rev = if &data[0..14] == NFD_R0_SIG {
            0u8
        } else if &data[0..14] == NFD_R1_SIG {
            1u8
        } else {
            return None;
        };

        let header_size = u32::from_le_bytes(data[0x110..0x114].try_into().ok()?) as usize;
        if header_size < NFD_HEADER_COMMON_SIZE || header_size > data.len() {
            return None;
        }
        let write_protected = data[0x114] != 0;

        let mut tracks = vec![Vec::new(); MAX_TRACKS];
        let mut pda_hint: Option<u8> = None;
        let mut data_pos = header_size;

        if rev == 0 {
            let mut hdr_pos = NFD_HEADER_COMMON_SIZE;
            for track in tracks.iter_mut().take(NFD_R0_MAX_TRACKS) {
                if hdr_pos + NFD_R0_SECTORS_PER_TRACK * 16 > header_size {
                    break;
                }
                for s in 0..NFD_R0_SECTORS_PER_TRACK {
                    let off = hdr_pos + s * 16;
                    let c = data[off];
                    let h = data[off + 1];
                    let r = data[off + 2];
                    let n = data[off + 3];
                    let mfm_flag = data[off + 4];
                    let ddam = data[off + 5];
                    let status = data[off + 6];
                    let pda = data[off + 10];
                    if c == 0xFF {
                        continue;
                    }
                    if pda_hint.is_none() && pda != 0 {
                        pda_hint = Some(pda);
                    }
                    let sec_size = 128usize << (n.min(7));
                    if data_pos.checked_add(sec_size)? > data.len() {
                        return None;
                    }
                    track.push(TrackSectorEntry {
                        c,
                        h,
                        r,
                        n,
                        density: if mfm_flag == 0 { 0x40 } else { 0x00 },
                        deleted: if ddam != 0 { 0x10 } else { 0x00 },
                        status,
                        data_offset: data_pos,
                        data_size: sec_size,
                    });
                    data_pos += sec_size;
                }
                hdr_pos += NFD_R0_SECTORS_PER_TRACK * 16;
            }
        } else {
            // Revision 1: 164 track header pointers at 0x120..0x3B0
            if header_size < 0x3B0 {
                return None;
            }
            for (tidx, track) in tracks.iter_mut().enumerate() {
                let ptr_off = NFD_HEADER_COMMON_SIZE + tidx * 4;
                let trk_hdr =
                    u32::from_le_bytes(data[ptr_off..ptr_off + 4].try_into().ok()?) as usize;
                if trk_hdr == 0 {
                    continue;
                }
                if trk_hdr.checked_add(16)? > header_size {
                    return None;
                }
                let num_sectors = u16::from_le_bytes([data[trk_hdr], data[trk_hdr + 1]]) as usize;
                let num_specials =
                    u16::from_le_bytes([data[trk_hdr + 2], data[trk_hdr + 3]]) as usize;
                let mut entry_pos = trk_hdr + 16;

                for _ in 0..num_sectors {
                    if entry_pos.checked_add(16)? > header_size {
                        return None;
                    }
                    let c = data[entry_pos];
                    let h = data[entry_pos + 1];
                    let r = data[entry_pos + 2];
                    let n = data[entry_pos + 3];
                    let mfm_flag = data[entry_pos + 4];
                    let ddam = data[entry_pos + 5];
                    let status = data[entry_pos + 6];
                    let pda = data[entry_pos + 11];
                    entry_pos += 16;

                    if pda_hint.is_none() && pda != 0 {
                        pda_hint = Some(pda);
                    }
                    let sec_size = 128usize << (n.min(7));
                    if data_pos.checked_add(sec_size)? > data.len() {
                        return None;
                    }
                    track.push(TrackSectorEntry {
                        c,
                        h,
                        r,
                        n,
                        density: if mfm_flag == 0 { 0x40 } else { 0x00 },
                        deleted: if ddam != 0 { 0x10 } else { 0x00 },
                        status,
                        data_offset: data_pos,
                        data_size: sec_size,
                    });
                    data_pos += sec_size;
                }

                // Advance past Rev.1 special/retry diagnostic data blocks in the track stream
                for _ in 0..num_specials {
                    if entry_pos.checked_add(16)? > header_size {
                        return None;
                    }
                    let retry_count = data[entry_pos + 9] as usize;
                    let diag_len =
                        u32::from_le_bytes(data[entry_pos + 10..entry_pos + 14].try_into().ok()?)
                            as usize;
                    entry_pos += 16;
                    let skip = (retry_count + 1).checked_mul(diag_len)?;
                    data_pos = data_pos.checked_add(skip)?;
                    if data_pos > data.len() {
                        return None;
                    }
                }
            }
        }

        let media_type = pda_hint
            .and_then(media_type_from_pda)
            .unwrap_or_else(|| infer_media_type_from_tracks(&tracks));

        Some(Self {
            data: data.to_vec(),
            path,
            media_type,
            write_protected,
            dirty: false,
            format: ImageFormat::IndexedTracks {
                tracks,
                double_step_2d: false,
            },
        })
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

        let media_type = media_type_from_pda(fdd_type as u8)?;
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

        let mut track_offsets = [0usize; MAX_TRACKS];
        for (i, slot) in track_offsets.iter_mut().enumerate() {
            let off = 0x20 + i * 4;
            let ptr = u32::from_le_bytes(data[off..off + 4].try_into().ok()?) as usize;
            if ptr != 0 && (ptr < 0x20 || ptr >= declared_size) {
                return None;
            }
            *slot = ptr;
        }

        let mut tracks = vec![Vec::new(); MAX_TRACKS];
        for t in 0..MAX_TRACKS {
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
                tracks[t].push(TrackSectorEntry {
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
            format: ImageFormat::IndexedTracks {
                tracks,
                double_step_2d: true,
            },
        })
    }

    /// Disk Copy Utility (`DCU` / `DCP`): 162-byte (`0xA2`) header + sequential or sparse track data.
    fn try_parse_dcu(data: &[u8], path: Option<PathBuf>) -> Option<Self> {
        if data.len() <= DCU_HEADER_SIZE {
            return None;
        }
        let body_len = data.len() - DCU_HEADER_SIZE;
        let media_code = data[0];
        let track_map = &data[1..0xA1]; // 160 track presence bytes (1=present, 0=omitted)

        // Special case: 0x11 = N88-BASIC 2HD (Trk0 Hd0 is 26x128B FM, others 26x256B MFM)
        if media_code == 0x11 {
            let full_hdb_size = 26 * 128 + 153 * 26 * 256; // 1,021,696 bytes
            let tracks = if body_len == full_hdb_size {
                build_hdb_tracks(DCU_HEADER_SIZE, data.len(), None)?
            } else {
                build_hdb_tracks(DCU_HEADER_SIZE, data.len(), Some(track_map))?
            };
            return Some(Self {
                data: data.to_vec(),
                path,
                media_type: DiskMediaType::Disk2HD,
                write_protected: false,
                dirty: false,
                format: ImageFormat::IndexedTracks {
                    tracks,
                    double_step_2d: false,
                },
            });
        }

        let (cylinders, sectors_per_track, sector_size, n, media_type) = match media_code {
            0x01 => (77u8, 8u8, 1024usize, 3u8, DiskMediaType::Disk2HD), // 2HD 1.25MB
            0x02 => (80, 15, 512, 2, DiskMediaType::Disk2HD),            // 2HC 1.2MB
            0x03 => (80, 18, 512, 2, DiskMediaType::Disk2HD),            // 2HQ 1.44MB
            0x04 => (80, 8, 512, 2, DiskMediaType::Disk2DD),             // 2DD 640KB
            0x05 => (80, 9, 512, 2, DiskMediaType::Disk2DD),             // 2DD 720KB
            0x08 => (80, 9, 1024, 3, DiskMediaType::Disk2HD),            // 2HD 9sec 1.44MB
            0x19 => (80, 16, 256, 1, DiskMediaType::Disk2DD),            // BASIC 2DD 640KB
            0x21 => (80, 26, 256, 1, DiskMediaType::Disk2HD),            // 2HD 26sec
            _ => return None,
        };

        let total_tracks = (cylinders as usize) * 2;
        let track_bytes = (sectors_per_track as usize) * sector_size;
        let full_size = total_tracks * track_bytes;

        // Case A: Full disk body present (handles images with faulty track map too)
        if body_len == full_size {
            return Some(Self {
                data: data.to_vec(),
                path,
                media_type,
                write_protected: false,
                dirty: false,
                format: ImageFormat::Flat {
                    header_size: DCU_HEADER_SIZE,
                    cylinders,
                    surfaces: 2,
                    sectors_per_track,
                    sector_size,
                    n,
                },
            });
        }

        // Case B: Sparse DCU image where only tracks marked non-zero in header[1..=total_tracks] exist
        let present_count = track_map
            .iter()
            .take(total_tracks)
            .filter(|&&flag| flag != 0)
            .count();
        if present_count == 0 || body_len != present_count * track_bytes {
            return None;
        }

        let mut tracks = vec![Vec::new(); MAX_TRACKS];
        let mut cursor = DCU_HEADER_SIZE;
        for tidx in 0..total_tracks {
            if track_map[tidx] == 0 {
                continue;
            }
            let cyl = (tidx / 2) as u8;
            let head = (tidx % 2) as u8;
            let mut secs = Vec::with_capacity(sectors_per_track as usize);
            for r in 1..=sectors_per_track {
                secs.push(TrackSectorEntry {
                    c: cyl,
                    h: head,
                    r,
                    n,
                    density: 0x00,
                    deleted: 0,
                    status: 0,
                    data_offset: cursor,
                    data_size: sector_size,
                });
                cursor += sector_size;
            }
            tracks[tidx] = secs;
        }

        Some(Self {
            data: data.to_vec(),
            path,
            media_type,
            write_protected: false,
            dirty: false,
            format: ImageFormat::IndexedTracks {
                tracks,
                double_step_2d: false,
            },
        })
    }

    /// PC-98 DIP image with 256-byte (`0x100`) header (headerless DIP falls through to `try_parse_raw`).
    fn try_parse_dip(data: &[u8], path: Option<PathBuf>) -> Option<Self> {
        if data.len() <= DIP_HEADER_SIZE {
            return None;
        }
        let body_len = data.len() - DIP_HEADER_SIZE;
        let geom = match_raw_geometry(body_len)?;
        Some(Self {
            data: data.to_vec(),
            path,
            media_type: geom.media_type,
            write_protected: false,
            dirty: false,
            format: ImageFormat::Flat {
                header_size: DIP_HEADER_SIZE,
                cylinders: geom.cylinders,
                surfaces: 2,
                sectors_per_track: geom.sectors_per_track,
                sector_size: geom.sector_size,
                n: geom.n,
            },
        })
    }

    fn try_parse_raw(data: &[u8], path: Option<PathBuf>) -> Option<Self> {
        // N88-BASIC 2HD raw (.HDB / .BIN / .IMG): 26*128 + 153*26*256 = 1,021,696 bytes
        if data.len() == 1_021_696 {
            let tracks = build_hdb_tracks(0, data.len(), None)?;
            return Some(Self {
                data: data.to_vec(),
                path,
                media_type: DiskMediaType::Disk2HD,
                write_protected: false,
                dirty: false,
                format: ImageFormat::IndexedTracks {
                    tracks,
                    double_step_2d: false,
                },
            });
        }

        let geom = match_raw_geometry(data.len())?;
        Some(Self {
            data: data.to_vec(),
            path,
            media_type: geom.media_type,
            write_protected: false,
            dirty: false,
            format: ImageFormat::Flat {
                header_size: 0,
                cylinders: geom.cylinders,
                surfaces: 2,
                sectors_per_track: geom.sectors_per_track,
                sector_size: geom.sector_size,
                n: geom.n,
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

    fn indexed_track_index(&self, cyl: u8, head: u8, double_step_2d: bool) -> Option<usize> {
        let mut track = ((cyl as usize) << 1) | ((head as usize) & 1);
        if double_step_2d && self.media_type == DiskMediaType::Disk2D {
            if (track & 2) != 0 {
                return None;
            }
            track = ((track >> 1) & !1) | (track & 1);
        }
        if track < MAX_TRACKS {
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
            ImageFormat::IndexedTracks { double_step_2d, .. } => {
                self.indexed_track_index(cyl, 0, *double_step_2d).is_some()
            }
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
            ImageFormat::IndexedTracks {
                tracks,
                double_step_2d,
            } => {
                let Some(tidx) = self.indexed_track_index(cyl, head, *double_step_2d) else {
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
            ImageFormat::IndexedTracks {
                tracks,
                double_step_2d,
            } => {
                let tidx = self
                    .indexed_track_index(cyl, head, *double_step_2d)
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
            ImageFormat::IndexedTracks {
                tracks,
                double_step_2d,
            } => {
                let tidx = self
                    .indexed_track_index(cyl, head, *double_step_2d)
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
            ImageFormat::IndexedTracks {
                tracks,
                double_step_2d,
            } => {
                let tidx = self
                    .indexed_track_index(cyl, head, *double_step_2d)
                    .ok_or(FddError::SectorNotFound)?;
                let matching: Vec<&TrackSectorEntry> = tracks[tidx]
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

    fn make_synthetic_nfd_r0() -> Vec<u8> {
        let header_size =
            NFD_HEADER_COMMON_SIZE + NFD_R0_MAX_TRACKS * NFD_R0_SECTORS_PER_TRACK * 16 + 16;
        let mut buf = vec![0u8; header_size];
        buf[0..14].copy_from_slice(NFD_R0_SIG);
        buf[0x110..0x114].copy_from_slice(&(header_size as u32).to_le_bytes());
        buf[0x114] = 0; // writable
        buf[0x115] = 2; // 2 heads

        // Mark all sector slots unused (0xFF) first
        for t in 0..NFD_R0_MAX_TRACKS {
            for s in 0..NFD_R0_SECTORS_PER_TRACK {
                buf[NFD_HEADER_COMMON_SIZE + (t * NFD_R0_SECTORS_PER_TRACK + s) * 16] = 0xFF;
            }
        }
        // Populate track 0 (cyl=0, head=0), sectors 1..=2 (1024B MFM, 2HD)
        for s in 0..2usize {
            let off = NFD_HEADER_COMMON_SIZE + s * 16;
            buf[off] = 0; // C
            buf[off + 1] = 0; // H
            buf[off + 2] = (s + 1) as u8; // R
            buf[off + 3] = 3; // N=3 (1024B)
            buf[off + 4] = 1; // MFM
            buf[off + 10] = 0x90; // 2HD
        }
        let mut sec1 = vec![0x11u8; 1024];
        sec1[0] = 0xEB;
        let sec2 = vec![0x22u8; 1024];
        buf.extend_from_slice(&sec1);
        buf.extend_from_slice(&sec2);
        buf
    }

    fn make_synthetic_nfd_r1() -> Vec<u8> {
        // Track 0 map at 0x3C0: 16B summary + 1 sector (16B) + 1 special (16B) = 0x30 bytes
        // Track 1 map at 0x3F0: 16B summary + 1 sector (16B) = 0x20 bytes
        let header_size = 0x410usize;
        let mut buf = vec![0u8; header_size];
        buf[0..14].copy_from_slice(NFD_R1_SIG);
        buf[0x110..0x114].copy_from_slice(&(header_size as u32).to_le_bytes());
        buf[0x114] = 0;
        buf[0x115] = 2;

        // Track 0 pointer -> 0x3C0, Track 1 pointer -> 0x3F0
        buf[0x120..0x124].copy_from_slice(&0x3C0u32.to_le_bytes());
        buf[0x124..0x128].copy_from_slice(&0x3F0u32.to_le_bytes());

        // Track 0 summary: 1 sector, 1 special block (retry=1 -> 2 copies of 64 bytes = 128B)
        buf[0x3C0..0x3C2].copy_from_slice(&1u16.to_le_bytes());
        buf[0x3C2..0x3C4].copy_from_slice(&1u16.to_le_bytes());
        // Track 0 Sector 1 (C=0, H=0, R=1, N=2 -> 512B, 2DD)
        buf[0x3D0] = 0;
        buf[0x3D1] = 0;
        buf[0x3D2] = 1;
        buf[0x3D3] = 2;
        buf[0x3D4] = 1; // MFM
        buf[0x3DB] = 0x10; // PDA = 2DD
                           // Track 0 Special block: retry_count=1, data_len=64
        buf[0x3E0 + 9] = 1;
        buf[0x3E0 + 10..0x3E0 + 14].copy_from_slice(&64u32.to_le_bytes());

        // Track 1 summary: 1 sector, 0 special blocks
        buf[0x3F0..0x3F2].copy_from_slice(&1u16.to_le_bytes());
        buf[0x3F2..0x3F4].copy_from_slice(&0u16.to_le_bytes());
        // Track 1 Sector 1 (C=0, H=1, R=1, N=2 -> 512B)
        buf[0x400] = 0;
        buf[0x401] = 1;
        buf[0x402] = 1;
        buf[0x403] = 2;
        buf[0x404] = 1;
        buf[0x40B] = 0x10;

        // Data payload: Track 0 sector (512B) + special (128B) + Track 1 sector (512B)
        buf.extend_from_slice(&[0xA1u8; 512]);
        buf.extend_from_slice(&[0xFFu8; 128]);
        buf.extend_from_slice(&[0xB2u8; 512]);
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
    fn nfd_r0_and_r1_parse_read_write() {
        let mut r0 = FloppyDiskImage::from_bytes(make_synthetic_nfd_r0(), None).unwrap();
        assert_eq!(r0.media_type(), DiskMediaType::Disk2HD);
        let mut buf = [0u8; 1024];
        r0.read_sector(
            0,
            0,
            SectorId {
                c: 0,
                h: 0,
                r: 1,
                n: 3,
            },
            true,
            DiskMediaType::Disk2HD,
            &mut buf,
        )
        .unwrap();
        assert_eq!(buf[0], 0xEB);
        assert_eq!(buf[1], 0x11);
        r0.write_sector(
            0,
            0,
            SectorId {
                c: 0,
                h: 0,
                r: 2,
                n: 3,
            },
            true,
            DiskMediaType::Disk2HD,
            &[0x77u8; 1024],
        )
        .unwrap();
        r0.read_sector(
            0,
            0,
            SectorId {
                c: 0,
                h: 0,
                r: 2,
                n: 3,
            },
            true,
            DiskMediaType::Disk2HD,
            &mut buf,
        )
        .unwrap();
        assert_eq!(buf[0], 0x77);

        let r1 = FloppyDiskImage::from_bytes(make_synthetic_nfd_r1(), None).unwrap();
        assert_eq!(r1.media_type(), DiskMediaType::Disk2DD);
        let mut s512 = [0u8; 512];
        r1.read_sector(
            0,
            0,
            SectorId {
                c: 0,
                h: 0,
                r: 1,
                n: 2,
            },
            true,
            DiskMediaType::Disk2DD,
            &mut s512,
        )
        .unwrap();
        assert_eq!(s512[0], 0xA1);
        r1.read_sector(
            0,
            1,
            SectorId {
                c: 0,
                h: 1,
                r: 1,
                n: 2,
            },
            true,
            DiskMediaType::Disk2DD,
            &mut s512,
        )
        .unwrap();
        assert_eq!(s512[0], 0xB2);
    }

    #[test]
    fn dcu_full_and_sparse_and_dip_header_parse() {
        // Sparse DCU (type 0x01 = 2HD 1.25MB, only track 0 and track 2 present)
        let mut dcu = vec![0u8; DCU_HEADER_SIZE + 2 * 8 * 1024];
        dcu[0] = 0x01;
        dcu[1] = 1; // cyl 0 head 0
        dcu[1 + 2] = 1; // cyl 1 head 0
        dcu[DCU_HEADER_SIZE] = 0xAA;
        dcu[DCU_HEADER_SIZE + 8 * 1024] = 0xCC;

        let img = FloppyDiskImage::from_bytes(dcu, None).unwrap();
        assert_eq!(img.media_type(), DiskMediaType::Disk2HD);
        let mut out = [0u8; 1024];
        img.read_sector(
            0,
            0,
            SectorId {
                c: 0,
                h: 0,
                r: 1,
                n: 3,
            },
            true,
            DiskMediaType::Disk2HD,
            &mut out,
        )
        .unwrap();
        assert_eq!(out[0], 0xAA);
        assert_eq!(
            img.read_sector(
                0,
                1,
                SectorId {
                    c: 0,
                    h: 1,
                    r: 1,
                    n: 3
                },
                true,
                DiskMediaType::Disk2HD,
                &mut out
            ),
            Err(FddError::SectorNotFound)
        );
        img.read_sector(
            1,
            0,
            SectorId {
                c: 1,
                h: 0,
                r: 1,
                n: 3,
            },
            true,
            DiskMediaType::Disk2HD,
            &mut out,
        )
        .unwrap();
        assert_eq!(out[0], 0xCC);

        // DIP with 256B header (2HD 1.25MB)
        let mut dip = vec![0u8; DIP_HEADER_SIZE + 1_261_568];
        dip[DIP_HEADER_SIZE] = 0x55;
        let dip_img = FloppyDiskImage::from_bytes(dip, None).unwrap();
        assert_eq!(dip_img.media_type(), DiskMediaType::Disk2HD);
        dip_img
            .read_sector(
                0,
                0,
                SectorId {
                    c: 0,
                    h: 0,
                    r: 1,
                    n: 3,
                },
                true,
                DiskMediaType::Disk2HD,
                &mut out,
            )
            .unwrap();
        assert_eq!(out[0], 0x55);
    }

    #[test]
    fn raw_hdm_and_hdb_and_360k_formats_parse() {
        let mut hdm = vec![0u8; 1_261_568];
        hdm[0] = 0xEB;
        let img = FloppyDiskImage::from_bytes(hdm, None).unwrap();
        assert_eq!(img.media_type(), DiskMediaType::Disk2HD);

        let mut hdb = vec![0u8; 1_021_696];
        hdb[0] = 0x12; // Track 0 Head 0 Sector 1 (128B FM)
        hdb[26 * 128] = 0x34; // Track 0 Head 1 Sector 1 (256B MFM)
        let hdb_img = FloppyDiskImage::from_bytes(hdb, None).unwrap();
        let mut s128 = [0u8; 128];
        hdb_img
            .read_sector(
                0,
                0,
                SectorId {
                    c: 0,
                    h: 0,
                    r: 1,
                    n: 0,
                },
                false,
                DiskMediaType::Disk2HD,
                &mut s128,
            )
            .unwrap();
        assert_eq!(s128[0], 0x12);
        let mut s256 = [0u8; 256];
        hdb_img
            .read_sector(
                0,
                1,
                SectorId {
                    c: 0,
                    h: 1,
                    r: 1,
                    n: 1,
                },
                true,
                DiskMediaType::Disk2HD,
                &mut s256,
            )
            .unwrap();
        assert_eq!(s256[0], 0x34);

        let d360 = FloppyDiskImage::from_bytes(vec![0u8; 368_640], None).unwrap();
        assert_eq!(d360.media_type(), DiskMediaType::Disk2D);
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

        img.set_write_protected(true);
        assert_eq!(
            img.write_sector(0, 0, id, true, DiskMediaType::Disk2HD, &payload),
            Err(FddError::WriteProtected)
        );
        assert!(!img.is_dirty());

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
