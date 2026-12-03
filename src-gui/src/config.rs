use anyhow::{bail, Context, Result};
use directories::ProjectDirs;
use qutebee_core::machine::modules::audio::pc98_opna::RhythmGen;
use qutebee_core::machine::{MachineConfig, Pc98FddImage};
use qutebee_core::types::{
    PC98_BIOS_ROM_SIZE, PC98_FONT_ROM_SIZE, PC98_ITF_ROM_SIZE, PC98_SOUND_ROM_SIZE,
};
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};

const CONFIG_FILE_NAME: &str = "config.toml";
const APP_DIRS_QUALIFIER: &str = "";
const APP_DIRS_ORGANIZATION: &str = "";
const APP_DIRS_APPLICATION: &str = "qutebee";
const CLI_HINT: &str = "Use -c/--config <PATH> to specify the config file explicitly.";

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct DiskConfig {
    fd0: Option<String>,
    fd1: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AppConfig {
    #[serde(default)]
    disk: DiskConfig,
    machine: MachineConfig,
    #[serde(default, alias = "sdl")]
    ui: UiConfig,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(default)]
struct UiConfig {
    mouse_sensitivity: f32,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            mouse_sensitivity: default_mouse_sensitivity(),
        }
    }
}

fn default_mouse_sensitivity() -> f32 {
    0.55
}

#[derive(Clone)]
pub struct ConfigLoader {
    machine_config: MachineConfig,
    ui_config: UiConfig,
}

impl ConfigLoader {
    pub fn load(cli_config_path: Option<&Path>) -> Result<ConfigLoader> {
        let config_path = Self::resolve_config_path(cli_config_path)?;
        log::info!("Using config file: {}", config_path.display());
        ConfigLoader::build(&config_path)
    }

    pub fn into_parts(self) -> (MachineConfig, f32) {
        (self.machine_config, self.ui_config.mouse_sensitivity)
    }

    fn build(config_path: &Path) -> Result<ConfigLoader> {
        let base_dir = config_path.parent().unwrap_or_else(|| Path::new(""));
        let toml_str = fs::read_to_string(config_path)
            .with_context(|| format!("Failed to read config: {}", config_path.display()))?;
        let mut app_config: AppConfig = toml::from_str(&toml_str)
            .with_context(|| format!("Failed to parse config: {}", config_path.display()))?;

        Self::load_pc98_roms(base_dir, &mut app_config.machine)?;
        Self::load_pc98_floppies(base_dir, &app_config.disk, &mut app_config.machine)?;

        Ok(ConfigLoader {
            machine_config: app_config.machine,
            ui_config: app_config.ui,
        })
    }

    fn load_pc98_roms(base_dir: &Path, machine: &mut MachineConfig) -> Result<()> {
        let load_exact = |label: &str, rel: Option<&String>, expected: usize| -> Result<Vec<u8>> {
            let filename = rel.ok_or_else(|| {
                anyhow::anyhow!("machine.pc98.{label} must be specified in config.toml")
            })?;
            let path = base_dir.join(filename);
            if !path.exists() {
                bail!("PC-98 {label} file not found: {}", path.display());
            }
            let data = fs::read(&path)
                .with_context(|| format!("Failed to read PC-98 {label}: {}", path.display()))?;
            if data.len() != expected {
                bail!(
                    "PC-98 {label} size mismatch for {}: expected {} bytes but got {}",
                    path.display(),
                    expected,
                    data.len()
                );
            }
            Ok(data)
        };

        let bios_data = load_exact(
            "bios_rom",
            machine.pc98.bios_rom.as_ref(),
            PC98_BIOS_ROM_SIZE,
        )?;
        let itf_data = load_exact("itf_rom", machine.pc98.itf_rom.as_ref(), PC98_ITF_ROM_SIZE)?;
        let font_data = if machine.pc98.font_rom.is_some() {
            Some(load_exact(
                "font_rom",
                machine.pc98.font_rom.as_ref(),
                PC98_FONT_ROM_SIZE,
            )?)
        } else {
            log::warn!("machine.pc98.font_rom is not set; text glyphs will be blank");
            None
        };
        let sound_data = if machine.pc98.sound_rom.is_some() {
            Some(load_exact(
                "sound_rom",
                machine.pc98.sound_rom.as_ref(),
                PC98_SOUND_ROM_SIZE,
            )?)
        } else {
            None
        };

        // Auto-discover OPNA rhythm WAV files (`2608_*.wav`) next to sound_rom (or bios_rom)
        let rhythm_search_dir = machine
            .pc98
            .sound_rom
            .as_ref()
            .or(machine.pc98.bios_rom.as_ref())
            .map(|rel| base_dir.join(rel))
            .and_then(|p| p.parent().map(|d| d.to_path_buf()));

        let mut rhythm_wavs: [Option<Vec<u8>>; 6] = [None, None, None, None, None, None];
        if let Some(dir) = rhythm_search_dir {
            let mut loaded = 0usize;
            for (slot, fname) in RhythmGen::WAV_FILENAMES.iter().enumerate() {
                let wav_path = dir.join(fname);
                if wav_path.is_file() {
                    match fs::read(&wav_path) {
                        Ok(bytes) => {
                            rhythm_wavs[slot] = Some(bytes);
                            loaded += 1;
                        }
                        Err(err) => {
                            log::warn!("Failed to read rhythm WAV {}: {err}", wav_path.display());
                        }
                    }
                }
            }
            if loaded > 0 {
                log::info!(
                    "Loaded {loaded}/6 OPNA rhythm WAV samples from {}",
                    dir.display()
                );
            }
        }

        machine.pc98.bios_data = Some(bios_data);
        machine.pc98.itf_data = Some(itf_data);
        machine.pc98.font_data = font_data;
        machine.pc98.sound_data = sound_data;
        machine.pc98.rhythm_wavs = rhythm_wavs;
        Ok(())
    }

