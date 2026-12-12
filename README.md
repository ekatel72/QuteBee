# QuteBee

**QuteBee** is a cross-platform **NEC PC-9801VX21** emulator written in Rust, featuring a headless deterministic core (`qutebee-core`) and an interactive `egui` desktop interface (`qutebee-gui`).

## Key Features

- **CPU & Memory**: NEC V30 (real mode, 640 KB) and Intel 80286 (real/protected mode, up to **14.6 MB** extended RAM, A20 gate, 15 MB memory hole, bank windows).
- **Graphics**: Master/Slave uPD7220 GDC, 24.83 kHz / 15.98 kHz raster-synchronized VSYNC/HSYNC, 16-color analog palette, GRCG, and EGC.
- **Storage**:
  - **FDD** (2 drives): FDI, D88/D98, NFD (R0/R1), FDD (VFD), FIX, FIM, DCU/DCP, DIP, HDM, FLP, BIN, IMG, TFD, DSK, 2HD, HD5, HDB. Hot-swap, write-protect toggle, debounced auto-flush, and built-in blank disk creator.
  - **HDD** (2 units): SASI (up to 40 MB) and IDE (>40 MB up to 2 GB) via HDI, NHD, THD, VHD/HDD, and raw IMG.
- **Sound & MIDI**:
  - PC-9801-86 Sound Board (YM2608 OPNA FM/SSG/Rhythm/ADPCM + 86PCM stereo FIFO) and PC-98 BEEP.
  - Roland **MPU-PC98II** MIDI interface on logical C-Bus with built-in **SoundFont 2 (`.sf2`)** synthesizer supporting GM / Roland GS / Yamaha XG (`.sf2` files are user-supplied).
  - Independent real-time volume sliders (Master / OPNA / 86PCM / MIDI / BEEP).
- **Input & UI**:
  - Customizable PC-98 keyboard mapping, NEC bus mouse capture (`Ctrl+Alt` or middle-click to release), and interactive **Software Keyboard** with **Physical Input hybrid mode** (and safe Lock/Hold mutual exclusion).
  - Live **English (`Eng`) / Japanese (`Jpn`)** UI switching with automatic CJK font detection (override via `QUTEBEE_CJK_FONT` or place a font under `assets/fonts/`).
  - **Diagnostic Report Export** (`Help -> Export Diagnostic Report (Text / JSON)...`) with automatic redaction of local file paths for safe bug reporting.

## Quick Start

### 1. Prepare ROM Files (User-Supplied)

QuteBee does **not** bundle NEC PC-9801 ROMs or SoundFont files. Obtain ROM dumps from your own hardware:

| File | Size | Required |
|---|---|---|
| `bios.rom` | 96 KB (`0x18000`) | Required |
| `itf.rom` | 32 KB (`0x08000`) | Required |
| `font.rom` | 288,768 bytes (`0x46800`) | Recommended (required for Japanese glyphs) |
| `sound.rom` | 16 KB (`0x04000`) | Optional (PC-9801-86 Sound ROM) |
| `sasi.rom` | 4 KB (`0x01000`) | Optional (built-in stub used when omitted) |
| `2608_*.wav` | 6 WAV files | Optional (auto-detected next to `sound.rom` / `bios.rom` for OPNA rhythm) |

### 2. Build & Run

```bash
cargo run --release
```

CLI options:

```text
qutebee [-c | --config <PATH>] [-a | --autostart] [-h | --help]
  -c, --config <PATH>  Path to config.toml (no fallback search)
  -a, --autostart      Skip launcher settings window and boot immediately
  -h, --help           Show help
```

On first launch, the Settings launcher opens so you can configure ROM paths, floppy/hard disk images, CPU/memory, DIP/Memory switches, sound/MIDI, keymap, and UI language (`Eng` / `Jpn`).

### 3. Controls & Shortcuts

- **Mouse Capture**: Click the PC-98 screen to capture the mouse. Press `Ctrl+Alt+Click` or **Middle-Click** to release.
- **Software Keyboard**: `Window -> Software Keyboard`. Enable **Physical Input** in its toolbar to type on your physical keyboard while keeping PC-98 special keys (`HELP`, `STOP`, `COPY`, `GRPH`, `カナ`, `ROLL UP/DOWN`) clickable.
- **Debug Probe (`F12`)**: Triggers a 30-frame live execution probe (`debug_snapshot_NNN.txt`) if `F12` is not bound to a PC-98 key.

## Reporting Bugs (Diagnostic Reports)

When filing a bug report, choose:

- **`Help -> Export Diagnostic Report (Text)...`** (or **`JSON`**)

QuteBee collects a 30-frame snapshot (CPU/chipset/C-Bus state, DIPSW/MEMSW, I/O port statistics, and UTF-8 text screen) and **automatically redacts all local file paths, directories, and filenames** for ROMs, disks, SoundFonts, and keymaps before saving.

## Packaging Release Binaries

```bash
# macOS (.app bundle + .zip under dist/)
./scripts/package_macos.sh

# Linux (.tar.gz + .desktop + SVG icon under dist/)
./scripts/package_linux.sh

# Windows PowerShell (.zip with embedded .ico under dist/)
./scripts/package_windows.ps1
```

## Architecture & Forking for Dynamic Analysis

`qutebee-core` is strictly headless, deterministic (`RtcClockSource::Deterministic`), zero-cost observable (`ExecutionObserver` / `NoopObserver`), and exposes `#[repr(C)]` POD machine snapshots (`SystemSnapshot`) plus unified `FrameOutput` capture.

## License

This project is licensed under the **GNU General Public License v2.0 or later (`GPL-2.0-or-later`)**.
See [LICENSE](LICENSE) for the full license text and [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md) for upstream attributions and crate license notices.

## 追記でござーる

WindowsユーザーにはNeko Projectがあるので、あまりメリットがないかも知れません。