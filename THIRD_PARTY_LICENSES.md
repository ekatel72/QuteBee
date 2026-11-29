# Third-Party Licenses and Attributions

QuteBee is distributed as a whole under the **GNU General Public License v2.0 or later (`GPL-2.0-or-later`)** (see [LICENSE](LICENSE)).

Portions of the Rust source code (and historical C sources in Git history) are ported from or derived from the following open-source projects. All upstream licenses are compatible with `GPL-2.0-or-later`.

---

## 1. XTulator

- **Project**: [mikechambers84/XTulator](https://github.com/mikechambers84/XTulator)
- **Original License**: GNU General Public License v2.0 or later (`GPL-2.0-or-later`)
- **Copyright**: Copyright (C) 2020 Mike Chambers
- **Affected Files**:
  - `src-core/src/machine/cpu/*`
  - `src-core/src/machine/chipset/*`
  - `src-core/src/machine/modules/disk/bios_disk.rs`
  - `src-core/src/machine/modules/input/mouse.rs`
  - `src-core/src/machine/modules/audio/pcspeaker.rs`
  - `src-core/src/machine/machine_definition.rs`, `machine_impl.rs`, `memory_map.rs`, `ports.rs`, `rtc.rs`, `timing.rs`, `data_bus.rs`
  - `src-sdl/src/sdl_console.rs`, `sdl_audio.rs`, `emulator.rs`
  - Historical C source files under `XTulator/` in earlier Git commits

---

## 2. Bochs (VGA Core)

- **Project**: [Bochs](https://bochs.sourceforge.io/) (`iodev/display/vgacore.cc`)
- **Original License**: GNU Lesser General Public License v2.0 or later (`LGPL-2.0-or-later`), integrated into this project under `GPL-2.0-or-later` pursuant to LGPL Section 3
- **Copyright**: Copyright (C) 2001-2026 The Bochs Project
- **Affected Files**:
  - `src-core/src/machine/modules/video/vga_core.rs`
  - `src-core/src/machine/modules/video/vga.rs` (integration layer)
- **License Reference**: https://www.gnu.org/licenses/old-licenses/lgpl-2.1.html

---

## 3. Nuked-OPL3

- **Project**: [nukeykt/Nuked-OPL3](https://github.com/nukeykt/Nuked-OPL3) (`opl3.c`)
- **Original License**: GNU Lesser General Public License v2.1 or later (`LGPL-2.1-or-later`), integrated into this project under `GPL-2.0-or-later` pursuant to LGPL v2.1 Section 3
- **Copyright**: Copyright (C) 2013-2020 Nuke.YKT
- **Affected Files**:
  - `src-core/src/machine/modules/audio/nukedopl.rs`
  - `src-core/src/machine/modules/audio/envelope.rs`
- **License Reference**: https://www.gnu.org/licenses/old-licenses/lgpl-2.1.html

---

## 4. MAME (Sound Blaster 16)

- **Project**: [mamedev/mame](https://github.com/mamedev/mame) (`src/devices/bus/isa/sblaster.cpp`)
- **Original License**: 3-Clause BSD License (`BSD-3-Clause`), integrated into this project under `GPL-2.0-or-later`
- **Copyright**: Copyright (C) Carl and MAME contributors
- **Affected Files**:
  - `src-core/src/machine/modules/audio/sb16.rs`

### BSD-3-Clause License Notice

Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other materials provided with the distribution.
3. Neither the name of the copyright holder nor the names of its contributors may be used to endorse or promote products derived from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