    fn load_pc98_floppies(
        base_dir: &Path,
        disk: &DiskConfig,
        machine: &mut MachineConfig,
    ) -> Result<()> {
        let load_fdd = |rel: Option<&String>| -> Result<Option<Pc98FddImage>> {
            let Some(filename) = rel else {
                return Ok(None);
            };
            let path = base_dir.join(filename);
            if !path.exists() {
                bail!("PC-98 FDD image not found: {}", path.display());
            }
            let data = fs::read(&path)
                .with_context(|| format!("Failed to read PC-98 FDD image: {}", path.display()))?;
            Ok(Some(Pc98FddImage {
                data,
                path: Some(path),
            }))
        };

        let fd0_rel = machine.pc98.fd0.as_ref().or(disk.fd0.as_ref()).cloned();
        let fd1_rel = machine.pc98.fd1.as_ref().or(disk.fd1.as_ref()).cloned();
        machine.pc98.fd0_data = load_fdd(fd0_rel.as_ref())?;
        machine.pc98.fd1_data = load_fdd(fd1_rel.as_ref())?;
        Ok(())
    }

    fn resolve_config_path(cli_config_path: Option<&Path>) -> Result<PathBuf> {
        if let Some(path) = cli_config_path {
            if !path.is_file() {
                bail!("Config file not found: {}\n{}", path.display(), CLI_HINT);
            }
            return Ok(path.to_path_buf());
        }

        let candidates = Self::config_search_paths();
        for path in &candidates {
            if path.is_file() {
                return Ok(path.clone());
            }
        }

        let searched = candidates
            .iter()
            .map(|p| format!("  - {}", p.display()))
            .collect::<Vec<_>>()
            .join("\n");
        bail!(
            "Config file '{}' not found. Searched:\n{}\n{}",
            CONFIG_FILE_NAME,
            searched,
            CLI_HINT
        );
    }

    fn config_search_paths() -> Vec<PathBuf> {
        let mut candidates = Vec::new();

        // 1. Current working directory (cargo run, cd into a portable folder).
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join(CONFIG_FILE_NAME));
        }
        // 2. Same directory as the executable (portable layout).
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                candidates.push(dir.join(CONFIG_FILE_NAME));
            }
        }
        // 3. OS standard config dir:
        //    Linux:   $XDG_CONFIG_HOME/qutebee (fallback: ~/.config/qutebee)
        //    macOS:   ~/Library/Application Support/qutebee
        //    Windows: %APPDATA%\qutebee
        if let Some(dir) = ProjectDirs::from(
            APP_DIRS_QUALIFIER,
            APP_DIRS_ORGANIZATION,
            APP_DIRS_APPLICATION,
        ) {
            candidates.push(dir.config_dir().join(CONFIG_FILE_NAME));
        }

        candidates
    }
}
