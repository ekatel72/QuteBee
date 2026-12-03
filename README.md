# QuteBee

## Overview

QuteBee is a NEC PC-9801VX emulator written in Rust.

## Usage

Place your PC-9801 ROM files (`bios.rom`, `itf.rom`, `font.rom`, optional `sound.rom`) and configure paths in `config.toml`, then run:

```bash
cargo run --release
# or specify a config file explicitly:
cargo run --release -- -c path/to/config.toml
```

## License

This project is licensed under the **GNU General Public License v2.0 or later** (`GPL-2.0-or-later`).
See [LICENSE](LICENSE) for the full license text and [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md) for upstream attributions and license notices.